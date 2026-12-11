//! A sonda viva dos motores: o que só um servidor de verdade responde.
//!
//! Nada daqui corre na suíte normal — cada teste é `#[ignore]`. O motivo é o
//! mesmo de `com_a_flag_ligada_texto_puro_nunca_e_aceito` em `postgres.rs`: sem
//! servidor não há aperto de mão, não há viagem em voo e não há catálogo. Um
//! teste de mentira passaria verde dizendo o contrário do que a rede faz.
//!
//! ## O que a suíte offline não alcança e esta alcança
//!
//! Os testes por motor provam o corte de um futuro que nunca acaba e o de uma
//! porta fechada em `127.0.0.1`. Eles não provam que `abrir` com credencial real
//! fecha o canal, que o catálogo devolve a tabela que o `information_schema`
//! grafa, que o `Parar` derruba uma consulta **que o servidor já estava
//! executando** nem que o prazo do cadastro chega ao servidor. Aqui isso é
//! medido, com o número impresso.
//!
//! ## Como correr
//!
//! Primeiro, um servidor descartável por motor (nada de banco de trabalho). O
//! servidor precisa de uma tabela `clientes`, uma `tipos` e — para o corte em
//! voo — nada além de um `SLEEP` nativo. Depois apontam-se as variáveis e corre
//! a sonda:
//!
//! ```text
//! AETHER_SONDA_POSTGRES_HOST=127.0.0.1  AETHER_SONDA_POSTGRES_PORTA=55432 \
//! AETHER_SONDA_POSTGRES_USUARIO=postgres \
//! AETHER_SONDA_POSTGRES_SENHA=<a senha do contêiner> \
//! AETHER_SONDA_POSTGRES_BANCO=sonda \
//!   cargo test --lib -- --ignored --nocapture bancos::motor::vivo
//! ```
//!
//! Cada motor lê o próprio prefixo (`AETHER_SONDA_POSTGRES_*`, `_MYSQL_*`,
//! `_MSSQL_*`, `_MONGO_*`), então rodar a sonda inteira sem o MySQL de pé só
//! deixa os testes do MySQL bravos — nenhum credencial mora neste arquivo.

#[cfg(test)]
mod tests {
    use crate::bancos::config::{Conexao, Operacao, Tipo};
    use crate::bancos::motor::{self, Parada};
    use crate::idiomas::tr;
    use serde_json::{Map, json};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// A senha da sonda passa pelo mesmo caminho que a da tela: DPAPI para o
    /// campo cifrado e `Conexao::senha()` na hora de conectar. Escrever a senha
    /// em `senha_clara` provaria outra coisa — e o disco do cadastro nunca vê
    /// texto em claro.
    fn campo(prefixe: &str, chave: &str) -> String {
        let nome = format!("{prefixe}_{chave}");
        std::env::var(&nome)
            .unwrap_or_else(|_| panic!("falta {nome}: a sonda viva não tem servidor embutido"))
            .trim()
            .to_string()
    }

    fn viva(prefixe: &str, tipo: Tipo) -> Conexao {
        let senha = campo(prefixe, "SENHA");
        Conexao {
            id: format!("sonda-{prefixe}"),
            nome: "sonda".into(),
            tipo,
            host: campo(prefixe, "HOST"),
            porta: Some(
                campo(prefixe, "PORTA")
                    .parse()
                    .expect("AETHER_SONDA_*_PORTA é um número"),
            ),
            usuario: campo(prefixe, "USUARIO"),
            banco: campo(prefixe, "BANCO"),
            arquivo: String::new(),
            senha_cifrada: Some(crate::bancos::sigilo::cifrar(&senha).expect("DPAPI cifrou")),
            senha_clara: None,
            limite_linhas: 200,
            prazo_segundos: None,
            sql_livre: true,
            tls_verificado: false,
            fontes: Default::default(),
        }
    }

