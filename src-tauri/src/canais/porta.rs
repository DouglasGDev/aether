//! A porta de um canal: o lado de dentro que faz alguém falar com o Aether de fora.
//!
//! É a ponta que faltava. O LangBot (`langbot-app/LangBot`, lido no
//! `ARCHITECTURE.md` dele) tem o caminho de dentro «adaptador → bot → agregador →
//! fila → controller → pipeline → agente»; o Aether tinha a ponta de trás (agentes
//! com conversa, objetivo e agendador) e a ponta de frente (conectores, que são de
//! saída). As duas únicas escutas que existiam aqui — o bridge e o servidor MCP
//! publicado — são de loopback e atendem a própria máquina. Falta o meio, e é o que
//! este arquivo é: uma porta de entrada que recebe uma mensagem, descobre a sessão
//! dela e manda trabalhar o agente ligado ao canal.
//!
//! # A forma da porta
//!
//! Um `POST` só, `/canal/<id>/mensagem`, com `{"chave": "...", "texto": "..."}`. É a
//! mesma forma que o LangBot chama de HTTP/WebSocket bot: a porta genérica, que
//! serve qualquer plataforma que saiba mandar um POST — webhook do Telegram, do
//! Discord, do Slack, um n8n, uma ponte no telefone. Uma plataforma oficial entraria
//! como um tipo novo em [`crate::canais::registro::Tipo`], com o seu adaptador, e
//! nenhuma linha daqui mudaria.
//!
//! A resposta é o turno inteiro: `{"resposta": "...", "conversa": "...", "sessao":
//! "...", "turno": N, "agente": "..."}`. Quem chamou fica esperando — e é justo,
//! porque o turno é o trabalho que ele pediu. Um modelo lento faz a resposta demorar,
//! e é por isso que o teto do corpo é baixo e a recusa de slot é nomeada em vez de
//! silenciosa.
//!
//! # Quem pode entrar
//!
//! A porta escuta só a placa de retorno e sorteia um token por canal quando a tela
//! pede o webhook dele — o mesmo acordo da ponte (`ai/ponte.rs`) e do servidor
//! publicado (`mcp/servidor.rs`), inclusive a comparação sem ramo dependente do
//! conteúdo, que é a mesma função e não uma cópia. Um servidor de escuta na loopback
//! ainda é um servidor: sem segredo, qualquer processo do usuário apagaria a
//! diferença entre «falar com o Aether» e «falar com o modelo com as pastas
//! concedidas».
//!
//! O token é **por canal** e não por porta, e isso custa uma tabela em memória em
//! vez de um segredo só. A razão é o que se cola numa plataforma de fora: a URL que
//! vai para o webhook do Telegram é a URL de um canal, e um token único faria o
//! vazamento dela abrir todas as outras. O token não vai para o disco — nasce em
//! memória, como o da ponte, e morre com o aplicativo.
//!
//! # Quem manda no motor
//!
//! A porta não tem fila própria e não escolhe modelo. Ela entra pela mesma fila da
//! conversa digitada: toma a reserva de turno ([`AiRuntime::reservar_dono`]) antes de
//! tocar no motor, então um pedido de fora aparece como turno ativo para `ai_status`,
//! é cortado pelo botão Parar e — o ponto que importa — espera a pessoa, e não o
//! contrário. Quem chega com a placa ocupada recebe uma recusa nomeada, não uma
//! espera silenciosa atrás do turno de quem digita.
//!
//! O turno corre pela mesma porta dos outros chamadores de
//! [`crate::commands::lancar_turno`]: buffer trocado para a conversa da sessão
//! (`assumir_conversa`), gravação do arquivo no fim, injeção de memória e o bloco de
//! sistema que `agentes::bloco_da_conversa` compõe a partir do objetivo do agente
//! ligado ao canal, da ordem do canal e da instrução desta sessão.
//!
//! # O que fica na folha
//!
//! Levantar e derrubar a porta é uma linha cada. Cada mensagem que tocou o motor é
//! outra linha, com o canal, a conversa da sessão e o desfecho — o texto da mensagem
//! não entra, como em qualquer outra porta. As recusas de estado (sem segredo, canal
//! desligado, canal sem agente, slot ocupado, corpo malformado) não viram linha:
//! viram um contador no painel. Um cliente quebrado no laço de re-tentativa encheria
//! a folha de tentativas e empurraria fora os atos de verdade.

