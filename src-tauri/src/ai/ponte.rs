//! A ponte que põe o motor local na forma da OpenAI.
//!
//! O motor desta máquina é a coisa mais cara e mais lenta que o Aether tem, e até
//! aqui ele só atendia a conversa do próprio aplicativo. Publicá-lo como servidor
//! OpenAI é o que faz um processo de fora — hoje o `opencode`, amanhã qualquer
//! cliente que entenda `/v1/chat/completions` — trabalhar com os pesos que o dono
//! já baixou, na placa que já está ocupada, sem instalar um segundo runtime de
//! inferência ao lado.
//!
//! É o inverso da rota remota: lá o Aether fala a língua de fora; aqui ele põe a
//! própria placa na língua de fora. As duas pontas se encontram no mesmo leitor de
//! fluxo ([`crate::ai::provedores::fatiar`]), e é por isso que existe o teste que
//! manda as linhas desta ponte de volta por aquele parser: uma ponte que
//! quebrasse a forma da OpenAI quebraria também o provedor remoto que apontasse
//! para ela.
//!
//! A forma é o contrato, não gosto: `chat.completion.chunk` com
//! `choices[0].delta`, a conta de tokens na mesma linha do `finish_reason` e o
//! `data: [DONE]` no fim. Um `/v1/completions` de texto puro não existe aqui, e a
//! recusa diz o caminho certo em vez de responder vazio.
//!
//! # Quem pode entrar
//!
//! A ponte escuta só a placa de retorno, sorteia um token novo a cada publicação
//! e cobra `Authorization: Bearer` antes de ler o corpo do pedido — o mesmo
//! acordo do servidor publicado (`mcp/servidor.rs`), inclusive a comparação sem
//! ramo dependente do conteúdo, que é a mesma função e não uma cópia. Um servidor
//! de escuta na loopback ainda é um servidor: sem segredo, qualquer processo do
//! usuário apagaria a diferença entre «pedir ao Aether» e «pedir ao modelo com as
//! pastas concedidas».
//!
//! # Quem manda no motor
//!
//! A ponte não escolhe modelo. Ela serve o que o dono fixou em `geracao.json` ou,
//! se nada está fixado, o que já está em memória — e recusa pelo nome quando não
//! há nenhum, porque um pedido de fora decidir qual GGUF entra na placa seria um
//! convidado mexendo no alojamento da casa.
//!
//! E a ponte entra pela mesma fila da conversa digitada: toma a reserva de turno
//! ([`AiRuntime::reservar_dono`]) antes de tocar no motor. É isto que faz um pedido
//! externo aparecer como turno ativo para `ai_status`, ser cortado pelo botão
//! Parar e — o ponto que importa — faz um pedido de fora esperar a pessoa, e não o
//! contrário. Quem chega com a placa ocupada recebe uma recusa nomeada, não uma
//! espera silenciosa atrás do turno de quem digita.
//!
//! A exceção tem nome: a rota do `opencode`. Um turno que responde pela rota chama
//! a ponte de volta, e o que chega é o dono já reservado — não um segundo cliente.
//! A ponte só aceita a volta quando o sigilo apresentado é o da rota viva
//! ([`AiRuntime::turno_da_rota`]), e serve o turno emprestado sem soltar a reserva
//! no meio do pedido.
//!
//! # O que fica na folha
//!
//! Publicar, despublicar e cada turno que tocou o motor é uma linha na folha de
//! ações: modelo atendido, tamanho do corpo, quantas mensagens e ferramentas, a
//! conta de tokens e o desfecho. O texto da conversa não entra — o que fica é o
//! esqueleto, como em qualquer outra porta. As recusas de estado (sem modelo,
//! placa ocupada, corpo malformado) não viram linha: viram um contador no painel.
//! Um cliente quebrado no laço de re-tentativa encheria a folha de tentativas e
//! empurraria fora os atos de verdade, que é o que alguém vem consultar.

use crate::ai::chat::{
    CALL_OPEN, ChatMessage, ToolCall, ToolSpec, parse_tool_calls, strip_tool_calls,
};
use crate::ai::engine::{Emission, Gerador, Prompt, SamplingParams, StopReason};
use crate::ai::provedores::{parada, seguro, Uso};
use crate::ai::{Alvo, catalog, geracao};
use crate::idiomas::tr;
use crate::permissions::{AgentMode, ToolEffect};
use crate::registro::{Entrada, Registro, Veredicto};
use crate::state::{AiRuntime, Dona, trava_estado};
use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use http_body::{Body, Frame};
use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1::Builder;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
// O `Context` da task e o `Context` de `anyhow` têm o mesmo nome e papéis
// diferentes; apelidar o primeiro é o que deixa os dois viverem no mesmo módulo.
use std::task::{Context as ContextoTarefa, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// A variável onde o token da ponte vive enquanto a porta estiver de pé. É o que
/// a rota de fora referencia no lugar do segredo, exatamente como
/// `${AETHER_MCP_TOKEN}` faz com o servidor MCP.
pub const VARIAVEL_TOKEN: &str = "AETHER_PONTE_TOKEN";

/// A lista de modelos, no caminho que todo cliente OpenAI sabe montar a partir de
/// uma base que já termina em `/v1`.
pub const CAMINHO_MODELOS: &str = "/v1/models";

/// O caminho do turno. É o único que gera.
pub const CAMINHO_PEDIDO: &str = "/v1/chat/completions";

/// O nome do provedor que a ponte publica para fora — na config injetada do
/// opencode e na coluna `conector` da folha. Um só nome para as três portas.
pub const PROVEDOR: &str = "aether";

/// O teto do corpo de um pedido. Uma mensagem de conversa não chega perto disto;
/// o número existe para que um processo local mal-escrito não faça o aplicativo
/// alojar o que lhe mandarem antes de olhar.
const TETO_CORPO: usize = 8 * 1024 * 1024;

/// Quantas linhas do fluxo cabem na fila entre a placa e o soquete. Cheia, é o
/// cliente quem segura a geração — que é a definição de pressão de costas.
const FILA_FLUXO: usize = 64;

/// O teto da despedida das conexões: a mesma cortesia do servidor MCP, que cabe
/// nos cinco segundos que a saída da janela dá ao aplicativo inteiro.
const PRAZO_DRENO: Duration = Duration::from_secs(2);

/// O estado lido pela tela: se a porta está de pé, onde, qual modelo ela serve
/// agora e quantas recusas de estado ela devolveu. O token não entra aqui — ele
/// se copia, não se lê na tela.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estado {
    pub ativa: bool,
    pub url: String,
    pub porta: u16,
    /// O modelo que a ponte atende neste instante. `None` com a porta de pé é a
    /// ponte publicada sem nada para servir: todo turno vira recusa nomeada.
    pub modelo: Option<String>,
    /// Recusas que não tocaram o motor: sem credencial, sem modelo, placa ocupada,
    /// corpo malformado. Um número e não linhas de folha, pelo motivo dito no topo.
    pub recusas: u64,
}

/// O que está de pé agora. Guardar o `JoinHandle` é o que permite fechar a ponte
/// de verdade em vez de abandonar uma porta aberta com um token que a tela já não
/// conhece.
struct Ativa {
    url: String,
    porta: u16,
    token: Arc<String>,
    cancelamento: CancellationToken,
    tarefa: JoinHandle<()>,
}

pub struct Ponte {
    ai: Arc<AiRuntime>,
    registro: Arc<Registro>,
    ativa: Mutex<Option<Ativa>>,
    recusas: Arc<AtomicU64>,
}

impl Ponte {
    pub fn novo(ai: Arc<AiRuntime>, registro: Arc<Registro>) -> Self {
        Self { ai, registro, ativa: Mutex::new(None), recusas: Arc::new(AtomicU64::new(0)) }
    }

    /// O estado de agora, sem levantar nada. O modelo e as recusas são lidos vivos:
    /// publicar a ponte não congela qual GGUF ela atende, e a placa pode mudar de
    /// modelo depois dela estar de pé.
    pub fn estado(&self) -> Estado {
        let guard = trava_estado(&self.ativa);
        let recusas = self.recusas.load(Ordering::Relaxed);
        match guard.as_ref() {
            Some(ativa) => Estado {
                ativa: true,
                url: ativa.url.clone(),
                porta: ativa.porta,
                modelo: self.modelo_servindo().map(|spec| spec.display.to_string()),
                recusas,
            },
            None => Estado {
                ativa: false,
                url: String::new(),
                porta: 0,
                modelo: self.modelo_servindo().map(|spec| spec.display.to_string()),
                recusas,
            },
        }
    }

    /// O token em memória, para a rota de fora montar o cabeçalho do provedor.
    /// `None` com a ponte fechada: sem porta não há segredo.
    pub fn token(&self) -> Option<String> {
        trava_estado(&self.ativa).as_ref().map(|ativa| ativa.token.as_str().to_string())
    }

    /// Levanta a ponte na placa de retorno. Idempotente por construção: pedir de pé
    /// é responder com o que já está de pé, não abrir uma segunda porta nem trocar
    /// o segredo no meio do caminho.
    pub async fn abrir(&self) -> Result<(Estado, String)> {
        // A guarda sai antes de `estado`: a temporária de um `if let` vive até o fim do
        // bloco, e `estado` pega essa mesma trava — uma `Mutex` padrão não é reentrante,
        // então a segunda chamada em fila morria segurando a ponte, com o turno preso no
        // meio e a reserva do turno nunca devolvida. Foi o que travou o app real.
        let publicada = trava_estado(&self.ativa)
            .as_ref()
            .map(|ativa| ativa.token.as_str().to_string());
        if let Some(token) = publicada {
            return Ok((self.estado(), token));
        }

        let token = Arc::new(sigilo_novo()?);
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .map_err(|e| anyhow!(tr("erros.ponteOuvir", &[("detalhe", &e.to_string())])))?;
        let porta = listener
            .local_addr()
            .context(tr("erros.pontePorta", &[]))?
            .port();

        let cancelamento = CancellationToken::new();
        let tarefa = {
            let ai = Arc::clone(&self.ai);
            let registro = Arc::clone(&self.registro);
            let recusas = Arc::clone(&self.recusas);
            let esperado = Arc::clone(&token);
            let parada = cancelamento.clone();
            tokio::spawn(aceitar(listener, ai, registro, recusas, esperado, parada))
        };

        let url = format!("http://127.0.0.1:{porta}/v1");
        *trava_estado(&self.ativa) = Some(Ativa {
            url: url.clone(),
            porta,
            token: Arc::clone(&token),
            cancelamento,
            tarefa,
        });
        // Abrir uma porta é um ato, e a folha é onde ele fica. A linha fecha na
        // hora: o que a porta fizer depois tem linha própria, por turno.
        self.gravar("publicar", Veredicto::Aprovada, &url, true, None);
        Ok((self.estado(), token.as_str().to_string()))
    }

