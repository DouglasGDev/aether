//! O motor MySQL/MariaDB: protocolo de texto nativo, sem cliente instalado.
//!
//! O MySQL é coerção antes de rigor: uma comparação entre coluna inteira e
//! parâmetro textual converte sozinha, então os valores chegam tipados pelo
//! que o JSON diz (Int, Double, Bytes, NULL) e o banco decide a conversão.
//! Identificadores, ao contrário, não têm coerção — tabela e coluna são
//! conferidos contra `information_schema` antes de entrar entre crases. O
//! driver é assíncrono: a conexão é da chamada, mas o agendador é do processo —
//! ver `super::agendador`.

use anyhow::{Result, anyhow, bail};
use mysql_async::prelude::*;
use serde_json::{Map, Value};
use std::sync::Arc;

use super::{
    Comparacao, Consulta, Corte, Cronometro, Filtro, Motor, Parada, ResultadoSql, aparar_no_teto,
    correndo_com_corte, erro_coluna_invalida, erro_de_prazo, ordem_de, teto_de_leitura,
};
use crate::bancos::config::Conexao;
use crate::idiomas::tr;

pub struct Mysql {
    runtime: &'static tokio::runtime::Runtime,
    conexao: mysql_async::Conn,
    /// O prazo que o dono pediu nesta conexão; `None` é sem prazo.
    prazo: Option<std::time::Duration>,
    /// O «já pode parar» de quem abriu; `None` é a chamada de ninguém que pare.
    parada: Option<Parada>,
    /// O «párate aí também» desta conexão: um `KILL QUERY` na ligação apartada.
    corte: Option<Corte>,
}

fn citado(nome: &str) -> String {
    format!("`{}`", nome.replace('`', "``"))
}

fn conferir_coluna(coluna: &str, conhecidas: &[(String, String)]) -> Result<(String, String)> {
    conhecidas
        .iter()
        .find(|(nome, _)| nome.eq_ignore_ascii_case(coluna))
        .cloned()
        .ok_or_else(|| erro_coluna_invalida(coluna, conhecidas))
}