use crate::ai::memoria::Custodio;
use crate::ai::opencode::Maquina;
use crate::ai::ponte::Ponte;
use crate::conversas::Conversas;
use crate::idiomas::tr;
use crate::local::pastas::Pastas;
use crate::mcp::manager::McpManager;
use crate::permissions::{AgentMode, ToolEffect};
use crate::registro::{Entrada, Registro, Veredicto};
use crate::state::AppState;
use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1::Builder;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// O nome do conector na folha de ações. Um só nome para as portas que o aplicativo
/// publica para fora, como o `PROVEDOR` da ponte.
pub const PROVEDOR: &str = "aether";

/// O caminho de cada canal, depois do id. O id vem no caminho porque é o que a URL
/// colada numa plataforma de fora carrega, e o id é um slug que a pessoa escreve:
/// sem espaço, sem separador de pasta, sem o separador dos nomes qualificados de
/// ferramenta.
///
/// Leva a barra porque é a cauda de um **endereço**: `url_do_canal` a cola depois do
/// id. Quem compara caminho é [`CAUDA`], e as duas não são a mesma string de propósito.
pub const CAMINHO_MENSAGEM: &str = "/mensagem";

/// O prefixo do caminho de um canal, antes do id.
const PREFIXO: &str = "/canal/";

/// A cauda do caminho, **sem** a barra. O endereço completo é
/// `/canal/<id>/mensagem`; depois de tirar [`PREFIXO`] e dividir na primeira barra o
/// que sobra do lado direito é `mensagem`, e não `/mensagem`. Comparar com
/// [`CAMINHO_MENSAGEM`] aqui fazia a porta devolver 404 para o próprio endereço que
/// ela publica na tela — só `/canal/<id>//mensagem`, com barra dupla, atravessava.
const CAUDA: &str = "mensagem";

/// O teto do corpo de uma mensagem. A ponte usa oito megabytes porque serve um
/// pedido de conversa inteiro com histórico; aqui entra uma mensagem de fora, e um
/// número baixo é o que faz um processo local mal-escrito não fazer o aplicativo
/// alojar o que lhe mandarem antes de olhar.
const TETO_CORPO: usize = 1024 * 1024;

/// O teto da despedida das conexões: a mesma cortesia da ponte, que cabe nos cinco
/// segundos que a saída da janela dá ao aplicativo inteiro.
const PRAZO_DRENO: Duration = Duration::from_secs(2);

/// O estado lido pela tela: se a porta está de pé, onde e quantas recusas de estado
/// ela devolveu. O token não entra aqui — ele se copia, não se lê no painel.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estado {
    pub ativa: bool,
    pub url: String,
    pub porta: u16,
    /// Recusas que não tocaram o motor: sem segredo, canal desconhecido, canal
    /// desligado, canal sem agente, slot ocupado, corpo malformado. Um número e não
    /// linhas de folha, pelo motivo dito no topo.
    pub recusas: u64,
}

/// O webhook de um canal: para onde a plataforma de fora manda e com que segredo.
/// Os dois saem juntos porque um sem o outro não serve para nada, e o segredo só
/// existe enquanto a porta está de pé.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Webhook {
    pub canal: String,
    pub url: String,
    pub sigilo: String,
}

/// O que está de pé agora. Guardar o `JoinHandle` é o que permite fechar a porta de
/// verdade em vez de abandonar uma escuta aberta com tokens que a tela já não
/// conhece.
struct Ativa {
    url: String,
    porta: u16,
    cancelamento: CancellationToken,
    tarefa: JoinHandle<()>,
}

