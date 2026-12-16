//! As conexões de banco de dados que o dono da máquina cadastrou.
//!
//! Uma conexão diz onde o banco está, quem entra nele e — a parte que é
//! política, não configuração de rede — quais tabelas estão expostas e o que
//! pode ser feito em cada uma. A senha é cifrada aqui, antes de o JSON tocar o
//! disco; o texto em claro só existe na memória, no momento de abrir a conexão.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::sigilo;

/// Hex do relógio mais um contador do processo: duas conexões criadas no mesmo
/// milissegundo não podem dividir id.
static SEQUENCIA: AtomicU64 = AtomicU64::new(0);

fn novo_id() -> String {
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("bd-{agora:x}-{:x}", SEQUENCIA.fetch_add(1, Ordering::Relaxed))
}

/// As famílias que o conector fala. Cada tipo tem um motor próprio em `motor/`,
/// todos em Rust puro: nenhum cliente nativo precisa estar instalado, na mesma
/// regra dos motores de inferência. O Oracle entra pelo driver oficial da
/// Oracle em modo thin (protocolo TNS/TTC), que é Rust puro também.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tipo {
    Sqlite,
    Postgres,
    Mysql,
    Mssql,
    Mongo,
    Oracle,
}

impl Tipo {
    pub fn rotulo(&self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
            Self::Mssql => "sqlserver",
            Self::Mongo => "mongodb",
            Self::Oracle => "oracle",
        }
    }

    pub fn de_rotulo(rotulo: &str) -> Option<Self> {
        let rotulo = rotulo.trim().to_ascii_lowercase();
        match rotulo.as_str() {
            "sqlite" => Some(Self::Sqlite),
            "postgres" | "postgresql" => Some(Self::Postgres),
            "mysql" | "mariadb" => Some(Self::Mysql),
            "sqlserver" | "mssql" => Some(Self::Mssql),
            "mongodb" | "mongo" => Some(Self::Mongo),
            "oracle" => Some(Self::Oracle),
            _ => None,
        }
    }
}

/// O que pode ser feito numa tabela (ou coleção). Nasce em só leitura: a
/// escrita é um ato do dono, ativado uma tabela por vez na tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Fonte {
    pub ler: bool,
    pub inserir: bool,
    pub atualizar: bool,
    pub apagar: bool,
}

impl Default for Fonte {
    fn default() -> Self {
        Self { ler: true, inserir: false, atualizar: false, apagar: false }
    }
}