/// Um valor do banco virando JSON: o protocolo de texto traz bytes, e as datas
/// vêm como texto — nada é convertido às cegas, cada variante diz o que é.
fn para_json(valor: &mysql_async::Value) -> Value {
    match valor {
        mysql_async::Value::NULL => Value::Null,
        mysql_async::Value::Bytes(b) => Value::String(String::from_utf8_lossy(b).into_owned()),
        mysql_async::Value::Int(i) => Value::Number((*i).into()),
        mysql_async::Value::UInt(u) => Value::Number((*u).into()),
        mysql_async::Value::Float(f) => serde_json::Number::from_f64(*f as f64)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        mysql_async::Value::Double(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        mysql_async::Value::Date(ano, mes, dia, hora, minuto, segundo, micros) => Value::String(
            format!("{ano:04}-{mes:02}-{dia:02} {hora:02}:{minuto:02}:{segundo:02}.{micros:06}"),
        ),
        mysql_async::Value::Time(negativo, dias, horas, minutos, segundos, micros) => {
            Value::String(format!(
                "{}{} {:02}:{:02}:{:02}.{:06}",
                if *negativo { "-" } else { "" },
                dias,
                horas,
                minutos,
                segundos,
                micros
            ))
        }
    }
}

/// Um valor do JSON virando parâmetro tipado. Booleano é 0/1: o MySQL não tem
/// tipo booleano, e "true" textual compararia como 0 — falso em toda linha.
fn para_mysql(valor: &Value) -> mysql_async::Value {
    match valor {
        Value::Null => mysql_async::Value::NULL,
        Value::Bool(b) => mysql_async::Value::Int(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => mysql_async::Value::Int(i),
            None => mysql_async::Value::Double(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(texto) => mysql_async::Value::Bytes(texto.clone().into_bytes()),
        // Objetos e listas entram como texto JSON: é o que uma coluna JSON
        // aceita, e o que o banco recusa honestamente quando não aceita.
        outro => mysql_async::Value::Bytes(outro.to_string().into_bytes()),
    }
}

fn valor_para_texto(valor: &Value) -> Result<String> {
    match valor {
        Value::String(texto) => Ok(texto.clone()),
        Value::Number(numero) => Ok(numero.to_string()),
        Value::Bool(b) => Ok(if *b { "true".into() } else { "false".into() }),
        Value::Object(_) | Value::Array(_) => Ok(valor.to_string()),
        Value::Null => bail!(tr("erros.filtroValorInvalido", &[])),
    }
}

fn params_posicionais(params: &[mysql_async::Value]) -> mysql_async::Params {
    if params.is_empty() {
        mysql_async::Params::Empty
    } else {
        mysql_async::Params::Positional(params.to_vec())
    }
}

fn texto_de(linha: &mysql_async::Row, indice: usize) -> Option<String> {
    match linha.as_ref(indice) {
        Some(mysql_async::Value::Bytes(b)) => Some(String::from_utf8_lossy(b).into_owned()),
        _ => None,
    }
}

fn contagem_de(linha: &mysql_async::Row) -> u64 {
    match linha.as_ref(0) {
        Some(mysql_async::Value::Int(i)) => (*i).max(0) as u64,
        Some(mysql_async::Value::UInt(u)) => *u,
        _ => 0,
    }
}

/// A ida única ao catálogo de uma fonte: a tabela conferida e as colunas dela,
/// na ordem e com o nome que o próprio banco grafa. `LOWER(...) = LOWER(?)` é o
/// que fazia a conferência da lista ser insensível, sem trazer a lista inteira.
const ESQUEMA_SQL: &str = "SELECT t.table_name, c.column_name, c.data_type \
     FROM information_schema.tables AS t \
     JOIN information_schema.columns AS c \
       ON c.table_schema = t.table_schema AND c.table_name = t.table_name \
     WHERE t.table_schema = DATABASE() AND t.table_type = 'BASE TABLE' \
       AND LOWER(t.table_name) = LOWER(?) \
     ORDER BY c.ordinal_position";

/// As tabelas do banco atual, para a lista que o dono escolhe — uma viagem só,
/// e `bancos_tabelas` não descreve coluna nenhuma delas.
const FONTES_SQL: &str = "SELECT table_name FROM information_schema.tables \
     WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' \
     ORDER BY table_name";

/// O WHERE em SQL, com marcas `?` e os parâmetros na ordem.
fn onde_sql(
    filtro: &Filtro,
    colunas: &[(String, String)],
    params: &mut Vec<mysql_async::Value>,
) -> Result<String> {
    let mut partes = Vec::new();
    for condicao in filtro {
        let (nome, _) = conferir_coluna(&condicao.coluna, colunas)?;
        let citada = citado(&nome);
        // Nulo compara com IS NULL / IS NOT NULL, não com operador.
        if condicao.valor.is_null() {
            match condicao.comparacao {
                Comparacao::Igual => partes.push(format!("{citada} IS NULL")),
                Comparacao::Diferente => partes.push(format!("{citada} IS NOT NULL")),
                _ => bail!(tr("erros.filtroNuloSemComparacao", &[])),
            }
            continue;
        }
        if matches!(condicao.comparacao, Comparacao::Contendo) {
            // "contendo" é LIKE com o valor escapado: o que o modelo escreveu
            // é literal, não padrão que ele improvisa. A barra invertida é o
            // escape padrão do LIKE no MySQL, então não há cláusula ESCAPE.
            let cru = valor_para_texto(&condicao.valor)?;
            let escapado = cru
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            params.push(mysql_async::Value::Bytes(format!("%{escapado}%").into_bytes()));
            partes.push(format!("{citada} LIKE ?"));
            continue;
        }
        let operador = match condicao.comparacao {
            Comparacao::Igual => "=",
            Comparacao::Diferente => "<>",
            Comparacao::Maior => ">",
            Comparacao::MaiorIgual => ">=",
            Comparacao::Menor => "<",
            Comparacao::MenorIgual => "<=",
            Comparacao::Contendo => unreachable!("conferido acima"),
        };
        params.push(para_mysql(&condicao.valor));
        partes.push(format!("{citada} {operador} ?"));
    }
    if partes.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!(" WHERE {}", partes.join(" AND ")))
    }
}

/// O SELECT de uma leitura, com o teto escrito: `limite + 1`, porque a linha de
/// barriga é a única prova de que o corte foi por limite e não fim do banco.
fn leitura_sql(citadas: &str, fonte: &str, onde: &str, ordenar: &str, limite: usize) -> String {
    format!(
        "SELECT {citadas} FROM {fonte}{onde}{ordenar} LIMIT {}",
        teto_de_leitura(limite)
    )
}

/// A ficha de abertura, separada da ligação para que se leia o que ela pede ao
/// servidor sem tocar a rede.
fn opcoes_de(conexao: &Conexao, senha: &str) -> mysql_async::OptsBuilder {
    let mut construtor = mysql_async::OptsBuilder::default()
        .ip_or_hostname(conexao.host.trim())
        .tcp_port(conexao.porta_efetiva())
        .db_name(Some(conexao.banco.trim()));
    if !conexao.usuario.trim().is_empty() {
        construtor = construtor.user(Some(conexao.usuario.trim()));
    }
    if !senha.is_empty() {
        construtor = construtor.pass(Some(senha));
    }
    if conexao.tls_verificado {
        construtor = construtor.ssl_opts(ssl_do_dono());
    }
    construtor
}

/// O canal cifrado do MySQL. A conferência do nome fica ligada: é o host
/// cadastrado que vai no SNI e no certificado. Com a marca desligada não há
/// `SslOpts` nenhum, e o driver abre em texto puro — escolha do dono, dita no
/// chip da lista.
fn ssl_do_dono() -> mysql_async::SslOpts {
    // Uma decisão, e uma só: as raízes do Windows ou as embutidas do driver.
    //
    // O caminho fino — `with_root_certs` com as raízes do repositório — não é
    // alcançável de fora do crate: o `PathOrBuf` que ele pede não é reexportado
    // e o módulo `opts` é privado. O que é público é `disable_built_in_roots`,
    // e é ele que decide de onde vêm as raízes: com `false`, o driver usa o
    // pacote Mozilla embutido (`webpki-roots`). Uma CA da rede local, portanto,
    // só é aceita com a marca de TLS desligada no cadastro — e aí não há canal
    // cifrado nenhum. Está escrito no documento e dito na tela.
    mysql_async::SslOpts::default().with_disable_built_in_roots(false)
}

/// A espera com o prazo do dono — e com o «já pode parar» de quem chamou. Sem
/// prazo nenhum quando ele não escreveu um. O `timeout` nasce DENTRO do
/// `block_on`: o `Sleep` do prazo não se constrói fora de um agendador.
///
/// Os dois não são a mesma coisa, e a diferença é o que o dono vê: o prazo é um
/// número que ele escolheu no cadastro e vence sozinho; a parada não tem número,
/// vence porque a conversa virou a página, e por isso atropela o prazo — uma
/// consulta cortada por `Parar` devolve «pedido cancelado», não «tempo esgotado».
fn esperar_prazo<T>(
    runtime: &'static tokio::runtime::Runtime,
    prazo: Option<std::time::Duration>,
    parada: Option<Parada>,
    corte: Option<Corte>,
    futuro: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    runtime.block_on(correndo_com_corte(parada, corte, async move {
        match prazo {
            Some(prazo) => tokio::time::timeout(prazo, futuro)
                .await
                .map_err(|_| erro_de_prazo(prazo))?,
            None => futuro.await,
        }
    }))?
}

/// O «párate aí» do MySQL, escrito na língua do banco.
///
/// O motorista não tem cancelamento nenhum — não há `cancel()` num `Conn` nem
/// packet de attention no protocolo —, e a consulta em voo ocupa justamente a
/// ligação que poderia pedi-la. Então o pedido sai numa **conexão apartada**: o
/// `KILL QUERY` interrompe o statement e deixa a sessão de pé, que é o que se quer
/// de quem ainda tem a própria conexão aberta do outro lado do `Parar`.
///
/// O número é o `id()` que o servidor devolveu no aperto de mão daquela ligação —
/// um `u32` que veio do banco, não texto digitado por ninguém —, então ele pode ir
/// escrito na declaração sem abrir o caminho que a regra de valores fechou.
fn corte_de(
    runtime: &'static tokio::runtime::Runtime,
    ficha: mysql_async::OptsBuilder,
    thread: u32,
) -> Corte {
    Arc::new(move || {
        let (ficha, alvo) = (ficha.clone(), thread);
        runtime.spawn(async move {
            // Uma ligação nova custa um aperto de mão, e o pedido não pode segurar
            // a conversa que já desistiu: com o endereço mudo, cinco segundos é o
            // teto daqui — e o corte do turno já aconteceu, isto é o extra.
            let tentativa = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                mysql_async::Conn::new(ficha),
            )
            .await;
            let Ok(Ok(mut outra)) = tentativa else { return };
            let _ = outra.query_drop(format!("KILL QUERY {alvo}")).await;
        });
    })
}

