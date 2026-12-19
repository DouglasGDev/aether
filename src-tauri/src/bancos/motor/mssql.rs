//! O motor SQL Server: protocolo TDS em Rust puro pelo tiberius, sem cliente
//! nativo e sem ODBC.
//!
//! Duas regras valem aqui como nos demais motores: identificadores são
//! conferidos contra `information_schema` antes de entrar entre colchetes, e
//! valores sempre saem como parâmetros `@Pn`. O que muda é a leitura: colunas
//! que o tiberius não tipa sem atraso extra (temporal, decimal, uuid, binário)
//! são convertidas para `nvarchar(max)` no próprio SELECT — o banco renderiza
//! o texto canônico, e nada chega como adivinhação. Para o SQL livre, o
//! `sp_describe_first_result_set` descreve o resultado antes da execução: é
//! ele quem diz consulta de escrita sem executar nada, e é dele que saem os
//! tipos das colunas do embrulho. O driver é assíncrono: a conexão é da
//! chamada, mas o agendador é do processo — ver `super::agendador`.

use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;
use tiberius::{AuthMethod, Client, Config, EncryptionLevel, ExecuteResult, Row};

type ClienteTds = Client<tokio_util::compat::Compat<TcpStream>>;

pub struct Mssql {
    runtime: &'static tokio::runtime::Runtime,
    cliente: ClienteTds,
    /// O prazo que o dono pediu nesta conexão; `None` é sem prazo.
    prazo: Option<std::time::Duration>,
    /// O «já pode parar» de quem abriu; `None` é a chamada de ninguém que pare.
    parada: Option<Parada>,
}

/// Como ler uma coluna do resultado. `Texto` cobre também o que o SELECT
/// converteu para `nvarchar(max)` — a leitura é sempre do tipo que o SQL
/// produz, nunca de um palpite.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Celula {
    Inteiro8,
    Inteiro16,
    Inteiro32,
    Inteiro64,
    Real32,
    Real64,
    Booleana,
    Texto,
}

/// O tipo sem parênteses: `nvarchar(50)` e `varchar(max)` são o mesmo texto.
fn base_de(tipo: &str) -> &str {
    tipo.split('(').next().unwrap_or(tipo).trim()
}

fn celula_de(tipo: &str) -> Celula {
    match base_de(tipo) {
        "tinyint" => Celula::Inteiro8,
        "smallint" => Celula::Inteiro16,
        "int" => Celula::Inteiro32,
        "bigint" => Celula::Inteiro64,
        "real" => Celula::Real32,
        "float" => Celula::Real64,
        "bit" => Celula::Booleana,
        _ => Celula::Texto,
    }
}

/// A expressão do SELECT para uma coluna. Numéricos e booleanos ficam nativos;
/// todo o resto vira `nvarchar(max)` — binário com o estilo 2, que é hex sem
/// o `0x`.
fn fragmento(tipo: &str, citada: &str) -> String {
    match base_de(tipo) {
        "tinyint" | "smallint" | "int" | "bigint" | "bit" | "real" | "float" => citada.to_string(),
        "binary" | "varbinary" | "image" => {
            format!("CONVERT(nvarchar(max), {citada}, 2)")
        }
        _ => format!("CAST({citada} AS nvarchar(max))"),
    }
}

fn citado(nome: &str) -> String {
    format!("[{}]", nome.replace(']', "]]"))
}

/// A ida única ao catálogo de uma fonte: a tabela conferida e as colunas dela,
/// na ordem e com o nome que o próprio banco grafa. `LOWER(...) = LOWER(@P1)` é
/// o que fazia a conferência da lista ser insensível, sem trazer a lista inteira.
const ESQUEMA_SQL: &str = "SELECT t.table_name, c.column_name, c.data_type \
     FROM information_schema.tables AS t \
     JOIN information_schema.columns AS c \
       ON c.table_schema = t.table_schema AND c.table_name = t.table_name \
     WHERE t.table_schema = SCHEMA_NAME() AND t.table_type = 'BASE TABLE' \
       AND LOWER(t.table_name) = LOWER(@P1) \
     ORDER BY c.ordinal_position";