/// As facas que um turno de canal precisa, clonadas do estado uma vez na abertura.
/// É o mesmo acordo de `agentes::instalar`: guardar `Arc` e não referências é o que
/// permite a porta viver depois de a `setup` ter devolvido o estado, e uma segunda
/// coleção de handles seria um segundo acordo sobre quem é dono de cada um.
struct Facas {
    app: AppHandle,
    ai: Arc<crate::state::AiRuntime>,
    manager: Arc<McpManager>,
    memoria: Arc<Custodio>,
    pastas: Arc<RwLock<Pastas>>,
    conversas: Arc<Conversas>,
    derrame: PathBuf,
    compactacoes: PathBuf,
    ponte: Arc<Ponte>,
    opencode: Arc<Maquina>,
}

impl Facas {
    fn do_estado(app: &AppHandle) -> Self {
        let state = app.state::<AppState>();
        Self {
            app: app.clone(),
            ai: Arc::clone(&state.ai),
            manager: Arc::clone(&state.manager),
            memoria: Arc::clone(&state.memoria),
            pastas: Arc::clone(&state.pastas),
            conversas: Arc::clone(&state.conversas),
            derrame: state.derrame_path.clone(),
            compactacoes: state.compactacoes_path.clone(),
            ponte: Arc::clone(&state.ponte),
            opencode: Arc::clone(&state.opencode),
        }
    }
}

/// A tabela de segredos: um token por canal, em memória. O nome existe para a
/// assinatura de [`autorizado`] ficar legível e para que a tabela tenha um só nome
/// no arquivo — ela é criada num lugar, lida em outro e limpa no derrubar.
type Sigilos = Mutex<HashMap<String, Arc<String>>>;

/// O que a porta e a escuta compartilham. Um `Arc` só, em vez de uma cópia campo por
/// campo para a tarefa: duas listas dos mesmos handles é como se uma delas fosse
/// atualizada e a outra continuasse com o que era na abertura.
struct Nucleo {
    facas: Facas,
    folha: Arc<Registro>,
    /// O token de cada canal que já pediu o seu webhook. Vive só enquanto o
    /// aplicativo vive, pelo mesmo motivo do `Segredos` do servidor MCP: um segredo
    /// em arquivo é um segredo que alguém copia para fora.
    sigilos: Sigilos,
    recusas: AtomicU64,
}

struct Porta {
    nucleo: Arc<Nucleo>,
    ativa: Mutex<Option<Ativa>>,
}

impl Porta {
    fn novo(facas: Facas, folha: Arc<Registro>) -> Self {
        Self {
            nucleo: Arc::new(Nucleo {
                facas,
                folha,
                sigilos: Mutex::new(HashMap::new()),
                recusas: AtomicU64::new(0),
            }),
            ativa: Mutex::new(None),
        }
    }

    fn estado(&self) -> Estado {
        let guard = crate::state::trava_estado(&self.ativa);
        let recusas = self.nucleo.recusas.load(Ordering::Relaxed);
        match guard.as_ref() {
            Some(ativa) => Estado {
                ativa: true,
                url: ativa.url.clone(),
                porta: ativa.porta,
                recusas,
            },
            None => Estado { ativa: false, url: String::new(), porta: 0, recusas },
        }
    }