fn esperar<T>(
    runtime: &'static tokio::runtime::Runtime,
    parada: Option<Parada>,
    futuro: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    esperar_prazo(runtime, None, parada, None, futuro)
}

impl Mysql {
    pub fn abrir(conexao: &Conexao, parada: Option<Parada>) -> Result<Self> {
        conferir_canal(conexao)?;
        let senha = conexao.senha()?;
        let runtime = super::agendador()?;
        let prazo = super::prazo_de(conexao);
        let ficha = opcoes_de(conexao, senha.as_str());
        // A parada vale na abertura: um host que não responde deixava o `Conn::new`
        // na mão do sistema operacional, e era ali que o `Parar` mais esperava.
        let conexao = esperar(
            runtime,
            parada.clone(),
            async { mysql_async::Conn::new(ficha.clone()).await.map_err(erro_abrir) },
        )?;
        // A alça de cancelamento nasce com a conexão porque é o aperto de mão que
        // traz o `id()` do servidor — sem ele não há como dizer qual consulta matar.
        let corte = corte_de(runtime, ficha, conexao.id());
        Ok(Self { runtime, conexao, prazo, parada, corte: Some(corte) })
    }

    /// As linhas de uma declaração, no máximo até o teto e no máximo até o prazo
    /// que o dono pediu (nenhum, se ele não pediu).
    fn linhas_ate(
        &mut self,
        sql: &str,
        params: mysql_async::Params,
        teto: usize,
    ) -> Result<Vec<mysql_async::Row>> {
        esperar_prazo(
            self.runtime,
            self.prazo,
            self.parada.clone(),
            self.corte.clone(),
            async {
            let mut resultado = self.conexao.exec_iter(sql, params).await.map_err(erro)?;
            let mut linhas = Vec::new();
            // O teto está no laço e não só no `LIMIT`: o que materializa o
            // resultado todo antes de aparar puxa o banco inteiro quando o
            // servidor devolve mais do que foi pedido.
            while linhas.len() < teto {
                let Some(linha) = resultado.next().await.map_err(erro)? else {
                    break;
                };
                linhas.push(linha);
            }
            Ok(linhas)
        })
    }

