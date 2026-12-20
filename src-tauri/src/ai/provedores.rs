//! Onde a inferência acontece: na placa desta máquina, ou numa que o dono apontar.
//!
//! A casa sempre foi uma só — os pesos baixados, o tokenizer do arquivo, a régua
//! que o `encaixe` mede. Este arquivo abre a segunda porta sem fechar a primeira:
//! enquanto `ativo` for `local`, nada aqui é lido por um turno. Quando for um
//! provedor, o turno obedece três números vindos do cadastro — a janela, o
//! template e o custo — e é por isto que a validação é dura: uma janela chutada
//! aqui embaixo é a régua de compactação mentindo lá em cima, e o defeito aparece
//! como resposta truncada, não como erro.
//!
//! A chave mora no mesmo cofre das senhas de banco (DPAPI do usuário logado) e
//! nunca atravessa o IPC: a tela recebe `tem_chave`, como recebe `tem_senha`.

use crate::idiomas::tr;
use super::engine::{Emission, Generation, Gerador, Prompt, SamplingParams, StopReason};
use super::api_chat;
use super::compactacao;
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// O nome do arquivo na pasta de configuração. Um arquivo, uma lista: dois
/// arquivos seriam duas verdades sobre quem responde ao pedido.
pub const ARQUIVO: &str = "provedores.json";
/// Cadastro separado da visão: não participa da seleção do modelo de conversa.
pub const ARQUIVO_VISAO: &str = "visao.json";

/// A escolha de sempre. Não é um provedor da lista: é a placa, e ela não se
/// apaga — por isto `ativo` começa aqui e o painel mostra a linha antes das outras.
pub const LOCAL: &str = "local";
/// A outra sentinela de `ativo`: responder pelo `opencode`. Não é uma linha do
/// cadastro — é a volta pela porta que o aplicativo publica: o agente de lá pergunta
/// à ponte, e a ponte responde com os pesos desta máquina.
pub const OPENCODE: &str = "opencode";
/// Cadastro dedicado da visão opcional; não altera o provedor de conversa.
pub const VISION_ID: &str = "aether-vision";

/// O menor contexto que vale a pena declarar. Abaixo disto o prompt fixo
/// (identidade + catálogo de ferramentas) já não cabe, e o turno morreria no
/// `janelaSemLugar` antes de ler a primeira linha da conversa.
pub const CONTEXTO_MINIMO: usize = 2_048;

/// O maior contexto que se aceita escrever. Não é um teto de mercado: é a
/// guarda de um zero a mais. Uma janela de um milhão e meio de tokens não é
/// apertada demais — é falsa, e o cliente dela é quem leva o 400.
pub const CONTEXTO_MAXIMO: usize = 4_194_304;

/// Como o prompt é montado antes de sair pela porta.
///
/// `Chatml` é o que o laço já fala: o marcador de turno que fecha a resposta
/// (`session::TURN_MARKER`) e a gramática de chamada que o `chat.rs` parseia são
/// os mesmos, então um provedor remoto que entende ChatML recebe exatamente o
/// texto que a régua mediu. `Jinja` é o texto colado pelo dono, compilado na
/// primeira tentativa e recusado com o erro do compilador se não for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum Template {
    /// O que o laço já fala, e o padrão de um cadastro novo.
    #[default]
    Chatml,
    Jinja { fonte: String },
}

impl Template {
    /// A palavra que a tela mostra. Máquina, não frase: o rótulo sai do idioma.
    pub fn em_palavra(&self) -> &'static str {
        match self {
            Template::Chatml => "chatml",
            Template::Jinja { .. } => "jinja",
        }
    }
}

/// Um provedor remoto apontado pelo dono da máquina.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provedor {
    /// Identidade curta e única no arquivo: é o que o `ativo` cita e o que a tela
    /// apaga. Um nome repetido não poderia escolher um dos dois.
    pub id: String,
    pub nome: String,
    /// `http://127.0.0.1:8080` ou `https://api.exemplo.com/v1`. A validação não
    /// aceita credencial embutida: a chave tem um cofre, e um `user:pass@` na URL
    /// é uma chave dormindo num arquivo em claro.
    pub base: String,
    /// O nome que o servidor lê no corpo do pedido. Vazio é recusa.
    pub modelo: String,
    /// Tokens que cabem, ditos por quem escolheu o serviço. É o número que a
    /// régua do turno obedece, e por isto ele é obrigatório: sem janela não há
    /// como saber quando dobrar a conversa.
    pub contexto: usize,
    #[serde(default)]
    pub template: Template,
    /// A forma de conversar com o serviço. Cadastros antigos não têm o campo e
    /// leem `Auto`, que é o comportamento de antes.
    #[serde(default)]
    pub formato: Formato,
    /// A cifra DPAPI. O texto claro só existe em `chave_clara`, por um instante,
    /// na mão de quem vai abrir o pedido — nunca no JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chave_cifrada: Option<String>,
    /// A chave dita agora, se a pessoa digitou uma. `skip`: o que sai para a
    /// tela é `tem_chave`, e o que entra é o parâmetro separado do comando.
    #[serde(default, skip)]
    pub chave_clara: Option<String>,
}

/// A forma do pedido que o serviço entende.
///
/// `Completions` é o prompt cru (`/completion` do llama.cpp, `/completions` da
/// OpenAI): o texto vai renderizado pelo template da casa. `Chat` é o
/// `/chat/completions` que quase todo serviço de nuvem fala (OpenAI, Gemini,
/// Groq, OpenRouter, DeepSeek, Mistral, LM Studio, Ollama), e `Anthropic` é o
/// `/v1/messages` do Claude — nos dois o serviço aplica o template do modelo, e
/// as ferramentas vão pelo campo nativo da API. `Auto` decide pelo endereço:
/// os hosts de nuvem conhecidos vão direto para a forma deles, e o resto é
/// perguntado ao servidor como antes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Formato {
    #[default]
    Auto,
    Completions,
    Chat,
    Anthropic,
}

impl Formato {
    pub fn de_palavra(texto: &str) -> Option<Self> {
        match texto.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Self::Auto),
            "completions" => Some(Self::Completions),
            "chat" => Some(Self::Chat),
            "anthropic" => Some(Self::Anthropic),
            _ => None,
        }
    }

    pub fn em_palavra(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Completions => "completions",
            Self::Chat => "chat",
            Self::Anthropic => "anthropic",
        }
    }
}

/// O host do endereço, em minúsculas, sem porta.
fn host_de(base: &str) -> String {
    let base = base.trim();
    let sem_esquema = base.split_once("://").map_or(base, |(_, r)| r);
    let host = sem_esquema.split(['/', '?', '#']).next().unwrap_or("");
    host.rsplit_once(':').map_or(host, |(h, _)| h).to_ascii_lowercase()
}

/// A forma que `Auto` assume sem perguntar ao servidor, pelo host. `None` é
/// "não conheço": aí vale a sonda de sempre.
pub fn formato_pelo_host(base: &str) -> Option<Formato> {
    let host = host_de(base);
    if host == "anthropic.com" || host.ends_with(".anthropic.com") {
        return Some(Formato::Anthropic);
    }
    const CHAT: &[&str] = &[
        "api.openai.com",
        "generativelanguage.googleapis.com",
        "api.groq.com",
        "api.deepseek.com",
        "api.mistral.ai",
        "api.x.ai",
        "openrouter.ai",
        "api.together.xyz",
        "api.fireworks.ai",
        "api.cerebras.ai",
        "api.perplexity.ai",
        "models.inference.ai.azure.com",
        "models.github.ai",
    ];
    CHAT.iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")))
        .then_some(Formato::Chat)
}

/// Por que um cadastro não entra. O motivo é um caso, e não uma frase: a frase
/// sai do idioma na hora de mostrar, e o teste confere o caso. Quem comparasse
/// texto de erro estaria prendendo o teste numa língua.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recusa {
    SemNome,
    SemModelo { nome: String },
    /// O `url` do crate já recusa `http://` sem host, então não há caso separado
    /// para host ausente: chegar aqui com um endereço que parseia é ter um host.
    Url { base: String },
    Esquema { esquema: String },
    Credencial,
    Consulta,
    ContextoCurto { minimo: usize, contexto: usize },
    ContextoGrande { maximo: usize, contexto: usize },
    TemplateVazio,
    Template { motivo: String },
}

impl Recusa {
    /// A chave do catálogo para este caso. Literal dentro do `match` porque é
    /// assim que a varredura do `idiomas` encontra a chave pedida pelo código.
    pub fn chave(&self) -> &'static str {
        match self {
            Recusa::SemNome => "erros.provedorSemNome",
            Recusa::SemModelo { .. } => "erros.provedorSemModelo",
            Recusa::Url { .. } => "erros.provedorUrlInvalida",
            Recusa::Esquema { .. } => "erros.provedorEsquema",
            Recusa::Credencial => "erros.provedorCredencialNaUrl",
            Recusa::Consulta => "erros.provedorUrlComConsulta",
            Recusa::ContextoCurto { .. } => "erros.provedorContextoCurto",
            Recusa::ContextoGrande { .. } => "erros.provedorContextoGrande",
            Recusa::TemplateVazio => "erros.provedorTemplateVazio",
            Recusa::Template { .. } => "erros.provedorTemplateJinja",
        }
    }

    pub fn texto(&self) -> String {
        match self {
            Recusa::SemNome => tr(self.chave(), &[]),
            Recusa::SemModelo { nome } => tr(self.chave(), &[("nome", nome)]),
            Recusa::Url { base } => tr(self.chave(), &[("base", base)]),
            Recusa::Esquema { esquema } => tr(self.chave(), &[("esquema", esquema)]),
            Recusa::Credencial | Recusa::Consulta => tr(self.chave(), &[]),
            Recusa::ContextoCurto { minimo, contexto } => tr(
                self.chave(),
                &[("minimo", &minimo.to_string()), ("contexto", &contexto.to_string())],
            ),
            Recusa::ContextoGrande { maximo, contexto } => tr(
                self.chave(),
                &[("maximo", &maximo.to_string()), ("contexto", &contexto.to_string())],
            ),
            Recusa::TemplateVazio => tr(self.chave(), &[]),
            Recusa::Template { motivo } => tr(self.chave(), &[("motivo", motivo)]),
        }
    }
}

impl Provedor {
    /// A linha como ela chega da tela: sem id (a casa dá um), sem cifra e sem as
    /// escalas que a régua calcula a partir do `contexto`.
    pub fn novo(nome: &str, base: &str, modelo: &str, contexto: usize) -> Provedor {
        Provedor {
            id: String::new(),
            nome: nome.to_string(),
            base: base.to_string(),
            modelo: modelo.to_string(),
            contexto,
            template: Template::default(),
            formato: Formato::default(),
            chave_cifrada: None,
            chave_clara: None,
        }
    }

    /// A régua que o turno obedece: o que cabe da janela, menos o que a resposta
    /// exige. É o mesmo `compactacao::limite` que o `encaixe` aplica à janela do
    /// motor local, então a placa e um serviço apontado medem do mesmo jeito.
    /// Calcular aqui, e não guardar no arquivo, é o que impede a tela de mostrar
    /// uma escala que o `geracao.json` já mudou.
    pub fn janela(&self, resposta: usize) -> usize {
        compactacao::limite(self.contexto, resposta)
    }

    /// O espaço que a dobra do histórico exige, na conta da casa — o mesmo número
    /// que o `encaixe` subtrai quando decide até onde dobrar.
    pub fn reserva(&self) -> usize {
        compactacao::RESERVA
    }

    /// Grava uma linha da tela no arquivo da casa, criando ou trocando.
    ///
    /// A chave digitada é cifrada aqui e o texto claro sai da memória com a
    /// linha. Um cadastro inválido **não toca o disco**: a recusa diz o caso, e o
    /// que já estava gravado continua sendo o que o turno obedece.
    pub fn registrar(&self, chave: Option<&str>, escolher: bool) -> Result<Ajustes> {
        let mut linha = self.clone();
        linha.chave_clara = chave.filter(|c| !c.is_empty()).map(str::to_string);
        upsert(&arquivo()?, linha, escolher)
    }

    /// O que falta para este cadastro valer. Cada caso tem um dono: o nome e o
    /// modelo são do pedido, o endereço é da rede, a janela é da régua e o
    /// template é do prompt inteiro.
    pub fn motivo(&self) -> Result<(), Recusa> {
        if self.nome.trim().is_empty() {
            return Err(Recusa::SemNome);
        }
        if self.modelo.trim().is_empty() {
            return Err(Recusa::SemModelo { nome: self.nome.clone() });
        }
        let endereco = reqwest::Url::parse(self.base.trim())
            .map_err(|_| Recusa::Url { base: self.base.clone() })?;
        if !matches!(endereco.scheme(), "http" | "https") {
            return Err(Recusa::Esquema { esquema: endereco.scheme().to_string() });
        }
        if !endereco.username().is_empty() || endereco.password().is_some() {
            return Err(Recusa::Credencial);
        }
        if endereco.query().is_some() || endereco.fragment().is_some() {
            return Err(Recusa::Consulta);
        }
        if self.contexto < CONTEXTO_MINIMO {
            return Err(Recusa::ContextoCurto { minimo: CONTEXTO_MINIMO, contexto: self.contexto });
        }
        if self.contexto > CONTEXTO_MAXIMO {
            return Err(Recusa::ContextoGrande { maximo: CONTEXTO_MAXIMO, contexto: self.contexto });
        }
        if let Template::Jinja { fonte } = &self.template {
            if fonte.trim().is_empty() {
                return Err(Recusa::TemplateVazio);
            }
            // Compilar aqui é o que evita a primeira mensagem da conversa virar
            // um erro de Jinja no meio do turno: o texto é conferido na entrada.
            crate::ai::chat::ChatTemplate::from_string(fonte, &self.nome).map_err(|erro| {
                Recusa::Template { motivo: erro.to_string().lines().next().unwrap_or("").to_string() }
            })?;
        }
        Ok(())
    }

    /// A recusa dita na língua da pessoa, para quem devolve erro por IPC.
    pub fn validar(&self) -> Result<()> {
        self.motivo().map_err(|recusa| anyhow::anyhow!(recusa.texto()))
    }

    /// O endereço de uma rota do servidor, com a base tal como foi escrita.
    /// Uma base com barra no fim e um caminho com barra no começo fariam
    /// `//completion`, e o 404 que vem de volta não diz por quê.
    pub fn rota(&self, caminho: &str) -> String {
        let base = self.base.trim().trim_end_matches('/');
        let resto = caminho.trim_start_matches('/');
        format!("{base}/{resto}")
    }