    /// Levanta a porta se ela ainda não está de pé e devolve o webhook deste canal,
    /// com o token dele. Idempotente nos dois sentidos: pedir de pé é responder com
    /// o que já está de pé, e pedir o mesmo canal duas vezes dá o mesmo token —
    /// trocar o segredo no meio do caminho quebraria a URL que a pessoa já colou na
    /// plataforma.
    async fn publicar(&self, canal_id: &str) -> Result<(Estado, Webhook)> {
        let Some(canal) = crate::canais::get(canal_id) else {
            return Err(anyhow!(tr("erros.canalDesconhecido", &[("id", canal_id)])));
        };
        if !canal.ativo {
            return Err(anyhow!(tr("erros.canalInativo", &[("id", canal_id)])));
        }
        // A guarda sai antes de qualquer `await`: uma `Mutex` padrão não é reentrante,
        // e a segunda chamada em fila morria segurando a porta com o turno preso no
        // meio. É a razão medida que está dita em `ai/ponte.rs::abrir`.
        if let Some(token) = self.sigilo_existente(canal_id) {
            let url = self.url_do_canal(canal_id);
            return Ok((self.estado(), Webhook { canal: canal_id.to_string(), url, sigilo: token }));
        }
        self.levantar().await?;
        let token = crate::ai::ponte::sigilo_novo()?;
        crate::state::trava_estado(&self.nucleo.sigilos).insert(canal_id.to_string(), Arc::new(token.clone()));
        let url = self.url_do_canal(canal_id);
        Ok((self.estado(), Webhook { canal: canal_id.to_string(), url, sigilo: token }))
    }

    /// Derruba a porta inteira: cancela o laço de aceitação, espera as conexões
    /// caírem e só então devolve. Os tokens vão junto — sem porta não há segredo, e
    /// dizer o contrário faria a tela mostrar uma URL que recusa.
    async fn derrubar(&self) -> Result<bool> {
        let antiga = crate::state::trava_estado(&self.ativa).take();
        let Some(antiga) = antiga else {
            return Ok(false);
        };
        antiga.cancelamento.cancel();
        if antiga.tarefa.await.is_err() {
            return Err(anyhow!(tr("erros.canalParar", &[])));
        }
        crate::state::trava_estado(&self.nucleo.sigilos).clear();
        self.gravar("derrubar", &antiga.url, true, None);
        Ok(true)
    }

    fn sigilo_existente(&self, canal_id: &str) -> Option<String> {
        let guard = crate::state::trava_estado(&self.nucleo.sigilos);
        guard.get(canal_id).map(|token| token.as_str().to_string())
    }

    /// A URL que a pessoa cola na plataforma: a escuta mais o caminho do canal. A
    /// base vem do laço de pé, então uma porta republicada muda a porta e as URLs
    /// velhas param — o que é honesto, e é por isso que o webhook se pede de novo.
    fn url_do_canal(&self, canal_id: &str) -> String {
        let base = crate::state::trava_estado(&self.ativa)
            .as_ref()
            .map(|ativa| ativa.url.clone())
            .unwrap_or_default();
        format!("{base}{canal_id}{CAMINHO_MENSAGEM}")
    }

    /// A escuta em si: uma só para o aplicativo inteiro, sorteada na placa de
    /// retorno. Cada canal tem o seu caminho e o seu token, e é isso que evita uma
    /// porta por canal — que seria uma porta por canal aberta na mesma máquina.
    async fn levantar(&self) -> Result<()> {
        // A guarda sai antes do bind: o `await` de dentro não pode correr com a
        // trava na mão, ou a segunda publicação esperaria a primeira terminar de
        // sortear a porta e seguraria a estrutura inteira no meio.
        if crate::state::trava_estado(&self.ativa).is_some() {
            return Ok(());
        }
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .map_err(|e| anyhow!(tr("erros.canalOuvir", &[("detalhe", &e.to_string())])))?;
        let porta = listener.local_addr().context(tr("erros.canalPorta", &[]))?.port();

        let cancelamento = CancellationToken::new();
        let tarefa = {
            let nucleo = Arc::clone(&self.nucleo);
            let parada = cancelamento.clone();
            tokio::spawn(aceitar(listener, nucleo, parada))
        };

        let url = format!("http://127.0.0.1:{porta}{PREFIXO}");
        *crate::state::trava_estado(&self.ativa) =
            Some(Ativa { url: url.clone(), porta, cancelamento, tarefa });
        // Abrir uma porta é um ato, e a folha é onde ele fica. A linha fecha na
        // hora: o que a porta fizer depois tem linha própria, por mensagem.
        self.gravar("publicar", &url, true, None);
        Ok(())
    }