    /// Derruba a ponte: cancela o laço de aceitação, espera as conexões caírem e só
    /// então devolve.
    pub async fn fechar(&self) -> Result<bool> {
        let antiga = trava_estado(&self.ativa).take();
        let Some(antiga) = antiga else {
            return Ok(false);
        };
        antiga.cancelamento.cancel();
        if antiga.tarefa.await.is_err() {
            return Err(anyhow!(tr("erros.ponteParar", &[])));
        }
        self.gravar("despublicar", Veredicto::Aprovada, &antiga.url, true, None);
        Ok(true)
    }

    fn modelo_servindo(&self) -> Option<&'static catalog::ModelSpec> {
        modelo_da(&self.ai)
    }

    /// Uma linha na folha de ações, com o endereço no lugar do corpo.
    fn gravar(&self, ato: &str, veredicto: Veredicto, alvo: &str, ok: bool, falha: Option<&str>) {
        let mut argumentos = Map::new();
        argumentos.insert("endereco".into(), Value::String(alvo.to_string()));
        let mut entrada = Entrada::abrir(
            PROVEDOR,
            ato,
            ToolEffect::Rede,
            AgentMode::Default,
            veredicto,
            None,
            &argumentos,
        );
        entrada.fechar(0, ok, falha);
        let _ = self.registro.registrar(&entrada);
    }
}

/// O id que a ponte vai atender: o fixado pelo dono em `geracao.json` e, na falta
/// dele, o modelo que já está em memória. `None` quando nenhum dos dois existe.
///
/// A ponte não escolhe modelo e não chama o roteador: um pedido de fora decidindo
/// qual GGUF entra na placa seria um convidado mexendo no alojamento da casa.
fn id_servido(ai: &AiRuntime) -> Option<String> {
    let fixo = ai.ajustes().modelo.trim().to_string();
    if fixo.is_empty() { ai.loaded_id() } else { Some(fixo) }
}

/// O id servido resolvido em ficha do catálogo. As três conferências têm motivos
/// diferentes de recusar e a recusa nomeada é o que o dono lê na tela: um id fora do
/// catálogo, um codificador (que nunca foi treinado para responder nada) e um
/// modelo com os pesos pela metade são três faltas diferentes.
///
/// `pub(crate)` porque a tecla que adianta a carga pergunta a mesma coisa que o turno
/// pergunta. Duas contas do «qual modelo a placa vai servir» são duas respostas quando
/// elas divergem — e divergir é o que acontece num `geracao.json` editado à mão.
pub(crate) fn modelo_da(ai: &AiRuntime) -> Option<&'static catalog::ModelSpec> {
    let spec = catalog::find_conversa(&id_servido(ai)?);
    spec.filter(|spec| catalog::status(&ai.models_root, spec).complete)
}

/// Trinta e dois bytes do gerador aleatório do sistema, em hexadecimal. O mesmo
/// tamanho do token do servidor MCP: é a única coisa entre um processo estranho e
/// a placa do usuário.
///
/// `pub(crate)` porque a rota do opencode sorteia a senha do próprio servidor filho
/// com esta função: dois sorteios com dois tamanhos diferentes é como se ganha um
/// servidor que alguém adivinha.
pub(crate) fn sigilo_novo() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow!(tr("erros.ponteToken", &[("detalhe", &e.to_string())])))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

// ---------------------------------------------------------------------------
// A escuta
// ---------------------------------------------------------------------------