impl Fonte {
    pub fn permite(&self, operacao: Operacao) -> bool {
        match operacao {
            Operacao::Ler => self.ler,
            Operacao::Inserir => self.inserir,
            Operacao::Atualizar => self.atualizar,
            Operacao::Apagar => self.apagar,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operacao {
    Ler,
    Inserir,
    Atualizar,
    Apagar,
}

impl Operacao {
    /// A palavra que o erro de política usa: o modelo lê o que foi negado.
    pub fn rotulo(&self) -> &'static str {
        match self {
            Self::Ler => "ler",
            Self::Inserir => "inserir",
            Self::Atualizar => "atualizar",
            Self::Apagar => "apagar",
        }
    }
}

/// Uma conexão cadastrada. O nome é a chave que o modelo usa nas ferramentas —
/// nomes têm de ser únicos, e é por ele que a política é achada na chamada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conexao {
    pub id: String,
    pub nome: String,
    pub tipo: Tipo,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub porta: Option<u16>,
    #[serde(default)]
    pub usuario: String,
    #[serde(default)]
    pub banco: String,
    #[serde(default)]
    pub arquivo: String,
    /// Texto cifrado pelo DPAPI. O JSON do disco nunca carrega a senha em claro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub senha_cifrada: Option<String>,
    /// Senha em claro recebida da tela, num só sentido: entra no `upsert`, vira
    /// cifra e morre. Não é serializada — o disco nunca a vê.
    #[serde(skip)]
    pub senha_clara: Option<String>,
    /// Teto de linhas que uma consulta devolve ao modelo, tabelas grandes
    /// incluídas. A consulta pede menos; nunca mais que isto.
    #[serde(default = "padrao_limite")]
    pub limite_linhas: u32,
    /// Quanto o motor espera a resposta do banco, em segundos. `None` — o
    /// padrão — é **sem prazo**: a consulta vai até o fim, e quem desiste é o
    /// dono, no Parar da conversa. Um prazo fixo cortava a consulta legítima de
    /// um banco grande ou público antes de ela responder; quando o dono quer um
    /// teto, ele escreve o número aqui, e o motor obedece — nunca o contrário.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prazo_segundos: Option<u32>,
    /// SQL escrito à mão pelo modelo. Desligado por padrão: ligar aqui é
    /// autorizar qualquer declaração na conexão, inclusive de escrita.
    #[serde(default)]
    pub sql_livre: bool,
    /// Canal cifrado e conferido nesta conexão: TLS de verdade, com o
    /// certificado do servidor aceito apenas pela cadeia que a máquina do dono
    /// reconhece.
    ///
    /// Nasce LIGADO. Antes ela nascia desligada e era um interruptor na tela
    /// com nome de coisa que quase nenhum motor entregava: o postgres falava em
    /// texto puro (`NoTls`), o mysql recusava a ligação inteira com a marca
    /// posta, e quem olhasse o cadastro de fora via "TLS verificado" num
    /// formulário onde a única escolha honesta era não mexer. Agora é um
    /// parâmetro da ligação, não uma promessa: desmarcado, o motor sobe ao TLS
    /// quando o servidor sabe (o que é o padrão de todo servidor moderno) e
    /// segue em texto puro quando não sabe; marcado, ele exige TLS e confere o
    /// certificado, e recusa em vez de deslizar para texto puro.
    #[serde(default = "tls_por_padrao")]
    pub tls_verificado: bool,
    /// Tabelas (ou coleções) expostas e a política de cada uma. O que não está
    /// aqui o conector não toca, nem para descrever.
    #[serde(default)]
    pub fontes: BTreeMap<String, Fonte>,
}

fn padrao_limite() -> u32 {
    200
}

/// O TLS nasce ligado: canal cifrado é o padrão, não a exceção.
fn tls_por_padrao() -> bool {
    true
}

/// O endereço do servidor reduzido ao que ele é: um IP ou um nome, sem esquema,
/// sem porta, sem barra e sem credencial colada. O cadastro é um campo de
/// endereço — a porta tem campo próprio, o esquema é sempre o do motor e o
/// usuário também tem o seu —, então `https://meu-servidor:5432/db` e
/// `meu-servidor` descrevem o mesmo banco, e é o segundo que se grava. Endereço
/// com barra, esquema ou credencial não é endereço: é a URL de outro programa, e
/// o motor falharia nela depois de guardar um nome que ninguém reconhece.
pub fn normalizar_host(bruto: &str) -> Result<String> {
    let bruto = bruto.trim();
    if bruto.is_empty() {
        return Ok(String::new());
    }
    let mut resto = bruto;

    // Esquema: `tcp://`, `http://`, `mongodb+srv://`… não fazem parte do
    // endereço, e o esquema nunca escolhe TLS nem porta aqui.
    if let Some((esquema, depois)) = resto.split_once("://") {
        let conhecido = !esquema.is_empty()
            && esquema
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if !conhecido {
            bail!(crate::idiomas::tr("erros.bancoHostInvalido", &[("host", bruto)]));
        }
        resto = depois;
    }
    // Barra, `?` ou `#` depois do endereço são caminho e parâmetros de outro
    // programa: o banco tem campo próprio e o motor não lê URL.
    if resto.contains(['/', '?', '#']) {
        bail!(crate::idiomas::tr("erros.bancoHostInvalido", &[("host", bruto)]));
    }
    // Credencial colada (`usuario:senha@servidor`) é do campo de usuário.
    if let Some((_, depois)) = resto.rsplit_once('@') {
        resto = depois;
    }

    let (ip, entre_colchetes) = if let Some(dentro) = resto.strip_prefix('[') {
        match dentro.split_once(']') {
            Some((dentro, cauda)) => (dentro, Some(cauda)),
            None => bail!(crate::idiomas::tr("erros.bancoHostInvalido", &[("host", bruto)])),
        }
    } else {
        (resto, None)
    };

    let host = match ip.parse::<std::net::IpAddr>() {
        Ok(endereco) => endereco.to_string(),
        Err(_) => {
            // Não é IP: é nome, e nome tem uma forma só. A porta colada sai
            // daqui porque ela tem campo próprio; um nome de domínio com dois
            // pontos (`meu.servidor:5432`) vira o nome sem a porta.
            let nome = match ip.rsplit_once(':') {
                Some((antes, porta)) if !porta.is_empty() && porta.chars().all(|c| c.is_ascii_digit()) => antes,
                _ => ip,
            };
            let valido = !nome.is_empty()
                && nome.len() <= 253
                && nome.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
                })
                && !nome.starts_with('.')
                && !nome.ends_with('.')
                && !nome.contains("..");
            if !valido {
                bail!(crate::idiomas::tr("erros.bancoHostInvalido", &[("host", bruto)]));
            }
            nome.to_ascii_lowercase()
        }
    };

    // Depois do IP pode sobrar `:porta` fora dos colchetes, e é a mesma coisa:
    // a porta não mora no endereço.
    if let Some(cauda) = entre_colchetes {
        match cauda.strip_prefix(':') {
            None if cauda.is_empty() => {}
            Some(porta) if porta.chars().all(|c| c.is_ascii_digit()) => {}
            _ => bail!(crate::idiomas::tr("erros.bancoHostInvalido", &[("host", bruto)])),
        }
    }
    Ok(host)
}

