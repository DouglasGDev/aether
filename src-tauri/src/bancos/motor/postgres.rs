//! O motor PostgreSQL: protocolo binário nativo, sem cliente nativo instalado.
//!
//! Toda comparação e todo valor passado em SQL chega aqui como parâmetro
//! textual (`$n::text`) e é convertido para o tipo que a coluna declara — o
//! servidor nunca recebe texto do modelo no lugar de um identificador: nomes
//! de tabela e coluna são conferidos contra o esquema descoberto do banco
//! antes de entrar entre aspas. O driver é assíncrono: a conexão é da chamada,
//! mas o agendador é do processo — ver `super::agendador`.

use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use std::sync::Arc;
use tokio_postgres::config::SslMode;
use tokio_postgres::types::Type;

use super::{
    Comparacao, Consulta, Corte, Cronometro, Filtro, Motor, Parada, ResultadoSql, aparar_no_teto,
    correndo_com_corte, correndo_com_parada, detalhe_de, erro_coluna_invalida, erro_de_prazo,
    ordem_de, prazo_de_espera, prazo_em_ms, teto_de_leitura,
};
use super::tls::TlsDoSistema;
use crate::bancos::config::Conexao;
use crate::idiomas::tr;

pub struct Postgres {
    runtime: &'static tokio::runtime::Runtime,
    cliente: tokio_postgres::Client,
    /// O prazo que o dono pediu nesta conexão; `None` é sem prazo.
    prazo: Option<std::time::Duration>,
    /// O «já pode parar» de quem abriu; `None` é a chamada de ninguém que pare.
    parada: Option<Parada>,
    /// O «párate aí também» desta conexão: vazio enquanto não há cliente, cheio
    /// a partir da abertura.
    corte: Option<Corte>,
}

/// Como ler uma coluna do resultado. `TextoConvertido` é coluna que chega com
/// `::text` no SELECT (numérico exato, temporal, uuid, bytea, arrays,
/// tipos de domínio) — o que o banco declara como texto é texto.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Celula {
    Inteiro16,
    Inteiro32,
    Inteiro64,
    Real32,
    Real64,
    Booleana,
    Texto,
    Jsonb,
    TextoConvertido,
}

fn celula_de_tipo(tipo: &str) -> Celula {
    match tipo {
        "smallint" => Celula::Inteiro16,
        "integer" => Celula::Inteiro32,
        "bigint" => Celula::Inteiro64,
        "real" => Celula::Real32,
        "double precision" => Celula::Real64,
        "boolean" => Celula::Booleana,
        "text" | "character varying" => Celula::Texto,
        "jsonb" => Celula::Jsonb,
        _ => Celula::TextoConvertido,
    }
}

fn celula_de_oid(tipo: &Type) -> Celula {
    match *tipo {
        Type::INT2 => Celula::Inteiro16,
        Type::INT4 => Celula::Inteiro32,
        Type::INT8 => Celula::Inteiro64,
        Type::FLOAT4 => Celula::Real32,
        Type::FLOAT8 => Celula::Real64,
        Type::BOOL => Celula::Booleana,
        Type::TEXT | Type::VARCHAR => Celula::Texto,
        Type::JSONB => Celula::Jsonb,
        _ => Celula::TextoConvertido,
    }
}

/// O alvo do `CAST` para um valor textual chegar com o tipo da coluna. Os
/// tipos temporais e JSON têm alvo próprio em `marca_para`. `None` é coluna de
/// texto: o parâmetro entra como texto puro, sem conversão.
fn alvo_de(tipo: &str) -> Option<&'static str> {
    match tipo {
        "smallint" | "integer" | "bigint" => Some("bigint"),
        "real" | "double precision" | "numeric" | "money" => Some("float8"),
        "boolean" => Some("boolean"),
        "uuid" => Some("uuid"),
        _ => None,
    }
}

/// A expressão que carrega o valor textual na conversão certa. `bytea` é
/// especial: texto → hex decodificado, não `CAST`.
fn marca_para(tipo: &str, marca: &str) -> String {
    match tipo {
        "bytea" => format!("decode({marca}::text, 'hex')"),
        "json" => format!("CAST({marca}::text AS json)"),
        "jsonb" => format!("CAST({marca}::text AS jsonb)"),
        "date" => format!("CAST({marca}::text AS date)"),
        "timestamp without time zone" => format!("CAST({marca}::text AS timestamp)"),
        "timestamp with time zone" => format!("CAST({marca}::text AS timestamptz)"),
        "time without time zone" => format!("CAST({marca}::text AS time)"),
        "time with time zone" => format!("CAST({marca}::text AS timetz)"),
        "interval" => format!("CAST({marca}::text AS interval)"),
        outro => match alvo_de(outro) {
            Some(alvo) => format!("CAST({marca}::text AS {alvo})"),
            None => format!("{marca}::text"),
        },
    }
}

fn citado(nome: &str) -> String {
    format!("\"{}\"", nome.replace('"', "\"\""))
}

fn conferir_coluna(coluna: &str, conhecidas: &[(String, String)]) -> Result<(String, String)> {
    conhecidas
        .iter()
        .find(|(nome, _)| nome.eq_ignore_ascii_case(coluna))
        .cloned()
        .ok_or_else(|| erro_coluna_invalida(coluna, conhecidas))
}