    /// A chave clara, aberta agora. `None` honesto é "este serviço não pede", e
    /// não "não achamos": uma cifra que não abre é erro dito, porque prosseguir
    /// sem a chave seria mandar um 401 e chamá-lo de falha de rede.
    ///
    /// É a porta única da chave em claro, e anota no cofre antes de devolver. A
    /// cifra DPAPI já se registra sozinha em `sigilo::decifrar`; o que passa por
    /// aqui é o outro caso — a chave digitada agora, que nunca esteve cifrada e é
    /// exatamente tão secreta quanto a que esteve.
    pub fn chave(&self) -> Result<Option<String>> {
        if let Some(clara) = self.chave_clara.as_ref().filter(|t| !t.is_empty()) {
            crate::ai::segredo::registrar_valor(clara);
            return Ok(Some(clara.clone()));
        }
        match self.chave_cifrada.as_deref() {
            Some(cifra) if !cifra.is_empty() => {
                crate::bancos::sigilo::decifrar(cifra).map(Some)
            }
            _ => Ok(None),
        }
    }
}

/// O cadastro inteiro: a lista e quem responde.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ajustes {
    #[serde(default)]
    pub provedores: Vec<Provedor>,
    /// `local` ou um `id` da lista. Um id que não está mais ali volta para
    /// `local`: a escolha morta não pode ser a razão de o assistente sumir.
    #[serde(default = "local_por_padrao")]
    pub ativo: String,
}

/// Escrito à mão e não derivado: o `Default` do `String` é vazio, e um cadastro
/// recém-criado sem dono seria o turno sem resposta. A placa é a escolha de casa.
impl Default for Ajustes {
    fn default() -> Self {
        Self { provedores: Vec::new(), ativo: LOCAL.to_string() }
    }
}

fn local_por_padrao() -> String {
    LOCAL.to_string()
}

impl Ajustes {
    /// Quem o turno obedece, agora. `Local` é a resposta quando `ativo` é
    /// `local`, está vazio ou cita um provedor que foi apagado.
    pub fn escolha(&self) -> Fonte<'_> {
        if self.ativo == LOCAL {
            return Fonte::Local;
        }
        if self.ativo == OPENCODE {
            return Fonte::Opencode;
        }
        match self.provedores.iter().find(|p| p.id == self.ativo) {
            Some(provedor) => Fonte::Remoto(provedor),
            None => Fonte::Local,
        }
    }

    pub fn encontrado(&self, id: &str) -> Option<&Provedor> {
        self.provedores.iter().find(|p| p.id == id)
    }

    /// O provedor que o turno vai usar: `Local` se `ativo` é "local" ou não está
    /// na lista, `Remoto` se está. A escolha morta (id que sumiu) volta para
    /// `Local`: a placa é a escolha de casa, e um id que não existe mais não
    /// pode ser a razão de o assistente sumir.
    pub fn fonte(&self) -> Fonte<'_> {
        if self.ativo == LOCAL {
            Fonte::Local
        } else if self.ativo == OPENCODE {
            Fonte::Opencode
        } else {
            match self.encontrado(&self.ativo) {
                Some(provedor) => Fonte::Remoto(provedor),
                None => Fonte::Local,
            }
        }
    }
}

/// A decisão do cadastro, já resolvida. É o tipo que o turno lê: ele não
/// precisa saber se o `ativo` estava torto, só de onde gerar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fonte<'a> {
    Local,
    Remoto(&'a Provedor),
    /// O `opencode` de fora respondendo com a ponte do aplicativo.
    Opencode,
}

impl Fonte<'_> {
    /// A palavra que o cadastro grava para esta decisão — e a mesma que a tela
    /// devolve quando a pessoa escolhe.
    pub fn id(&self) -> &str {
        match self {
            Fonte::Local => LOCAL,
            Fonte::Opencode => OPENCODE,
            Fonte::Remoto(p) => &p.id,
        }
    }
}

/// Uma linha do seletor «quem responde». `responde` é o que o turno sabe servir
/// daquela fonte hoje, e não uma preferência: um `false` é a tela dizendo que ali
/// ainda não há o que escolher, em vez de um botão que leva a um erro.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FonteView {
    pub id: String,
    pub nome: String,
    /// Se o turno sabe servir esta fonte. Hoje todas respondem; o campo fica para
    /// a tela poder mostrar uma fonte que existe e ainda não serve.
    pub responde: bool,
}

/// O que a tela lê. Sem cifra e sem chave: o que cruzaria o IPC aqui seria a
/// senha de um serviço num log de devtools.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvedorView {
    pub id: String,
    pub nome: String,
    pub base: String,
    pub modelo: String,
    pub contexto: usize,
    /// A janela que o turno obedece, já descontada a resposta: o número digitado
    /// e este lado a lado são a diferença entre o que a pessoa pediu e o que a
    /// régua usa.
    pub janela: usize,
    /// O espaço que a dobra do histórico exige dentro da janela.
    pub reserva: usize,
    /// A palavra de máquina (`chatml`/`jinja`); o rótulo legível sai do idioma.
    pub template: &'static str,
    /// A forma do pedido (`auto`/`completions`/`chat`/`anthropic`).
    pub formato: &'static str,
    pub tem_chave: bool,
}

impl Provedor {
    fn para_tela(&self, resposta: usize) -> ProvedorView {
        ProvedorView {
            id: self.id.clone(),
            nome: self.nome.clone(),
            base: self.base.clone(),
            modelo: self.modelo.clone(),
            contexto: self.contexto,
            janela: self.janela(resposta),
            reserva: self.reserva(),
            template: self.template.em_palavra(),
            formato: self.formato.em_palavra(),
            tem_chave: self.chave_cifrada.as_deref().is_some_and(|c| !c.is_empty()),
        }
    }
}

/// O painel: as fontes que o turno sabe servir, a linha do local primeiro, os
/// remotos depois, e o censo do que não se leu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Painel {
    pub itens: Vec<ProvedorView>,
    pub ativo: String,
    /// O seletor «quem responde»: as sentinelas da casa e os cadastrados, cada um
    /// com o que o turno hoje faz com aquilo.
    pub fontes: Vec<FonteView>,
    /// Entradas do arquivo que não viraram provedor. A tela conta, porque o
    /// cadastro que some sem dizer é o que a pessoa cadastra de novo sem entender.
    pub ilegiveis: usize,
}

/// A pasta de configuração, entregue uma vez no `setup`. Dois cálculos de raiz
/// fariam dois cadastros de provedor na mesma máquina.
fn raiz_instalada() -> &'static OnceLock<PathBuf> {
    static CAMINHO: OnceLock<PathBuf> = OnceLock::new();
    &CAMINHO
}

pub fn instalar(caminho: PathBuf) {
    let _ = raiz_instalada().set(caminho);
}

/// O arquivo do cadastro, ou a recusa de quem ainda não foi instalado.
pub fn arquivo() -> Result<PathBuf> {
    raiz_instalada().get().cloned().context(tr("erros.provedoresSemArquivo", &[]))
}

/// Lê o cadastro. Ausente é "só o local", e não erro: a primeira vez que alguém
/// abre a tela ainda não apontou nada. Uma entrada torta sai contada em vez de
/// derrubar a lista — os provedores que abrem continuam sendo os que abrem.
pub fn carregar(caminho: &Path) -> (Ajustes, usize) {
    let Ok(texto) = std::fs::read_to_string(caminho) else {
        return (Ajustes::default(), 0);
    };
    let bruto: Value = match serde_json::from_str(&texto) {
        Ok(valor @ Value::Object(_)) => valor,
        _ => return (Ajustes::default(), 1),
    };
    let ativo = bruto
        .get("ativo")
        .and_then(Value::as_str)
        .filter(|a| !a.trim().is_empty())
        .unwrap_or(LOCAL)
        .to_string();
    let entradas: Vec<Value> = match bruto.get("provedores") {
        Some(Value::Array(lista)) => lista.clone(),
        Some(Value::Null) | None => Vec::new(),
        Some(_) => return (Ajustes { ativo, provedores: Vec::new() }, 1),
    };
    let mut provedores = Vec::new();
    let mut ilegiveis = 0usize;
    let mut vistos: Vec<String> = Vec::new();
    for entrada in entradas {
        let Ok(provedor) = serde_json::from_value::<Provedor>(entrada) else {
            ilegiveis += 1;
            continue;
        };
        // Id repetido é a mesma linha escrita duas vezes: fica a primeira e a
        // segunda entra no censo, porque `ativo` não poderia escolher entre elas.
        if provedor.id.is_empty() || vistos.contains(&provedor.id) || provedor.motivo().is_err() {
            ilegiveis += 1;
            continue;
        }
        vistos.push(provedor.id.clone());
        provedores.push(provedor);
    }
    (Ajustes { provedores, ativo }, ilegiveis)
}