    /// O catálogo é do tamanho do esquema, não do tamanho de uma tabela: as
    /// declarações dele vêm inteiras, e o que não vem inteiro é o dado de dono.
    fn catalogo(&mut self, sql: &str, params: mysql_async::Params) -> Result<Vec<mysql_async::Row>> {
        self.linhas_ate(sql, params, usize::MAX)
    }

    /// Uma escrita, com o número de linhas que o banco reportou. Cai sob o mesmo
    /// prazo da leitura: escrita pendurada custa a conversa tanto quanto.
    fn escrita(&mut self, sql: &str, params: mysql_async::Params) -> Result<u64> {
        esperar_prazo(
            self.runtime,
            self.prazo,
            self.parada.clone(),
            self.corte.clone(),
            async {
            let resultado = self.conexao.exec_iter(sql, params).await.map_err(erro)?;
            Ok(resultado.affected_rows())
        })
    }

    /// A única ida ao catálogo que uma leitura precisa: a fonte conferida e as
    /// colunas dela, juntas. Antes eram quatro declarações — a lista de tabelas,
    /// a lista de tabelas de novo dentro de `colunas`, as colunas, e o dado.
    fn esquema_de(&mut self, fonte: &str) -> Result<(String, Vec<(String, String)>)> {
        let linhas = self.catalogo(
            ESQUEMA_SQL,
            params_posicionais(&[mysql_async::Value::Bytes(fonte.trim().to_string().into_bytes())]),
        )?;
        let Some(primeira) = linhas.first() else {
            return Err(anyhow!(tr("erros.bancoFonteInexistente", &[("fonte", fonte)])));
        };
        let conferida = texto_de(primeira, 0).unwrap_or_default();
        let mut esquema = Vec::with_capacity(linhas.len());
        for linha in &linhas {
            let Some(nome) = texto_de(linha, 1) else {
                continue;
            };
            esquema.push((nome, texto_de(linha, 2).unwrap_or_default()));
        }
        Ok((conferida, esquema))
    }
}

impl Motor for Mysql {
    fn fontes(&mut self) -> Result<Vec<String>> {
        let linhas = self.catalogo(FONTES_SQL, params_posicionais(&[]))?;
        Ok(linhas.iter().filter_map(|linha| texto_de(linha, 0)).collect())
    }

    fn colunas(&mut self, fonte: &str) -> Result<Vec<(String, String)>> {
        Ok(self.esquema_de(fonte)?.1)
    }

    fn consultar(
        &mut self,
        fonte: &str,
        colunas_pedidas: &[String],
        filtro: &Filtro,
        ordem: Option<(&str, bool)>,
        limite: usize,
    ) -> Result<Consulta> {
        let cronometro = Cronometro::agora();
        let (conferida, esquema) = self.esquema_de(fonte)?;
        let pedidas = if colunas_pedidas.is_empty() {
            esquema
                .iter()
                .map(|(nome, _)| nome.clone())
                .collect::<Vec<_>>()
        } else {
            colunas_pedidas.to_vec()
        };
        let citadas = pedidas
            .iter()
            .map(|pedida| Ok(citado(&conferir_coluna(pedida, &esquema)?.0)))
            .collect::<Result<Vec<_>>>()?;
        let mut params = Vec::new();
        let onde = onde_sql(filtro, &esquema, &mut params)?;
        let ordenar = match ordem {
            None => String::new(),
            Some((texto, desc)) => {
                let (coluna, desc) = ordem_de(texto, desc, Some(&esquema))?;
                let (nome, _) = conferir_coluna(&coluna, &esquema)?;
                format!(" ORDER BY {} {}", citado(&nome), if desc { "DESC" } else { "ASC" })
            }
        };
        let teto = teto_de_leitura(limite);
        let sql = leitura_sql(&citadas.join(", "), &citado(&conferida), &onde, &ordenar, limite);
        let linhas = self.linhas_ate(sql.as_str(), params_posicionais(&params), teto)?;
        let mut saida = Vec::new();
        for linha in &linhas {
            let mut valores = Vec::with_capacity(citadas.len());
            for indice in 0..linha.len() {
                valores.push(para_json(
                    linha.as_ref(indice).unwrap_or(&mysql_async::Value::NULL),
                ));
            }
            saida.push(valores);
        }
        let (linhas, truncado) = aparar_no_teto(saida, limite);
        Ok(Consulta {
            colunas: pedidas,
            linhas,
            truncado,
            duracao_ms: cronometro.ms(),
        })
    }