/// As tabelas do esquema atual, para a lista que o dono vê — uma viagem só, e
/// `bancos_tabelas` não descreve coluna nenhuma delas.
const FONTES_SQL: &str = "SELECT table_name FROM information_schema.tables \
     WHERE table_schema = SCHEMA_NAME() AND table_type = 'BASE TABLE' \
     ORDER BY table_name";

fn nome_da(linha: &Row, indice: usize) -> Result<String> {
    Ok(linha
        .try_get::<&str, _>(indice)
        .map_err(erro)?
        .unwrap_or_default()
        .to_string())
}

fn conferir_coluna(coluna: &str, conhecidas: &[(String, String)]) -> Result<(String, String)> {
    conhecidas
        .iter()
        .find(|(nome, _)| nome.eq_ignore_ascii_case(coluna))
        .cloned()
        .ok_or_else(|| erro_coluna_invalida(coluna, conhecidas))
}

/// Um valor do JSON tipado pelo que o TDS entende. Número inteiro vai como
/// bigint e real como float: o SQL Server converte implicitamente para o tipo
/// da coluna na comparação, e objeto JSON vira texto — recusa é do banco.
enum ValorTds {
    Inteiro(i64),
    Real(f64),
    Booleano(bool),
    Texto(String),
}

fn para_tds(valor: &Value) -> Result<ValorTds> {
    match valor {
        Value::Bool(b) => Ok(ValorTds::Booleano(*b)),
        Value::Number(n) => Ok(match n.as_i64() {
            Some(i) => ValorTds::Inteiro(i),
            None => ValorTds::Real(n.as_f64().unwrap_or(0.0)),
        }),
        Value::String(texto) => Ok(ValorTds::Texto(texto.clone())),
        Value::Object(_) | Value::Array(_) => Ok(ValorTds::Texto(valor.to_string())),
        Value::Null => bail!(tr("erros.filtroValorInvalido", &[])),
    }
}

fn referencias(valores: &[ValorTds]) -> Vec<&dyn tiberius::ToSql> {
    valores
        .iter()
        .map(|valor| match valor {
            ValorTds::Inteiro(i) => i as &dyn tiberius::ToSql,
            ValorTds::Real(r) => r as &dyn tiberius::ToSql,
            ValorTds::Booleano(b) => b as &dyn tiberius::ToSql,
            ValorTds::Texto(t) => t as &dyn tiberius::ToSql,
        })
        .collect()
}

fn proxima(numero: &mut usize) -> String {
    let marca = format!("@P{numero}");
    *numero += 1;
    marca
}

/// O WHERE em SQL, com marcas `@Pn` e os valores na ordem.
fn onde_sql(
    filtro: &Filtro,
    colunas: &[(String, String)],
    params: &mut Vec<ValorTds>,
    numero: &mut usize,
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
            // "contendo" é LIKE sobre texto: a conversão é explícita para não
            // depender de coerção implícita em coluna numérica.
            let cru = match &condicao.valor {
                Value::String(texto) => texto.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => bail!(tr("erros.filtroValorInvalido", &[])),
            };
            let escapado = cru
                .replace('[', "[[]")
                .replace('%', "[%]")
                .replace('_', "[_]");
            let marca = proxima(numero);
            params.push(ValorTds::Texto(format!("%{escapado}%")));
            partes.push(format!("CAST({citada} AS nvarchar(max)) LIKE {marca}"));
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
        params.push(para_tds(&condicao.valor)?);
        partes.push(format!("{citada} {operador} {marca}"));
    }
    if partes.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!(" WHERE {}", partes.join(" AND ")))
    }
}

/// O que a conexão pede do canal TDS. Duas possibilidades, e nenhuma delas é
/// um número: quem decide é a flag `tls_verificado` do cadastro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confianca {
    /// Como era antes da flag existir: qualquer certificado é aceito. Numa rede
    /// local com servidor auto-assinado — o caso mais comum desta máquina — é o
    /// que deixa a ligação de pé.
    ConfiarEmQualquerCertificado,
    /// O certificado do servidor só vale se a cadeia da máquina o reconhecer,
    /// e o tráfego sai cifrado de ponta a ponta.
    Conferido,
}