/// Escrita atômica: ou o JSON inteiro está no disco, ou fica o anterior.
pub fn salvar(caminho: &Path, ajustes: &Ajustes) -> Result<()> {
    if let Some(pai) = caminho.parent() {
        std::fs::create_dir_all(pai).map_err(|e| {
            anyhow::anyhow!(tr(
                "erros.falhaCriarPasta",
                &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
    }
    let texto =
        serde_json::to_string_pretty(ajustes).context(tr("erros.falhaSalvarConfig", &[]))?;
    let temporario = caminho.with_extension("json.tmp");
    std::fs::write(&temporario, &texto).with_context(|| {
        tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
    })?;
    std::fs::rename(&temporario, caminho).with_context(|| {
        tr("erros.falhaSubstituirConfig", &[("caminho", &caminho.display().to_string())])
    })?;
    Ok(())
}

/// O painel que a tela pinta. A leitura é a mesma do turno: um arquivo torto é
/// contado, não escondido. `resposta` é o teto de tokens de `geracao.json`, porque
/// é ele que encolhe a janela antes do primeiro pedido.
pub fn painel(caminho: &Path, resposta: usize) -> Painel {
    let (ajustes, ilegiveis) = carregar(caminho);
    let escolha = ajustes.escolha();
    let plugins = crate::plugins::listar();
    let mut fontes = vec![
        FonteView { id: LOCAL.to_string(), nome: tr("fontes.local", &[]), responde: true },
        FonteView {
            id: OPENCODE.to_string(),
            nome: tr("opencode.nome", &[]),
            responde: true,
        },
    ];
    // Cada cadastrado responde pelo turno (`Respondente::Remoto`). O cadastro da
    // visão não conversa: ele só descreve imagens.
    fontes.extend(ajustes.provedores.iter().filter(|p| p.id != VISION_ID).map(|p| FonteView {
        id: p.id.clone(),
        nome: p.nome.clone(),
        responde: true,
    }));
    // O plugin de agente entra na mesma fila: para o seletor ele é uma escolha
    // como as outras, e o turno o serve pelo comando do manifesto.
    fontes.extend(plugins.plugins.iter().map(|v| FonteView {
        id: v.manifesto.id.clone(),
        nome: v.manifesto.nome.clone(),
        responde: true,
    }));
    let ativo = if matches!(escolha, Fonte::Local)
        && plugins.plugins.iter().any(|v| v.manifesto.id == ajustes.ativo)
    {
        ajustes.ativo.clone()
    } else {
        escolha.id().to_string()
    };
    Painel {
        itens: ajustes
            .provedores
            .iter()
            .filter(|p| p.id != VISION_ID)
            .map(|p| p.para_tela(resposta))
            .collect(),
        ativo,
        fontes,
        ilegiveis,
    }
}

/// Id curto e único no arquivo: milissegundo + contador. Dois cadastros salvos no
/// mesmo milissegundo têm ids diferentes, e o `ativo` precisa saber qual cita.
fn novo_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    format!("p{ms:x}{n:x}")
}

/// Grava um cadastro: entra novo, troca pelo mesmo id. A chave digitada agora é
/// cifrada aqui e o texto claro sai da memória junto com a linha.
pub fn upsert(caminho: &Path, entrada: Provedor, escolher: bool) -> Result<Ajustes> {
    entrada.validar()?;
    let (mut ajustes, _) = carregar(caminho);
    let Provedor { id, nome, base, modelo, contexto, template, formato, chave_cifrada, chave_clara } =
        entrada;
    let cifra = match chave_clara.as_deref().filter(|t| !t.is_empty()) {
        // Cifrar é o que permite à tela esquecer a chave depois de salva: o que
        // volta num `carregar` é a cifra, e ela só abre na hora do pedido.
        Some(clara) => Some(crate::bancos::sigilo::cifrar(clara)?),
        None => chave_cifrada.filter(|c| !c.is_empty()),
    };
    let id = if id.is_empty() { novo_id() } else { id };
    let linha = Provedor {
        id: id.clone(),
        nome: nome.trim().to_string(),
        base: base.trim().to_string(),
        modelo: modelo.trim().to_string(),
        contexto,
        template,
        formato,
        chave_cifrada: cifra,
        chave_clara: None,
    };
    // O id é o endereço da linha: sem dois iguais, `ativo` nunca apontaria para
    // um provedor e não para o outro. Entrar com um id repetido troca no lugar.
    match ajustes.provedores.iter_mut().find(|p| p.id == linha.id) {
        Some(velho) => *velho = linha,
        None => ajustes.provedores.push(linha),
    }
    if escolher {
        ajustes.ativo = id;
    }
    salvar(caminho, &ajustes)?;
    Ok(ajustes)
}

/// Apaga um cadastro. Escolhido apagado volta para o local, porque apontar para
/// o que não existe é o assistente calar sem dizer por quê.
pub fn remover(caminho: &Path, id: &str) -> Result<Ajustes> {
    let (mut ajustes, _) = carregar(caminho);
    let antes = ajustes.provedores.len();
    ajustes.provedores.retain(|p| p.id != id);
    if ajustes.provedores.len() == antes {
        bail!(tr("erros.provedorIdAusente", &[("id", &id)]));
    }
    if ajustes.ativo == id {
        ajustes.ativo = LOCAL.to_string();
    }
    salvar(caminho, &ajustes)?;
    Ok(ajustes)
}

/// Passa a resposta para outro provedor — ou de volta para a placa. Recusa o id
/// que não está na lista em vez de escrever um `ativo` órfão: a escolha gravada
/// sem dono é a conversa que volta a rodar no local sem ninguém ter pedido.
pub fn escolher(caminho: &Path, id: &str) -> Result<Ajustes> {
    let (mut ajustes, _) = carregar(caminho);
    if !matches!(id, LOCAL | OPENCODE)
        && ajustes.encontrado(id).is_none()
        && !crate::plugins::tem(id)
    {
        bail!(tr("erros.provedorIdAusente", &[("id", &id)]));
    }
    ajustes.ativo = id.to_string();
    salvar(caminho, &ajustes)?;
    Ok(ajustes)
}

/// Descreve uma imagem pelo provedor de visão configurado, sem enviar histórico
/// de conversa. A chamada só acontece quando a pessoa escolhe visão online.
pub fn descrever_imagem(imagem: &str, mime: &str, pergunta: &str) -> Result<String> {
    use base64::Engine as _;

    const MAX_BYTES: usize = 8 * 1024 * 1024;
    const MAX_RESPOSTA: usize = 64 * 1024;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
        bail!(tr("erros.visaoFormato", &[]));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(imagem)
        .map_err(|_| anyhow::anyhow!(tr("erros.visaoImagemInvalida", &[])))?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        bail!(tr("erros.visaoImagemTamanho", &[]));
    }

    let caminho = arquivo()?;
    let (ajustes, _) = carregar(&caminho);
    let provedor = ajustes
        .provedores
        .iter()
        .find(|provedor| provedor.id == VISION_ID)
        .ok_or_else(|| anyhow::anyhow!(tr("erros.visaoSemProvedor", &[])))?;
    let chave = provedor.chave()?;
    let endpoint = provedor.rota("chat/completions");
    let url = reqwest::Url::parse(&endpoint)
        .context(tr("erros.visaoCliente", &[]))?;
    let host = url.host_str().unwrap_or("");
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(|caractere| caractere == '[' || caractere == ']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if url.scheme() != "https" && !loopback {
        bail!(tr("erros.visaoHttps", &[]));
    }
    let modelo = provedor.modelo.clone();
    let texto = if pergunta.trim().is_empty() {
        tr("visao.perguntaPadrao", &[])
    } else {
        pergunta.trim().to_string()
    };
    let corpo = serde_json::json!({
        "model": modelo,
        "max_tokens": 400,
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": texto },
                {
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{mime};base64,{imagem}")
                    }
                }
            ]
        }]
    });

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(tr("erros.visaoCliente", &[]))?;
    runtime.block_on(async move {
        let cliente = reqwest::Client::builder()
            .user_agent(concat!("Aether/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context(tr("erros.visaoCliente", &[]))?;
        let mut pedido = cliente.post(endpoint).json(&corpo);
        if let Some(chave) = chave {
            pedido = pedido.bearer_auth(chave);
        }
        let resposta = pedido
            .send()
            .await
            .context(tr("erros.visaoConexao", &[]))?;
        let status = resposta.status();
        let mut fluxo = resposta.bytes_stream();
        let mut corpo_resposta = Vec::new();
        while let Some(pedaco) = fluxo.next().await {
            let pedaco = pedaco.context(tr("erros.visaoConexao", &[]))?;
            if corpo_resposta.len().saturating_add(pedaco.len()) > MAX_RESPOSTA {
                bail!(tr("erros.visaoRespostaGrande", &[]));
            }
            corpo_resposta.extend_from_slice(&pedaco);
        }
        if !status.is_success() {
            let detalhe = String::from_utf8_lossy(&corpo_resposta);
            bail!(tr(
                "erros.visaoResposta",
                &[("codigo", &status.as_u16().to_string()), ("detalhe", &detalhe)]
            ));
        }
        let valor: Value = serde_json::from_slice(&corpo_resposta)
            .context(tr("erros.visaoRespostaIlegivel", &[]))?;
        let conteudo = valor
            .pointer("/choices/0/message/content")
            .ok_or_else(|| anyhow::anyhow!(tr("erros.visaoRespostaIlegivel", &[])))?;
        let texto = match conteudo {
            Value::String(texto) => texto.clone(),
            Value::Array(partes) => partes
                .iter()
                .filter_map(|parte| parte.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        let texto = texto.trim();
        if texto.is_empty() {
            bail!(tr("erros.visaoRespostaIlegivel", &[]));
        }
        Ok(texto.chars().take(12_000).collect())
    })
}

/// A trava do cadastro para o turno. O `Arc` existe porque a chave é lida dentro
/// de um `spawn_blocking` que não empresta o `AiRuntime` — o mesmo acordo das
/// senhas de banco, que também só abrem no momento de conectar.
pub type Cadastro = Arc<PathBuf>;

/// Quantos segundos o endereço tem para aceitar a conexão. É o aperto de mão,
/// não a resposta: gerar pode demorar.
pub const CONEXAO_SEGUNDOS: u64 = 10;

/// O maior intervalo sem um único byte do fluxo. Um serviço que trava no meio da
/// resposta não pode prender a janela da pessoa esperando; o prazo é o que
/// transforma «caiu» em erro dito.
pub const SILENCIO_SEGUNDOS: u64 = 120;

/// O maior corpo de erro lido do servidor. A mensagem que volta à tela é curta,
/// e um serviço que respondesse com uma página inteira não precisa ser lida.
const TETO_ERRO: usize = 4 * 1024;

/// O maior corpo de sondagem (`/props`) lido do servidor.
const TETO_SONDA: usize = 256 * 1024;

/// Quantos bytes por token se admite numa resposta de `/tokenize`: `{"id":…,`
/// no pior caso, e não um corpo sem limite vindo de um serviço desconhecido.
const TETO_TOKENIZE_POR_TOKEN: usize = 24;

/// De quanto em quanto a leitura olha o Parar enquanto o servidor não manda
/// nada. A bandeira do Parar é um `AtomicBool` que o `Gerador` divide com o
/// motor local — que a lê a cada token —, e não um evento: sem este olhar, o
/// Parar só seria visto quando chegasse o pedaço seguinte, e pedaço era
/// justamente o que não chegava.
const ESCRUTINIO_PARAR: Duration = Duration::from_millis(50);

/// O que acabou primeiro numa espera pelo servidor.
///
/// É `pub(crate)` porque a espera não é propriedade do provedor remoto: a rota do
/// `opencode` tem o mesmo problema — um fluxo que pode ficar minutos sem prazo
/// total, e um botão Parar que precisa ser visto enquanto nada chega.
pub(crate) enum Chegada<T> {
    Peca(T),
    Silencio,
    Parado,
}

/// Uma espera com dois limites: o silêncio do servidor e o Parar de quem ouve.
///
/// O Parar só é olhado quando há bandeira: as sondas e a medida do prompt
/// acontecem antes de existir turno a parar, e o prazo delas é o aperto de mão.
pub(crate) async fn aguardar<T>(
    futuro: impl std::future::Future<Output = T>,
    prazo: Duration,
    cancel: Option<&AtomicBool>,
) -> Chegada<T> {
    let Some(cancel) = cancel else {
        return match tokio::time::timeout(prazo, futuro).await {
            Ok(valor) => Chegada::Peca(valor),
            Err(_) => Chegada::Silencio,
        };
    };
    tokio::select! {
        valor = tokio::time::timeout(prazo, futuro) => match valor {
            Ok(valor) => Chegada::Peca(valor),
            Err(_) => Chegada::Silencio,
        },
        _ = ate_parar(cancel) => Chegada::Parado,
    }
}

/// Fica pendurada até a bandeira do Parar levantar.
async fn ate_parar(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(ESCRUTINIO_PARAR).await;
    }
}

/// A gramática que o servidor fala, perguntando a ele — e não supondo pelo nome
/// que o dono deu ao cadastro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialeto {
    /// llama.cpp: responde a `/props`, tokeniza em `/tokenize` e gera em
    /// `/completion`, com `n_predict`.
    LlamaCpp,
    /// A forma da OpenAI para prompt cru: só `/completions`, com `max_tokens`,
    /// e sem tokenizer — a régua estima.
    Openai,
    /// `/chat/completions`: mensagens e ferramentas nativas (`api_chat`).
    Chat,
    /// `/v1/messages` da Anthropic (`api_chat`).
    Anthropic,
}

impl Dialeto {
    /// Se a conversa vai como mensagens, e não como prompt cru.
    pub fn por_mensagens(self) -> bool {
        matches!(self, Dialeto::Chat | Dialeto::Anthropic)
    }
}

/// O corpo do pedido de continuação.
///
/// A forma é a crua (`prompt`, não `messages`) de propósito: o texto é o mesmo que
/// a régua do `encaixe` mediu, com o template que a casa renderizou. Entregar as
/// mensagens e deixar o servidor templatear seria medir uma coisa e enviar outra —
/// e a compactação passaria a cortar onde o servidor não corta.
///
/// O nome do teto de resposta é o que cada gramática lê: o servidor nativo do
/// llama.cpp documenta `n_predict`, e a forma da OpenAI é `max_tokens`. Mandar
/// só um dos dois é deixar o outro servidor gerar com o teto que bem entender.
pub fn corpo(
    provedor: &Provedor,
    prompt: &str,
    params: &SamplingParams,
    paradas: &[String],
    dialeto: Dialeto,
) -> Value {
    let mut corpo = serde_json::json!({
        "model": provedor.modelo,
        "prompt": prompt,
        "temperature": params.temperature,
        "stream": true,
        "stop": paradas,
    });
    if let Some(p) = params.top_p {
        corpo["top_p"] = serde_json::json!(p);
    }
    if params.seed != 0 {
        corpo["seed"] = serde_json::json!(params.seed);
    }
    match dialeto {
        Dialeto::LlamaCpp => {
            corpo["n_predict"] = serde_json::json!(params.max_tokens);
            // O servidor guarda o que já calculou do prompt anterior: é o mesmo
            // reaproveitamento do KV cache da placa, contado em `tokens_cached`.
            corpo["cache_prompt"] = serde_json::json!(true);
            if let Some(k) = params.top_k {
                corpo["top_k"] = serde_json::json!(k);
            }
            if params.repeat_penalty > 0.0 {
                corpo["repeat_penalty"] = serde_json::json!(params.repeat_penalty);
            }
        }
        Dialeto::Openai => {
            corpo["max_tokens"] = serde_json::json!(params.max_tokens);
            // Sem isto a conta de tokens não vem num fluxo da forma da OpenAI, e
            // a tela diria uma estimativa onde o servidor tinha a medida.
            corpo["stream_options"] = serde_json::json!({ "include_usage": true });
        }
        // As formas por mensagens montam o corpo em `api_chat`.
        Dialeto::Chat | Dialeto::Anthropic => {}
    }
    corpo
}

/// A conta de tokens que o servidor devolveu, quando devolveu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uso {
    pub entrada: usize,
    pub saida: usize,
    /// A parte da entrada que o servidor já tinha calculada de um pedido
    /// anterior — o mesmo papel do `reused_tokens` da placa.
    pub em_cache: usize,
}

/// O que uma linha do fluxo traz. As três coisas chegam juntas no fim — o último
/// pedaço de texto vem na mesma linha da conta e do motivo de parada —, e um
/// leitor que devolvesse só uma delas perdia as outras duas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fatia {
    pub texto: Option<String>,
    pub uso: Option<Uso>,
    pub motivo: Option<StopReason>,
    /// O fim explícito: o `stop: true` do llama.cpp ou o `[DONE]` da OpenAI.
    pub fim: bool,
}

/// Abre uma linha do fluxo — ou o corpo inteiro, quando o servidor respondeu
/// sem fluir.
///
/// O `data:` pode vir colado sem espaço, e um valor com `:` dentro (texto do
/// modelo) não é separador: corta-se o prefixo uma vez e nada mais. Duas formas
/// são lidas, e não uma: o servidor nativo do llama.cpp põe o texto em `content`
/// no alto do objeto e fecha com `stop: true`; a da OpenAI põe em
/// `choices[0].text` (ou `delta.content`) e fecha com `[DONE]`. Um leitor que só
/// conhecesse a segunda devolveria resposta vazia para um `llama-server`.
pub fn fatiar(linha: &str) -> Option<Fatia> {
    let bruto = linha.strip_prefix("data:").map(|r| r.strip_prefix(' ').unwrap_or(r)).unwrap_or(linha);
    let bruto = bruto.trim();
    if bruto.is_empty() {
        return None;
    }
    if bruto == "[DONE]" {
        return Some(Fatia { fim: true, ..Fatia::default() });
    }
    let valor: Value = serde_json::from_str(bruto).ok()?;
    if !valor.is_object() {
        return None;
    }
    let numero = |valor: &Value, chave: &str| {
        valor.get(chave).and_then(Value::as_f64).map(|n| n.max(0.0) as usize).unwrap_or(0)
    };
    if let Some(escolha) = valor.pointer("/choices/0") {
        let mut fatia = Fatia::default();
        let texto = escolha
            .get("text")
            .or_else(|| escolha.pointer("/delta/content"))
            .or_else(|| escolha.pointer("/delta/text"))
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty());
        fatia.texto = texto.map(str::to_string);
        // `length` é o teto de tokens; `stop` é o modelo fechando sozinho. O
        // que não for nenhum dos dois é um servidor encerrando sem dizer por quê.
        fatia.motivo = match escolha.get("finish_reason").and_then(Value::as_str) {
            Some("length") => Some(StopReason::MaxTokens),
            Some(_) => Some(StopReason::Eos),
            None => None,
        };
        if let Some(uso) = valor.get("usage").filter(|u| u.is_object()) {
            fatia.uso = Some(Uso {
                entrada: numero(uso, "prompt_tokens"),
                saida: numero(uso, "completion_tokens"),
                em_cache: uso.pointer("/prompt_tokens_details/cached_tokens").and_then(Value::as_f64).map(|n| n.max(0.0) as usize).unwrap_or(0),
            });
        }
        return Some(fatia);
    }
    let texto = valor.get("content").and_then(Value::as_str).filter(|t| !t.is_empty());
    let parou = valor.get("stop").and_then(Value::as_bool) == Some(true);
    // A janela do servidor acabou: é a mesma verdade que o motor local chama de
    // `ContextFull`. Ela vem com o mesmo `stop_type: limit` de um teto de tokens
    // alcançado — é o `truncated` que separa um do outro, e por isto é lido antes.
    let motivo = (valor.get("truncated").and_then(Value::as_bool) == Some(true))
        .then_some(StopReason::ContextFull)
        .or_else(|| {
            match valor.get("stop_type").and_then(Value::as_str) {
                Some("eos") => Some(StopReason::Eos),
                Some("word") => Some(StopReason::StopSequence),
                Some("limit") => Some(StopReason::MaxTokens),
                _ => None,
            }
        });
    let uso = valor
        .get("tokens_evaluated")
        .is_some()
        .then(|| Uso {
            entrada: numero(&valor, "tokens_evaluated"),
            // No fim do fluxo `tokens` é a lista dos ids gerados; `predicted_n`
            // é a conta, e uma conta que falte cai na estimativa do chamador.
            saida: valor.pointer("/timings/predicted_n").and_then(Value::as_f64).map(|n| n as usize).unwrap_or(0),
            em_cache: numero(&valor, "tokens_cached"),
        });
    let fatia = Fatia { texto: texto.map(str::to_string), uso, motivo, fim: parou };
    (fatia.texto.is_some() || fatia.uso.is_some() || fatia.fim || fatia.motivo.is_some())
        .then_some(fatia)
}

/// O prefixo do acumulado que pode ser mostrado: nenhuma parada começa ali.
///
/// Segurar a cauda é o que evita a tela escrever `<_` e depois ter de apagá-lo. O
/// motor local faz o mesmo com `Emission::Replace`; aqui a cauda pendurada nunca
/// chega a sair.
pub fn seguro<'a>(cru: &'a str, paradas: &[String]) -> &'a str {
    let mut corte = cru.len();
    for parada in paradas {
        if parada.is_empty() {
            continue;
        }
        // O maior prefixo da parada que é também sufixo do texto: nada mais pode
        // estar pendurado do que isso.
        for n in (1..=parada.len()).rev() {
            if cru.len() >= n && cru.is_char_boundary(cru.len() - n) && &cru[cru.len() - n..] == &parada[..n] {
                corte = corte.min(cru.len() - n);
                break;
            }
        }
    }
    &cru[..corte]
}

/// Onde uma parada inteira começa no acumulado, se começou.
pub fn parada(cru: &str, paradas: &[String]) -> Option<usize> {
    paradas.iter().filter(|p| !p.is_empty()).filter_map(|p| cru.find(p.as_str())).min()
}