    /// Uma linha na folha de ações, com o endereço no lugar do corpo. O texto da
    /// mensagem não entra: o que fica é o esqueleto, como em qualquer outra porta.
    fn gravar(&self, ato: &str, alvo: &str, ok: bool, falha: Option<&str>) {
        let mut argumentos = Map::new();
        argumentos.insert("endereco".into(), Value::String(alvo.to_string()));
        let mut entrada = Entrada::abrir(
            PROVEDOR,
            ato,
            ToolEffect::Rede,
            AgentMode::Default,
            Veredicto::Aprovada,
            None,
            &argumentos,
        );
        entrada.fechar(0, ok, falha);
        let _ = self.nucleo.folha.registrar(&entrada);
    }
}

// ---------------------------------------------------------------------------
// A casa do aplicativo
// ---------------------------------------------------------------------------

/// A porta do aplicativo. Global como o registro dos canais e o bando de agentes: é
/// a única maneira de os comandos e o laço de aceitação chegarem à mesma escuta sem
/// um estado paralelo que a tela e a porta veriam diferente.
static PORTA: OnceLock<Arc<Porta>> = OnceLock::new();

pub fn instalar(app: &AppHandle, folha: Arc<Registro>) -> Result<()> {
    let porta = Arc::new(Porta::novo(Facas::do_estado(app), Arc::clone(&folha)));
    PORTA.set(porta).ok();
    Ok(())
}

pub fn estado() -> Estado {
    match PORTA.get() {
        Some(porta) => porta.estado(),
        None => Estado { ativa: false, url: String::new(), porta: 0, recusas: 0 },
    }
}

pub async fn publicar(canal_id: &str) -> Result<(Estado, Webhook)> {
    let porta = PORTA.get().ok_or_else(|| anyhow!(tr("erros.canalSemPorta", &[])))?;
    porta.publicar(canal_id).await
}

pub async fn derrubar() -> Result<bool> {
    let Some(porta) = PORTA.get() else {
        return Ok(false);
    };
    porta.derrubar().await
}

// ---------------------------------------------------------------------------
// A escuta
// ---------------------------------------------------------------------------

/// O laço de aceitação: uma tarefa por conexão, para que um cliente parado no meio
/// de um turno não leve a porta junto, e um conjunto esperado antes de o laço
/// devolver, porque `derrubar` promete que a porta caiu com o que já estava
/// conectado.
async fn aceitar(listener: TcpListener, nucleo: Arc<Nucleo>, cancelamento: CancellationToken) {
    let mut conexoes: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = cancelamento.cancelled() => break,
            aceito = listener.accept() => {
                conectar(&mut conexoes, aceito, &nucleo, &cancelamento);
            }
            // As que se serviram saem do conjunto enquanto o laço continua: sem
            // isto a lista só cresceria até o fecho.
            terminou = conexoes.join_next(), if !conexoes.is_empty() => {
                let _ = terminou;
            }
        }
    }
    drenar(&mut conexoes).await;
}

fn conectar(
    conexoes: &mut tokio::task::JoinSet<()>,
    aceito: std::io::Result<(TcpStream, SocketAddr)>,
    nucleo: &Arc<Nucleo>,
    cancelamento: &CancellationToken,
) {
    let Ok((soquete, _remoto)) = aceito else {
        // Um erro de aceitação é um pacote fora do lugar, não o fim da porta.
        return;
    };
    let um = Arc::clone(nucleo);
    let parada = cancelamento.clone();
    conexoes.spawn(async move {
        let io = TokioIo::new(soquete);
        // A conexão cai junto com a porta, sem esperar que o cliente pendure a
        // soquete: um keep-alive parado no meio de um turno não é razão para o
        // fecho não acontecer.
        let _ = tokio::select! {
            servido = Builder::new().serve_connection(
                io,
                service_fn(move |pedido: Request<Incoming>| {
                    let um = Arc::clone(&um);
                    async move { Ok::<_, Infallible>(atender(um, pedido).await) }
                }),
            ) => servido,
            _ = parada.cancelled() => Ok(()),
        };
    });
}