/// O laço de aceitação: uma tarefa por conexão, para que um cliente parado no
/// meio de um turno não leve a porta junto, e um conjunto esperado antes de o laço
/// devolver, porque `fechar` promete que a ponte caiu com o que já estava
/// conectado.
async fn aceitar(
    listener: TcpListener,
    ai: Arc<AiRuntime>,
    registro: Arc<Registro>,
    recusas: Arc<AtomicU64>,
    esperado: Arc<String>,
    cancelamento: CancellationToken,
) {
    let mut conexoes: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = cancelamento.cancelled() => break,
            aceito = listener.accept() => {
                conectar(&mut conexoes, aceito, &ai, &registro, &recusas, &esperado, &cancelamento);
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
    ai: &Arc<AiRuntime>,
    registro: &Arc<Registro>,
    recusas: &Arc<AtomicU64>,
    esperado: &Arc<String>,
    cancelamento: &CancellationToken,
) {
    let Ok((soquete, _remoto)) = aceito else {
        // Um erro de aceitação é um pacote fora do lugar, não o fim da ponte.
        return;
    };
    let um = Arc::clone(ai);
    let folha = Arc::clone(registro);
    let contagem = Arc::clone(recusas);
    let sigilo = Arc::clone(esperado);
    let parada = cancelamento.clone();
    conexoes.spawn(async move {
        let io = TokioIo::new(soquete);
        // A conexão cai junto com a ponte, sem esperar que o cliente pendure a
        // soquete: um keep-alive parado no meio do pedido não é razão para o
        // fecho não acontecer.
        let _ = tokio::select! {
            servido = Builder::new().serve_connection(
                io,
                service_fn(move |pedido: Request<Incoming>| {
                    let um = Arc::clone(&um);
                    let folha = Arc::clone(&folha);
                    let contagem = Arc::clone(&contagem);
                    let sigilo = Arc::clone(&sigilo);
                    async move {
                        Ok::<_, Infallible>(atender(um, folha, contagem, sigilo, pedido).await)
                    }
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

/// O corpo de uma resposta da ponte: um corpo inteiro (todo erro, toda lista, toda
/// resposta não fluida) ou o fluxo de um turno. À mão em vez de caixa dinâmica
/// porque a versão de `http-body-util` deste projeto não expõe `BoxBody`, e um
/// `Either` nomeado custa nada onde a caixa custaria um allocation por linha.
type Corpo = Either<Full<Bytes>, Fluxo>;

/// O fluxo de um turno: a fila que a thread bloqueante escreve, entregue como
/// corpo. O consumidor é o hyper; o produtor é a placa. Cheia a fila, o
/// `blocking_send` dorme — que é a pressão de costas que faz um cliente lento
/// segurar a própria geração em vez de fazer a ponte acumular resposta na RAM.
/// Caído o receptor, todo send passa a falhar, e é assim que o turno sabe que o
/// cliente foi embora no meio.
struct Fluxo {
    fila: mpsc::Receiver<Bytes>,
}

impl Body for Fluxo {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut ContextoTarefa<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut().fila.poll_recv(cx) {
            Poll::Ready(Some(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            // O sender caído é o fim do turno: o corpo termina junto.
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// A porta de cada conexão. O token é conferido antes de se ler o corpo: a um
/// pedido negado a ponte nem olha o que lhe mandaram.
async fn atender(
    ai: Arc<AiRuntime>,
    registro: Arc<Registro>,
    recusas: Arc<AtomicU64>,
    esperado: Arc<String>,
    pedido: Request<Incoming>,
) -> Response<Corpo> {
    if !autorizado(&esperado, pedido.headers()) {
        recusas.fetch_add(1, Ordering::Relaxed);
        return negado();
    }
    let metodo = pedido.method().clone();
    let caminho = pedido.uri().path().to_string();
    match (metodo, caminho.as_str()) {
        (Method::GET, CAMINHO_MODELOS) => responder(StatusCode::OK, &modelos(&ai), "application/json"),
        (Method::POST, CAMINHO_PEDIDO) => {
            let bruto = match Limited::new(pedido.into_body(), TETO_CORPO).collect().await {
                Ok(coletido) => coletido.to_bytes(),
                Err(_) => {
                    recusas.fetch_add(1, Ordering::Relaxed);
                    // O limite vai na frase: «o corpo é grande demais» sem número é
                    // o que faz alguém cortar a mensagem e tentar de novo às cegas.
                    return erro(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        tr("erros.ponteGrande", &[("teto", &(TETO_CORPO / (1024 * 1024)).to_string())]),
                        "body_too_large",
                    );
                }
            };
            turno(ai, registro, recusas, esperado, bruto).await
        }
        (Method::POST, "/v1/completions") => {
            recusas.fetch_add(1, Ordering::Relaxed);
            erro(
                StatusCode::NOT_FOUND,
                tr("erros.ponteCaminho", &[("caminho", CAMINHO_PEDIDO)]),
                "not_supported",
            )
        }
        _ => {
            recusas.fetch_add(1, Ordering::Relaxed);
            erro(
                StatusCode::NOT_FOUND,
                tr("erros.ponteCaminho", &[("caminho", CAMINHO_PEDIDO)]),
                "unknown_path",
            )
        }
    }
}

/// `Authorization: Bearer <token>`, comparado sem ramo dependente do conteúdo. Um
/// token de ponte não pode virar oracle de timing para quem chuta byte por byte, e
/// a comparação é a mesma função do servidor publicado — duas implementações de
/// uma comparação de segredo é como se ganha uma que esquece o caso vazio.
fn autorizado(esperado: &str, cabecalhos: &HeaderMap) -> bool {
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
    erro(StatusCode::UNAUTHORIZED, tr("erros.ponteNegado", &[]), "invalid_api_key")
}

/// O erro no formato da OpenAI: `{ "error": { message, type, code } }`. Um cliente
/// que não acha `error.message` mostra a resposta crua, e a frase traduzida é
/// justamente o que o dono precisa ler para entender a recusa.
fn erro(status: StatusCode, mensagem: String, codigo: &str) -> Response<Corpo> {
    let corpo = json!({
        "error": { "message": mensagem, "type": "invalid_request_error", "code": codigo },
    });
    let mut construtor = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .header("cache-control", "no-store");
    if status == StatusCode::UNAUTHORIZED {
        construtor = construtor.header(http::header::WWW_AUTHENTICATE, "Bearer realm=\"aether\"");
    }
    construtor
        .body(Either::Left(Full::new(Bytes::from(corpo.to_string()))))
        .expect("resposta de cabeçalhos fixos é sempre construtível")
}

fn responder(
    status: StatusCode,
    corpo: &Value,
    tipo: &str,
) -> Response<Corpo> {
    let valor = HeaderValue::from_str(tipo).expect("tipo de conteúdo do aplicativo é ASCII");
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, valor)
        .header("cache-control", "no-store")
        .body(Either::Left(Full::new(Bytes::from(corpo.to_string()))))
        .expect("resposta de cabeçalhos fixos é sempre construtível")
}

/// A lista que a ponte publica: sempre zero ou um modelo. Inventar um segundo nome
/// para a mesma placa faria o cliente pedir um modelo que não existe, e a
/// resposta a esse pedido seria uma recusa — que é o contrário de publicar.
fn modelos(ai: &AiRuntime) -> Value {
    match modelo_da(ai) {
        Some(spec) => json!({
            "object": "list",
            "data": [{
                "id": spec.id,
                "object": "model",
                "created": agora_sistemas(),
                "owned_by": PROVEDOR,
                "name": spec.display,
            }],
        }),
        None => json!({ "object": "list", "data": [] }),
    }
}

fn agora_sistemas() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn agora_milissegundos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// O turno
// ---------------------------------------------------------------------------

/// Um pedido `/v1/chat/completions` como ele chega. O que a ponte não lê não é
/// desrespeitado por descuido: `n` (vários turnos), `seed`, `presence_penalty` e
/// os outros continuam sendo do dono da placa, gravados em `geracao.json`, porque
/// um pedido de fora não regride a amostragem que a pessoa escolheu.
#[derive(Debug, Default, Deserialize)]
struct PedidoBruto {
    #[serde(default)]
    model: String,
    #[serde(default)]
    messages: Vec<MensagemBruta>,
    #[serde(default)]
    tools: Vec<FerramentaBruta>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    top_p: Option<f32>,
    #[serde(default)]
    max_tokens: Option<usize>,
    #[serde(default)]
    stop: Option<ValorParada>,
}

#[derive(Debug, Default, Deserialize)]
struct MensagemBruta {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Option<Value>,
    #[serde(default)]
    tool_calls: Option<Vec<ChamadaBruta>>,
}

/// A chamada como o cliente a manda. O `id` da OpenAI não entra: o par de nome e
/// argumentos é o que o template lê, e um campo que a ponte receberia, olharia e
/// jogaria fora seria um campo mentiroso — o id que sai na resposta é novo, porque
/// a chamada que a ponte devolve é a que o modelo acabou de escrever.
#[derive(Debug, Default, Deserialize)]
struct ChamadaBruta {
    #[serde(default)]
    function: FuncaoBruta,
}

#[derive(Debug, Default, Deserialize)]
struct FuncaoBruta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Debug, Default, Deserialize)]
struct FerramentaBruta {
    #[serde(rename = "type", default)]
    tipo: String,
    #[serde(default)]
    function: EsquemaBruto,
}

#[derive(Debug, Default, Deserialize)]
struct EsquemaBruto {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    parameters: Value,
}

/// `stop` aceita uma string ou uma lista, como o cliente manda.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ValorParada {
    Uma(String),
    Varias(Vec<String>),
}

impl ValorParada {
    fn lista(&self) -> Vec<String> {
        match self {
            ValorParada::Uma(uma) => vec![uma.clone()],
            ValorParada::Varias(varias) => varias.clone(),
        }
    }
}

/// O corpo de uma mensagem nas três formas que a OpenAI documenta: string, lista
/// de partes e ausente (o turno de quem chamou uma ferramenta sem dizer nada).
/// Parte que não é texto é lida como texto quando tem `text`, ignorada quando não
/// tem: a ponte não desenha, e um cliente que mandasse uma imagem teria de trazer
/// a própria visão — a rota de visão do Aether é outra porta.
fn texto_de(valor: &Option<Value>) -> String {
    match valor {
        None => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Array(partes)) => partes
            .iter()
            // Parte com texto entra; parte de imagem não tem texto a tirar, e a
            // ponte não desenha — ela ignora, não inventa.
            .filter_map(|parte| parte.get("text").and_then(Value::as_str).map(str::to_string))
            .collect::<Vec<_>>()
            .join(""),
        // Nulo é «sem conteúdo», que é o turno de quem chamou uma ferramenta sem
        // dizer nada. Lê-lo como a string do JSON diria ao modelo a palavra null.
        Some(Value::Null) => String::new(),
        Some(outra) => outra.to_string(),
    }
}

/// A conversa entregue ao motor, no formato que o template dele lê. Os papéis que
/// o ChatML não conhece entram no papel que ele conhece: um papel desconhecido
/// renderiza como texto solto e o modelo responde a ele como prosa, que é pior que
/// uma dobra de papel.
fn mensagens(brutas: &[MensagemBruta]) -> Vec<ChatMessage> {
    brutas
        .iter()
        .map(|bruta| {
            let papel = match bruta.role.as_str() {
                "system" | "developer" => "system",
                "tool" | "function" => "tool",
                "assistant" => "assistant",
                _ => "user",
            };
            let mut mensagem =
                ChatMessage { role: papel.to_string(), content: texto_de(&bruta.content), tool_calls: None };
            let chamadas = bruta.tool_calls.as_deref().unwrap_or_default();
            // O template só lê `tool_calls` de um turno de assistente; em outro
            // papel o campo seria uma promessa que nenhum template cumpre.
            if papel == "assistant" && !chamadas.is_empty() {
                mensagem.tool_calls = Some(
                    chamadas
                        .iter()
                        .map(|chamada| ToolCall {
                            name: chamada.function.name.clone(),
                            arguments: argumentos_do_texto(&chamada.function.arguments),
                        })
                        .collect(),
                );
            }
            mensagem
        })
        .collect()
}

/// Os argumentos de uma chamada chegam como *string* JSON, que é a forma da
/// OpenAI. Um corpo que não parseia vira objeto vazio: o histórico continua
/// íntegro e o modelo vê a chamada que ele mesmo fez, não um texto solto no lugar
/// dela.
fn argumentos_do_texto(texto: &str) -> Value {
    if texto.trim().is_empty() {
        return Value::Object(Map::new());
    }
    serde_json::from_str(texto).unwrap_or_else(|_| Value::Object(Map::new()))
}

/// O recorte das ferramentas pedidas: só `type: "function"` com nome. O campo
/// `alvo` sai do esquema da própria ferramenta para que a régua de escrita do
/// aplicativo continue valendo para um catálogo que veio de fora.
fn especificacoes(brutas: &[FerramentaBruta]) -> Vec<ToolSpec> {
    brutas
        .iter()
        .filter(|f| f.tipo.is_empty() || f.tipo == "function")
        .filter(|f| !f.function.name.trim().is_empty())
        .map(|f| ToolSpec {
            name: f.function.name.clone(),
            description: f.function.description.clone(),
            parameters: f.function.parameters.clone(),
            alvo: Alvo::do_esquema(&f.function.parameters),
        })
        .collect()
}

/// A amostragem do pedido sobre a do dono: o que o cliente não mandou continua
/// sendo o que está gravado em `geracao.json`. O teto de tokens pedido é cortado
/// na janela, que é o que a placa suporta.
fn amostragem(
    ajustes: &geracao::Ajustes,
    pedido: &PedidoBruto,
    janela: usize,
) -> SamplingParams {
    let base = ajustes.amostragem();
    SamplingParams {
        temperature: pedido.temperature.map(f64::from).unwrap_or(base.temperature),
        top_k: base.top_k,
        top_p: pedido.top_p.map(f64::from).or(base.top_p),
        repeat_penalty: base.repeat_penalty,
        repeat_last_n: base.repeat_last_n,
        seed: base.seed,
        max_tokens: pedido
            .max_tokens
            .filter(|n| *n > 0)
            .map_or(base.max_tokens, |n| n.min(janela.max(1))),
    }
}

/// O que o pedido traz pronto para o motor, já convertido.
struct Trabalho {
    conversa: Vec<ChatMessage>,
    ferramentas: Vec<ToolSpec>,
    nomes: Vec<String>,
    paradas_cliente: Vec<String>,
    amostragem: SamplingParams,
    thinking: bool,
    /// O id devolvido em cada chunk. É o que o cliente pediu, com o da ficha por
    /// baixo quando ele não pediu nada: um cliente que manda `model` tem de
    /// receber de volta o próprio nome, e um que não manda não pode receber vazio.
    modelo: String,
    bytes: usize,
}

/// A recusa de um turno, com o código HTTP que a frase merece. Falha de motor é
/// 500 e pedido malformado é 400: um cliente que re-tenta um 500 re-tentaria para
/// sempre um pedido que nunca ia passar.
struct Falha {
    status: StatusCode,
    mensagem: String,
    codigo: &'static str,
}

impl Falha {
    fn nova(status: StatusCode, mensagem: String, codigo: &'static str) -> Self {
        Self { status, mensagem, codigo }
    }

    fn json(&self) -> Value {
        json!({
            "error": { "message": self.mensagem, "type": "server_error", "code": self.codigo },
        })
    }
}

/// As três coisas que todo chunk precisa repetir.
struct Cabecalho {
    id: String,
    criado: u64,
    modelo: String,
}

impl Cabecalho {
    fn novo(turno: u64, modelo: &str) -> Self {
        Self {
            // Milissegundo + identidade do turno: dois pedidos no mesmo
            // milissegundo têm ids diferentes, e o id do chunk é o que um log
            // externo cita quando algo deu errado.
            id: format!("chatcmpl-{turno}-{}", agora_milissegundos()),
            criado: agora_sistemas(),
            modelo: modelo.to_string(),
        }
    }

    /// O invólucro comum de toda resposta. `objeto` é o que distingue o fluxo do
    /// corpo único: um cliente que lê o campo para escolher como interpretar o
    /// corpo veria uma resposta inteira como se fosse mais um pedaço dele.
    fn corpo(&self, escolha: Value, uso: Option<Value>, objeto: &str) -> Value {
        match uso {
            Some(uso) => json!({
                "id": self.id, "object": objeto, "created": self.criado,
                "model": self.modelo, "choices": [escolha], "usage": uso,
            }),
            None => json!({
                "id": self.id, "object": objeto, "created": self.criado,
                "model": self.modelo, "choices": [escolha],
            }),
        }
    }

    /// A primeira linha do fluxo: o papel do turno, com o conteúdo vazio. Um
    /// cliente que monta a resposta por delta precisa dele para saber que a
    /// resposta é de assistente e não de outro papel.
    fn papel(&self) -> String {
        dados(&self.corpo(
            json!({ "index": 0, "delta": { "role": "assistant", "content": "" }, "finish_reason": Value::Null }),
            None,
            CHUNK,
        ))
    }

    fn texto(&self, texto: &str) -> String {
        dados(&self.corpo(
            json!({ "index": 0, "delta": { "content": texto }, "finish_reason": Value::Null }),
            None,
            CHUNK,
        ))
    }
}

/// Os dois `object` que a ponte escreve. Um chunk de fluxo e a resposta inteira
/// não são o mesmo objeto para quem escolhe o parser por esse campo.
const CHUNK: &str = "chat.completion.chunk";
const RESPOSTA: &str = "chat.completion";

/// O invólucro `data: …\n\n` do Server-Sent Events.
fn dados(valor: &Value) -> String {
    format!("data: {valor}\n\n")
}

/// O encerramento que todo cliente OpenAI espera. Ler isto como fim — e não o fim
/// do soquete — é o que separa «a resposta acabou» de «a conexão caiu».
const FIM: &str = "data: [DONE]\n\n";

/// Para onde as linhas do fluxo vão.
///
/// [`Emissor::Nulo`] é o pedido sem `stream`: o corpo corre igual, e o que ele
/// publicaria é descartado. Um segundo caminho de geração para a resposta única
/// seria dois comportamentos para uma única placa — e é só um deles que o teste
/// da forma cobre.
enum Emissor {
    Vivo(mpsc::Sender<Bytes>),
    Nulo,
}

impl Emissor {
    /// Manda uma linha. `false` é o cliente que foi embora: quem chama acende o
    /// cancelador e a placa para na próxima token, com o turno devolvido.
    fn linha(&mut self, texto: &str) -> bool {
        match self {
            Emissor::Vivo(fila) => fila.blocking_send(Bytes::from(texto.to_string())).is_ok(),
            Emissor::Nulo => true,
        }
    }
}

/// O que a ponte ainda deve ao cliente no fim do turno: a prosa que ficou depois
/// da chamada de ferramenta, a chamada estruturada e a conta.
///
/// É um tipo à parte porque as duas saídas — o fluxo em chunks e o corpo único —
/// têm de concordar sobre o que o modelo disse. Uma resposta que existisse só em
/// uma das duas formas seria um turno diferente conforme o cliente pede `stream`.
struct Resposta {
    cabecalho: Cabecalho,
    /// A prosa que o cliente vê: o texto do motor sem os blocos de chamada.
    texto: String,
    chamadas: Vec<ToolCall>,
    uso: Uso,
    motivo: StopReason,
}

impl Resposta {
    /// `tool_calls` tem prioridade sobre o motivo: as duas coisas são verdadeiras
    /// ao mesmo tempo (o modelo chamou e a janela fechou) e o que decide o que o
    /// cliente faz em seguida é a chamada.
    fn finish(&self) -> &'static str {
        if !self.chamadas.is_empty() {
            return "tool_calls";
        }
        match self.motivo {
            StopReason::MaxTokens | StopReason::ContextFull => "length",
            // Cancelado é o botão Parar ou o soquete que fechou: o cliente lê
            // «acabou» com o que já tem. Não há código OpenAI para isto, e
            // inventar um que o leitor deles não conhece seria pior que `stop`.
            _ => "stop",
        }
    }

    fn uso_json(&self) -> Value {
        json!({
            "prompt_tokens": self.uso.entrada,
            "completion_tokens": self.uso.saida,
            "total_tokens": self.uso.entrada + self.uso.saida,
            "prompt_tokens_details": { "cached_tokens": self.uso.em_cache },
        })
    }

    fn chunk_texto(&self, texto: &str) -> String {
        self.cabecalho.texto(texto)
    }

    /// As chamadas no formato incremental da OpenAI: uma linha por chamada, com
    /// `index` próprio, para que dois pedidos paralelos não tenham os argumentos
    /// do segundo emendados no corpo do primeiro.
    fn chunk_chamadas(&self) -> Vec<String> {
        self.chamadas
            .iter()
            .enumerate()
            .map(|(pos, chamada)| {
                dados(&self.cabecalho.corpo(
                    json!({ "index": 0, "delta": { "tool_calls": [{
                        "index": pos,
                        "id": format!("call_{pos}"),
                        "type": "function",
                        "function": {
                            "name": chamada.name,
                            "arguments": chamada.arguments.to_string(),
                        },
                    }] }, "finish_reason": Value::Null }),
                    None,
                    CHUNK,
                ))
            })
            .collect()
    }

    /// A última linha com `choices`. É aqui que a conta mora, e não num chunk só de
    /// `usage` com `choices` vazio: o leitor desta casa só enxerga `usage` dentro
    /// de um chunk que ainda tem escolha, e uma conta que ele não lê vira estimativa.
    fn chunk_final(&self) -> String {
        dados(&self.cabecalho.corpo(
            json!({ "index": 0, "delta": {}, "finish_reason": self.finish() }),
            Some(self.uso_json()),
            CHUNK,
        ))
    }

    fn corpo_json(&self) -> Value {
        let chamadas: Vec<Value> = self
            .chamadas
            .iter()
            .enumerate()
            .map(|(pos, chamada)| {
                json!({
                    "id": format!("call_{pos}"),
                    "type": "function",
                    "function": { "name": chamada.name, "arguments": chamada.arguments.to_string() },
                })
            })
            .collect();
        let mut mensagem = Map::new();
        mensagem.insert("role".into(), Value::String("assistant".into()));
        mensagem.insert(
            "content".into(),
            if self.texto.is_empty() && !chamadas.is_empty() {
                Value::Null
            } else {
                Value::String(self.texto.clone())
            },
        );
        if !chamadas.is_empty() {
            mensagem.insert("tool_calls".into(), Value::Array(chamadas));
        }
        let escolha = json!({ "index": 0, "message": Value::Object(mensagem), "finish_reason": self.finish() });
        self.cabecalho.corpo(escolha, Some(self.uso_json()), RESPOSTA)
    }
}

/// O que do texto gerado pode sair pela ponte enquanto ele nasce.
///
/// Duas coisas seguram a cauda: uma parada que ainda pode fechar — o motor emite
/// [`Emission::Replace`] quando o marcador saiu partido — e o começo de uma chamada
/// de ferramenta. Nenhuma das duas aparece no texto que o cliente lê, e mostrar o
/// trecho antes de saber é escrever `arquitetur` e ter de apagá-lo, o que o formato
/// da OpenAI não permite: chunk escrito é chunk entregue.
struct Prosa {
    bruto: String,
    /// Quantos bytes do acumulado já saíram.
    saido: usize,
}

impl Prosa {
    fn novo() -> Self {
        Self { bruto: String::new(), saido: 0 }
    }

    /// Anexa uma emissão do motor e devolve o texto novo que pode ser mostrado.
    fn empurrar(&mut self, emissao: Emission, marcas: &[String]) -> Option<String> {
        match emissao {
            Emission::Delta(texto) => self.bruto.push_str(&texto),
            Emission::Replace(texto) => {
                // O motor retractou: o acumulado passa a ser exatamente o que ele
                // disse. A rede de parada do próprio motor já corta antes do
                // marcador inteiro, então o que saiu nunca passou daqui — mas o
                // índice é ajustado por segurança, fatiar no meio de um caractere
                // panicaria a thread bloqueante que segura o motor.
                self.bruto = texto;
                if self.saido > self.bruto.len() {
                    self.saido = limite_de_char(&self.bruto, self.bruto.len());
                }
            }
        }
        // Duas situações, dois cortes: uma parada inteira que já começou no acumulado
        // é uma fronte — o que vem depois dela não é prosa e não sai. Sem nenhuma
        // inteira, só a cauda pendurada é que segura, porque o motor ainda pode
        // acabar de escrever o marcador na próxima token.
        let corte = match parada(&self.bruto, marcas) {
            Some(inicio) => inicio,
            None => seguro(&self.bruto, marcas).len(),
        };
        let liberado = limite_de_char(&self.bruto, corte);
        if liberado <= self.saido {
            return None;
        }
        let novo = self.bruto[self.saido..liberado].to_string();
        self.saido = liberado;
        Some(novo)
    }

    /// O texto que o cliente recebeu até aqui.
    fn saido(&self) -> &str {
        &self.bruto[..self.saido]
    }

    /// O que falta para o texto autoritativo ao fim da geração. `None` quando o
    /// que saiu não é prefixo dele — um bloco de chamada em JSON no meio da prosa é
    /// o único caminho até aí, e o SSE não retracta: o cliente fica com o que
    /// recebeu e a chamada estruturada continua saindo inteira.
    fn cauda<'a>(&self, autoritativo: &'a str) -> Option<&'a str> {
        let restante = autoritativo.strip_prefix(self.saido())?;
        (!restante.is_empty()).then_some(restante)
    }
}

/// O maior índice `<= n` que cai numa borda de caractere.
fn limite_de_char(texto: &str, n: usize) -> usize {
    let mut corte = n.min(texto.len());
    while corte > 0 && !texto.is_char_boundary(corte) {
        corte -= 1;
    }
    corte
}

/// O que faz um pedido merecer a placa: existir uma fala para responder. Um corpo
/// só de `system` não tem — o template renderiza o turno do usuário contra nada e
/// a placa fabrica a pergunta. Recusar é mais honesto que deixar o modelo inventar.
fn tem_pedido(conversa: &[ChatMessage]) -> bool {
    conversa.iter().any(|m| m.role == "user" || m.role == "tool")
}

/// Quem pode servir este pedido.
///
/// A reserva é a porta normal: quem chega com a placa em uso fica atrás da fila e
/// recebe a recusa nomeada, em vez de esperar em silêncio atrás do turno de quem
/// está no teclado. A exceção tem de ter um nome e uma prova, porque é ela que fecha
/// a cadeia da rota: o turno que responde pelo `opencode` chama a ponte, e o que
/// chega aqui é ele chegando por um caminho mais longo — não um segundo cliente.
/// Ser dono por empréstimo exige o sigilo com que a rota foi levantada, e só vale
/// enquanto o turno que a abriu continua sendo o ativo.
fn dono_do_pedido(ai: &Arc<AiRuntime>, esperado: &str) -> Option<Dona> {
    ai.reservar_dono()
        .map(Dona::Propria)
        .or_else(|| ai.turno_da_rota(esperado).map(Dona::Emprestada))
}

/// O turno: a conversa entregue ao motor, o fluxo devolvido ao cliente e a linha
/// na folha.
///
/// As recusas antes de tocar na placa — corpo malformado, pedido sem conteúdo,
/// ponte sem modelo, placa ocupada — saem pelo código e pela frase que dizem qual
/// delas foi, porque «a ponte não respondeu» não é diagnóstico. Nenhuma delas vira
/// linha de folha: vira o contador do painel, pelo motivo dito no topo do módulo.
async fn turno(
    ai: Arc<AiRuntime>,
    registro: Arc<Registro>,
    recusas: Arc<AtomicU64>,
    esperado: Arc<String>,
    bruto: Bytes,
) -> Response<Corpo> {
    let negar = |status, mensagem: String, codigo: &'static str| {
        recusas.fetch_add(1, Ordering::Relaxed);
        erro(status, mensagem, codigo)
    };
    let Ok(pedido) = serde_json::from_slice::<PedidoBruto>(&bruto) else {
        return negar(
            StatusCode::BAD_REQUEST,
            tr("erros.ponteCorpo", &[]),
            "invalid_json",
        );
    };
    let conversa = mensagens(&pedido.messages);
    if !tem_pedido(&conversa) {
        return negar(
            StatusCode::BAD_REQUEST,
            tr("erros.ponteSemPedido", &[]),
            "no_messages",
        );
    }
    let Some(spec) = modelo_da(&ai) else {
        return negar(StatusCode::NOT_FOUND, tr("erros.ponteSemModelo", &[]), "no_model");
    };
    // A exceção mora em `dono_do_pedido`: o turno emprestado é o mesmo turno, obedece
    // ao Parar do dono e escreve a linha da folha com a identidade dele.
    let Some(dono) = dono_do_pedido(&ai, &esperado) else {
        return negar(StatusCode::CONFLICT, tr("erros.ponteOcupado", &[]), "engine_busy");
    };
    let ajustes = ai.ajustes();
    let janela = ai.janela().unwrap_or(ajustes.contexto as usize);
    let ferramentas = especificacoes(&pedido.tools);
    let nomes: Vec<String> = ferramentas.iter().map(|f| f.name.clone()).collect();
    let modelo = match pedido.model.trim() {
        "" => spec.id.to_string(),
        pedido => pedido.to_string(),
    };
    let trabalho = Trabalho {
        conversa,
        ferramentas,
        nomes,
        paradas_cliente: pedido.stop.as_ref().map(|s| s.lista()).unwrap_or_default(),
        amostragem: amostragem(&ajustes, &pedido, janela),
        thinking: ajustes.pensamento,
        modelo,
        bytes: bruto.len(),
    };
    let fluido = pedido.stream;
    let (enviar, fila) = mpsc::channel::<Bytes>(FILA_FLUXO);
    let emissor = if fluido { Emissor::Vivo(enviar) } else { Emissor::Nulo };
    let dentro = Arc::clone(&ai);
    let folha = Arc::clone(&registro);
    let rodando = tokio::task::spawn_blocking(move || {
        corpo_do_turno(&dentro, &folha, spec, dono, trabalho, fluido, emissor)
    });

    if !fluido {
        return match rodando.await {
            Ok(Ok(resposta)) => {
                responder(StatusCode::OK, &resposta.corpo_json(), "application/json")
            }
            Ok(Err(falha)) => erro(falha.status, falha.mensagem, &falha.codigo),
            Err(e) => erro(
                StatusCode::INTERNAL_SERVER_ERROR,
                tr("erros.ponteTurno", &[("detalhe", &e.to_string())]),
                "turn_failed",
            ),
        };
    }

    // A tarefa é solta de propósito: descartar o `JoinHandle` de um
    // `spawn_blocking` não cancela o corpo — ele corre até o fim, e o fim é quem
    // devolve a reserva do motor. Esperar por ele aqui seria segurar a resposta
    // inteira antes de fluir, que é o que o `stream` veio evitar.
    drop(rodando);
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header("cache-control", "no-store")
        .body(Either::Right(Fluxo { fila }))
        .expect("resposta de cabeçalhos fixos é sempre construtível")
}

/// O corpo bloqueante do turno: a geração, a folha e — com o fluxo já aberto — o
/// erro escrito dentro do próprio fluxo.
///
/// É um só caminho para as duas formas de resposta. Duas implementações do turno,
/// uma para `stream: true` e outra para o corpo único, é o lugar de onde vêm as
/// respostas divergentes.
fn corpo_do_turno(
    ai: &Arc<AiRuntime>,
    registro: &Arc<Registro>,
    spec: &'static catalog::ModelSpec,
    dono: Dona,
    trabalho: Trabalho,
    fluido: bool,
    mut emissor: Emissor,
) -> Result<Resposta, Falha> {
    let inicio = Instant::now();
    let resultado = gerar_na_placa(ai, spec, &trabalho, &dono, fluido, &mut emissor);
    let duracao = inicio.elapsed();
    registrar_turno(registro, spec, &trabalho, dono.id(), duracao, &resultado);
    // Com o status 200 já entregue, o que resta de um erro é dizê-lo no fluxo e
    // fechar sem `[DONE]`: o cliente lê um turno interrompido em vez de uma
    // resposta vazia, que é a leitura que faria ele re-tentar para sempre.
    if let (true, Err(falha)) = (fluido, &resultado) {
        let _ = emissor.linha(&dados(&falha.json()));
    }
    drop(dono);
    resultado
}

/// A linha do turno na folha de ações: o ato, não o texto.
///
/// A duração mede o turno inteiro — carga do motor inclusa —, porque é o número
/// que responde «quantocustou a placa alimentar esse cliente externo». As contas de
/// tokens entram quando a geração aconteceu: um turno que falhou ao carregar o
/// modelo não tem conta a mostrar, e inventar zero seria ler o registro como
/// «não custou nada».
fn registrar_turno(
    registro: &Arc<Registro>,
    spec: &catalog::ModelSpec,
    trabalho: &Trabalho,
    turno: u64,
    duracao: Duration,
    resultado: &Result<Resposta, Falha>,
) {
    let mut argumentos = Map::new();
    argumentos.insert("modelo".into(), Value::String(spec.id.to_string()));
    argumentos.insert("mensagens".into(), Value::from(trabalho.conversa.len() as u64));
    argumentos.insert("ferramentas".into(), Value::from(trabalho.nomes.len() as u64));
    argumentos.insert("bytes".into(), Value::from(trabalho.bytes as u64));
    let falha = match resultado {
        Ok(resposta) => {
            argumentos.insert("entrada".into(), Value::from(resposta.uso.entrada as u64));
            argumentos.insert("saida".into(), Value::from(resposta.uso.saida as u64));
            argumentos
                .insert("chamadas".into(), Value::from(resposta.chamadas.len() as u64));
            None
        }
        Err(falha) => Some(falha.mensagem.clone()),
    };
    let mut entrada = Entrada::abrir(
        PROVEDOR,
        "completar",
        ToolEffect::Rede,
        AgentMode::Default,
        Veredicto::Aprovada,
        Some(turno),
        &argumentos,
    );
    entrada.fechar(
        duracao.as_millis() as u64,
        falha.is_none(),
        falha.as_deref(),
    );
    let _ = registro.registrar(&entrada);
}

/// A placa na mão: renderizar, gerar, fluir.
///
/// Tudo o que toca o motor cabe aqui, e uma vez só. O `guard` do motor é segurado
/// a geração inteira — é o que serializa um turno por vez sobre o KV cache — e a
/// reserva de turno tomada lá fora é o que diz ao aplicativo que a placa está
/// ocupada. As duas juntas são a razão de um pedido externo não poder correr atrás
/// da conversa digitada.
fn gerar_na_placa(
    ai: &Arc<AiRuntime>,
    spec: &'static catalog::ModelSpec,
    trabalho: &Trabalho,
    dono: &Dona,
    fluido: bool,
    emissor: &mut Emissor,
) -> Result<Resposta, Falha> {
    let cabecalho = Cabecalho::novo(dono.id(), &trabalho.modelo);
    let cancel = dono.cancel();
    let mut guard = ai.acquire(spec).map_err(|e| {
        Falha::nova(
            StatusCode::INTERNAL_SERVER_ERROR,
            tr("erros.ponteCarregar", &[("detalhe", &e.to_string())]),
            "model_load_failed",
        )
    })?;
    let Some(loaded) = guard.as_mut() else {
        return Err(Falha::nova(
            StatusCode::INTERNAL_SERVER_ERROR,
            tr("erros.ponteDescarregado", &[]),
            "model_unloaded",
        ));
    };
    // O template é o dos pesos carregados, o mesmo que a conversa usa: a ponte não
    // tem gramática própria, e é por isso que a chamada de ferramenta que ela lê no
    // texto é a que aquele modelo aprendeu a escrever.
    let render = loaded.template.render(
        &trabalho.conversa,
        &trabalho.ferramentas,
        trabalho.thinking,
    ).map_err(|e| {
        Falha::nova(
            StatusCode::INTERNAL_SERVER_ERROR,
            tr("erros.ponteTemplate", &[("detalhe", &e.to_string())]),
            "template_failed",
        )
    })?;
    let ids = loaded.engine.codificar(&render).map_err(|e| {
        Falha::nova(
            StatusCode::INTERNAL_SERVER_ERROR,
            tr("erros.ponteTokenizar", &[("detalhe", &e.to_string())]),
            "tokenize_failed",
        )
    })?;
    let mut paradas = loaded.engine.paradas().to_vec();
    for extra in &trabalho.paradas_cliente {
        if !extra.is_empty() && !paradas.iter().any(|p| p == extra) {
            paradas.push(extra.clone());
        }
    }
    // A chamada de ferramenta é parada para a PROSA e não é parada para o MOTOR.
    // Cortar no marcador deixaria o corpo do arquivo de fora — e o corpo é o motivo
    // de a chamada existir. As paradas de geração vão para o motor; a lista visível
    // é a mesma, com o marcador de chamada acrescentado.
    let mut marcas = paradas.clone();
    marcas.push(CALL_OPEN.to_string());

    if fluido && !emissor.linha(&cabecalho.papel()) {
        cancel.store(true, Ordering::Relaxed);
    }

    let nomes: Vec<&str> = trabalho.nomes.iter().map(String::as_str).collect();
    // Sem ferramenta declarada não há chamada a reportar: um marcador escrito pelo
    // modelo é prosa, e é ele que o cliente tem nas mãos — a ponte não executa
    // ferramenta nenhuma por conta própria, e não teria com quem falar.
    let com_chamadas = !nomes.is_empty();
    let prompt = Prompt { texto: render, ids };
    let mut prosa = Prosa::novo();
    let gerada = loaded
        .engine
        .gerar(&prompt, &trabalho.amostragem, &paradas, &cancel, &mut |emissao| {
            let Some(novo) = prosa.empurrar(emissao, &marcas) else {
                return;
            };
            if !emissor.linha(&cabecalho.texto(&novo)) {
                // O cliente foi embora no meio do turno: a placa para na próxima
                // token em vez de gerar uma resposta que ninguém vai ler.
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .map_err(|e| {
            Falha::nova(
                StatusCode::INTERNAL_SERVER_ERROR,
                tr("erros.ponteGerar", &[("detalhe", &e.to_string())]),
                "generation_failed",
            )
        })?;

    let chamadas = if com_chamadas { parse_tool_calls(&gerada.text, &nomes) } else { Vec::new() };
    let texto = if com_chamadas {
        strip_tool_calls(&gerada.text, &nomes)
    } else {
        gerada.text.trim().to_string()
    };
    let resposta = Resposta {
        cabecalho,
        texto,
        chamadas,
        uso: Uso {
            entrada: gerada.prompt_tokens,
            saida: gerada.generated_tokens,
            em_cache: gerada.reused_tokens,
        },
        motivo: gerada.stop,
    };
    if fluido {
        for linha in linhas_finais(&prosa, &resposta) {
            let _ = emissor.linha(&linha);
        }
    }
    Ok(resposta)
}

/// O que falta escrever depois que a geração acabou, na ordem em que o cliente lê: a
/// cauda que a régua segurou, as chamadas, a linha do fim com a conta e o
/// `data: [DONE]`.
///
/// Vive como função separada porque é aqui que mora a regra que o SSE não perdoa —
/// chunk escrito é chunk entregue, e o que ficou na mão da rede tem de sair agora ou
/// está perdido. É também o pedaço do turno que se pode conferir sem placa.
fn linhas_finais(prosa: &Prosa, resposta: &Resposta) -> Vec<String> {
    let mut linhas = Vec::new();
    // `None` quando o que saiu não é prefixo do texto final: a chamada estruturada
    // continua saindo inteira de qualquer forma.
    if let Some(cauda) = prosa.cauda(&resposta.texto) {
        linhas.push(resposta.chunk_texto(cauda));
    }
    linhas.extend(resposta.chunk_chamadas());
    linhas.push(resposta.chunk_final());
    linhas.push(FIM.to_string());
    linhas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::chat::inicio_de_chamada;
    use crate::ai::provedores::fatiar;
    use std::path::{Path, PathBuf};

    /// A pasta temporária representa o PC sem nenhum GGUF baixado — o estado que a
    /// ponte tem de recusar pelo nome, e não com uma resposta vazia.
    fn raiz_de_teste(nome: &str) -> PathBuf {
        let pasta =
            std::env::temp_dir().join(format!("aether-ponte-{}-{nome}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).expect("criar pasta temporária é trivial");
        pasta
    }

    fn runtime(pasta: &Path) -> Arc<AiRuntime> {
        Arc::new(AiRuntime::new(
            pasta.join("models"),
            vec![pasta.to_path_buf()],
            pasta.join("geracao.json"),
            pasta.join("adaptadores.json"),
        ))
    }

    fn resposta(motivo: StopReason, chamadas: Vec<ToolCall>) -> Resposta {
        Resposta {
            cabecalho: Cabecalho {
                id: "chatcmpl-teste".into(),
                criado: 1_700_000_000,
                modelo: "modelo-teste".into(),
            },
            texto: "são 146 linhas".into(),
            chamadas,
            uso: Uso { entrada: 31, saida: 7, em_cache: 24 },
            motivo,
        }
    }

    /// As linhas de um turno fluido, na ordem em que a ponte as escreve.
    /// As linhas de um turno fluido, na ordem em que a ponte as escreve: a mesma
    /// função do turno, com a prosa ainda inteira na mão da rede.
    fn fluxo(resposta: &Resposta) -> Vec<String> {
        let mut linhas = vec![resposta.cabecalho.papel()];
        linhas.extend(linhas_finais(&Prosa::novo(), resposta));
        linhas
    }

    // -----------------------------------------------------------------------
    // Quem entra, e o que a ponte serve
    // -----------------------------------------------------------------------

    #[test]
    fn a_ponte_exige_o_token_exato() {
        let mut cabecalhos = HeaderMap::new();
        cabecalhos.insert(AUTHORIZATION, HeaderValue::from_str("Bearer sigilo-123").unwrap());
        assert!(autorizado("sigilo-123", &cabecalhos));
        // O prefixo em minúscula é o mesmo cabeçalho: HTTP não grita a gramática.
        cabecalhos.insert(AUTHORIZATION, HeaderValue::from_str("bearer sigilo-123").unwrap());
        assert!(autorizado("sigilo-123", &cabecalhos));
        cabecalhos.insert(AUTHORIZATION, HeaderValue::from_str("Bearer sigilo-124").unwrap());
        assert!(!autorizado("sigilo-123", &cabecalhos), "um byte a mais é outra chave");
        cabecalhos.insert(AUTHORIZATION, HeaderValue::from_str("sigilo-123").unwrap());
        assert!(!autorizado("sigilo-123", &cabecalhos), "sem o prefixo não há apresentante");
        assert!(!autorizado("sigilo-123", &HeaderMap::new()), "sem cabeçalho não há cliente");
    }

    #[test]
    fn sem_porta_de_pe_nao_ha_segredo_que_autorize() {
        // O caso vazio é o que uma cópia da comparação costuma esquecer: um
        // esperado vazio igualado a um vazio enviado abriria a ponte para todos.
        let mut cabecalhos = HeaderMap::new();
        cabecalhos.insert(AUTHORIZATION, HeaderValue::from_str("Bearer ").unwrap());
        assert!(!autorizado("", &cabecalhos));
        assert!(!autorizado("", &HeaderMap::new()));
    }

    /// Pedir a ponte já publicada tem de responder com o que está de pé. Foi assim que
    /// o app real travou: a segunda chamada chamava `estado` ainda segurando a trava de
    /// `ativa`, e uma `Mutex` não é reentrante — o turno ficava preso com a reserva na
    /// mão e nenhum chat seguinte começava.
    ///
    /// A prova mora fora do runtime da ponte de propósito: um `Mutex` travado não
    /// devolve o controle, então nenhum `timeout` dentro do mesmo futuro dispararia — o
    /// teste penduraria a suíte em vez de falhar. Aqui a ponte trabalha numa thread e a
    /// main espera com prazo: travou, o prazo vence e o teste diz qual era a trava.
    #[test]
    fn a_ponte_ja_publicada_responde_em_vez_de_esperar_por_si_mesma() {
        let raiz = raiz_de_teste("ponte-publica-duas-vezes");
        let ponte = Arc::new(Ponte::novo(
            runtime(&raiz),
            crate::registro::Registro::em_memoria().expect("registro de teste na memória"),
        ));
        let (entrega, recebe) = std::sync::mpsc::channel();
        let sonda = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime da sonda");
            let feito = runtime.block_on(async move {
                let primeira = ponte.abrir().await?;
                let segunda = ponte.abrir().await?;
                ponte.fechar().await?;
                Ok::<_, anyhow::Error>((primeira, segunda))
            });
            let _ = entrega.send(feito);
        });
        let ((primeiro, sigilo_um), (segundo, sigilo_dois)) = recebe
            .recv_timeout(Duration::from_secs(20))
            .expect("a segunda publicação travou: `abrir` chamou `estado` com a própria trava na mão")
            .expect("publicar responde");
        // A mesma porta e o mesmo segredo: idempotente é não trocar nada em pé.
        assert_eq!(primeiro.porta, segundo.porta, "a segunda chamada abriu outra porta");
        assert_eq!(primeiro.url, segundo.url, "o endereço mudou sob a rota");
        assert_eq!(sigilo_um, sigilo_dois, "o segredo trocou no meio do caminho");
        let _ = sonda;
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn o_id_fixado_do_dono_vence_o_roteador() {
        let pasta = raiz_de_teste("fixado");
        let ai = runtime(&pasta);
        let ajustes = geracao::Ajustes { modelo: "qualquer-modelo".into(), ..Default::default() };
        ai.ajustar(ajustes).expect("gravar as escalas num caminho temporário");
        assert_eq!(id_servido(&ai).as_deref(), Some("qualquer-modelo"));
        assert!(
            modelo_da(&ai).is_none(),
            "catalogado ou não, sem os pesos em disco a ponte não atende"
        );
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn sem_fixado_e_sem_carga_nao_ha_o_que_servir() {
        let pasta = raiz_de_teste("vazio");
        let ai = runtime(&pasta);
        assert_eq!(id_servido(&ai), None);
        assert!(modelo_da(&ai).is_none());
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_lista_publica_o_modelo_que_existe() {
        let pasta = raiz_de_teste("lista");
        let ai = runtime(&pasta);
        let vazio = modelos(&ai);
        assert_eq!(vazio["data"].as_array().map(Vec::len), Some(0));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    // -----------------------------------------------------------------------
    // A exceção da fila: o turno que respondeu pelo `opencode` volta pela ponte
    // -----------------------------------------------------------------------

    #[test]
    fn um_pedido_de_fora_nao_fura_a_fila_de_quem_digita() {
        let pasta = raiz_de_teste("fila");
        let ai = runtime(&pasta);
        let reserva = ai.reservar_dono().expect("a placa está livre");
        // Sem rota aberta, nem o sigilo certo é apresentação: a recusa nomeada é o
        // que o cliente de fora lê, e não uma espera silenciosa atrás do turno.
        assert!(dono_do_pedido(&ai, "sigilo-da-rota").is_none());
        assert_eq!(ai.active_turn().map(|t| t.id), Some(reserva.id()));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn um_pedido_de_fora_com_a_placa_livre_e_o_dono_do_turno() {
        let pasta = raiz_de_teste("dono-de-fora");
        let ai = runtime(&pasta);
        let dono = dono_do_pedido(&ai, "sigilo-de-ninguem").expect("a placa está livre");
        assert!(matches!(dono, Dona::Propria(_)));
        let id = dono.id();
        // O pedido de fora entra na fila como o chat entra: tem identidade ativa,
        // a placa fica ocupada para o próximo e o botão Parar acha por ele.
        assert_eq!(ai.active_turn().map(|t| t.id), Some(id));
        assert!(ai.reservar_dono().is_none(), "a placa ficou livre durante o turno da ponte");
        assert!(ai.request_cancel(id), "o Parar não achou o turno da ponte");
        drop(dono);
        assert!(ai.active_turn().is_none(), "soltar o dono não devolveu a placa");
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_rota_aberta_empresta_o_turno_que_a_levantou() {
        let pasta = raiz_de_teste("emprestimo");
        let ai = runtime(&pasta);
        let reserva = ai.reservar_dono().expect("a placa está livre");
        let viva = ai
            .abrir_rota(reserva.id(), "sigilo-da-rota")
            .expect("o turno ativo abre a própria rota");
        // O sigilo é a apresentação, e só ele: quem levantou uma ponte própria e
        // conhece o endereço da nossa não empresta o turno de ninguém — nem com o
        // campo vazio, que é o caso que uma comparação distrata deixa passar.
        assert!(dono_do_pedido(&ai, "").is_none(), "um sigilo vazio abriu a placa");
        assert!(
            dono_do_pedido(&ai, "sigilo-de-outra-ponte").is_none(),
            "a ponte de fora tomou o turno emprestado sem o sigilo da rota"
        );
        let dono = dono_do_pedido(&ai, "sigilo-da-rota").expect("a volta da rota é o turno");
        assert!(matches!(dono, Dona::Emprestada(_)));
        // A identidade emprestada é a do dono: é ela que vai na linha da folha, e é
        // o Parar dele que corta a volta — um segundo botão não existe.
        assert_eq!(dono.id(), reserva.id());
        assert!(ai.request_cancel(reserva.id()), "o Parar não achou o turno ativo");
        assert!(dono.cancel().load(Ordering::Relaxed), "a volta ignoraria o botão Parar");
        drop(dono);
        // Servir a volta não devolve a placa: quem a emprestou continua dono até o
        // último token, e um segundo pedido de fora segue atrás da fila.
        assert_eq!(ai.active_turn().map(|t| t.id), Some(reserva.id()));
        assert!(ai.reservar_dono().is_none(), "o empréstimo liberou a placa no meio");
        // Fechada a rota — fim do turno, panic ou cancelamento —, o mesmo sigilo
        // volta a ser um cliente de fora.
        drop(viva);
        assert!(dono_do_pedido(&ai, "sigilo-da-rota").is_none());
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn o_sigilo_de_um_turno_velho_nao_reabre_a_placa() {
        let pasta = raiz_de_teste("replay");
        let ai = runtime(&pasta);
        let velho = ai.reservar_dono().expect("a placa está livre");
        let viva = ai
            .abrir_rota(velho.id(), "sigilo-da-rota")
            .expect("o turno ativo abre a própria rota");
        // O turno acabou sem fechar a rota (um panic no caminho): o slot de rota ainda
        // guarda o sigilo, mas a placa já é de outro turno, e um pedido chegando com o
        // sigilo gravado em algum lugar não tem dono a quem obedecer.
        ai.end(velho.id());
        let novo = ai.reservar_dono().expect("a placa voltou a estar livre");
        assert_ne!(velho.id(), novo.id());
        assert!(dono_do_pedido(&ai, "sigilo-da-rota").is_none());
        drop(viva);
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn a_rota_nao_se_abre_por_um_turno_que_nao_e_o_ativo() {
        let pasta = raiz_de_teste("rota-ajuda");
        let ai = runtime(&pasta);
        let reserva = ai.reservar_dono().expect("a placa está livre");
        assert!(
            ai.abrir_rota(reserva.id() + 1, "sigilo-da-rota").is_none(),
            "um turno que passou anotou a rota e a ponte ficou servindo por ele"
        );
        assert!(ai.turno_da_rota("sigilo-da-rota").is_none());
        let _ = std::fs::remove_dir_all(&pasta);
    }
    // -----------------------------------------------------------------------
    // A forma: o que a ponte escreve é o que um leitor OpenAI lê
    // -----------------------------------------------------------------------

    #[test]
    fn as_linhas_da_ponte_passam_pelo_leitor_da_rota_remota() {
        // A régua desta prova: o mesmo `fatiar` que lê um servidor OpenAI de verdade
        // tem de ler o fluxo da ponte e devolver a mesma resposta. É ele que a rota
        // remota usa, então uma ponte que quebrasse a forma da OpenAI quebraria o
        // provedor que apontasse para si mesma — e este teste é o único lugar onde
        // as duas pontas se encontram.
        let um = resposta(StopReason::Eos, Vec::new());
        let mut texto = String::new();
        let mut uso = None;
        let mut motivo = None;
        let mut fim = false;
        for linha in fluxo(&um) {
            let Some(fatia) = fatiar(&linha) else { continue };
            if let Some(novo) = fatia.texto {
                texto.push_str(&novo);
            }
            uso = fatia.uso.or(uso);
            motivo = fatia.motivo.or(motivo);
            fim = fim || fatia.fim;
        }
        assert_eq!(texto, "são 146 linhas", "o fluxo reassembla a resposta");
        assert_eq!(uso, Some(Uso { entrada: 31, saida: 7, em_cache: 24 }));
        assert_eq!(motivo, Some(StopReason::Eos));
        assert!(fim, "o [DONE] sai, e é ele que fecha o turno para o leitor");
    }

    #[test]
    fn a_conta_vem_na_linha_do_fim_e_nao_num_chunk_a_parte() {
        // Por que o `usage` mora no último chunk com `choices` e não num chunk só de
        // conta: o leitor desta casa só enxerga `usage` dentro de um chunk que ainda
        // tem escolha. Uma conta que ele não lê vira estimativa na tela — que é o
        // contrário do número real que a placa mediu.
        let um = resposta(StopReason::Eos, Vec::new());
        let ultimo = um.chunk_final();
        let fatia = fatiar(&ultimo).expect("a linha do fim é legível");
        assert_eq!(fatia.uso, Some(Uso { entrada: 31, saida: 7, em_cache: 24 }));
        assert_eq!(fatia.motivo, Some(StopReason::Eos));

        let solta = dados(&json!({
            "id": um.cabecalho.id, "object": "chat.completion.chunk", "model": um.cabecalho.modelo,
            "choices": [], "usage": { "prompt_tokens": 31, "completion_tokens": 7 },
        }));
        assert_eq!(fatiar(&solta), None, "chunk de conta sem escolha é invisível ao leitor");
    }

    #[test]
    fn o_corpo_unico_diz_a_mesma_coisa_que_o_fluxo() {
        // As duas saídas têm de concordar: um turno que existe só em uma delas é um
        // turno diferente conforme o cliente pede `stream`.
        let um = resposta(
            StopReason::Eos,
            vec![ToolCall { name: "local__ler_arquivo".into(), arguments: json!({"caminho": "a.txt"}) }],
        );
        let corpo = um.corpo_json();
        assert_eq!(corpo["object"], "chat.completion");
        assert_eq!(corpo["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(corpo["choices"][0]["message"]["tool_calls"][0]["function"]["name"], "local__ler_arquivo");
        assert_eq!(
            corpo["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            json!({"caminho": "a.txt"}).to_string(),
            "argumentos vão como string JSON, que é a forma da OpenAI"
        );
        assert_eq!(corpo["usage"]["total_tokens"], 38);
        assert_eq!(
            corpo["choices"][0]["message"]["content"],
            "são 146 linhas",
            "o texto dito continua sendo a resposta, com chamada ou sem ela"
        );
        // Sem texto, o campo é nulo e não string vazia: é o turno de quem só chamou
        // uma ferramenta, e um cliente que lê `content` antes de `tool_calls` tem de
        // ver a ausência, não uma resposta em branco.
        let mut so_chamada = resposta(
            StopReason::Eos,
            vec![ToolCall { name: "local__ler_arquivo".into(), arguments: json!({}) }],
        );
        so_chamada.texto = String::new();
        assert_eq!(so_chamada.corpo_json()["choices"][0]["message"]["content"], Value::Null);
    }

    #[test]
    fn o_teto_de_tokens_e_length_a_janela_cheia() {
        for (motivo, esperado) in [
            (StopReason::MaxTokens, "length"),
            (StopReason::ContextFull, "length"),
            (StopReason::Eos, "stop"),
            (StopReason::StopSequence, "stop"),
            (StopReason::Cancelled, "stop"),
        ] {
            assert_eq!(resposta(motivo, Vec::new()).finish(), esperado);
        }
        // A chamada tem prioridade sobre o motivo: as duas coisas são verdadeiras ao
        // mesmo tempo e o que decide o próximo passo do cliente é a chamada.
        let chamada = vec![ToolCall { name: "x".into(), arguments: json!({}) }];
        assert_eq!(resposta(StopReason::MaxTokens, chamada).finish(), "tool_calls");
    }
    // -----------------------------------------------------------------------
    // O que sai da placa enquanto ela fala
    // -----------------------------------------------------------------------

    /// Uma chamada começada e não terminada, na gramática que o aplicativo força
    /// no modelo — a mesma função que a continuação usa para reabrir o bloco.
    fn bloco() -> String {
        inicio_de_chamada("escrever_arquivo")
    }

    /// As marcas visíveis para a prosa: as paradas do motor mais o marcador de
    /// chamada, que é parada do texto e nunca do motor.
    fn marcas(paradas: &[&str]) -> Vec<String> {
        let mut todas: Vec<String> = paradas.iter().map(|p| p.to_string()).collect();
        todas.push(CALL_OPEN.to_string());
        todas
    }

    #[test]
    fn a_prosa_segura_o_comeco_de_um_chamado() {
        // O motor decodifica token a token: um chunk pode terminar no meio do
        // marcador. Escrever o pedaço na resposta e apagá-lo depois não existe no
        // formato da OpenAI, que não retracta — então o pedaço não sai.
        let sinal = marcas(&[]);
        // A partido ao meio do marcador real, tirado do próprio nome: um teste que
        // escrevesse outro marcador estaria provando a régua de outro modelo.
        let metade = &CALL_OPEN[..CALL_OPEN.len() / 2];
        let resto = &CALL_OPEN[CALL_OPEN.len() / 2..];
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta(format!("olá {metade}")), &sinal),
            Some("olá ".into())
        );
        assert_eq!(prosa.empurrar(Emission::Delta(resto.to_string()), &sinal), None);
        assert_eq!(prosa.saido(), "olá ", "o marcador não passa pela porta");
    }

    #[test]
    fn a_prosa_devolve_o_que_a_rede_segurou_por_prudencia() {
        // Um sinal de menor no fim de uma resposta que nunca virou chamada: a rede
        // segurou por dúvida e o turno acabou. É a cauda autoritativa que devolve o
        // caractere — sem ela a ponte esconderia do cliente texto que o modelo disse.
        let sinal = marcas(&[]);
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta("a cauda <".into()), &sinal),
            Some("a cauda ".into())
        );
        assert_eq!(prosa.cauda("a cauda <"), Some("<"));
    }

    #[test]
    fn a_prosa_nao_devolve_o_bloco_de_um_chamado_aberto() {
        // Chamada começada e não terminada é o teto de tokens no meio de um corpo de
        // arquivo. O corte é na frente do marcador, não só na cauda: o que veio
        // depois dele não é prosa e o cliente não pode recebê-lo duas vezes.
        let sinal = marcas(&[]);
        let bruto = format!("antes {}\nv.txt", bloco());
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta(bruto.clone()), &sinal),
            Some("antes ".into())
        );
        let autoritativo = strip_tool_calls(&bruto, &["escrever_arquivo"]);
        assert_eq!(prosa.cauda(&autoritativo), None, "a chamada aberta não vira prosa");
        assert_eq!(prosa.saido(), "antes ");
    }

    #[test]
    fn a_prosa_nao_deixa_a_chamada_vazar() {
        let sinal = marcas(&[]);
        let bruto = format!("vou escrever.{}{}\nv.txt", bloco(), CALL_OPEN);
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta(bruto), &sinal),
            Some("vou escrever.".into())
        );
        assert!(!prosa.saido().contains("escrever_arquivo"), "a ferramenta não é prosa");
    }

    #[test]
    fn um_replace_que_encurta_nao_panic_nem_repete() {
        // O retract do motor corta uma parada que saiu partida. Um índice depois do
        // fim do texto panicaria a thread bloqueante que segura o motor — o pior
        // lugar possível para um pânico, porque o turno ficaria ocupado para sempre.
        let sinal = marcas(&["<|end|>"]);
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta("bom texto <|en".into()), &sinal),
            Some("bom texto ".into())
        );
        assert_eq!(prosa.empurrar(Emission::Replace("bom texto".into()), &sinal), None);
        assert_eq!(prosa.saido(), "bom texto");
        // O índice aponta para o fim do texto novo: a token seguinte sai uma vez.
        assert_eq!(prosa.empurrar(Emission::Delta("!".into()), &sinal), Some("!".into()));
    }

    #[test]
    fn a_rede_segura_a_parada_partida_do_motor() {
        // Mesma razão do marcador, outro sinal: a parada que sai em duas tokens.
        let sinal = marcas(&["<|end|>"]);
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta("fim <|en".into()), &sinal),
            Some("fim ".into())
        );
        assert_eq!(prosa.empurrar(Emission::Delta("d|>".into()), &sinal), None);
        assert_eq!(prosa.saido(), "fim ");
    }

    #[test]
    fn uma_parada_inteira_corta_o_que_veio_depois_dela() {
        // A parada fecha a prosa, mas nem todo motor para ali: o texto depois é outra
        // coisa — a chamada começada, ou o delírio após o fecho. Nada disso é resposta.
        let sinal = marcas(&["<|end|>"]);
        let mut prosa = Prosa::novo();
        assert_eq!(
            prosa.empurrar(Emission::Delta("oi<|end|>mundo".into()), &sinal),
            Some("oi".into())
        );
        assert_eq!(prosa.saido(), "oi", "o que veio depois do fecho não saiu");
    }

    #[test]
    fn o_fim_do_turno_devolve_o_que_a_rede_segurou() {
        // O que a régua segurou durante o turno não é texto do cliente até o fim dele.
        // É a última linha de prosa que devolve, e sem ela a ponte esconderia um
        // caractere que o modelo disse — o SSE não tem como pedir de volta.
        let sinal = marcas(&[]);
        let mut prosa = Prosa::novo();
        prosa.empurrar(Emission::Delta("são 146 <".into()), &sinal);
        let um = Resposta { texto: "são 146 <".into(), ..resposta(StopReason::Eos, Vec::new()) };
        let linhas = linhas_finais(&prosa, &um);
        let juntas = linhas
            .iter()
            .filter_map(|l| fatiar(l).and_then(|f| f.texto))
            .collect::<String>();
        assert_eq!(
            format!("{}{juntas}", prosa.saido()),
            "são 146 <",
            "o que saiu durante o turno mais o que sai no fim é o texto inteiro"
        );
        assert_eq!(linhas.last().map(|l| l.trim()), Some("data: [DONE]"), "e o [DONE] é a última linha");
    }

    // -----------------------------------------------------------------------
    // A conversão do pedido
    // -----------------------------------------------------------------------

    fn bruta(role: &str, content: Option<Value>) -> MensagemBruta {
        MensagemBruta { role: role.into(), content, tool_calls: None }
    }

    fn chamada() -> ChamadaBruta {
        ChamadaBruta {
            function: FuncaoBruta {
                name: "local__ler_arquivo".into(),
                arguments: "{\"caminho\": \"a.txt\"}".into(),
            },
        }
    }

    #[test]
    fn o_conteudo_las_tres_formas_que_o_cliente_manda() {
        assert_eq!(texto_de(&Some(Value::String("oi".into()))), "oi");
        let partes = json!([
            { "type": "text", "text": "uma" },
            { "type": "image_url", "image_url": { "url": "x" } },
            { "type": "text", "text": " duas" },
        ]);
        assert_eq!(texto_de(&Some(partes)), "uma duas", "parte sem texto não é inventada");
        assert_eq!(texto_de(&None), "");
        assert_eq!(texto_de(&Some(Value::Null)), "");
    }

    #[test]
    fn os_papeis_fora_do_chatml_entram_no_papel_conhecido() {
        let conversa = mensagens(&[
            bruta("developer", Some("regua".into())),
            bruta("user", Some("pergunta".into())),
            bruta("function", Some("resultado".into())),
        ]);
        assert_eq!(
            conversa.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(),
            ["system", "user", "tool"]
        );
    }

    #[test]
    fn a_chamada_devolvida_volt_no_turno_de_assistente() {
        // Os argumentos chegam como string JSON (a forma da OpenAI) e voltam como
        // valor, que é o que o template lê. Noutro papel o campo seria uma promessa
        // que nenhum template cumpre.
        let mut usuario = bruta("user", Some("leia".into()));
        usuario.tool_calls = Some(vec![chamada()]);
        let conversa = mensagens(&[usuario]);
        assert_eq!(conversa[0].tool_calls, None, "pedido de usuário não chama ferramenta");
        let mut assistente = bruta("assistant", None);
        assistente.tool_calls = Some(vec![chamada()]);
        let conversa = mensagens(&[assistente]);
        let devolvida = &conversa[0].tool_calls.as_ref().expect("a chamada voltou")[0];
        assert_eq!(devolvida.name, "local__ler_arquivo");
        assert_eq!(devolvida.arguments["caminho"], "a.txt");
    }

    #[test]
    fn argumentos_que_nao_parseiam_vira_objeto_vazio() {
        assert_eq!(argumentos_do_texto(""), Value::Object(Map::new()));
        assert_eq!(argumentos_do_texto("{ caminho: broken"), Value::Object(Map::new()));
        assert_eq!(argumentos_do_texto("{\"n\": 2}"), json!({"n": 2}));
    }

    #[test]
    fn o_catalogo_do_cliente_recorta_o_que_nao_e_funcao() {
        let pedidas: Vec<FerramentaBruta> = serde_json::from_value(json!([
            { "type": "function", "function": {
                "name": "escrever_arquivo", "description": "escreve",
                "parameters": { "properties": { "caminho": { "type": "string" } } }
            } },
            { "type": "mcp", "function": { "name": "fantasma" } },
            { "type": "function", "function": { "description": "sem nome" } },
        ]))
        .expect("o pedido de ferramentas é o formato da OpenAI");
        let specs = especificacoes(&pedidas);
        assert_eq!(specs.len(), 1, "entra só o que é função com nome");
        assert_eq!(specs[0].name, "escrever_arquivo");
        // O alvo sai do esquema da ferramenta: é ele que diz à régua de escrita do
        // aplicativo onde vai o corpo, inclusive num catálogo que veio de fora.
        assert_eq!(specs[0].alvo.caminho.as_deref(), Some("caminho"));
    }

    #[test]
    fn o_cliente_pede_amostragem_e_nao_regrada_a_do_dono() {
        let base = geracao::Ajustes::default();
        let pedido: PedidoBruto = serde_json::from_value(json!({
            "model": "x", "messages": [], "temperature": 0.9, "max_tokens": 999999,
        }))
        .expect("o corpo é o formato da OpenAI");
        let amostra = amostragem(&base, &pedido, 4096);
        // O 0.9 do pedido é um f32 que o motor lê como f64: a comparação é com o
        // mesmo alargamento, não com o decimal escrito à mão.
        assert_eq!(amostra.temperature, f64::from(0.9f32), "o que o cliente pediu vale");
        assert_eq!(amostra.max_tokens, 4096, "e é cortado na janela da placa");
        let do_dono = base.amostragem();
        assert_eq!(amostra.top_k, do_dono.top_k, "top-k continua sendo do dono");
        assert_eq!(
            amostra.repeat_penalty, do_dono.repeat_penalty,
            "a penalidade continua sendo do dono"
        );
    }

    #[test]
    fn sem_fala_nao_ha_o_que_responder() {
        // Um corpo só de regra de sistema não tem o que responder: o template
        // renderiza o turno do usuário contra nada e a placa fabrica a pergunta. É
        // esta conta que a porta de entrada faz antes de tocar na placa.
        let so_regra = mensagens(&[
            bruta("system", Some("regra".into())),
            bruta("developer", Some("regua".into())),
        ]);
        assert!(!tem_pedido(&so_regra), "regra sem pergunta não é pedido");
        assert!(!tem_pedido(&mensagens(&[])));
        let com_fala = mensagens(&[bruta("user", Some("pergunta".into()))]);
        assert!(tem_pedido(&com_fala));
        let com_resultado = mensagens(&[bruta("tool", Some("resultado".into()))]);
        assert!(tem_pedido(&com_resultado), "a volta de uma ferramenta também é pedido");
    }
}