/// De onde vem a conta de tokens que a tela mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Medida {
    /// O servidor contou.
    Servidor,
    /// A casa estimou, porque o serviço não disse.
    Estimada,
}

/// A conta de aproximação, em caracteres por token.
pub const CARACTERES_POR_TOKEN: usize = 4;

/// Quanto do texto cabe numa janela, sem o tokenizer do servidor.
///
/// É uma estimativa, e o tipo dela diz isso: quatro caracteres por token sai da
/// média do BPE em prosa dos idiomas da casa, medida nos arquivos do catálogo.
/// Melhor que nada seria o argumento de sempre, e é falso — o que isto vale é
/// continuar de pé quando o serviço não tem `/tokenize`, com a tela dizendo que o
/// número é contado de longe.
pub fn estimar(texto: &str) -> usize {
    texto.chars().count().saturating_add(CARACTERES_POR_TOKEN - 1) / CARACTERES_POR_TOKEN
}

/// Por que uma geração remota não terminou, antes de virar texto. Os testes
/// comparam o caso — nunca a frase, que muda com o idioma.
#[derive(Debug, PartialEq, Eq)]
pub enum Falha {
    /// O servidor respondeu, e não com sucesso. A mensagem é a dele: é o texto
    /// que diz «chave incorreta» ou «contexto excedido».
    Resposta { codigo: u16, mensagem: String },
    Conexao(String),
    Silencio { segundos: u64 },
    /// Resposta bem-sucedida sem um caractere de texto: não é resposta em
    /// branco, é um serviço que não entregou o que prometeu.
    Vazia,
    /// Um corpo que não abre na forma combinada.
    Ilegivel,
    /// O serviço recusou responder (filtro de conteúdo ou de segurança dele).
    Recusa,
}

impl Falha {
    fn em(self, nome: &str) -> anyhow::Error {
        match self {
            Falha::Resposta { codigo, mensagem } => anyhow::anyhow!(tr(
                "erros.provedorResposta",
                &[("nome", nome), ("codigo", &codigo.to_string()), ("mensagem", &mensagem)]
            )),
            Falha::Conexao(detalhe) => anyhow::anyhow!(tr(
                "erros.provedorConexao",
                &[("nome", nome), ("detalhe", &detalhe)]
            )),
            Falha::Silencio { segundos } => anyhow::anyhow!(tr(
                "erros.provedorSilencio",
                &[("nome", nome), ("segundos", &segundos.to_string())]
            )),
            Falha::Vazia => anyhow::anyhow!(tr("erros.provedorRespostaVazia", &[("nome", nome)])),
            Falha::Ilegivel => {
                anyhow::anyhow!(tr("erros.provedorRespostaIlegivel", &[("nome", nome)]))
            }
            Falha::Recusa => anyhow::anyhow!(tr("erros.provedorRecusa", &[("nome", nome)])),
        }
    }
}

/// O gerador que responde pela rede: o provedor que o dono escolheu, com a
/// chave aberta só aqui dentro, a gramática que o servidor fala — perguntada a
/// ele — e a forma de contar os tokens.
#[derive(Debug)]
pub struct Remoto {
    provedor: Provedor,
    chave: Option<String>,
    dialeto: Dialeto,
    medida: Medida,
    janela: usize,
    /// A janela que o servidor disse ter, quando disse. Ela manda se for menor
    /// que a cadastrada: uma régua maior que a do servidor é a conversa que
    /// passa do limite e recebe o erro dele no meio da resposta.
    janela_servidor: Option<usize>,
    silencio: Duration,
    runtime: tokio::runtime::Runtime,
    cliente: reqwest::Client,
}

impl Remoto {
    /// Abre o cofre, monta o cliente e pergunta ao servidor como ele fala.
    ///
    /// Um serviço que não aceita a conexão falha aqui, antes de a conversa
    /// mexer no histórico — e pelo mesmo motivo pelo qual falharia no primeiro
    /// pedido de geração.
    pub fn novo(provedor: Provedor) -> Result<Self> {
        let chave = provedor.chave()?;
        let (runtime, cliente) = Self::montar(&provedor)?;
        let formato = match provedor.formato {
            Formato::Auto => formato_pelo_host(&provedor.base).unwrap_or(Formato::Auto),
            outro => outro,
        };
        let mut remoto = Self {
            chave,
            dialeto: match formato {
                Formato::Chat => Dialeto::Chat,
                Formato::Anthropic => Dialeto::Anthropic,
                Formato::Auto | Formato::Completions => Dialeto::Openai,
            },
            medida: Medida::Estimada,
            janela: provedor.contexto,
            janela_servidor: None,
            silencio: Duration::from_secs(SILENCIO_SEGUNDOS),
            runtime,
            cliente,
            provedor,
        };
        // As formas por mensagens não têm `/props` nem `/tokenize` para perguntar:
        // a régua estima, e o primeiro pedido é quem diz se a chave abre.
        if !remoto.dialeto.por_mensagens() {
            remoto.ouvir().map_err(|falha| falha.em(&remoto.provedor.nome))?;
        }
        Ok(remoto)
    }

    /// O runtime é desta thread e de mais ninguém — o mesmo desenho de
    /// `local/web.rs` para pedir dentro de um fio bloqueante.
    fn montar(provedor: &Provedor) -> Result<(tokio::runtime::Runtime, reqwest::Client)> {
        let recusa = |detalhe: String| {
            anyhow::anyhow!(tr(
                "erros.provedorCliente",
                &[("nome", &provedor.nome), ("detalhe", &detalhe)]
            ))
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| recusa(e.to_string()))?;
        let cliente = reqwest::Client::builder()
            .user_agent(concat!("Aether/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(CONEXAO_SEGUNDOS))
            // Sem prazo total no cliente: gerar demora o que o modelo demorar.
            // O que corta é o silêncio entre dois bytes, pedido a pedido.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| recusa(e.to_string()))?;
        Ok((runtime, cliente))
    }

    pub fn dialeto(&self) -> Dialeto {
        self.dialeto
    }

    pub fn medida(&self) -> Medida {
        self.medida
    }

    pub fn janela_servidor(&self) -> Option<usize> {
        self.janela_servidor
    }

    /// Pergunta, e não supõe: `/props` só existe no llama.cpp, e é de lá que sai
    /// a janela de verdade; `/tokenize` é o que diz se a régua mede ou estima.
    /// Um servidor que não tem nenhuma das duas é lido na forma da OpenAI.
    ///
    /// As duas sondas correm com o prazo do aperto de mão, não com o da
    /// geração: quem não responde «oi» a tempo não é um servidor lento, é um
    /// endereço que não atende — e aqui não há turno em curso para o Parar cortar.
    fn ouvir(&mut self) -> std::result::Result<(), Falha> {
        let aperto = Duration::from_secs(CONEXAO_SEGUNDOS);
        let pedido = self.pedido(reqwest::Method::GET, "props", None);
        let resposta = self
            .runtime
            // O cronômetro nasce dentro do runtime: um `Sleep` criado fora dele
            // nunca é acordado por ninguém.
            .block_on(async { tokio::time::timeout(aperto, pedido.send()).await })
            .map_err(|_| Falha::Silencio { segundos: aperto.as_secs() })?
            .map_err(|e| Falha::Conexao(e.to_string()))?;
        if !resposta.status().is_success() {
            return Ok(());
        }
        let corpo = self
            .runtime
            .block_on(ler_ate(resposta, TETO_SONDA, aperto))
            .map_err(Falha::Conexao)?;
        let props: Value = match serde_json::from_slice(&corpo) {
            Ok(valor @ Value::Object(_)) => valor,
            _ => return Ok(()),
        };
        self.dialeto = Dialeto::LlamaCpp;
        if let Some(n) = props
            .pointer("/default_generation_settings/n_ctx")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
        {
            self.janela_servidor = Some(n as usize);
            self.janela = (n as usize).min(self.provedor.contexto);
        }
        let sonda = serde_json::json!({ "content": "a", "add_special": false });
        let Ok(resposta) = self.runtime.block_on(self.enviar("tokenize", sonda, aperto)) else {
            return Ok(());
        };
        let Ok(corpo) = self.runtime.block_on(ler_ate(resposta, TETO_SONDA, aperto)) else {
            return Ok(());
        };
        let conta = serde_json::from_slice::<Value>(&corpo).ok().and_then(|v| {
            v.get("tokens")?
                .as_array()?
                .iter()
                .map(|t| t.as_u64().map(|n| n as u32))
                .collect::<Option<Vec<u32>>>()
        });
        if conta.is_some() {
            self.medida = Medida::Servidor;
        }
        Ok(())
    }

    fn pedido(
        &self,
        metodo: reqwest::Method,
        caminho: &str,
        corpo: Option<Value>,
    ) -> reqwest::RequestBuilder {
        let mut pedido = self.cliente.request(metodo, self.provedor.rota(caminho));
        if self.dialeto == Dialeto::Anthropic {
            pedido = pedido.header("anthropic-version", "2023-06-01");
            if api_chat::aceita_fallback(&self.provedor.modelo) {
                pedido = pedido.header("anthropic-beta", api_chat::BETA_FALLBACK);
            }
            if let Some(chave) = &self.chave {
                pedido = pedido.header("x-api-key", chave);
            }
        } else if let Some(chave) = &self.chave {
            pedido = pedido.bearer_auth(chave);
        }
        if let Some(corpo) = corpo {
            pedido = pedido.json(&corpo);
        }
        pedido
    }

    /// Manda e confere o status. O que não é sucesso volta com o código e a
    /// mensagem do servidor: trocá-los por um erro genérico seria esconder a
    /// causa — e a causa é o que a pessoa precisa ler.
    ///
    /// É a espera sem Parar, das sondas e da medida do prompt. A geração espera
    /// por outro caminho (`enviar_paravel`), porque precisa largar o servidor
    /// quando a pessoa para.
    async fn enviar(
        &self,
        caminho: &str,
        corpo: Value,
        prazo: Duration,
    ) -> std::result::Result<reqwest::Response, Falha> {
        let pedido = self.pedido(reqwest::Method::POST, caminho, Some(corpo));
        let resposta = tokio::time::timeout(prazo, pedido.send())
            .await
            .map_err(|_| Falha::Silencio { segundos: prazo.as_secs() })?
            .map_err(|e| Falha::Conexao(e.to_string()))?;
        self.conferir(resposta, prazo, None)
            .await
            .map(|resposta| resposta.expect("sem bandeira não há Parar"))
    }

    /// O mesmo pedido, com o Parar. `Ok(None)` é a pessoa parando enquanto o
    /// servidor ainda não respondeu — nem o cabeçalho, nem a mensagem de erro.
    async fn enviar_paravel(
        &self,
        caminho: &str,
        corpo: Value,
        prazo: Duration,
        cancel: &AtomicBool,
    ) -> std::result::Result<Option<reqwest::Response>, Falha> {
        let pedido = self.pedido(reqwest::Method::POST, caminho, Some(corpo));
        match aguardar(pedido.send(), prazo, Some(cancel)).await {
            Chegada::Parado => Ok(None),
            Chegada::Silencio => Err(Falha::Silencio { segundos: prazo.as_secs() }),
            Chegada::Peca(Err(e)) => Err(Falha::Conexao(e.to_string())),
            Chegada::Peca(Ok(resposta)) => self.conferir(resposta, prazo, Some(cancel)).await,
        }
    }

    /// O que não é sucesso volta como erro dito, com a mensagem do servidor — e
    /// sem a chave, se o servidor a repetisse no texto.
    async fn conferir(
        &self,
        resposta: reqwest::Response,
        prazo: Duration,
        cancel: Option<&AtomicBool>,
    ) -> std::result::Result<Option<reqwest::Response>, Falha> {
        let codigo = resposta.status().as_u16();
        if (200..300).contains(&codigo) {
            return Ok(Some(resposta));
        }
        // A mensagem do erro também é um corpo vindo pela rede: um que parasse
        // no meio prenderia a espera sem prazo, e o Parar não teria onde cortar.
        let corpo = match aguardar(ler_ate(resposta, TETO_ERRO, prazo), prazo, cancel).await {
            Chegada::Parado => return Ok(None),
            // O que se pôde ler, ou nada: sem a mensagem, o código ainda é a verdade.
            Chegada::Peca(Ok(corpo)) => corpo,
            Chegada::Peca(Err(_)) | Chegada::Silencio => Vec::new(),
        };
        let mut mensagem = mensagem_de_erro(&corpo);
        // Um serviço que devolvesse a chave recebida no texto do erro a pôr num
        // cartão da tela. A chave não atravessa o IPC por nenhum caminho.
        if let Some(chave) = self.chave.as_deref().filter(|c| !c.is_empty()) {
            mensagem = mensagem.replace(chave, "•••");
        }
        Err(Falha::Resposta { codigo, mensagem })
    }

    /// Os tokens contados pelo tokenizer do servidor que vai gerar.
    ///
    /// Medir é um aperto de mão, não uma geração: um `/tokenize` que não volta
    /// dentro do prazo de conexão é um servidor que parou de responder, e o erro
    /// é dito em vez de a conversa esperar por uma régua que não vem.
    async fn tokenizar(&self, texto: &str) -> std::result::Result<Vec<u32>, Falha> {
        let aperto = Duration::from_secs(CONEXAO_SEGUNDOS);
        let corpo = serde_json::json!({ "content": texto, "add_special": false });
        let resposta = self.enviar("tokenize", corpo, aperto).await?;
        let teto = TETO_TOKENIZE_POR_TOKEN * texto.chars().count().max(1);
        let corpo = ler_ate(resposta, teto, aperto).await.map_err(Falha::Conexao)?;
        serde_json::from_slice::<Value>(&corpo)
            .ok()
            .and_then(|v| {
                v.get("tokens")?.as_array()?.iter().map(|t| t.as_u64().map(|n| n as u32)).collect()
            })
            .ok_or(Falha::Ilegivel)
    }

    /// A geração pelas formas de chat: o prompt que o `TEMPLATE_JSON` renderizou
    /// vira o corpo da API, e o fluxo volta como o texto que o laço lê — a prosa
    /// mostrada pedaço a pedaço, e as chamadas nativas escritas na gramática da
    /// casa no fim.
    fn gerar_por_mensagens(
        &self,
        prompt: &Prompt,
        params: &SamplingParams,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(Emission),
    ) -> std::result::Result<Generation, Falha> {
        let inicio = Instant::now();
        let pedido = api_chat::ler_prompt(&prompt.texto).map_err(|_| Falha::Ilegivel)?;
        let de_volta = api_chat::nomes_de_volta(&pedido.ferramentas);
        let nuvem = formato_pelo_host(&self.provedor.base).is_some();
        let teto = if nuvem {
            params.max_tokens.max(api_chat::MINIMO_NUVEM)
        } else {
            params.max_tokens
        };
        let anthropic = self.dialeto == Dialeto::Anthropic;
        let (caminho, corpo) = if anthropic {
            let base = self.provedor.base.trim().trim_end_matches('/');
            let caminho = if base.ends_with("/v1") { "messages" } else { "v1/messages" };
            let teto = teto.max(api_chat::MINIMO_NUVEM);
            (caminho, api_chat::corpo_anthropic(&self.provedor.modelo, &pedido, teto))
        } else {
            let oficial = api_chat::e_openai_oficial(&self.provedor.base);
            (
                "chat/completions",
                api_chat::corpo_openai(&self.provedor.modelo, &pedido, params, oficial, teto),
            )
        };
        let resposta = self
            .runtime
            .block_on(self.enviar_paravel(caminho, corpo, self.silencio, cancel))?;
        let Some(resposta) = resposta else {
            return Ok(Generation::cancelada(prompt.ids.len()));
        };
        let (lido, primeira, cancelado) = self.runtime.block_on(async {
            let mut fluxo = resposta.bytes_stream();
            let mut pendente: Vec<u8> = Vec::new();
            let mut lido = api_chat::Acumulado::default();
            let mut primeira: Option<Instant> = None;
            let mut cancelado = false;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    cancelado = true;
                    break;
                }
                let peca = match aguardar(fluxo.next(), self.silencio, Some(cancel)).await {
                    Chegada::Silencio => {
                        return Err(Falha::Silencio { segundos: self.silencio.as_secs() });
                    }
                    Chegada::Parado => {
                        cancelado = true;
                        break;
                    }
                    Chegada::Peca(None) => break,
                    Chegada::Peca(Some(Err(e))) => return Err(Falha::Conexao(e.to_string())),
                    Chegada::Peca(Some(Ok(bytes))) => bytes,
                };
                pendente.extend_from_slice(&peca);
                while let Some(fim) = pendente.iter().position(|&b| b == b'\n') {
                    let linha: Vec<u8> = pendente.drain(..=fim).collect();
                    absorver_mensagem(
                        &String::from_utf8_lossy(&linha),
                        anthropic,
                        &mut lido,
                        &mut primeira,
                        emit,
                    );
                }
                if lido.fim || lido.erro.is_some() {
                    break;
                }
            }
            if !pendente.is_empty() && !cancelado {
                absorver_mensagem(
                    &String::from_utf8_lossy(&pendente),
                    anthropic,
                    &mut lido,
                    &mut primeira,
                    emit,
                );
            }
            Ok((lido, primeira, cancelado))
        })?;
        if cancelado || cancel.load(Ordering::Relaxed) {
            return Ok(Generation::cancelada(prompt.ids.len()));
        }
        if let Some(mensagem) = lido.erro.clone() {
            return Err(Falha::Resposta { codigo: 200, mensagem });
        }
        let texto = lido.texto_final(&de_volta);
        if texto.trim().is_empty() {
            return Err(if lido.recusa { Falha::Recusa } else { Falha::Vazia });
        }
        let primeira = primeira.unwrap_or_else(Instant::now);
        let (entrada, em_cache) = match lido.uso {
            Some(u) if u.entrada > 0 => (u.entrada, u.em_cache.min(u.entrada)),
            _ => (prompt.ids.len(), 0),
        };
        let saida = match lido.uso {
            Some(u) if u.saida > 0 => u.saida,
            _ => estimar(&texto),
        };
        let fim = Instant::now();
        Ok(Generation {
            text: texto,
            generated_tokens: saida,
            prompt_tokens: entrada,
            reused_tokens: em_cache,
            recorte_recusado: false,
            prompt_ms: primeira.duration_since(inicio).as_millis() as u64,
            decode_ms: fim.duration_since(primeira).as_millis() as u64,
            stop: lido.motivo.unwrap_or(StopReason::Eos),
        })
    }

