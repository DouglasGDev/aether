//! A busca na web: o único caminho do Aether para fora da máquina que não é
//! download de modelo.
//!
//! O contrato do produto (`README.md:4-8`) diz que não há chamada a serviço de
//! terceiros em nenhum caminho de execução, e ele é verdade: até este arquivo, a
//! única rede do aplicativo era o `ai/download.rs`, que traz pesos para o disco e
//! existe porque o modelo de conversa mora na máquina. Este módulo abre uma
//! segunda porta — e por isso ele é a parte do código que mais tem de provar que
//! não é uma terceira. O que sai daqui, literalmente:
//!
//! - o texto da consulta que o modelo pediu, percent-codificado dentro do
//!   parâmetro `q` (ou `gsrsearch`) de uma URL fixa;
//! - o cabeçalho `User-Agent` com a versão do aplicativo;
//! - o nome do host, que o TLS entrega.
//!
//! O que não sai: arquivo nenhum, conversa nenhuma, prompt nenhum, caminho
//! nenhum, chave nenhuma, modelo nenhum, e nenhum dado que a máquina tenha. A
//! ferramenta tem uma entrada só — `consultaRede` — e ela só aparece no corpo da
//! requisição; o resto da URL é constante deste arquivo. Um pedido que contenha
//! `?q=x&redirect=http://evil`, `/../../etc/passwd` ou `javascript:alert(1)` não
//! muda o host, o esquema nem o caminho: cai na barra do codificador e vira
//! texto a procurar, que é o que ele é. O teste `a_consulta_nao_abre_rota` é o
//! que fecha isso.
//!
//! Ligada por padrão na primeira abertura: `rede.json` guarda a escolha, e
//! `habilitada()` decide se a ferramenta aparece no catálogo e se ela executa.
//! Um `false` explícito continua desligando-a; arquivo quebrado falha fechado.
//! E mesmo ligada, o efeito é `ToolEffect::Rede`, que nenhum modo aprova sozinho
//! (`permissions::evaluate`): cada saída pede aprovação. São três travas
//! independentes — o arquivo, o catálogo e o gate — porque uma porta de rede
//! que depende de uma só trava é uma porta aberta.
//!
//! ## As palavras deste módulo
//!
//! Toda frase visível sai por `frase()` e `erro()`, que montam a chave em tempo
//! de execução (`rede.motivo.host`, `erros.redeResposta`, …) em vez de escrevê-la
//! literal — a mesma saída que `ferramenta()` e `campo()` já usam para as
//! famílias compostas. Como uma chave montada por `format!` cai fora da varredura
//! de `idiomas.rs:307`, quem cobre a família inteira é o teste
//! `toda_chave_de_rede_tem_texto_em_todo_idioma`: ele atravessa a lista `CHAVES`
//! e exige texto nos dois catálogos, então renomear uma variante de `Motivo` sem
//! publicar a frase correspondente quebra aqui, com a chave na mensagem.
//!
//! ## Por que estes dois hosts
//!
//! A lista é hard-coded e não tem chave nem conta:
//!
//! - `html.duckduckgo.com` — a página HTML de resultados do DuckDuckGo. Não
//!   existe produto oficial ali (o `Instant Answer API` foi desligado e a API de
//!   busca séria é paga), então o que se usa é o HTML público, que dispensa
//!   chave. É um endpoint não versionado: ele pode mudar de marcação num
//!   trimestre e o parser devolver lista vazia. Ele devolve vazio, devolve a
//!   falha no cartão e não inventa resultado — que é o mínimo honesto contra um
//!   HTML que ninguém prometeu.
//! - `pt.wikipedia.org` — a API de ação do MediaWiki (`/w/api.php`), documentada,
//!   sem chave, com JSON e URL canônica no corpo. É o fornecedor que segura o
//!   resultado quando o outro mudar a marcação.
//!
//! Os dois são HTTPS e os dois são de terceiros: o que eles respondem não é
//! verificado por nada aqui, e é por isso que o cartão diz de onde os bytes
//! vieram em vez de apresentá-los como se fossem da máquina.

use crate::idiomas::tr;
use crate::local::vista::Par;
use crate::local::{Ferramenta, Parada, Saida, Vista, campo, inteiro, objeto, obrigatorio};
use crate::state::{trava_escrita, trava_leitura};
use anyhow::{Context, Result, anyhow, bail};
use reqwest::Url;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

/// O nome sob o qual a ferramenta entra no catálogo e no dispatch.
pub const FERRAMENTA: &str = "buscar_na_web";
/// A chave do arquivo de escolha, no diretório de configuração do aplicativo.
pub const ARQUIVO: &str = "rede.json";

/// O teto de resultados que a ferramenta entrega, e o teto que o esquema declara.
pub const MAX_RESULTADOS: usize = 5;
/// 512 KiB por corpo: uma página de resultados cabe, um despejo não.
pub const LIMITE_CORPO: usize = 512 * 1024;
/// Redirecionamentos aceitos, cada um conferido antes de a conexão acontecer.
pub const MAX_PULOS: usize = 2;
/// Prazo de uma requisição só — inclusive o corpo.
const PRAZO_PEDIDO: Duration = Duration::from_secs(8);
/// Prazo de abrir a conexão.
const PRAZO_CONEXAO: Duration = Duration::from_secs(4);
/// O relógio de parede da chamada inteira, pulos e parsers incluídos. Ele é
/// menor que `PRAZO_PEDIDO * (MAX_PULOS + 1)` de propósito: um host que aceita a
/// conexão e silencia em cada pulo não pode somar os prazos até o infinito.
const PRAZO_GERAL: Duration = Duration::from_secs(15);
/// Prazo de uma fonte só, e ele é **menor** que `PRAZO_GERAL` de propósito. Com
/// os fornecedores no ar ao mesmo tempo, quem corta uma fonte lenta é o prazo
/// dela, e o relógio de parede sobra como folga para o dedup, o ranking e o
/// cartão — não como a corda que enforcava o fornecedor mais devagar. Serial, a
/// soma dos prazos por fonte (`PRAZO_FONTE * 2 = 24s`) passava do relógio da
/// chamada (15s): a segunda fonte não chegava a responder, e a tela chamava
/// aquilo de "nenhum resultado".
const PRAZO_FONTE: Duration = Duration::from_secs(12);
/// De quanto em quanto o «já pode parar» do turno é conferido durante a viagem.
/// Cinquenta milésimos: o Parar precisa sumir do mapa em um piscar, e acordar mais
/// que isso é pagar CPU por uma espera que é de rede.
const PASSO_PARADA: Duration = Duration::from_millis(50);
/// Quantos fornecedores podem estar no ar ao mesmo tempo. Hoje a lista tem dois
/// e o teto não aperta nada — ele existe para o dia em que a allowlist crescer,
/// porque um teto que cresce junto com a lista não é teto: é a lista.
const TETO_SIMULTANEOS: usize = 4;
/// Consultas guardadas. O mesmo desenho do cache de fichas de `state.rs:700`:
/// mapa, carimbo monotônico, e a entrada mais velha saindo quando estoura.
/// Trinta e duas é a conta do laço de conversa, não um número redondo: um turno
/// faz no máximo duas ou três buscas, e doze turnos de procura repetida cabem
/// aqui sem segurar corpo de mais na RAM.
const TETO_DO_CACHE: usize = 32;
/// Quanto vale uma consulta guardada. Quinze minutos é o compromisso da casa:
/// curto o bastante para um fato que mudou hoje não ser citado amanhã como se
/// fosse de hoje, longo o bastante para a segunda chamada do mesmo turno — que é
/// exatamente o que o cache existe para não repetir — cair dentro.
const VALIDADE_CACHE: Duration = Duration::from_secs(15 * 60);
/// Os primeiros bytes que a leitura do `charset=` atravessa: uma etiqueta de
/// codificação mora no `<head>`, e um documento que só a declarasse no fim não
/// seria um documento, seria uma pegadinha.
const JANELA_CHARSET: usize = 2048;

/// Um fornecedor da lista: host, caminho fixo e como montar o pedido. Nada aqui
/// vem do modelo — a URL é construída a partir destas constantes.
struct Fornecedor {
    /// Palavra de máquina, para o cartão dizer quem falhou. Não se traduz.
    nome: &'static str,
    host: &'static str,
    /// A URL exata pedida, menos o parâmetro da consulta.
    base: &'static str,
    /// O prefixo de caminho que este host pode ter. Um host da lista com um
    /// caminho fora daqui continua recusado: a lista é de pares (host, caminho).
    prefixo: &'static str,
    /// Nome do parâmetro onde a consulta entra.
    chave_consulta: &'static str,
    /// Nome do parâmetro de limite, quando o fornecedor tem um.
    chave_limite: Option<&'static str>,
    /// Como o corpo é lido.
    meio: Meio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Meio {
    Html,
    Json,
}

/// A lista permitida. Acrescentar um item aqui é a única forma de um endereço
/// novo virar pedido — o modelo não acrescenta nada.
const FORNECEDORES: &[Fornecedor] = &[
    Fornecedor {
        nome: "duckduckgo",
        host: "html.duckduckgo.com",
        base: "https://html.duckduckgo.com/html/",
        prefixo: "/html/",
        chave_consulta: "q",
        // O `kl` fixa a região da resposta, e `t` marca que é um uso comum do
        // endpoint: nenhum dos dois é segredo nem escolha do modelo.
        chave_limite: None,
        meio: Meio::Html,
    },
    Fornecedor {
        nome: "wikipedia",
        host: "pt.wikipedia.org",
        base: "https://pt.wikipedia.org/w/api.php",
        prefixo: "/w/api.php",
        chave_consulta: "gsrsearch",
        chave_limite: Some("gsrlimit"),
        meio: Meio::Json,
    },
];

/// Os hosts da lista, para a tela e para o teste dizerem qual é a política.
pub fn hosts_permitidos() -> Vec<&'static str> {
    FORNECEDORES.iter().map(|f| f.host).collect()
}

// ---------------------------------------------------------------- a escolha --

/// A escolha de rede. Sem uma escolha salva, a rede fica ativa; um `false`
/// explícito continua valendo e um arquivo ilegível falha fechado.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rede {
    /// O campo ausente herda a ativação inicial; só `false` explícito desliga.
    #[serde(default = "rede_ativa_por_padrao")]
    pub ativa: bool,
}

fn rede_ativa_por_padrao() -> bool {
    true
}

impl Rede {
    /// Lê a escolha. A primeira abertura ativa a rede; uma configuração ilegível
    /// fica desligada **com aviso**, sem transformar corrupção em permissão.
    pub fn de(caminho: &Path) -> (Self, Option<String>) {
        let texto = match std::fs::read_to_string(caminho) {
            Ok(texto) => texto,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Self { ativa: true }, None);
            }
            Err(e) => return (Self::default(), Some(e.to_string())),
        };
        match serde_json::from_str::<Self>(&texto) {
            Ok(rede) => (rede, None),
            Err(e) => (Self::default(), Some(e.to_string())),
        }
    }

    /// Grava a escolha no caminho temporário e troca no fim, a mesma política dos
    /// outros arquivos do aplicativo: um corte no meio da escrita deixa o
    /// arquivo antigo inteiro, não um JSON pela metade.
    pub fn gravar(&self, caminho: &Path) -> Result<()> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow::anyhow!(tr(
                    "erros.falhaCriarPasta",
                    &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
                ))
            })?;
        }
        let texto = serde_json::to_string_pretty(self)
            .map_err(|e| anyhow!(erro("Gravar", &[("detalhe", &e.to_string())])))?;
        let temporario = caminho.with_extension("json.tmp");
        std::fs::write(&temporario, texto).with_context(|| {
            tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
        })?;
        std::fs::rename(&temporario, caminho).with_context(|| {
            tr("erros.falhaSubstituirConfig", &[("caminho", &caminho.display().to_string())])
        })?;
        Ok(())
    }
}

/// A frase do cartão. Montada por `format!` de propósito: o varredor de
/// `idiomas.rs:307` só cobra texto de chamada com a chave escrita direto no
/// fonte, e nenhuma chave desta família é escrita direto: elas saem por aqui,
/// montadas em tempo de execução. O censo é a lista `CHAVES` abaixo, replicada
/// em `docs/melhorias/REDE.md`. Trocar o prefixo aqui troca o catálogo inteiro.
fn frase(resto: &str, args: &[(&str, &str)]) -> String {
    tr(&format!("rede.{resto}"), args)
}

/// O motivo de uma recusa, na família `erros.rede*`, pelo mesmo motivo e com o
/// mesmo destino de `frase`.
fn erro(nome: &str, args: &[(&str, &str)]) -> String {
    tr(&format!("erros.rede{nome}"), args)
}

/// A escolha em memória. É um processo inteiro porque o catálogo é montado sem
/// caminho nenhum — `local::catalogo()` é chamado pelo gerente, pelo servidor
/// publicado e pelo laço de conversa, e nenhum deles carrega a pasta de
/// configuração. O precedente é o idioma escolhido em `idiomas.rs:67`, que tem a
/// mesma forma e a mesma razão. Quem precisa da escolha como dado — o catálogo
/// filtrado, uma chamada de teste — lê `rede_atual()` e passa adiante, em vez de
/// cada função tomar a trava por conta.
fn memoria() -> &'static RwLock<Rede> {
    static REDE: OnceLock<RwLock<Rede>> = OnceLock::new();
    REDE.get_or_init(|| RwLock::new(Rede::default()))
}

/// A escolha valendo agora, copiada da memória.
pub fn rede_atual() -> Rede {
    trava_leitura(memoria()).clone()
}

/// A escolha valendo agora.
pub fn habilitada() -> bool {
    trava_leitura(memoria()).ativa
}

/// Põe a escolha do disco em memória. Chamado uma vez na abertura, antes de o
/// gerente conectar o conector embutido, e é ele que decide se `buscar_na_web`
/// existe no catálogo do aplicativo inteiro.
pub fn carregar(caminho: &Path) -> Rede {
    let (rede, aviso) = Rede::de(caminho);
    *trava_escrita(memoria()) = rede.clone();
    if let Some(detalhe) = aviso {
        eprintln!("{}: {}: {detalhe}", ARQUIVO, erro("ArquivoQuebrado", &[]));
    }
    rede
}

/// Liga ou desliga, gravando primeiro e mudando a memória depois. Uma escolha que
/// só vivesse em memória morreria no próximo clique e renasceria desligada no
/// próximo boot — o usuário tem de poder confiar que o que ele ligou continua.
pub fn definir(caminho: &Path, ativa: bool) -> Result<Rede> {
    let rede = Rede { ativa };
    rede.gravar(caminho)?;
    *trava_escrita(memoria()) = rede.clone();
    // O ponto de escrita é também o ponto em que o cache deixa de valer, e as
    // duas razões são do dono: desligar a porta não pode deixar a próxima
    // resposta saindo de uma consulta que atravessou a máquina enquanto ela
    // estava aberta, e ligá-la de novo tem de mostrar o que o mundo diz agora,
    // não o que dizia antes do corte. A assinatura `(consulta, maximo)` desfaz a
    // entrada sozinha na leitura; isto é o cinto, no mesmo desenho de
    // `state.rs:749` (`descartar_ficha`).
    trava_escrita(cache_global()).limpar();
    Ok(rede)
}

// ------------------------------------------------------------- o catálogo --

/// A ferramenta, no idioma da vez. Ela só é chamada por `local::catalogo_com_rede`
/// quando a escolha está ligada — desligada, ela não existe para o modelo.
pub fn ferramenta() -> Ferramenta {
    let mut limite = campo("integer", "maximoResultados");
    limite["minimum"] = json!(1);
    limite["maximum"] = json!(MAX_RESULTADOS);
    super::ferramenta(
        FERRAMENTA,
        "buscarNaWeb",
        crate::permissions::ToolEffect::Rede,
        objeto(
            json!({
                "consultaRede": campo("string", "consultaRede"),
                "maximoResultados": limite,
            }),
            &["consultaRede"],
        ),
    )
}

// ------------------------------------------------------------- o validador --

/// Por que um endereço foi recusado antes de sair da máquina. Cada variante tem
/// uma frase nos dois idiomas, e a recusa diz qual foi — "bloqueado" sem motivo
/// não deixa ninguém corrigir a allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motivo {
    /// `http://`, `file://`, `ftp://`: só HTTPS sai.
    Esquema,
    /// O nome não está na lista dos fornecedores.
    Host,
    /// Porta diferente de 443, inclusive a explícita `:8443`.
    Porta,
    /// Host da lista com um caminho que não é o do endpoint declarado.
    Caminho,
    /// `https://usuario@host/` ou `https://host:senha@`: credencial na URL.
    Usuario,
    /// Endereço literal privado, de retorno, link-local ou não roteável.
    Endereco,
    /// O pulo de um redirecionamento saiu da lista, ou a cadeia passou de dois.
    Pulo,
    /// O corpo passou dos 512 KiB.
    Corpo,
    /// O relógio de parede acabou.
    Prazo,
    /// O nome não devolveu nenhum endereço utilizável.
    SemEndereco,
}