/// Espera as conexões em curso sem prometer esperar por sempre: cai fora do prazo,
/// corta o que sobrou. A saída da janela não fica refém de um cliente que parou de
/// ler no meio de um turno.
async fn drenar(conexoes: &mut tokio::task::JoinSet<()>) {
    let coube = tokio::time::timeout(PRAZO_DRENO, async {
        while conexoes.join_next().await.is_some() {}
    })
    .await;
    if coube.is_err() {
        conexoes.shutdown().await;
    }
}

/// O corpo de uma resposta: sempre inteiro, porque a resposta é um turno que já
/// terminou e não um fluxo. Um `Full` em vez do `Either` da ponte é o que simplifica
/// isto — não há geração sendo entregue pedaço a pedaço.
type Corpo = Full<Bytes>;

/// A porta de cada conexão. O segredo é conferido antes de se ler o corpo: a um
/// pedido negado a porta nem olha o que lhe mandaram.
async fn atender(nucleo: Arc<Nucleo>, pedido: Request<Incoming>) -> Response<Corpo> {
    let caminho = pedido.uri().path().to_string();
    let Some(canal_id) = canal_do_caminho(&caminho) else {
        return recusa(
            &nucleo,
            erro(
                StatusCode::NOT_FOUND,
                tr("erros.canalCaminho", &[("caminho", CAMINHO_MENSAGEM)]),
                "unknown_path",
            ),
        );
    };
    if !autorizado(&nucleo.sigilos, &canal_id, pedido.headers()) {
        return recusa(&nucleo, negado());
    }
    if pedido.method() != Method::POST {
        return recusa(
            &nucleo,
            erro(
                StatusCode::METHOD_NOT_ALLOWED,
                tr("erros.canalMetodo", &[("metodo", pedido.method().as_str())]),
                "method_not_allowed",
            ),
        );
    }
    let bruto = match Limited::new(pedido.into_body(), TETO_CORPO).collect().await {
        Ok(coletido) => coletido.to_bytes(),
        Err(_) => {
            // O limite vai na frase: «o corpo é grande demais» sem número é o que
            // faz alguém cortar a mensagem e tentar de novo às cegas.
            return recusa(
                &nucleo,
                erro(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    tr("erros.canalGrande", &[("teto", &(TETO_CORPO / 1024).to_string())]),
                    "body_too_large",
                ),
            );
        }
    };
    mensagem(nucleo, canal_id, bruto).await
}

/// A contagem das recusas de estado, no único ponto em que elas acontecem. Um
/// número e não linhas de folha, pelo motivo dito no topo do arquivo.
fn recusa(nucleo: &Arc<Nucleo>, resposta: Response<Corpo>) -> Response<Corpo> {
    nucleo.recusas.fetch_add(1, Ordering::Relaxed);
    resposta
}

/// O id do canal no caminho `/canal/<id>/mensagem`. A forma do id é conferida no
/// registro (`canais::id_valido`), e conferir aqui de novo seria uma segunda verdade
/// sobre ela: o que se confere é a presença dos três pedaços do caminho.
fn canal_do_caminho(caminho: &str) -> Option<String> {
    let resto = caminho.strip_prefix(PREFIXO)?;
    let (id, cauda) = resto.split_once('/')?;
    if cauda != CAUDA || id.is_empty() {
        return None;
    }
    Some(id.to_string())
}