/// A única leitura da flag neste motor. Medível sem servidor: o `Config` do
/// tiberius guarda seus campos como `pub(crate)` e não devolve a postura, então
/// a decisão vive aqui, separada da aplicação.
fn confianca_da(conexao: &Conexao) -> Confianca {
    if conexao.tls_verificado {
        Confianca::Conferido
    } else {
        Confianca::ConfiarEmQualquerCertificado
    }
}

/// A ficha do tiberius, inteira, a partir do cadastro. Nada aqui depende de
/// porta ou host: mudar a porta não muda a confiança, e confiar é sempre um
/// ato do cadastro, nunca um número escrito à mão.
fn ficha_de(conexao: &Conexao, senha: &str) -> Config {
    let mut ficha = Config::new();
    ficha.host(conexao.host.trim());
    ficha.port(conexao.porta_efetiva());
    if !conexao.banco.trim().is_empty() {
        ficha.database(conexao.banco.trim());
    }
    ficha.authentication(AuthMethod::sql_server(conexao.usuario.trim(), senha));
    match confianca_da(conexao) {
        // Sem a marca, o comportamento é o de sempre: confiar. A certificação
        // é da rede do dono, e sem confiar aqui o login falha no certificado
        // antes de qualquer SQL ser falado.
        Confianca::ConfiarEmQualquerCertificado => ficha.trust_cert(),
        // Marcada: nada de `trust_cert`. A cifra é obrigada (o tiberius já
        // traz `native-tls`, e `Required` é o que ele usa por defeito — dito
        // aqui para a intenção ficar no código, não herdada de um defeito) e o
        // certificado passa pela cadeia do sistema.
        Confianca::Conferido => ficha.encryption(EncryptionLevel::Required),
    }
    ficha
}

/// A espera com o prazo do dono — e com o «já pode parar» de quem chamou. Sem
/// prazo nenhum quando ele não escreveu um. O `timeout` nasce DENTRO do
/// `block_on`: o `Sleep` do prazo não se constrói fora de um agendador.
///
/// A parada não é um terceiro relógio: não tem número e vence os outros dois
/// porque é o dono da conversa dizendo que a resposta não vale mais.
fn esperar_prazo<T>(
    runtime: &'static tokio::runtime::Runtime,
    prazo: Option<std::time::Duration>,
    parada: Option<Parada>,
    futuro: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    runtime.block_on(correndo_com_parada(parada, async move {
        match prazo {
            Some(prazo) => tokio::time::timeout(prazo, futuro)
                .await
                .map_err(|_| erro_de_prazo(prazo))?,
            None => futuro.await,
        }
    }))?
}

fn esperar<T>(
    runtime: &'static tokio::runtime::Runtime,
    parada: Option<Parada>,
    futuro: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    esperar_prazo(runtime, None, parada, futuro)
}

impl Mssql {
    pub fn abrir(conexao: &Conexao, parada: Option<Parada>) -> Result<Self> {
        let senha = conexao.senha()?;
        let ficha = ficha_de(conexao, senha.as_str());
        let runtime = super::agendador()?;
        // A parada vale na abertura: aqui ela pega os dois tempos — o
        // `TcpStream::connect` de um host mudo e o `Client::connect` do aperto de
        // mão TDS, que é onde uma instância nomeada demora.
        let cliente = esperar(
            runtime,
            parada.clone(),
            async {
                let tcp = TcpStream::connect(ficha.get_addr())
                    .await
                    .map_err(|e| anyhow!(tr("erros.bancoAbrir", &[("detalhe", &e.to_string())])))?;
                tcp.set_nodelay(true)
                    .map_err(|e| anyhow!(tr("erros.bancoAbrir", &[("detalhe", &e.to_string())])))?;
                Client::connect(ficha, tcp.compat_write()).await.map_err(erro_abrir)
            },
        )?;
        Ok(Self { runtime, cliente, prazo: super::prazo_de(conexao), parada })
    }