    /// O `Parar` de um turno que desiste depois de `ms`. É um `AtomicBool` e não
    /// um canal porque o `Parada` é um predicado: o motor pergunta, ninguém avisa.
    fn parada_acendendo_em(ms: u64) -> Parada {
        let sinal = Arc::new(AtomicBool::new(false));
        {
            let sinal = sinal.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                sinal.store(true, Ordering::SeqCst);
            });
        }
        Arc::new(move || sinal.load(Ordering::SeqCst))
    }

    fn nunca_parada() -> Parada {
        Arc::new(|| false)
    }

    /// A parada que o teste acende quando quer, e não num tempo contado da abertura.
    /// As sondas de corte no servidor precisam ler o pid do backend **antes** de a
    /// consulta começar; com `parada_acendendo_em`, o relógio estaria correndo
    /// durante essa leitura e o corte cairia antes de a viagem em voo existir.
    fn parada_com_sinal() -> (Parada, Arc<AtomicBool>) {
        let sinal = Arc::new(AtomicBool::new(false));
        let parada = {
            let sinal = sinal.clone();
            Arc::new(move || sinal.load(Ordering::SeqCst)) as Parada
        };
        (parada, sinal)
    }

    /// Acende a parada depois de `ms`, sem bloquear quem chama.
    fn acende_em(sinal: &Arc<AtomicBool>, ms: u64) {
        let sinal = sinal.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            sinal.store(true, Ordering::SeqCst);
        });
    }

    /// O primeiro valor da primeira linha de um SQL livre, como inteiro. É assim
    /// que a sonda lê o pid do backend, o `CONNECTION_ID()` e o `@@SPID` sem
    /// conhecer o tipo que cada motorista devolve — e o `String` no meio não é
    /// descuido: medido nesta sonda, o MySQL devolve `connection_id()` como
    /// `String("15")`, porque o motor dele roteia inteiros grandes pelo texto.
    fn escalar(ms: &mut dyn motor::Motor, declaracao: &str) -> u64 {
        match ms.sql(declaracao, 1).expect("a leitura do servidor responde") {
            motor::ResultadoSql::Consulta(c) => {
                let celula = c.linhas.first().and_then(|l| l.first());
                let lido = match celula {
                    Some(serde_json::Value::Number(n)) => n
                        .as_u64()
                        .or_else(|| n.as_i64().map(|i| i as u64)),
                    Some(serde_json::Value::String(t)) => t.trim().parse().ok(),
                    _ => None,
                };
                lido.unwrap_or_else(|| panic!("{declaracao} devolveu {celula:?} na primeira coluna"))
            }
            outro => panic!("um select tinha de voltar como consulta, voltou {outro:?}"),
        }
    }

    /// Quantas vezes a régua perguntou, o que ela viu em cada vez, e em quanto tempo
    /// viu o primeiro zero. A varredura percorre a janela inteira e devolve as
    /// amostras, porque «nenhuma linha active» é a mesma resposta de um instrumento
    /// quebrado — e é por isso que cada sonda tem um par de régua antes de si.
    ///
    /// O primeiro zero é a medida que interessa numa sonda de corte: o pedido de
    /// cancelamento custa uma viagem nova (no MySQL ele abre uma conexão de
    /// verdade), então «ainda rodando na amostra zero» não é defeito — é o preço. O
    /// que seria defeito é o zero nunca chegar.
    fn varrer(
        olhar: &mut dyn motor::Motor,
        declaracao: &str,
        por: Duration,
        passo: Duration,
    ) -> (Vec<String>, u64, Option<Duration>) {
        let partida = Instant::now();
        let mut amostras = Vec::new();
        let mut viu = 0u64;
        let mut primeiro_zero = None;
        loop {
            let n = escalar(olhar, declaracao);
            let idade = partida.elapsed();
            amostras.push(format!("{:.2}s→{n}", idade.as_secs_f32()));
            if n > 0 {
                viu += 1;
            } else if primeiro_zero.is_none() {
                primeiro_zero = Some(idade);
            }
            if idade >= por {
                return (amostras, viu, primeiro_zero);
            }
            std::thread::sleep(passo);
        }
    }

    /// O corte chegou ao servidor: a varredura tem de ver o trabalho parar, e parar
    /// cedo — um `sleep(8)` que ninguém matou levaria os oito segundos, e a janela de
    /// amostragem é de três.
    fn confira_chegou(rotulo: &str, amostras: &[String], primeiro_zero: Option<Duration>) {
        println!("{rotulo} varredura depois do corte: {amostras:?}");
        let para = primeiro_zero.unwrap_or(Duration::from_secs(99));
        println!("{rotulo} parou em {para:?}");
        assert!(
            para < Duration::from_secs(1),
            "o cancelamento não chegou ao servidor nesta janela: {amostras:?}"
        );
    }

    fn filtro(bruto: serde_json::Value) -> motor::Filtro {
        motor::filtro_de(Some(&bruto)).unwrap()
    }

    fn mapa(bruto: serde_json::Value) -> Map<String, serde_json::Value> {
        bruto.as_object().unwrap().clone()
    }

    /// Quantas linhas a consulta do servidor levou para ser cortada — e a frase
    /// que voltou. Um corte que devolvesse `erro de banco` no lugar de
    /// `pedido cancelado` mentiria sobre o que aconteceu.
    fn confira_corte(erro: anyhow::Error, espera: Duration, voo: Duration) {
        let frase = erro.to_string();
        assert!(
            frase.contains(&tr("erros.pedidoCancelado", &[])),
            "quem desistiu foi o turno, a frase tem de dizer isso: {frase}"
        );
        assert!(
            espera >= voo / 2,
            "cortou em {espera:?} antes de a viagem começar de fato: a parada pegou a \
             pré-verificação, não a consulta em voo"
        );
        assert!(
            espera < Duration::from_secs(4),
            "a parada não cortou a espera: {espera:?}"
        );
    }

    // ── PostgreSQL ───────────────────────────────────────────────────────────

    /// A abertura com credencial de verdade, o catálogo real e a leitura das
    /// colunas que o banco declara. `conexao_de_teste` aponta para `10.0.0.8`:
    /// nada aqui foi visto por um servidor até esta sonda.
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_postgres_vivo_abre_lista_e_lee() {
        let conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        let partida = Instant::now();
        let mut pg = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir com credencial real");
        let abrir = partida.elapsed();

        let partida = Instant::now();
        let fontes = pg.fontes().expect("fontes");
        let listar = partida.elapsed();
        for esperada in ["clientes", "tipos", "lenta"] {
            assert!(fontes.iter().any(|f| f == esperada), "{fontes:?} não traz {esperada}");
        }

        let colunas = pg.colunas("clientes").expect("colunas");
        let declaradas: Vec<&str> = colunas.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(declaradas, ["id", "nome", "cidade", "saldo"]);
        println!(
            "postgres abrir {abrir:?} | fontes {listar:?} ({} tabelas) | colunas {colunas:?}",
            fontes.len()
        );

        let partida = Instant::now();
        let consulta = pg
            .consultar("clientes", &[], &filtro(json!({"cidade": "sinop"})), Some(("id", true)), 3)
            .expect("consultar");
        let lida = partida.elapsed();
        assert_eq!(consulta.colunas, ["id", "nome", "cidade", "saldo"]);
        assert_eq!(consulta.linhas.len(), 3, "pedi 3, veio {}", consulta.linhas.len());
        assert_eq!(consulta.linhas[0][0], json!(498), "a ordem decrescente não chegou: {:?}", consulta.linhas[0]);
        assert_eq!(pg.contar("clientes", &filtro(json!({}))).expect("contar"), 500);
        println!(
            "postgres consultar {lida:?} duracao_ms={} linhas={:?}",
            consulta.duracao_ms, consulta.linhas
        );

        // O que o `::text` do motor faz com tipo que não é texto: a linha única
        // de `tipos` tem numeric, timestamptz, uuid, jsonb, bytea, date e real.
        let tipos = pg
            .consultar("tipos", &[], &filtro(json!({})), None, 1)
            .expect("tipos");
        println!("postgres tipos colunas={:?} linhas={:?}", tipos.colunas, tipos.linhas);
        assert_eq!(tipos.linhas[0][0], json!(42));
        assert_eq!(tipos.linhas[0][2], json!(true));
    }

    /// A escrita do modelo no servidor: quantas linhas o banco disse que
    /// foram, não quantas o motor quis que fossem.
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_postgres_vivo_escreve_e_devolve_as_linhas_afetadas() {
        let conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        let mut pg = motor::abrir_para(&conexao, Operacao::Atualizar, Some(nunca_parada()))
            .expect("abrir");
        let antes = pg.contar("audita", &filtro(json!({}))).expect("contar");
        assert_eq!(
            pg.inserir("audita", &mapa(json!({"note": "sonda-1"}))).expect("inserir"),
            1
        );
        assert_eq!(pg.contar("audita", &filtro(json!({}))).expect("contar"), antes + 1);
        assert_eq!(
            pg.atualizar("audita", &mapa(json!({"note": "sonda-2"})), &filtro(json!({"note": "sonda-1"})))
                .expect("atualizar"),
            1
        );
        assert_eq!(
            pg.apagar("audita", &filtro(json!({"note": "sonda-2"}))).expect("apagar"),
            1
        );
        assert_eq!(pg.contar("audita", &filtro(json!({}))).expect("contar"), antes);

        let livre = pg.sql("select count(*) as n from clientes where cidade = 'cuiaba'", 10);
        match livre.expect("sql livre") {
            motor::ResultadoSql::Consulta(c) => {
                println!("postgres sql colunas={:?} linhas={:?}", c.colunas, c.linhas);
                assert_eq!(c.colunas, ["n"]);
            }
            outro => panic!("select devia voltar como consulta, voltou {outro:?}"),
        }
    }

    /// A medição que a §7 de `BANCOS.md` devia: o `Parar` apertado enquanto o
    /// servidor já executa. Aqui a viagem não é um futuro que não acaba nem uma
    /// porta fechada — é um `pg_sleep(8)` que o Postgres está de fato dormindo.
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_parar_corta_o_postgres_com_a_consulta_em_voo() {
        let conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        let voo = Duration::from_millis(200);
        let mut pg = motor::abrir_para(&conexao, Operacao::Ler, Some(parada_acendendo_em(200)))
            .expect("abrir com a parada baixa");
        let partida = Instant::now();
        let erro = pg
            .sql("select pg_sleep(8) as dorme", 1)
            .expect_err("a parada tinha de derrubar a espera");
        let espera = partida.elapsed();
        println!("postgres corte em voo: {espera:?} -> {erro}");
        confira_corte(erro, espera, voo);

        // O avesso do `< 4 s`: com a parada baixa a mesma declaração vai até o
        // fim. Sem este par, o número de cima não discrimina nada.
        let mut viva_sem_parar = motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir");
        let partida = Instant::now();
        viva_sem_parar
            .sql("select pg_sleep(8) as dorme", 1)
            .expect("sem parada a consulta responde");
        println!("postgres sem parada: {:?}", partida.elapsed());
    }

    /// O prazo que o dono escreveu no cadastro tem de chegar ao servidor — é o
    /// `statement_timeout` da ficha, e o erro que chega primeiro é o do banco.
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_prazo_do_cadastro_corta_o_postgres_antes_do_fim() {
        let mut conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        conexao.prazo_segundos = Some(1);
        let mut pg = motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir com prazo");
        let partida = Instant::now();
        let erro = pg
            .sql("select pg_sleep(6) as dorme", 1)
            .expect_err("o prazo de 1 s tinha de cortar os 6 s");
        let espera = partida.elapsed();
        println!("postgres prazo 1 s: {espera:?} -> {erro}");
        // O `statement_timeout` do cadastro corta no servidor, e o servidor sabe
        // o que expirou. A primeira corrida desta sonda devolvia
        // «o banco recusou a operação: db error» — só o rótulo de cima do
        // driver, com a frase do Postgres ficando na cadeia de causas que
        // ninguém lia.
        assert!(
            erro.to_string().to_ascii_lowercase().contains("statement timeout"),
            "quem cortou foi o prazo do servidor, e a frase tem de dizer isso: {erro}"
        );
        assert!(espera < Duration::from_secs(5), "esperei {espera:?} por um prazo de 1 s");
    }

    /// O que o `com_a_flag_ligada_texto_puro_nunca_e_aceito` afirma sem
    /// servidor: com a marca de TLS ligado, um Postgres que só fala texto tem de
    /// ser recusado no canal — nunca deslizar para texto puro.
    #[ignore = "precisa de um Postgres vivo sem TLS: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn com_a_flag_ligada_o_postgres_de_texto_puro_e_recusado() {
        let mut conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        conexao.tls_verificado = true;
        let erro = match motor::abrir_para(&conexao, Operacao::Ler, None) {
            Ok(_) => panic!("um Postgres sem TLS não pode abrir com a marca de canal conferido"),
            Err(erro) => erro,
        };
        println!("postgres tls_verificado: {erro}");
        assert!(
            erro.to_string().contains(&tr("erros.bancoTls", &[("detalhe", "")]).trim_end()),
            "a recusa tinha de dizer que o canal não fechou: {erro}"
        );
    }

    // ── MySQL ────────────────────────────────────────────────────────────────

    #[ignore = "precisa de um MySQL vivo: AETHER_SONDA_MYSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_mysql_vivo_abre_lista_e_lee() {
        let conexao = viva("AETHER_SONDA_MYSQL", Tipo::Mysql);
        let partida = Instant::now();
        let mut my = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir MySQL com credencial real");
        let abrir = partida.elapsed();
        let fontes = my.fontes().expect("fontes MySQL");
        for esperada in ["clientes", "tipos"] {
            assert!(fontes.iter().any(|f| f == esperada), "{fontes:?} não traz {esperada}");
        }
        let colunas = my.colunas("clientes").expect("colunas MySQL");
        let declaradas: Vec<&str> = colunas.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(declaradas, ["id", "nome", "cidade", "saldo"]);
        let consulta = my
            .consultar("clientes", &[], &filtro(json!({})), Some(("id", true)), 2)
            .expect("consultar MySQL");
        let total = my.contar("clientes", &filtro(json!({}))).expect("contar MySQL");
        println!(
            "mysql abrir {abrir:?} | {} tabelas | colunas {colunas:?} | contar {total} | linhas {:?}",
            fontes.len(),
            consulta.linhas
        );
        assert_eq!(total, 5);
        assert_eq!(consulta.linhas[0][0], json!(5), "ordem decrescente: {:?}", consulta.linhas[0]);

        let mut escrever = motor::abrir_para(&conexao, Operacao::Apagar, Some(nunca_parada()))
            .expect("abrir para escrever");
        let inserida = escrever
            .inserir("audita", &mapa(json!({"note": "sonda-1"})))
            .expect("inserir MySQL");
        assert_eq!(inserida, 1);
        assert_eq!(
            escrever.apagar("audita", &filtro(json!({"note": "sonda-1"}))).expect("apagar MySQL"),
            1
        );
    }

    #[ignore = "precisa de um MySQL vivo: AETHER_SONDA_MYSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_parar_corta_o_mysql_com_a_consulta_em_voo() {
        let conexao = viva("AETHER_SONDA_MYSQL", Tipo::Mysql);
        let voo = Duration::from_millis(200);
        let mut my = motor::abrir_para(&conexao, Operacao::Ler, Some(parada_acendendo_em(200)))
            .expect("abrir com a parada baixa");
        let partida = Instant::now();
        let erro = my
            .sql("select sleep(8) as dorme", 1)
            .expect_err("a parada tinha de derrubar a espera");
        let espera = partida.elapsed();
        println!("mysql corte em voo: {espera:?} -> {erro}");
        confira_corte(erro, espera, voo);

        let mut sem_parar = motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir");
        let partida = Instant::now();
        sem_parar.sql("select sleep(8) as dorme", 1).expect("sem parada responde");
        println!("mysql sem parada: {:?}", partida.elapsed());
    }

    /// O MySQL 8.4 sobe com certificado auto-assinado. Com a marca de canal
    /// conferido ligado, as raízes embutidas do driver não conhecem essa CA: a
    /// ligação tem de recusar, e a recusa tem de dizer o canal.
    ///
    /// A primeira corrida desta sonda não chegou a afirmar nada disso: o
    /// `rustls` panicou com «Could not automatically determine the process-level
    /// CryptoProvider», porque `ring` e `aws-lc-rs` estão os dois no binário e
    /// nenhum motorista do MySQL escolhia um. O pânico era o defeito — um chip
    /// ligado na tela derrubava o turno em vez de responder.
    #[ignore = "precisa de um MySQL vivo de certificado auto-assinado: AETHER_SONDA_MYSQL_*"]
    #[test]
    fn com_a_flag_ligada_o_mysql_auto_assinado_e_recusado() {
        let mut conexao = viva("AETHER_SONDA_MYSQL", Tipo::Mysql);
        conexao.tls_verificado = true;
        let erro = match motor::abrir_para(&conexao, Operacao::Ler, None) {
            Ok(_) => panic!("certificado que a máquina não reconhece tinha de barrar a ligação"),
            Err(erro) => erro,
        };
        println!("mysql tls_verificado: {erro}");
        let frase = erro.to_string().to_ascii_lowercase();
        assert!(
            frase.contains("tls") || frase.contains("certificado") || frase.contains("certificate"),
            "a recusa tinha de dizer que o canal não fechou: {erro}"
        );
    }

    // ── SQL Server ───────────────────────────────────────────────────────────

    #[ignore = "precisa de um SQL Server vivo: AETHER_SONDA_MSSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_mssql_vivo_abre_lista_e_lee() {
        let conexao = viva("AETHER_SONDA_MSSQL", Tipo::Mssql);
        let partida = Instant::now();
        let mut ms = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir SQL Server com credencial real");
        let abrir = partida.elapsed();
        let fontes = ms.fontes().expect("fontes MSSQL");
        for esperada in ["clientes", "tipos"] {
            assert!(fontes.iter().any(|f| f == esperada), "{fontes:?} não traz {esperada}");
        }
        let colunas = ms.colunas("clientes").expect("colunas MSSQL");
        let declaradas: Vec<&str> = colunas.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(declaradas, ["id", "nome", "cidade", "saldo"]);
        let consulta = ms
            .consultar("clientes", &[], &filtro(json!({})), Some(("id", true)), 2)
            .expect("consultar MSSQL");
        println!(
            "mssql abrir {abrir:?} | {} tabelas | colunas {colunas:?} | linhas {:?}",
            fontes.len(),
            consulta.linhas
        );
        assert_eq!(ms.contar("clientes", &filtro(json!({}))).expect("contar MSSQL"), 3);
        assert_eq!(consulta.linhas[0][0], json!(3), "ordem decrescente: {:?}", consulta.linhas[0]);
    }

    #[ignore = "precisa de um SQL Server vivo: AETHER_SONDA_MSSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_parar_corta_o_mssql_com_a_consulta_em_voo() {
        let conexao = viva("AETHER_SONDA_MSSQL", Tipo::Mssql);
        let voo = Duration::from_millis(200);
        let mut ms = motor::abrir_para(&conexao, Operacao::Ler, Some(parada_acendendo_em(200)))
            .expect("abrir com a parada baixa");
        let partida = Instant::now();
        let erro = ms
            .sql("waitfor delay '00:00:08'", 1)
            .expect_err("a parada tinha de derrubar a espera");
        let espera = partida.elapsed();
        println!("mssql corte em voo: {espera:?} -> {erro}");
        confira_corte(erro, espera, voo);
    }

    /// Com a marca ligada, o certificado auto-assinado do SQL Server tem de
    /// barrar a ligação antes de qualquer SELECT — é o que o teste ignorado de
    /// `mssql.rs` afirma sem servidor.
    #[ignore = "precisa de um SQL Server vivo com certificado auto-assinado: AETHER_SONDA_MSSQL_*"]
    #[test]
    fn com_a_flag_ligada_o_mssql_auto_assinado_e_recusado() {
        let mut conexao = viva("AETHER_SONDA_MSSQL", Tipo::Mssql);
        conexao.tls_verificado = true;
        let erro = match motor::abrir_para(&conexao, Operacao::Ler, None) {
            Ok(_) => panic!("o certificado que a máquina não reconhece tinha de barrar a ligação"),
            Err(erro) => erro,
        };
        println!("mssql tls_verificado: {erro}");
        let frase = erro.to_string().to_ascii_lowercase();
        assert!(
            frase.contains("tls") || frase.contains("certificado") || frase.contains("certificate"),
            "a recusa tinha de dizer que o canal não fechou: {erro}"
        );
    }

    // ── MongoDB ──────────────────────────────────────────────────────────────

    #[ignore = "precisa de um mongod vivo: AETHER_SONDA_MONGO_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_mongo_vivo_abre_lista_e_lee() {
        let conexao = viva("AETHER_SONDA_MONGO", Tipo::Mongo);
        let partida = Instant::now();
        let mut mo = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir Mongo com credencial real");
        let abrir = partida.elapsed();
        let fontes = mo.fontes().expect("fontes Mongo");
        assert!(fontes.iter().any(|f| f == "pedidos"), "{fontes:?} não traz pedidos");
        let colunas = mo.colunas("pedidos").expect("colunas Mongo");
        let consulta = mo
            .consultar("pedidos", &[], &filtro(json!({"item": "cafe"})), Some(("qtd", true)), 2)
            .expect("consultar Mongo");
        println!(
            "mongo abrir {abrir:?} | colecoes {fontes:?} | colunas {colunas:?} | linhas {:?}",
            consulta.linhas
        );
        assert_eq!(consulta.linhas.len(), 2, "pedi 2 de 2 documentos `cafe`");
        assert_eq!(consulta.linhas[0][0], json!(1), "a ordem decrescente por qtd: {:?}", consulta.linhas);
        assert_eq!(mo.contar("pedidos", &filtro(json!({}))).expect("contar Mongo"), 3);
        assert_eq!(
            mo.contar("pedidos", &filtro(json!({"item": "acucar"}))).expect("contar filtrado"),
            1
        );
    }

    #[ignore = "precisa de um mongod vivo: AETHER_SONDA_MONGO_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_mongo_vivo_escreve() {
        let conexao = viva("AETHER_SONDA_MONGO", Tipo::Mongo);
        let mut mo = motor::abrir_para(&conexao, Operacao::Apagar, Some(nunca_parada()))
            .expect("abrir para escrever");
        // O Mongo não inventa coleção no primeiro insert: `colecao_conferida`
        // pergunta ao servidor antes, e a recusa é a mesma de uma tabela que o
        // cadastro não expõe. Medido contra um mongod vivo — os motores de SQL,
        // eles, escrevem em tabela que já existe sem essa viagem extra.
        assert!(
            mo.inserir("nao-existe", &mapa(json!({"note": "sonda"}))).is_err(),
            "coleção que o servidor não tem tinha de ser recusada, não criada"
        );
        let antes = mo.contar("audita", &filtro(json!({}))).expect("contar audita");
        println!("mongo audita antes: {antes}");
        assert_eq!(
            mo.inserir("audita", &mapa(json!({"note": "sonda-1"}))).expect("inserir Mongo"),
            1
        );
        assert_eq!(
            mo.atualizar("audita", &mapa(json!({"note": "sonda-2"})), &filtro(json!({"note": "sonda-1"})))
                .expect("atualizar Mongo"),
            1
        );
        assert_eq!(
            mo.apagar("audita", &filtro(json!({"note": "sonda-2"}))).expect("apagar Mongo"),
            1
        );
        assert_eq!(mo.contar("audita", &filtro(json!({}))).expect("contar depois"), antes);
    }

    // ── O corte do lado de lá ────────────────────────────────────────────────
    //
    // A §8 mediu o limite: o `Parar` derrubava a espera daqui e o servidor
    // terminava o trabalho de qualquer forma — 7,59 s de backend `active` no
    // Postgres depois de a ferramenta já ter respondido `pedido cancelado`. As
    // sondas abaixo medem o contrário, com o `CancelRequest` (Postgres) e o
    // `KILL QUERY` (MySQL) saindo no instante em que a parada vence.
    //
    // Cada uma tem o par de régua antes de si: um varredor que nunca viu um
    // backend dormindo não tem como provar que o corte funcionou, porque
    // «nenhuma linha active» é a mesma resposta de um instrumento quebrado.

    /// A régua do varredor do Postgres, antes de qualquer corte: um backend que dorme
    /// sem que ninguém o interrompa tem de aparecer `active` nas amostras e tem de
    /// sumir quando acorda. Sem este teste, o «zero active depois do corte» da sonda
    /// seguinte vale zero — `count(*)` devolve zero tanto para «parou» quanto para
    /// «o pid está errado».
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_varredor_ve_o_backend_do_postgres_dormindo() {
        let conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        let dormindo = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir o dorminhoco");
        let mut olhar =
            motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir o varredor");
        let (tx, rx) = std::sync::mpsc::channel::<u64>();
        std::thread::scope(|cena| {
            cena.spawn(move || {
                let mut dormindo = dormindo;
                let pid = escalar(dormindo.as_mut(), "select pg_backend_pid() as pid");
                let _ = tx.send(pid);
                let _ = dormindo.sql("select pg_sleep(2) as dorme", 1);
            });
            let pid = rx.recv_timeout(Duration::from_secs(10)).expect("o pid do backend");
            let consulta = format!(
                "select count(*) as n from pg_stat_activity where pid = {pid} and state = 'active'"
            );
            // Uma janela só, de seis segundos, sobre um sono de dois: a mesma
            // varredura tem de ver o backend dormir E acordar. Duas janelas
            // emendadas foi o falso vermelho desta rodada — a segunda ainda caía
            // dentro do `pg_sleep` e chamava o sono de «não acordou».
            let (amostras, viu, _) =
                varrer(olhar.as_mut(), &consulta, Duration::from_secs(6), Duration::from_millis(250));
            println!("postgres varredor sobre o sono: {amostras:?}");
            let zeros = amostras.len() as u64 - viu;
            assert!(viu >= 3, "o varredor nunca viu o backend dormir: {amostras:?}");
            assert!(zeros >= 3, "o varredor nunca viu o backend acordar: {amostras:?}");
        });
    }

    /// O corte pedido ao servidor: a parada acende, o `CancelRequest` sai na mesma
    /// hora e o `pg_sleep(8)` deixa de existir no `pg_stat_activity`. Os 7,59 s da
    /// §8 são o avesso exato desta medida, corridos com a mesma consulta de
    /// varredura e o mesmo predicado.
    #[ignore = "precisa de um Postgres vivo: AETHER_SONDA_POSTGRES_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_parar_manda_o_postgres_parar_tambem() {
        let conexao = viva("AETHER_SONDA_POSTGRES", Tipo::Postgres);
        let (parada, sinal) = parada_com_sinal();
        let mut pg =
            motor::abrir_para(&conexao, Operacao::Ler, Some(parada)).expect("abrir com a parada baixa");
        let pid = escalar(pg.as_mut(), "select pg_backend_pid() as pid");
        let mut olhar =
            motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir o varredor");
        // O pid tem de ser o desta conexão: o varredor enxerga o backend antes de
        // qualquer corte. É a metade que a sonda do sono de cima não cobre.
        assert_eq!(
            escalar(olhar.as_mut(), &format!("select count(*) as n from pg_stat_activity where pid = {pid}")),
            1,
            "o varredor não vê o backend {pid}: a régua está apontando para outro"
        );
        acende_em(&sinal, 200);
        let partida = Instant::now();
        let erro = pg
            .sql("select pg_sleep(8) as dorme", 1)
            .expect_err("a parada tinha de derrubar a espera");
        println!("postgres corte em voo: {:?} -> {erro}", partida.elapsed());
        confira_corte(erro, partida.elapsed(), Duration::from_millis(200));
        // O `pg` continua vivo durante a varredura de propósito: se ele morresse
        // aqui, o que eu mediria seria o backend percebendo o soquete fechado ao
        // acordar — que é o defeito da §8, não a correção.
        let (amostras, _, primeiro_zero) = varrer(
            olhar.as_mut(),
            &format!("select count(*) as n from pg_stat_activity where pid = {pid} and state = 'active'"),
            Duration::from_secs(3),
            Duration::from_millis(250),
        );
        confira_chegou("postgres", &amostras, primeiro_zero);
    }

    /// A régua do varredor do MySQL, no mesmo formato da do Postgres: um `sleep(4)`
    /// sem interferência tem de aparecer como `Query` no `information_schema`.
    #[ignore = "precisa de um MySQL vivo: AETHER_SONDA_MYSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_varredor_ve_a_conexao_do_mysql_dormindo() {
        let conexao = viva("AETHER_SONDA_MYSQL", Tipo::Mysql);
        let dormindo = motor::abrir_para(&conexao, Operacao::Ler, Some(nunca_parada()))
            .expect("abrir o dorminhoco");
        let mut olhar =
            motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir o varredor");
        let (tx, rx) = std::sync::mpsc::channel::<u64>();
        std::thread::scope(|cena| {
            cena.spawn(move || {
                let mut dormindo = dormindo;
                let id = escalar(dormindo.as_mut(), "select connection_id() as id");
                let _ = tx.send(id);
                let _ = dormindo.sql("select sleep(2) as dorme", 1);
            });
            let id = rx.recv_timeout(Duration::from_secs(10)).expect("o id da conexão");
            let consulta = format!(
                "select count(*) as n from information_schema.processlist where id = {id} and command = 'Query'"
            );
            let (amostras, viu, _) =
                varrer(olhar.as_mut(), &consulta, Duration::from_secs(6), Duration::from_millis(250));
            println!("mysql varredor sobre o sono: {amostras:?}");
            let zeros = amostras.len() as u64 - viu;
            assert!(viu >= 3, "o varredor nunca viu a consulta rodar: {amostras:?}");
            assert!(zeros >= 3, "o varredor nunca viu a consulta acabar: {amostras:?}");
        });
    }

    /// O `KILL QUERY` na ligação apartada: o MySQL não tem cancelamento no
    /// motorista, e a §8 mediu o `sleep(8)` sobrevivendo ao `pedido cancelado` por
    /// ~7,8 s. Aqui a mesma varredura tem de mostrar a própria thread deixando de
    /// ser `Query` em menos de três segundos.
    #[ignore = "precisa de um MySQL vivo: AETHER_SONDA_MYSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_parar_manda_o_mysql_parar_tambem() {
        let conexao = viva("AETHER_SONDA_MYSQL", Tipo::Mysql);
        let (parada, sinal) = parada_com_sinal();
        let mut my =
            motor::abrir_para(&conexao, Operacao::Ler, Some(parada)).expect("abrir com a parada baixa");
        let id = escalar(my.as_mut(), "select connection_id() as id");
        let mut olhar =
            motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir o varredor");
        assert_eq!(
            escalar(olhar.as_mut(), &format!("select count(*) as n from information_schema.processlist where id = {id}")),
            1,
            "o varredor não vê a conexão {id}: a régua está apontando para outra"
        );
        acende_em(&sinal, 200);
        let partida = Instant::now();
        let erro = my
            .sql("select sleep(8) as dorme", 1)
            .expect_err("a parada tinha de derrubar a espera");
        println!("mysql corte em voo: {:?} -> {erro}", partida.elapsed());
        confira_corte(erro, partida.elapsed(), Duration::from_millis(200));
        let (amostras, _, primeiro_zero) = varrer(
            olhar.as_mut(),
            &format!("select count(*) as n from information_schema.processlist where id = {id} and command = 'Query'"),
            Duration::from_secs(3),
            Duration::from_millis(250),
        );
        confira_chegou("mysql", &amostras, primeiro_zero);
    }

    /// O SQL Server não tem pedido de cancelamento — o tiberius define o
    /// `AttentionSignal` do TDS e nunca o escreve —, e esta sonda é o que corrige a
    /// §8. Ela dizia que o `waitfor` «não aparecia em nenhuma das dez amostras»
    /// depois do corte; com a `session_id` conferida de perto, ele aparece em
    /// todas. A diferença é o que a §8 não separou: o que derruba o `WAITFOR` não é
    /// o `Parar`, é o **soquete fechar**, e na vida real isso acontece um instante
    /// depois de a ferramenta devolver, quando a conexão da chamada morre. As duas
    /// janelas abaixo são os dois lados disso, medidos na mesma corrida.
    #[ignore = "precisa de um SQL Server vivo: AETHER_SONDA_MSSQL_{HOST,PORTA,USUARIO,SENHA,BANCO}"]
    #[test]
    fn o_que_derruba_o_waitfor_do_mssql_e_o_soquete_fechando() {
        let conexao = viva("AETHER_SONDA_MSSQL", Tipo::Mssql);
        let (parada, sinal) = parada_com_sinal();
        let mut ms =
            motor::abrir_para(&conexao, Operacao::Ler, Some(parada)).expect("abrir com a parada baixa");
        let spid = escalar(ms.as_mut(), "select @@spid as spid");
        acende_em(&sinal, 200);
        let partida = Instant::now();
        let erro = ms
            .sql("waitfor delay '00:00:08'", 1)
            .expect_err("a parada tinha de derrubar a espera");
        println!("mssql corte em voo: {:?} -> {erro}", partida.elapsed());
        confira_corte(erro, partida.elapsed(), Duration::from_millis(200));
        let mut olhar =
            motor::abrir_para(&conexao, Operacao::Ler, None).expect("abrir o varredor");
        let planilha =
            format!("select count(*) as n from sys.dm_exec_requests where session_id = {spid}");
        // Braço 1: a conexão da chamada ainda está de pé. É aqui que a §8 errou — o
        // `waitfor` continua correndo, e continuaria os oito segundos inteiros.
        let (viva_amostras, viva_viu, _) =
            varrer(olhar.as_mut(), &planilha, Duration::from_secs(2), Duration::from_millis(250));
        println!("mssql com a conexão viva (spid {spid}): {viva_amostras:?}");
        assert!(viva_viu >= 3, "o waitfor deveria seguir em voo com o soquete aberto: {viva_amostras:?}");
        // Braço 2: a conexão morre, como morre em cada chamada de ferramenta. O
        // SQL Server interrompe o `WAITFOR`; o Postgres, não — a diferença entre os
        // dois é o motivo de um ter de pedir e o outro não.
        drop(ms);
        let (morta_amostras, morta_viu, _) =
            varrer(olhar.as_mut(), &planilha, Duration::from_secs(2), Duration::from_millis(250));
        println!("mssql depois de fechar o soquete: {morta_amostras:?}");
        assert_eq!(morta_viu, 0, "fechar o soquete não derrubou a sessão: {morta_amostras:?}");
    }
}