/// `Authorization: Bearer <token do canal>`, comparado sem ramo dependente do
/// conteúdo. Um token não pode virar oracle de timing para quem chuta byte por byte,
/// e a comparação é a mesma função do servidor publicado e da ponte — duas
/// implementações de uma comparação de segredo é como se ganha uma que esquece o
/// caso vazio.
///
/// O token é procurado **pelo canal do caminho**: um segredo válido de um canal não
/// abre a porta de outro, que é o que a tabela por canal custa.
///
/// Recebe a tabela e não o `Nucleo` inteiro porque é só dela que ela precisa: com o
/// núcleo no tipo, conferir esta propriedade exigiria montar o aplicativo — e a
/// propriedade é justamente a que justifica a tabela existir.
fn autorizado(sigilos: &Sigilos, canal_id: &str, cabecalhos: &HeaderMap) -> bool {
    let esperado = {
        let guard = crate::state::trava_estado(sigilos);
        guard.get(canal_id).map(|token| Arc::clone(token))
    };
    let Some(esperado) = esperado else {
        return false;
    };
    let Some(valor) = cabecalhos.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let algum = valor
        .strip_prefix("Bearer ")
        .or_else(|| valor.strip_prefix("bearer "))
        .unwrap_or("");
    crate::mcp::servidor::mesmo_sigilo(esperado.as_bytes(), algum.as_bytes())
}

fn negado() -> Response<Corpo> {
    erro(StatusCode::UNAUTHORIZED, tr("erros.canalNegado", &[]), "invalid_token")
}

/// O corpo de uma mensagem: a identidade que vem do lado de fora e o que ela pede.
/// Os dois campos são obrigatórios e nomeados — `chave` vazia é pedido sem dono, e
/// aceitar um criaria uma conversa que ninguém consegue achar depois.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pedido {
    chave: String,
    texto: String,
}

async fn mensagem(nucleo: Arc<Nucleo>, canal_id: String, bruto: Bytes) -> Response<Corpo> {
    let Some(pedido) = serde_json::from_slice::<Pedido>(&bruto).ok() else {
        return recusa(
            &nucleo,
            erro(StatusCode::BAD_REQUEST, tr("erros.canalCorpoInvalido", &[]), "invalid_body"),
        );
    };
    let texto = pedido.texto.trim().to_string();
    if texto.is_empty() {
        return recusa(&nucleo, erro(StatusCode::BAD_REQUEST, tr("erros.canalMensagemVazia", &[]), "empty_text"));
    }
    let Some(canal) = crate::canais::get(&canal_id) else {
        return recusa(
            &nucleo,
            erro(
                StatusCode::NOT_FOUND,
                tr("erros.canalDesconhecido", &[("id", &canal_id)]),
                "unknown_canal",
            ),
        );
    };
    if !canal.ativo {
        return recusa(
            &nucleo,
            erro(StatusCode::CONFLICT, tr("erros.canalInativo", &[("id", &canal_id)]), "canal_off"),
        );
    }
    // Canal sem agente é porta aberta sem ninguém do outro lado: a porta recusa com
    // o motivo dito em vez de deixar a mensagem cair no chão.
    let Some(agente) = canal.agente.clone() else {
        return recusa(
            &nucleo,
            erro(
                StatusCode::CONFLICT,
                tr("erros.canalSemAgente", &[("id", &canal_id)]),
                "canal_without_agent",
            ),
        );
    };

    // A sessão nasce aqui, pela casa das conversas: é ela que confere o id e que
    // grava o arquivo. Duas mensagens da mesma chave encontram a mesma conversa, e é
    // ela que a pessoa relê turno a turno.
    let sessao = match crate::canais::sessao_da(&nucleo.facas.conversas, &canal_id, &pedido.chave) {
        Ok(sessao) => sessao,
        Err(falha) => {
            return recusa(
                &nucleo,
                erro(StatusCode::BAD_REQUEST, format!("{falha:#}"), "session_refused"),
            );
        }
    };

    let Some(reserva) = nucleo.facas.ai.reservar_dono() else {
        return recusa(&nucleo, erro(StatusCode::CONFLICT, tr("erros.canalSlotOcupado", &[]), "slot_busy"));
    };
    let turno = reserva.id();
    // Pela mesma razão do turno da agenda: o buffer pode estar deslocado para a
    // conversa de um agente, e gravar sem isto escreveria a mensagem de fora dentro
    // da conversa errada.
    if let Err(falha) = nucleo.facas.ai.assumir_conversa(&nucleo.facas.conversas, &sessao.conversa) {
        drop(reserva);
        return recusa(
            &nucleo,
            erro(StatusCode::INTERNAL_SERVER_ERROR, format!("{falha:#}"), "buffer_refused"),
        );
    }

    let started = Instant::now();
    let handle = crate::commands::lancar_turno(
        nucleo.facas.app.clone(),
        Arc::clone(&nucleo.facas.ai),
        Arc::clone(&nucleo.facas.manager),
        Arc::clone(&nucleo.facas.memoria),
        Arc::clone(&nucleo.facas.pastas),
        Arc::clone(&nucleo.facas.conversas),
        nucleo.facas.derrame.clone(),
        nucleo.facas.compactacoes.clone(),
        Arc::clone(&nucleo.facas.ponte),
        Arc::clone(&nucleo.facas.opencode),
        sessao.conversa.clone(),
        texto,
        None,
        reserva,
    );
    let desfecho = match handle.await {
        Ok(Ok(desfecho)) => Ok(desfecho),
        Ok(Err(erro)) => Err(erro),
        Err(erro) => Err(tr("erros.turnoNaoTerminou", &[("detalhe", &erro.to_string())])),
    };
    let resposta = match desfecho {
        Ok(resposta) => resposta,
        Err(falha) => {
            // O turno tocou o motor, então isto não é recusa de estado: a linha da
            // folha leva o desfecho ruim e o contador fica quieto.
            gravar_mensagem(&nucleo, &canal, &sessao, turno, started.elapsed(), false, Some(&falha));
            return erro(StatusCode::BAD_GATEWAY, falha, "turn_failed");
        }
    };
    gravar_mensagem(&nucleo, &canal, &sessao, turno, started.elapsed(), true, None);
    responder(
        StatusCode::OK,
        &json!({
            "resposta": resposta.text,
            "conversa": sessao.conversa,
            "sessao": sessao.id,
            "turno": resposta.turn_id,
            "agente": agente,
        }),
    )
}