/// A ida única ao catálogo de uma fonte: a tabela conferida e as colunas dela,
/// na ordem e com o nome que o próprio banco grafa. `LOWER(...) = LOWER($n)` é o
/// que fazia a busca insensível da lista, sem trazer a lista inteira.
const ESQUEMA_SQL: &str = "SELECT t.table_name::text, c.column_name::text, c.data_type::text \
     FROM information_schema.tables AS t \
     JOIN information_schema.columns AS c \
       ON c.table_schema = t.table_schema AND c.table_name = t.table_name \
     WHERE t.table_schema = current_schema() AND t.table_type = 'BASE TABLE' \
       AND LOWER(t.table_name) = LOWER($1) \
     ORDER BY c.ordinal_position";

/// As tabelas do esquema atual, para a lista que o dono vê — uma viagem só, e o
/// `bancos_tabelas` não descreve coluna nenhuma delas.
const FONTES_SQL: &str = "SELECT table_name::text FROM information_schema.tables \
     WHERE table_schema = current_schema() AND table_type = 'BASE TABLE' \
     ORDER BY table_name";

fn nome_da(linha: &tokio_postgres::Row, indice: usize) -> Result<String> {
    Ok(linha
        .try_get::<_, Option<String>>(indice)
        .map_err(erro)?
        .unwrap_or_default())
}

/// Todo parâmetro sai como texto do JSON: número vira "5", booleano vira
/// "true", objeto JSON vira o próprio texto — é o `::text` que o CAST espera.
fn valor_para_texto(valor: &Value) -> Result<String> {
    match valor {
        Value::String(texto) => Ok(texto.clone()),
        Value::Number(numero) => Ok(numero.to_string()),
        Value::Bool(b) => Ok(if *b { "true".into() } else { "false".into() }),
        Value::Object(_) | Value::Array(_) => Ok(valor.to_string()),
        Value::Null => bail!(tr("erros.filtroValorInvalido", &[])),
    }
}

/// A ficha do tokio-postgres, inteira, a partir do cadastro. É aqui, e só
/// aqui, que a marca de TLS é lida neste motor.
///
/// Com a marca — o padrão do cadastro —, o modo é `Require`: o canal tem de ser
/// cifrado e o certificado tem de passar pela cadeia do Windows, e se o servidor
/// não subir para TLS a ligação é recusada em vez de deslizar para texto puro.
/// Sem a marca, o modo é `Prefer`: o canal sobe ao TLS quando o servidor sabe
/// (o padrão de todo servidor moderno) e segue em texto puro quando não sabe —
/// é o caso do servidor local com certificado auto-assinado, que não quebra a
/// ligação de quem desmarcou a conferência de propósito.
fn ficha_de(conexao: &Conexao, senha: &str) -> tokio_postgres::Config {
    let mut ficha = tokio_postgres::Config::new();
    ficha.host(conexao.host.trim());
    ficha.port(conexao.porta_efetiva());
    ficha.user(conexao.usuario.trim());
    ficha.dbname(conexao.banco.trim());
    if !senha.is_empty() {
        ficha.password(senha);
    }
    ficha.ssl_mode(if conexao.tls_verificado {
        SslMode::Require
    } else {
        SslMode::Prefer
    });
    // O prazo é o do dono, e só existe se ele escreveu um: o `statement_timeout`
    // vai na ficha de abertura, como parâmetro do servidor, para que o próprio
    // Postgres desista — sem ida extra e sem depender do cliente. Sem número no
    // cadastro, nenhum prazo entra, e a consulta vai até o fim.
    if let Some(ms) = prazo_em_ms(conexao) {
        ficha.options(format!("-c statement_timeout={ms}"));
    }
    ficha
}

/// A espera com o prazo do dono — e com o «já pode parar» de quem chamou. Sem
/// prazo nenhum quando o dono não escreveu um. O `timeout` nasce DENTRO do
/// `block_on`: o `Sleep` do prazo não se constrói fora de um agendador, e montá-lo
/// antes fazia toda chamada paniar na primeira consulta.
///
/// Os dois relógios têm de ficar fora de ordem de propósito. Este motor é o único
/// que escreve o prazo no servidor (`statement_timeout`, em `ficha_de`), então o do
/// cliente bate UM SEGUNDO DEPOIS do do banco, para que o erro que chega primeiro
/// seja o de Postgres — que sabe qual expiração foi. Igualar os dois fazia o
/// cliente cortar primeiro e apagar o diagnóstico com a frase genérica. O número
/// que a frase carrega continua sendo o do cadastro.
///
/// A parada não é um terceiro relógio: ela não tem número, e vence os outros dois
/// porque é o dono da conversa dizendo que a resposta não vale mais.
fn esperar_prazo<T>(
    runtime: &'static tokio::runtime::Runtime,
    prazo: Option<std::time::Duration>,
    parada: Option<Parada>,
    corte: Option<Corte>,
    futuro: impl std::future::Future<Output = std::result::Result<T, tokio_postgres::Error>>,
) -> Result<T> {
    runtime
        .block_on(correndo_com_corte(parada, corte, async move {
            match prazo {
                Some(prazo) => {
                    // Nunca menos que o número do dono, sempre um segundo acima dele.
                    let espera = prazo_de_espera(Some(prazo)).unwrap_or(prazo);
                    tokio::time::timeout(espera, futuro)
                        .await
                        .map_err(|_| erro_de_prazo(prazo))?
                        .map_err(erro)
                }
                None => futuro.await.map_err(erro),
            }
        }))?
}