impl Conexao {
    /// A porta que vale quando o usuário não disse: a de fábrica de cada família.
    pub fn porta_efetiva(&self) -> u16 {
        self.porta.unwrap_or(match self.tipo {
            Tipo::Sqlite => 0,
            Tipo::Postgres => 5432,
            Tipo::Mysql => 3306,
            Tipo::Mssql => 1433,
            Tipo::Mongo => 27017,
            Tipo::Oracle => 1521,
        })
    }

    /// A senha em claro, aberta da cifra na memória. Devolve vazio quando a
    /// conexão não tem senha cadastrada — autenticação do usuário do Windows,
    /// por exemplo.
    pub fn senha(&self) -> Result<String> {
        match &self.senha_cifrada {
            None => Ok(String::new()),
            Some(texto) if texto.is_empty() => Ok(String::new()),
            Some(texto) => sigilo::decifrar(texto),
        }
    }
}

/// O cadastro inteiro, em `bancos.json` na pasta de configuração do aplicativo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default)]
    pub conexoes: Vec<Conexao>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let caminho = path.display().to_string();
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| crate::idiomas::tr("erros.configInvalida", &[("caminho", &caminho)])),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| crate::idiomas::tr("erros.falhaLerConfig", &[("caminho", &caminho)])),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let caminho = path.display().to_string();
        if let Some(pai) = path.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow::anyhow!(crate::idiomas::tr(
                    "erros.falhaCriarPasta",
                    &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
                ))
            })?;
        }
        let texto = serde_json::to_string_pretty(self)
            .context(crate::idiomas::tr("erros.falhaSalvarConfig", &[]))?;
        let temporario = path.with_extension("json.tmp");
        std::fs::write(&temporario, texto).with_context(|| {
            crate::idiomas::tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
        })?;
        std::fs::rename(&temporario, path)
            .with_context(|| crate::idiomas::tr("erros.falhaSubstituirConfig", &[("caminho", &caminho)]))?;
        Ok(())
    }

    /// Valida e instala uma conexão. A senha que chega aqui está em claro e
    /// nunca passa adiante: vira cifra DPAPI antes do save. Senha vazia numa
    /// edição significa "manter a que já está cifrada".
    pub fn upsert(&mut self, entrada: &mut Conexao) -> Result<()> {
        let nome = entrada.nome.trim();
        if nome.is_empty() {
            bail!(crate::idiomas::tr("erros.bancoNomeVazio", &[]));
        }
        let nome = nome.to_string();
        if let Some(outra) = self
            .conexoes
            .iter()
            .find(|c| c.nome.eq_ignore_ascii_case(&nome) && c.id != entrada.id)
        {
            bail!(crate::idiomas::tr(
                "erros.bancoNomeDuplicado",
                &[("nome", &outra.nome)]
            ));
        }
        match entrada.tipo {
            Tipo::Sqlite => {
                if entrada.arquivo.trim().is_empty() {
                    bail!(crate::idiomas::tr("erros.bancoArquivoFaltando", &[]));
                }
                // O arquivo também tem relógio, e ele é do motor: o
                // `progress_handler` do SQLite interrompe a varredura no meio
                // (ver `motor::sqlite`). Guardar o número é o que faz a tela
                // prometer algo que o motor cumpre. O que espera por lock é
                // outro teto, fixo do motor (`ESPERA_BLOQUEIO`), e não se confunde
                // com este.
            }
            _ => {
                if entrada.host.trim().is_empty() {
                    bail!(crate::idiomas::tr("erros.bancoHostFaltando", &[]));
                }
                entrada.host = normalizar_host(&entrada.host)?;
                if entrada.banco.trim().is_empty() {
                    bail!(crate::idiomas::tr("erros.bancoNomeBancoFaltando", &[]));
                }
            }
        }
        entrada.nome = nome;
        entrada.limite_linhas = entrada.limite_linhas.clamp(1, 10_000);
        // Prazo zero não é prazo: é pedido de espera eterna disfarçado de
        // número. Vira "sem prazo", que é o que o dono quis dizer.
        entrada.prazo_segundos = entrada.prazo_segundos.map(|s| s.clamp(1, 86_400));
        // A senha que a tela mandou em claro vira cifra DPAPI aqui e nunca mais
        // volta ao texto. Vazia numa conexão que já existe significa "manter a
        // que está guardada"; vazia numa nova significa "sem senha".
        let lugar = self.conexoes.iter().position(|c| c.id == entrada.id);
        match entrada.senha_clara.take() {
            Some(clara) if !clara.is_empty() => {
                entrada.senha_cifrada = Some(sigilo::cifrar(&clara)?);
            }
            _ => {
                if lugar.is_none() {
                    entrada.senha_cifrada = None;
                }
            }
        }
        if let Some(lugar) = lugar {
            if entrada.senha_cifrada.is_none() {
                entrada.senha_cifrada = self.conexoes[lugar].senha_cifrada.clone();
            }
            self.conexoes[lugar] = entrada.clone();
        } else {
            if entrada.id.trim().is_empty() {
                entrada.id = novo_id();
            }
            self.conexoes.push(entrada.clone());
        }
        Ok(())
    }

    pub fn remover(&mut self, id: &str) -> bool {
        let antes = self.conexoes.len();
        self.conexoes.retain(|c| c.id != id);
        self.conexoes.len() != antes
    }

    pub fn por_nome(&self, nome: &str) -> Option<&Conexao> {
        self.conexoes
            .iter()
            .find(|c| c.nome.eq_ignore_ascii_case(nome.trim()))
    }
}