    fn gerar_bruto(
        &self,
        prompt: &Prompt,
        params: &SamplingParams,
        paradas: &[String],
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(Emission),
    ) -> std::result::Result<Generation, Falha> {
        let inicio = Instant::now();
        let caminho = match self.dialeto {
            Dialeto::LlamaCpp => "completion",
            Dialeto::Openai => "completions",
            Dialeto::Chat | Dialeto::Anthropic => return self.gerar_por_mensagens(prompt, params, cancel, emit),
        };
        let corpo = corpo(&self.provedor, &prompt.texto, params, paradas, self.dialeto);
        // O cabeçalho também é espera pelo servidor: sem o Parar aqui, quem
        // parasse antes do primeiro byte esperaria o prazo de silêncio inteiro.
        let resposta = self
            .runtime
            .block_on(self.enviar_paravel(caminho, corpo, self.silencio, cancel))?;
        let Some(resposta) = resposta else {
            return Ok(Generation::cancelada(prompt.ids.len()));
        };
        let lida = self.runtime.block_on(async {
            let mut fluxo = resposta.bytes_stream();
            let mut pendente: Vec<u8> = Vec::new();
            let mut lida = Lida::default();
            // Uma linha pode trazer texto, conta e motivo de parada ao mesmo
            // tempo. A parada pode vir no mesmo pedaço que o resto da frase: o
            // que vem depois dela é do modelo, e não da resposta.
            let mut absorver = |linha: &str| {
                let Some(fatia) = fatiar(linha.trim_end_matches('\r')) else {
                    return Passo::Segue;
                };
                if let Some(pedaco) = fatia.texto {
                    if lida.primeira.is_none() {
                        lida.primeira = Some(Instant::now());
                    }
                    lida.texto.push_str(&pedaco);
                    if let Some(corte) = parada(&lida.texto, paradas) {
                        lida.texto.truncate(corte);
                        lida.motivo = Some(StopReason::StopSequence);
                        return Passo::Fechou;
                    }
                    let visivel = seguro(&lida.texto, paradas);
                    if visivel.len() > lida.mostrado {
                        emit(Emission::Delta(visivel[lida.mostrado..].to_string()));
                        lida.mostrado = visivel.len();
                    }
                }
                if fatia.uso.is_some() {
                    lida.uso = fatia.uso;
                }
                if fatia.motivo.is_some() {
                    lida.motivo = fatia.motivo;
                }
                if fatia.fim {
                    Passo::Fechou
                } else {
                    Passo::Segue
                }
            };
            let mut fechou = false;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    lida.cancelado = true;
                    break;
                }
                let peca = match aguardar(fluxo.next(), self.silencio, Some(cancel)).await {
                    Chegada::Silencio => return Err(Falha::Silencio { segundos: self.silencio.as_secs() }),
                    Chegada::Parado => {
                        lida.cancelado = true;
                        break;
                    }
                    Chegada::Peca(None) => break,
                    Chegada::Peca(Some(Err(e))) => return Err(Falha::Conexao(e.to_string())),
                    Chegada::Peca(Some(Ok(bytes))) => bytes,
                };
                pendente.extend_from_slice(&peca);
                while let Some(fim) = pendente.iter().position(|&b| b == b'\n') {
                    let linha: Vec<u8> = pendente.drain(..=fim).collect();
                    if absorver(&String::from_utf8_lossy(&linha)) == Passo::Fechou {
                        fechou = true;
                        break;
                    }
                }
                if fechou {
                    break;
                }
            }
            // A última linha nem sempre traz a quebra no fim — e num corpo sem
            // fluxo é a única.
            if !pendente.is_empty() && !lida.cancelado && !fechou {
                absorver(&String::from_utf8_lossy(&pendente));
            }
            Ok(lida)
        })?;
        if lida.cancelado || cancel.load(Ordering::Relaxed) {
            return Ok(Generation::cancelada(prompt.ids.len()));
        }
        if lida.texto.trim().is_empty() {
            return Err(Falha::Vazia);
        }
        // O tempo até o primeiro pedaço é o de ler o prompt; o que vem depois é
        // o de escrever. Sem pedaço nenhum não houve resposta a medir.
        let Some(primeira) = lida.primeira else {
            return Err(Falha::Vazia);
        };
        let (entrada, em_cache) = match lida.uso {
            // A entrada que o servidor contou manda sobre a régua quando ele a
            // contou; a que não contou é a que a régua já tinha medido.
            Some(u) if u.entrada > 0 => (u.entrada, u.em_cache.min(u.entrada)),
            _ => (prompt.ids.len(), 0),
        };
        let saida = match lida.uso {
            Some(u) if u.saida > 0 => u.saida,
            _ => estimar(&lida.texto),
        };
        let texto = lida.texto;
        let fim = Instant::now();
        Ok(Generation {
            text: texto,
            generated_tokens: saida,
            prompt_tokens: entrada,
            reused_tokens: em_cache,
            recorte_recusado: false,
            prompt_ms: primeira.duration_since(inicio).as_millis() as u64,
            decode_ms: fim.duration_since(primeira).as_millis() as u64,
            stop: lida.motivo.unwrap_or(StopReason::Eos),
        })
    }
}

/// Uma linha do fluxo de uma API de chat: absorvida, e o texto novo entregue a
/// quem mostra.
fn absorver_mensagem(
    linha: &str,
    anthropic: bool,
    lido: &mut api_chat::Acumulado,
    primeira: &mut Option<Instant>,
    emit: &mut dyn FnMut(Emission),
) {
    let Some(dado) = api_chat::dado_sse(linha) else {
        return;
    };
    let novo = if anthropic { lido.anthropic(dado) } else { lido.openai(dado) };
    if primeira.is_none() && (novo.is_some() || lido.tem_chamadas()) {
        *primeira = Some(Instant::now());
    }
    if let Some(texto) = novo {
        emit(Emission::Delta(texto));
    }
}

/// O que o fluxo deixou lido quando acabou.
#[derive(Default)]
struct Lida {
    texto: String,
    /// Quantos bytes de `texto` já foram entregues a quem escuta.
    mostrado: usize,
    motivo: Option<StopReason>,
    uso: Option<Uso>,
    primeira: Option<Instant>,
    cancelado: bool,
}

#[derive(PartialEq, Eq)]
enum Passo {
    Segue,
    Fechou,
}

impl Gerador for Remoto {
    fn janela(&self) -> usize {
        self.janela
    }

    /// Nenhum declarado: quem fecha a resposta é o token de fim do modelo, do
    /// lado do servidor. O laço do turno acrescenta o marcador de turno, e é
    /// ele — e só ele — que vai no pedido.
    fn paradas(&self) -> Vec<String> {
        Vec::new()
    }

    fn codificar(&self, texto: &str) -> Result<Vec<u32>> {
        match self.medida {
            Medida::Servidor => self
                .runtime
                .block_on(self.tokenizar(texto))
                .map_err(|falha| falha.em(&self.provedor.nome)),
            Medida::Estimada => Ok(vec![0; estimar(texto)]),
        }
    }

    fn conta_estimada(&self) -> bool {
        self.medida == Medida::Estimada
    }

    fn aceita_prefixo(&self) -> bool {
        !self.dialeto.por_mensagens()
    }

    fn gerar(
        &mut self,
        prompt: &Prompt,
        params: &SamplingParams,
        paradas: &[String],
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(Emission),
    ) -> Result<Generation> {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Generation::cancelada(prompt.ids.len()));
        }
        self.gerar_bruto(prompt, params, paradas, cancel, emit)
            .map_err(|falha| falha.em(&self.provedor.nome))
    }
}