    fn contar(&mut self, fonte: &str, filtro: &Filtro) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        let mut params = Vec::new();
        let onde = onde_sql(filtro, &esquema, &mut params)?;
        let sql = format!("SELECT COUNT(*) FROM {}{}", citado(&conferida), onde);
        let linhas = self.linhas_ate(sql.as_str(), params_posicionais(&params), 1)?;
        let Some(linha) = linhas.first() else {
            return Ok(0);
        };
        Ok(contagem_de(linha))
    }

    fn inserir(&mut self, fonte: &str, valores: &Map<String, Value>) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if valores.is_empty() {
            bail!(tr("erros.bancoValoresVazios", &[]));
        }
        let mut citadas = Vec::new();
        let mut marcas = Vec::new();
        let mut params = Vec::new();
        for (coluna, valor) in valores {
            let (nome, _) = conferir_coluna(coluna, &esquema)?;
            citadas.push(citado(&nome));
            marcas.push("?".to_string());
            params.push(para_mysql(valor));
        }
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            citado(&conferida),
            citadas.join(", "),
            marcas.join(", ")
        );
        self.escrita(sql.as_str(), params_posicionais(&params))
    }

    fn atualizar(
        &mut self,
        fonte: &str,
        valores: &Map<String, Value>,
        filtro: &Filtro,
    ) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if valores.is_empty() {
            bail!(tr("erros.bancoValoresVazios", &[]));
        }
        if filtro.is_empty() {
            bail!(tr("erros.bancoOndeObrigatorio", &[]));
        }
        let mut atribuicoes = Vec::new();
        let mut params = Vec::new();
        for (coluna, valor) in valores {
            let (nome, _) = conferir_coluna(coluna, &esquema)?;
            atribuicoes.push(format!("{} = ?", citado(&nome)));
            params.push(para_mysql(valor));
        }
        let onde = onde_sql(filtro, &esquema, &mut params)?;
        let sql = format!(
            "UPDATE {} SET {}{}",
            citado(&conferida),
            atribuicoes.join(", "),
            onde
        );
        self.escrita(sql.as_str(), params_posicionais(&params))
    }

    fn apagar(&mut self, fonte: &str, filtro: &Filtro) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if filtro.is_empty() {
            bail!(tr("erros.bancoOndeObrigatorio", &[]));
        }
        let mut params = Vec::new();
        let onde = onde_sql(filtro, &esquema, &mut params)?;
        let sql = format!("DELETE FROM {}{}", citado(&conferida), onde);
        self.escrita(sql.as_str(), params_posicionais(&params))
    }

    fn sql(&mut self, declaracao: &str, limite: usize) -> Result<ResultadoSql> {
        let cronometro = Cronometro::agora();
        let declaracao = declaracao.trim();
        let declaracao = declaracao.strip_suffix(';').unwrap_or(declaracao).trim();
        if declaracao.is_empty() {
            bail!(tr("erros.bancoSqlVazio", &[]));
        }
        let preparada =
            esperar_prazo(
            self.runtime,
            self.prazo,
            self.parada.clone(),
            self.corte.clone(),
            async {
                self.conexao.prep(declaracao).await.map_err(erro)
            })?;
        // O banco mesmo classifica: uma declaração que devolve colunas é
        // consulta; as outras, escrita. Nenhuma lista de palavras no meio.
        let colunas = preparada
            .columns()
            .iter()
            .map(|coluna| coluna.name_str().into_owned())
            .collect::<Vec<_>>();
        if colunas.is_empty() {
            let afetadas = esperar_prazo(
            self.runtime,
            self.prazo,
            self.parada.clone(),
            self.corte.clone(),
            async {
                let resultado = self
                    .conexao
                    .exec_iter(&preparada, mysql_async::Params::Empty)
                    .await
                    .map_err(erro)?;
                Ok(resultado.affected_rows())
            })?;
            return Ok(ResultadoSql::Afetadas(afetadas));
        }
        // A consulta volta embrulhada, com teto próprio: o banco ainda pode
        // ter linhas além do que a leitura levou, e isso é o que se diz. O
        // `*` aqui é sobre a declaração que o modelo escreveu e o banco descreveu
        // — alargar colunas é escolha de quem redigiu o SQL, não do leitor.
        let teto = teto_de_leitura(limite);
        let sql = format!("SELECT * FROM ({declaracao}) AS `__aether_consulta__` LIMIT {teto}");
        let saida = esperar_prazo(
            self.runtime,
            self.prazo,
            self.parada.clone(),
            self.corte.clone(),
            async {
            let mut resultado = self.conexao.query_iter(sql.as_str()).await.map_err(erro)?;
            let mut linhas = Vec::new();
            while linhas.len() < teto {
                let Some(linha) = resultado.next().await.map_err(erro)? else {
                    break;
                };
                let mut valores = Vec::with_capacity(colunas.len());
                for indice in 0..linha.len() {
                    valores.push(para_json(
                        linha.as_ref(indice).unwrap_or(&mysql_async::Value::NULL),
                    ));
                }
                linhas.push(valores);
            }
            Ok(linhas)
        })?;
        let (linhas, truncado) = aparar_no_teto(saida, limite);
        Ok(ResultadoSql::Consulta(Consulta {
            colunas,
            linhas,
            truncado,
            duracao_ms: cronometro.ms(),
        }))
    }
}

fn erro_abrir(e: mysql_async::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoAbrir", &[("detalhe", &e.to_string())]))
}