/// O «párate aí» que o próprio Postgres entende, sem credencial e sem SQL.
///
/// `cancel_token()` carrega o pid e a chave secreta que o servidor mandou no aperto
/// de mão, e `cancel_query` entrega isso num soquete novo — é o CancelRequest da
/// especificação, a mesma viagem que `pg_cancel_backend` faz por dentro. A
/// alternativa escrita em SQL (`SELECT pg_cancel_backend(pid)`) precisaria de uma
/// segunda conexão **autenticada** aberta no instante em que a conversa mais quer
/// acabar logo, e o pid sozinho não basta: o servidor confere a chave.
///
/// A viagem vai para o agendador do processo e o turno não espera por ela. O
/// servidor não informa se o cancelamento pegou — a doc do motorista diz isso —,
/// então esperar seria pagar um round trip por uma resposta que não existe, e um
/// endereço mudo seguraria a conversa que já desistiu.
fn corte_de(
    runtime: &'static tokio::runtime::Runtime,
    cliente: &tokio_postgres::Client,
    servidor: &str,
) -> Corte {
    let alça = cliente.cancel_token();
    let servidor = servidor.to_string();
    Arc::new(move || {
        let (alça, servidor) = (alça.clone(), servidor.clone());
        runtime.spawn(async move {
            let _ = alça.cancel_query(TlsDoSistema { servidor }).await;
        });
    })
}

impl Postgres {
    pub fn abrir(conexao: &Conexao, parada: Option<Parada>) -> Result<Self> {
        let senha = conexao.senha()?;
        let runtime = super::agendador()?;
        let canal = TlsDoSistema { servidor: conexao.host.trim().to_string() };
        // A parada do turno vale também para a abertura: um endereço que não
        // responde deixa o `connect` na mão do sistema operacional, e era ali que
        // o `Parar` mais esperava. O `?` do corte vem antes do `map_err` de
        // propósito — uma viagem cortada não é um erro de banco, e reescrevê-la
        // como `erro_abrir` (ou como canal TLS) mentiria sobre o que aconteceu.
        let viagem = runtime.block_on(correndo_com_parada(
            parada.clone(),
            async { ficha_de(conexao, senha.as_str()).connect(canal).await },
        ))?;
        let (cliente, driver) = viagem.map_err(|e| {
            // Com a marca ligada, um erro de aperto de mão não é o banco
            // recusando a operação: é o canal que não fechou, e o dono
            // precisa saber qual dos dois foi. O `detalhe_de` leva a cadeia
            // inteira porque o texto de cima («error performing TLS handshake»)
            // não diz o que consertar.
            let detalhe = detalhe_de(&e);
            if conexao.tls_verificado && detalhe.to_ascii_lowercase().contains("tls") {
                anyhow!(tr("erros.bancoTls", &[("detalhe", &detalhe)]))
            } else {
                erro_abrir(e)
            }
        })?;
        // O driver da conexão é uma tarefa à parte: sem ela rodando, nenhuma
        // consulta é respondida. Vive no agendador do processo e morre quando a
        // conexão cai, no fim da chamada.
        let _driver = runtime.spawn(driver);
        // A alça de cancelamento nasce aqui porque é o `Client` que carrega o pid e
        // a chave. Sem ela, o `Parar` derrubava só a espera daqui: medido contra um
        // Postgres vivo, o backend seguiu `active` por 7,59 s depois de a ferramenta
        // ter devolvido `pedido cancelado`.
        let corte = corte_de(runtime, &cliente, conexao.host.trim());
        Ok(Self { runtime, cliente, prazo: super::prazo_de(conexao), parada, corte: Some(corte) })
    }

    /// A espera de quem já tem `statement_timeout` do lado do servidor: um
    /// segundo a mais, para que o erro que chega primeiro seja o do banco, que
    /// sabe dizer o que expirou. Sem ele, um servidor que não responde ao
    /// cancelamento seguraria a conversa para sempre.
    fn espera<T>(
        &self,
        futuro: impl std::future::Future<Output = std::result::Result<T, tokio_postgres::Error>>,
    ) -> Result<T> {
        esperar_prazo(self.runtime, self.prazo, self.parada.clone(), self.corte.clone(), futuro)
    }

    /// A única ida ao catálogo que uma leitura precisa: a tabela conferida e as
    /// colunas dela, juntas. Antes eram duas — a lista de tabelas e, para cada
    /// tabela da lista, o que o chamador já podia ter pedido direto.
    fn esquema_de(&mut self, fonte: &str) -> Result<(String, Vec<(String, String)>)> {
        let linhas = self.espera(self.cliente.query(ESQUEMA_SQL, &[&fonte]))?;
        let Some(primeira) = linhas.first() else {
            return Err(anyhow!(tr("erros.bancoFonteInexistente", &[("fonte", fonte)])));
        };
        let conferida = nome_da(primeira, 0)?;
        let mut esquema = Vec::with_capacity(linhas.len());
        for linha in &linhas {
            esquema.push((nome_da(linha, 1)?, nome_da(linha, 2).unwrap_or_default()));
        }
        Ok((conferida, esquema))
    }

