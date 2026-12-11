//! Um motor por família de banco, atrás do mesmo traço.
//!
//! O que o conector promete ao modelo é o mesmo em todos: listar as fontes,
//! descrever as colunas, consultar com filtro e ordem, contar, e as três
//! escritas com a política de cada tabela. Cada motor traduz isso na gramática
//! do seu banco — e cada motor é responsável por duas regras que não podem
//! variar: valores sempre parametrizados, identificadores sempre conferidos
//! contra o esquema descoberto do banco (nunca interpolados do texto do modelo).

use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use std::sync::{Arc, OnceLock};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::config::{Conexao, Operacao};

/// O prazo de cada ida ao banco. **Sem prazo**, a menos que o dono escreva um
/// no cadastro: o prazo fixo de quinze segundos cortava a consulta legítima de
/// um banco público (e a de um relatório de verdade) antes de ela responder, e
/// a conversa ficava sem o resultado.
///
/// O que ainda protege a conversa, mesmo sem prazo: o teto de linhas
/// (`teto_de_leitura`) e o Parar do turno, que cancela a tarefa. O que um prazo
/// faz — desistir de um servidor mudo — é uma escolha do dono, conexão por
/// conexão (`Conexao::prazo_segundos`), nunca um número fixo que ele não pediu.
pub fn prazo_de(conexao: &Conexao) -> Option<Duration> {
    conexao.prazo_segundos.map(|segundos| Duration::from_secs(segundos as u64))
}

/// O prazo em milissegundos para quem o escreve no servidor. `None` quando não
/// há prazo: nenhum parâmetro de prazo entra na ficha nem na declaração.
pub fn prazo_em_ms(conexao: &Conexao) -> Option<u64> {
    prazo_de(conexao).map(|prazo| prazo.as_millis() as u64)
}

/// A frase de quem esperou mais que o prazo que o dono pediu. A chave já existe
/// em todo idioma e carrega o número — prazo sem número não diz o que ajustar.
pub fn erro_de_prazo(prazo: Duration) -> anyhow::Error {
    anyhow!(crate::idiomas::tr(
        "erros.tempoEsgotado",
        &[("segundos", &prazo.as_secs().to_string())]
    ))
}

/// A resposta do servidor inteira, e não só o rótulo que o driver põe em cima.
///
/// O `to_string()` de um erro de motorista diz o gênero — no `tokio_postgres` é
/// literalmente `db error` — e o que o servidor respondeu mora na cadeia de
/// causas: `canceling statement due to statement timeout`, a reclamação de
/// constraint, o certificado que não fecha. Embalar só o rótulo devolve ao modelo
/// uma recusa sem diagnóstico, e ele responde à pessoa com «o banco recusou a
/// operação» sem que ninguém — nem ele — saiba qual foi a recusa. Medido contra um
/// Postgres vivo: com o prazo de 1 s no cadastro, a ida caiu em 1,0037 s e a
/// frase que chegava ao modelo era `o banco recusou a operação: db error`.
pub fn detalhe_de<E: std::error::Error + ?Sized>(erro: &E) -> String {
    let mut texto = erro.to_string();
    let mut origem = std::error::Error::source(erro);
    while let Some(causa) = origem {
        texto.push_str(&format!(": {causa}"));
        origem = std::error::Error::source(causa);
    }
    texto
}

/// Quantas linhas uma leitura puxa do cursor: o teto mais uma, que é a prova de
/// que houve corte e não fim do banco. É também o ponto onde o leitor para — o
/// que materializa a tabela inteira antes de aparar não mede nada.
pub fn teto_de_leitura(limite: usize) -> usize {
    limite.saturating_add(1)
}

/// Quanto o cliente espera antes de desistir por conta própria: o prazo do
/// dono, um segundo acima quando ele existe (para o erro que chega primeiro ser
/// o do banco, que sabe dizer o que expirou). Sem prazo no cadastro, nada.
pub fn prazo_de_espera(prazo: Option<Duration>) -> Option<Duration> {
    prazo.map(|prazo| prazo + Duration::from_secs(1))
}