#[cfg(test)]
/// A base de uma conexão de teste, para qualquer módulo deste crate: sem senha
/// — nem em claro nem cifrada, nem em formato falso — e sem rede real. Cada
/// teste muda apenas o campo que está medindo. Não é dado de demonstração nem
/// fixture de tela: existe só para as decisões de política poderem ser
/// conferidas sem servidor nenhum.
pub fn conexao_de_teste(tipo: Tipo) -> Conexao {
    Conexao {
        id: "id-teste".into(),
        nome: "teste".into(),
        tipo,
        host: "10.0.0.8".into(),
        porta: None,
        usuario: "rosto".into(),
        banco: "estoque".into(),
        arquivo: "C:/dados/estoque.db".into(),
        senha_cifrada: None,
        senha_clara: None,
        limite_linhas: 200,
        prazo_segundos: None,
        sql_livre: false,
        tls_verificado: true,
        fontes: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conexao(nome: &str) -> Conexao {
        let mut entrada = conexao_de_teste(Tipo::Sqlite);
        entrada.id = format!("id-{nome}");
        entrada.nome = nome.to_string();
        entrada
    }

    #[test]
    fn nasce_em_so_leitura_e_a_escrita_e_um_ato_do_dono() {
        let fonte = Fonte::default();
        assert!(fonte.permite(Operacao::Ler));
        assert!(!fonte.permite(Operacao::Inserir));
        assert!(!fonte.permite(Operacao::Atualizar));
        assert!(!fonte.permite(Operacao::Apagar));
    }

    #[test]
    fn nomes_sao_unicos_sem_case_dizer_o_contrario() {
        let mut config = Config::default();
        config.conexoes.push(conexao("Estoque"));
        let mut repetida = conexao("ESTOQUE ");
        repetida.id = "outro".into();
        assert!(config.upsert(&mut repetida).is_err());
    }

    #[test]
    fn editar_a_mesma_conexao_nao_e_duplicacao() {
        let mut config = Config::default();
        config.conexoes.push(conexao("Estoque"));
        let mut editada = conexao("Estoque");
        editada.arquivo = "C:/outro.db".into();
        config.upsert(&mut editada).expect("a mesma id edita");
        assert_eq!(config.conexoes.len(), 1);
        assert_eq!(config.conexoes[0].arquivo, "C:/outro.db");
    }

    #[test]
    fn a_busca_por_nome_ignora_case_e_espaco_sobra() {
        let mut config = Config::default();
        config.conexoes.push(conexao("Estoque"));
        assert!(config.por_nome(" estoque ").is_some());
        assert!(config.por_nome("vendas").is_none());
    }

    #[test]
    fn o_limite_de_linhas_tem_teto_e_piso() {
        let mut config = Config::default();
        let mut conexao = conexao("Estoque");
        conexao.limite_linhas = 99_999;
        config.upsert(&mut conexao).expect("valida");
        assert_eq!(config.conexoes[0].limite_linhas, 10_000);
        conexao.limite_linhas = 0;
        config.upsert(&mut conexao).expect("valida");
        assert_eq!(config.conexoes[0].limite_linhas, 1);
    }

    /// O prazo é do dono e é opcional: sem número, não há prazo a escrever em
    /// ficha nenhuma; com número, ele vale — e zero vira um segundo, porque
    /// zero seria uma espera que nunca começa. Vale nos seis motores, arquivo
    /// incluído: o SQLite corta a varredura pelo `progress_handler`, os outros
    /// pelo relógio de rede ou do driver.
    #[test]
    fn o_prazo_da_conexao_e_opcional_e_tem_teto() {
        let mut config = Config::default();
        let mut entrada = conexao("Estoque");
        entrada.tipo = Tipo::Postgres;
        entrada.host = "10.0.0.8".into();
        entrada.banco = "estoque".into();
        config.upsert(&mut entrada).expect("cadastra");
        assert_eq!(config.conexoes[0].prazo_segundos, None, "sem número, sem prazo");

        entrada.prazo_segundos = Some(0);
        config.upsert(&mut entrada).expect("cadastra");
        assert_eq!(config.conexoes[0].prazo_segundos, Some(1), "zero não é prazo");

        entrada.prazo_segundos = Some(999_999);
        config.upsert(&mut entrada).expect("cadastra");
        assert_eq!(config.conexoes[0].prazo_segundos, Some(86_400), "um dia é o teto");

        entrada.prazo_segundos = Some(30);
        config.upsert(&mut entrada).expect("cadastra");
        assert_eq!(config.conexoes[0].prazo_segundos, Some(30));

        // SQLite é arquivo, e o arquivo tem relógio próprio: o `progress_handler`
        // do motor interrompe a varredura no meio, então o número que o dono
        // escreve é o número que vale — guardá-lo é o que a tela promete.
        let mut arquivo = conexao("Inventario");
        arquivo.tipo = Tipo::Sqlite;
        arquivo.arquivo = "C:/dados/inventario.db".into();
        arquivo.prazo_segundos = Some(45);
        config.upsert(&mut arquivo).expect("cadastra");
        assert_eq!(
            config.conexoes[1].prazo_segundos,
            Some(45),
            "arquivo tem relógio no motor, e o cadastro tinha de guardar o número"
        );
    }

    #[test]
    fn o_cadastro_roundtrips_pelo_disco() {
        let dir = std::env::temp_dir().join(format!("aether-bancos-{}", std::process::id()));
        let path = dir.join("bancos.json");
        let mut config = Config::default();
        let mut conexao = conexao("Estoque");
        conexao.tipo = Tipo::Postgres;
        conexao.host = "10.0.0.8".into();
        conexao.porta = Some(5433);
        conexao.usuario = "rosto".into();
        conexao.banco = "estoque".into();
        conexao.fontes.insert("clientes".into(), Fonte::default());
        config.conexoes.push(conexao);
        config.save(&path).expect("salva");

        let carregado = Config::load(&path).expect("carrega");
        assert_eq!(carregado.conexoes.len(), 1);
        let de_volta = &carregado.conexoes[0];
        assert_eq!(de_volta.tipo, Tipo::Postgres);
        assert_eq!(de_volta.porta_efetiva(), 5433, "a porta dita vale sobre a de fábrica");
        assert_eq!(de_volta.fontes.get("clientes").map(|f| f.ler), Some(true));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// O `bancos.json` que já existe no disco não carrega a chave nova. Abrir
    /// esse cadastro não pode deixar a conexão sem política nenhuma: sem a
    /// chave, o TLS nasce ligado — o padrão de hoje —, e o dono vê o estado na
    /// tela em vez de descobrir depois. O endereço e a porta continuam os que
    /// estavam gravados.
    #[test]
    fn um_cadastro_antigo_sem_a_flag_abre_com_o_padrao_de_hoje() {
        let antigo = r#"{
            "conexoes": [{
                "id": "id-velho",
                "nome": "Estoque",
                "tipo": "postgres",
                "host": "10.0.0.8",
                "porta": 5433,
                "usuario": "rosto",
                "banco": "estoque",
                "arquivo": "",
                "senhaCifrada": null,
                "limiteLinhas": 200,
                "sqlLivre": false,
                "fontes": {}
            }]
        }"#;
        let config: Config = serde_json::from_str(antigo).expect("o cadastro de antes continua abrindo");
        let guarda = &config.conexoes[0];
        assert!(guarda.tls_verificado, "sem a chave, o padrão de hoje: canal cifrado e conferido");
        assert_eq!(guarda.porta_efetiva(), 5433);
    }

    /// O round-trip preserva o que a pessoa marcou, nos dois sentidos, e a
    /// chave gravada é o nome do que ela faz.
    #[test]
    fn a_flag_de_tls_sobrevive_ao_disco_como_a_pessoa_a_marcou() {
        for marcada in [true, false] {
            let dir = std::env::temp_dir().join(format!("aether-bancos-tls-{}", std::process::id()));
            let path = dir.join("bancos.json");
            let mut config = Config::default();
            let mut entrada = conexao("Estoque");
            entrada.tipo = Tipo::Postgres;
            entrada.host = "10.0.0.8".into();
            entrada.banco = "estoque".into();
            entrada.tls_verificado = marcada;
            config.upsert(&mut entrada).expect("cadastra");
            config.save(&path).expect("salva");

            let texto = std::fs::read_to_string(&path).expect("lê o disco");
            assert!(
                texto.contains(&format!("\"tlsVerificado\": {marcada}")),
                "a chave vai para o disco com o nome do que faz: {texto}"
            );

            let de_volta = Config::load(&path).expect("carrega");
            assert_eq!(de_volta.conexoes[0].tls_verificado, marcada);
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn arquivo_faltando_e_host_faltando_sao_recusados() {
        let mut config = Config::default();
        let mut sqlite = conexao("Arquivo");
        sqlite.arquivo = " ".into();
        assert!(config.upsert(&mut sqlite).is_err());

        let mut postgres = conexao("Rede");
        postgres.tipo = Tipo::Postgres;
        postgres.host = "10.0.0.8".into();
        postgres.banco = String::new();
        assert!(config.upsert(&mut postgres).is_err());
    }

    /// O endereço é endereço: esquema, porta, caminho e credencial não moram
    /// nele. Cada um tem o seu campo — a porta, o nome do banco, o usuário —, e
    /// o esquema é sempre o do motor. O que sobra é o IP ou o nome, e é isso
    /// que se grava.
    #[test]
    fn o_endereco_e_reduzido_ao_ip_ou_ao_nome() {
        for (bruto, esperado) in [
            ("10.0.0.8", "10.0.0.8"),
            ("  10.0.0.8  ", "10.0.0.8"),
            ("tcp://10.0.0.8", "10.0.0.8"),
            ("http://10.0.0.8:5432", "10.0.0.8"),
            ("postgres://usuario:senha@10.0.0.8:5432", "10.0.0.8"),
            ("10.0.0.8:5432", "10.0.0.8"),
            ("[::1]:5432", "::1"),
            ("::1", "::1"),
            ("meu.servidor.local", "meu.servidor.local"),
            ("MEU.Servidor.Local:5432", "meu.servidor.local"),
            ("Servidor-01", "servidor-01"),
        ] {
            assert_eq!(normalizar_host(bruto).unwrap(), esperado, "{bruto}");
        }
    }

    /// O que não é endereço nenhum é recusado com o texto na mão, em vez de
    /// guardado como um nome que o motor não saberia abrir.
    #[test]
    fn o_que_nao_e_endereco_e_recusado() {
        for bruto in [
            "http://meu-servidor:5432/estoque",
            "10.0.0.8/estoque",
            "meu servidor",
            "servidor?ssl=true",
            "a..b",
            ".servidor",
            "servidor.",
        ] {
            assert!(normalizar_host(bruto).is_err(), "{bruto} não é endereço");
        }
    }

    /// O cadastro grava o endereço já reduzido: quem escreve a URL de outro
    /// programa no campo não deixa no disco um nome que ninguém reconhece.
    #[test]
    fn o_cadastro_grava_o_endereco_reduzido() {
        let mut config = Config::default();
        let mut postgres = conexao("Rede");
        postgres.tipo = Tipo::Postgres;
        postgres.host = "postgres://rosto:segredo@10.0.0.8:5432".into();
        postgres.banco = "estoque".into();
        config.upsert(&mut postgres).expect("cadastra");
        assert_eq!(config.conexoes[0].host, "10.0.0.8");
    }

    /// O teste de ponta a ponta com servidor de verdade: a base pública da
    /// RNAcentral (`hh-pgsql-public.ebi.ac.uk`, `pfmegrnargs`, usuário
    /// `reader`) é o Postgres que esta máquina não tem. O que se mede é o
    /// caminho inteiro do aplicativo — o cadastro grava o endereço reduzido, a
    /// senha vira cifra DPAPI, o motor abre com o TLS de verdade, descobre as
    /// tabelas e consulta. Sem rede, o teste falha com o motivo do canal em
    /// vez de fingir que passou.
    #[test]
    #[ignore = "precisa de rede e do Postgres público da RNAcentral; é o teste de ponta a ponta, não o de toda hora"]
    fn o_caminho_inteiro_contra_o_postgres_publico() {
        use crate::bancos::motor;

        let dir = std::env::temp_dir().join(format!("aether-bancos-publico-{}", std::process::id()));
        let path = dir.join("bancos.json");
        let mut config = Config::default();
        let mut entrada = conexao("rna-central");
        entrada.tipo = Tipo::Postgres;
        // A URL colada de propósito: o cadastro tem de gravar só o nome.
        entrada.host = "postgres://reader:NWDMCE5xdipIjRrp@hh-pgsql-public.ebi.ac.uk:5432".into();
        entrada.banco = "pfmegrnargs".into();
        entrada.usuario = "reader".into();
        entrada.senha_clara = Some("NWDMCE5xdipIjRrp".into());
        // O `hh-pgsql-public` responde `N` ao pedido de TLS: é um servidor
        // antigo, e é justamente o caso da marca desligada. Marcar o canal
        // aqui falharia com a verdade — e o teste mede o caminho que liga.
        entrada.tls_verificado = false;
        config.upsert(&mut entrada).expect("cadastra");
        config.save(&path).expect("grava");
        assert_eq!(config.conexoes[0].host, "hh-pgsql-public.ebi.ac.uk");

        let de_volta = Config::load(&path).expect("relê");
        let guarda = &de_volta.conexoes[0];
        assert_eq!(guarda.senha().expect("abre a cifra"), "NWDMCE5xdipIjRrp");
        assert!(!guarda.tls_verificado, "a escolha do cadastro sobrevive ao disco");

        let mut motor = motor::abrir_para(guarda, Operacao::Ler, None).expect("abre o Postgres público");
        // Com a marca ligada o mesmo servidor é recusado, e a frase diz o que
        // a rede respondeu — é o falhar fechado, medido de verdade.
        let mut exigente = guarda.clone();
        exigente.tls_verificado = true;
        let erro = motor::abrir_para(&exigente, Operacao::Ler, None)
            .err()
            .expect("com a marca, um servidor sem TLS não abre");
        let texto = erro.to_string();
        assert!(
            texto.contains("TLS") && texto.contains("does not support"),
            "a recusa tem de dizer o que a rede respondeu: {texto}"
        );
        let tabelas = motor.fontes().expect("descobre as tabelas");
        assert!(tabelas.iter().any(|t| t == "rna"), "a tabela `rna` está lá: {tabelas:?}");

        let consulta = motor
            .consultar("rnc_database", &[], &Vec::new(), None, 5)
            .expect("consulta");
        assert!(!consulta.linhas.is_empty(), "a tabela de bases responde linha");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tipos_sao_lidos_do_rotulo_com_apelidos() {
        assert_eq!(Tipo::de_rotulo("PostgreSQL"), Some(Tipo::Postgres));
        assert_eq!(Tipo::de_rotulo("mariadb"), Some(Tipo::Mysql));
        assert_eq!(Tipo::de_rotulo("SQLServer"), Some(Tipo::Mssql));
        assert_eq!(Tipo::de_rotulo("mongodb"), Some(Tipo::Mongo));
        assert_eq!(Tipo::de_rotulo("oracle"), Some(Tipo::Oracle));
        assert_eq!(Tipo::de_rotulo("excel"), None);
    }

    #[test]
    fn remover_diz_se_havia_o_que_remover() {
        let mut config = Config::default();
        config.conexoes.push(conexao("Estoque"));
        assert!(config.remover("id-Estoque"));
        assert!(!config.remover("id-Estoque"));
    }
}