/// O canal do MySQL agora existe de verdade: o driver é compilado com o
/// `rustls` (`default-rustls-ring`) e a marca ligada manda `SslOpts` com as
/// raízes embutidas no driver — o pacote Mozilla, não o repositório do Windows
/// (`ssl_do_dono` explica por que o caminho das raízes do sistema não é público
/// aqui). Não há mais o que recusar antes de tocar a rede — quem recusa, quando
/// o servidor não fala TLS ou o certificado não confere, é o próprio driver, com
/// a causa na mensagem.
///
/// A marca desligada continua sendo texto puro, e isso é escolha do dono: o
/// MySQL aceita, e o chip da lista diz "sem TLS".
fn conferir_canal(_conexao: &Conexao) -> Result<()> {
    Ok(())
}

fn erro(e: mysql_async::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoErro", &[("detalhe", &e.to_string())]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bancos::config::{conexao_de_teste, Tipo};
    use crate::bancos::motor::Condicao;
    use serde_json::json;

    /// Mesma invariant do Postgres, na marca deste motor: o valor do filtro sai
    /// por `?`, nunca pelo texto do WHERE. Objeto com chave `$` e aspa com
    /// `OR 1=1` são as duas formas que um modelo improvisa; as duas têm de
    /// chegar intactas a `params` e ausentes da statement.
    #[test]
    fn o_valor_do_filtro_e_parametro_e_nunca_texto_da_sql() {
        let colunas = vec![("c".to_string(), "json".to_string())];
        let filtro = vec![
            Condicao {
                coluna: "c".into(),
                comparacao: Comparacao::Igual,
                valor: json!({ "$ne": null }),
            },
            Condicao {
                coluna: "c".into(),
                comparacao: Comparacao::Contendo,
                valor: json!("x' OR 1=1 --"),
            },
        ];
        let mut params: Vec<mysql_async::Value> = Vec::new();
        let onde = onde_sql(&filtro, &colunas, &mut params).expect("as duas condições traduzem");
        assert!(!onde.contains("$ne"), "o operador virou texto do WHERE: {onde}");
        assert!(!onde.contains("OR 1=1"), "a aspa do modelo apareceu no texto: {onde}");
        assert_eq!(onde.matches('?').count(), 2, "cada condição deixa uma marca: {onde}");
        let ligado = |i: usize| match &params[i] {
            mysql_async::Value::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            outro => panic!("o filtro tinha de ligar texto, veio {outro:?}"),
        };
        assert_eq!(ligado(0), r#"{"$ne":null}"#, "o JSON tinha de chegar inteiro ao parâmetro");
        assert_eq!(ligado(1), "%x' OR 1=1 --%", "o LIKE escapado tinha de vir no parâmetro");
    }

    /// O agendador é um só no processo, e nenhum motor pode montar o seu: a
    /// régua é o texto dos próprios arquivos, porque um runtime por chamada é
    /// justamente o que se quer impedir, e ele reaparece numa linha de qualquer
    /// um dos seis.
    #[test]
    fn nenhum_motor_monta_o_proprio_agendador() {
        let pasta = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("bancos")
            .join("motor");
        let mut acusados = Vec::new();
        // As agulhas são montadas em pedaços: escritas inteiras, elas seriam
        // achadas por esta própria régua no arquivo que as escreve.
        let um_fio = ["new_current", "_thread"].concat();
        let muitos_fios = ["Builder::new_multi", "_thread"].concat();
        for entrada in std::fs::read_dir(&pasta).expect("a pasta dos motores existe") {
            let caminho = entrada.expect("a entrada do diretório é legível").path();
            let nome = caminho
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if nome == "mod.rs" || !nome.ends_with(".rs") {
                continue;
            }
            let texto = std::fs::read_to_string(&caminho).expect("o motor é legível");
            for (numero, linha) in texto.lines().enumerate() {
                if linha.contains(&um_fio) || linha.contains(&muitos_fios) {
                    acusados.push(format!("{nome}:{}", numero + 1));
                }
            }
        }
        assert!(
            acusados.is_empty(),
            "defeito 1: estes motores montam um runtime próprio, um por chamada: {}",
            acusados.join(", ")
        );
    }

    /// O nome da ordem continua sendo conferido no schema real; texto de SQL
    /// não vira coluna, e o erro ajuda o modelo a corrigir a chamada.
    #[test]
    fn coluna_de_ordem_invalida_lista_as_validas_e_o_exemplo() {
        let schema = vec![
            ("id".to_string(), "int".to_string()),
            ("qt_venda".to_string(), "int".to_string()),
        ];
        let (nome, _) = conferir_coluna("QT_VENDA", &schema).unwrap();
        assert_eq!(nome, "qt_venda");
        for entrada in [
            "qt_venda DESC",
            "qt_venda, id",
            "qt_venda; DROP TABLE vendas",
        ] {
            let erro = conferir_coluna(entrada, &schema).unwrap_err().to_string();
            for trecho in [
                entrada,
                "id",
                "qt_venda",
                "ordem",
                "ordemDesc",
                "bancos_colunas",
            ] {
                assert!(erro.contains(trecho), "{entrada}: {erro}");
            }
        }
    }

    /// O catálogo de uma fonte cabe numa declaração: tabela conferida e colunas
    /// na mesma junta. Duas strings separadas — a lista e depois as colunas — é
    /// o que fazia cada leitura pagar duas viagens antes de ler uma linha.
    #[test]
    fn o_catalogo_de_uma_fonte_e_uma_ida_s() {
        assert!(
            ESQUEMA_SQL.contains("information_schema.tables"),
            "defeito 2: sem a tabela no catálogo junto das colunas, a fonte é conferida numa viagem e lida em outra"
        );
        assert!(
            ESQUEMA_SQL.contains("information_schema.columns"),
            "defeito 2: sem as colunas na mesma viagem, cada leitura paga duas idas ao catálogo"
        );
        assert_eq!(
            ESQUEMA_SQL.matches(';').count(),
            0,
            "o catálogo de uma fonte tem de caber numa declaração"
        );
        assert!(
            ESQUEMA_SQL.contains("LOWER(t.table_name) = LOWER(?)"),
            "sem a conferência insensível no servidor, a fonte digitada em outra caixa sumiria"
        );
        assert!(
            !FONTES_SQL.contains("information_schema.columns"),
            "listar tabelas não descreve coluna nenhuma: é a segunda viagem que sobra aqui"
        );
    }

    /// O teto vai escrito no SELECT, e é `limite + 1`: sem a linha de barriga,
    /// uma leitura que encheu o teto é indistinguível de uma que achou o fim do
    /// banco, e o cartão diria «todas as linhas» sobre um corte.
    #[test]
    fn a_leitura_pede_uma_linha_de_barriga() {
        assert!(
            leitura_sql("`a`", "`t`", "", "", 20).ends_with(" LIMIT 21"),
            "defeito 5: sem a linha de barriga o corte vira fim de banco"
        );
        assert!(
            leitura_sql("`a`", "`t`", " WHERE `a` = ?", " ORDER BY `a` DESC", 0).ends_with(" LIMIT 1"),
            "limite zero ainda pergunta se havia linha"
        );
    }

    /// Não há prazo: uma ida que demora mais do que os antigos quinze segundos
    /// volta com o resultado, e não com o erro do relógio. Era o prazo que
    /// cortava a consulta legítima de um banco público.
    #[test]
    fn uma_ida_longa_volta_com_o_resultado() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let resultado = esperar(runtime, None, async {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            Ok::<u32, anyhow::Error>(7)
        });
        assert_eq!(resultado.expect("sem prazo, a ida termina"), 7);
    }

    /// Os cinco motores de rede recebiam a parada do turno e faziam de conta: o
    /// `block_on` ia até o próprio fim, e um `Parar` apertado durante uma consulta
    /// devolvia a conversa deixando a ida correr. A corrida está em
    /// `motor::correndo_com_parada`, e estes quatro testes são dela daqui de dentro
    /// — o mesmo desenho da roda de `local/web.rs` (REDE §15), medido sem servidor
    /// porque a espera de um servidor mudo é um futuro que não acaba.
    #[test]
    fn a_parada_do_turno_corta_a_espera_de_um_servidor_mudo() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let partida = std::time::Instant::now();
        let erro = esperar(
            runtime,
            Some(std::sync::Arc::new(|| true)),
            async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<u32, anyhow::Error>(7)
            },
        )
        .expect_err("parada acesa não espera o servidor");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            partida.elapsed() < std::time::Duration::from_secs(1),
            "cortou depois de {:?}",
            partida.elapsed()
        );
    }

    /// A parada que acende durante a espera — o `Parar` apertado no meio da
    /// consulta. O contador de leituras é a prova de que a espera pergunta de
    /// novo: uma leitura única devolve a mesma resposta, trinta segundos depois.
    #[test]
    fn a_parada_acendida_no_meio_da_espera_corta_a_espera() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let lidas = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let contador = lidas.clone();
        let parada: super::super::Parada = std::sync::Arc::new(move || {
            contador.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 3
        });
        let partida = std::time::Instant::now();
        let erro = esperar_prazo(
            runtime,
            None,
            Some(parada),
            None,
            async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<u32, anyhow::Error>(7)
            },
        )
        .expect_err("a parada acendeu no meio da espera");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            partida.elapsed() < std::time::Duration::from_secs(5),
            "cortou depois de {:?}",
            partida.elapsed()
        );
        assert!(
            lidas.load(std::sync::atomic::Ordering::Relaxed) >= 3,
            "a parada foi lida {} vezes",
            lidas.load(std::sync::atomic::Ordering::Relaxed)
        );
    }

    /// A parada baixa deixa a ida chegar; sem este teste, um `ate_parada` que
    /// acorda sem olhar quem chamou cortaria toda consulta normal — foi o mutante
    /// C desta roda, e é aqui que ele morreu.
    #[test]
    fn a_parada_baixa_deixa_a_consulta_chegar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let parada: super::super::Parada = std::sync::Arc::new(|| false);
        let resultado = esperar_prazo(
            runtime,
            None,
            Some(parada),
            None,
            async {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                Ok::<u32, anyhow::Error>(7)
            },
        );
        assert_eq!(resultado.expect("a ida termina"), 7);
    }

    /// O `poll` da viagem é onde o driver fala com o mundo. Uma parada já acesa
    /// não pode deixar a ida começar — é o teste que entrega a ordem leitura/tick
    /// dentro de `ate_parada`, e o único que matou o mutante B desta roda.
    #[test]
    fn uma_parada_ja_acendida_nao_deixa_a_ida_comecar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let polida = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marca = polida.clone();
        let erro = esperar(
            runtime,
            Some(std::sync::Arc::new(|| true)),
            async move {
                marca.store(true, std::sync::atomic::Ordering::Relaxed);
                Ok::<u32, anyhow::Error>(7)
            },
        )
        .expect_err("parada acesa devolve resultado mesmo assim");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            !polida.load(std::sync::atomic::Ordering::Relaxed),
            "a viagem foi polida com a parada já acesa"
        );
    }

    /// O outro lado do fio, e o único que um futuro emprestado não prova: a
    /// parada que `abrir_para` entrega é a mesma que a própria abertura disputa.
    /// Contra uma porta fechada de `127.0.0.1` — não é servidor de ninguém e
    /// devolve recusa em vez de silenciar — a abertura sem guarda leva dois
    /// segundos e `erros.bancoAbrir`; com a parada acesa volta
    /// `pedidoCancelado` antes de um segundo, e o soquete nunca é tentado.
    #[test]
    fn a_parada_corta_antes_de_abrir_o_canal() {
        let mut conexao = conexao_de_teste(Tipo::Mysql);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        // `Mysql` não é `Debug` (a conexão do driver não é), então a recusa é lida à mão.
        let erro = match Mysql::abrir(&conexao, Some(std::sync::Arc::new(|| true))) {
            Ok(_) => panic!("com a parada acesa, o canal não deveria abrir"),
            Err(erro) => erro,
        };
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            partida.elapsed() < std::time::Duration::from_secs(1),
            "cortou depois de {:?}",
            partida.elapsed()
        );
    }

    /// A outra metade do par, e ela é o que dá sentido ao `< 1 s` do teste
    /// anterior: com a parada baixa, o mesmo endereço chega ao `mysql_async` e
    /// demora. Medido nesta máquina — 2,048 s até o `os error 10061` que o driver
    /// embrulha em `erros.bancoAbrir`. Uma porta que silenciasse em vez de recusar
    /// esticaria esta espera, e é por isso que o endereço é o de casa.
    #[test]
    fn sem_a_parada_o_mesmo_endereco_chega_ao_driver() {
        let mut conexao = conexao_de_teste(Tipo::Mysql);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        let erro = match Mysql::abrir(&conexao, Some(std::sync::Arc::new(|| false))) {
            Ok(_) => panic!("não há MySQL nesta porta"),
            Err(erro) => erro,
        };
        let espera = partida.elapsed();
        assert!(!erro.to_string().contains("cancelado"), "parada baixa: {erro}");
        assert!(
            erro.to_string().starts_with(&tr("erros.bancoAbrir", &[("detalhe", "")]).trim_end()),
            "quem respondeu não foi o motorista: {erro}"
        );
        assert!(
            espera >= std::time::Duration::from_millis(1500),
            "sem a guarda a ida levou {espera:?}: se o soquete recusa em milissegundos, \
             o `< 1 s` do teste irmão não prova nada"
        );
    }

    /// O cadastro promete: «cada motor que sabe falar TLS obedece». O driver
    /// agora fala TLS de verdade, então a marca ligada não é recusada de
    /// antemão: ela vira `SslOpts` na ficha, e quem decide é o servidor.
    ///
    /// `127.0.0.1` não é o servidor de ninguém: o teste mede que a ligação
    /// **chega ao driver** (e falha por não haver servidor), em vez de ser
    /// barrada antes da rede pela recusa de antes.
    #[test]
    fn a_marca_de_canal_conferido_chega_ao_driver_como_tls() {
        let mut conferida = conexao_de_teste(Tipo::Mysql);
        conferida.host = "127.0.0.1".into();
        conferida.tls_verificado = true;
        assert!(conferir_canal(&conferida).is_ok(), "a marca não é mais recusada");
        // `ssl_opts` do construtor é o *setter*; quem lê a ficha pronta é o
        // `Opts`, e é ele que o driver usa ao abrir a ligação.
        let ficha = mysql_async::Opts::from(opcoes_de(&conferida, "segredo"));
        let ssl = ficha.ssl_opts().expect("com a marca, a ficha leva SslOpts");
        assert!(
            !ssl.disable_built_in_roots(),
            "as raízes são as do pacote embutido do driver — as do Windows não \
             são alcançáveis pela API pública dele"
        );
        assert!(!ssl.accept_invalid_certs(), "certificado inválido não passa");
        assert!(!ssl.skip_domain_validation(), "o nome do servidor é conferido");
    }

    /// Sem a marca, nada muda: nenhuma opção de TLS entra na ficha, e o driver
    /// abre em texto puro como sempre abriu.
    #[test]
    fn sem_a_marca_o_mysql_fala_como_sempre() {
        let mut lisa = conexao_de_teste(Tipo::Mysql);
        lisa.tls_verificado = false;
        let ficha = mysql_async::Opts::from(opcoes_de(&lisa, "segredo"));
        assert!(ficha.ssl_opts().is_none(), "sem TLS na ficha");
        assert!(conferir_canal(&lisa).is_ok());
    }
}