/// O «já pode parar» que quem chama empresta ao motor durante uma viagem.
///
/// É um predicado e não um token: o módulo de bancos não conhece o turno, e o
/// turno não conhece os motores. O Parar de um turno já derrubava a *espera* da
/// ferramenta (`mcp::execucao::bloqueante_cancelavel`); onde a chamada é
/// síncrona — o arquivo SQLite — nada interrompia o passo em curso, e a varredura
/// continuava queimando a thread depois de a conversa ter virado a página.
///
/// Quem obedece hoje são os seis motores, cada um do jeito que o próprio driver
/// permite. O arquivo é olhado por dentro, no `progress_handler` do SQLite
/// (`sqlite::Sqlite::instalar_progresso`) — o mesmo lugar onde mora o prazo do
/// cadastro. Os quatro assíncronos disputam a viagem com a parada num `select!`
/// chamado do `esperar_prazo` de cada arquivo (`postgres.rs`, `mysql.rs`,
/// `mssql.rs`, `mongo.rs`): ali a parada pega a abertura do canal e cada consulta,
/// e o que volta é `erros.pedidoCancelado`. O Oracle não tem futuro a cortar — o
/// `oracledb` é síncuro —, então a parada é lida antes de cada chamada de rede e
/// entre cada linha do cursor (`conferir_parada`, abaixo) — o mesmo leitor que o
/// Mongo usa para não montar um `Client` de um turno que já desistiu. Dos quatro
/// assíncronos, os dois que têm como pedir ao servidor — Postgres e MySQL —
/// disputam no `correndo_com_corte` logo abaixo; os outros dois, no
/// `correndo_com_parada`.
///
/// As duas metades foram medidas. Offline — o corte de um futuro que não acaba e
/// o de uma porta fechada em `127.0.0.1`. Com servidor vivo (§8 de
/// `docs/melhorias/BANCOS.md`, a sonda de `motor::vivo`) — um `pg_sleep(8)`, um
/// `sleep(8)` e um `WAITFOR DELAY` de verdade, cortados em 206 ms, 212 ms e
/// 213 ms, contra os 8,005 s e 8,002 s que os dois primeiros levam com a parada
/// baixa.
///
/// E o que a medição viva mostrou de mais incômodo: **cortar a espera não é
/// cortar o trabalho** — em dois dos três motores. O `pg_stat_activity` mostrou o
/// backend do Postgres ainda `active` 7,59 s depois de a ferramenta ter devolvido
/// `pedido cancelado` (a mesma dormida de 8 s corrida até o fim), e o
/// `information_schema.processlist` do MySQL mostrou o mesmo. Quem aperta o Parar
/// recupera a conversa na hora nos três; o banco só termina o que começou em dois.
///
/// Esse degrau existe agora, e está abaixo: [`Corte`], disputado no
/// [`correndo_com_corte`] pela chamada de cada motor. Com servidor vivo (§9 de
/// `docs/melhorias/BANCOS.md`) a mesma varredura mede o backend do Postgres
/// deixando de existir **5,2 ms** depois de a parada vencer, e a linha do MySQL no
/// `processlist` sumindo **254,7 ms** depois — contra os 7,59 s e os ~7,8 s da
/// corrida com o degrau desligado, que é o mutante que apaga o `corte()` e devolve
/// as duas sondas vermelhas. Oracle e Mongo seguem sem medida: o primeiro não tem
/// futuro a cortar (o `oracledb` é síncrono), o segundo não tem primitiva de
/// dormida ligada na sondagem.
///
/// O SQL Server é o caso que a medição de §9 desfez a explicação de §8: lá os dez
/// amostras seguintes ao corte não achavam a sessão em `sys.dm_exec_requests`, e
/// isso foi lido como «o servidor parou sozinho». As duas pontas de §9 mostram o
/// mecanismo — com o soquete aberto a sessão continua `1` sob o `WAITFOR`, e cai a
/// `0` no `drop` da conexão. É fechar o canal que interrompe aquele driver, que não
/// escreve o pacote de atenção; os outros dois precisavam do pedido.
pub type Parada = Arc<dyn (Fn() -> bool) + Send + Sync>;

/// O passo com que a espera pergunta do turno de novo. Cinquenta milésimos: o
/// `Parar` tem de sumir do mapa num piscar, e perguntar custa uma leitura atômica.
pub const PASSO_PARADA: Duration = Duration::from_millis(50);

/// O «párate aí também» que o motor dispara no servidor quando a parada vence.
///
/// Ele existe porque cortar a espera não corta o trabalho do outro lado — e isso
/// foi medido, não suposto (§8 de `docs/melhorias/BANCOS.md`): o `pg_sleep(8)` do
/// Postgres continuou `active` no `pg_stat_activity` por **7,59 s** depois de a
/// ferramenta ter devolvido `pedido cancelado`, e o `sleep(8)` do MySQL fez o
/// mesmo. Fechar o soquete não resolve nesses dois: um backend dormindo só olha a
/// conexão quando acorda, e acorda com o trabalho já feito. O SQL Server é a
/// exceção, e por isso não ganha um destes — lá o que derruba o `WAITFOR` é
/// exatamente o canal fechando (§9).
///
/// É um fechamento sem argumento e sem resultado esperado. A viagem de cancelamento
/// é apartada da que está sendo abandonada — no Postgres é o `CancelToken` que o
/// próprio motorista constrói com o pid e a chave secreta do aperto de mão (o
/// CancelRequest da especificação, que é o que `pg_cancel_backend` faz por dentro);
/// no MySQL é um `KILL QUERY` numa ligação nova, porque o motorista não tem nada.
/// Quem constrói é o motor, na abertura, porque é ele que conhece o protocolo.
///
/// O turno não espera a resposta: o servidor não informa se o cancelamento pegou
/// (a doc do `CancelToken` diz isso com todas as letras), e um endereço mudo não
/// pode segurar a conversa que já desistiu. Por isso o tipo é `Fn()`, e cada motor
/// entrega o pedido a uma tarefa própria.
pub type Corte = Arc<dyn Fn() + Send + Sync>;

/// O «já pode parar» virado futuro, que dorme só entre uma pergunta e outra.
///
/// A primeira leitura acontece **antes** de qualquer tick. Num `select!` enviesado
/// o ramo que devolve `Ready` primeiro fecha os outros sem polí-los, e o primeiro
/// `poll` da viagem é exatamente onde o soquete se abre: ler depois do tick deixa
/// o pedido sair e só depois o derruba. É a mesma linha fora do lugar que a roda de
/// `local/web.rs` mediu contra a rede de verdade e escreveu na §15 de `REDE.md`,
/// com o mutante que sobreviveu ao teste de porta.
pub async fn ate_parada(parada: &Parada) {
    let mut tico = tokio::time::interval(PASSO_PARADA);
    loop {
        if parada() {
            return;
        }
        tico.tick().await;
    }
}