    /// Uma consulta com parâmetros, lendo o primeiro resultado inteiro. O que se
    /// materializa aqui é o que o próprio SQL pediu — `TOP (teto)` em toda
    /// leitura — e nunca o que o servidor resolveu mandar.
    fn linhas(&mut self, sql: &str, refs: &[&dyn tiberius::ToSql]) -> Result<Vec<Row>> {
        esperar_prazo(self.runtime, self.prazo, self.parada.clone(), async {
            let stream = self.cliente.query(sql, refs).await.map_err(erro)?;
            stream.into_first_result().await.map_err(erro)
        })
    }

    /// Uma escrita com parâmetros, com o total de linhas afetadas que o banco
    /// reportou.
    fn escrita(&mut self, sql: &str, refs: &[&dyn tiberius::ToSql]) -> Result<u64> {
        esperar_prazo(self.runtime, self.prazo, self.parada.clone(), async {
            let resultado: ExecuteResult = self.cliente.execute(sql, refs).await.map_err(erro)?;
            Ok(resultado.total())
        })
    }

    /// A única ida ao catálogo que uma leitura precisa: a fonte conferida e as
    /// colunas dela, juntas. Antes eram duas — a lista de tabelas inteira e,
    /// dentro dela, a fonte que o chamador já podia ter pedido direto.
    fn esquema_de(&mut self, fonte: &str) -> Result<(String, Vec<(String, String)>)> {
        let linhas = self.linhas(ESQUEMA_SQL, &[&fonte])?;
        let Some(primeira) = linhas.first() else {
            return Err(anyhow!(tr("erros.bancoFonteInexistente", &[("fonte", fonte)])));
        };
        let conferida = nome_da(primeira, 0)?;
        let mut esquema = Vec::with_capacity(linhas.len());
        for linha in &linhas {
            let nome = nome_da(linha, 1)?;
            if nome.is_empty() {
                continue;
            }
            esquema.push((nome, nome_da(linha, 2).unwrap_or_default()));
        }
        Ok((conferida, esquema))
    }