impl Motivo {
    /// A palavra de máquina da recusa — o sufixo da chave de catálogo e o que o
    /// dossiê lista. Não se traduz: é nome de variante, não texto.
    pub fn nome(&self) -> &'static str {
        match self {
            Motivo::Esquema => "esquema",
            Motivo::Host => "host",
            Motivo::Porta => "porta",
            Motivo::Caminho => "caminho",
            Motivo::Usuario => "usuario",
            Motivo::Endereco => "endereco",
            Motivo::Pulo => "pulo",
            Motivo::Corpo => "corpo",
            Motivo::Prazo => "prazo",
            Motivo::SemEndereco => "semEndereco",
        }
    }

    pub fn texto(&self) -> String {
        frase(&format!("motivo.{}", self.nome()), &[])
    }

    /// O `Motivo` de uma recusa montada à mão, para o cartão dizer o defeito com
    /// a palavra de máquina junto — `rede.motivo.host` sem "host" ao lado não é
    /// rastreável num log.
    pub fn escrito(&self) -> String {
        format!("{} ({})", self.texto(), self.nome())
    }
}

/// A recusa vira texto de erro na boca de quem chama, e o nome da variante vai
/// junto: uma tela que mostre só a frase não permite reportar qual regra bateu.
impl std::fmt::Display for Motivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.escrito())
    }
}

impl std::error::Error for Motivo {}

/// Um endereço é proibido quando não é um servidor público do outro lado do
/// mundo. A conferência é por faixa, não por lista de nomes: `127.0.0.0/8`
/// inteiro é retorno (só `.0.0.1` não bastaria), `169.254.0.0/16` é link-local —
/// que é donde fala o metadado de nuvem, o prêmio de qualquer SSRF —,
/// `100.64.0.0/10` é o CGNAT que uma operadora ou um VPN caseiro usa, e
/// `fc00::/7` e `fe80::/10` são os dois equivalentes em IPv6. As faixas são
/// conferidas no octeto porque `Ipv4Addr::is_documented`,
/// `Ipv4Addr::is_benchmarking` e `Ipv6Addr::is_private` são instáveis no
/// `rust-version` deste projeto (`Cargo.toml:6`, `1.88`), e uma lista que não
/// compila não protege nada — `fc00::/7` é conferido na máscara do primeiro
/// segmento, que é o que a função instável faz. Um IPv6 mapeado em IPv4 é
/// conferido nos dois lados: `::ffff:169.254.169.254` é o mesmo host escrito de
/// outro jeito. O `to_ipv4_mapped` (estável) é usado no lugar do `to_ipv4`
/// (deprecado) porque o compatível histórico `::/96` já cai na faixa explícita
/// abaixo, então nada escapa por escolher a versão menor.
pub fn endereco_proibido(ip: IpAddr) -> bool {
    if let IpAddr::V6(v6) = ip
        && let Some(v4) = v6.to_ipv4_mapped()
    {
        return endereco_proibido(IpAddr::V4(v4));
    }
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_link_local()
                || v4.is_private()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                // 100.64.0.0/10 é o CGNAT das operadoras; 198.18.0.0/15 é banco
                // de prova de equipamento; 192.0.0.0/23 e 192.0.2.0/24 são
                // reservados e de documentação; 240.0.0.0/4 é o fim da tabela.
                || (a == 100 && (b & 0xc0) == 64)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b <= 2)
                || a >= 240
        }
        IpAddr::V6(v6) => {
            let o = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // fc00::/7 — a rede local única do IPv6, o equivalente do 10/8.
                || (o[0] & 0xfe00) == 0xfc00
                // fe80::/10 é o link-local do IPv6, onde escuta o vizinho de rede.
                || (o[0] & 0xffc0) == 0xfe80
                // 2001:db8::/32 é a faixa de documentação: nunca um servidor.
                || (o[0] == 0x2001 && (o[1] & 0xff00) == 0xdb00)
                // ::/96 — o antigo IPv4-compatível, que é um IPv4 escrito à mão.
                || o[..6] == [0, 0, 0, 0, 0, 0]
        }
    }
}

/// O fornecedor de um nome, sem olhar o caminho: é o que separa "este host não
/// está na lista" de "este host está, mas este endpoint não".
fn fornecedor_do_host(host: &str) -> Option<&'static Fornecedor> {
    let normal = host.trim_end_matches('.').to_ascii_lowercase();
    FORNECEDORES.iter().find(|f| f.host == normal)
}

/// A conferência de um endereço antes de qualquer conexão. Pública porque o
/// teste a exercita ponta a ponta, e porque ela é a única porta de saída.
///
/// Escolhido conferir o **nome** aqui e o **endereço** logo depois, na resolução
/// (`enderecos_usaveis`), amarrando os dois no cliente com `resolve_to_addrs`:
/// conferir só o nome deixaria um `hosts` hostil apontar `pt.wikipedia.org` para
/// `127.0.0.1`, e conferir só o endereço deixaria o resolver responder outra
/// coisa na hora da conexão. Amarrar a lista conferida ao cliente fecha o vão.
pub fn validar(url: &Url) -> Result<(), Motivo> {
    if url.scheme() != "https" {
        return Err(Motivo::Esquema);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Motivo::Usuario);
    }
    if let Some(porta) = url.port()
        && porta != 443
    {
        return Err(Motivo::Porta);
    }
    let Some(host) = url.host_str() else {
        return Err(Motivo::Host);
    };
    // Um endereço literal nunca sai, mesmo que um dia entre na lista: a lista é
    // de nomes, e um `https://127.0.0.1/` escrito à mão não é um dos dois hosts.
    if let Some(literal) = endereco_literal(host)
        && endereco_proibido(literal)
    {
        return Err(Motivo::Endereco);
    }
    if endereco_literal(host).is_some() {
        // Passou pelo filtro de faixas mas ainda é um endereço literal: fora do
        // desenho da lista, e é o Host quem diz isso — a allowlist é de nomes.
        return Err(Motivo::Host);
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err(Motivo::Endereco);
    }
    // Os dois motivos são diferentes porque a correção é diferente: um host fora
    // da lista é a política dizendo não; um host da lista com outro caminho é um
    // endpoint que ninguém declarou — e é assim que um host permitido deixaria de
    // ser um endpoint e viraria proxy para qualquer coisa naquela máquina.
    let Some(fornecedor) = fornecedor_do_host(host) else {
        return Err(Motivo::Host);
    };
    if !url.path().starts_with(fornecedor.prefixo) {
        return Err(Motivo::Caminho);
    }
    Ok(())
}

/// O host é um endereço escrito à mão? IPv6 vem entre colchetes do `url` crate,
/// IPv4 vem cru — e os dois têm de cair na conferência de faixas, porque um
/// `https://169.254.169.254/` não é um nome de host da lista nem de longe.
fn endereco_literal(host: &str) -> Option<IpAddr> {
    let desencolchetado = host
        .strip_prefix('[')
        .and_then(|resto| resto.strip_suffix(']'))
        .unwrap_or(host);
    desencolchetado.parse::<IpAddr>().ok()
}

/// A resolução antes da conexão: só endereços públicos, e a lista vazia é erro.
pub fn enderecos_usaveis(host: &str, porta: u16) -> Result<Vec<SocketAddr>, Motivo> {
    let todos = (host, porta)
        .to_socket_addrs()
        .map_err(|_| Motivo::SemEndereco)?
        .collect::<Vec<_>>();
    escolher_enderecos(todos)
}

/// O recorte puro, separado da chamada de sistema para poder ser conferido sem
/// DNS: um endereço proibido na lista é um endereço que não se conecta.
fn escolher_enderecos(todos: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, Motivo> {
    let bons: Vec<SocketAddr> = todos
        .into_iter()
        .filter(|a| !endereco_proibido(a.ip()))
        .collect();
    if bons.is_empty() {
        return Err(Motivo::SemEndereco);
    }
    Ok(bons)
}

/// O próximo endereço de uma cadeia de redirecionamentos, conferido antes de a
/// conexão acontecer. É aqui que um `302` para `http://169.254.169.254` morre: o
/// cliente não segue nada sozinho (`Policy::none()`), e quem segue é este laço.
///
/// O `pulos` já dados entra na mesma função que a conferência de endereço de
/// propósito: contar e conferir são as duas metades da mesma política, e um
/// laço que esquecesse de chamar uma delas teria um teto de dois redireciona-
/// mentos que só existe quando o host é ruim — que é o caso que ninguém testa.
pub fn proximo_pulo(atual: &Url, localizacao: &str, pulos: usize) -> Result<Url, Motivo> {
    if pulos >= MAX_PULOS {
        return Err(Motivo::Pulo);
    }
    let novo = atual.join(localizacao).map_err(|_| Motivo::Pulo)?;
    validar(&novo)?;
    Ok(novo)
}

/// O corpo, medido peça a peça. Estourou o teto, a resposta inteira é recusada:
/// HTML cortado no meio produce um resultado pela metade, e resultado pela
/// metade apresentado como resultado é a ferramenta mentindo duas vezes — sobre
/// o que veio e sobre o que falta.
struct Medidor {
    teto: usize,
    corpo: Vec<u8>,
}

impl Medidor {
    fn novo(teto: usize) -> Self {
        Self { teto, corpo: Vec::new() }
    }

    fn acrescentar(&mut self, peça: &[u8]) -> Result<(), Motivo> {
        if self.corpo.len().saturating_add(peça.len()) > self.teto {
            return Err(Motivo::Corpo);
        }
        self.corpo.extend_from_slice(peça);
        Ok(())
    }

    fn concluir(self) -> Vec<u8> {
        self.corpo
    }
}

// ------------------------------------------------------------ a montagens --

/// O pedido de um fornecedor: a URL já montada e conferida. Sem DNS e sem
/// conexão aqui, o que dá para testar os dois sem rede.
struct Alvo {
    fornecedor: &'static Fornecedor,
    url: Url,
}

/// Monta o pedido. A consulta entra como valor de um parâmetro e nada mais: o
/// host, o esquema, o caminho e os parâmetros fixos são deste arquivo.
fn montar(fornecedor: &'static Fornecedor, consulta: &str, maximo: usize) -> Result<Alvo, Motivo> {
    let mut url = Url::parse(fornecedor.base).map_err(|_| Motivo::Host)?;
    {
        let mut pares = url.query_pairs_mut();
        // Os parâmetros fixos vão antes da consulta, que é o que um servidor
        // espera e o que impede um valor de consulta de reescrever um deles:
        // `query_pairs_mut` codifica, então um `&gsrnamespace=2` escrito dentro
        // da consulta é um `&` literal no valor, não um parâmetro novo.
        match fornecedor.nome {
            "duckduckgo" => {
                pares.append_pair("kl", "br-pt");
                pares.append_pair("t", "canonical");
            }
            "wikipedia" => {
                pares.append_pair("action", "query");
                pares.append_pair("format", "json");
                pares.append_pair("formatversion", "2");
                pares.append_pair("generator", "search");
                pares.append_pair("gsrnamespace", "0");
                pares.append_pair("prop", "info|extracts");
                pares.append_pair("exintro", "1");
                pares.append_pair("explaintext", "1");
                pares.append_pair("redirects", "");
            }
            outro => unreachable!("fornecedor fora da lista: {outro}"),
        }
        pares.append_pair(fornecedor.chave_consulta, consulta);
        if let Some(chave) = fornecedor.chave_limite {
            pares.append_pair(chave, &maximo.to_string());
        }
    }
    validar(&url)?;
    Ok(Alvo { fornecedor, url })
}

/// Um resultado, com a origem escrita junto. O `host` é o que o cartão exibe: um
/// título e um resumo sem o de onde vieram seriam texto da máquina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resultado {
    pub titulo: String,
    pub url: String,
    pub resumo: String,
    pub host: &'static str,
    pub fornecedor: &'static str,
}

/// O que um fornecedor respondeu, para o cartão dizer o que aconteceu em vez de
/// mostrar uma lista mais curta sem explicação.
enum Resposta {
    Lista(Vec<Resultado>),
    Recusada(Motivo),
    Falha(String),
}

// ----------------------------------------------------------------- o cache --

/// A chave do cache: o par que decide a resposta, e nada mais. Escritas à mão,
/// como em `state.rs:700` e em `ai/memoria.rs::CacheConsultas` — uma chave
/// implícita é o cache que devolve a resposta de outra pergunta, e um teto sem
/// expiração declarada é a memória que ninguém manda embora.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Chave {
    consulta: String,
    maximo: usize,
}

/// Uma resposta guardada, com a hora em que foi guardada e o carimbo que decide
/// qual entrada sai quando o teto estoura.
#[derive(Debug, Clone)]
struct Entrada {
    resultados: Vec<Resultado>,
    falhas: Vec<(&'static str, String)>,
    gravada: Instant,
    carimbo: u64,
}

/// O cache das consultas web do processo.
#[derive(Default)]
struct Cache {
    entradas: HashMap<Chave, Entrada>,
    carimbo: u64,
}

impl Cache {
    fn novo_carimbo(&mut self) -> u64 {
        self.carimbo += 1;
        self.carimbo
    }

    /// A consulta guardada, se ainda vale. Expirada ela sai **agora**, não na
    /// poda seguinte: corpo velho parado no mapa contando contra o teto é o
    /// cache que cresce e nunca solta.
    fn buscar(&mut self, chave: &Chave, agora: Instant) -> Option<Entrada> {
        let viva = self
            .entradas
            .get(chave)
            .is_some_and(|e| agora.duration_since(e.gravada) < VALIDADE_CACHE);
        if !viva {
            self.entradas.remove(chave);
            return None;
        }
        self.carimbo += 1;
        let carimbo = self.carimbo;
        let entrada = self.entradas.get_mut(chave).expect("a entrada foi conferida acima");
        entrada.carimbo = carimbo;
        Some(entrada.clone())
    }

    /// Guarda a resposta e corta pelo teto, na mesma ordem do cache de fichas:
    /// insere, e enquanto passou, fora a mais velha.
    fn gravar(
        &mut self,
        chave: Chave,
        resultados: Vec<Resultado>,
        falhas: Vec<(&'static str, String)>,
        agora: Instant,
    ) {
        let carimbo = self.novo_carimbo();
        self.entradas.insert(
            chave,
            Entrada { resultados, falhas, gravada: agora, carimbo },
        );
        while self.entradas.len() > TETO_DO_CACHE {
            let mais_velha =
                self.entradas.iter().min_by_key(|(_, e)| e.carimbo).map(|(k, _)| k.clone());
            match mais_velha {
                Some(c) => {
                    self.entradas.remove(&c);
                }
                None => break,
            }
        }
    }

    /// Esquece tudo. Chamado no ponto de escrita da escolha (`definir`), que é o
    /// único lugar do aplicativo onde a política de saída muda.
    fn limpar(&mut self) {
        self.entradas.clear();
    }

    fn len(&self) -> usize {
        self.entradas.len()
    }
}

/// O cache mora no processo pelo mesmo motivo da escolha (`memoria()`): catálogo
/// e execução são chamados sem caminho nenhum, e um cache recriado a cada chamada
/// nunca seria lido duas vezes — que é a definição de cache que não existe.
fn cache_global() -> &'static RwLock<Cache> {
    static CACHE: OnceLock<RwLock<Cache>> = OnceLock::new();
    CACHE.get_or_init(RwLock::default)
}

/// Quantas consultas o processo tem guardadas agora. É o número com que o teste
/// prova que o cache é lido e não só escrito, e é o que um diagnóstico lê sem
/// abrir o mapa por fora.
pub fn consultas_guardadas() -> usize {
    trava_leitura(cache_global()).len()
}

/// A porta do cache dentro da execução. Ela existe separada do `Cache` porque a
/// trava não pode atravessar a rede: tomada para ler, largada, retomada para
/// escrever — a mesma política de `state.rs:699`, que abre e fecha o lock em
/// volta do trabalho lento em vez de segurar o aplicativo parado quinze segundos
/// com um mapa na mão. O custo é sabido e é aceito: duas consultas idênticas ao
/// mesmo tempo podem ambas ir à rede, e a segunda grava por cima. Trocar isso por
/// consistência seria serializar busca com busca, que é o defeito que este
/// arquivo acabou de matar.
trait PortaCache {
    fn procurar(&self, chave: &Chave, agora: Instant) -> Option<Entrada>;
    fn guardar(
        &self,
        chave: Chave,
        resultados: Vec<Resultado>,
        falhas: Vec<(&'static str, String)>,
        agora: Instant,
    );
}

struct PortaGlobal;

impl PortaCache for PortaGlobal {
    fn procurar(&self, chave: &Chave, agora: Instant) -> Option<Entrada> {
        // `buscar` move carimbo e remove expirada: é escrita, não leitura, e por
        // isso a trava é de escrita.
        trava_escrita(cache_global()).buscar(chave, agora)
    }