/// Corre a viagem do motor e a parada do turno lado a lado, com a parada ganhando
/// o `poll` empatado. A viagem entra por parâmetro — o mesmo desenho de
/// `mcp::execucao::bloqueante_cancelavel` e de `local::web::correndo_com_parada`
/// (`local/web.rs:831`) — porque é assim que a corrida se confere sem banco: a
/// espera de um servidor mudo é um futuro que nunca acaba, e o corte acontece do
/// mesmo jeito.
///
/// Duplicado do ramo de `local` de propósito, pela mesma razão do alias de `Parada`
/// logo acima: `local` não passa a depender de `bancos`, e `bancos` não passa a
/// depender de `local` por causa de vinte linhas.
///
/// É a disputa sem a metade do servidor: quem tem alça de cancelamento — hoje
/// Postgres e MySQL — chama `correndo_com_corte` com ela, e este fica com o
/// `corte` vazio.
pub async fn correndo_com_parada<T>(
    parada: Option<Parada>,
    viagem: impl std::future::Future<Output = T>,
) -> Result<T> {
    correndo_com_corte(parada, None, viagem).await
}

/// A mesma disputa de `correndo_com_parada` com um passo a mais no ramo que perde:
/// quando a parada vence, o servidor é avisado **antes** de a viagem ser
/// abandonada.
///
/// A ordem não é preciosismo, é o funcionamento. O `select!` enviesado avalia o
/// corpo do ramo vencedor ainda dentro do escopo onde a viagem pendente vive, e é
/// ali que o corte acontece: nenhum motorista é obrigado a ter um soquete vivo
/// quando o pedido de cancelamento sair, mas o futuro da consulta ainda está de pé
/// e nada foi fechado por baixo dele.
pub async fn correndo_com_corte<T>(
    parada: Option<Parada>,
    corte: Option<Corte>,
    viagem: impl std::future::Future<Output = T>,
) -> Result<T> {
    let Some(parada) = parada else {
        return Ok(viagem.await);
    };
    tokio::select! {
        biased;
        _ = ate_parada(&parada) => {
            if let Some(corte) = corte {
                corte();
            }
            bail!(crate::idiomas::tr("erros.pedidoCancelado", &[]));
        }
        feito = viagem => Ok(feito),
    }
}

/// A parada lida fora de qualquer espera, para o motor que não tem futuro a
/// disputar. O Oracle é síncuro: a chamada de rede já começou quando o `Parar`
/// acontece, e o que resta — e é o que ele cumpre — é não começar uma ida nova de
/// um turno cancelado e parar de ler linhas na linha seguinte. Mongo abre o
/// `Client` sem tocar a rede e pergunta aqui, pelo mesmo motivo.
pub fn conferir_parada(parada: &Option<Parada>) -> Result<()> {
    if parada.as_ref().is_some_and(|p| p()) {
        bail!(crate::idiomas::tr("erros.pedidoCancelado", &[]));
    }
    Ok(())
}

/// Drena um cursor assíncrono até o teto de leitura, aparando a linha de barriga.
/// Quem chama entrega o «próximo» em vez do cursor, para que o teto seja medido
/// sem servidor: com uma pilha de mentira que não acaba, o leitor que materializa
/// a tabela inteira antes de aparar puxa tudo e a medida entrega o defeito.
pub async fn colher_ate<T, F, Fut>(mut proximo: F, limite: usize) -> Result<(Vec<T>, bool)>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Option<T>>>,
{
    let teto = teto_de_leitura(limite);
    let mut linhas = Vec::new();
    while linhas.len() < teto {
        let Some(linha) = proximo().await? else {
            break;
        };
        linhas.push(linha);
    }
    Ok(aparar_no_teto(linhas, limite))
}

/// Apara o que veio do cursor no teto e diz se sobrou linha depois dele.
pub fn aparar_no_teto<T>(mut linhas: Vec<T>, limite: usize) -> (Vec<T>, bool) {
    let truncado = linhas.len() > limite;
    if truncado {
        linhas.truncate(limite);
    }
    (linhas, truncado)
}

/// Um agendador para o processo inteiro. O que é episódico aqui é a conexão,
/// nunca o runtime: montar um de uma thread por chamada pagava a criação da
/// thread e do reactor a cada ferramenta, e era dele que o `block_on` de cada
/// motor dependia.
static AGENDADOR: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();

/// Só conta para o teste: quantas vezes o processo de fato montou um runtime.
#[cfg(test)]
pub static AGENDADORES_NASCIDOS: AtomicUsize = AtomicUsize::new(0);