    /// O SELECT de consulta: colunas nativas de pé, as demais com `::text` —
    /// o que volta já é do tipo que a leitura espera, sem conversão às cegas.
    fn selecao(celulas: &[(String, Celula)]) -> String {
        celulas
            .iter()
            .map(|(nome, celula)| {
                if *celula == Celula::TextoConvertido {
                    format!("{nome}::text")
                } else {
                    nome.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn ler(linha: &tokio_postgres::Row, indice: usize, celula: Celula) -> Result<Value> {
        match celula {
            Celula::Inteiro16 => Ok(linha
                .try_get::<_, Option<i16>>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Inteiro32 => Ok(linha
                .try_get::<_, Option<i32>>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Inteiro64 => Ok(linha
                .try_get::<_, Option<i64>>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Real32 => Ok(linha
                .try_get::<_, Option<f32>>(indice)
                .map_err(erro)?
                .and_then(|v| serde_json::Number::from_f64(v as f64).map(Value::Number))
                .unwrap_or(Value::Null)),
            Celula::Real64 => Ok(linha
                .try_get::<_, Option<f64>>(indice)
                .map_err(erro)?
                .and_then(|v| serde_json::Number::from_f64(v).map(Value::Number))
                .unwrap_or(Value::Null)),
            Celula::Booleana => Ok(linha
                .try_get::<_, Option<bool>>(indice)
                .map_err(erro)?
                .map(Value::Bool)
                .unwrap_or(Value::Null)),
            Celula::Texto | Celula::TextoConvertido => Ok(linha
                .try_get::<_, Option<String>>(indice)
                .map_err(erro)?
                .map(Value::String)
                .unwrap_or(Value::Null)),
            Celula::Jsonb => Ok(linha
                .try_get::<_, Option<Value>>(indice)
                .map_err(erro)?
                .unwrap_or(Value::Null)),
        }
    }
}

fn proxima(numero: &mut usize) -> String {
    let marca = format!("${numero}");
    *numero += 1;
    marca
}

/// O WHERE em SQL, com os parâmetros textuais na ordem. `numero` continua de
/// onde parou, porque UPDATE soma os valores antes das condições.
fn onde_sql(
    filtro: &Filtro,
    colunas: &[(String, String)],
    params: &mut Vec<String>,
    numero: &mut usize,
) -> Result<String> {
    let mut partes = Vec::new();
    for condicao in filtro {
        let (nome, tipo) = conferir_coluna(&condicao.coluna, colunas)?;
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
            // é literal, não padrão que ele improvisa.
            let cru = valor_para_texto(&condicao.valor)?;
            let escapado = cru
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let marca = proxima(numero);
            params.push(format!("%{escapado}%"));
            partes.push(format!("{citada}::text LIKE {marca}"));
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
        let marca = proxima(numero);
        params.push(valor_para_texto(&condicao.valor)?);
        partes.push(format!("{citada} {operador} {}", marca_para(&tipo, &marca)));
    }
    if partes.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!(" WHERE {}", partes.join(" AND ")))
    }
}

impl Motor for Postgres {
    fn fontes(&mut self) -> Result<Vec<String>> {
        let linhas = self.espera(self.cliente.query(FONTES_SQL, &[]))?;
        Ok(linhas.iter().map(|linha| nome_da(linha, 0)).collect::<Result<Vec<_>>>()?)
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
        let celulas = pedidas
            .iter()
            .map(|pedida| {
                let (nome, tipo) = conferir_coluna(pedida, &esquema)?;
                let celula = celula_de_tipo(&tipo);
                Ok((citado(&nome), celula))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut params = Vec::new();
        let mut numero = 1usize;
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let ordenar = match ordem {
            None => String::new(),
            Some((texto, desc)) => {
                let (coluna, desc) = ordem_de(texto, desc, Some(&esquema))?;
                let (nome, _) = conferir_coluna(&coluna, &esquema)?;
                format!(
                    " ORDER BY {} {}",
                    citado(&nome),
                    if desc { "DESC" } else { "ASC" }
                )
            }
        };
        // Uma linha a mais do que o teto: é ela que diz que o corte foi por
        // limite, e não que o banco acabou ali.
        let sql = format!(
            "SELECT {} FROM {}{}{} LIMIT {}",
            Self::selecao(&celulas),
            citado(&conferida),
            onde,
            ordenar,
            teto_de_leitura(limite)
        );
        let referencias = params.iter().map(|p| p as &(dyn tokio_postgres::types::ToSql + Sync)).collect::<Vec<_>>();
        let linhas = self.espera(self.cliente.query(sql.as_str(), &referencias))?;
        let mut saida = Vec::new();
        for linha in &linhas {
            let mut valores = Vec::with_capacity(celulas.len());
            for (indice, (_, celula)) in celulas.iter().enumerate() {
                valores.push(Self::ler(linha, indice, *celula)?);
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
        let mut numero = 1usize;
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let sql = format!("SELECT COUNT(*) FROM {}{}", citado(&conferida), onde);
        let referencias = params.iter().map(|p| p as &(dyn tokio_postgres::types::ToSql + Sync)).collect::<Vec<_>>();
        let linha = self.espera(self.cliente.query_one(sql.as_str(), &referencias))?;
        Ok(linha.try_get::<_, i64>(0).map_err(erro)?.max(0) as u64)
    }

    fn inserir(&mut self, fonte: &str, valores: &Map<String, Value>) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if valores.is_empty() {
            bail!(tr("erros.bancoValoresVazios", &[]));
        }
        let mut colunas_sql = Vec::new();
        let mut valores_sql = Vec::new();
        let mut params = Vec::new();
        let mut numero = 1usize;
        for (coluna, valor) in valores {
            let (nome, tipo) = conferir_coluna(coluna, &esquema)?;
            colunas_sql.push(citado(&nome));
            if valor.is_null() {
                valores_sql.push("NULL".to_string());
            } else {
                let marca = proxima(&mut numero);
                params.push(valor_para_texto(valor)?);
                valores_sql.push(marca_para(&tipo, &marca));
            }
        }
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            citado(&conferida),
            colunas_sql.join(", "),
            valores_sql.join(", ")
        );
        let referencias = params.iter().map(|p| p as &(dyn tokio_postgres::types::ToSql + Sync)).collect::<Vec<_>>();
        self.espera(self.cliente.execute(sql.as_str(), &referencias))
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
        let mut numero = 1usize;
        for (coluna, valor) in valores {
            let (nome, tipo) = conferir_coluna(coluna, &esquema)?;
            if valor.is_null() {
                atribuicoes.push(format!("{} = NULL", citado(&nome)));
            } else {
                let marca = proxima(&mut numero);
                params.push(valor_para_texto(valor)?);
                atribuicoes.push(format!("{} = {}", citado(&nome), marca_para(&tipo, &marca)));
            }
        }
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let sql = format!(
            "UPDATE {} SET {}{}",
            citado(&conferida),
            atribuicoes.join(", "),
            onde
        );
        let referencias = params.iter().map(|p| p as &(dyn tokio_postgres::types::ToSql + Sync)).collect::<Vec<_>>();
        self.espera(self.cliente.execute(sql.as_str(), &referencias))
    }

    fn apagar(&mut self, fonte: &str, filtro: &Filtro) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if filtro.is_empty() {
            bail!(tr("erros.bancoOndeObrigatorio", &[]));
        }
        let mut params = Vec::new();
        let mut numero = 1usize;
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let sql = format!("DELETE FROM {}{}", citado(&conferida), onde);
        let referencias = params.iter().map(|p| p as &(dyn tokio_postgres::types::ToSql + Sync)).collect::<Vec<_>>();
        self.espera(self.cliente.execute(sql.as_str(), &referencias))
    }

    fn sql(&mut self, declaracao: &str, limite: usize) -> Result<ResultadoSql> {
        let cronometro = Cronometro::agora();
        let declaracao = declaracao.trim();
        let declaracao = declaracao.strip_suffix(';').unwrap_or(declaracao).trim();
        if declaracao.is_empty() {
            bail!(tr("erros.bancoSqlVazio", &[]));
        }
        let preparada = self.espera(self.cliente.prepare(declaracao))?;
        // O banco mesmo classifica: uma declaração que devolve colunas é
        // consulta; as outras, escrita. Nenhuma lista de palavras no meio.
        if preparada.columns().is_empty() {
            let afetadas = self.espera(self.cliente.execute(&preparada, &[]))?;
            return Ok(ResultadoSql::Afetadas(afetadas));
        }
        // A consulta volta embrulhada: colunas nativas de pé, as demais com
        // `::text` — uma única execução, os nomes preservados.
        let celulas = preparada
            .columns()
            .iter()
            .map(|coluna| (citado(coluna.name()), celula_de_oid(coluna.type_())))
            .collect::<Vec<_>>();
        let sql = format!(
            "SELECT {} FROM ({declaracao}) AS \"__aether_consulta__\" LIMIT {}",
            Self::selecao(&celulas),
            teto_de_leitura(limite)
        );
        let linhas = self.espera(self.cliente.query(sql.as_str(), &[]))?;
        let mut saida = Vec::new();
        for linha in &linhas {
            let mut valores = Vec::with_capacity(celulas.len());
            for (indice, (_, celula)) in celulas.iter().enumerate() {
                valores.push(Self::ler(linha, indice, *celula)?);
            }
            saida.push(valores);
        }
        let (linhas, truncado) = aparar_no_teto(saida, limite);
        Ok(ResultadoSql::Consulta(Consulta {
            colunas: preparada.columns().iter().map(|c| c.name().to_string()).collect(),
            linhas,
            truncado,
            duracao_ms: cronometro.ms(),
        }))
    }
}

fn erro_abrir(e: tokio_postgres::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoAbrir", &[("detalhe", &detalhe_de(&e))]))
}

fn erro(e: tokio_postgres::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoErro", &[("detalhe", &detalhe_de(&e))]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bancos::config::{conexao_de_teste, Tipo};
    use crate::bancos::motor::Condicao;
    use serde_json::json;

    /// O valor do filtro é parâmetro ligado, nunca texto do WHERE. Um objeto com
    /// chave `$` é a gramática do Mongo — o `filtro_de` deixa ele passar de
    /// propósito porque a forma não é o perigo, o destino é — e a aspa com
    /// `OR 1=1` é o clássico. Os dois têm de sair do texto e entrar em `params`.
    ///
    /// Esta é a defesa em profundidade que `docs/melhorias/SEC.md` pedia no
    /// `filtro_de`. Medir mostrou que ela já mora na borda de cada motor: os
    /// cinco SQL ligam o valor (`$n` aqui) e o Mongo recusa chave `$` em qualquer
    /// profundidade em `json_para_bson`. Um corte genérico no `filtro_de` só
    /// tiraria do usuário a busca por uma coluna JSON cujo conteúdo literal
    /// começa com `$` — os DBRefs `{"$ref": …}`, por exemplo.
    #[test]
    fn o_valor_do_filtro_e_parametro_e_nunca_texto_da_sql() {
        let colunas = vec![("c".to_string(), "text".to_string())];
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
        let mut params: Vec<String> = Vec::new();
        let onde = onde_sql(&filtro, &colunas, &mut params, &mut 1)
            .expect("as duas condições traduzem");
        assert!(!onde.contains("$ne"), "o operador virou texto do WHERE: {onde}");
        assert!(!onde.contains("OR 1=1"), "a aspa do modelo apareceu no texto: {onde}");
        assert!(
            onde.contains("$1") && onde.contains("$2"),
            "sem as duas marcas não há parâmetro ligado: {onde}"
        );
        assert_eq!(params.len(), 2, "uma condição, um parâmetro");
        assert_eq!(params[0], r#"{"$ne":null}"#, "o JSON tinha de chegar inteiro ao parâmetro");
        assert_eq!(params[1], "%x' OR 1=1 --%", "o LIKE escapado tinha de vir no parâmetro");
    }

    /// A escolha do canal sai da flag. O estado da ficha é legível de verdade
    /// (`Config::get_ssl_mode`), então isto mede o que o driver vai fazer, não
    /// uma cópia da decisão.
    #[test]
    fn a_flag_de_tls_escolhe_o_modo_ssl_da_ficha() {
        let mut lisa = conexao_de_teste(Tipo::Postgres);
        lisa.tls_verificado = false;
        assert_eq!(
            ficha_de(&lisa, "").get_ssl_mode(),
            SslMode::Prefer,
            "sem a marca, sobe ao TLS quando o servidor sabe e cai para texto puro quando não"
        );

        let mut conferida = conexao_de_teste(Tipo::Postgres);
        conferida.tls_verificado = true;
        assert_eq!(
            ficha_de(&conferida, "").get_ssl_mode(),
            SslMode::Require,
            "com a marca, o modo mais forte: sem queda para texto puro"
        );
    }

    /// Nem a porta, nem o host, nem o nome do banco mudam a postura: só a flag.
    #[test]
    fn o_numero_escrito_a_mao_nao_escolhe_o_canal() {
        let mut outra_porta = conexao_de_teste(Tipo::Postgres);
        outra_porta.porta = Some(5433);
        outra_porta.host = "127.0.0.1".into();
        outra_porta.banco = "outro".into();
        assert_eq!(outra_porta.porta_efetiva(), 5433, "a porta dita continua valendo");
        outra_porta.tls_verificado = false;
        assert_eq!(ficha_de(&outra_porta, "").get_ssl_mode(), SslMode::Prefer);

        outra_porta.tls_verificado = true;
        assert_eq!(ficha_de(&outra_porta, "").get_ssl_mode(), SslMode::Require);
    }

    /// O endereço e a credencial não dependem da flag: a mesma conexão aponta
    /// para o mesmo lugar com ou sem ela, e a senha só entra quando existe.
    #[test]
    fn a_flag_nao_troca_o_que_a_ficha_aponta() {
        use tokio_postgres::config::Host;
        let lisa = ficha_de(&conexao_de_teste(Tipo::Postgres), "");
        let mut com_flag = conexao_de_teste(Tipo::Postgres);
        com_flag.tls_verificado = true;
        let conferida = ficha_de(&com_flag, "");
        for ficha in [lisa, conferida] {
            assert!(
                matches!(ficha.get_hosts().first(), Some(Host::Tcp(h)) if h == "10.0.0.8"),
                "a flag não escolhe o servidor"
            );
            assert_eq!(ficha.get_ports(), [5432], "a porta de fábrica de cada família");
            assert_eq!(ficha.get_dbname(), Some("estoque"));
        }
    }

    /// Não há prazo a escrever na ficha: o `statement_timeout` de quinze
    /// segundos cortava a consulta legítima e devolvia ao dono um erro no lugar
    /// do resultado. A ficha abre sem opção nenhuma de prazo.
    #[test]
    fn a_ficha_nao_leva_prazo_para_o_servidor() {
        let ficha = ficha_de(&conexao_de_teste(Tipo::Postgres), "");
        assert_eq!(
            ficha.get_options(),
            None,
            "sem prazo, nenhum `-c statement_timeout` entra na abertura"
        );
    }

    /// O nome da ordem continua sendo conferido no schema real; texto de SQL
    /// não vira coluna, e o erro ajuda o modelo a corrigir a chamada.
    #[test]
    fn coluna_de_ordem_invalida_lista_as_validas_e_o_exemplo() {
        let schema = vec![
            ("id".to_string(), "integer".to_string()),
            ("qt_venda".to_string(), "integer".to_string()),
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

    /// A conferência de fonte e colunas cabe numa consulta ao catálogo: duas
    /// tabelas do information_schema unidas, uma ida. Duas strings separadas é o
    /// que fazia a leitura pagar duas viagens.
    #[test]
    fn o_catalogo_de_uma_fonte_e_uma_ida_s() {
        assert!(ESQUEMA_SQL.contains("information_schema.tables"));
        assert!(ESQUEMA_SQL.contains("information_schema.columns"));
        assert_eq!(
            ESQUEMA_SQL.matches(';').count(),
            0,
            "o catálogo de uma fonte tem de caber numa declaração"
        );
        assert!(
            ESQUEMA_SQL.contains("LOWER(t.table_name) = LOWER($1)"),
            "sem a conferência insensível no servidor, a fonte digitada em outra caixa sumiria"
        );
    }

    /// O prazo é o do dono, e o relógio que corta primeiro é o do banco: sem
    /// número no cadastro uma ida longa volta com o resultado; com número, uma
    /// ida que acaba depois dele CONTINUA voltando — quem expira é o
    /// `statement_timeout` do servidor, e o cliente só entra em cena quando o
    /// servidor não responde nem ao cancelamento. A frase que o modelo lê carrega
    /// o número do cadastro, não o da espera do cliente. O `timeout` nasce dentro
    /// do `block_on`, então não há reactor a exigir.
    #[test]
    fn a_espera_obedece_ao_prazo_do_cadastro() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let ida = || async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            Ok::<u32, tokio_postgres::Error>(7)
        };
        assert_eq!(
            esperar_prazo(runtime, None, None, None, ida()).expect("sem prazo, a ida termina"),
            7
        );
        assert_eq!(
            esperar_prazo(
                runtime,
                Some(std::time::Duration::from_millis(20)),
                None,
                None,
                ida()
            )
            .expect("o prazo é do servidor: o cliente espera um segundo mais"),
            7
        );
        let muda = || async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            Ok::<u32, tokio_postgres::Error>(7)
        };
        let erro = esperar_prazo(
            runtime,
            Some(std::time::Duration::from_millis(20)),
            None,
            None,
            muda(),
        )
        .expect_err("um servidor que não responde não segura a conversa");
        assert_eq!(
            erro.to_string(),
            tr("erros.tempoEsgotado", &[("segundos", "0")]),
            "a frase traz o número que está no cadastro, não o da espera do cliente"
        );
    }

    /// A parada do turno corta a espera de um servidor mudo, e corta sem prazo no
    /// cadastro: os dois relógios são independentes, e o `Parar` não precisa que o
    /// dono tenha escrito um número para valer. A `muda` de 30 s é a medida — uma
    /// resposta em menos de um segundo só existe porque a outra ponta da corrida
    /// venceu.
    #[test]
    fn a_parada_do_turno_corta_a_espera_de_um_servidor_mudo() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let partida = std::time::Instant::now();
        let erro = esperar_prazo(
            runtime,
            None,
            Some(std::sync::Arc::new(|| true)),
            None,
            async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<u32, tokio_postgres::Error>(7)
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

    /// A parada que acende durante a espera, e não antes: é o `Parar` apertado no
    /// meio de uma consulta. O contador de leituras é o que prova que a espera
    /// pergunta de novo — um `ate_parada` que olha o predicado uma vez e dorme até
    /// o fim devolve a mesma resposta, só que trinta segundos depois.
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
                Ok::<u32, tokio_postgres::Error>(7)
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

    /// A parada baixa deixa a ida chegar: a corrida não engole a resposta de quem
    /// não parou. Sem este teste, um `select!` com o ramo errado primeiro — ou um
    /// predicado que lê o slot errado — cortaria toda consulta normal.
    #[test]
    fn a_parada_baixa_deixa_a_consulta_chegar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let parada: super::super::Parada = std::sync::Arc::new(|| false);
        assert_eq!(
            esperar_prazo(runtime, None, Some(parada), None, ida_curta()).expect("a ida termina"),
            7
        );
    }

    /// O `poll` da viagem é onde o driver fala com o mundo, então o que importa é
    /// que uma parada já acesa não deixe a viagem começar. A marca abaixo é a
    /// prova: o `select!` enviesado fecha o outro ramo sem polí-lo nenhuma vez. É
    /// o teste que a roda de `local/web.rs:2815` escreve para o mesmo defeito, do
    /// lado do banco.
    #[test]
    fn uma_parada_ja_acendida_nao_deixa_a_ida_comecar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let polida = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marca = polida.clone();
        let erro = esperar_prazo(
            runtime,
            None,
            Some(std::sync::Arc::new(|| true)),
            None,
            async move {
                marca.store(true, std::sync::atomic::Ordering::Relaxed);
                Ok::<u32, tokio_postgres::Error>(7)
            },
        )
        .expect_err("parada acesa devolve resultado mesmo assim");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            !polida.load(std::sync::atomic::Ordering::Relaxed),
            "a viagem foi polida com a parada já acesa"
        );
    }

    /// A parada que vence não devolve só `pedido cancelado` ao turno: ela avisa o
    /// servidor. Este é o teste do fio inteiro — `correndo_com_corte` dispara a
    /// alça, `esperar_prazo` a entrega, e `abrir` a constrói com o que a conexão tem.
    /// Sem ele, a alça pode existir no `Postgres` e nunca chegar a uma viagem, e a
    /// suíte continua verde enquanto o backend dorme os oito segundos inteiros.
    #[test]
    fn a_viagem_cortada_pede_para_o_servidor_parar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let pedidos = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let marcado = pedidos.clone();
        let corte: super::super::Corte =
            std::sync::Arc::new(move || {
                marcado.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
        let erro = esperar_prazo(
            runtime,
            None,
            Some(std::sync::Arc::new(|| true)),
            Some(corte.clone()),
            async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<u32, tokio_postgres::Error>(7)
            },
        )
        .expect_err("a parada tinha de vencer");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert_eq!(
            pedidos.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "a viagem foi abandonada sem pedir ao servidor que parasse"
        );

        // O mesmo corte com a parada baixa não dispara nada: ninguém pede cancelamento
        // de uma consulta que respondeu.
        let outros = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let marcado = outros.clone();
        let corte: super::super::Corte =
            std::sync::Arc::new(move || {
                marcado.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
        assert_eq!(
            esperar_prazo(runtime, None, Some(std::sync::Arc::new(|| false)), Some(corte), ida_curta())
                .expect("a ida termina"),
            7
        );
        assert_eq!(
            outros.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "o corte rodou numa viagem que não foi cortada"
        );
    }

    /// A alça tem de nascer na abertura e sair em cada espera. Os dois pontos são
    /// texto deste arquivo, e a régua é o texto: o que ela protege não é a sintaxe,
    /// é a ligação entre as duas pontas — uma `espera` que esquecesse o `self.corte`
    /// compila, passa em todos os testes acima (que passam `None`) e devolve o
    /// defeito medido da §8 no primeiro servidor vivo.
    #[test]
    fn a_conexao_constroi_a_alca_e_a_espera_a_usa() {
        let arquivo = include_str!("postgres.rs");
        let abrir = arquivo
            .split("pub fn abrir(conexao: &Conexao, parada: Option<Parada>) -> Result<Self> {")
            .nth(1)
            .and_then(|depois| depois.split("\n    }").next())
            .expect("abrir existe neste arquivo");
        assert!(
            abrir.contains("corte_de(runtime, &cliente"),
            "a abertura não constrói a alça de cancelamento da conexão"
        );
        assert!(
            abrir.contains("corte: Some("),
            "a alça construída não chega ao `Postgres`"
        );
        let espera = arquivo
            .split("fn espera<T>(")
            .nth(1)
            .and_then(|depois| depois.split("\n    }").next())
            .expect("espera existe neste arquivo");
        assert!(
            espera.contains("self.corte.clone()"),
            "a espera descarta a alça: o Parar voltaria a derrubar só o lado daqui"
        );
    }

    /// Quem é cortado no meio é deixado no chão: o futuro da ida corre até o fim
    /// do `block_on` só se ninguém mandar parar. A bandeira de `Drop` é a única
    /// forma de ver isso sem servidor — com um de verdade, a medição seria o
    /// soquete fechado, que é o §medido-depois deste dossiê.
    #[test]
    fn a_ida_cortada_e_deixada_no_chao() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let largada = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let viagem = Largada {
            largada: largada.clone(),
        };
        let erro = esperar_prazo(
            runtime,
            None,
            Some(std::sync::Arc::new(|| true)),
            None,
            async move {
                let _viagem = viagem;
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<u32, tokio_postgres::Error>(7)
            },
        );
        assert!(erro.is_err(), "a ida não foi cortada: {erro:?}");
        assert!(
            largada.load(std::sync::atomic::Ordering::Relaxed),
            "a viagem cortada seguiu viva depois do corte"
        );
    }

    struct Largada {
        largada: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Drop for Largada {
        fn drop(&mut self) {
            self.largada.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    async fn ida_curta() -> std::result::Result<u32, tokio_postgres::Error> {
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        Ok(7)
    }

    /// O outro lado do fio, e o único que um futuro emprestado não prova: a
    /// parada que `abrir_para` entrega é a mesma que a própria abertura disputa.
    /// Contra uma porta fechada de `127.0.0.1` — não é servidor de ninguém e
    /// devolve recusa em vez de silenciar — a abertura sem guarda leva dois
    /// segundos e a frase do motorista; com a parada acesa volta
    /// `pedidoCancelado` antes de um segundo, e a ligação nunca é tentada.
    #[test]
    fn a_parada_corta_antes_de_abrir_o_canal() {
        let mut conexao = conexao_de_teste(Tipo::Postgres);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        // `Postgres` não é `Debug` (o cliente do driver não é), então a recusa é lida à mão.
        let erro = match Postgres::abrir(&conexao, Some(std::sync::Arc::new(|| true))) {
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
    /// anterior: com a parada baixa, o mesmo endereço chega ao `tokio_postgres` e
    /// demora. Medido nesta máquina — 2,048 s até a recusa do soquete, que o
    /// driver embrulha em `erros.bancoAbrir`. Uma porta que silenciasse em vez de
    /// recusar esticaria esta espera, e é por isso que o endereço é o de casa.
    #[test]
    fn sem_a_parada_o_mesmo_endereco_chega_ao_driver() {
        let mut conexao = conexao_de_teste(Tipo::Postgres);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        let erro = match Postgres::abrir(&conexao, Some(std::sync::Arc::new(|| false))) {
            Ok(_) => panic!("não há Postgres nesta porta"),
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

    /// O que só um servidor de verdade responde: com a flag ligada contra um
    /// Postgres que não fala TLS, a ligação tem de falhar — nunca cair para texto
    /// puro. Este teste continua apontando para o endereço de mentira; a versão
    /// medida é `com_a_flag_ligada_o_postgres_de_texto_puro_e_recusado`, em
    /// `motor::vivo`, que rodou contra um Postgres 17.11 vivo e devolveu «o canal
    /// TLS desta conexão não fechou: error performing TLS handshake: server does
    /// not support TLS» (§8 de `docs/melhorias/BANCOS.md`).
    #[ignore = "precisa de um Postgres real; sem servidor não há aperto de mão para medir, e um falso diria o contrário do que a rede faz"]
    #[test]
    fn com_a_flag_ligada_texto_puro_nunca_e_aceito() {
        let mut conferida = conexao_de_teste(Tipo::Postgres);
        conferida.tls_verificado = true;
        assert!(
            Postgres::abrir(&conferida, None).is_err(),
            "a marca exige canal cifrado: sem TLS no servidor, a ligação é recusada"
        );
    }
}