/// Lê o corpo até acabar, até o teto ou até o servidor calar pelo prazo. O teto
/// existe porque o corpo vem de fora: uma mensagem de erro não precisa de uma
/// página inteira para ser lida. O prazo existe porque um corpo que parasse no
/// meio prenderia a espera para sempre.
async fn ler_ate(
    mut resposta: reqwest::Response,
    teto: usize,
    prazo: Duration,
) -> std::result::Result<Vec<u8>, String> {
    let mut corpo = Vec::new();
    while corpo.len() < teto {
        let peca = tokio::time::timeout(prazo, resposta.chunk())
            .await
            .map_err(|_| "o corpo parou de chegar".to_string())?;
        match peca {
            Ok(Some(peca)) => {
                let cabe = teto - corpo.len();
                corpo.extend_from_slice(&peca[..peca.len().min(cabe)]);
            }
            Ok(None) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(corpo)
}

/// A mensagem de erro no campo onde cada gramática a põe. Sem campo nenhum,
/// volta o texto cru e curto: a primeira linha de uma página de proxy diz mais
/// do que um erro sem causa.
fn mensagem_de_erro(corpo: &[u8]) -> String {
    let valor = serde_json::from_slice::<Value>(corpo).ok();
    let campo = valor.as_ref().and_then(|v| {
        ["/error/message", "/error", "/message", "/detail", "/title"]
            .iter()
            .find_map(|p| v.pointer(p).and_then(Value::as_str))
    });
    let texto = campo.map_or_else(|| String::from_utf8_lossy(corpo).to_string(), str::to_string);
    let texto = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    texto.chars().take(300).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta(nome: &str) -> PathBuf {
        let raiz =
            std::env::temp_dir().join(format!("aether-provedores-{}-{nome}", std::process::id()));
        // O nome carrega o pid, e o pid volta a ser entregue quando o processo morre:
        // sem tirar o arquivo do caminho, um teste herdaria o cadastro que a corrida de
        // antes deixou escrito, e a contagem de linhas deixaria de ser dele.
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).expect("pasta de teste");
        raiz.join(ARQUIVO)
    }

    fn provedor(id: &str) -> Provedor {
        Provedor {
            id: id.to_string(),
            nome: format!("provedor {id}"),
            base: "http://127.0.0.1:8080/v1".to_string(),
            modelo: "um-modelo".to_string(),
            contexto: 8_192,
            template: Template::Chatml,
            formato: Formato::Auto,
            chave_cifrada: None,
            chave_clara: None,
        }
    }

    /// As chaves que esta família escreve em tempo de execução. A paridade entre
    /// catálogos não alcança as montadas por nome de erro, e a régua é exatamente
    /// o id da função que as pede.
    const CHAVES: &[&str] = &[
        "erros.provedoresSemArquivo",
        "erros.provedorSemNome",
        "erros.provedorSemModelo",
        "erros.provedorUrlInvalida",
        "erros.provedorEsquema",
        "erros.provedorCredencialNaUrl",
        "erros.provedorUrlComConsulta",
        "erros.provedorContextoCurto",
        "erros.provedorContextoGrande",
        "erros.provedorTemplateVazio",
        "erros.provedorTemplateJinja",
        "erros.provedorIdAusente",
        "erros.provedorCliente",
        "erros.provedorResposta",
        "erros.provedorConexao",
        "erros.provedorSilencio",
        "erros.provedorRespostaVazia",
        "erros.provedorRespostaIlegivel",
        "erros.visaoSemProvedor",
        "erros.visaoFormato",
        "erros.visaoHttps",
        "erros.visaoImagemInvalida",
        "erros.visaoImagemTamanho",
        "erros.visaoCliente",
        "erros.visaoConexao",
        "erros.visaoRespostaGrande",
        "erros.visaoResposta",
        "erros.visaoRespostaIlegivel",
        "visao.perguntaPadrao",
    ];

    /// Um servidor HTTP de verdade em 127.0.0.1: uma resposta por conexão, na
    /// ordem em que o cliente pede. O que estas provas medem — a leitura linha a
    /// linha, os prazos, o Parar, a chave no cabeçalho — só existe do outro lado
    /// de um soquete, e nenhum `mock` de função responderia por um `hyper` real.
    mod servidor {
        use std::io::{Read, Write};
        use std::net::{Shutdown, TcpListener};
        use std::sync::mpsc;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(super) struct Pedido {
            /// A primeira linha do pedido: método e caminho.
            pub inicio: String,
            /// O cabeçalho `Authorization`, se veio.
            pub autorizacao: Option<String>,
            pub corpo: String,
        }

        pub(super) enum Resposta {
            /// Status e corpo, entregues inteiros.
            Corpo(u16, String),
            /// Corpo em duas partes, com `Transfer-Encoding: chunked`. A segunda
            /// só sai depois de `sinal` — o cliente tem de ter emitido a primeira
            /// antes de ela existir.
            EmDuasPartes { primeira: String, resto: String, sinal: mpsc::Receiver<()> },
            /// Cabeçalho e mais nada: a conexão fica aberta e muda.
            Silencio,
            /// Nem o cabeçalho sai: o servidor aceitou o pedido e ainda não
            /// respondeu nada — a espera que acontece antes do primeiro byte.
            Muda,
            /// Uma linha de fluxo sem a quebra que a fecha, e depois silêncio:
            /// o que chegou está pela metade e ainda não é linha lida.
            PedaçoEMuda(String),
            /// O cabeçalho de um erro e mais nada: o corpo anunciado nunca
            /// chega, e é a mensagem de erro que ficou presa na rede.
            CabecalhoEMudo(u16),
            /// O cabeçalho e depois silêncio eterno: o cliente tem de cortar
            /// pelo prazo, porque o servidor nunca fecha.
            CabecalhoInfinito(u16),
        }

        pub(super) struct Servidor {
            pub base: String,
            pub pedidos: Arc<Mutex<Vec<Pedido>>>,
        }

        impl Servidor {
            pub fn novo(respostas: Vec<Resposta>) -> Self {
                let listener = TcpListener::bind("127.0.0.1:0").expect("porta local livre");
                let porta = listener.local_addr().expect("endereço").port();
                let pedidos = Arc::new(Mutex::new(Vec::new()));
                std::thread::spawn({
                    let pedidos = Arc::clone(&pedidos);
                    move || atender(listener, respostas, pedidos)
                });
                Servidor { base: format!("http://127.0.0.1:{porta}"), pedidos }
            }
        }

        fn atender(listener: TcpListener, script: Vec<Resposta>, pedidos: Arc<Mutex<Vec<Pedido>>>) {
            for resposta in script {
                let Ok((mut socket, _)) = listener.accept() else { return };
                let Some(pedido) = ler_pedido(&mut socket) else { continue };
                pedidos.lock().expect("sem envenenamento").push(pedido);
                match resposta {
                    Resposta::Corpo(status, corpo) => {
                        let _ = socket.write_all(cabecalho(status, Some(corpo.len())).as_bytes());
                        let _ = socket.write_all(corpo.as_bytes());
                    }
                    Resposta::EmDuasPartes { primeira, resto, sinal } => {
                        let _ = socket.write_all(cabecalho(200, None).as_bytes());
                        let _ = socket.write_all(format!("{:X}\r\n{primeira}\r\n", primeira.len()).as_bytes());
                        let _ = socket.flush();
                        // Cinco segundos é folga, não espera: um cliente que
                        // segurasse tudo até o fim deixaria o teste ver que sim.
                        let _ = sinal.recv_timeout(Duration::from_secs(5));
                        let _ = socket.write_all(format!("{:X}\r\n{resto}\r\n0\r\n\r\n", resto.len()).as_bytes());
                    }
                    Resposta::Silencio => {
                        let _ = socket.write_all(cabecalho(200, None).as_bytes());
                        std::thread::sleep(Duration::from_secs(4));
                    }
                    Resposta::Muda => {
                        std::thread::sleep(Duration::from_secs(4));
                    }
                    Resposta::PedaçoEMuda(primeira) => {
                        let _ = socket.write_all(cabecalho(200, None).as_bytes());
                        let _ = socket.write_all(
                            format!("{:X}\r\n{primeira}\r\n", primeira.len()).as_bytes(),
                        );
                        let _ = socket.flush();
                        std::thread::sleep(Duration::from_secs(4));
                    }
                    Resposta::CabecalhoEMudo(status) => {
                        let _ = socket.write_all(cabecalho(status, Some(4096)).as_bytes());
                        let _ = socket.flush();
                        std::thread::sleep(Duration::from_secs(4));
                    }
                    Resposta::CabecalhoInfinito(status) => {
                        let _ = socket.write_all(cabecalho(status, Some(4096)).as_bytes());
                        let _ = socket.flush();
                        loop {
                            std::thread::sleep(Duration::from_secs(60));
                        }
                    }
                }
                let _ = socket.flush();
                let _ = socket.shutdown(Shutdown::Write);
            }
        }

        fn cabecalho(status: u16, tamanho: Option<usize>) -> String {
            let motivo = match status {
                200 => "OK",
                401 => "Unauthorized",
                404 => "Not Found",
                _ => "Error",
            };
            let comprimento = match tamanho {
                Some(n) => format!("Content-Length: {n}\r\n"),
                None => "Transfer-Encoding: chunked\r\n".to_string(),
            };
            format!(
                "HTTP/1.1 {status} {motivo}\r\nContent-Type: application/json\r\n{comprimento}Connection: close\r\n\r\n"
            )
        }

        /// O pedido inteiro: a linha de comando, o cabeçalho de autorização e o
        /// corpo do tamanho anunciado.
        fn ler_pedido(socket: &mut std::net::TcpStream) -> Option<Pedido> {
            let mut bruto = Vec::new();
            let mut byte = [0u8; 1];
            while bruto.len() < 64 * 1024 {
                match socket.read(&mut byte) {
                    Ok(0) | Err(_) => return None,
                    Ok(_) => {
                        bruto.push(byte[0]);
                        if bruto.ends_with(b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let texto = String::from_utf8_lossy(&bruto).to_string();
            let cabeçalhos: Vec<(String, String)> = texto
                .lines()
                .skip(1)
                .filter_map(|l| l.split_once(':'))
                .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
                .collect();
            let campo = |nome: &str| {
                cabeçalhos.iter().find(|(n, _)| n == nome).map(|(_, v)| v.clone())
            };
            let tamanho: usize = campo("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut corpo = vec![0u8; tamanho];
            let mut lidos = 0;
            while lidos < tamanho {
                match socket.read(&mut corpo[lidos..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => lidos += n,
                }
            }
            Some(Pedido {
                inicio: texto.lines().next().unwrap_or("").to_string(),
                autorizacao: campo("authorization"),
                corpo: String::from_utf8_lossy(&corpo).to_string(),
            })
        }
    }

    /// O provedor apontado para o servidor de teste, com o cliente já ouvindo o
    /// que o servidor fala — como acontece no turno, antes do primeiro token.
    fn remoto(
        respostas: Vec<servidor::Resposta>,
        chave: Option<&str>,
    ) -> (Remoto, servidor::Servidor) {
        let servidor = servidor::Servidor::novo(respostas);
        let mut p = provedor("ao-vivo");
        p.base = servidor.base.clone();
        p.chave_clara = chave.map(str::to_string);
        // A chave clara só vale até o cadastro: daqui em diante ela é o que o
        // cofre devolve, e é ele que o cliente abre.
        p.chave_cifrada = match chave {
            Some(clara) => Some(crate::bancos::sigilo::cifrar(clara).expect("cifra")),
            None => None,
        };
        let remoto = Remoto::novo(p).expect("o servidor de teste aceita a conexão");
        (remoto, servidor)
    }

    fn prompt() -> Prompt {
        Prompt {
            texto: "<|im_start|>user\noi<|im_end|>\n<|im_start|>assistant\n".to_string(),
            ids: vec![0; 9],
        }
    }

    fn amostra() -> SamplingParams {
        SamplingParams { max_tokens: 64, ..SamplingParams::default() }
    }

    fn sem_cancelar() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// Levanta a bandeira do Parar depois de `espera`, noutra thread — como
    /// faz a tela, no meio de uma geração que não acabou.
    fn parar_em(cancel: &Arc<AtomicBool>, espera: Duration) {
        let cancel = Arc::clone(cancel);
        std::thread::spawn(move || {
            std::thread::sleep(espera);
            cancel.store(true, Ordering::Relaxed);
        });
    }

    #[test]
    fn o_servidor_nativo_do_llama_cpp_e_lido_em_fluxo_e_em_conta_do_servidor() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (mut remoto, servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, r#"{"default_generation_settings":{"n_ctx":4096}}"#.into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[5,6,7,8]}"#.into()),
                servidor::Resposta::EmDuasPartes {
                    primeira: "data: {\"content\":\"Olá\",\"stop\":false}\n\n".to_string(),
                    resto: "data: {\"content\":\", mundo\",\"stop\":true,\"stop_type\":\"eos\",\"tokens_evaluated\":7,\"tokens_cached\":5,\"timings\":{\"predicted_n\":2}}\n\n".to_string(),
                    sinal: rx,
                },
            ],
            Some("segredo-de-teste"),
        );
        assert_eq!(remoto.dialeto(), Dialeto::LlamaCpp);
        assert_eq!(remoto.medida(), Medida::Servidor);
        assert_eq!(remoto.janela(), 4096, "a janela do servidor é menor que a cadastrada");
        assert_eq!(remoto.janela_servidor(), Some(4096));
        assert!(!remoto.conta_estimada(), "com tokenizer a conta é do servidor");
        assert_eq!(remoto.codificar("qualquer texto").expect("tokeniza"), vec![5, 6, 7, 8]);

        let deltas = std::cell::RefCell::new(Vec::new());
        let tx = std::cell::RefCell::new(Some(tx));
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &["<|im_end|>".to_string()], &sem_cancelar(), &mut |emission| {
            if let Emission::Delta(texto) = emission {
                // Avisa o servidor de que a primeira parte já foi entregue: é
                // assim que ele sabe quando soltar a segunda.
                if let Some(tx) = tx.borrow_mut().take() {
                    let _ = tx.send(());
                }
                deltas.borrow_mut().push(texto);
            }
        }).expect("gera");
        assert_eq!(gerada.text, "Olá, mundo");
        assert_eq!(gerada.stop, StopReason::Eos);
        assert_eq!((gerada.prompt_tokens, gerada.reused_tokens, gerada.generated_tokens), (7, 5, 2));
        assert_eq!(*deltas.borrow(), vec!["Olá", ", mundo"], "cada pedaço sai quando chega");

        let pedidos = servidor.pedidos.lock().expect("sem envenenamento").clone();
        assert_eq!(pedidos.len(), 4, "duas sondas, a medida do prompt e a geração");
        let medida: Value = serde_json::from_str(&pedidos[2].corpo).expect("JSON");
        assert_eq!(medida["content"], "qualquer texto", "a régua mede o texto, e não outro");
        assert_eq!(medida["add_special"], false, "o template já traz os tokens especiais");
        let pedido = &pedidos[3];
        assert!(pedido.inicio.starts_with("POST /completion "), "{}", pedido.inicio);
        assert_eq!(pedido.autorizacao.as_deref(), Some("Bearer segredo-de-teste"), "a chave viaja no cabeçalho");
        let corpo: Value = serde_json::from_str(&pedido.corpo).expect("JSON");
        assert_eq!(corpo["n_predict"], 64, "o servidor nativo lê n_predict, não max_tokens");
        assert!(corpo.get("max_tokens").is_none(), "{corpo}");
        assert_eq!(corpo["cache_prompt"], true);
        assert_eq!(corpo["stream"], true);
        assert_eq!(corpo["stop"], serde_json::json!(["<|im_end|>"]));
        assert_eq!(corpo["prompt"], prompt().texto, "o que vai é o que a régua mediu");
        assert_eq!(corpo["model"], "um-modelo");
    }

    #[test]
    fn o_servidor_da_forma_openai_e_lido_sem_tokenizer() {
        let (mut remoto, servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(404, r#"{"error":"Not Found"}"#.into()),
                servidor::Resposta::Corpo(
                    200,
                    concat!(
                        "data: {\"choices\":[{\"text\":\"Bom\",\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"text\":\" dia\",\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":2,\"prompt_tokens_details\":{\"cached_tokens\":4}}}\n\n",
                        "data: [DONE]\n\n"
                    )
                    .to_string(),
                ),
            ],
            None,
        );
        assert_eq!(remoto.dialeto(), Dialeto::Openai);
        assert_eq!(remoto.medida(), Medida::Estimada);
        assert_eq!(remoto.janela(), 8_192, "sem o servidor dizendo, vale o que foi cadastrado");
        assert!(remoto.conta_estimada());
        assert_eq!(remoto.codificar("abcd").expect("estima").len(), 1);

        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &["<|im_end|>".to_string()], &sem_cancelar(), &mut |_| {})
            .expect("gera");
        assert_eq!(gerada.text, "Bom dia");
        assert_eq!(gerada.stop, StopReason::Eos);
        assert_eq!((gerada.prompt_tokens, gerada.reused_tokens, gerada.generated_tokens), (11, 4, 2));

        let pedidos = servidor.pedidos.lock().expect("sem envenenamento").clone();
        assert_eq!(pedidos.len(), 2, "quem não tem /props não é sondado duas vezes");
        assert!(pedidos[1].inicio.starts_with("POST /completions "), "{}", pedidos[1].inicio);
        assert_eq!(pedidos[1].autorizacao, None, "sem chave não há cabeçalho");
        let corpo: Value = serde_json::from_str(&pedidos[1].corpo).expect("JSON");
        assert_eq!(corpo["max_tokens"], 64);
        assert!(corpo.get("n_predict").is_none(), "{corpo}");
        assert_eq!(corpo["stream_options"]["include_usage"], true);
    }

    /// O marcador de turno chega partido no meio de dois pedaços — é assim que
    /// um token especial sai de um fluxo. A metade pendurada fica retida, e o
    /// que vem depois do marcador é o modelo falando além da resposta.
    #[test]
    fn a_parada_no_meio_do_pedaço_corta_o_que_vem_depois() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::EmDuasPartes {
                    primeira: "data: {\"content\":\"resposta <|im_\",\"stop\":false}\n\n".to_string(),
                    resto: "data: {\"content\":\"end|> e o resto depois\",\"stop\":true,\"stop_type\":\"word\"}\n\n".to_string(),
                    sinal: rx,
                },
            ],
            None,
        );
        let deltas = std::cell::RefCell::new(Vec::new());
        let tx = std::cell::RefCell::new(Some(tx));
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &["<|im_end|>".to_string()], &sem_cancelar(), &mut |emission| {
            if let Emission::Delta(texto) = emission {
                if let Some(tx) = tx.borrow_mut().take() {
                    let _ = tx.send(());
                }
                deltas.borrow_mut().push(texto);
            }
        }).expect("gera");
        assert_eq!(gerada.text, "resposta ");
        assert_eq!(gerada.stop, StopReason::StopSequence);
        assert_eq!(*deltas.borrow(), vec!["resposta "], "a tela nunca recebe o marcador pela metade");
        assert_eq!(gerada.prompt_tokens, 9, "sem a conta do servidor vale o que a régua mediu");
    }

    #[test]
    fn o_corpo_sem_fluxo_e_lido_inteiro() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(404, String::new()),
                servidor::Resposta::Corpo(
                    200,
                    r#"{"content":" inteiro","stop":true,"stop_type":"limit","tokens_evaluated":3,"tokens_cached":0,"timings":{"predicted_n":1}}"#.to_string(),
                ),
            ],
            None,
        );
        assert_eq!(remoto.medida(), Medida::Estimada, "servidor sem /tokenize deixa a régua estimando");
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &["<|im_end|>".to_string()], &sem_cancelar(), &mut |_| {})
            .expect("gera");
        assert_eq!(gerada.text, " inteiro");
        assert_eq!(gerada.stop, StopReason::MaxTokens);
        assert_eq!((gerada.prompt_tokens, gerada.generated_tokens), (3, 1));
    }

    /// A janela cadastrada maior que a do servidor é a conversa que estoura no
    /// meio da resposta; menor, é folga que ninguém precisa confiscar.
    #[test]
    fn a_janela_do_servidor_manda_só_quando_e_menor() {
        let (menor, _s) = remoto(
            vec![
                servidor::Resposta::Corpo(200, r#"{"default_generation_settings":{"n_ctx":32768}}"#.into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
            ],
            None,
        );
        assert_eq!(menor.janela(), 8_192, "o cadastrado é o limite: o servidor só corta");
        assert_eq!(menor.janela_servidor(), Some(32_768));
    }

    #[test]
    fn o_que_o_servidor_responde_de_errado_volta_com_o_codigo_e_a_mensagem() {
        let (remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Corpo(
                    401,
                    r#"{"error":{"code":401,"message":"Incorrect API key","type":"unauthorized_error"}}"#.into(),
                ),
            ],
            None,
        );
        let falha = remoto
            .gerar_bruto(&prompt(), &amostra(), &[], &sem_cancelar(), &mut |_| {})
            .expect_err("um 401 não é resposta");
        assert_eq!(
            falha,
            Falha::Resposta { codigo: 401, mensagem: "Incorrect API key".to_string() }
        );
    }

    /// Um serviço que devolvesse a chave recebida no texto do erro a pôria num
    /// cartão da tela. A chave não atravessa o IPC por nenhum caminho.
    #[test]
    fn a_chave_nunca_aparece_no_texto_do_erro() {
        let (remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Corpo(500, r#"{"error":{"message":"rejected key segredo-de-teste"}}"#.into()),
            ],
            Some("segredo-de-teste"),
        );
        let Falha::Resposta { codigo, mensagem } = remoto
            .gerar_bruto(&prompt(), &amostra(), &[], &sem_cancelar(), &mut |_| {})
            .expect_err("um 500 não é resposta")
        else {
            panic!("era um erro de resposta");
        };
        assert_eq!(codigo, 500);
        assert!(!mensagem.contains("segredo-de-teste"), "{mensagem}");
        assert!(mensagem.contains("•••"), "a mensagem do servidor foi apagada: {mensagem}");
    }

    #[test]
    fn o_silencio_do_servidor_vira_erro_dito() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Silencio,
            ],
            None,
        );
        remoto.silencio = Duration::from_millis(300);
        let inicio = Instant::now();
        let falha = remoto
            .gerar_bruto(&prompt(), &amostra(), &[], &sem_cancelar(), &mut |_| {})
            .expect_err("silêncio não é resposta");
        assert_eq!(falha, Falha::Silencio { segundos: 0 });
        assert!(inicio.elapsed() < Duration::from_secs(3), "o prazo é o que corta");
    }

    /// O Parar não espera o prazo: com o servidor calado por quatro segundos e o
    /// prazo de silêncio em trinta, só o Parar devolve o controle em meio segundo.
    #[test]
    fn o_parar_corta_a_leitura_sem_esperar_o_servidor() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Silencio,
            ],
            None,
        );
        remoto.silencio = Duration::from_secs(30);
        let cancel = Arc::new(AtomicBool::new(false));
        parar_em(&cancel, Duration::from_millis(300));
        let inicio = Instant::now();
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &[], &cancel, &mut |_| {})
            .expect("parar não é erro");
        assert_eq!(gerada.stop, StopReason::Cancelled);
        assert!(gerada.text.is_empty());
        assert!(inicio.elapsed() < Duration::from_secs(3), "esperou o servidor: {:?}", inicio.elapsed());
    }

    /// O Parar antes do primeiro cabeçalho: o pedido já foi embora e o servidor
    /// ainda não disse nada. Uma espera de cabeçalho sem o Parar prenderia a
    /// pessoa pelo prazo de silêncio inteiro, com a tela parada no início.
    #[test]
    fn o_parar_antes_do_cabecalho_também_não_espera_o_servidor() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Muda,
            ],
            None,
        );
        remoto.silencio = Duration::from_secs(30);
        let cancel = Arc::new(AtomicBool::new(false));
        parar_em(&cancel, Duration::from_millis(300));
        let inicio = Instant::now();
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &[], &cancel, &mut |_| {})
            .expect("parar não é erro");
        assert_eq!(gerada.stop, StopReason::Cancelled);
        assert!(gerada.text.is_empty());
        assert!(inicio.elapsed() < Duration::from_secs(3), "esperou o servidor: {:?}", inicio.elapsed());
    }

    /// Depois do Parar não sai mais nada — nem a linha que estava pela metade
    /// quando ele chegou. Ela ficaria para o fim da leitura, e o fim da leitura
    /// é justamente o que o Parar antecipou.
    #[test]
    fn depois_do_parar_não_sai_nem_a_linha_pela_metade() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::PedaçoEMuda("data: {\"content\":\"tarde\"}".to_string()),
            ],
            None,
        );
        remoto.silencio = Duration::from_secs(30);
        let cancel = Arc::new(AtomicBool::new(false));
        parar_em(&cancel, Duration::from_millis(300));
        let deltas = std::cell::RefCell::new(Vec::new());
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &[], &cancel, &mut |emission| {
            if let Emission::Delta(texto) = emission {
                deltas.borrow_mut().push(texto);
            }
        })
        .expect("parar não é erro");
        assert_eq!(gerada.stop, StopReason::Cancelled);
        assert!(gerada.text.is_empty());
        assert!(deltas.borrow().is_empty(), "{:?}", deltas.borrow());
    }

    /// A mensagem de erro do servidor é um corpo como outro qualquer: um que
    /// parasse no meio prenderia a pessoa sem prazo — e sem resposta, porque o
    /// erro só é dito depois de lido.
    #[test]
    fn o_corpo_de_erro_que_para_no_meio_não_prende_a_espera() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::CabecalhoEMudo(500),
            ],
            None,
        );
        remoto.silencio = Duration::from_millis(300);
        let inicio = Instant::now();
        let falha = remoto
            .gerar_bruto(&prompt(), &amostra(), &[], &sem_cancelar(), &mut |_| {})
            .expect_err("um 500 não é resposta");
        assert_eq!(
            falha,
            Falha::Resposta { codigo: 500, mensagem: String::new() },
            "sem a mensagem, o código ainda é a verdade"
        );
        assert!(inicio.elapsed() < Duration::from_secs(3), "esperou o servidor: {:?}", inicio.elapsed());
    }

    /// O Parar durante a mensagem de erro é Parar: não vira o erro do servidor,
    /// porque a pessoa desistiu antes de ele ser lido.
    #[test]
    fn o_parar_durante_a_mensagem_de_erro_é_parar() {
        let (mut remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::CabecalhoEMudo(500),
            ],
            None,
        );
        remoto.silencio = Duration::from_secs(30);
        let cancel = Arc::new(AtomicBool::new(false));
        parar_em(&cancel, Duration::from_millis(300));
        let inicio = Instant::now();
        let gerada = Gerador::gerar(&mut remoto, &prompt(), &amostra(), &[], &cancel, &mut |_| {})
            .expect("parar não é erro");
        assert_eq!(gerada.stop, StopReason::Cancelled);
        assert!(inicio.elapsed() < Duration::from_secs(3), "esperou o servidor: {:?}", inicio.elapsed());
    }

    /// A medida do prompt também é um corpo vindo pela rede: um que parasse no
    /// meio prenderia a régua esperando uma lista de tokens que não vem.
    #[test]
    fn a_medida_cujo_corpo_para_no_meio_vira_erro_e_não_espera() {
        let (remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::CabecalhoInfinito(200),
            ],
            None,
        );
        let inicio = Instant::now();
        let falha = remoto.codificar("texto").expect_err("medida sem corpo não é medida");
        assert!(falha.to_string().contains("provedor ao-vivo"), "{falha}");
        assert!(inicio.elapsed() < Duration::from_secs(12), "esperou o servidor: {:?}", inicio.elapsed());
    }

    #[test]
    fn a_resposta_de_sucesso_sem_texto_nao_e_resposta_em_branco() {
        let (remoto, _servidor) = remoto(
            vec![
                servidor::Resposta::Corpo(200, "{}".into()),
                servidor::Resposta::Corpo(200, r#"{"tokens":[1]}"#.into()),
                servidor::Resposta::Corpo(200, r#"{"content":"","stop":true,"stop_type":"eos"}"#.into()),
            ],
            None,
        );
        let falha = remoto
            .gerar_bruto(&prompt(), &amostra(), &[], &sem_cancelar(), &mut |_| {})
            .expect_err("sem texto não há resposta");
        assert_eq!(falha, Falha::Vazia);
    }

    #[test]
    fn um_servidor_fora_do_ar_falha_antes_de_mexer_na_conversa() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("porta");
        let mut p = provedor("fora");
        p.base = format!("http://127.0.0.1:{}", listener.local_addr().expect("endereço").port());
        drop(listener);
        let erro = Remoto::novo(p).expect_err("sem servidor não há cliente");
        assert!(erro.to_string().contains("provedor fora"), "o erro não nomeia o serviço: {erro}");
    }

    #[test]
    fn uma_linha_do_fluxo_abre_nas_duas_gramaticas() {
        let nativa = fatiar(r#"data:{"content":"a","stop":true,"stop_type":"word","stopping_word":"fim"}"#)
            .expect("o data: sem espaço é linha de dados");
        assert_eq!(nativa.texto.as_deref(), Some("a"));
        assert_eq!(nativa.motivo, Some(StopReason::StopSequence));
        assert!(nativa.fim);

        let aberta = fatiar("data: {\"choices\":[{\"text\":\"b\",\"finish_reason\":\"length\"}]}")
            .expect("linha de dados");
        assert_eq!(aberta.texto.as_deref(), Some("b"));
        assert_eq!(aberta.motivo, Some(StopReason::MaxTokens));
        assert!(!aberta.fim);

        assert_eq!(fatiar("data: [DONE]"), Some(Fatia { fim: true, ..Fatia::default() }));
        assert_eq!(fatiar(": keep-alive"), None, "comentário não é dado");
        assert_eq!(fatiar("event: message"), None);
        assert_eq!(fatiar("data: "), None);
        assert_eq!(fatiar("data: [1, 2]"), None, "o que não é objeto não é resposta");

        // O contexto do servidor cheio chega com o `limit` do teto de tokens: sem
        // o `truncated` na frente, a resposta cortada pareceria completa.
        let estourada = fatiar(r#"data: {"content":"fim de","stop":true,"stop_type":"limit","truncated":true}"#)
            .expect("linha de dados");
        assert_eq!(estourada.motivo, Some(StopReason::ContextFull));
    }

    /// O último pedaço de texto chega na mesma linha da conta: devolver só a
    /// conta era o que fazia a última palavra sumir da resposta.
    #[test]
    fn a_linha_final_traz_o_texto_e_a_conta_juntos() {
        let fatia = fatiar(
            "data: {\"choices\":[{\"text\":\"fim\",\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":3}}",
        ).expect("linha de dados");
        assert_eq!(fatia.texto.as_deref(), Some("fim"));
        assert_eq!(fatia.uso, Some(Uso { entrada: 9, saida: 3, em_cache: 0 }));
        assert_eq!(fatia.motivo, Some(StopReason::Eos));
    }

    #[test]
    fn o_corpo_do_pedido_traz_so_o_que_a_gramatica_le() {
        let p = provedor("corpo");
        let paradas = vec!["<|im_end|>".to_string()];
        let nativo = corpo(&p, "prompt", &amostra(), &paradas, Dialeto::LlamaCpp);
        assert_eq!(nativo["n_predict"], 64);
        assert_eq!(nativo["cache_prompt"], true);
        assert_eq!(nativo["top_k"], 40);
        assert!(nativo.get("max_tokens").is_none() && nativo.get("stream_options").is_none(), "{nativo}");

        let aberto = corpo(&p, "prompt", &amostra(), &paradas, Dialeto::Openai);
        assert_eq!(aberto["max_tokens"], 64);
        assert!(aberto.get("n_predict").is_none() && aberto.get("top_k").is_none(), "{aberto}");
        assert_eq!(aberto["temperature"], nativo["temperature"]);
    }

    #[test]
    fn a_mensagem_de_erro_e_lida_no_campo_de_cada_gramatica() {
        assert_eq!(mensagem_de_erro(r#"{"error":{"message":"chave inválida"}}"#.as_bytes()), "chave inválida");
        assert_eq!(mensagem_de_erro(br#"{"error":"sem modelo carregado"}"#), "sem modelo carregado");
        assert_eq!(mensagem_de_erro(br#"{"message":"contexto   excedido"}"#), "contexto excedido");
        assert_eq!(mensagem_de_erro(b"<html>502 Bad Gateway</html>"), "<html>502 Bad Gateway</html>");
        assert_eq!(mensagem_de_erro(&[0xff, 0xfe, 0xfd]), "\u{fffd}\u{fffd}\u{fffd}");
    }

    #[test]
    fn toda_chave_do_provedor_tem_texto_em_todo_idioma() {
        for chave in CHAVES {
            assert!(crate::idiomas::tem_texto(chave), "{chave} apareceria na tela como chave");
        }
    }

    #[test]
    fn visao_recusa_mime_nao_suportado() {
        assert!(descrever_imagem("aGVsbG8=", "text/plain", "").is_err());
    }

    #[test]
    fn um_cadastro_que_nunca_foi_escrito_e_só_o_local() {
        let caminho = pasta("vazio");
        let _ = std::fs::remove_file(&caminho);
        let (ajustes, ilegiveis) = carregar(&caminho);
        assert_eq!(ilegiveis, 0, "arquivo ausente não é arquivo torto");
        assert!(ajustes.provedores.is_empty());
        assert_eq!(ajustes.ativo, LOCAL);
        assert_eq!(ajustes.escolha(), Fonte::Local);
    }

    #[test]
    fn o_que_e_salvo_e_o_que_volta() {
        let caminho = pasta("volta");
        let mut um = provedor("a");
        um.template = Template::Jinja { fonte: "{{ messages[0].content }}".to_string() };
        let ajustes = Ajustes { provedores: vec![um.clone()], ativo: "a".to_string() };
        salvar(&caminho, &ajustes).expect("salva");
        let (volta, ilegiveis) = carregar(&caminho);
        assert_eq!(ilegiveis, 0, "{volta:?}");
        assert_eq!(volta.provedores.len(), 1);
        assert_eq!(volta.provedores[0], um, "o que entrou torto saiu diferente");
        assert_eq!(volta.ativo, "a");
        assert_eq!(volta.escolha(), Fonte::Remoto(&volta.provedores[0]));
    }

    #[test]
    fn a_chave_digitada_sai_cifrada_do_arquivo() {
        let caminho = pasta("cofre");
        let segredo = "sk-uma-chave-de-teste-que-nao-deve-aparecer";
        let mut novo = provedor("k");
        novo.chave_clara = Some(segredo.to_string());
        upsert(&caminho, novo, false).expect("entra");
        let bruto = std::fs::read_to_string(&caminho).expect("lido");
        assert!(!bruto.contains(segredo), "a chave dormiu em claro no arquivo");
        assert!(bruto.contains("chaveCifrada"), "{bruto}");
        let (ajustes, _) = carregar(&caminho);
        assert_eq!(ajustes.provedores[0].chave_cifrada.as_deref().map(|c| c.is_empty()), Some(false));
        assert_eq!(
            ajustes.provedores[0].chave().expect("abre"),
            Some(segredo.to_string()),
            "a cifra não volta no texto que entrou"
        );
    }

    #[test]
    fn a_vista_devolve_tem_chave_e_nao_a_chave() {
        let mut com = provedor("c");
        com.chave_cifrada = Some("YWJjZA==".to_string());
        let vista = com.para_tela(512);
        assert!(vista.tem_chave);
        let json = serde_json::to_string(&vista).expect("serializa");
        assert!(!json.contains("YWJjZA=="), "{json}");
        assert!(!json.contains("chaveCifrada"), "{json}");
        assert!(!provedor("s").para_tela(512).tem_chave, "sem cifra a tela diria que tem");
    }

    #[test]
    fn a_lista_torta_fica_de_fora_e_e_contada() {
        let caminho = pasta("torta");
        std::fs::write(
            &caminho,
            r#"{"ativo":"a","provedores":[{"id":"a","nome":"bom","base":"http://127.0.0.1:1/v1","modelo":"m","contexto":4096},{"id":"","nome":"sem id"},{"nome":"sem id nem nada"}]}"#,
        )
        .expect("escreve");
        let (ajustes, ilegiveis) = carregar(&caminho);
        assert_eq!(ajustes.provedores.len(), 1, "{ajustes:?}");
        assert_eq!(ilegiveis, 2, "entrada que saiu sem ser contada é cadastro perdido");
    }

    #[test]
    fn o_json_que_nao_e_cadastro_vai_inteiro_para_o_censo() {
        let caminho = pasta("nao-lista");
        std::fs::write(&caminho, "[]").expect("escreve");
        let (ajustes, ilegiveis) = carregar(&caminho);
        assert_eq!((ajustes.provedores.len(), ajustes.ativo.as_str(), ilegiveis), (0, LOCAL, 1));
    }

    #[test]
    fn um_cadastro_antigo_sem_o_ativo_abre_com_a_placa() {
        let caminho = pasta("antigo");
        std::fs::write(
            &caminho,
            r#"{"provedores":[{"id":"a","nome":"a","base":"http://127.0.0.1:1/v1","modelo":"m","contexto":4096,"template":{"tipo":"chatml"}}]}"#,
        )
        .expect("escreve");
        let (ajustes, ilegiveis) = carregar(&caminho);
        assert_eq!(ilegiveis, 0, "a entrada antiga é legível: {ajustes:?}");
        assert_eq!(ajustes.ativo, LOCAL, "arquivo sem a escolha não pode escolher nada");
    }

    #[test]
    fn o_endereco_torto_e_recusado_pelo_caso() {
        let casos: Vec<(&str, Recusa)> = vec![
            ("http://", Recusa::Url { base: "http://".to_string() }),
            ("127.0.0.1:8080", Recusa::Url { base: "127.0.0.1:8080".to_string() }),
            ("https://", Recusa::Url { base: "https://".to_string() }),
            ("ftp://host/v1", Recusa::Esquema { esquema: "ftp".to_string() }),
            ("file:///c:/pesos", Recusa::Esquema { esquema: "file".to_string() }),
            (
                "http://user:senha@host/v1",
                Recusa::Credencial,
            ),
            ("http://host/v1?chave=abc", Recusa::Consulta),
            ("http://host/v1#fim", Recusa::Consulta),
        ];
        for (base, esperado) in casos {
            let mut p = provedor("t");
            p.base = base.to_string();
            let motivo = p.motivo().expect_err(&format!("{base} passou sem recusar"));
            assert_eq!(motivo, esperado, "{base}");
            assert!(
                crate::idiomas::tem_texto(motivo.chave()),
                "{} é caso sem texto",
                motivo.chave()
            );
            assert!(!motivo.texto().is_empty(), "recusa muda seria a tela em branco");
        }

        let sem_nome = Provedor { nome: " ".to_string(), ..provedor("n") };
        assert_eq!(sem_nome.motivo(), Err(Recusa::SemNome));
        let sem_modelo = Provedor { modelo: "".to_string(), ..provedor("m") };
        assert_eq!(sem_modelo.motivo(), Err(Recusa::SemModelo { nome: "provedor m".to_string() }));
    }

    #[test]
    fn o_modelo_e_a_janela_sao_obrigatorios() {
        let mut sem_modelo = provedor("m");
        sem_modelo.modelo = "  ".to_string();
        assert!(sem_modelo.motivo().is_err(), "modelo vazio passaria no pedido");

        let mut curta = provedor("c");
        curta.contexto = CONTEXTO_MINIMO - 1;
        assert_eq!(
            curta.motivo(),
            Err(Recusa::ContextoCurto { minimo: CONTEXTO_MINIMO, contexto: CONTEXTO_MINIMO - 1 }),
            "uma janela menor que o prompt fixo não mede nada"
        );

        let mut grande = provedor("g");
        grande.contexto = CONTEXTO_MAXIMO + 1;
        assert_eq!(
            grande.motivo(),
            Err(Recusa::ContextoGrande { maximo: CONTEXTO_MAXIMO, contexto: CONTEXTO_MAXIMO + 1 }),
            "um zero a mais a mais seria a régua inventada"
        );
        assert_eq!(provedor("ok").contexto, 8_192);
        assert_eq!(provedor("ok").motivo(), Ok(()), "a peça válida de referência recusou");
    }

    #[test]
    fn o_jinja_colado_e_compilado_na_entrada() {
        let mut p = provedor("j");
        p.template = Template::Jinja { fonte: "   ".to_string() };
        assert_eq!(p.motivo(), Err(Recusa::TemplateVazio), "template vazio é o prompt por sorte");
        p.template = Template::Jinja { fonte: "{% for x in %}".to_string() };
        let Err(Recusa::Template { motivo }) = p.motivo() else {
            panic!("jinja torto passou: {:?}", p.motivo());
        };
        assert!(!motivo.is_empty(), "recusa sem o motivo do compilador: {motivo}");
        p.template = Template::Jinja { fonte: "{{ messages[0].role }}".to_string() };
        assert_eq!(p.motivo(), Ok(()), "jinja válido recusado");
        assert_eq!(Template::default(), Template::Chatml, "o padrão de um cadastro novo");
        assert_eq!(p.template.em_palavra(), "jinja", "a palavra da máquina é o que a tela lê");
    }

    #[test]
    fn a_rota_junta_a_base_sem_duplicar_a_barra() {
        for base in ["http://127.0.0.1:8080", "http://127.0.0.1:8080/", "http://127.0.0.1:8080/v1/"]
        {
            let mut p = provedor("r");
            p.base = base.to_string();
            let url = p.rota("/completion");
            let esperado = format!("{}/completion", base.trim_end_matches('/'));
            assert_eq!(url, esperado, "a base {base} virou outro endereço");
            // Uma só barra depois do host: o esquema tem a dele, e é fora dela que
            // o `//` do erro mora.
            assert!(!url["http://".len()..].contains("//"), "{url}");
        }
    }

    #[test]
    fn escolher_um_id_fora_da_lista_volta_para_a_placa() {
        let caminho = pasta("orfao");
        upsert(&caminho, provedor("a"), true).expect("entra e é escolhido");
        let (antes, _) = carregar(&caminho);
        assert_eq!(antes.escolha(), Fonte::Remoto(&antes.provedores[0]));
        let depois = remover(&caminho, "a").expect("apaga");
        assert_eq!(depois.ativo, LOCAL, "escolhido apagado deixou o cadastro órfão");
        assert_eq!(depois.escolha(), Fonte::Local);
    }

    #[test]
    fn o_id_que_nao_existe_devolve_os_que_existem() {
        let caminho = pasta("sem-id");
        let mut p = provedor("existe");
        p.id = String::new();
        let ajustes = upsert(&caminho, p, false).expect("entra com id gerado");
        assert_eq!(ajustes.provedores.len(), 1);
        let gerado = ajustes.provedores[0].id.clone();
        assert!(!gerado.is_empty(), "a linha entrou sem endereço");
        assert!(remover(&caminho, "nao-existe").is_err(), "apagar o que não existe diria que apagou");
        assert_eq!(carregar(&caminho).0.provedores.len(), 1, "a recusa mexeu no arquivo");
    }

    #[test]
    fn o_mesmo_id_troca_a_linha_em_vez_de_duplicar() {
        let caminho = pasta("mesmo");
        let mut outro = provedor("x");
        upsert(&caminho, outro.clone(), false).expect("primeira");
        outro.nome = "renomeado".to_string();
        outro.contexto = 16_384;
        let ajustes = upsert(&caminho, outro, false).expect("segunda");
        assert_eq!(ajustes.provedores.len(), 1, "{ajustes:?}");
        assert_eq!(ajustes.provedores[0].nome, "renomeado");
        assert_eq!(ajustes.provedores[0].contexto, 16_384);
    }

    #[test]
    fn o_painel_confessa_o_arquivo_torto_e_a_linha_boa() {
        let caminho = pasta("painel");
        std::fs::write(
            &caminho,
            r#"{"ativo":"local","provedores":[{"id":"a","nome":"a","base":"http://127.0.0.1:1/v1","modelo":"m","contexto":4096},{"id":"b","nome":"b","base":"nada","modelo":"m","contexto":4096}]}"#,
        )
        .expect("escreve");
        let painel = painel(&caminho, 512);
        assert_eq!(painel.ativo, LOCAL);
        assert_eq!(painel.itens.len(), 1, "a linha boa saiu com a torta: {painel:?}");
        assert_eq!(painel.ilegiveis, 1, "a linha torta saiu sem ser contada");
        assert_eq!(painel.itens[0].template, "chatml", "a tela receberia frase, não palavra");
        assert!(!painel.itens[0].tem_chave);
    }

    /// A régua é uma só. Se o braço remoto contasse a janela de outro jeito, a
    /// compactação dobraria em um lugar para a placa e em outro para o serviço —
    /// e o defeito apareceria como resposta cortada, não como erro.
    #[test]
    fn a_janela_do_provedor_e_a_mesma_conta_que_a_placa_obedece() {
        let p = provedor("r");
        assert_eq!(p.janela(512), compactacao::limite(8_192, 512), "duas réguas para um encaixe");
        assert_eq!(p.reserva(), compactacao::RESERVA, "a dobra cobraria espaço não reservado");
        assert!(p.janela(512) < p.contexto, "a resposta não cabe dentro do que ela ocupa");
        assert!(p.janela(8_192) <= p.contexto, "responder a janela inteira não sobra nada");
        let vista = p.para_tela(512);
        assert_eq!(vista.contexto, 8_192, "o que foi digitado some da tela");
        assert_eq!(vista.janela, compactacao::limite(8_192, 512), "a tela mostraria o palpite");
        assert_eq!(vista.reserva, compactacao::RESERVA);
    }

    #[test]
    fn um_cadastro_recusado_deixa_o_arquivo_como_estava() {
        let caminho = pasta("recusa");
        upsert(&caminho, provedor("bom"), false).expect("entra");
        let antes = std::fs::read(&caminho).expect("lido");
        let torto = Provedor { base: "ftp://host/v1".to_string(), ..provedor("ruim") };
        assert!(upsert(&caminho, torto, false).is_err(), "o ftp entrou sem recusar");
        assert_eq!(std::fs::read(&caminho).expect("repetido"), antes, "a recusa escreveu alguma coisa");
        assert_eq!(carregar(&caminho).0.provedores.len(), 1, "a recusa duplicou a lista");
    }

    #[test]
    fn trocar_a_escolha_obedece_o_id_e_volta_para_a_placa() {
        let caminho = pasta("escolha");
        upsert(&caminho, provedor("a"), false).expect("entra sem ser escolhido");
        let (antes, _) = carregar(&caminho);
        assert_eq!(antes.escolha(), Fonte::Local, "gravar escolheria por conta própria");
        let escolhido = escolher(&caminho, "a").expect("escolhe");
        assert_eq!(escolhido.ativo, "a");
        assert!(matches!(escolhido.escolha(), Fonte::Remoto(p) if p.id == "a"));
        assert!(escolher(&caminho, "fantasma").is_err(), "escolher o que não existe diria que escolheu");
        let (depois, _) = carregar(&caminho);
        assert_eq!(depois.ativo, "a", "a recusa mexeu na escolha gravada");
        assert_eq!(escolher(&caminho, LOCAL).expect("volta para casa").ativo, LOCAL);
    }

    /// A chave digitada agora nunca passou pelo DPAPI, e é exatamente tão secreta
    /// quanto a que passou: `chave()` é a porta única do texto em claro, então é
    /// nela — e não em cada chamada — que o valor entra no cofre de reconhecimento.
    ///
    /// A string não tem formato de chave de ninguém — sem prefixo, sem rótulo
    /// antes — de propósito: o que se prova aqui é o cofre, não a varredura de
    /// formas, e uma chave do dono vale tanto quanto a do OpenAI.
    #[test]
    fn a_chave_digitada_deixa_de_ser_texto_comum_na_porta_unica() {
        let chave = "Zk8Qm4Vt7Yw2Xp6Bn9Rs";
        let entrada = Provedor { chave_clara: Some(chave.to_string()), ..provedor("clara") };
        assert!(!crate::ai::segredo::parece_segredo(chave), "já estava rubricada antes de pedir");
        assert_eq!(entrada.chave().expect("abre").as_deref(), Some(chave));
        assert!(
            crate::ai::segredo::parece_segredo(&format!("usando {chave}")),
            "a chave digitada passou reta num texto"
        );
        assert_eq!(crate::ai::segredo::redigir(&format!("usando {chave}")), "usando [redigido]");
        crate::ai::segredo::esquecer_valor(chave);
        assert!(
            !crate::ai::segredo::parece_segredo(&format!("usando {chave}")),
            "esquecida a chave, a rubrica ficou para sempre"
        );
        // `None` honesto é "este serviço não pede" — e não anota nada no cofre.
        assert_eq!(provedor("sem-chave").chave().expect("nada a abrir"), None);
    }
}