    fn guardar(
        &self,
        chave: Chave,
        resultados: Vec<Resultado>,
        falhas: Vec<(&'static str, String)>,
        agora: Instant,
    ) {
        trava_escrita(cache_global()).gravar(chave, resultados, falhas, agora);
    }
}

// --------------------------------------------------------------- o coletor --

/// Quem traz os lotes crus de cada fornecedor. A porta existe separada porque o
/// que decide a lista final — cache, dedup, ranking, cartão — é código puro, e
/// ele tem de poder ser conferido numa máquina sem cabo de rede: nenhum teste
/// deste arquivo pede nada a ninguém, e `a_segunda_consulta_igual_nao_toca_na_rede`
/// conta chamadas em vez de medir segundos.
trait Coletor {
    fn coletar(
        &self,
        alvos: &[Alvo],
        maximo: usize,
        parada: Option<Parada>,
    ) -> Result<Vec<(&'static str, Resposta)>>;
}

/// O «já pode parar» virado em futuro: a primeira leitura acontece antes de
/// qualquer tick e depois a cada `PASSO_PARADA`. Essa ordem é o que faz uma
/// parada já ligada vencer a corrida no mesmo `poll` — num `select!` enviesado o
/// ramo que devolve `Ready` primeiro fecha os outros sem polí-los, e o primeiro
/// `poll` da viagem é exatamente onde o soquete seria aberto.
async fn ate_parada(parada: &Parada) {
    let mut tico = tokio::time::interval(PASSO_PARADA);
    loop {
        if parada() {
            return;
        }
        tico.tick().await;
    }
}

/// Corre a viagem e, acendida a parada no meio dela, derruba os futuros pendurados
/// — que são os soquetes abertos do `reqwest`, descartados junto. Sem este ramo o
/// `Parar` cortava só a espera de quem chamou (`mcp/execucao.rs`), e a busca
/// continuava saindo pela porta de saída por até `PRAZO_GERAL` depois de a
/// conversa ter virado a página. É o mesmo desenho de `bloqueante_cancelavel`: o
/// trabalho entra por parâmetro, então a corrida é conferível sem rede.
async fn correndo_com_parada<T>(
    parada: Option<Parada>,
    viagem: impl std::future::Future<Output = T>,
) -> Result<T> {
    let Some(parada) = parada else {
        return Ok(viagem.await);
    };
    tokio::select! {
        biased;
        _ = ate_parada(&parada) => bail!(tr("erros.pedidoCancelado", &[])),
        feito = viagem => Ok(feito),
    }
}

/// O coletor de verdade: os fornecedores no ar ao mesmo tempo, cada um com o seu
/// prazo, dentro do runtime que esta chamada já monta para dirigir o cliente
/// HTTPS assíncrono — o mesmo precedente de `bancos/motor/mysql.rs:180`. Nada
/// aqui é `spawn` solto: o teto de pedidos simultâneos é `TETO_SIMULTANEOS`, o
/// relógio por fonte é `PRAZO_FONTE` e o da chamada é `PRAZO_GERAL`.
struct ColetorReal;

impl Coletor for ColetorReal {
    fn coletar(
        &self,
        alvos: &[Alvo],
        maximo: usize,
        parada: Option<Parada>,
    ) -> Result<Vec<(&'static str, Resposta)>> {
        let Ok(runtime) =
            tokio::runtime::Builder::new_current_thread().enable_all().build()
        else {
            // Sem motor não há pedido nenhum, e o caminho é o de sempre: cada
            // fonte responde com a recusa dela, a chamada não pânico.
            return Ok(alvos
                .iter()
                .map(|a| (a.fornecedor.nome, Resposta::Falha(erro("Motor", &[]))))
                .collect());
        };
        runtime.block_on(correndo_com_parada(parada, coletar_em_paralelo(alvos, maximo)))
    }
}

/// Os pedidos em paralelo, com a ordem dos lotes sendo a ordem de
/// `FORNECEDORES` e não a de quem respondeu primeiro: o cartão e o dedup têm de
/// ser reprodutíveis, e um laço `for ... .await` serial era o que fazia duas
/// fontes custarem a soma das latências — com `PRAZO_FONTE * 2 = 24s` acima do
/// `PRAZO_GERAL` de 15s, a fonte mais devagar não chegava nem a responder.
async fn coletar_em_paralelo(
    alvos: &[Alvo],
    maximo: usize,
) -> Vec<(&'static str, Resposta)> {
    use futures_util::StreamExt;
    let trabalho = tokio::time::timeout(PRAZO_GERAL, async {
        futures_util::stream::iter(alvos.iter().map(|alvo| async move {
            let nome = alvo.fornecedor.nome;
            match tokio::time::timeout(PRAZO_FONTE, pedir(alvo, maximo)).await {
                Ok(resposta) => (nome, resposta),
                // Uma fonte lenta sai da lista com o motivo dela e as outras
                // continuam: a parede de um servidor não é a parede da busca.
                Err(_) => (nome, Resposta::Recusada(Motivo::Prazo)),
            }
        }))
        .buffered(TETO_SIMULTANEOS.min(alvos.len().max(1)))
        .collect::<Vec<_>>()
        .await
    })
    .await;
    match trabalho {
        Ok(lotes) => lotes,
        // O relógio de parede cortando é o caso que o prazo por fonte devia
        // impedir; se ainda assim acontecer, o que faltou foi tempo, e é tempo
        // que se diz — lista vazia sem motivo seria a tela mentindo.
        Err(_) => alvos
            .iter()
            .map(|a| (a.fornecedor.nome, Resposta::Recusada(Motivo::Prazo)))
            .collect(),
    }
}

// ----------------------------------------------------------------- a busca --

/// Executa a ferramenta com a escolha do disco. Síncrona como as outras do
/// catálogo: quem chama roda isto numa tarefa bloqueante, e o runtime abaixo é o
/// mesmo truque dos motores de banco (`bancos/motor/mysql.rs:180`) — uma thread
/// só para dirigir o cliente HTTPS assíncrono que já está no aplicativo.
pub fn buscar(args: &Map<String, Value>, parada: Option<Parada>) -> Result<Saida> {
    buscar_com_parada(args, &rede_atual(), parada)
}

/// A mesma execução com a escolha escrita à mão. Ela existe separada porque a
/// escolha global é uma só por processo, e um teste que a ligasse mudaria a
/// resposta de todo o resto da suíte — que roda em threads paralelas.
pub fn buscar_com(args: &Map<String, Value>, rede: &Rede) -> Result<Saida> {
    buscar_com_parada(args, rede, None)
}

/// A busca com o «já pode parar» de quem chamou. Sem ele a viagem inteira
/// continuava depois do Parar, por até `PRAZO_GERAL`, com dois soquetes abertos
/// para fora da máquina num turno que o aplicativo já enterrou.
pub fn buscar_com_parada(
    args: &Map<String, Value>,
    rede: &Rede,
    parada: Option<Parada>,
) -> Result<Saida> {
    buscar_na(args, rede, &ColetorReal, &PortaGlobal, parada)
}

/// A execução com o cache e o coletor no lugar. É por aqui que o teste entra sem
/// sair da máquina: o laço de decisão é exatamente o mesmo, só quem traz os
/// bytes é outro.
fn buscar_na(
    args: &Map<String, Value>,
    rede: &Rede,
    coletor: &dyn Coletor,
    porta: &dyn PortaCache,
    parada: Option<Parada>,
) -> Result<Saida> {
    // O turno que já acabou não precisa nem saber se a rede estava ligada: a
    // resposta dele é esta, e ela não custa pedido nenhum. É também o fio que o
    // teste `o_parar_do_turno_chega_a_busca_web` confere, de `local::executar`
    // até aqui, com a escolha global do disco deixada em paz.
    if parada.as_ref().is_some_and(|p| p()) {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    if !rede.ativa {
        bail!("{}", erro("Desligada", &[]));
    }
    let consulta = obrigatorio(args, "consultaRede")?;
    // A última porta antes de os bytes saírem da máquina. Uma consulta de busca é
    // texto que o modelo escreveu e que vai virar URL pública em três fornecedores
    // de uma vez — e um segredo colado na consulta por engano é um segredo
    // publicado, não um segredo pesquisado. Rubricar a consulta não custa nada
    // legítimo: nenhuma busca precisa de uma `sk-` dentro dela.
    let consulta = crate::ai::segredo::redigir(&consulta);
    let pedido = inteiro(args, "maximoResultados");
    // O teto é do código, não do pedido: um modelo que peça 100000 resultados
    // recebe cinco, e a recusa não é um erro — é a política da ferramenta.
    let maximo = pedido.unwrap_or(MAX_RESULTADOS).clamp(1, MAX_RESULTADOS);
    let chave = Chave { consulta: consulta.clone(), maximo };
    let agora = Instant::now();

    if let Some(entrada) = porta.procurar(&chave, agora) {
        // A resposta guardada vem com a linha que diz que ela é guardada: um
        // resultado de rede apresentado como se fosse de agora seria a
        // ferramenta mentindo sobre a própria idade.
        return Ok(saida(&consulta, &entrada.resultados, &entrada.falhas, true));
    }

    let mut alvos: Vec<Alvo> = Vec::new();
    // Recusar aqui só acontece se uma constante deste arquivo for inválida, e o
    // caminho é o mesmo de sempre: o cartão diz, a conexão não acontece.
    let mut falhas: Vec<(&'static str, String)> = Vec::new();
    for fornecedor in FORNECEDORES {
        match montar(fornecedor, &consulta, maximo) {
            Ok(alvo) => alvos.push(alvo),
            Err(motivo) => falhas.push((fornecedor.nome, motivo.escrito())),
        }
    }

    let mut lotes: Vec<(&'static str, Vec<Resultado>)> = Vec::new();
    for (nome, resposta) in coletor.coletar(&alvos, maximo, parada)? {
        match resposta {
            Resposta::Lista(itens) => lotes.push((nome, itens)),
            Resposta::Recusada(motivo) => falhas.push((nome, motivo.escrito())),
            Resposta::Falha(detalhe) => falhas.push((nome, detalhe)),
        }
    }
    // A ordem de chegada deixa de ser a ordem apresentada dentro de uma função
    // com nome e teste, não espalhada em três laços: ver `escolher_resultados`.
    let resultados = escolher_resultados(lotes, &consulta, maximo);

    if resultados.is_empty() && !alvos.is_empty() && falhas.len() >= alvos.len() {
        let motivos = falhas
            .iter()
            .map(|(f, m)| format!("{f}: {m}"))
            .collect::<Vec<_>>()
            .join(" · ");
        bail!("{}", erro("TodosFalharam", &[("detalhe", &motivos)]));
    }

    // Guarda-se também a resposta vazia: "nenhum resultado chegou" é resposta, e
    // re-perguntar a mesma coisa a cada turno é justamente o pedido de rede que
    // a política desta máquina diz para não repetir. A recusa inteira (`bail`
    // acima) não entra: o motivo de uma falha não é um resultado.
    porta.guardar(chave, resultados.clone(), falhas.clone(), agora);
    Ok(saida(&consulta, &resultados, &falhas, false))
}

// ---------------------------------------------------- a ordem e o dedup --

/// A URL sem as coisas que não mudam a página.
///
/// WHY: o DuckDuckGo devolve `pt.wikipedia.org/wiki/Amazonas` embrulhado e a
/// Wikipédia devolve o mesmo endereço canônico; contados como dois, os dois
/// ocupam vagas das cinco que a ferramenta prometeu ao modelo e o resultado que
/// faltava desaparece da lista. Fragmento, barra final, maiúsculas do host e os
/// parâmetros de rastro que o próprio buscador cola (`utm_*`, `fbclid`, `gclid`)
/// também não são páginas diferentes — e um cartão com o mesmo link duas vezes é
/// um cartão errado, não um cartão comprido.
fn chave_de_url(url: &str) -> String {
    let Ok(analisada) = Url::parse(url) else {
        return url.trim().to_ascii_lowercase();
    };
    let host = analisada
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    // A porta padrão de cada esquema NÃO é uma porta diferente: `:443` escrito à
    // mão é a mesma página de sempre, e contá-la como outra encheria a lista de
    // repetidas. Uma porta explícita fora do padrão continua sendo outra página.
    // `Url` não expõe a porta padrão do esquema, então ela é dita aqui, e só os
    // dois esquemas que o validador aceita (`endereco_proibido`) chegam vivos.
    let padrao = match analisada.scheme() {
        "https" => 443,
        "http" => 80,
        _ => 0,
    };
    let porta = match analisada.port() {
        Some(p) if p == padrao => String::new(),
        Some(p) => format!(":{p}"),
        None => String::new(),
    };
    let caminho = analisada.path().trim_end_matches('/');
    let pares: Vec<String> = analisada
        .query_pairs()
        .filter(|(k, _)| {
            let nome = k.as_ref();
            !nome.starts_with("utm_") && !matches!(nome, "fbclid" | "gclid")
        })
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let consulta =
        if pares.is_empty() { String::new() } else { format!("?{}", pares.join("&")) };
    format!("{host}{porta}{caminho}{consulta}")
}

/// Os pontos de um resultado contra a consulta, num lugar só.
///
/// WHY destes pesos: o que o modelo vai citar é o que responde à pergunta, não o
/// que o fornecedor pagou para mostrar. Cobrir o termo no **título** pesa o dobro
/// de cobri-lo no resumo, porque o título é o que o próprio servidor escreve
/// sobre a página enquanto o resumo é um recorte escolhido por quem indexou — e
/// nem sempre é o recorte que responde. Ter resumo soma um ponto, porque linha sem
/// resumo é título repetido no cartão. Nenhum peso é de fornecedor: a ordem de
/// `FORNECEDORES` desempata quem chegou primeiro quando os pontos empatam, e nunca
/// decide quem entra na lista.
fn pontuacao(resultado: &Resultado, consulta: &str) -> i32 {
    let titulo = resultado.titulo.to_lowercase();
    let resumo = resultado.resumo.to_lowercase();
    let mut pontos = 0;
    for termo in termos(consulta) {
        if titulo.contains(&termo) {
            pontos += 4;
        } else if resumo.contains(&termo) {
            pontos += 2;
        }
    }
    if !resultado.resumo.trim().is_empty() {
        pontos += 1;
    }
    pontos
}

/// As palavras da consulta, com o que não procura nada fora. Três letras é o
/// corte: "de", "a", "um" aparecem em qualquer frase em português e dariam nota
/// cheia a qualquer página — contá-las seria trocar o ranqueio por ruído.
fn termos(consulta: &str) -> Vec<String> {
    consulta
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|p| p.chars().count() >= 3)
        .map(str::to_string)
        .collect()
}

/// A lista apresentada: URL repetida sai uma vez, e a ordem é a dos pontos, não
/// a da chegada.
///
/// As três regras, nesta ordem, e o motivo de cada uma:
/// 1. **dedup por `chave_de_url`**, ficando a primeira aparição e completando o
///    que nela falta: o buscador devolve às vezes o link cru e o outro fornecedor
///    devolve o mesmo endereço com a introdução — jogar a introdução fora para
///    "manter o primeiro" seria escolher o cartão pior por purismo;
/// 2. **dentro de cada fornecedor**, os itens são ordenados por `pontuacao` com
///    desempate na ordem do documento (a `sort_by` do Rust é estável), para que o
///    ranqueio do servidor não se perca onde os pontos empatam;
/// 3. **nenhum fornecedor leva mais da metade** da lista quando há outro com o que
///    mostrar, e a vaga livre vai para o melhor item do outro. Com uma fonte só a
///    lista é dela inteira: diversidade é consequência de haver duas fontes, não
///    cota que se preenche com resultado pior.
///
/// E a regra 3 tem o cinto de segurança da segunda rodada: esgotada a cota de
/// todos sem encher a lista, o que sobra de vaga é preenchido pelo melhor item
/// restante. Encurtar a lista que a ferramenta prometeu ao modelo, quando havia
/// o que pôr nela, seria o ranqueio virar censura de tamanho.
fn escolher_resultados(
    lotes: Vec<(&'static str, Vec<Resultado>)>,
    consulta: &str,
    maximo: usize,
) -> Vec<Resultado> {
    let mut vistas: HashMap<String, (usize, usize)> = HashMap::new();
    let mut pools: Vec<(&'static str, Vec<Resultado>)> = Vec::new();
    for (nome, itens) in lotes {
        let mut ficam: Vec<Resultado> = Vec::new();
        for resultado in itens {
            let chave = chave_de_url(&resultado.url);
            match vistas.get(&chave).copied() {
                Some((pool, posto)) => {
                    let existente = &mut pools[pool].1[posto];
                    if existente.titulo.trim().is_empty() {
                        existente.titulo = resultado.titulo;
                    }
                    if existente.resumo.trim().is_empty() {
                        existente.resumo = resultado.resumo;
                    }
                }
                None => {
                    vistas.insert(chave, (pools.len(), ficam.len()));
                    ficam.push(resultado);
                }
            }
        }
        ficam.sort_by(|a, b| pontuacao(b, consulta).cmp(&pontuacao(a, consulta)));
        if !ficam.is_empty() {
            pools.push((nome, ficam));
        }
    }
    // Com uma fonte em campo o teto dela é a lista inteira; com duas ou mais,
    // metade arredondada para cima. Zero não é teto: `maximo` já vem clampedo em
    // `buscar_na`, e o `max(1)` é o cinto para quem chamar esta função à mão.
    let teto_por_fonte =
        if pools.len() > 1 { maximo.div_ceil(2) } else { maximo }.max(1).min(maximo);

    let mut posição: Vec<usize> = vec![0; pools.len()];
    let mut tomados: Vec<usize> = vec![0; pools.len()];
    let mut saída: Vec<Resultado> = Vec::with_capacity(maximo);
    tomar_vagas(&pools, &mut posição, &mut tomados, consulta, maximo, Some(teto_por_fonte), &mut saída);
    tomar_vagas(&pools, &mut posição, &mut tomados, consulta, maximo, None, &mut saída);
    saída
}

/// Enche a lista até `maximo` pelo melhor item disponível em cada rodada,
/// respeitando `teto` por fornecedor quando ele existe (`None` = rodada livre).
/// Extraído porque as duas rodadas são o mesmo laço, e dois laços escritos à mão
/// são dois lugares onde a política pode divergir.
fn tomar_vagas(
    pools: &[(&'static str, Vec<Resultado>)],
    posição: &mut [usize],
    tomados: &mut [usize],
    consulta: &str,
    maximo: usize,
    teto: Option<usize>,
    saída: &mut Vec<Resultado>,
) {
    while saída.len() < maximo {
        let mut melhor: Option<(i32, usize)> = None;
        for (i, (_, itens)) in pools.iter().enumerate() {
            if posição[i] >= itens.len() {
                continue;
            }
            if let Some(teto) = teto {
                if tomados[i] >= teto {
                    continue;
                }
            }
            let pontos = pontuacao(&itens[posição[i]], consulta);
            if melhor.is_none_or(|(melhor_pontos, _)| pontos > melhor_pontos) {
                melhor = Some((pontos, i));
            }
        }
        let Some((_, i)) = melhor else { break };
        saída.push(pools[i].1[posição[i]].clone());
        posição[i] += 1;
        tomados[i] += 1;
    }
}

/// Um fornecedor, do pedido ao corpo medido. Nenhum erro de rede é pânico: ele
/// vira uma linha no cartão, porque metade dos resultados com a outra metade
/// explicada é mais honesta que uma exceção sem contexto.
async fn pedir(alvo: &Alvo, maximo: usize) -> Resposta {
    let porta = alvo.url.port().unwrap_or(443);
    let enderecos = match enderecos_usaveis(alvo.url.host_str().unwrap_or(""), porta) {
        Ok(e) => e,
        Err(m) => return Resposta::Recusada(m),
    };
    let cliente = match reqwest::Client::builder()
        .user_agent(concat!("Aether/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(PRAZO_CONEXAO)
        .timeout(PRAZO_PEDIDO)
        // O cliente não segue nada: cada pulo volta aqui e é conferido.
        .redirect(reqwest::redirect::Policy::none())
        // Os endereços conferidos são os endereços conectados — sem deixar que o
        // resolvedor responda outra coisa entre a conferência e a conexão.
        .resolve_to_addrs(alvo.fornecedor.host, &enderecos)
        .build()
    {
        Ok(c) => c,
        Err(e) => return Resposta::Falha(e.to_string()),
    };

    // Declarado vazio de propósito: o único caminho que chega ao leitor abaixo é
    // o `break` logo depois de o medidor fechar, então nunca há um corpo pela
    // metade para ser parsedo.
    let corpo: Vec<u8>;
    let mut atual = alvo.url.clone();
    let mut pulos = 0usize;
    loop {
        let resposta = match cliente.get(atual.clone()).send().await {
            Ok(r) => r,
            Err(e) => return Resposta::Falha(erro("Falhou", &[("detalhe", &e.to_string())])),
        };
        let status = resposta.status();
        if status.is_redirection() {
            let Some(local) = resposta
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Resposta::Falha(erro(
                    "SemDestino",
                    &[("codigo", &status.as_u16().to_string())],
                ));
            };
            match proximo_pulo(&atual, local, pulos) {
                Ok(novo) => {
                    atual = novo;
                    pulos += 1;
                    continue;
                }
                Err(m) => return Resposta::Recusada(m),
            }
        }
        if !status.is_success() {
            return Resposta::Falha(erro("Resposta", &[("codigo", &status.as_u16().to_string())]));
        }
        // O `Content-Length` mentiroso não engana o teto — o Medidor corta por
        // peça — mas uma resposta que anuncia 40 MiB já chegou grande o bastante
        // para não ser lida: a conferência antecipada economiza o corpo inteiro.
        if resposta.content_length().is_some_and(|n| n > LIMITE_CORPO as u64) {
            return Resposta::Recusada(Motivo::Corpo);
        }
        let mut medidor = Medidor::novo(LIMITE_CORPO);
        let mut resposta = resposta;
        loop {
            match tokio::time::timeout(PRAZO_PEDIDO, resposta.chunk()).await {
                Err(_) => return Resposta::Recusada(Motivo::Prazo),
                Ok(Err(e)) => {
                    return Resposta::Falha(erro("Falhou", &[("detalhe", &e.to_string())]));
                }
                Ok(Ok(None)) => break,
                Ok(Ok(Some(peça))) => {
                    if let Err(m) = medidor.acrescentar(&peça) {
                        return Resposta::Recusada(m);
                    }
                }
            }
        }
        corpo = medidor.concluir();
        break;
    }

    let texto = corpo_para_texto(&corpo);
    let mut resultados = match alvo.fornecedor.meio {
        Meio::Html => ler_html(&texto, maximo),
        Meio::Json => ler_json(&texto, maximo),
    };
    for r in resultados.iter_mut() {
        r.fornecedor = alvo.fornecedor.nome;
    }
    resultados.truncate(maximo);
    Resposta::Lista(resultados)
}

// ------------------------------------------------------------------ os ler --

/// O corpo em texto, com o charset que a própria página declarou.
///
/// WHY: `String::from_utf8_lossy` troca o byte que não casa por U+FFFD, e uma
/// página em latin-1 — que é o que um sítio antigo ainda devolve — chegaria ao
/// modelo como "Rio Sã_o Paul_o". O acento perdido ali não é estética: é parte do
/// nome, e o modelo cita o que lê. É a mesma mão de `local/terminal.rs:62`, que
/// faz o mesmo com a página de códigos do console do Windows. Sem etiqueta, a
/// regra é a do padrão HTML5: UTF-8 estrito, e na falta dele a página de códigos
/// do Windows, nunca um byte jogado fora.
fn corpo_para_texto(corpo: &[u8]) -> String {
    if let Some(rotulo) = rotulo_charset(corpo) {
        // `for_label` é o que casa `iso-8859-1`, `latin-1`, `windows-1252` e
        // `utf8` com a codificação certa, incluindo os apelidos que os servidores
        // escrevem errados de propósito histórico. Uma etiqueta que ninguém
        // conhece não é licença para adivinhar: volta para a regra de sempre.
        if let Some(codificacao) = encoding_rs::Encoding::for_label(rotulo.as_bytes()) {
            return codificacao.decode(corpo).0.into_owned();
        }
    }
    match std::str::from_utf8(corpo) {
        Ok(texto) => texto.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(corpo).0.into_owned(),
    }
}

/// O `charset=` declarado nos primeiros bytes do documento — `<meta charset=…>`
/// ou `<meta http-equiv="Content-Type" content="…; charset=…">`. O `Content-Type`
/// do HTTP era a fonte melhor, mas ele morre junto com a resposta: `pedir` devolve
/// o corpo medido, e é no corpo que a etiqueta está quando o servidor não a pôs no
/// cabeçalho, que é o caso mais comum de uma página de 1998.
fn rotulo_charset(corpo: &[u8]) -> Option<String> {
    let recorte = &corpo[..corpo.len().min(JANELA_CHARSET)];
    let minusculo: String =
        recorte.iter().map(|b| b.to_ascii_lowercase() as char).collect();
    let inicio = minusculo.find("charset=")? + "charset=".len();
    let resto = minusculo[inicio..].trim_start();
    let corpo = resto.trim_start_matches(['"', '\'']);
    let fim = corpo.find(['"', '\'', '>', ';', ' ']).unwrap_or(corpo.len());
    let rotulo = corpo[..fim].trim();
    (!rotulo.is_empty()).then(|| rotulo.to_string())
}

/// As âncoras `<a ...>...</a>` de um HTML, na ordem do documento. Um ler de
/// HTML de verdade custaria uma dependência nova; o que se precisa aqui são os
/// links marcados com uma classe, e um scanner de âncoras os acha sem prometer
/// o que não cumpre: uma página malformada devolve menos itens, nunca um item
/// inventado.
fn ancoras(html: &str) -> Vec<(String, String)> {
    let mut saída = Vec::new();
    let mut resto = html;
    while let Some(inicio) = find_case_insensitive(resto, "<a ") {
        let depois = &resto[inicio + 3..];
        let Some(fim_abertura) = depois.find('>') else { break };
        let atributos = depois[..fim_abertura].to_string();
        let corpo = &depois[fim_abertura + 1..];
        let Some(fim_fecho) = find_case_insensitive(corpo, "</a") else { break };
        saída.push((atributos, corpo[..fim_fecho].to_string()));
        resto = &corpo[fim_fecho..];
    }
    saída
}

fn find_case_insensitive(texto: &str, agulha: &str) -> Option<usize> {
    let minusculo = texto.to_ascii_lowercase();
    minusculo.find(&agulha.to_ascii_lowercase())
}

/// Tira as etiquetas que um servidor pôs no trecho (`<b>` em volta do termo
/// buscado) e desfaz as entidades que ele escapou. Sem isto o modelo recebe
/// `<b>Brasil</b>` como se fosse o texto.
fn texto_limpo(html: &str) -> String {
    let mut saída = String::with_capacity(html.len());
    let mut dentro = false;
    for c in html.chars() {
        match c {
            '<' => dentro = true,
            '>' => dentro = false,
            _ if dentro => {}
            c => saída.push(c),
        }
    }
    entidades(&saída)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// As entidades que um HTML de resultados usa. Uma lista fechada, e o que não
/// está nela fica como está — desmaiar num `&foo;` desconhecido seria esconder
/// o que o servidor escreveu.
pub fn entidades(texto: &str) -> String {
    let mut saída = texto.replace("&nbsp;", " ");
    for (nome, valor) in [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&apos;", "'"),
    ] {
        saída = saída.replace(nome, valor);
    }
    // `&#NN;` numérico, que é como um servidor escapa o que não tem nome.
    while let Some(inicio) = saída.find("&#") {
        let depois = &saída[inicio + 2..];
        let hex = depois.starts_with('x');
        let corpo = if hex { &depois[1..] } else { depois };
        let Some(fim) = corpo.find(';') else { break };
        let numero = &corpo[..fim];
        let base = if hex { 16 } else { 10 };
        let Ok(valor) = u32::from_str_radix(numero, base) else { break };
        let Some(letra) = char::from_u32(valor) else { break };
        saída.replace_range(inicio..inicio + 3 + fim + if hex { 1 } else { 0 }, &letra.to_string());
    }
    saída
}

/// A página de resultados do DuckDuckGo: um `<a class="result__a">` por título e
/// um `<a class="result__snippet">` por resumo, e o `href` do título é um
/// involucro do DuckDuckGo (`//duckduckgo.com/l/?uddg=<codificado>`), não o
/// endereço do resultado. Desembrulhar é o que faz o cartão mostrar a fonte em
/// vez de mostrar o intermediário.
pub fn ler_html(html: &str, maximo: usize) -> Vec<Resultado> {
    let mut saída: Vec<Resultado> = Vec::new();
    for (atributos, interior) in ancoras(html) {
        let classe = atributo(&atributos, "class").unwrap_or_default();
        let texto = texto_limpo(&interior);
        if classe.contains("result__a") {
            let Some(href) = atributo(&atributos, "href") else { continue };
            let Some(url) = desenrolar(&href) else { continue };
            saída.push(Resultado {
                titulo: texto,
                url,
                resumo: String::new(),
                host: "html.duckduckgo.com",
                fornecedor: "duckduckgo",
            });
        } else if classe.contains("result__snippet")
            && let Some(último) = saída.last_mut()
            && último.resumo.is_empty()
        {
            último.resumo = texto;
        }
        if saída.len() >= maximo {
            break;
        }
    }
    saída.retain(|r| !r.titulo.is_empty() || !r.resumo.is_empty());
    saída.into_iter().take(maximo).collect()
}

/// O valor de um atributo de etiqueta, entre aspas ou sem aspas.
fn atributo(atributos: &str, nome: &str) -> Option<String> {
    let procura = format!("{nome}=");
    let inicio = atributos.find(&procura)? + procura.len();
    let resto = atributos[inicio..].trim_start();
    if let Some(sem_aspas) = resto.strip_prefix('"') {
        return sem_aspas.split('"').next().map(str::to_string);
    }
    if let Some(sem_aspas) = resto.strip_prefix('\'') {
        return sem_aspas.split('\'').next().map(str::to_string);
    }
    resto.split_whitespace().next().map(str::to_string)
}

/// Tira o endereço do involucro do DuckDuckGo. Só HTTP e HTTPS saem: um
/// `uddg=javascript:...` ou `uddg=file:...` devolve `None` e o item desaparece,
/// porque um link que o cartão mostra é um link que alguém vai abrir.
fn desenrolar(href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let candidado = if href.starts_with("//") {
        Url::parse(&format!("https:{href}")).ok()?
    } else {
        Url::parse(href).ok()?
    };
    if let Some(uddg) =
        candidado.query_pairs().find(|(chave, _)| chave == "uddg").map(|(_, valor)| valor.into_owned())
    {
        let real = Url::parse(&uddg).ok()?;
        if matches!(real.scheme(), "http" | "https") {
            return Some(real.to_string());
        }
        return None;
    }
    matches!(candidado.scheme(), "http" | "https").then(|| candidado.to_string())
}

#[derive(Deserialize)]
struct Pagina {
    #[serde(default)]
    index: Option<u32>,
    #[serde(default)]
    title: String,
    #[serde(rename = "canonicalurl", default)]
    url: String,
    #[serde(default)]
    extract: Option<String>,
}

#[derive(Deserialize)]
struct Consulta {
    #[serde(default)]
    pages: Vec<Pagina>,
}

#[derive(Deserialize)]
struct RespostaWikipedia {
    #[serde(default)]
    query: Option<Consulta>,
}

/// O JSON do MediaWiki: `query.pages` chega sem ordem garantida e com o posto da
/// busca em `index` — que é o que ordena a lista, não a ordem do vetor. Páginas
/// sem `canonicalurl` (um redirect quebrado, uma página movida) ficam de fora:
/// título sem endereço não é uma fonte citável.
pub fn ler_json(corpo: &str, maximo: usize) -> Vec<Resultado> {
    let Ok(lida) = serde_json::from_str::<RespostaWikipedia>(corpo) else {
        return Vec::new();
    };
    let Some(query) = lida.query else { return Vec::new() };
    let mut páginas = query.pages;
    páginas.sort_by_key(|p| p.index.unwrap_or(u32::MAX));
    páginas
        .into_iter()
        .filter(|p| p.url.starts_with("https://"))
        .take(maximo)
        .map(|p| Resultado {
            titulo: p.title,
            url: p.url,
            resumo: p.extract.unwrap_or_default().trim().to_string(),
            host: "pt.wikipedia.org",
            fornecedor: "wikipedia",
        })
        .collect()
}

// ------------------------------------------------------------- o cartão --

/// O cartão e o texto do modelo. Os dois dizem a mesma coisa e os dois dizem de
/// onde veio: a primeira linha do cartão é a origem externa, e as seguintes são
/// título, resumo e endereço de cada resultado.
///
/// `da_cache` entra no cartão e no texto do modelo pela mesma razão de
/// `linha_proveniencia`: um resultado que não saiu da máquina nesta chamada tem de
/// dizer isso, senão o modelo o cita como se fosse a notícia de agora. É a
/// mentira mais fácil desta ferramenta — e a mais barata de evitar.
fn saida(
    consulta: &str,
    resultados: &[Resultado],
    falhas: &[(&'static str, String)],
    da_cache: bool,
) -> Saida {
    let aviso = frase("aviso", &[]);
    let mut linhas = vec![linha_proveniencia()];
    if da_cache {
        linhas.push(Par::texto(frase("cache", &[]), ""));
    }
    linhas.push(Par::texto(frase("consulta", &[]), consulta));
    for (n, r) in resultados.iter().enumerate() {
        // O host vai no rótulo, não só no endereço: o cartão tem de dizer de onde
        // é cada linha antes de a pessoa clicar em qualquer coisa.
        linhas.push(Par::texto(
            format!("{}. {} · {}", n + 1, r.titulo, r.host),
            format!("{} — {}", r.resumo, r.url),
        ));
    }
    for (fornecedor, motivo) in falhas {
        linhas.push(Par::texto(frase("falha", &[("fornecedor", fornecedor)]), motivo));
    }
    if resultados.is_empty() {
        linhas.push(Par::texto(frase("vazio", &[]), ""));
    }

    // O texto do modelo abre com o aviso: uma citação que ele não sabe que veio
    // de fora é uma citação que ele vai apresentar como se a máquina soubesse.
    let mut texto = format!("{aviso}\n");
    if da_cache {
        texto.push_str(&frase("cache", &[]));
        texto.push('\n');
    }
    if resultados.is_empty() {
        texto.push_str(&frase("vazio", &[]));
        texto.push('\n');
    }
    for (n, r) in resultados.iter().enumerate() {
        texto.push_str(&format!(
            "{}. {} [{}]\n   {}\n   {}\n",
            n + 1,
            r.titulo,
            r.host,
            r.resumo,
            r.url
        ));
    }
    for (fornecedor, motivo) in falhas {
        texto.push_str(&format!("{}: {motivo}\n", frase("falha", &[("fornecedor", fornecedor)])));
    }
    Saida::nova(texto, Vista::Sistema { linhas })
}

/// A linha de proveniência, montada a partir dos hosts reais da lista: se um dia
/// a allowlist muda, o cartão muda junto, e ninguém precisa lembrar de editar a
/// string de lugar nenhum.
fn linha_proveniencia() -> Par {
    let hosts: Vec<String> = hosts_permitidos().into_iter().map(str::to_string).collect();
    Par::texto(
        frase("origem", &[]),
        format!("{} · {}", frase("foraDaMaquina", &[]), hosts.join(", ")),
    )
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Uma página de resultados do DuckDuckGo, congelada do formato público: o
    /// involucro `l/?uddg=`, o `<b>` em volta do termo, a entidade escapada e o
    /// snippet na âncora seguinte. Nada aqui veio da rede durante o teste.
    const FIXTURE_DDG: &str = r#"
    <div class="results">
      <div class="result">
        <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fpt.wikipedia.org%2Fwiki%2FAmazonas&rut=abc">
          O rio <b>Amazonas</b> &amp; a bacia
        </a>
        <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fpt.wikipedia.org%2Fwiki%2FAmazonas">
          O <b>Amazonas</b> é o maior rio em volume de água &#39;do mundo&#39;.
        </a>
      </div>
      <div class="result">
        <a rel="nofollow" class="result__a" href="https://exemplo.org/outra">Outra p&#225;gina</a>
        <a class="result__snippet" href="https://exemplo.org/outra">Resumo da outra.</a>
      </div>
      <a class="result__a" href="//duckduckgo.com/l/?uddg=javascript%3Aalert(1)">Enxerto</a>
    </div>"#;

    /// A mesma resposta que o MediaWiki devolve para `generator=search`, com as
    /// páginas fora de ordem e um item sem endereço canônico.
    const FIXTURE_WIKIPEDIA: &str = r#"
    {"continue":{"gsroffset":"2"},"query":{"pages":[
      {"ns":0,"index":2,"title":"Rio Negro","canonicalurl":"https://pt.wikipedia.org/wiki/Rio_Negro","extract":"Afluente do Amazonas."},
      {"ns":0,"index":1,"title":"Amazonas","canonicalurl":"https://pt.wikipedia.org/wiki/Amazonas","extract":"Estado do norte do Brasil. Mais de 3 milhões de habitantes."},
      {"ns":0,"index":3,"title":"Pagina sem url"}
    ]}}"#;

    fn url(texto: &str) -> Url {
        Url::parse(texto).expect("url de teste é parseável")
    }

    // -- o validador: cada recusa tem o nome do defeito que a produz ---------

    #[test]
    fn um_esquema_que_nao_e_https_nao_sai() {
        assert_eq!(validar(&url("http://html.duckduckgo.com/html/")), Err(Motivo::Esquema));
        assert_eq!(validar(&url("file:///C:/windows/win.ini")), Err(Motivo::Esquema));
        assert_eq!(validar(&url("ftp://pt.wikipedia.org/")), Err(Motivo::Esquema));
        // O `javascript:` nem é uma URL de rede: sem o esquema https ele morre
        // na primeira conferência, antes de qualquer parsedor de host.
        assert_eq!(validar(&url("javascript:alert(1)")), Err(Motivo::Esquema));
        assert!(validar(&url("https://html.duckduckgo.com/html/?q=x")).is_ok());
    }

    #[test]
    fn um_host_fora_da_lista_nao_sai() {
        assert_eq!(validar(&url("https://exemplo.org/")), Err(Motivo::Host));
        // O sufixo mentiroso é o clássico: a conferência é de nome inteiro, não
        // de "termina com".
        assert_eq!(
            validar(&url("https://pt.wikipedia.org.evil.example/")),
            Err(Motivo::Host)
        );
        assert_eq!(validar(&url("https://duckduckgo.com/html/")), Err(Motivo::Host));
    }

    #[test]
    fn um_endereco_literal_proibido_nao_sai() {
        // O metadado de nuvem é a razão de existir desta lista.
        assert_eq!(
            validar(&url("https://169.254.169.254/latest/meta-data/")),
            Err(Motivo::Endereco)
        );
        assert_eq!(validar(&url("https://127.0.0.1/admin")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://[::1]/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://10.0.0.5/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://0.0.0.0/")), Err(Motivo::Endereco));
        // IPv6 que é IPv4 escrito de outro jeito cai na mesma faixa.
        assert_eq!(
            validar(&url("https://[::ffff:169.254.169.254]/")),
            Err(Motivo::Endereco)
        );
        // O nome de retorno, que não é um endereço e ainda assim é a mesma casa.
        assert_eq!(validar(&url("https://localhost/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://x.localhost/")), Err(Motivo::Endereco));
        // Um endereço público literal continua fora da lista: ela é de nomes.
        assert_eq!(validar(&url("https://8.8.8.8/")), Err(Motivo::Host));
    }

    #[test]
    fn as_faixas_proibidas_sao_as_faixas_de_casa() {
        for texto in [
            "127.0.0.1",
            "127.5.5.5",
            "169.254.169.254",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.1",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "fe80::1",
            "fc00::1",
            "::ffff:127.0.0.1",
        ] {
            let ip: IpAddr = texto.parse().expect("endereço de teste");
            assert!(endereco_proibido(ip), "{texto} passou como seguro");
        }
        for texto in ["8.8.8.8", "151.101.1.140", "2001:4860:4860::8888", "1.1.1.1"] {
            let ip: IpAddr = texto.parse().expect("endereço de teste");
            assert!(!endereco_proibido(ip), "{texto} passou como proibido");
        }
    }

    #[test]
    fn a_lista_e_de_pares_host_e_caminho() {
        // Host permitido com um caminho que não é o endpoint dele: recusado com o
        // nome do defeito, que é diferente de "host fora da lista" justamente
        // porque a correção é diferente. É o que impede um host da lista de
        // virar proxy para qualquer coisa naquela máquina.
        assert_eq!(
            validar(&url("https://pt.wikipedia.org/wiki/Usu%C3%A1rio:Root")),
            Err(Motivo::Caminho)
        );
        assert_eq!(validar(&url("https://html.duckduckgo.com/")), Err(Motivo::Caminho));
        assert_eq!(
            validar(&url("https://html.duckduckgo.com/../../etc/passwd")),
            Err(Motivo::Caminho)
        );
        assert!(validar(&url("https://pt.wikipedia.org/w/api.php?action=query")).is_ok());
    }

    #[test]
    fn credencial_e_porta_na_url_sao_recusadas() {
        assert_eq!(validar(&url("https://usuario:segredo@pt.wikipedia.org/w/api.php")), Err(Motivo::Usuario));
        assert_eq!(validar(&url("https://pt.wikipedia.org:8443/w/api.php")), Err(Motivo::Porta));
        // A porta explícita que é a de sempre não muda nada.
        assert!(validar(&url("https://pt.wikipedia.org:443/w/api.php")).is_ok());
    }

    #[test]
    fn um_pulo_para_fora_da_lista_e_recusado_antes_de_conectar() {
        let atual = url("https://html.duckduckgo.com/html/?q=amazonas");
        // Para a placa de retorno, com esquema trocado no caminho do pulo.
        assert_eq!(
            proximo_pulo(&atual, "http://169.254.169.254/latest/meta-data/", 0).unwrap_err(),
            Motivo::Esquema
        );
        assert_eq!(
            proximo_pulo(&atual, "https://169.254.169.254/latest/meta-data/", 0).unwrap_err(),
            Motivo::Endereco
        );
        assert_eq!(
            proximo_pulo(&atual, "https://exemplo.org/roubo", 0).unwrap_err(),
            Motivo::Host
        );
        // Relativo dentro do próprio endpoint: aceito, e é o único pulo legítimo.
        assert_eq!(
            proximo_pulo(&atual, "/html/?q=amazonas-2", 0).unwrap(),
            url("https://html.duckduckgo.com/html/?q=amazonas-2")
        );
    }

    /// O teto de dois pulos é conferido pela mesma função que confere o endereço,
    /// e o que o teste exige é o caso que um laço esqueceria: um destino perfeito,
    /// dentro da lista, pedido na terceira viagem. Sem o contador dentro de
    /// `proximo_pulo`, esta asserção não teria onde morar.
    #[test]
    fn a_cadeia_para_no_segundo_pulo_mesmo_com_destino_bom() {
        let atual = url("https://html.duckduckgo.com/html/?q=x");
        let destino = "/html/?q=y";
        assert!(proximo_pulo(&atual, destino, 0).is_ok());
        assert!(proximo_pulo(&atual, destino, MAX_PULOS - 1).is_ok());
        assert_eq!(proximo_pulo(&atual, destino, MAX_PULOS).unwrap_err(), Motivo::Pulo);
        assert_eq!(proximo_pulo(&atual, destino, MAX_PULOS + 5).unwrap_err(), Motivo::Pulo);
        // E o teto é o número que o cartão promete, não um número solto: dois.
        assert_eq!(MAX_PULOS, 2);
    }

    #[test]
    fn o_pulo_nunca_reinventa_a_lista() {
        // `//host/` é um protocolo relativo: herda o esquema, não a confiança.
        let atual = url("https://html.duckduckgo.com/html/?q=x");
        assert_eq!(proximo_pulo(&atual, "//exemplo.org/", 0).unwrap_err(), Motivo::Host);
        assert_eq!(proximo_pulo(&atual, "javascript:alert(1)", 0).unwrap_err(), Motivo::Esquema);
    }

    // -- a montagem do pedido: a consulta é texto, nunca rota ----------------

    #[test]
    fn a_consulta_nao_abre_rota() {
        let ddg = FORNECEDORES.iter().find(|f| f.nome == "duckduckgo").unwrap();
        let wiki = FORNECEDORES.iter().find(|f| f.nome == "wikipedia").unwrap();
        for ataque in [
            "?q=x&gsrnamespace=2",
            "http://169.254.169.254/latest/meta-data/",
            "../../../../etc/passwd",
            "javascript:alert(1)",
            "https://exemplo.org/",
            "@exemplo.org",
        ] {
            for fornecedor in [ddg, wiki] {
                let alvo = montar(fornecedor, ataque, MAX_RESULTADOS).expect("montou");
                let url = alvo.url.as_str();
                // O host, o esquema e o caminho continuam os da lista.
                assert_eq!(alvo.url.scheme(), "https", "{url}");
                assert_eq!(alvo.url.host_str().unwrap(), fornecedor.host, "{url}");
                assert!(alvo.url.path().starts_with(fornecedor.prefixo), "{url}");
                assert!(validar(&alvo.url).is_ok(), "{url}");
                // A consulta chegou inteira, como valor de um par só.
                let pares: Vec<(String, String)> =
                    alvo.url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
                let (chave, valor) = pares.iter().find(|(k, _)| k == fornecedor.chave_consulta).expect("a consulta está no pedido");
                assert_eq!(chave, fornecedor.chave_consulta);
                assert_eq!(valor, ataque, "a consulta foi alterada ou virou parâmetro");
                // Nada do ataque virou parâmetro extra: o número de pares é o da
                // montagem fixa, mais a consulta e o limite.
                let fixos = match fornecedor.nome {
                    "duckduckgo" => 2,
                    // action, format, formatversion, generator, gsrnamespace,
                    // prop, exintro, explaintext, redirects. Contadas à mão: se a
                    // montagem ganhar um parâmetro, este número tem de mudar com
                    // ela, e é assim que o teste percebe.
                    _ => 9,
                };
                let esperados = fixos + 1 + usize::from(fornecedor.chave_limite.is_some());
                assert_eq!(pares.len(), esperados, "{url} ganhou parâmetro do ataque");
            }
        }
    }

    #[test]
    fn o_limite_do_pedido_e_o_teto_da_ferramenta() {
        let wiki = FORNECEDORES.iter().find(|f| f.nome == "wikipedia").unwrap();
        let alvo = montar(wiki, "amazonas", 3).unwrap();
        let limite = alvo.url.query_pairs().find(|(k, _)| k == "gsrlimit").unwrap().1;
        assert_eq!(limite, "3");
    }

    // -- o teto de corpo -----------------------------------------------------

    #[test]
    fn o_corpo_para_no_teto_e_nao_devolve_pela_metade() {
        let peça = vec![b'x'; LIMITE_CORPO / 2];
        let mut medidor = Medidor::novo(LIMITE_CORPO);
        medidor.acrescentar(&peça).expect("metade do teto coube");
        medidor.acrescentar(&peça).expect("o teto exato cabe");
        assert_eq!(medidor.corpo.len(), LIMITE_CORPO);

        let mut estourado = Medidor::novo(LIMITE_CORPO);
        estourado.acrescentar(&vec![b'x'; LIMITE_CORPO]).unwrap();
        assert_eq!(
            estourado.acrescentar(b"um byte a mais").unwrap_err(),
            Motivo::Corpo,
            "um byte acima do teto foi aceito"
        );
        // Recusado é recusado inteiro: o corpo parcial não sai daqui para o
        // parsedor produzir um resultado pela metade.
        let mut outro = Medidor::novo(16);
        assert_eq!(outro.acrescentar(&vec![b'x'; 40]).unwrap_err(), Motivo::Corpo);
        assert_eq!(outro.corpo.len(), 0, "a peça recusada entrou no corpo");
    }

    // -- os parsedores, contra corpo congelado -------------------------------

    #[test]
    fn o_html_do_duckduckgo_vira_titulo_endereco_e_resumo() {
        let achados = ler_html(FIXTURE_DDG, MAX_RESULTADOS);
        assert_eq!(achados.len(), 2, "o involucro e o javascript: entraram: {achados:?}");
        assert_eq!(achados[0].titulo, "O rio Amazonas & a bacia");
        // O `uddg` desembrulhado: o cartão mostra a fonte, não o intermediário.
        assert_eq!(achados[0].url, "https://pt.wikipedia.org/wiki/Amazonas");
        assert_eq!(achados[0].resumo, "O Amazonas é o maior rio em volume de água 'do mundo'.");
        assert_eq!(achados[0].host, "html.duckduckgo.com");
        assert_eq!(achados[1].url, "https://exemplo.org/outra");
        // O recorde de `maximo` é respeitado antes de qualquer outra coisa.
        assert_eq!(ler_html(FIXTURE_DDG, 1).len(), 1);
    }

    #[test]
    fn o_involucro_javascript_nao_vira_link() {
        let achados = ler_html(FIXTURE_DDG, MAX_RESULTADOS);
        assert!(
            achados.iter().all(|a| a.url.starts_with("http")),
            "um link não-HTTP chegou ao cartão: {:?}",
            achados.iter().map(|a| &a.url).collect::<Vec<_>>()
        );
        assert!(achados.iter().all(|a| !a.titulo.contains("Enxerto")));
    }

    #[test]
    fn o_json_do_mediawiki_vem_na_ordem_que_o_servidor_disse() {
        let achados = ler_json(FIXTURE_WIKIPEDIA, MAX_RESULTADOS);
        assert_eq!(achados.len(), 2, "a página sem endereço entrou: {achados:?}");
        // `index` é a posição da busca; o vetor veio fora de ordem de propósito.
        assert_eq!(achados[0].titulo, "Amazonas");
        assert_eq!(achados[0].url, "https://pt.wikipedia.org/wiki/Amazonas");
        assert_eq!(achados[1].titulo, "Rio Negro");
        assert_eq!(achados[0].fornecedor, "wikipedia");
        assert_eq!(ler_json(FIXTURE_WIKIPEDIA, 1).len(), 1);
    }

    #[test]
    fn um_corpo_que_nao_e_o_esperado_devolve_nada_em_vez_de_inventar() {
        assert!(ler_json("<html>429 Too Many Requests</html>", MAX_RESULTADOS).is_empty());
        assert!(ler_json("{}", MAX_RESULTADOS).is_empty());
        assert!(ler_html("<div>nada aqui</div>", MAX_RESULTADOS).is_empty());
    }

    #[test]
    fn as_entidades_de_um_servidor_sao_texto() {
        assert_eq!(entidades("a &amp; b &lt;c&gt; &#39;d&#39; &#x27;e&#39; &nbsp;f"), "a & b <c> 'd' 'e'  f");
        assert_eq!(entidades("p&#225;gina"), "página");
        // O que não tem nome conhecido fica como está, visível.
        assert_eq!(entidades("&foo;"), "&foo;");
    }

    #[test]
    fn as_etiquetas_do_servidor_nao_chegam_ao_modelo() {
        assert_eq!(texto_limpo("O <b>Amazonas</b> é grande"), "O Amazonas é grande");
        assert_eq!(texto_limpo("  muitos\n espaços \t aqui "), "muitos espaços aqui");
    }

    // -- o endereço conferido é o endereço conectado -------------------------

    #[test]
    fn um_nome_que_s6_resolve_em_endereco_proibido_e_recusado() {
        let casa = vec!["127.0.0.1:443".parse().unwrap(), "[::1]:443".parse().unwrap()];
        assert_eq!(escolher_enderecos(casa).unwrap_err(), Motivo::SemEndereco);

        let metadado = vec!["169.254.169.254:443".parse().unwrap()];
        assert_eq!(escolher_enderecos(metadado).unwrap_err(), Motivo::SemEndereco);

        // Público e privado juntos: o privado sai da lista, o público conecta.
        let misto = vec!["127.0.0.1:443".parse().unwrap(), "91.198.174.192:443".parse().unwrap()];
        let bons = escolher_enderecos(misto).expect("sobrou o público");
        assert_eq!(bons.len(), 1);
        assert_eq!(bons[0].ip().to_string(), "91.198.174.192");
    }

    // -- valor inicial e falha fechada ---------------------------------------

    #[test]
    fn sem_arquivo_a_rede_fica_ativa_por_padrao() {
        let caminho = std::env::temp_dir().join(format!(
            "aether-rede-inexistente-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&caminho);
        let (rede, aviso) = Rede::de(&caminho);
        assert!(rede.ativa, "a primeira abertura não ativou a rede");
        assert_eq!(aviso, None, "ausência de arquivo não é defeito de leitura");
    }

    #[test]
    fn um_rede_json_quebrado_devolve_desligado_e_o_motivo() {
        let caminho = std::env::temp_dir().join(format!(
            "aether-rede-quebrado-{}.json",
            std::process::id()
        ));
        std::fs::write(&caminho, "{ isso não é json ").unwrap();
        let (rede, aviso) = Rede::de(&caminho);
        assert!(!rede.ativa, "um arquivo ilegível ligou a rede");
        assert!(aviso.is_some(), "o arquivo ilegível passou sem aviso");
        let _ = std::fs::remove_file(&caminho);
    }

    #[test]
    fn ligar_e_desligar_fica_no_disco() {
        let caminho = std::env::temp_dir().join(format!(
            "aether-rede-grava-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&caminho);
        Rede { ativa: true }.gravar(&caminho).expect("gravei");
        let (lido, aviso) = Rede::de(&caminho);
        assert!(lido.ativa, "liguei e o disco diz o contrário");
        assert_eq!(aviso, None);
        assert!(std::fs::read_to_string(&caminho).unwrap().contains("ativa"));
        // O temporário não fica sobrando ao lado do arquivo.
        assert!(!caminho.with_extension("json.tmp").exists());
        let _ = std::fs::remove_file(&caminho);
    }

    #[test]
    fn a_escolha_do_arquivo_e_a_escolha_da_ferramenta() {
        // A chave gravada é a mesma que o struct lê: um `{"ativa":true}` escrito
        // à mão na pasta de configuração tem de ligar a rede, e é isto que o
        // dono tem em mãos antes de existir tela para isso.
        assert_eq!(serde_json::to_string(&Rede { ativa: true }).unwrap(), r#"{"ativa":true}"#);
        assert!(serde_json::from_str::<Rede>("{}").unwrap().ativa);
        assert!(serde_json::from_str::<Rede>(r#"{"ativa":true}"#).unwrap().ativa);
        assert!(!serde_json::from_str::<Rede>(r#"{"ativa":false}"#).unwrap().ativa);
    }

    // -- o catálogo e o efeito ------------------------------------------------

    #[test]
    fn a_ferramenta_declara_o_efeito_de_rede_e_nao_aceita_endereco() {
        let ferramenta = ferramenta();
        assert_eq!(ferramenta.nome, FERRAMENTA);
        assert_eq!(ferramenta.efeito, crate::permissions::ToolEffect::Rede);
        let propriedades = ferramenta.esquema["properties"].as_object().unwrap();
        assert_eq!(
            propriedades.keys().cloned().collect::<Vec<_>>(),
            vec!["consultaRede".to_string(), "maximoResultados".to_string()]
        );
        // O ponto inteiro da política: não existe campo de endereço. O modelo
        // escolhe o que procurar, nunca onde bater.
        assert!(!propriedades.contains_key("url"));
        assert!(!propriedades.contains_key("endereco"));
        assert_eq!(ferramenta.esquema["additionalProperties"], false);
        assert_eq!(ferramenta.esquema["required"].as_array().unwrap(), &vec![json!("consultaRede")]);
        assert_eq!(ferramenta.esquema["properties"]["maximoResultados"]["maximum"], MAX_RESULTADOS);
    }

    #[test]
    fn a_lista_de_hosts_e_a_que_o_codigo_usa() {
        // O cartão mostra estes nomes; se a allowlist crescer e a lista do cartão
        // ficar velha, é aqui que aparece.
        assert_eq!(hosts_permitidos(), vec!["html.duckduckgo.com", "pt.wikipedia.org"]);
        assert!(FORNECEDORES.iter().all(|f| f.base.starts_with("https://")));
        for fornecedor in FORNECEDORES {
            let alvo = montar(fornecedor, "amazonas", 5).expect("o endpoint declarado é válido");
            assert_eq!(alvo.url.host_str().unwrap(), fornecedor.host);
        }
    }

    #[test]
    fn a_rede_explicitamente_desligada_recusa_a_ferramenta() {
        let desligada = Rede { ativa: false };
        let recusa = buscar_com(
            &mapa(json!({"consultaRede": "amazonas"})),
            &desligada,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(recusa, erro("Desligada", &[]));
        // Um argumento que falta não é a porta de entrada da rede: a recusa de
        // estar desligada vem antes da validação do pedido, senão um modelo sem
        // rede descobr hosts sondando argumentos.
        assert_eq!(
            buscar_com(&mapa(json!({})), &desligada).unwrap_err().to_string(),
            erro("Desligada", &[])
        );
    }

    /// As chaves que este módulo pede a `tr`. Escritas aqui como dados, não como
    /// chamada com a chave no fonte, de propósito: `idiomas.rs:307` cobra texto
    /// de todo literal do fonte, e as frases deste arquivo saem por `frase()` e
    /// `erro()`, que é a mesma saída que `campo()` e `ferramenta()` já usam para
    /// famílias compostas. Com o catálogo publicado, este caso é a guarda: se
    /// alguém renomear uma variante de `Motivo`, ou pedir uma chave que não
    /// entrou, ele diz qual — do lado do que `ai/cabecalho.rs:1067` já faz para
    /// as recusas do leitor de GGUF.
    const CHAVES: &[&str] = &[
        "rede.aviso",
        "rede.consulta",
        "rede.origem",
        "rede.foraDaMaquina",
        "rede.vazio",
        "rede.falha",
        "rede.cache",
        "rede.motivo.esquema",
        "rede.motivo.host",
        "rede.motivo.porta",
        "rede.motivo.caminho",
        "rede.motivo.usuario",
        "rede.motivo.endereco",
        "rede.motivo.pulo",
        "rede.motivo.corpo",
        "rede.motivo.prazo",
        "rede.motivo.semEndereco",
        "erros.redeDesligada",
        "erros.redeMotor",
        "erros.redeTodosFalharam",
        "erros.redeResposta",
        "erros.redeSemDestino",
        "erros.redeFalhou",
        "erros.redeArquivoQuebrado",
        "erros.redeGravar",
        "ferramentas.buscarNaWeb.titulo",
        "ferramentas.buscarNaWeb.descricao",
        "argumentos.consultaRede",
        "argumentos.consultaRedeDescricao",
        "argumentos.maximoResultados",
        "argumentos.maximoResultadosDescricao",
    ];

    #[test]
    fn toda_chave_de_rede_tem_texto_em_todo_idioma() {
        for chave in CHAVES {
            assert!(crate::idiomas::tem_texto(chave), "{chave} apareceria na tela como chave");
        }
    }

    /// O teto de corpo e o prazo de parede não são decoração: eles são o que
    /// falta para um host lento ou gordo segurar a chamada para sempre. Medido
    /// aqui, no relógio do teste, sem rede: a soma dos prazos por requisição é
    /// maior que o relógio da chamada inteira, então o que corta primeiro é o
    /// relógio — e o corte é `Recusada(Prazo)`/`Err`, não um `await` suspenso.
    #[test]
    fn os_prazos_declarados_sao_menores_que_a_soma_dos_pulos() {
        // O relógio de parede tem de cortar antes que os prazos por requisição se
        // somem até o infinito: sem isto, um host que silencia em cada pulo
        // seguraria a chamada por `PRAZO_PEDIDO * (MAX_PULOS + 1)`.
        let soma = PRAZO_PEDIDO * (MAX_PULOS as u32 + 1);
        assert!(PRAZO_GERAL < soma, "{PRAZO_GERAL:?} não corta {soma:?}");
        assert!(PRAZO_CONEXAO < PRAZO_PEDIDO);
    }

    /// O resultado que um fornecedor devolve, escrito à mão: os testes de ordem
    /// e de cache conferem a decisão, não o parsedor — que já tem os seus.
    fn achado(
        titulo: &str,
        url: &str,
        resumo: &str,
        fornecedor: &'static str,
    ) -> Resultado {
        Resultado {
            titulo: titulo.to_string(),
            url: url.to_string(),
            resumo: resumo.to_string(),
            host: if fornecedor == "wikipedia" { "pt.wikipedia.org" } else { "html.duckduckgo.com" },
            fornecedor,
        }
    }

    /// A página de resultados em windows-1252, congelada byte a byte: o `ã` é
    /// 0xE3, que em UTF-8 é um byte isolado inválido. Página assim existe aos
    /// milhares, e a etiqueta `charset=` é a única coisa que diz a verdade sobre
    /// ela. Fixture declarada como fixture de propósito: nenhum teste deste
    /// arquivo baixa corpo nenhum.
    const FIXTURE_LATIN1: &[u8] = b"<html><head><meta http-equiv=\"Content-Type\" \
        content=\"text/html; charset=iso-8859-1\"></head><body>\
        <a class=\"result__a\" href=\"https://exemplo.org/sp\">S\xe3o Paulo</a>\
        <a class=\"result__snippet\" href=\"https://exemplo.org/sp\">\
        A maior cidade do Brasil.</a></body></html>";

    /// A mesma página sem a etiqueta — o caso em que só resta a regra do padrão
    /// HTML5: UTF-8 estrito e, na falta dele, a página de códigos do Windows.
    const FIXTURE_SEM_ETIQUETA: &[u8] = b"<a class=\"result__a\" \
        href=\"https://exemplo.org/sp\">S\xe3o Paulo &amp; Cia</a>";

    /// UTF-8 de verdade sem etiqueta: a página que não precisa de adivinhação não
    /// pode ser estragada pela adivinhação.
    const FIXTURE_UTF8: &[u8] = b"<a class=\"result__a\" \
        href=\"https://exemplo.org/rj\">R\xc3\xado de Janeiro</a>";

    /// O que um resolvedor responde para um nome que não existe: nada. É a
    /// fixture do erro de DNS — `enderecos_usaveis` produz `SemEndereco` nesse
    /// caso, e chamá-lo aqui seria resolver nome de verdade numa suíte que não
    /// vai à rede.
    fn fixture_dns_morta() -> Vec<SocketAddr> {
        Vec::new()
    }

    /// Um lote congelado, na forma que o `Coletor` devolve.
    enum Lote {
        Lista(&'static str, Vec<Resultado>),
        Recusada(&'static str, Motivo),
        Falha(&'static str, String),
    }

    impl Lote {
        fn nome(&self) -> &'static str {
            match self {
                Lote::Lista(n, _) | Lote::Recusada(n, _) | Lote::Falha(n, _) => n,
            }
        }
    }

    /// O coletor do teste: devolve o que a fixture diz e conta quantas vezes foi
    /// chamado. É a porta que permite provar "a segunda consulta não foi à rede"
    /// contando chamadas, em vez de medir segundo — e sem sair da máquina.
    /// Guarda também a última parada que recebeu, para o teste poder conferir que
    /// é o `Arc` do turno, não um `None` trocado no meio do caminho.
    struct ColetorFalso {
        lotes: Vec<Lote>,
        chamadas: std::sync::atomic::AtomicUsize,
        parada_vista: std::sync::Mutex<Option<Parada>>,
        /// Os endereços que foram pedidos de verdade. É a única forma de provar
        /// que um texto nunca saiu: olhar a URL no instante da conexão, e não a
        /// string que entrou na função.
        urls: std::sync::Mutex<Vec<String>>,
    }

    impl ColetorFalso {
        fn novo(lotes: Vec<Lote>) -> Self {
            Self {
                lotes,
                chamadas: std::sync::atomic::AtomicUsize::new(0),
                parada_vista: std::sync::Mutex::new(None),
                urls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn vezes(&self) -> usize {
            self.chamadas.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn parada(&self) -> Option<Parada> {
            crate::state::trava_estado(&self.parada_vista).clone()
        }

        fn urls(&self) -> Vec<String> {
            crate::state::trava_estado(&self.urls).clone()
        }
    }

    impl Coletor for ColetorFalso {
        fn coletar(
            &self,
            alvos: &[Alvo],
            maximo: usize,
            parada: Option<Parada>,
        ) -> Result<Vec<(&'static str, Resposta)>> {
            self.chamadas.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            *crate::state::trava_estado(&self.parada_vista) = parada;
            let nomes: Vec<&str> = alvos.iter().map(|a| a.fornecedor.nome).collect();
            *crate::state::trava_estado(&self.urls) =
                alvos.iter().map(|a| a.url.to_string()).collect();
            Ok(self
                .lotes
                .iter()
                .filter(|lote| nomes.contains(&lote.nome()))
                .map(|lote| match lote {
                    Lote::Lista(nome, itens) => (
                        *nome,
                        Resposta::Lista(itens.iter().take(maximo).cloned().collect()),
                    ),
                    Lote::Recusada(nome, motivo) => (*nome, Resposta::Recusada(*motivo)),
                    Lote::Falha(nome, detalhe) => (*nome, Resposta::Falha(detalhe.clone())),
                })
                .collect())
        }
    }

    /// O cache do teste, na pilha: a mesma porta de quem executa, sem o lock do
    /// processo — a suíte roda em threads paralelas, e o motivo de `buscar_com`
    /// existir é exatamente este.
    struct PortaLocal(std::sync::Mutex<Cache>);

    impl PortaLocal {
        fn nova() -> Self {
            Self(std::sync::Mutex::new(Cache::default()))
        }

        fn guardadas(&self) -> usize {
            crate::state::trava_estado(&self.0).len()
        }
    }

    impl PortaCache for PortaLocal {
        fn procurar(&self, chave: &Chave, agora: Instant) -> Option<Entrada> {
            crate::state::trava_estado(&self.0).buscar(chave, agora)
        }

        fn guardar(
            &self,
            chave: Chave,
            resultados: Vec<Resultado>,
            falhas: Vec<(&'static str, String)>,
            agora: Instant,
        ) {
            crate::state::trava_estado(&self.0).gravar(chave, resultados, falhas, agora);
        }
    }

    fn ligada() -> Rede {
        Rede { ativa: true }
    }

    // -- o corpo: charset e a fixture que não veio da rede -------------------

    #[test]
    fn uma_pagina_em_latin1_chega_com_os_acentos_inteiros() {
        let texto = corpo_para_texto(FIXTURE_LATIN1);
        assert!(texto.contains("São Paulo"), "o acento virou caractere de substituição: {texto}");
        assert!(!texto.contains('\u{FFFD}'), "sobrou byte trocado no texto");
        // E o parsedor vê o título certo, não o mojibake: é isto que o modelo cita.
        let achados = ler_html(&texto, MAX_RESULTADOS);
        assert_eq!(achados.len(), 1);
        assert_eq!(achados[0].titulo, "São Paulo");
        assert_eq!(achados[0].resumo, "A maior cidade do Brasil.");
    }

    #[test]
    fn sem_etiqueta_a_pagina_de_codigo_do_windows_nao_perde_letra() {
        let achados = ler_html(&corpo_para_texto(FIXTURE_SEM_ETIQUETA), MAX_RESULTADOS);
        assert_eq!(achados.len(), 1);
        assert_eq!(achados[0].titulo, "São Paulo & Cia");
    }

    #[test]
    fn sem_etiqueta_um_utf8_valido_continua_utf8() {
        let corpo = corpo_para_texto(FIXTURE_UTF8);
        // Reinterpretada como a página do Windows, a mesma sequência viria
        // "RÃ­o": o acento dobrado é a prova de que a adivinhação não passou por
        // cima de um UTF-8 que já era válido.
        assert!(!corpo.contains('Ã'), "o UTF-8 foi lido como latin-1: {corpo}");
        let achados = ler_html(&corpo, MAX_RESULTADOS);
        assert_eq!(achados.len(), 1);
        assert_eq!(achados[0].titulo, "Río de Janeiro", "{}", achados[0].titulo);
        assert!(!corpo.contains('\u{FFFD}'), "sobrou byte trocado no texto");
    }

    #[test]
    fn a_etiqueta_de_codificacao_e_lida_onde_o_servidor_a_escreve() {
        assert_eq!(rotulo_charset(FIXTURE_LATIN1).as_deref(), Some("iso-8859-1"));
        assert_eq!(rotulo_charset(b"<meta charset=\"UTF-8\">").as_deref(), Some("utf-8"));
        assert_eq!(rotulo_charset(b"<html><body>nada declarada"), None);
        // A etiqueta depois da janela não é etiqueta: o que não foi lido não é
        // usado para reinterpretar byte alheio.
        let longe = format!("{}<meta charset=\"iso-8859-1\">", "x".repeat(JANELA_CHARSET));
        assert_eq!(rotulo_charset(longe.as_bytes()), None);
    }

    #[test]
    fn um_nome_que_nao_resolve_devolve_a_recusa_com_nome() {
        // FIXTURE do DNS morto: lista vazia, o defeito conferido sem resolver
        // nada — `enderecos_usaveis` é quem chamaria o sistema.
        assert_eq!(escolher_enderecos(fixture_dns_morta()).unwrap_err(), Motivo::SemEndereco);
        assert_eq!(Motivo::SemEndereco.nome(), "semEndereco");
        assert_eq!(Motivo::SemEndereco.texto(), frase("motivo.semEndereco", &[]));
        assert!(Motivo::SemEndereco.escrito().contains("semEndereco"));
    }

    // -- a ordem e o dedup ---------------------------------------------------

    #[test]
    fn a_ordem_de_chegada_nao_e_a_ordem_apresentada() {
        // O buscador chega primeiro com uma página que não cobre a consulta; a
        // Wikipédia chega depois com o artigo que a cobre inteira. Por chegada e
        // serial, o cartão mostrava a primeira — que é o defeito desta roda.
        let lotes = vec![
            (
                "duckduckgo",
                vec![achado(
                    "Loja de colchões",
                    "https://colchoes.example/",
                    "Vendemos colchões.",
                    "duckduckgo",
                )],
            ),
            (
                "wikipedia",
                vec![achado(
                    "Amazonas",
                    "https://pt.wikipedia.org/wiki/Amazonas",
                    "Estado do norte do Brasil, às margens do rio Amazonas.",
                    "wikipedia",
                )],
            ),
        ];
        let saída = escolher_resultados(lotes, "rio amazonas brasil", MAX_RESULTADOS);
        assert_eq!(saída.len(), 2);
        assert_eq!(saída[0].fornecedor, "wikipedia", "a chegada ainda manda: {saída:?}");
    }

    #[test]
    fn a_url_repetida_sai_uma_vez_e_ganha_o_resumo_que_faltava() {
        let lotes = vec![
            (
                "duckduckgo",
                vec![achado(
                    "Amazonas",
                    "https://pt.wikipedia.org/wiki/Amazonas?utm_source=ddg#historia",
                    "",
                    "duckduckgo",
                )],
            ),
            (
                "wikipedia",
                vec![achado(
                    "Amazonas",
                    "https://pt.wikipedia.org/wiki/Amazonas/",
                    "Estado do norte do Brasil.",
                    "wikipedia",
                )],
            ),
        ];
        let saída = escolher_resultados(lotes, "amazonas brasil", MAX_RESULTADOS);
        assert_eq!(saída.len(), 1, "a mesma página ocupou duas vagas: {saída:?}");
        assert_eq!(saída[0].resumo, "Estado do norte do Brasil.", "jogou-se o resumo fora");
    }

    #[test]
    fn a_wikipedia_entra_na_lista_quando_o_duckduckgo_enche_o_teto() {
        let ddg: Vec<Resultado> = (1..=MAX_RESULTADOS)
            .map(|n| {
                achado(
                    &format!("Página {n}"),
                    &format!("https://exemplo{n}.org/a"),
                    "Trecho que não cita a consulta.",
                    "duckduckgo",
                )
            })
            .collect();
        let wiki = vec![achado(
            "Rio Negro",
            "https://pt.wikipedia.org/wiki/Rio_Negro",
            "Afluente do rio Amazonas.",
            "wikipedia",
        )];
        let saída = escolher_resultados(
            vec![("duckduckgo", ddg), ("wikipedia", wiki)],
            "rio amazonas",
            MAX_RESULTADOS,
        );
        assert_eq!(saída.len(), MAX_RESULTADOS, "o teto de um encurtou a lista: {saída:?}");
        assert_eq!(saída[0].fornecedor, "wikipedia");
        assert_eq!(
            saída.iter().filter(|r| r.fornecedor == "wikipedia").count(),
            1,
            "a cota não dividiu nada: {saída:?}"
        );
        assert_eq!(saída.iter().filter(|r| r.fornecedor == "duckduckgo").count(), 4);
    }

    #[test]
    fn um_fornecedor_sozinho_ocupa_a_lista_toda() {
        let ddg: Vec<Resultado> = (1..=MAX_RESULTADOS)
            .map(|n| achado(&format!("Página {n}"), &format!("https://exemplo{n}.org/"), "", "duckduckgo"))
            .collect();
        let saída = escolher_resultados(vec![("duckduckgo", ddg)], "pagina", MAX_RESULTADOS);
        assert_eq!(saída.len(), MAX_RESULTADOS, "cota sem concorrente tirou resultado");
        assert!(saída.iter().all(|r| r.fornecedor == "duckduckgo"));
        // Empatando os pontos, a ordem do documento do fornecedor fica.
        assert_eq!(saída[0].titulo, "Página 1");
    }

    #[test]
    fn o_criterio_de_ordem_e_a_cobertura_da_consulta() {
        let no_titulo = achado("Amazonas (estado)", "https://pt.wikipedia.org/wiki/Amazonas", "Estado do Brasil.", "wikipedia");
        let no_resumo = achado("Brasil estados", "https://exemplo.org/lista", "O Amazonas é um estado.", "duckduckgo");
        let sem_nada = achado("Página sem nada", "https://exemplo.org/nada", "", "duckduckgo");
        // Os pesos estão ditos em `pontuacao`: título vale 4, resumo 2, resumo
        // presente vale 1. O censo aqui é o que impede o peso de mudar sozinho.
        assert_eq!(pontuacao(&no_titulo, "amazonas"), 5);
        assert_eq!(pontuacao(&no_resumo, "amazonas"), 3);
        assert_eq!(pontuacao(&sem_nada, "amazonas"), 0);
        assert!(pontuacao(&no_titulo, "amazonas") > pontuacao(&no_resumo, "amazonas"));
        // Uma consulta sem palavra comparável não inventa preferência: só o
        // resumo presente diferencia, e o desempate volta para a ordem do lote.
        assert_eq!(pontuacao(&no_titulo, "a de"), 1);
        assert_eq!(pontuacao(&sem_nada, "a de"), 0);
        assert_eq!(termos("a de o"), Vec::<String>::new());
        assert_eq!(termos("Rio de Janeiro"), vec!["rio".to_string(), "janeiro".to_string()]);
    }

    #[test]
    fn a_chave_de_url_ignora_o_que_nao_muda_a_pagina() {
        let canônica = chave_de_url("https://pt.wikipedia.org/wiki/Amazonas");
        assert_eq!(chave_de_url("https://PT.wikipedia.org:443/wiki/Amazonas/"), canônica);
        assert_eq!(chave_de_url("https://pt.wikipedia.org/wiki/Amazonas?utm_source=ddg&p=2"), format!("{canônica}?p=2"));
        assert_eq!(chave_de_url("https://pt.wikipedia.org/wiki/Amazonas#historia"), canônica);
        assert_eq!(chave_de_url("https://pt.wikipedia.org/wiki/Amazonas?fbclid=1"), canônica);
        assert_ne!(chave_de_url("https://pt.wikipedia.org/wiki/Amazonas"), chave_de_url("https://pt.wikipedia.org/wiki/Acre"));
        // O que não é URL não some: vira ela mesma, minúscula e aparada.
        assert_eq!(chave_de_url("  https //não é url  "), "https //não é url");
    }

    // -- a concorrência: os prazos declarados --------------------------------

    #[test]
    fn as_fontes_rodam_juntas_e_cada_uma_tem_o_prazo_dele() {
        // Serial, a soma dos prazos por fonte passava do relógio da chamada: com
        // dois fornecedores eram 24s de pedido dentro de 15s de parede — a fonte
        // mais devagar não chegava a responder e a tela lia "nenhum resultado".
        let soma_serial = PRAZO_FONTE * FORNECEDORES.len() as u32;
        assert!(soma_serial > PRAZO_GERAL, "{soma_serial:?} não passa de {PRAZO_GERAL:?}: nada a provar");
        // Em paralelo é o contrário: quem corta é o prazo da fonte, e a chamada
        // inteira sobra com folga para o dedup, o ranking e o cartão.
        assert!(PRAZO_FONTE < PRAZO_GERAL, "uma fonte podia segurar a chamada toda");
        assert!(PRAZO_CONEXAO < PRAZO_FONTE);
        // O teto de simultaneidade cobre a lista hoje e aperta quando ela crescer.
        assert!(TETO_SIMULTANEOS >= FORNECEDORES.len(), "o teto deixaria um fornecedor de fora");
        assert!(TETO_SIMULTANEOS <= FORNECEDORES.len() + 2, "teto folgado demais é flood, não teto");
    }

    #[test]
    fn uma_fonte_sem_endereco_nao_apaga_a_outra() {
        let coletor = ColetorFalso::novo(vec![
            Lote::Recusada("duckduckgo", Motivo::SemEndereco),
            Lote::Lista(
                "wikipedia",
                vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado do norte.", "wikipedia")],
            ),
        ]);
        let resposta = buscar_na(
            &mapa(json!({"consultaRede": "amazonas estado"})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("uma fonte respondeu, a busca não morreu");
        assert!(resposta.texto.contains("Amazonas"), "{}", resposta.texto);
        assert!(
            resposta.texto.contains(&frase("falha", &[("fornecedor", "duckduckgo")])),
            "o cartão não disse qual fonte falhou: {}",
            resposta.texto
        );
        assert!(
            resposta.texto.contains(&Motivo::SemEndereco.escrito()),
            "o cartão não disse o motivo: {}",
            resposta.texto
        );
    }

    /// A consulta é o único texto do pedido que atravessa a porta de saída, e ela
    /// é rubricada antes de virar URL. Uma chave colada na busca por engano não é
    /// uma chave pesquisada: é uma chave publicada em três fornecedores de uma
    /// vez, e não há volta depois do primeiro byte. A prova é no endereço que
    /// chegou ao coletor, não na string que entrou na função.
    #[test]
    fn uma_chave_na_consulta_nao_chega_a_url_de_nenhum_fornecedor() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let coletor = ColetorFalso::novo(vec![Lote::Lista(
            "wikipedia",
            vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado.", "wikipedia")],
        )]);
        let resposta = buscar_na(
            &mapa(json!({"consultaRede": format!("o que é {chave}")})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("a busca rodou");
        let vistos = coletor.urls();
        assert!(!vistos.is_empty(), "nenhum endereço chegou ao coletor");
        for url in &vistos {
            assert!(!url.contains(chave), "a chave saiu na URL: {url}");
            assert!(!url.contains("Ab3dEfGh"), "metade da chave saiu: {url}");
            assert!(url.contains("redigido"), "a URL não conta o que cortou: {url}");
        }
        assert!(!resposta.texto.contains(chave), "{}", resposta.texto);
    }

    /// A busca comum não é tocada pela rubrica: se o preço de proteger a porta de
    /// saída fosse deformar toda consulta, a proteção não valeria o estrago.
    #[test]
    fn uma_consulta_normal_chega_inteira_na_url() {
        let coletor = ColetorFalso::novo(vec![Lote::Lista(
            "wikipedia",
            vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado.", "wikipedia")],
        )]);
        buscar_na(
            &mapa(json!({"consultaRede": "amazonas estado brasil"})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("a busca rodou");
        let vistos = coletor.urls();
        assert!(!vistos.is_empty());
        assert!(
            vistos.iter().any(|u| u.contains("amazonas")),
            "a consulta sumiu das URLs: {vistos:?}"
        );
        assert!(vistos.iter().all(|u| !u.contains("redigido")), "{vistos:?}");
    }

    #[test]
    fn uma_fonte_sem_prazo_nao_segura_as_outras() {
        let coletor = ColetorFalso::novo(vec![
            Lote::Recusada("duckduckgo", Motivo::Prazo),
            Lote::Lista(
                "wikipedia",
                vec![achado("Rio Negro", "https://pt.wikipedia.org/wiki/Rio_Negro", "Afluente.", "wikipedia")],
            ),
        ]);
        let resposta = buscar_na(
            &mapa(json!({"consultaRede": "rio negro"})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("a fonte que voltou é a busca que vale");
        assert!(resposta.texto.contains("Rio Negro"));
        assert!(resposta.texto.contains(&Motivo::Prazo.texto()), "{}", resposta.texto);
    }

    #[test]
    fn uma_fonte_que_quebra_por_dentro_nao_inventa_resultado() {
        // O ramo `Resposta::Falha`: o transporte morreu no meio do corpo, sem
        // recusa de política nenhuma. O texto da própria falha é o que o cartão
        // mostra — é o ramo que a máquina pega quando o `reqwest` estoura, e o
        // motivo dele não é um `Motivo` nosso.
        let coletor = ColetorFalso::novo(vec![
            Lote::Falha("duckduckgo", "a conexão caiu no meio do corpo".to_string()),
            Lote::Lista(
                "wikipedia",
                vec![achado("Igapó", "https://pt.wikipedia.org/wiki/Igapo", "Curso de água.", "wikipedia")],
            ),
        ]);
        let resposta = buscar_na(
            &mapa(json!({"consultaRede": "igapo"})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("a outra fonte respondeu");
        assert!(resposta.texto.contains("Igapó"), "{}", resposta.texto);
        assert!(
            resposta.texto.contains("a conexão caiu no meio do corpo"),
            "o cartão escondeu o texto da fonte: {}",
            resposta.texto
        );
        assert!(!resposta.texto.contains(&frase("vazio", &[])), "houve resultado e o cartão diz vazio");
    }

    // -- o cache -------------------------------------------------------------

    #[test]
    fn a_segunda_consulta_igual_nao_toca_na_rede() {
        let coletor = ColetorFalso::novo(vec![Lote::Lista(
            "wikipedia",
            vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado do norte.", "wikipedia")],
        )]);
        let porta = PortaLocal::nova();
        let argumentos = mapa(json!({"consultaRede": "amazonas estado"}));
        let primeira =
            buscar_na(&argumentos, &ligada(), &coletor, &porta, None).expect("a primeira foi à rede");
        let segunda =
            buscar_na(&argumentos, &ligada(), &coletor, &porta, None).expect("a segunda veio do cache");
        // A prova pedida: contagem de chamadas do coletor, não cronômetro.
        assert_eq!(coletor.vezes(), 1, "a consulta repetida refez o pedido de rede");
        assert_eq!(porta.guardadas(), 1, "uma consulta, uma entrada");
        let Vista::Sistema { linhas: primeira_linhas, .. } = &primeira.vista else {
            panic!("cartão de sistema");
        };
        let Vista::Sistema { linhas: segunda_linhas, .. } = &segunda.vista else {
            panic!("cartão de sistema");
        };
        assert_eq!(primeira_linhas.len() + 1, segunda_linhas.len(), "a linha do cache sumiu");
        assert!(segunda.texto.contains(&frase("cache", &[])), "{}", segunda.texto);
        assert!(!primeira.texto.contains(&frase("cache", &[])), "a primeira mentiu sobre a idade");
        // Os resultados em si são os mesmos: o cache não reescreve a resposta.
        assert!(segunda.texto.contains("Amazonas"));
        assert_eq!(
            primeira_linhas[1..].first().map(|p| p.valor.clone()),
            Some(segunda_linhas[2].valor.clone()),
            "a consulta repetida não é a mesma consulta"
        );
    }

    #[test]
    fn a_chave_do_cache_e_consulta_mais_teto() {
        let coletor = ColetorFalso::novo(vec![Lote::Lista(
            "wikipedia",
            vec![
                achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado.", "wikipedia"),
                achado("Rio Negro", "https://pt.wikipedia.org/wiki/Rio_Negro", "Afluente.", "wikipedia"),
            ],
        )]);
        let porta = PortaLocal::nova();
        let mesma = |maximo: u32| mapa(json!({"consultaRede": "amazonas", "maximoResultados": maximo}));
        let _ = buscar_na(&mesma(2), &ligada(), &coletor, &porta, None).expect("pedi 2");
        let _ = buscar_na(&mesma(1), &ligada(), &coletor, &porta, None).expect("pedi 1 da mesma consulta");
        // `maximoResultados` muda a resposta, então muda a chave: uma chave
        // implícita na consulta devolveria a lista curta para quem pediu mais.
        assert_eq!(coletor.vezes(), 2, "a cota foi ignorada na chave");
        let _ = buscar_na(&mesma(1), &ligada(), &coletor, &porta, None).expect("repeti 1");
        assert_eq!(coletor.vezes(), 2, "repetição exata voltou à rede");
        assert_eq!(porta.guardadas(), 2);
    }

    #[test]
    fn uma_consulta_guardada_expira_e_a_velha_sai_do_mapa() {
        let mut cache = Cache::default();
        let chave = Chave { consulta: "amazonas".to_string(), maximo: MAX_RESULTADOS };
        let agora = Instant::now();
        cache.gravar(chave.clone(), vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado.", "wikipedia")], vec![], agora);
        assert!(cache.buscar(&chave, agora).is_some(), "gravei e o cache não lê");
        assert!(cache.buscar(&chave, agora + VALIDADE_CACHE - Duration::from_secs(1)).is_some());
        assert!(cache.buscar(&chave, agora + VALIDADE_CACHE + Duration::from_secs(1)).is_none());
        // Expirada não fica parada contando contra o teto.
        assert_eq!(cache.len(), 0, "a entrada vencida continuou no mapa");
    }

    #[test]
    fn o_cache_para_no_teto_de_entradas() {
        let mut cache = Cache::default();
        let agora = Instant::now();
        for n in 0..TETO_DO_CACHE + 8 {
            cache.gravar(
                Chave { consulta: format!("consulta-{n}"), maximo: MAX_RESULTADOS },
                vec![],
                vec![],
                agora,
            );
        }
        assert_eq!(cache.len(), TETO_DO_CACHE, "o teto de consultas não segurou nada");
        let mais_velha = Chave { consulta: "consulta-0".to_string(), maximo: MAX_RESULTADOS };
        let mais_nova =
            Chave { consulta: format!("consulta-{}", TETO_DO_CACHE + 7), maximo: MAX_RESULTADOS };
        assert!(cache.buscar(&mais_velha, agora).is_none(), "não foi a mais velha que saiu");
        assert!(cache.buscar(&mais_nova, agora).is_some(), "saiu quem chegou por último");
    }

    #[test]
    fn todas_as_fontes_falhando_recusa_e_nao_guarda_nada() {
        let coletor = ColetorFalso::novo(vec![
            Lote::Recusada("duckduckgo", Motivo::Prazo),
            Lote::Recusada("wikipedia", Motivo::SemEndereco),
        ]);
        let porta = PortaLocal::nova();
        let recusa = buscar_na(
            &mapa(json!({"consultaRede": "nada"})),
            &ligada(),
            &coletor,
            &porta,
            None,
        )
        .expect_err("nenhuma fonte respondeu, a chamada tem de falhar");
        let texto = recusa.to_string();
        // A recusa diz qual fonte caiu por quê: "nada respondeu" sem o motivo não
        // se conserta. Os nomes chegam na ordem dos fornecedores, não na de
        // chegada, porque `falhas` é montado pelo laço de `FORNECEDORES`.
        let motivos = format!(
            "duckduckgo: {} · wikipedia: {}",
            Motivo::Prazo.escrito(),
            Motivo::SemEndereco.escrito()
        );
        assert_eq!(texto, erro("TodosFalharam", &[("detalhe", &motivos)]));
        assert!(texto.contains(&Motivo::Prazo.texto()), "{texto}");
        assert!(texto.contains(&Motivo::SemEndereco.texto()), "{texto}");
        // O motivo de uma falha não é um resultado: guardar isso no cache seria
        // a rede caída continuando caída depois de voltar.
        assert_eq!(porta.guardadas(), 0, "a recusa inteira entrou no cache");
    }

    #[test]
    fn a_resposta_vazia_fica_guardada() {
        // "Nenhum resultado chegou" é resposta, e repeti-la é o que o cache
        // existe para não repetir na rede.
        let coletor = ColetorFalso::novo(vec![]);
        let porta = PortaLocal::nova();
        let argumentos = mapa(json!({"consultaRede": "xyzzy nada a ver"}));
        let primeira =
            buscar_na(&argumentos, &ligada(), &coletor, &porta, None).expect("resposta vazia");
        let segunda = buscar_na(&argumentos, &ligada(), &coletor, &porta, None).expect("repetiu");
        assert_eq!(coletor.vezes(), 1, "a lista vazia foi re-perguntada");
        assert_eq!(porta.guardadas(), 1);
        assert!(primeira.texto.contains(&frase("vazio", &[])), "{}", primeira.texto);
        assert!(segunda.texto.contains(&frase("vazio", &[])));
    }

    #[test]
    fn mudar_a_escolha_esquece_o_que_o_cache_guardava() {
        // A chave é única por processo porque a suíte roda em paralelo: este caso
        // escreve no cache global e confere a invalidação no ponto de escrita.
        let chave =
            Chave { consulta: format!("unica-{}", std::process::id()), maximo: MAX_RESULTADOS };
        let agora = Instant::now();
        trava_escrita(cache_global()).gravar(chave.clone(), vec![], vec![], agora);
        assert!(trava_escrita(cache_global()).buscar(&chave, agora).is_some(), "o teste não escreveu no cache global");
        let caminho = std::env::temp_dir().join(format!(
            "aether-rede-invalida-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&caminho);
        definir(&caminho, false).expect("gravei a escolha desligada");
        assert!(
            trava_escrita(cache_global()).buscar(&chave, agora).is_none(),
            "escrever a escolha deixou consultas guardadas"
        );
        assert_eq!(consultas_guardadas(), 0, "sobrou entrada depois do corte");
        let _ = std::fs::remove_file(&caminho);
    }

    // -- a busca inteira, sem rede -------------------------------------------

    #[test]
    fn a_busca_deduplica_e_ranqueia_em_vez_de_juntar_lotes() {
        let coletor = ColetorFalso::novo(vec![
            Lote::Lista(
                "duckduckgo",
                vec![
                    achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "", "duckduckgo"),
                    achado("Loja", "https://loja.example/", "Colchões.", "duckduckgo"),
                ],
            ),
            Lote::Lista(
                "wikipedia",
                vec![
                    achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado do Brasil, com o rio Amazonas.", "wikipedia"),
                    achado("Rio Negro", "https://pt.wikipedia.org/wiki/Rio_Negro", "Afluente do rio Amazonas.", "wikipedia"),
                ],
            ),
        ]);
        let resposta = buscar_na(
            &mapa(json!({"consultaRede": "amazonas rio brasil", "maximoResultados": 4})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            None,
        )
        .expect("buscou");
        let texto = resposta.texto;
        assert_eq!(
            texto.matches("pt.wikipedia.org/wiki/Amazonas").count(),
            1,
            "a URL repetida chegou duas vezes ao modelo: {texto}"
        );
        assert!(
            texto.find("Rio Negro").expect("sem Rio Negro") < texto.find("Loja").unwrap_or(usize::MAX),
            "o item sem relação com a consulta passou na frente: {texto}"
        );
        let Vista::Sistema { linhas, .. } = &resposta.vista else {
            panic!("cartão de sistema");
        };
        // origem + consulta + os três itens que sobraram do dedup, e nada da
        // linha de cache porque esta chamada foi à rede.
        assert_eq!(linhas.len(), 1 + 1 + 3, "{linhas:?}");
        assert_eq!(linhas[1].rotulo, frase("consulta", &[]));
    }

    // -- a parada do turno ---------------------------------------------------

    /// A parada que acende sozinha depois de um pedaço do relógio, contando as
    /// próprias leituras. Os dois números juntos separam as duas metades do
    /// defeito: cortada antes do fim da viagem é a primeira; lida mais de uma vez
    /// é a prova de que o relógio continuou perguntando durante a espera, o que
    /// uma checagem única na entrada jamais faria.
    fn acende_depois(
        atraso: Duration,
    ) -> (Parada, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let lidos = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let inicio = Instant::now();
        let contando = std::sync::Arc::clone(&lidos);
        let parada: Parada = std::sync::Arc::new(move || {
            contando.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            inicio.elapsed() >= atraso
        });
        (parada, lidos)
    }

    fn leu_a_parada(lidos: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> usize {
        lidos.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[tokio::test]
    async fn a_parada_acendida_no_meio_da_viagem_corta_a_viagem() {
        let (parada, lidos) = acende_depois(Duration::from_millis(120));
        let inicio = Instant::now();
        // Sessenta segundos de sono: o que devolve em menos de cinco não foi a
        // viagem ter chegado, foi a parada ter vencido a corrida.
        let erro = correndo_com_parada(Some(parada), tokio::time::sleep(Duration::from_secs(60)))
            .await
            .expect_err("a parada acendeu no meio");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(inicio.elapsed() < Duration::from_secs(5), "{:?}", inicio.elapsed());
        assert!(leu_a_parada(&lidos) >= 2, "a espera consultou a parada uma vez só, na entrada");
    }

    #[tokio::test]
    async fn uma_parada_ja_acendida_nao_deixa_a_viagem_comecar() {
        // A viagem marca o próprio primeiro `poll`. Com a parada já ligada ela não
        // pode ser polida nenhuma vez: na busca de verdade é naquele poll que o
        // `reqwest` abriria o soquete — derrubar depois de aberto ainda é um
        // pedido que saiu da máquina depois do Parar.
        let polida = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marcando = std::sync::Arc::clone(&polida);
        let parada: Parada = std::sync::Arc::new(|| true);
        let erro = correndo_com_parada(Some(parada), async move {
            marcando.store(true, std::sync::atomic::Ordering::Relaxed);
            "chegou"
        })
        .await
        .expect_err("a parada estava ligada");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(
            !polida.load(std::sync::atomic::Ordering::Relaxed),
            "a viagem foi polida: é no primeiro poll que ela fala com o mundo"
        );
    }

    #[tokio::test]
    async fn a_parada_baixa_deixa_a_viagem_chegar() {
        let lidos = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let contando = std::sync::Arc::clone(&lidos);
        let parada: Parada =
            std::sync::Arc::new(move || {
                contando.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            });
        let feito = correndo_com_parada(Some(parada), async { "chegou" })
            .await
            .expect("a parada estava baixa");
        assert_eq!(feito, "chegou");
        assert!(leu_a_parada(&lidos) >= 1, "a parada nem foi olhada");
    }

    #[tokio::test]
    async fn sem_parada_a_viagem_nao_e_disputada() {
        // A outra metade do contrato: quem chama sem `Parar` possível (o teste de
        // catálogo, a chamada vinda do servidor publicado) não pode perder a
        // viagem por causa de uma corrida que ninguém pediu.
        let feito = correndo_com_parada(None, async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            7u8
        })
        .await
        .expect("sem parada não há o que cancelar");
        assert_eq!(feito, 7);
    }

    #[test]
    fn a_parada_do_turno_chega_ato_o_coletor() {
        let coletor = ColetorFalso::novo(vec![Lote::Lista(
            "wikipedia",
            vec![achado("Amazonas", "https://pt.wikipedia.org/wiki/Amazonas", "Estado do norte.", "wikipedia")],
        )]);
        let parada: Parada = std::sync::Arc::new(|| false);
        buscar_na(
            &mapa(json!({"consultaRede": "amazonas estado parada"})),
            &ligada(),
            &coletor,
            &PortaLocal::nova(),
            Some(std::sync::Arc::clone(&parada)),
        )
        .expect("buscou");
        let vista = coletor.parada().expect("o coletor recebeu a parada vazia");
        assert!(
            std::sync::Arc::ptr_eq(&parada, &vista),
            "a busca perdeu a parada do turno no caminho até o coletor"
        );
    }

    #[test]
    fn a_parada_acendida_depois_da_entrada_corta_antes_do_soquete() {
        // Pelo coletor de verdade, com a rede ligada escrita à mão e uma consulta
        // que ninguém pediu antes. A parada acende na segunda leitura: a primeira
        // é a conferência da entrada, a segunda é o `poll` do ramo de baixo do
        // `ColetorReal` — cair aqui é o que prova que a parada chega até ele, e
        // não só até a recusa rápida de `buscar_na`. O coletor falso não poderia
        // provar isto porque não espera nada.
        let lidos = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let contando = std::sync::Arc::clone(&lidos);
        let parada: Parada = std::sync::Arc::new(move || {
            contando.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 1
        });
        let inicio = Instant::now();
        let erro = buscar_com_parada(
            &mapa(json!({"consultaRede": "xyzzy parada ja ligada nunca pedida"})),
            &ligada(),
            Some(parada),
        )
        .expect_err("a parada acendeu durante a viagem")
        .to_string();
        assert_eq!(erro, tr("erros.pedidoCancelado", &[]));
        assert_eq!(leu_a_parada(&lidos), 2, "a viagem foi polida antes do corte");
        assert!(inicio.elapsed() < Duration::from_secs(3), "{:?}", inicio.elapsed());
    }

    fn mapa(valor: Value) -> Map<String, Value> {
        valor.as_object().unwrap().clone()
    }
}