pub fn agendador() -> Result<&'static tokio::runtime::Runtime> {
    AGENDADOR
        .get_or_init(|| {
            // A régua só existe no teste: o que ela mede é quantas vezes o
            // processo montou um runtime, e nada no aplicativo depende disso.
            #[cfg(test)]
            AGENDADORES_NASCIDOS.fetch_add(1, Ordering::SeqCst);
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                // Duas threads: o que mora nelas é tarefa de soquete, que espera
                // em vez de trabalhar, e uma consulta por vez é o que a
                // ferramenta tem em voo.
                .worker_threads(2)
                .thread_name("aether-bancos")
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|detalhe| anyhow!(crate::idiomas::tr("erros.bancoAbrir", &[("detalhe", detalhe)])))
}

/// O que uma consulta devolve: colunas na ordem do banco, linhas como JSON e a
/// medida real da duração. `truncado` diz que o teto de linhas cortou antes do
/// fim — a leitura é limitada, não incompleta por erro.
#[derive(Debug, Clone, PartialEq)]
pub struct Consulta {
    pub colunas: Vec<String>,
    pub linhas: Vec<Vec<Value>>,
    pub truncado: bool,
    pub duracao_ms: u64,
}

#[derive(Debug)]
pub enum ResultadoSql {
    Consulta(Consulta),
    Afetadas(u64),
}

/// As comparações que um filtro aceita. Vêm de palavras que o modelo escreve,
/// nunca de SQL — o motor que as traduz na sintaxe do banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparacao {
    Igual,
    Diferente,
    Maior,
    MaiorIgual,
    Menor,
    MenorIgual,
    Contendo,
}

impl Comparacao {
    pub fn de_rotulo(rotulo: &str) -> Option<Self> {
        match rotulo.trim().to_ascii_lowercase().as_str() {
            "igual" => Some(Self::Igual),
            "diferente" => Some(Self::Diferente),
            "maior" => Some(Self::Maior),
            "maiorigual" => Some(Self::MaiorIgual),
            "menor" => Some(Self::Menor),
            "menorigual" => Some(Self::MenorIgual),
            "contendo" => Some(Self::Contendo),
            _ => None,
        }
    }

    pub fn rotulo(&self) -> &'static str {
        match self {
            Self::Igual => "igual",
            Self::Diferente => "diferente",
            Self::Maior => "maior",
            Self::MaiorIgual => "maiorigual",
            Self::Menor => "menor",
            Self::MenorIgual => "menorigual",
            Self::Contendo => "contendo",
        }
    }
}

/// Separa a direção legada (`"coluna DESC"` / `"coluna ASC"`) sem interpretar
/// SQL. Quando o schema já está na mão, o nome inteiro é conferido primeiro:
/// `status DESC` pode ser uma coluna literal, não um sufixo. Só sem essa
/// correspondência o sufixo é separado. `ordem_desc` vale quando não há sufixo
/// — ou quando o nome inteiro é uma coluna real.
pub fn ordem_de(
    texto: &str,
    ordem_desc: bool,
    schema: Option<&[(String, String)]>,
) -> Result<(String, bool)> {
    let texto = texto.trim();
    if texto.is_empty() {
        bail!(crate::idiomas::tr("erros.bancoOrdemInvalida", &[]));
    }
    if let Some(schema) = schema {
        // Caixa exata primeiro: bancos com identificadores entre aspas podem
        // distinguir nomes que só diferem nela. A busca insensível é o fallback
        // que os motores SQL já usam na conferência de colunas.
        let conhecida = schema
            .iter()
            .find(|(nome, _)| nome == texto)
            .or_else(|| schema.iter().find(|(nome, _)| nome.eq_ignore_ascii_case(texto)));
        if let Some((nome, _)) = conhecida {
            return Ok((nome.clone(), ordem_desc));
        }
    }
    if let Some((coluna, direcao)) = texto.rsplit_once(char::is_whitespace) {
        let coluna = coluna.trim_end();
        if !coluna.is_empty() {
            if direcao.eq_ignore_ascii_case("DESC") {
                return Ok((coluna.to_string(), true));
            }
            if direcao.eq_ignore_ascii_case("ASC") {
                return Ok((coluna.to_string(), false));
            }
        }
    }
    Ok((texto.to_string(), ordem_desc))
}