/// A linha da mensagem que tocou o motor. Nem o texto que veio de fora nem o que
/// respondeu entram — o que fica é o esqueleto: canal, conversa da sessão, turno,
/// duração e desfecho.
fn gravar_mensagem(
    nucleo: &Arc<Nucleo>,
    canal: &crate::canais::Canal,
    sessao: &crate::canais::Sessao,
    turno: u64,
    duracao: Duration,
    ok: bool,
    falha: Option<&str>,
) {
    let mut argumentos = Map::new();
    argumentos.insert("canal".into(), Value::String(canal.id.clone()));
    argumentos.insert("conversa".into(), Value::String(sessao.conversa.clone()));
    let mut entrada = Entrada::abrir(
        PROVEDOR,
        "mensagem",
        ToolEffect::Rede,
        AgentMode::Default,
        Veredicto::Aprovada,
        Some(turno),
        &argumentos,
    );
    entrada.fechar(duracao.as_millis() as u64, ok, falha);
    let _ = nucleo.folha.registrar(&entrada);
}

fn erro(status: StatusCode, mensagem: String, codigo: &str) -> Response<Corpo> {
    let corpo = json!({ "error": { "message": mensagem, "code": codigo } });
    let mut construtor = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .header("cache-control", "no-store");
    if status == StatusCode::UNAUTHORIZED {
        construtor = construtor.header(http::header::WWW_AUTHENTICATE, "Bearer realm=\"aether\"");
    }
    construtor
        .body(Full::new(Bytes::from(corpo.to_string())))
        .expect("resposta de cabeçalhos fixos é sempre construtível")
}

fn responder(status: StatusCode, corpo: &Value) -> Response<Corpo> {
    let valor =
        HeaderValue::from_str("application/json").expect("tipo de conteúdo do aplicativo é ASCII");
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, valor)
        .header("cache-control", "no-store")
        .body(Full::new(Bytes::from(corpo.to_string())))
        .expect("resposta de cabeçalhos fixos é sempre construtível")
}

#[cfg(test)]
mod testes;