    fn ler(linha: &Row, indice: usize, celula: Celula) -> Result<Value> {
        match celula {
            Celula::Inteiro8 => Ok(linha
                .try_get::<u8, _>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Inteiro16 => Ok(linha
                .try_get::<i16, _>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Inteiro32 => Ok(linha
                .try_get::<i32, _>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Inteiro64 => Ok(linha
                .try_get::<i64, _>(indice)
                .map_err(erro)?
                .map(|v| Value::Number(v.into()))
                .unwrap_or(Value::Null)),
            Celula::Real32 => Ok(linha
                .try_get::<f32, _>(indice)
                .map_err(erro)?
                .and_then(|v| serde_json::Number::from_f64(v as f64).map(Value::Number))
                .unwrap_or(Value::Null)),
            Celula::Real64 => Ok(linha
                .try_get::<f64, _>(indice)
                .map_err(erro)?
                .and_then(|v| serde_json::Number::from_f64(v).map(Value::Number))
                .unwrap_or(Value::Null)),
            Celula::Booleana => Ok(linha
                .try_get::<bool, _>(indice)
                .map_err(erro)?
                .map(Value::Bool)
                .unwrap_or(Value::Null)),
            Celula::Texto => Ok(linha
                .try_get::<&str, _>(indice)
                .map_err(erro)?
                .map(|s| Value::String(s.to_string()))
                .unwrap_or(Value::Null)),
        }
    }
}

use super::{
    Comparacao, Consulta, Cronometro, Filtro, Motor, Parada, ResultadoSql, aparar_no_teto,
    correndo_com_parada, erro_coluna_invalida, erro_de_prazo, ordem_de, teto_de_leitura,
};
use crate::bancos::config::Conexao;
use crate::idiomas::tr;

impl Motor for Mssql {
    fn fontes(&mut self) -> Result<Vec<String>> {
        let linhas = self.linhas(FONTES_SQL, &[])?;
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
            esquema.iter().map(|(nome, _)| nome.clone()).collect::<Vec<_>>()
        } else {
            colunas_pedidas.to_vec()
        };
        let mut celulas = Vec::new();
        for pedida in &pedidas {
            let (nome, tipo) = conferir_coluna(pedida, &esquema)?;
            celulas.push((nome, tipo));
        }
        let selecao = celulas
            .iter()
            .map(|(nome, tipo)| fragmento(tipo, &citado(nome)))
            .collect::<Vec<_>>()
            .join(", ");
        let mut params = Vec::new();
        let mut numero = 1usize;
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let ordenar = match ordem {
            None => String::new(),
            Some((texto, desc)) => {
                let (coluna, desc) = ordem_de(texto, desc, Some(&esquema))?;
                let (nome, _) = conferir_coluna(&coluna, &esquema)?;
                format!(" ORDER BY {} {}", citado(&nome), if desc { "DESC" } else { "ASC" })
            }
        };
        // Uma linha a mais do que o teto: é ela que diz que o corte foi por
        // limite, e não que o banco acabou ali.
        let sql = format!(
            "SELECT TOP ({}) {} FROM {}{}{}",
            teto_de_leitura(limite),
            selecao,
            citado(&conferida),
            onde,
            ordenar
        );
        let refs = referencias(&params);
        let linhas = self.linhas(sql.as_str(), &refs)?;
        let mut saida = Vec::new();
        for linha in &linhas {
            let mut valores = Vec::with_capacity(celulas.len());
            for (indice, (_, tipo)) in celulas.iter().enumerate() {
                valores.push(Self::ler(linha, indice, celula_de(tipo))?);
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
        // COUNT_BIG devolve bigint: o COUNT(*) do SQL Server é int de 32 bits
        // e estouraria numa tabela grande.
        let sql = format!("SELECT COUNT_BIG(*) FROM {}{}", citado(&conferida), onde);
        let refs = referencias(&params);
        let linhas = self.linhas(sql.as_str(), &refs)?;
        let Some(linha) = linhas.first() else {
            return Ok(0);
        };
        Ok(linha.try_get::<i64, _>(0).map_err(erro)?.unwrap_or(0).max(0) as u64)
    }

    fn inserir(&mut self, fonte: &str, valores: &Map<String, Value>) -> Result<u64> {
        let (conferida, esquema) = self.esquema_de(fonte)?;
        if valores.is_empty() {
            bail!(tr("erros.bancoValoresVazios", &[]));
        }
        let mut citadas = Vec::new();
        let mut marcas = Vec::new();
        let mut params = Vec::new();
        let mut numero = 1usize;
        for (coluna, valor) in valores {
            let (nome, _) = conferir_coluna(coluna, &esquema)?;
            citadas.push(citado(&nome));
            if valor.is_null() {
                marcas.push("NULL".to_string());
            } else {
                marcas.push(proxima(&mut numero));
                params.push(para_tds(valor)?);
            }
        }
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            citado(&conferida),
            citadas.join(", "),
            marcas.join(", ")
        );
        let refs = referencias(&params);
        self.escrita(sql.as_str(), &refs)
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
            let (nome, _) = conferir_coluna(coluna, &esquema)?;
            if valor.is_null() {
                atribuicoes.push(format!("{} = NULL", citado(&nome)));
            } else {
                atribuicoes.push(format!("{} = {}", citado(&nome), proxima(&mut numero)));
                params.push(para_tds(valor)?);
            }
        }
        let onde = onde_sql(filtro, &esquema, &mut params, &mut numero)?;
        let sql = format!(
            "UPDATE {} SET {}{}",
            citado(&conferida),
            atribuicoes.join(", "),
            onde
        );
        let refs = referencias(&params);
        self.escrita(sql.as_str(), &refs)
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
        let refs = referencias(&params);
        self.escrita(sql.as_str(), &refs)
    }

    fn sql(&mut self, declaracao: &str, limite: usize) -> Result<ResultadoSql> {
        let cronometro = Cronometro::agora();
        let declaracao = declaracao.trim();
        let declaracao = declaracao.strip_suffix(';').unwrap_or(declaracao).trim();
        if declaracao.is_empty() {
            bail!(tr("erros.bancoSqlVazio", &[]));
        }
        if declaracao.contains(';') {
            bail!(tr("erros.bancoSqlMultipla", &[]));
        }
        // O banco descreve o resultado antes de executar de verdade: zero
        // colunas é escrita; colunas nomeadas são a receita do embrulho.
        let descritas = self.linhas(
            "EXEC sp_describe_first_result_set @tsql = @P1",
            &[&declaracao],
        )?;
        if descritas.is_empty() {
            let refs: Vec<&dyn tiberius::ToSql> = Vec::new();
            return Ok(ResultadoSql::Afetadas(self.escrita(declaracao, &refs)?));
        }
        let mut celulas = Vec::new();
        for linha in &descritas {
            let nome = linha
                .try_get::<&str, _>("name")
                .map_err(erro)?
                .ok_or_else(|| anyhow!(tr("erros.bancoSqlSemNome", &[])))?
                .to_string();
            let tipo = linha
                .try_get::<&str, _>("system_type_name")
                .map_err(erro)?
                .unwrap_or("")
                .to_string();
            celulas.push((nome, tipo));
        }
        let selecao = celulas
            .iter()
            .map(|(nome, tipo)| fragmento(tipo, &citado(nome)))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT TOP ({}) {} FROM ({declaracao}) AS [__aether__]",
            teto_de_leitura(limite),
            selecao
        );
        let refs: Vec<&dyn tiberius::ToSql> = Vec::new();
        let linhas = self.linhas(sql.as_str(), &refs)?;
        let mut saida = Vec::new();
        for linha in &linhas {
            let mut valores = Vec::with_capacity(celulas.len());
            for (indice, (_, tipo)) in celulas.iter().enumerate() {
                valores.push(Self::ler(linha, indice, celula_de(tipo))?);
            }
            saida.push(valores);
        }
        let (linhas, truncado) = aparar_no_teto(saida, limite);
        Ok(ResultadoSql::Consulta(Consulta {
            colunas: celulas.into_iter().map(|(nome, _)| nome).collect(),
            linhas,
            truncado,
            duracao_ms: cronometro.ms(),
        }))
    }
}

fn erro_abrir(e: tiberius::error::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoAbrir", &[("detalhe", &e.to_string())]))
}

fn erro(e: tiberius::error::Error) -> anyhow::Error {
    anyhow!(tr("erros.bancoErro", &[("detalhe", &e.to_string())]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bancos::config::{conexao_de_teste, Tipo};
    use crate::bancos::motor::Condicao;
    use serde_json::json;

    /// Mesma invariant dos outros motores, na marca deste: `@Pn` no texto, o
    /// valor em `params`. Aqui o `LIKE` escapa com colchetes em vez de barra,
    /// então o teste também grava qual escapamento é esperado — trocar um sem
    /// trocar o outro é exatamente o tipo de erro que este caça.
    #[test]
    fn o_valor_do_filtro_e_parametro_e_nunca_texto_da_sql() {
        let colunas = vec![("c".to_string(), "nvarchar(max)".to_string())];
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
        let mut params: Vec<ValorTds> = Vec::new();
        let onde = onde_sql(&filtro, &colunas, &mut params, &mut 1)
            .expect("as duas condições traduzem");
        assert!(!onde.contains("$ne"), "o operador virou texto do WHERE: {onde}");
        assert!(!onde.contains("OR 1=1"), "a aspa do modelo apareceu no texto: {onde}");
        assert!(
            onde.contains("@P1") && onde.contains("@P2"),
            "sem as duas marcas não há parâmetro ligado: {onde}"
        );
        let ValorTds::Texto(igual) = &params[0] else {
            panic!("o JSON do filtro tinha de ligar como texto: WHERE {onde}")
        };
        assert_eq!(igual, r#"{"$ne":null}"#, "o JSON tinha de chegar inteiro ao parâmetro");
        let ValorTds::Texto(como) = &params[1] else {
            panic!("o padrão do LIKE tinha de ligar como texto: WHERE {onde}")
        };
        assert_eq!(como, "%x' OR 1=1 --%", "o LIKE escapado tinha de vir no parâmetro");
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

    /// A coluna sem apelido é o único caso do SQL livre em que não há como
    /// embrulhar a declaração: sem nome não há como citar a coluna no SELECT de
    /// fora, e o `CAST` por tipo que o motor faz depende dessa citação. O que se
    /// resolve sem servidor é o erro ensinar o conserto — `SELECT COUNT(*) FROM
    /// vendas` é a primeira forma que o modelo escreve, e ela tem de voltar com o
    /// `AS` pedido na frase.
    #[test]
    fn a_coluna_sem_apelido_diz_como_apela() {
        let erro = tr("erros.bancoSqlSemNome", &[]);
        for trecho in ["AS", "COUNT(*) AS total", "SQL Server"] {
            assert!(erro.contains(trecho), "{trecho} falta em: {erro}");
        }
    }

    /// O catálogo de uma fonte cabe numa declaração: a tabela conferida e as
    /// colunas dela na mesma junta. Duas viagens — a lista inteira e depois as
    /// colunas — é o que fazia cada leitura pagar duas idas antes de ler nada.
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
            ESQUEMA_SQL.contains("LOWER(t.table_name) = LOWER(@P1)"),
            "sem a conferência insensível no servidor, a fonte digitada em outra caixa sumiria"
        );
        assert!(
            !FONTES_SQL.contains("information_schema.columns"),
            "listar tabelas não descreve coluna nenhuma: é a segunda viagem que sobra aqui"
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
    /// `block_on` ia até o próprio fim, e um `Parar` apertado no meio de uma
    /// consulta devolvia a conversa deixando a ida correr. A corrida mora em
    /// `motor::correndo_com_parada`; os quatro testes abaixo são dela daqui de
    /// dentro, no mesmo desenho medido em `mysql.rs` — sem servidor, porque a
    /// espera de um servidor mudo é justamente um futuro que não acaba.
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
    /// novo: uma leitura única devolveria a mesma resposta trinta segundos depois.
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
    /// acorda sem olhar quem chamou cortaria toda consulta normal.
    #[test]
    fn a_parada_baixa_deixa_a_consulta_chegar() {
        let runtime = super::super::agendador().expect("o agendador do processo nasce");
        let parada: super::super::Parada = std::sync::Arc::new(|| false);
        let resultado = esperar_prazo(
            runtime,
            None,
            Some(parada),
            async {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                Ok::<u32, anyhow::Error>(7)
            },
        );
        assert_eq!(resultado.expect("a ida termina"), 7);
    }

    /// O `poll` da viagem é onde o driver fala com o mundo: uma parada já acesa
    /// não pode deixar a ida começar. É o teste que entrega a ordem leitura/tick
    /// dentro de `ate_parada`.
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

    /// O outro lado do fio, e o único que não se prova com um futuro emprestado:
    /// a parada que `abrir_para` entrega é a mesma que a própria abertura
    /// disputa. Contra uma porta fechada de `127.0.0.1` — que não é servidor de
    /// ninguém e devolve recusa em vez de silenciar — a abertura sem guarda leva
    /// dois segundos e `erros.bancoAbrir`; com a parada acesa volta
    /// `pedidoCancelado` antes de um segundo: `correndo_com_parada` olha a parada
    /// antes de polir a viagem.
    #[test]
    fn a_parada_corta_antes_de_abrir_o_canal() {
        let mut conexao = conexao_de_teste(Tipo::Mssql);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        // `Mssql` não é `Debug` (o cliente TDS não é), então a recusa é lida à mão.
        let erro = match Mssql::abrir(&conexao, Some(std::sync::Arc::new(|| true))) {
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
    /// anterior: com a parada baixa, o mesmo endereço chega ao `tiberius` e
    /// demora. Medido nesta máquina — 2,066 s até o `os error 10061` que a
    /// abertura embrulha em `erros.bancoAbrir`. A frase do soquete é do Windows e
    /// sai no idioma da máquina, então o que se confer aqui é o invólucro nosso,
    /// não a palavra do sistema.
    #[test]
    fn sem_a_parada_o_mesmo_endereco_chega_ao_driver() {
        let mut conexao = conexao_de_teste(Tipo::Mssql);
        conexao.host = "127.0.0.1".into();
        conexao.porta = Some(59999);
        let partida = std::time::Instant::now();
        let erro = match Mssql::abrir(&conexao, Some(std::sync::Arc::new(|| false))) {
            Ok(_) => panic!("não há SQL Server nesta porta"),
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

    /// A confiança sai da flag, e de nada mais. Numeral de porta e host são
    /// escritos à mão pelo dono e não podem, sozinhos, decidir se o canal é
    /// conferido.
    #[test]
    fn a_confianca_tds_sai_da_flag_e_nao_de_um_numero() {
        let mut sem_marca = conexao_de_teste(Tipo::Mssql);
        sem_marca.tls_verificado = false;
        assert_eq!(
            confianca_da(&sem_marca),
            Confianca::ConfiarEmQualquerCertificado,
            "sem a marca fica o comportamento de antes: `trust_cert`"
        );
        sem_marca.porta = Some(1433);
        sem_marca.host = "127.0.0.1".into();
        assert_eq!(
            confianca_da(&sem_marca),
            Confianca::ConfiarEmQualquerCertificado,
            "nem a porta dita nem o host ligam a confiança"
        );
        sem_marca.tls_verificado = true;
        assert_eq!(
            confianca_da(&sem_marca),
            Confianca::Conferido,
            "a marca é a única coisa que muda a postura"
        );
    }

    /// A ficha é uma só para as duas posturas: o que a flag escolhe é a
    /// confiança, nunca o endereço. `Config` do tiberius não devolve os campos
    /// de TLS (são `pub(crate)`), então o que se mede sem servidor é isto.
    #[test]
    fn a_flag_nao_troca_o_endereco_da_ficha() {
        let mut lisa = conexao_de_teste(Tipo::Mssql);
        lisa.tls_verificado = false;
        let mut conferida = conexao_de_teste(Tipo::Mssql);
        conferida.tls_verificado = true;
        assert_eq!(
            ficha_de(&conferida, "").get_addr(),
            ficha_de(&lisa, "").get_addr(),
            "a mesma conexão, com ou sem a flag, aponta para o mesmo lugar"
        );
        let mut outra_porta = conexao_de_teste(Tipo::Mssql);
        outra_porta.tls_verificado = false;
        outra_porta.porta = Some(21433);
        assert_eq!(ficha_de(&outra_porta, "").get_addr(), "10.0.0.8:21433");
    }

    /// O que só um servidor de verdade responde: com a flag ligada, um SQL
    /// Server de certificado auto-assinado tem de ser recusado no certificado
    /// antes de qualquer SQL; desligada, a ligação tem de continuar de pé.
    /// Fica ignorado porque o endereço do cadastro não é um servidor — medir
    /// aqui seria fingir. A versão de verdade rodou: `com_a_flag_ligada_o_mssql_auto_assinado_e_recusado`,
    /// em `motor::vivo`, contra um SQL Server 2022 de contêiner (§8 de
    /// `docs/melhorias/BANCOS.md`).
    #[ignore = "precisa de um SQL Server real com certificado auto-assinado; sem ele a handshake não existe"]
    #[test]
    fn um_servidor_auto_assinado_e_recusado_com_a_flag_ligada() {
        let mut conferida = conexao_de_teste(Tipo::Mssql);
        conferida.tls_verificado = true;
        assert!(
            Mssql::abrir(&conferida, None).is_err(),
            "com a marca, o certificado que a máquina não reconhece tem de barrar a ligação"
        );

        // Sem a marca a postura é a de sempre, mas um SQL Server de verdade
        // numa rede de verdade ainda seria preciso para provar a ligação de pé
        // — o que se mede aqui é que a marca não é o que barra.
        let mut lisa = conexao_de_teste(Tipo::Mssql);
        lisa.tls_verificado = false;
        assert_eq!(confianca_da(&lisa), Confianca::ConfiarEmQualquerCertificado);
    }
}