/// A recusa de identificador carrega o schema que o motor acabou de descobrir.
/// Assim o modelo troca um palpite por um nome real e monta a ordem no formato
/// correto, sem transformar a mensagem em SQL livre.
pub fn erro_coluna_invalida(coluna: &str, colunas: &[(String, String)]) -> anyhow::Error {
    let lista = if colunas.is_empty() {
        crate::idiomas::tr("bancos.semColunas", &[])
    } else {
        colunas
            .iter()
            .map(|(nome, _)| nome.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    anyhow!(crate::idiomas::tr(
        "erros.bancoColunaInexistente",
        &[("coluna", coluna), ("colunas", &lista)]
    ))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condicao {
    pub coluna: String,
    pub comparacao: Comparacao,
    pub valor: Value,
}

/// Um filtro é uma conjunção: todas as condições precisam valer.
pub type Filtro = Vec<Condicao>;

/// O filtro chega do modelo como JSON: `{"col": valor}` para igualdade, ou
/// `{"col": {"op": "maior", "valor": 10}}` para o resto. Tudo o que não é isso
/// é recusado, não interpretado.
pub fn filtro_de(json: Option<&Value>) -> Result<Filtro> {
    let Some(json) = json else {
        return Ok(Vec::new());
    };
    let mapa = json
        .as_object()
        .ok_or_else(|| anyhow!(crate::idiomas::tr("erros.filtroInvalido", &[])))?;
    let mut filtro = Vec::new();
    for (coluna, condicao) in mapa {
        let (comparacao, valor) = match condicao {
            Value::Object(objeto) if objeto.contains_key("op") => {
                // O envelope tem exatamente `op`, ou `op` + `valor`. Chave
                // sobrando não é comparação: seria o aplicativo escolher um
                // significado para um JSON que o modelo inventou.
                let sem_valor = objeto.len() == 1;
                let com_valor = objeto.len() == 2 && objeto.contains_key("valor");
                if !sem_valor && !com_valor {
                    bail!(crate::idiomas::tr("erros.filtroInvalido", &[]));
                }
                let Some(Value::String(rotulo)) = objeto.get("op") else {
                    bail!(crate::idiomas::tr("erros.filtroInvalido", &[]));
                };
                let comparacao = Comparacao::de_rotulo(rotulo).ok_or_else(|| {
                    anyhow!(crate::idiomas::tr(
                        "erros.filtroComparacao",
                        &[("op", rotulo)]
                    ))
                })?;
                let valor = if com_valor {
                    objeto.get("valor").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                };
                (comparacao, valor)
            }
            // Sem `op` há duas leituras possíveis, e elas divergem por uma chave:
            // `{"a":1}` é um subdocumento comparado por igualdade, enquanto o
            // `{"valor":10}` sozinho é o envelope que perdeu o operador — virar
            // igualdade contra um objeto seria responder outra pergunta.
            Value::Object(objeto)
                if objeto.len() == 1 && objeto.contains_key("valor") =>
            {
                bail!(crate::idiomas::tr("erros.filtroInvalido", &[]));
            }
            outro => (Comparacao::Igual, outro.clone()),
        };
        filtro.push(Condicao {
            coluna: coluna.clone(),
            comparacao,
            valor,
        });
    }
    Ok(filtro)
}

pub fn filtro_vazio(filtro: &Filtro) -> bool {
    filtro.is_empty()
}

/// Mede de verdade o que uma consulta levou — o mesmo número vai ao cartão.
pub struct Cronometro {
    inicio: Instant,
}

impl Cronometro {
    pub fn agora() -> Self {
        Self { inicio: Instant::now() }
    }

    pub fn ms(&self) -> u64 {
        self.inicio.elapsed().as_millis() as u64
    }
}

/// O que o conector promete ao modelo, em qualquer família de banco. Síncrono
/// de propósito: quem chama roda numa tarefa bloqueante.
pub trait Motor: Send {
    /// Todas as tabelas (ou coleções) que o banco tem — a lista que a tela usa
    /// para o dono escolher o que expor. Não confere política: política é
    /// trabalho do conector, o motor vê o banco inteiro.
    fn fontes(&mut self) -> Result<Vec<String>>;

    /// Colunas e o tipo que o banco declara, na ordem delas.
    fn colunas(&mut self, fonte: &str) -> Result<Vec<(String, String)>>;

    /// `ordem` leva o texto cru e a direção separada. O motor resolve o sufixo
    /// só depois de carregar o schema, sem outra viagem ao banco.
    fn consultar(
        &mut self,
        fonte: &str,
        colunas: &[String],
        filtro: &Filtro,
        ordem: Option<(&str, bool)>,
        limite: usize,
    ) -> Result<Consulta>;

    fn contar(&mut self, fonte: &str, filtro: &Filtro) -> Result<u64>;

    fn inserir(&mut self, fonte: &str, valores: &Map<String, Value>) -> Result<u64>;

    fn atualizar(&mut self, fonte: &str, valores: &Map<String, Value>, filtro: &Filtro)
    -> Result<u64>;

    fn apagar(&mut self, fonte: &str, filtro: &Filtro) -> Result<u64>;

    /// A declaração escrita pelo modelo, só quando a conexão tem SQL livre.
    /// Uma declaração que devolve linhas volta como consulta; as outras voltam
    /// com o número de linhas afetadas que o banco reportou.
    fn sql(&mut self, declaracao: &str, limite: usize) -> Result<ResultadoSql>;
}

/// Abre a conexão no motor da família com a alça da operação que a ferramenta
/// vai fazer. Uma conexão por chamada: ferramentas de banco são episódicas, e
/// não deixar soquete vivo é mais barato que geri-lo — o que não é episódico é
/// o agendador, e ele nasce uma vez no processo.
///
/// A operação só tem efeito onde o motor pode escolhê-la: no SQLite a alça de
/// leitura fecha a escrita no arquivo. Nos de rede a política já foi conferida
/// antes de abrir, e o que vale para todos é o prazo.
/// O único ponto onde um motor é construído. Cada motor cuida do próprio
/// agendador — o do Mongo monta uma tarefa já na construção, os outros só na
/// primeira ida —, então abrir não precisa de contexto assíncrono aqui.
///
/// A `parada` do turno desce com a conexão e cada motor a obedece do jeito que o
/// driver dele permite: os quatro assíncronos disputam a viagem (a abertura do
/// canal inclusa) no `select!` de `correndo_com_parada` — ou de
/// `correndo_com_corte`, nos dois que têm alça para avisar o servidor; o arquivo é
/// olhado pelo `progress_handler`; o Oracle, síncuro, é lido antes de cada chamada
/// e entre cada linha. Os testes são por motor, offline, e o que eles não alcançam
/// está dito no doc-comment de `Parada`.
pub fn abrir_para(
    conexao: &Conexao,
    operacao: Operacao,
    parada: Option<Parada>,
) -> Result<Box<dyn Motor>> {
    // A escolha do provedor de criptografia é do processo, e tinha de ser feita
    // antes de qualquer motorista: com `ring` e `aws-lc-rs` compilados no mesmo
    // binário, o `rustls` não decide sozinho — ele panica na primeira conexão
    // cifrada. Medido contra um MySQL vivo com a marca de TLS ligada: o pânico era
    // «Could not automatically determine the process-level CryptoProvider», e o
    // dono via o turno morrer em vez de ler uma recusa. Aqui, e não em cada
    // motor, porque é o único ponto por onde os seis passam.
    tls::instalar_provedor();
    abrir_no_agendador(conexao, operacao, parada)
}

fn abrir_no_agendador(
    conexao: &Conexao,
    operacao: Operacao,
    parada: Option<Parada>,
) -> Result<Box<dyn Motor>> {
    match conexao.tipo {
        super::config::Tipo::Sqlite => {
            Ok(Box::new(sqlite::Sqlite::abrir(conexao, operacao, parada.clone())?))
        }
        super::config::Tipo::Postgres => {
            Ok(Box::new(postgres::Postgres::abrir(conexao, parada.clone())?))
        }
        super::config::Tipo::Mysql => Ok(Box::new(mysql::Mysql::abrir(conexao, parada.clone())?)),
        super::config::Tipo::Mssql => Ok(Box::new(mssql::Mssql::abrir(conexao, parada.clone())?)),
        super::config::Tipo::Mongo => Ok(Box::new(mongo::Mongo::abrir(conexao, parada.clone())?)),
        super::config::Tipo::Oracle => Ok(Box::new(oracle::Oracle::abrir(conexao, parada.clone())?)),
    }
}

/// A alça cheia, de quem abre sem declarar a operação — hoje só o editor de
/// conexão, que lista tabelas antes de a política existir. Toda ferramenta do
/// cadastro passa por `abrir_para`.
pub fn abrir(conexao: &Conexao) -> Result<Box<dyn Motor>> {
    abrir_para(conexao, Operacao::Atualizar, None)
}

pub mod mongo;
pub mod mssql;
pub mod mysql;
pub mod oracle;
pub mod postgres;
pub mod sqlite;
/// O aperto de mão TLS em Rust puro, para o motor que o driver não traz.
pub mod tls;
/// A sonda viva: os motores contra um servidor de verdade. Só existe em teste —
/// cada teste é `#[ignore]` e pede as variáveis do próprio motor no ambiente.
#[cfg(test)]
mod vivo;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A compatibilidade tira só a direção final: o nome continua sendo um
    /// identificador para o motor conferir no schema, nunca uma cláusula SQL.
    #[test]
    fn a_ordem_legada_se_separa_em_coluna_e_direcao() {
        for (entrada, desc, coluna, direcao) in [
            ("qt_venda", true, "qt_venda", true),
            ("qt_venda", false, "qt_venda", false),
            ("qt_venda DESC", false, "qt_venda", true),
            ("qt_venda ASC", true, "qt_venda", false),
            (" qt_venda \t dEsC ", true, "qt_venda", true),
            ("QT_VENDA asc", false, "QT_VENDA", false),
        ] {
            assert_eq!(
                ordem_de(entrada, desc, None).unwrap(),
                (coluna.to_string(), direcao)
            );
        }
    }

    /// O parser não tenta adivinhar expressões ou várias colunas: deixa o texto
    /// intacto para a validação real do motor recusar com as colunas conhecidas.
    #[test]
    fn o_parser_nao_transforma_sql_em_identificador() {
        for (entrada, coluna) in [
            ("ORDER BY qt_venda", "ORDER BY qt_venda"),
            ("qt_venda, id", "qt_venda, id"),
            ("qt_venda + 1", "qt_venda + 1"),
            ("qt_venda DESC, id ASC", "qt_venda DESC, id"),
            ("qt_venda; DROP TABLE vendas", "qt_venda; DROP TABLE vendas"),
            (
                "qt_venda DESC; DROP TABLE vendas",
                "qt_venda DESC; DROP TABLE vendas",
            ),
        ] {
            assert_eq!(ordem_de(entrada, false, None).unwrap().0, coluna);
        }
        assert!(ordem_de("   ", false, None).is_err());
    }

    /// O schema vem antes da compatibilidade: quando as duas colunas existem,
    /// `status DESC` é o nome literal e `ordemDesc` escolhe sua direção.
    #[test]
    fn a_coluna_literal_com_sufixo_so_e_desmontada_sem_schema_correspondente() {
        let schema = vec![
            ("status".to_string(), "text".to_string()),
            ("status DESC".to_string(), "text".to_string()),
        ];
        for (entrada, desc, coluna, direcao) in [
            ("status DESC", false, "status DESC", false),
            ("status DESC", true, "status DESC", true),
            ("STATUS DESC", false, "status DESC", false),
            ("status ASC", true, "status", false),
            ("status", true, "status", true),
        ] {
            assert_eq!(
                ordem_de(entrada, desc, Some(&schema)).unwrap(),
                (coluna.to_string(), direcao),
                "{entrada} com ordemDesc={desc}"
            );
        }
        assert_eq!(
            ordem_de("status DESC", false, None).unwrap(),
            ("status".to_string(), true),
            "sem schema, a compatibilidade continua separando o sufixo"
        );
    }

    /// O envelope documentado carrega operador e valor; objetos comuns continuam
    /// sendo igualdade, e envelope malformado não degenera em subdocumento.
    #[test]
    fn o_filtro_aceita_op_e_valor_sem_afrouxar_a_validacao() {
        let filtro = filtro_de(Some(&json!({
            "saldo": { "op": "maior", "valor": 10 },
            "nome": { "op": "contendo", "valor": "a" },
            "documento": { "a": 1 },
            "metadados": { "valor": 1, "x": 2 },
        })))
        .unwrap();
        assert_eq!(filtro.len(), 4);
        assert_eq!(filtro[0].coluna, "saldo");
        assert_eq!(filtro[0].comparacao, Comparacao::Maior);
        assert_eq!(filtro[0].valor, json!(10));
        assert_eq!(filtro[1].comparacao, Comparacao::Contendo);
        assert_eq!(filtro[1].valor, json!("a"));
        assert_eq!(filtro[2].comparacao, Comparacao::Igual);
        assert_eq!(filtro[2].valor, json!({ "a": 1 }));
        assert_eq!(filtro[3].comparacao, Comparacao::Igual);
        assert_eq!(filtro[3].valor, json!({ "valor": 1, "x": 2 }));

        for invalido in [
            json!([]),
            json!({ "saldo": { "valor": 10 } }),
            json!({ "saldo": { "op": 1, "valor": 10 } }),
            json!({ "saldo": { "op": "maior", "valor": 10, "extra": 1 } }),
            json!({ "saldo": { "op": "maior", "outro": 10 } }),
        ] {
            assert!(filtro_de(Some(&invalido)).is_err(), "{invalido}");
        }
        let erro = filtro_de(Some(&json!({ "saldo": { "op": "desconhecida", "valor": 10 } })))
            .unwrap_err()
            .to_string();
        assert!(erro.contains("desconhecida"), "{erro}");

        // Compatibilidade anterior: operador sem valor continuava sendo nulo.
        let antigo = filtro_de(Some(&json!({ "saldo": { "op": "igual" } }))).unwrap();
        assert_eq!(antigo[0].comparacao, Comparacao::Igual);
        assert_eq!(antigo[0].valor, Value::Null);
    }

    #[test]
    fn o_erro_de_coluna_lista_o_schema_e_explica_a_ordem() {
        let schema = vec![
            ("id".to_string(), "integer".to_string()),
            ("qt_venda".to_string(), "integer".to_string()),
        ];
        let erro = erro_coluna_invalida("qt_venda DESC", &schema).to_string();
        for trecho in [
            "qt_venda DESC",
            "id",
            "qt_venda",
            "ordem",
            "ordemDesc",
            "bancos_colunas",
        ] {
            assert!(erro.contains(trecho), "{erro}");
        }
    }

    /// O teto é `limite + 1` e não `limite`: a linha extra é a única prova de
    /// que a leitura parou no teto em vez de parar no fim do banco.
    #[test]
    fn o_teto_de_leitura_deixa_uma_linha_de_barriga() {
        assert_eq!(teto_de_leitura(0), 1, "limite zero ainda pergunta se havia linha");
        assert_eq!(teto_de_leitura(200), 201, "o teto do cadastro mais a prova do corte");
        assert_eq!(
            teto_de_leitura(usize::MAX),
            usize::MAX,
            "somar sem estourar: teto estourado leria o banco inteiro"
        );
    }

    /// aparar_no_teto é o corte que os seis motores partilham — um `>` virado
    /// `<` num deles diria «truncado» numa leitura que coube inteira.
    #[test]
    fn aparar_no_teto_corta_e_diz_se_sobrou() {
        assert_eq!(aparar_no_teto(vec![1, 2], 2), (vec![1, 2], false));
        assert_eq!(aparar_no_teto(vec![1, 2, 3], 2), (vec![1, 2], true));
        assert_eq!(aparar_no_teto(Vec::<u8>::new(), 5), (Vec::new(), false));
    }

    /// O prazo é do dono, conexão por conexão: sem número no cadastro, nenhum
    /// prazo entra na ficha nem na declaração; com número, ele vale, e a espera
    /// do cliente fica um segundo acima para o erro que chega primeiro ser o do
    /// banco.
    #[test]
    fn o_prazo_e_o_do_cadastro_e_nunca_um_numero_fixo() {
        let sem_prazo = crate::bancos::config::conexao_de_teste(crate::bancos::config::Tipo::Postgres);
        assert_eq!(prazo_de(&sem_prazo), None);
        assert_eq!(prazo_em_ms(&sem_prazo), None, "sem prazo, nada vai ao servidor");
        assert_eq!(prazo_de_espera(None), None);

        let mut com_prazo =
            crate::bancos::config::conexao_de_teste(crate::bancos::config::Tipo::Postgres);
        com_prazo.prazo_segundos = Some(30);
        assert_eq!(prazo_de(&com_prazo), Some(Duration::from_secs(30)));
        assert_eq!(prazo_em_ms(&com_prazo), Some(30_000), "o texto que vai ao servidor é em ms");
        assert_eq!(
            prazo_de_espera(prazo_de(&com_prazo)),
            Some(Duration::from_secs(31)),
            "o cliente espera um segundo mais que o servidor"
        );
    }

    /// O erro do motorista chega em camadas, e a de cima não diz nada a quem vai
    /// consertar: no `tokio_postgres` ela é literalmente `db error`. Medido
    /// contra um Postgres vivo com o prazo de 1 s no cadastro — a frase que
    /// chegava ao modelo era `o banco recusou a operação: db error`, e o
    /// `canceling statement due to statement timeout` do servidor morria na
    /// causa que ninguém lia.
    #[test]
    fn a_cadeia_do_motor_desce_ate_o_servidor() {
        #[derive(Debug)]
        struct Camada {
            rotulo: &'static str,
            abaixo: Option<Box<dyn std::error::Error + Send + Sync>>,
        }
        impl std::fmt::Display for Camada {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.rotulo)
            }
        }
        impl std::error::Error for Camada {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.abaixo
                    .as_ref()
                    .map(|c| &**c as &(dyn std::error::Error + 'static))
            }
        }
        let fundo = Camada { rotulo: "ERROR: canceling statement due to statement timeout", abaixo: None };
        let meio = Camada { rotulo: "error performing statement", abaixo: Some(Box::new(fundo)) };
        let cima = Camada { rotulo: "db error", abaixo: Some(Box::new(meio)) };
        assert_eq!(
            detalhe_de(&cima),
            "db error: error performing statement: ERROR: canceling statement due to statement timeout",
            "parar no primeiro degrau é o defeito que esta régua pega"
        );
        let sem_causa = Camada { rotulo: "db error", abaixo: None };
        assert_eq!(detalhe_de(&sem_causa), "db error", "sem causa não há dois-pontos sobrando");
    }

    /// O provedor de criptografia é escolhido no ponto por onde os seis motores
    /// passam. Medido contra um MySQL vivo com a marca de TLS ligada: o `rustls`
    /// panicava com «Could not automatically determine the process-level
    /// CryptoProvider», porque `ring` e `aws-lc-rs` estão os dois no binário e o
    /// motorista do MySQL não escolhe um. Pânico não é recusa: o turno morria em
    /// vez de dizer ao dono que o certificado não fecha.
    ///
    /// A régua é o texto do próprio arquivo — `install_default` é um estático do
    /// processo, e uma suíte que já o instalou por outro caminho não consegue
    /// desinstalá-lo para conferir o contrário. E o que ela pede é uma **linha de
    /// código**, não a palavra: o primeiro mutante que passei aqui comentou a
    /// chamada, um `contains` ingênuo achou a agulha no comentário e devolveu
    /// verde — a régua mais perigosa é a que fica verde quando o defeito volta.
    /// Comentar a chamada é o defeito, então ela tem de sumir de uma linha que não
    /// começa por duas barras, e antes da linha que entra no motor (o «antes» do
    /// nome).
    #[test]
    fn abrir_para_escolhe_o_provedor_antes_de_entrar_no_motor() {
        let agulha = ["instalar_", "provedor"].concat();
        let corpo = include_str!("mod.rs")
            .split("pub fn abrir_para(")
            .nth(1)
            .and_then(|depois| depois.split("\n}").next())
            .expect("abrir_para existe neste arquivo");
        let mut escolha = None;
        let mut ida = None;
        for (numero, linha) in corpo.lines().enumerate() {
            if linha.trim_start().starts_with("//") {
                continue;
            }
            if escolha.is_none() && linha.contains(&agulha) {
                escolha = Some(numero);
            }
            if ida.is_none() && linha.contains("abrir_no_agendador") {
                ida = Some(numero);
            }
        }
        let escolha = escolha.expect(
            "nenhum motor escolhe o provedor antes de tocar a rede: o pânico do \
             rustls volta no dia em que alguém ligar o TLS de um cadastro",
        );
        let ida = ida.expect("abrir_para entra no motor por abrir_no_agendador");
        assert!(
            escolha < ida,
            "a escolha do provedor vem depois de entrar no motor (linha {escolha} > {ida}): \
             a primeira conexão cifrada já panicou antes de ela acontecer"
        );
    }

    /// A peça que era montada a cada chamada nasce uma vez só por processo, e é
    /// a mesma para todos os motores de rede.
    #[test]
    fn o_agendador_nasce_uma_vez_para_o_processo_inteiro() {
        let primeira = agendador().expect("o agendador nasce");
        for _ in 0..8 {
            let outra = agendador().expect("o agendador nasce");
            assert!(
                std::ptr::eq(primeira, outra),
                "cada chamada reconstroi o runtime, que é justamente o defeito"
            );
        }
        assert_eq!(
            AGENDADORES_NASCIDOS.load(Ordering::SeqCst),
            1,
            "o processo montou {} agendadores: um por chamada é o defeito que era",
            AGENDADORES_NASCIDOS.load(Ordering::SeqCst)
        );
        assert!(
            matches!(primeira.handle().runtime_flavor(), tokio::runtime::RuntimeFlavor::MultiThread),
            "com uma thread só, o driver da conexão e a consulta disputam o mesmo fio"
        );
    }
}
