use crate::ai::catalog::{self, ModelSpec};
use crate::ai::geracao;
use crate::ai::{ChatMessage, ChatTemplate, Engine, adaptadores};
use crate::config::{McpConfig, Segredos};
use crate::ide::Projeto;
use crate::local::pastas::Pastas;
use crate::mcp::instalador::Instalacoes;
use crate::mcp::manager::McpManager;
use crate::permissions::PermissionGate;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{
    Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Trava de um dado de estado puro: um `Option`, um `Vec`, um `HashMap` ou um
/// struct que só muda por operação inteira. Um panic segurando uma destas travas
/// não deixa o valor pela metade — `push`, `insert` e uma atribuição de campo ou
/// acontecem inteiros ou não acontecem, e o que faz a alocação falhar no meio
/// aborta o processo em vez de fazer unwind. `into_inner` devolve, portanto, o
/// estado de verdade.
///
/// A outra opção era panicar, e ela cai na thread errada: `ai_status` e
/// `adaptadores_estado` são comandos **síncronos**, que correm na thread da
/// janela e não têm `Result` na assinatura. Um panic neles não
/// devolve um motivo à tela — fecha a aplicação inteira no meio de um clique,
/// com a conversa intacta escrita no disco ao lado. Recuperação silenciosa não
/// é: o que se perde aqui é a marca de que um panic aconteceu, e o que se
/// preserva é o que o usuário tinha.
pub(crate) fn trava_estado<T>(memo: &Mutex<T>) -> MutexGuard<'_, T> {
    memo.lock().unwrap_or_else(|envenenado| envenenado.into_inner())
}

/// Leitura de um dado de estado puro atrás de `RwLock` — a mesma política e a
/// mesma razão de `trava_estado`.
pub(crate) fn trava_leitura<T>(memo: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    memo.read()
        .unwrap_or_else(|envenenado| envenenado.into_inner())
}

/// Escrita de um dado de estado puro atrás de `RwLock`.
pub(crate) fn trava_escrita<T>(memo: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    memo.write()
        .unwrap_or_else(|envenenado| envenenado.into_inner())
}

pub struct AppState {
    pub manager: Arc<McpManager>,
    pub gate: Arc<Mutex<PermissionGate>>,
    /// Arc porque publicar o servidor MCP é escrito aqui e no gerente: um segundo
    /// `McpConfig` em memória deixaria o `mcp.json` com duas verdades.
    pub config: Arc<Mutex<McpConfig>>,
    pub config_path: Arc<PathBuf>,
    /// O que só existe enquanto o aplicativo está de pé. O token do servidor MCP
    /// publicado entra aqui e nunca no `mcp.json`, que guarda `${AETHER_MCP_TOKEN}`.
    pub segredos: Arc<Segredos>,
    pub ai: Arc<AiRuntime>,
    /// A porta OpenAI da placa. Arc pelo mesmo motivo do servidor MCP publicado: a
    /// tela levanta e derruba, e o token mora aqui — nunca num arquivo de
    /// configuração que alguém copiaria para fora.
    pub ponte: Arc<crate::ai::ponte::Ponte>,
    /// A máquina da rota opencode: o servidor filho de pé, se estiver. Nada nasce
    /// aberto, e o encerramento do aplicativo é quem derruba o processo.
    pub opencode: Arc<crate::ai::opencode::Maquina>,
    /// Onde a escolha da pasta da biblioteca fica gravada para a próxima
    /// inicialização. A troca não move modelos nem altera o runtime atual.
    pub models_root_config_path: PathBuf,
    /// As pastas que o usuário concedeu. Compartilhadas com o gerente: é ele
    /// quem entrega uma cópia a cada ferramenta local no momento da chamada.
    pub pastas: Arc<RwLock<Pastas>>,
    pub pastas_path: PathBuf,
    /// O projeto aberto na IDE, com as abas que estavam na tela. É memória de
    /// janela, não autorização: quem decide o que pode ser lido continua sendo
    /// `pastas`, e abrir um projeto passa por conceder a pasta dele.
    pub projeto: Arc<RwLock<Projeto>>,
    pub projeto_path: PathBuf,
    /// As sessões de terminal da IDE, por id. Vive só enquanto o aplicativo
    /// vive: o encerramento mata as cascas, que é o que um terminal de verdade
    /// deve a quem fechou a janela.
    pub terminal: crate::ide::terminal::Sessoes,
    /// Os vigias de disco da IDE, um por raiz concedida. Cada um é uma thread com
    /// um handle de vigilância do sistema nas mãos — por isso o encerramento do
    /// aplicativo é obrigado a derrubá-los, como derruba as cascas de terminal.
    pub vigia: crate::ide::vigia::Vigias,
    /// A escolha de existir ou não uma ferramenta de rede. Uma chave só, lida na
    /// abertura (`web::carregar`) e escrita por `web::definir`: o caminho mora no
    /// estado para que a tela que um dia liga o botão escreva no mesmo arquivo que
    /// o catálogo leu, em vez de abrir um segundo interruptor em memória — que é
    /// exatamente o que `CONTRIBUTING.md` proíbe.
    pub rede_path: PathBuf,
    /// A pasta da base de conhecimento (`ai::base`), ao lado de `rag.json`. Mora
    /// no estado pelo mesmo motivo do `rede_path`: a tela e a ferramenta escrevem
    /// no mesmo lugar que o índice lê, e não há segunda verdade sobre onde as
    /// notas estão. O `Custodio` recebe o mesmo caminho na abertura.
    pub base_path: PathBuf,
    /// A memória do assistente: o codificador de vetores, o índice das pastas
    /// concedidas e as escolhas de `rag.json`. Compartilhada com o gerente porque
    /// recuperar memória é uma ferramenta local como as outras.
    pub memoria: Arc<crate::ai::memoria::Custodio>,
    /// Onde os servidores MCP do catálogo são instalados: um `node_modules` do
    /// aplicativo, nunca global e nunca no disco do usuário.
    pub servidores_root: PathBuf,
    pub instalacoes: Instalacoes,
    /// Onde o grafo guarda as posições dos nós. Só desenho: a política fica em
    /// `mcp.json` (allowlists) e `pastas.json` (concessões), que é o que o núcleo
    /// cobra em cada chamada.
    pub ligacoes_path: PathBuf,
    /// O cadastro de conexões de banco de dados em `bancos.json`. O gerente
    /// entrega o caminho às ferramentas de banco, que o leem na hora da chamada:
    /// a política que a tela salvou vale na chamada seguinte, sem cache.
    pub bancos_path: PathBuf,
    /// A fila de tarefas: o pedido que a pessoa manda agora e corre quando o
    /// slot do motor libera. Arc porque o fio que a drena e os comandos que a
    /// alimentam a leem ao mesmo tempo.
    pub tarefas: Arc<crate::tarefas::Fila>,
    /// A pasta do depósito de resultados longos. O laço de conversa guarda aqui o
    /// corpo que não coube no histórico, e `ler_resultado` lê daqui: a ferramenta
    /// e o turno veem a mesma pasta, então o id que o modelo recebeu é um número
    /// de registro, nunca um caminho.
    pub derrame_path: PathBuf,
    /// A voz do aplicativo: fala, escuta e as escolhas de `voz.json`. Vive atrás
    /// de um Arc porque a thread de fala e os comandos a leem ao mesmo tempo.
    pub voz: Arc<crate::voz::MotorVoz>,
    /// Onde o aplicativo instala as DLLs que baixou. Entra na lista de procura
    /// do carregador (`pastas_de_dll`), então o que é instalado aqui é o que o
    /// motor abre no próximo carregamento — sem reiniciar o aplicativo.
    pub runtime_dir: PathBuf,
    /// O cancelador da instalação de runtime em curso, se houver. Um pacote por
    /// vez: dois downloads escreveriam no mesmo `.part`.
    pub runtime_job: Mutex<Option<Arc<AtomicBool>>>,
    /// As conversas salvas: uma por arquivo, com um índice leve ao lado. O
    /// buffer vivo (`AiRuntime::history`) é o da conversa ativa, e é ele que o
    /// turno grava aqui quando termina.
    pub conversas: Arc<crate::conversas::Conversas>,
    /// `<casa>/.aether/compactacoes`: o registro do que foi dobrado. Mora no
    /// estado como `rede_path` — a raiz é decidida uma vez na abertura, e um
    /// segundo cálculo dentro do turno é como uma dobra acabaria em duas pastas.
    pub compactacoes_path: PathBuf,
}

/// Um modelo carregado: pesos, template e a ficha do catálogo que o escolheu.
pub struct LoadedModel {
    pub engine: Engine,
    pub template: ChatTemplate,
    pub spec: &'static ModelSpec,
}

/// Uma ficha com a assinatura do arquivo de onde ela saiu.
///
/// A assinatura é a mesma que o catálogo usa para os cartões da biblioteca
/// (tamanho + última modificação + criação): é o que o `std::fs::Metadata`
/// daqui entrega sem abrir o arquivo, e é o que faz a entrada cair sozinha
/// quando o peso é trocado — download que termina, `.part` que vira `.gguf`,
/// arquivo copiado por fora. O `carimbo` é a idade para a saída LRU.
pub(crate) struct FichaGuardada {
    assinatura: catalog::Assinatura,
    ficha: crate::ai::alojamento::Ficha,
    carimbo: u64,
}

/// Fichas residentes no máximo.
///
/// Um arquivo, uma entrada. O catálogo inteiro tem 60 modelos (58 de conversa e
/// 2 codificadores) e duas raizes de modelos podem coexistir na máquina — a de
/// `%LOCALAPPDATA%` e uma escolhida pelo usuário —, o que dá 120 arquivos. 128
/// cobre as duas com folga. O custo é sabido: uma ficha guarda o vetor de bytes
/// por camada (dezenas de `u64`) e o template lido do arquivo, poucos
/// kilobytes, então o teto inteiro fica na casa de algumas centenas de KB.
/// Passou disso, sai a mais antiga; o preço de errar é reler um cabeçalho na
/// próxima decisão do roteador, não faltar RAM para o KV da conversa.
const TETO_DE_FICHAS: usize = 128;

static FICHA_CARIMBO: AtomicU64 = AtomicU64::new(0);

/// A política de saída do cache de fichas, separada da leitura do arquivo.
///
/// Não é um segundo teto: quem decide o tamanho do cache continua sendo
/// `TETO_DE_FICHAS`, lá em cima, e `ficha_do_caminho` é o único chamado de
/// produção desta função — com o teto de produção, sempre. Existe à parte para a
/// escolha da vítima poder ser medida sozinha, com teto quatro, sem que ninguém
/// precise escrever 130 pesos em disco para saber se quem sai é a mais velha em
/// uso. O teste com o teto de 128 e os arquivos de verdade também existe
/// (`o_cache_de_fichas_para_no_teto_de_producao`), e é ele que prova que a poda
/// está no caminho de leitura — as duas coisas são perguntas diferentes.
///
/// A vítima é sempre a de menor `carimbo`. Um acerto no cache repõe o carimbo no
/// topo da fila (`ficha_do_caminho`, no ramo da assinatura batida), então o que
/// o roteador continua consultando não sai, e o que sai é o que parou de ser
/// consultado — o preço de errar é reler um cabeçalho, não faltar RAM.
///
/// O `while`, e não um `if`, é o que faz disto uma política em vez de um palpite:
/// devolve o cache ao teto seja qual for o tamanho com que chegou, e hoje dá uma
/// volta só porque quem insere corta com a mesma trava na mão — o que é justo a
/// razão de o loop não depender disso para valer. Empate de carimbo não existe:
/// `FICHA_CARIMBO` é monótono e cada entrada pega o seu na inserção, e isso
/// importa porque um empate seria decidido pela ordem de iteração do `HashMap`,
/// que é aleatória de propósito.
fn poda(cache: &mut HashMap<PathBuf, FichaGuardada>, teto: usize) {
    while cache.len() > teto {
        let mais_velha =
            cache.iter().min_by_key(|(_, f)| f.carimbo).map(|(k, _)| k.clone());
        match mais_velha {
            Some(chave) => {
                cache.remove(&chave);
            }
            None => break,
        }
    }
}

/// Quanto tempo os pesos do modelo de conversa ficam de pé depois do último toque.
/// É o dobro da folga do codificador porque o que ela segura é de outro tamanho: um
/// 9B em Q4 são gigabytes de placa e a recarga é o turno inteiro esperando, não os
/// 1,9 s do rótulo. Dez minutos é o intervalo em que a pessoa saiu da conversa sem
/// fechar o aplicativo — ler um documento, voltar para outra janela — e não o
/// intervalo em que ela ainda está nela. A conta é a mesma do codificador
/// (`crate::ai::memoria::hora_de_esfriar`): a casa tem uma noção de ocioso, não duas.
pub const FOLGA_MOTOR: Duration = Duration::from_secs(10 * 60);

/// Estado da IA local. A geração é bloqueante e pesada, então o motor fica atrás
/// de um Mutex: um turno por vez, e quem chama roda em spawn_blocking.
pub struct AiRuntime {
    pub models_root: PathBuf,
    /// Onde o carregador pode achar a ggml vendorizada. Sem isto não há caminho
    /// de GPU — é a diferença entre "a placa recusou" e "nunca procuramos".
    pub dlls: Vec<PathBuf>,
    /// As escalas que o dono da máquina escolheu em `geracao.json`. Elas vivem
    /// aqui, e não na tela: é o turno que as lê, e a tela só as escreve.
    geracao: Mutex<geracao::Ajustes>,
    geracao_path: PathBuf,
    /// Os adaptadores que o dono ligou e a força de cada um, em
    /// `adaptadores.json`. O lock é sempre tomado e largado antes do do motor,
    /// pela mesma razão do `geracao` acima.
    adaptadores: Mutex<adaptadores::Ajustes>,
    adaptadores_path: PathBuf,
    /// O que o motor respondeu da última vez que aplicou: quais deltas estão
    /// sobre os pesos agora, e o motivo dito por ele quando algum não está. É a
    /// única fonte de "aplicado" da tela — a escolha gravada não é prova de nada.
    aplicados: Mutex<Vec<crate::ai::ggml::Aplicado>>,
    /// Cabeçalhos de GGUF já lidos, por arquivo e assinados pelo disco. A ficha é
    /// o que o roteador usa para decidir onde o modelo fica, e ela não muda
    /// enquanto o arquivo é o mesmo — por isso a chave é o caminho e a assinatura
    /// (tamanho + datas) vai dentro, conferida a cada uso: um arquivo trocado
    /// cai sozinho, sem depender de alguém lembrar de invalidar.
    /// Guardar por `(caminho, tamanho)`, como era antes, vazava: um download em
    /// curso muda de tamanho a cada bloco e deixava uma entrada por tamanho
    /// novo, e a troca pelo mesmo tamanho continuava envelhecida.
    fichas: Mutex<HashMap<PathBuf, FichaGuardada>>,
    /// Onde o modelo carregado está rodando. Separado do motor pelo mesmo
    /// motivo do `loaded_id`: o turno segura o motor a geração inteira, e a
    /// UI precisa ler a placa nesse meio tempo sem esperar o turno acabar.
    acelerador: Mutex<Option<crate::ai::Acelerador>>,
    /// A janela que o backend aceitou para o modelo em memória, gravada no
    /// carregamento. Vive fora do motor pelo mesmo motivo do `loaded_id`: o
    /// turno segura o motor a geração inteira, e `ai_status` — comando síncrono,
    /// que corre na thread da janela — precisa ler este número nesse meio tempo.
    /// Lido pelo lock do motor, ele prende a UI no meio do turno e o card de
    /// aprovação nunca chega.
    janela: Mutex<Option<usize>>,
    loaded: Mutex<Option<LoadedModel>>,
    /// O relógio do último toque nos pesos, em `crate::agenda::agora_ms`. Carimba o
    /// fim de todo `acquire` — turno, `preload`, ponte, adaptadores — porque quem fica
    /// com o motor segura exatamente esta trava, e o carimbo é o último instante de uso
    /// que a casa conhece. Zero é «esta execução nunca carregou um modelo».
    usado_em: AtomicU64,
    /// Um direito de aquecer tomado por [`Self::tomar_aquecimento`]. Separado do
    /// carimbo de propósito: `usado_em` diz quando os pesos foram tocados pela última
    /// vez, isto diz se alguém já está levantando-os agora.
    aquecendo: AtomicBool,
    /// O KV da placa pode ser de outra conversa. Marcado por
    /// [`Self::assumir_conversa`] quando a troca de conversa encontrou a trava do
    /// motor ocupada com uma carga — limpar ali seria esperar a carga na thread que
    /// recebeu o clique — e consumido pelo `acquire`, que limpa com os pesos na mão,
    /// antes do primeiro token. É o único instante em que o prefixo importa, então é o
    /// único lugar que precisa esperar por ele.
    kv_alheio: AtomicBool,
    /// Separado do motor: o turno segura `loaded` durante a geração inteira, e a
    /// UI precisa ler o nome do modelo nesse meio tempo para mostrar o card.
    loaded_id: Mutex<Option<String>>,
    pub history: Mutex<Vec<ChatMessage>>,
    /// O resumo dos turnos que já saíram do prompt da conversa viva. É do mesmo
    /// dono do `history` acima — troca de conversa, troca ele — e é gravado junto
    /// dela: recompôr o resumo a cada turno seria cobrar da placa um texto que
    /// ela já escreveu.
    pub resumo: Mutex<Option<crate::ai::compactacao::Resumo>>,
    turno: Mutex<Option<Turno>>,
    /// O turno que fala pelo `opencode` e espera a volta na ponte. `None` é o caso
    /// de sempre: nada empresta a placa.
    rota: Mutex<Option<RotaViva>>,
    proximo_turno: AtomicU64,
    busy: AtomicBool,
    parado: tokio::sync::Notify,
    /// Qual conversa o buffer vivo carrega agora. O acordo antigo — "o histórico
    /// no buffer é o da conversa ativa" — era mantido por construção, porque todo
    /// turno corria na conversa aberta. O agente de fundo quebra isso: o turno
    /// dele corre na conversa DELE, e enquanto isso o buffer é dela, não da
    /// ativa. Quem corre na conversa ativa confere aqui primeiro e restaura do
    /// arquivo quando o marcador aponta para outra.
    deslocado: Mutex<Option<String>>,
    /// Um cancelador e a pasta por download em curso. A UI precisa poder
    /// interromper sem esperar o turno de conversa, então isto não passa pelo
    /// Mutex do motor. A pasta entra porque as quants a dividem: ver
    /// `begin_download`.
    downloads: Mutex<HashMap<String, (Arc<AtomicBool>, String)>>,
}

#[derive(Debug, Clone)]
pub struct Turno {
    pub id: u64,
    pub cancel: Arc<AtomicBool>,
    pub token: CancellationToken,
}

/// O lugar do turno reservado por um caminho síncrono. O empréstimo não atravessa
/// um closure `'static` de `spawn_blocking`; para esse caminho use
/// [`AiRuntime::reservar_dono`]. O `Drop` devolve o flag só para a identidade
/// que reservou: um término atrasado não libera o turno que veio depois.
#[must_use = "mantenha a reserva viva até o corpo síncrono terminar"]
pub struct Reserva<'a> {
    ai: &'a AiRuntime,
    turno: Turno,
}

impl Reserva<'_> {
    pub fn id(&self) -> u64 {
        self.turno.id
    }

    pub fn cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.turno.cancel)
    }

    pub fn token(&self) -> CancellationToken {
        self.turno.token.clone()
    }
}

impl Drop for Reserva<'_> {
    fn drop(&mut self) {
        self.ai.end(self.turno.id);
    }
}

/// A reserva de um turno da qual um closure `'static` é dono. O `Arc` é movido
/// para dentro de `spawn_blocking` junto com a identidade; o `Drop` só acontece
/// quando esse closure termina, inclusive por panic. Não há uma reserva borrowed
/// intermediária: soltá-la no retorno liberaria `busy` antes de o trabalho começar.
#[must_use = "mova a reserva para o closure e mantenha-a viva até o fim"]
pub struct ReservaDona {
    ai: Arc<AiRuntime>,
    turno: Turno,
}

impl ReservaDona {
    pub fn id(&self) -> u64 {
        self.turno.id
    }

    pub fn cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.turno.cancel)
    }

    pub fn token(&self) -> CancellationToken {
        self.turno.token.clone()
    }
}

impl Drop for ReservaDona {
    fn drop(&mut self) {
        self.ai.end(self.turno.id);
    }
}

/// A rota viva: o turno que responde pelo `opencode` e espera a chamada de volta na
/// ponte.
///
/// Existe porque os dois lados da volta têm de se reconhecer. A ponte recusa um
/// pedido enquanto há um turno dono da placa — é o que impede um cliente de fora de
/// furar a fila de quem está no teclado — e o pedido que o `opencode` devolve é
/// justamente esse caso: não é um segundo turno, é o primeiro chegando de volta por
/// um caminho mais longo. Sem esta marca a cadeia nunca fecha, e com ela mas sem
/// sigilo qualquer cliente autenticado emprestaria o turno de outro.
#[derive(Debug, Clone)]
pub struct RotaViva {
    turno: Turno,
    sigilo: String,
}

/// A anotação de rota aberta pelo turno. O `Drop` fecha o slot inclusive por panic:
/// uma rota viva que sobre depois do turno é a ponte aceitando pedidos emprestados
/// de um turno que já acabou.
#[must_use = "mantenha a rota aberta até o fim do turno que ela protege"]
pub struct RotaAberta<'a> {
    ai: &'a AiRuntime,
    turno: u64,
}

impl Drop for RotaAberta<'_> {
    fn drop(&mut self) {
        let mut viva = trava_estado(&self.ai.rota);
        if viva.as_ref().map(|v| v.turno.id) == Some(self.turno) {
            *viva = None;
        }
    }
}

/// Quem manda no turno que a ponte está servindo.
///
/// `Propria` é o pedido de fora: ele entra na fila do dono como o chat entra.
/// `Emprestada` é a volta da rota: o slot já é do turno que chamou, e soltá-lo aqui
/// liberaria a placa no meio do pedido de quem chamou.
pub enum Dona {
    Propria(ReservaDona),
    Emprestada(Turno),
}

impl Dona {
    pub fn id(&self) -> u64 {
        match self {
            Dona::Propria(reserva) => reserva.id(),
            Dona::Emprestada(turno) => turno.id,
        }
    }

    pub fn cancel(&self) -> Arc<AtomicBool> {
        match self {
            Dona::Propria(reserva) => reserva.cancel(),
            Dona::Emprestada(turno) => Arc::clone(&turno.cancel),
        }
    }
}

/// Por que [`AiRuntime::begin_download`] recusou. As duas recusas têm remédios
/// diferentes, então a tela não pode tratar as duas como a mesma frase.
#[derive(Debug)]
pub enum Recusa {
    /// Este modelo já tem uma tarefa registrada.
    EmCurso,
    /// Outra quant da mesma pasta segura o `dir` — nomeá-la é o único modo de o
    /// dono entender por que o botão dele foi recusado.
    Pasta { por: String },
}

/// A posse de uma remessa: o id registrado em `downloads` e o cancelador dele.
/// O `Drop` devolve o slot inclusive por panic, porque um registro que sobra
/// preso recusa para sempre aquele modelo **e todas as suas quants** — a guarda é
/// por pasta, não por tarefa, e só uma reinicialização do app esvazia o mapa.
#[must_use = "mova a remessa para a tarefa de download e mantenha-a viva até o fim"]
pub struct Remessa {
    ai: Arc<AiRuntime>,
    id: String,
    cancel: Arc<AtomicBool>,
}

impl Remessa {
    /// O flag que `cancel_download` acende e que a tarefa lê entre chunks.
    pub fn cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    /// Devolve a pasta no ponto em que ela para de ser escrita, antes do evento
    /// terminal: a `refresh` que a UI faz ao receber o evento veria o slot ainda
    /// ocupado e recusaria a próxima tentativa do dono.
    pub fn concluir(self) {
        drop(self);
    }
}

impl Drop for Remessa {
    fn drop(&mut self) {
        // Remover por id não pode confundir duas remessas: `begin_download`
        // recusa o segundo registro do mesmo id enquanto este existe, e só a
        // guarda da tarefa em curso remove o próprio registro.
        trava_estado(&self.ai.downloads).remove(&self.id);
    }
}

impl AiRuntime {
    pub fn new(
        models_root: PathBuf,
        dlls: Vec<PathBuf>,
        geracao_path: PathBuf,
        adaptadores_path: PathBuf,
    ) -> Self {
        let geracao = Mutex::new(geracao::Ajustes::de(&geracao_path));
        let adaptadores = Mutex::new(adaptadores::Ajustes::de(&adaptadores_path));
        Self {
            models_root,
            dlls,
            geracao,
            geracao_path,
            adaptadores,
            adaptadores_path,
            aplicados: Mutex::new(Vec::new()),
            fichas: Mutex::new(HashMap::new()),
            acelerador: Mutex::new(None),
            janela: Mutex::new(None),
            loaded: Mutex::new(None),
            usado_em: AtomicU64::new(0),
            aquecendo: AtomicBool::new(false),
            kv_alheio: AtomicBool::new(false),
            loaded_id: Mutex::new(None),
            history: Mutex::new(Vec::new()),
            resumo: Mutex::new(None),
            turno: Mutex::new(None),
            rota: Mutex::new(None),
            proximo_turno: AtomicU64::new(1),
            busy: AtomicBool::new(false),
            parado: tokio::sync::Notify::new(),
            deslocado: Mutex::new(None),
            downloads: Mutex::new(HashMap::new()),
        }
    }

    /// Registra um download e devolve a posse da pasta. Recusa se este modelo já
    /// está baixando — ou se outra quant da mesma pasta está: as quants dividem o
    /// `dir` e, com ele, o `tokenizer.json.part`, e duas tarefas escreveriam no
    /// mesmo arquivo. A recusa vem por motivo porque os dois têm remédio próprio:
    /// `EmCurso` é esperar a própria remessa, `Pasta` é cancelar a vizinha. Dizer
    /// "este modelo já está sendo baixado" no segundo caso mandaria o dono esperar
    /// por um download que nunca foi pedido.
    pub fn begin_download(self: &Arc<Self>, id: &str, dir: &str) -> Result<Remessa, Recusa> {
        let mut jobs = trava_estado(&self.downloads);
        if jobs.contains_key(id) {
            return Err(Recusa::EmCurso);
        }
        if let Some((vizinha, _)) = jobs.iter().find(|(_, (_, pasta))| pasta == dir) {
            return Err(Recusa::Pasta {
                por: vizinha.clone(),
            });
        }
        let cancel = Arc::new(AtomicBool::new(false));
        jobs.insert(id.to_string(), (Arc::clone(&cancel), dir.to_string()));
        Ok(Remessa {
            ai: Arc::clone(self),
            id: id.to_string(),
            cancel,
        })
    }

    pub fn cancel_download(&self, id: &str) -> bool {
        match trava_estado(&self.downloads).get(id) {
            Some((cancel, _)) => {
                cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn downloading(&self) -> Vec<String> {
        let mut ids: Vec<String> = trava_estado(&self.downloads)
            .keys()
            .cloned()
            .collect();
        ids.sort();
        ids
    }

    pub fn loaded_id(&self) -> Option<String> {
        trava_estado(&self.loaded_id).clone()
    }

    /// Onde o modelo carregado está rodando. `None` enquanto não há modelo.
    pub fn acelerador(&self) -> Option<crate::ai::Acelerador> {
        trava_estado(&self.acelerador).clone()
    }

    pub fn ajustes(&self) -> geracao::Ajustes {
        trava_estado(&self.geracao).clone()
    }

    /// Grava as escalas e devolve o que valeu depois da faixa. Mudar a janela de
    /// contexto muda o modelo que está em memória, porque o KV cache é reservado
    /// no carregamento: solta o motor quando não há turno em curso, para o
    /// próximo já reservar a janela nova.
    ///
    /// O motor é solto **antes** de qualquer gravação, e a ordem é a mesma da
    /// troca de conversa: se ele estiver nas mãos de uma carga em curso, a recusa
    /// sai limpa — `geracao.json` continua dizendo o que está rodando. Esperar
    /// por ele aqui era prender a thread da janela, porque `ai_ajustar` é comando
    /// síncrono.
    pub fn ajustar(&self, novos: geracao::Ajustes) -> anyhow::Result<geracao::Ajustes> {
        let novos = novos.aprovar();
        let antes = self.ajustes();
        if novos.janela_mudou(&antes) {
            self.liberar_motor_para_janela()?;
        }
        novos.salvar(&self.geracao_path)?;
        *trava_estado(&self.geracao) = novos.clone();
        Ok(novos)
    }

    /// A pasta administrada dos adaptadores. Ela existe a partir do momento em
    /// que o dono importa o primeiro arquivo; listar não a cria.
    pub fn pasta_adaptadores(&self) -> PathBuf {
        adaptadores::raiz(&self.models_root)
    }

    /// A escolha gravada em `adaptadores.json`.
    pub fn adaptadores(&self) -> adaptadores::Ajustes {
        trava_estado(&self.adaptadores).clone()
    }

    /// O que o motor respondeu da última aplicação. Sem motor, vazio.
    pub fn aplicados(&self) -> Vec<crate::ai::ggml::Aplicado> {
        trava_estado(&self.aplicados).clone()
    }

    /// A tela de ajuste inteiro numa leitura: os arquivos da pasta, a escolha do
    /// dono e o que está sobre os pesos agora. Os três juntos é o que permite ver
    /// a diferença entre "escolhi" e "está rodando".
    pub fn estado_adaptadores(&self) -> adaptadores::Estado {
        adaptadores::Estado {
            pasta: self.pasta_adaptadores().display().to_string(),
            modelo: self.loaded_id(),
            na_placa: self.acelerador().map(|a| a.tipo == "gpu").unwrap_or(false),
            itens: adaptadores::itens(
                &self.pasta_adaptadores(),
                &self.adaptadores(),
                &self.aplicados(),
            ),
        }
    }

    /// Põe a escolha gravada sobre o modelo em memória. Sem modelo carregado não
    /// há pesos para somar: devolve vazio e a escolha fica esperando o
    /// carregamento, que a aplica em `acquire`.
    ///
    /// Espera a trava do motor, e pode: os três chamadores correm em
    /// `spawn_blocking` e recusam antes quando há turno em curso. O que devolve
    /// erro é a trava envenenada — o motor aí é suspeito, e somar um adaptador
    /// sobre pesos pela metade é a tela jurar "aplicado" sobre nada.
    pub fn aplicar_adaptadores(&self) -> anyhow::Result<Vec<crate::ai::ggml::Aplicado>> {
        let pedidos = self.adaptadores().pedidos();
        let mut guard = self.trava_motor()?;
        let Some(carregado) = guard.as_mut() else {
            *trava_estado(&self.aplicados) = Vec::new();
            return Ok(Vec::new());
        };
        let aplicados = carregado.engine.usar_adaptadores(&pedidos);
        *trava_estado(&self.aplicados) = aplicados.clone();
        Ok(aplicados)
    }

    /// Grava a escolha e a aplica. Recusa enquanto há turno em curso: os pesos
    /// estão sendo lidos token a token naquela resposta, e trocar adaptador no
    /// meio dela entregaria um texto escrito por dois modelos.
    pub fn ajustar_adaptadores(
        &self,
        novos: adaptadores::Ajustes,
    ) -> anyhow::Result<adaptadores::Estado> {
        if self.is_busy() {
            anyhow::bail!(crate::idiomas::tr("erros.turnoEmAndamentoAdaptador", &[]));
        }
        let novos = novos.aprovar();
        novos.salvar(&self.adaptadores_path)?;
        *trava_estado(&self.adaptadores) = novos;
        self.aplicar_adaptadores()?;
        Ok(self.estado_adaptadores())
    }

    /// Importa um arquivo para a pasta do aplicativo e já o liga na força cheia.
    /// O caminho de fora é só a origem da cópia: o que passa a valer é o que
    /// está aqui, e é ele que o turno vai carregar.
    pub fn importar_adaptador(&self, origem: &Path) -> anyhow::Result<adaptadores::Estado> {
        if self.is_busy() {
            anyhow::bail!(crate::idiomas::tr("erros.turnoEmAndamentoAdaptador", &[]));
        }
        let ficha = adaptadores::importar(&self.pasta_adaptadores(), origem)?;
        let mut novos = self.adaptadores();
        novos
            .pinos
            .push(adaptadores::Pino { caminho: ficha.caminho.clone(), forca: 1.0, ativo: true });
        let novos = novos.aprovar();
        novos.salvar(&self.adaptadores_path)?;
        *trava_estado(&self.adaptadores) = novos;
        // Um arquivo novo no disco não está nos pesos ainda; só a aplicação diz.
        self.aplicar_adaptadores()?;
        Ok(self.estado_adaptadores())
    }

    /// Apaga um adaptador: o arquivo da pasta e o pin que apontava para ele. Os
    /// dois juntos, porque um pin sem arquivo é uma linha morta na tela e um
    /// arquivo sem pin é um peso que ninguém mandou carregar.
    pub fn apagar_adaptador(&self, caminho: &Path) -> anyhow::Result<adaptadores::Estado> {
        if self.is_busy() {
            anyhow::bail!(crate::idiomas::tr("erros.turnoEmAndamentoAdaptador", &[]));
        }
        adaptadores::apagar(&self.pasta_adaptadores(), caminho)?;
        let novos = self.adaptadores().sem_pino(caminho);
        let novos = novos.aprovar();
        novos.salvar(&self.adaptadores_path)?;
        *trava_estado(&self.adaptadores) = novos;
        self.aplicar_adaptadores()?;
        Ok(self.estado_adaptadores())
    }

    /// A janela que o backend aceitou para o modelo carregado — não a que foi
    /// pedida. `None` sem modelo em memória. É a cópia gravada no carregamento,
    /// não uma leitura do motor: o turno prende o motor a geração inteira.
    pub fn janela(&self) -> Option<usize> {
        *trava_estado(&self.janela)
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    pub fn active_turn(&self) -> Option<Turno> {
        trava_estado(&self.turno).clone()
    }

    /// Instala o turno ativo antes de devolver qualquer reserva. É um só caminho
    /// para as duas variantes: a dona nunca passa por uma reserva borrowed que
    /// seria solta no retorno e liberaria o turno antes de `spawn_blocking`.
    fn reservar_turno(&self) -> Option<Turno> {
        let mut ativo = trava_estado(&self.turno);
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        let turno = Turno {
            id: self.proximo_turno.fetch_add(1, Ordering::Relaxed),
            cancel: Arc::new(AtomicBool::new(false)),
            token: CancellationToken::new(),
        };
        *ativo = Some(turno.clone());
        Some(turno)
    }

    /// Reserva para um caminho síncrono, cujo corpo termina antes do empréstimo.
    /// Devolve `None` se já havia um turno rodando: dois turnos simultâneos
    /// disputariam o mesmo KV cache. Uma recusa não toca no turno ativo.
    pub fn reservar(&self) -> Option<Reserva<'_>> {
        self.reservar_turno()
            .map(|turno| Reserva { ai: self, turno })
    }

    /// Reserva dona de `Arc`, movível para dentro de `spawn_blocking`. O closure
    /// deve recebê-la e mantê-la viva até terminar; só então o `Drop` libera o
    /// turno e `busy`. Extrair apenas `id`/`cancel`/`token` de uma reserva borrowed
    /// não serve para esse caminho: soltá-la no retorno libera a reserva cedo.
    pub fn reservar_dono(self: &Arc<Self>) -> Option<ReservaDona> {
        self.reservar_turno().map(|turno| ReservaDona {
            ai: Arc::clone(self),
            turno,
        })
    }

    /// Marca que o turno em curso responde pelo `opencode`. Só o turno ativo pode
    /// abrir a rota: anotar um turno que já saiu deixaria a ponte servindo a placa
    /// por conta de um pedido que ninguém mais espera.
    ///
    /// O sigilo é o da ponte que a rota publicou, e é ele que a volta precisa
    /// apresentar. A ordem das travas é `turno` e depois `rota`, nas duas pontas.
    pub fn abrir_rota(&self, turno_id: u64, sigilo: &str) -> Option<RotaAberta<'_>> {
        let ativo = trava_estado(&self.turno).clone();
        let turno = ativo.filter(|t| t.id == turno_id)?;
        *trava_estado(&self.rota) = Some(RotaViva { turno, sigilo: sigilo.to_string() });
        Some(RotaAberta { ai: self, turno: turno_id })
    }

    /// O turno dono da rota que aponta para esta ponte.
    ///
    /// `None` é a resposta de sempre — não há rota viva, ou o sigilo apresentado não
    /// é o dela — e ela vale a recusa de `409`: um cliente de fora continua atrás da
    /// fila, e a rota que apontava para uma ponte republicada empresta nada.
    pub fn turno_da_rota(&self, sigilo: &str) -> Option<Turno> {
        let ativo = trava_estado(&self.turno).clone()?;
        let viva = trava_estado(&self.rota).clone()?;
        if !crate::mcp::servidor::mesmo_sigilo(viva.sigilo.as_bytes(), sigilo.as_bytes()) {
            return None;
        }
        (viva.turno.id == ativo.id).then_some(ativo)
    }

    pub fn end(&self, id: u64) {
        let mut ativo = trava_estado(&self.turno);
        if ativo.as_ref().map(|t| t.id) != Some(id) {
            return;
        }
        *ativo = None;
        drop(ativo);
        self.busy.store(false, Ordering::SeqCst);
        self.parado.notify_waiters();
    }

    /// Cancela só a identidade pedida. `false` significa que ela já não está
    /// ativa; um pedido atrasado não cancela o turno que veio depois.
    pub fn request_cancel(&self, turn_id: u64) -> bool {
        let turno = trava_estado(&self.turno)
            .as_ref()
            .filter(|turno| turno.id == turn_id)
            .cloned();
        let Some(turno) = turno else {
            return false;
        };
        turno.cancel.store(true, Ordering::SeqCst);
        turno.token.cancel();
        true
    }

    fn turno_esta_ativo(&self, turn_id: u64) -> bool {
        trava_estado(&self.turno)
            .as_ref()
            .is_some_and(|turno| turno.id == turn_id)
    }

    /// Espera somente a identidade pedida. Se ela já terminou, devolve na hora,
    /// mesmo que outro turno esteja ocupado. Habilitar o future antes da checagem
    /// fecha o wake perdido entre `is_busy`/identidade e o primeiro `await`.
    pub async fn wait_stopped(&self, turn_id: u64) {
        loop {
            let aviso = self.parado.notified();
            tokio::pin!(aviso);
            aviso.as_mut().enable();
            if !self.turno_esta_ativo(turn_id) {
                return;
            }
            aviso.await;
        }
    }

    /// Espera o slot ficar livre. O fio da fila de tarefas espera aqui, e não
    /// girando em consultas: quem acorda é o `end` do turno que terminou, o
    /// mesmo aviso que `wait_stopped` consome — e a leitura do flag depois de
    /// habilitar o aviso fecha o mesmo vão de desperte-perdido que lá está
    /// fechado. Livre devolve na hora; a corrida com um turno que começa neste
    /// meio-tempo é do chamador resolver (a reserva recusa e ele volta aqui).
    pub async fn wait_free(&self) {
        loop {
            let aviso = self.parado.notified();
            tokio::pin!(aviso);
            aviso.as_mut().enable();
            if !self.is_busy() {
                return;
            }
            aviso.await;
        }
    }

    /// Executa uma troca de conversa com o lugar do turno reservado. O `begin`
    /// é o mesmo CAS que `chat_send` usa para começar um turno: ou a troca
    /// acontece inteira antes de qualquer turno poder começar, ou o turno já
    /// começou e a troca recusa na hora com o motivo real. Não há janela TOCTOU
    /// entre olhar `is_busy` e agir — que era o congelamento da UI: o comando
    /// síncrono via o flag livre, um turno começava no gap, e o `esquecer`
    /// seguinte esperava o lock do motor a geração inteira na thread da janela.
    /// O `end` no Drop garante que um panic na troca não deixe o flag preso:
    /// sem isso, um único panic travaria todos os turnos seguintes até reiniciar.
    pub fn troca_exclusiva<T>(
        &self,
        troca: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let _reserva = self.reservar().ok_or_else(|| {
            anyhow::anyhow!(crate::idiomas::tr("erros.turnoEmAndamento", &[]))
        })?;
        troca()
    }

    /// Qual conversa o buffer vivo carrega agora. `None` é buffer vazio —
    /// nenhuma conversa foi carregada desde a abertura ou o buffer foi limpo.
    pub fn conversa_no_buffer(&self) -> Option<String> {
        trava_estado(&self.deslocado).clone()
    }

    /// Põe o histórico da conversa pedida no buffer vivo, SEM torná-la ativa: é
    /// a porta do turno de fundo, que corre na conversa dele enquanto a conversa
    /// que a pessoa abriu continua sendo a que ela abriu. Já sendo a conversa do
    /// buffer, não faz nada — e é aí que o turno seguinte do mesmo agente
    /// aproveita o KV prefixo que a placa já tem, em vez de pré-prefilar de novo.
    ///
    /// Chamar de posse da reserva do turno: entre o `reservar_dono` e o corpo,
    /// ninguém lê o histórico além deste turno. A placa pode estar ocupada com uma
    /// carga — a tecla que adianta os pesos segura a trava — e isto não troca de
    /// conversa na thread da janela, então a carga em curso nunca é motivo para
    /// recusar: o que ela atrasa é a limpeza do KV, não o turno.
    pub fn assumir_conversa(
        &self,
        conversas: &crate::conversas::Conversas,
        id: &str,
    ) -> anyhow::Result<()> {
        if self.conversa_no_buffer().as_deref() == Some(id) {
            return Ok(());
        }
        let aberta = conversas.ler(id)?;
        // A placa ocupada não é motivo para recusar o clique da pessoa — era. Lido na
        // janela real com a carga da tecla (parte 28) em voo: barra 405 ms depois do toque
        // em «Nova conversa», com a folha do processo subindo de 40,5 para 718 MiB
        // (`scratch/_29_irmas_nova_fria.log:5`, `scratch/_29_vram_nova.log`), e 407 ms
        // depois do toque numa conversa da lista, com a placa em 2 574,9 MiB
        // (`scratch/_29_irmas_abrir_fria.log:5`). No primeiro caso a fileira nova nem
        // nasceu; no segundo, o gesto tinha de ser repetido. Há ainda uma corrida
        // (`scratch/_29_antes_frio2.log:1382`) em que o turno publicado saiu «Falhou» com
        // o pedido de volta na caixa e nenhum primeiro token — esta é lida do DOM, a causa
        // não foi atribuída a linha nenhuma.
        self.esquecer_ou_adia(Some(id));
        *crate::ai::session::trava_historico(&self.history) = aberta.mensagens;
        *crate::ai::session::trava_resumo(&self.resumo) = aberta.resumo.clone();
        Ok(())
    }

    /// A conversa que um turno na conversa ATIVA precisa encontrar no buffer. O
    /// turno de fundo desloca o buffer para a conversa dele e deixa assim ao
    /// terminar; quem entra na conversa ativa restaura primeiro, do arquivo —
    /// sem isto, o pedido da pessoa seria gravado dentro da conversa do agente.
    pub fn assumir_conversa_ativa(
        &self,
        conversas: &crate::conversas::Conversas,
    ) -> anyhow::Result<()> {
        let ativa = conversas
            .estado()
            .ativa
            .ok_or_else(|| anyhow::anyhow!(crate::idiomas::tr("erros.semConversaAtiva", &[])))?;
        self.assumir_conversa(conversas, &ativa)
    }

    /// O que fazer com a trava do motor quando ela volta envenenada: o
    /// `LoadedModel` de dentro **não** é recuperável, e é por isso que aqui não
    /// há `into_inner` de estado puro. A trava é segurada por código que monta os
    /// pesos delta a delta (`Engine::load`, `usar_adaptadores`) e por uma
    /// geração inteira (`session::run_turn`, `bancada::rodar`): um panic ali
    /// deixa ou um modelo pela metade ou um modelo com metade de um adaptador
    /// somado, e continuar falando com ele seria cobrar do usuário a resposta de
    /// um modelo que não existe em lugar nenhum. Descarta-se o payload — e com
    /// ele os caches de placa, janela, nome e aplicados, para a tela não dizer
    /// nada do motor que sumiu — e devolve-se o motivo real. A trava em si volta
    /// a ser utilizável: envenenamento permanente travaria todo turno seguinte
    /// até reiniciar o aplicativo, que é o panic fazendo pior que o defeito.
    fn descarta_motor_envenenado(
        &self,
        mut guard: MutexGuard<'_, Option<LoadedModel>>,
    ) -> anyhow::Error {
        // Com a trava já na mão, na ordem de sempre: motor → caches.
        *guard = None;
        *trava_estado(&self.acelerador) = None;
        *trava_estado(&self.janela) = None;
        *trava_estado(&self.loaded_id) = None;
        *trava_estado(&self.aplicados) = Vec::new();
        // O payload foi descartado inteiro, então a marca de envenenamento não
        // representa mais nada: sem isto a trava ficaria suspeita para sempre e
        // todo turno seguinte recusaria até o aplicativo reiniciar.
        self.loaded.clear_poison();
        anyhow::anyhow!(crate::idiomas::tr("erros.motorEnvenenado", &[]))
    }

    /// Trava do motor **esperada**. Só para caminho que não corre na thread da
    /// janela: o `acquire` do turno, o `preload` e a aplicação de adaptadores,
    /// todos atrás de um `spawn_blocking`. Esperar aqui é legítimo — esperar é o
    /// que serializa dois carregamentos no mesmo modelo.
    fn trava_motor(&self) -> anyhow::Result<MutexGuard<'_, Option<LoadedModel>>> {
        match self.loaded.lock() {
            Ok(guard) => Ok(guard),
            Err(envenenado) => Err(self.descarta_motor_envenenado(envenenado.into_inner())),
        }
    }

    /// Trava do motor **tentada**, nunca esperada: para os caminhos que um
    /// comando síncrono da janela pode alcançar (`esquecer`, `unload`, a liberação
    /// que a troca de janela faz). Quem segura o motor agora é uma geração ou uma
    /// carga, e as duas duram o tempo que a pessoa não pode esperar de um clique.
    /// A recusa sai com o motivo real, e nada foi mutado antes dela.
    fn trava_motor_sem_esperar(&self) -> anyhow::Result<MutexGuard<'_, Option<LoadedModel>>> {
        match self.loaded.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::WouldBlock) => {
                Err(anyhow::anyhow!(crate::idiomas::tr("erros.motorOcupado", &[])))
            }
            Err(TryLockError::Poisoned(envenenado)) => {
                Err(self.descarta_motor_envenenado(envenenado.into_inner()))
            }
        }
    }

    /// Manda o motor em memória esquecer o KV. Quem troca de conversa carrega
    /// outro histórico: o cache da conversa anterior não é prefixo desta, e
    /// deixá-lo ali seria o modelo continuando a conversa errada. Sem modelo
    /// carregado não há o que esquecer.
    ///
    /// O lock é tentado, nunca esperado: o turno segura o motor a geração
    /// inteira (e o `preload` o segura durante a carga), então bloquear aqui
    /// prenderia a thread da janela — o card de aprovação nunca chegaria. Motor
    /// ocupado devolve o motivo real em vez de congelar a UI. Chamado dentro de
    /// `troca_exclusiva`, o único ocupante possível é uma carga/aplicação, não um
    /// turno: o turno já teria derrotado a reserva.
    ///
    /// Quem troca de conversa e encontra a placa ocupada não perde a troca:
    /// [`Self::esquecer_ou_adia`] marca `kv_alheio` e o `acquire` limpa com os pesos na
    /// mão. Este método continua recusando para o caminho em que a recusa é a resposta
    /// honesta: soltar o motor. Ali o pedido da pessoa é a própria descarga, e adiar uma
    /// descarga é devolver `Ok` prometendo uma placa que continua ocupada.
    pub fn esquecer(&self) -> anyhow::Result<()> {
        let mut guard = self.trava_motor_sem_esperar()?;
        if let Some(carregado) = guard.as_mut() {
            carregado.engine.reset();
        }
        // O KV não é mais prefixo de conversa nenhuma, e dizer o contrário faria o
        // próximo `assumir_conversa` pular a leitura do arquivo confiando num
        // cache que acabou de ser apagado.
        *trava_estado(&self.deslocado) = None;
        Ok(())
    }

    /// Esquece o KV agora se a placa respondeu; se ela estava em carga, marca a dívida e
    /// segue. [`Self::esquecer`] recusa com `erros.motorOcupado`, e a recusa engolia o clique:
    /// lido na janela real às 01:22:56, com a folha do processo subindo de 40,5 para 718 MiB,
    /// e às 01:27:10, com a placa em 2 574,9 MiB — a barra voltou 405 ms e 407 ms depois de
    /// cada toque, e no de «Nova conversa» a fileira nova nem nasceu
    /// (`scratch/_29_irmas_nova_fria.log:5`, `scratch/_29_irmas_abrir_fria.log:5`). A pessoa
    /// tinha de repetir o gesto. Trocar de conversa não é trabalho para o
    /// motor: o que uma carga atrasa é a limpeza do cache, não a posse da conversa, e a
    /// limpeza acontece no próximo `acquire` (`reconciliar_kv`), com os pesos na mão e antes
    /// do primeiro token — o único instante em que um prefixo errado faria o modelo continuar
    /// a conversa errada.
    ///
    /// `para` é a conversa que passa a morar no buffer vivo (`None` para conversa nova,
    /// limpar e apagar): é escrito em ambos os caminhos, porque a folha do buffer é conta da
    /// casa, não do motor. Devolve `true` quando a limpeza foi feita na hora.
    pub fn esquecer_ou_adia(&self, para: Option<&str>) -> bool {
        let limpo = self.esquecer().is_ok();
        if !limpo {
            self.kv_alheio.store(true, Ordering::SeqCst);
        }
        *trava_estado(&self.deslocado) = para.map(|id| id.to_string());
        limpo
    }

    /// Os candidatos do roteador, cada um com o cabeçalho do próprio arquivo
    /// lido. Sem a ficha não há como dizer onde o modelo fica, e o roteador
    /// decidiria pela RAM do sistema — que é exatamente o que não decide a
    /// velocidade quando existe uma placa.
    pub fn candidatos(&self, available: &[&'static ModelSpec]) -> Vec<crate::ai::router::Candidato> {
        available
            .iter()
            .map(|spec| {
                let caminho = catalog::model_dir(&self.models_root, spec).join(spec.weights_file);
                let ficha = self.ficha_do_caminho(&caminho);
                crate::ai::router::Candidato { spec, ficha }
            })
            .collect()
    }

    /// A ficha de um arquivo, pelo cache assinado.
    ///
    /// A trava é tomada e largada — uma vez para consultar, uma para gravar — e
    /// nunca atravessa o `fichar`: abrir um GGUF leva centenas de milissegundos,
    /// e segurar o lock durante eles prenderia qualquer outra decisão de
    /// alojamento em curso, que é justamente o que corre em thread de turno.
    ///
    /// A poda que devolve o cache ao `TETO_DE_FICHAS` é a função à parte `poda`,
    /// separada justamente para poder ser medida sem pedir 128 pesos ao disco.
    fn ficha_do_caminho(
        &self,
        caminho: &Path,
    ) -> Option<crate::ai::alojamento::Ficha> {
        let assinatura = catalog::Assinatura::de_arquivo(caminho);
        if assinatura == catalog::Assinatura::Ausente {
            return None;
        }
        {
            let mut cache = trava_estado(&self.fichas);
            if let Some(entrada) = cache.get_mut(caminho) {
                if entrada.assinatura == assinatura {
                    entrada.carimbo = FICHA_CARIMBO.fetch_add(1, Ordering::Relaxed);
                    return Some(entrada.ficha.clone());
                }
                // Assinatura diferente é arquivo diferente: a entrada antiga não
                // vale mais e sai agora, para o teto contar o que está em RAM.
                cache.remove(caminho);
            }
        }
        let nova = crate::ai::alojamento::fichar(caminho).ok()?;
        {
            let mut cache = trava_estado(&self.fichas);
            cache.insert(
                caminho.to_path_buf(),
                FichaGuardada {
                    assinatura,
                    ficha: nova.clone(),
                    carimbo: FICHA_CARIMBO.fetch_add(1, Ordering::Relaxed),
                },
            );
            poda(&mut cache, TETO_DE_FICHAS);
        }
        Some(nova)
    }

    /// Esquece a ficha de um modelo. Chamada no ponto de escrita — o download
    /// que terminou e o peso que foi apagado — para que a decisão seguinte do
    /// roteador não saia de um arquivo que não existe mais. A assinatura já
    /// desfaz a entrada sozinha na leitura; isto é o cinto, e tem de aparecer no
    /// código de quem escreve.
    pub fn descartar_ficha(&self, spec: &ModelSpec) {
        let caminho = catalog::model_dir(&self.models_root, spec).join(spec.weights_file);
        trava_estado(&self.fichas).remove(&caminho);
    }

    /// Conta os tokens de `texto` com o modelo que já está carregado, sem trocar
    /// de modelo. `None` quando não há nenhum na memória.
    ///
    /// Existe para o roteador automático: antes ele carregava o menor modelo só
    /// para contar o pedido e depois carregava o escolhido — com dois modelos
    /// baixados, eram duas cargas de pesos por mensagem e o cache de prefixo
    /// jogado fora a cada turno. O tokenizer do modelo carregado é tão real quanto
    /// o do menor; a contagem difere em poucos tokens, e o roteador classifica por
    /// faixa, não por unidade.
    pub fn contar_com_carregado(&self, texto: &str) -> Option<anyhow::Result<usize>> {
        let guard = self.trava_motor().ok()?;
        guard.as_ref().map(|m| m.engine.count_tokens(texto))
    }

    /// Paga a dívida que [`Self::assumir_conversa`] deixou quando encontrou a placa
    /// ocupada: se o KV pode ser de outra conversa, ele cai aqui. Chamado no fim do
    /// `acquire`, que é o único instante em que um prefixo errado faz o modelo
    /// continuar a conversa errada — com os pesos na mão, antes do primeiro token.
    /// Devolve `true` quando havia dívida. A marca vai numa `swap` só: duas cargas não
    /// pagam a mesma troca duas vezes, e uma troca nova não é apagada por um `acquire`
    /// que entrou antes dela. Carga nova já vem com o cache vazio, então o `reset` ali
    /// não custa nada; reutilizar é o caso que precisa dele.
    fn reconciliar_kv(&self, carregado: Option<&mut LoadedModel>) -> bool {
        if !self.kv_alheio.swap(false, Ordering::SeqCst) {
            return false;
        }
        if let Some(modelo) = carregado {
            modelo.engine.reset();
        }
        true
    }

    /// Carrega o modelo pedido se ainda não é ele, e devolve o guard do turno.
    ///
    /// **O guard é segurado durante a geração inteira, e é assim por design**
    /// (CONC2; a regra de `CONTRIBUTING.md` descreve isto desde então). Um turno
    /// escreve no KV cache do modelo em memória célula a célula; dois turnos sobre
    /// o mesmo motor não são dois turnos mais rápidos, são o prefixo de tokens de
    /// um pedido misturado com o de outro. O que serializa isso é esta trava,
    /// tomada por `run_chat_turn` antes do primeiro token e largada depois do
    /// último — inclusive sobre a espera do gate de aprovação, que é o turno
    /// pedindo licença no meio da geração.
    ///
    /// O que nunca espera esta trava é comando síncrono da thread da janela: a
    /// tela lê os caches gravados aqui embaixo (`acelerador`, `janela`,
    /// `loaded_id`, `aplicados`) e as recusas rápidas de `esquecer` e `unload`.
    /// Quem precisa do motor de verdade — turno, `preload`, bancada, adaptadores
    /// — roda em `spawn_blocking`, onde esperar não prende quem desenha.
    ///
    /// Ordem fixa: `geracao`/`adaptadores` lidos **antes** de tomar o motor, e os
    /// caches sempre **depois** dele. Duas ordens opostas são o deadlock clássico.
    pub fn acquire(
        &self,
        spec: &'static ModelSpec,
    ) -> anyhow::Result<MutexGuard<'_, Option<LoadedModel>>> {
        // Lido antes de segurar o motor: `ajustar` toma o lock da geração e
        // depois o do motor, e duas ordens opostas são o deadlock clássico.
        let contexto = self.ajustes().contexto as usize;
        // O mesmo para os adaptadores: a escolha é lida aqui, fora do lock do
        // motor, que é segurado a geração inteira.
        let pedidos = self.adaptadores().pedidos();
        let mut guard = self.trava_motor()?;
        let stale = guard.as_ref().map(|m| m.spec.id != spec.id).unwrap_or(true);
        if stale {
            // O modelo velho sai inteiro antes de os pesos novos entrarem: carregar
            // por cima do antigo somava dois modelos e dois KV na mesma máquina.
            *guard = None;
            *trava_estado(&self.acelerador) = None;
            *trava_estado(&self.janela) = None;
            *trava_estado(&self.loaded_id) = None;
            *trava_estado(&self.aplicados) = Vec::new();
            let dir = catalog::model_dir(&self.models_root, spec);
            let mut engine = Engine::load(
                spec.id,
                &dir,
                spec.weights_file,
                spec.context_limit.min(contexto),
                &self.dlls,
            )?;
            // Os pesos recém-carregados são os de base. Aplicar aqui, e não no
            // `ajustar`, é o que faz a escolha do dono valer para o modelo que ele
            // acabou de ligar — com o relatório do motor no lugar de uma suposição.
            let aplicados = engine.usar_adaptadores(&pedidos);
            *trava_estado(&self.aplicados) = aplicados;
            // O template é o que os pesos carregados declaram. Um GGUF traz o
            // seu, e é ele que o modelo viu no treino; o arquivo do repositório
            // de origem pode ser outra versão — e versão diferente é gramática
            // de chamada de ferramenta diferente.
            let template = match engine.template() {
                Some(fonte) => ChatTemplate::from_string(fonte, spec.weights_file)?,
                None => ChatTemplate::from_file(&dir.join("chat_template.jinja"))?,
            };
            *trava_estado(&self.acelerador) = Some(engine.acelerador().clone());
            // A janela real é a que a biblioteca aceitou, e ela é gravada aqui,
            // ainda com o motor na mão: depois de soltá-lo não há como lê-la sem
            // prender a thread da janela no meio do turno.
            *trava_estado(&self.janela) = Some(engine.context());
            *guard = Some(LoadedModel { engine, template, spec });
        }
        *trava_estado(&self.loaded_id) = Some(spec.id.to_string());
        // A conta do KV é a conversa que o buffer carrega. Quem trocou de conversa com
        // a placa ocupada não esperou a placa — esperou isto, que roda com os pesos na
        // mão e antes do primeiro token.
        self.reconciliar_kv(guard.as_mut());
        // Todo caminho que fica com os pesos carimba o instante, carga nova ou
        // reutilizada. É este carimbo — e não o que a tela mostra — que autoriza o
        // descanso a devolvê-los à placa.
        self.usado_em.store(crate::agenda::agora_ms(), Ordering::Relaxed);
        Ok(guard)
    }

    /// Carrega e mantém em memória: é o que o botão "Usar" do gerenciador faz.
    pub fn preload(&self, spec: &'static ModelSpec) -> anyhow::Result<()> {
        drop(self.acquire(spec)?);
        Ok(())
    }

    /// Descarta o motor se é este modelo, para os pesos poderem ser apagados.
    /// Um turno em curso segura o motor: apagá-lo ali seria corrida.
    pub fn unload(&self, id: &str) -> anyhow::Result<()> {
        if self.is_busy() {
            anyhow::bail!(crate::idiomas::tr("erros.turnoEmAndamentoRemover", &[]));
        }
        // O portão acima não fecha o vão entre olhar o flag e travar: um turno
        // que comece nesse vão segura o motor a geração inteira, e esperar por
        // ele aqui é exatamente o congelamento que este arquivo existe para não
        // ter. Recusa na hora, com o motivo real, sem ter tocado em nada.
        self.solta_motor(id)?;
        Ok(())
    }

    /// Corpo de `unload` sem o portão de turno, para quem já reservou o lugar do
    /// turno e precisa soltar o motor sem esperar por ele. Devolve `true` só
    /// quando o motor em memória era mesmo este modelo: dizer que soltou o que
    /// não estava na placa seria a mesma mentira do contrário.
    fn solta_motor(&self, id: &str) -> anyhow::Result<bool> {
        let mut guard = self.trava_motor_sem_esperar()?;
        if guard.as_ref().map(|m| m.spec.id == id).unwrap_or(false) {
            *guard = None;
            *trava_estado(&self.acelerador) = None;
            *trava_estado(&self.janela) = None;
            *trava_estado(&self.loaded_id) = None;
            // Sem motor não há pesos, e dizer que algo está aplicado sobre nada
            // seria a tela mentir depois de um "descarregar".
            *trava_estado(&self.aplicados) = Vec::new();
            return Ok(true);
        }
        Ok(false)
    }

    /// Solta o motor para a janela nova, com o lugar do turno reservado. As três
    /// saídas dizem coisas diferentes, e a reserva é o que as separa: `Ok(false)`
    /// — não havia motor para soltar (ou há turno em curso, e a janela nova entra
    /// em vigor no próximo carregamento; a tela mostra `janela`, a que o backend
    /// aceitou, não a pedida); `Ok(true)` — o motor estava parado e caiu; `Err` —
    /// o motor está nas mãos de uma carga ou de uma troca de modelo, com o motivo
    /// real, e nada foi gravado ainda. Sem a reserva, um turno começando no vão
    /// entre o `is_busy` e a trava apareceria como "carga em curso", que é outra
    /// resposta — e é ela que a tela mostraria.
    fn liberar_motor_para_janela(&self) -> anyhow::Result<bool> {
        let Some(_reserva) = self.reservar() else {
            return Ok(false);
        };
        let Some(id) = self.loaded_id() else {
            return Ok(false);
        };
        self.solta_motor(&id)
    }

    /// Solta os pesos do modelo de conversa depois de `folga` sem turno, devolvendo a
    /// placa sem mexer no que a casa lembra: o histórico do buffer, o resumo e o
    /// arquivo da conversa ficam onde estão. É o `solta_motor` com outra razão — a
    /// troca de janela derruba o motor porque os pesos não servem mais à janela pedida,
    /// o descanso derruba porque ninguém os procurou — e a KV vai junto: o turno
    /// seguinte pré-prefila de novo, e é por isso que a folga é o dobro da do
    /// codificador. Devolve `true` só quando havia pesos e eles saíram.
    ///
    /// Não leva o `deslocado` junto. Ele diz qual conversa o **buffer** carrega, e o
    /// buffer sobrevive à descarga; apagá-lo faria o próximo `assumir_conversa` reabrir
    /// um arquivo que já está na memória dizendo que não sabe de nada. A KV morta é do
    /// motor, e o motor sabe que está vazio.
    ///
    /// Passa a vez, nunca espera: é chamada do relógio de 30 s do aplicativo, e um
    /// ticker parado no lock de uma geração atrasaria as aprovações e a agenda pela
    /// mesma porta.
    pub fn descansar_se_ocioso(&self, folga: Duration) -> bool {
        if self.is_busy() {
            // Um turno em voo empurra o relógio: a folga conta do FIM do uso. Sem
            // isto, um turno mais longo que a folga seria cortado pelo descanso no
            // instante em que a pessoa recebe a resposta — cobrando a recarga de
            // gigabytes de uma conversa que acabou de acontecer.
            self.usado_em.store(crate::agenda::agora_ms(), Ordering::Relaxed);
            return false;
        }
        let folga_ms = folga.as_millis() as u64;
        let ocioso = |usado_em: &AtomicU64| {
            let tocado = usado_em.load(Ordering::Relaxed);
            crate::ai::memoria::hora_de_esfriar(tocado, crate::agenda::agora_ms(), folga_ms)
        };
        if !ocioso(&self.usado_em) {
            return false;
        }
        let mut guard = match self.trava_motor_sem_esperar() {
            // Motor nas mãos de uma carga, de um turno ou de uma ponte, ou trava
            // envenada por um pânico: nos casos a resposta é «não é agora», e o
            // próximo toque do relógio decide de novo.
            Ok(g) => g,
            Err(_) => return false,
        };
        if guard.is_none() {
            return false;
        }
        // Relido sob a trava: entre a olhada de cima e a tomada um turno pode ter
        // reservado o lugar e estar a caminho do `acquire`. O vão que sobra — reserva
        // depois desta relida — é o mesmo que `unload` documenta, e custa uma recarga,
        // nunca um turno quebrado: quem chega depois encontra `None` e carrega limpo.
        if self.is_busy() || !ocioso(&self.usado_em) {
            return false;
        }
        *guard = None;
        *trava_estado(&self.acelerador) = None;
        *trava_estado(&self.janela) = None;
        *trava_estado(&self.loaded_id) = None;
        // Sem motor não há pesos, e dizer que algo está aplicado sobre nada é a
        // mentira que `solta_motor` já recusa para o «descarregar» da tela.
        *trava_estado(&self.aplicados) = Vec::new();
        true
    }

    /// Toma o direito de adiantar a carga dos pesos para o tempo de digitar. A folga da
    /// casa devolve a placa; isto é o que faz a pessoa não pagar por tê-la devolvido:
    /// medido nesta máquina, 15 483 ms para levantar um 9B e 18 239 ms no primeiro turno
    /// depois do descanso — tempo que existe de sobra entre a primeira tecla e o Enviar.
    ///
    /// Devolve `false` e não toca em nada quando não há o que adiantar: turno em curso
    /// (gerar é o trabalho da vez, e uma tecla não empresta a placa que está gerando), os
    /// pesos daquele modelo já de pé, ou alguém aquecendo agora. É o carimbo, não o
    /// trabalho: quem leva o `true` devolve com [`Self::devolver_aquecimento`] no fim da
    /// carga, senão a casa nunca mais tenta.
    ///
    /// A olhada é por id, não «há algum motor»: fixar outro modelo em `geracao.json` troca
    /// os pesos no turno seguinte de qualquer jeito, e adiantar essa troca é trabalho
    /// adiantável. Toda recusa acontece antes da tomada do direito — uma tecla que não tem
    /// o que fazer não pode fechar a porta para as seguintes.
    pub fn tomar_aquecimento(&self, id: &str) -> bool {
        !self.is_busy()
            && self.loaded_id().as_deref() != Some(id)
            && !self.aquecendo.swap(true, Ordering::AcqRel)
    }

    /// Devolve o direito tomado por [`Self::tomar_aquecimento`]. Sem isto, uma carga que
    /// falhou — arquivo pela metade, placa que recusou — deixaria a casa sem nunca mais
    /// tentar adiantar nada.
    pub fn devolver_aquecimento(&self) {
        self.aquecendo.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// O turno segura `loaded` a geração inteira, e foi assim que a janela do
    /// modelo virou um número que a thread da janela espera: `ai_status` é
    /// comando síncrono, e todo comando síncrono corre na thread que desenha e
    /// que recebe o clique. Prender essa thread prende também a aprovação da
    /// ferramenta que o turno espera — duas pontas se esperando para sempre, com
    /// a placa a 0%. O contrato é o da linha 473 de `commands.rs`: o que
    /// `ai_status` lê precisa responder com o motor preso.
    #[test]
    fn o_estado_da_tela_responde_com_o_motor_preso() {
        let raiz = std::env::temp_dir().join(format!("aether-estado-{}", std::process::id()));
        let ai = Arc::new(AiRuntime::new(
            raiz.clone(),
            Vec::new(),
            raiz.join("geracao.json"),
            raiz.join("adaptadores.json"),
        ));
        let guard = ai.loaded.lock().expect("motor envenenado");

        let outro = Arc::clone(&ai);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send((
                outro.loaded_id(),
                outro.acelerador(),
                outro.ajustes(),
                outro.janela(),
                outro.is_busy(),
            ));
        });

        // Sem timeout isto seria um teste que enforca a própria suíte: o
        // deadlock não devolve o controle, ele espera.
        let lido = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a leitura do estado esperou o motor: comando síncrono prendeu a UI");
        drop(guard);
        drop(lido);
    }

    fn runtime_de_teste(nome: &str) -> Arc<AiRuntime> {
        let raiz = std::env::temp_dir().join(format!("aether-{nome}-{}", std::process::id()));
        Arc::new(AiRuntime::new(
            raiz.clone(),
            Vec::new(),
            raiz.join("geracao.json"),
            raiz.join("adaptadores.json"),
        ))
    }

    /// As duas quants do codificador dividem a pasta e, com ela, o
    /// `tokenizer.json.part`. O guarda por id deixava as duas baixando juntas:
    /// uma publicava o arquivo conferido e a outra, com o handle ainda aberto,
    /// anexava a cauda que estava recebendo — o tokenizador publicado virava
    /// JSON válido seguido de lixo, e o índice recusava abrir.
    #[test]
    fn duas_quants_da_mesma_pasta_nao_baixam_juntas() {
        let ai = runtime_de_teste("downloads-pasta");
        // A primeira remessa precisa continuar viva até o fim do teste: um
        // `assert!(...is_ok())` descartaria a guarda no ponto-e-vírgula, devolvia
        // a pasta na hora, e o verde abaixo passaria sem haver duas quants em
        // curso disputando o mesmo arquivo.
        let q8 = ai
            .begin_download("qwen3-embedding-0.6b-q8_0", "qwen3-embedding-0.6b")
            .expect("a pasta livre aceita a primeira quant");
        let recusa = match ai.begin_download("qwen3-embedding-0.6b-f16", "qwen3-embedding-0.6b") {
            Err(recusa) => recusa,
            Ok(irma) => panic!(
                "a quant irmã entrou na pasta que {} está escrevendo",
                irma.id
            ),
        };
        // O motivo nomeia a vizinha. Dizer "este modelo já está sendo baixado"
        // para a quant que nunca foi pedida manda o dono esperar por uma remessa
        // que não existe — e o `Parar` daquele id devolve falso.
        match recusa {
            Recusa::Pasta { por } => assert_eq!(por, "qwen3-embedding-0.6b-q8_0"),
            outra => panic!("recusa errada: {outra:?}"),
        }
        assert!(matches!(
            ai.begin_download("qwen3-embedding-0.6b-q8_0", "qwen3-embedding-0.6b"),
            Err(Recusa::EmCurso)
        ));
        // Pasta diferente não é a mesma remessa: o guarda não pode virar fila
        // global de um download por vez.
        let granite = ai
            .begin_download("granite-4.2-3b-Q4_K_M", "granite-4.2-3b")
            .expect("outra pasta não é a mesma remessa");

        q8.concluir();
        let f16 = ai
            .begin_download("qwen3-embedding-0.6b-f16", "qwen3-embedding-0.6b")
            .expect("a pasta livre tem de aceitar a outra quant");
        assert!(ai.cancel_download("qwen3-embedding-0.6b-f16"));
        assert!(f16.cancel().load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(
            ai.downloading(),
            vec!["granite-4.2-3b-Q4_K_M", "qwen3-embedding-0.6b-f16"]
        );
        drop(granite);
        assert_eq!(ai.downloading(), vec!["qwen3-embedding-0.6b-f16"]);
    }

    /// A tarefa de download pode morrer por panic no meio de uma remessa de vários
    /// gigabytes, e o slot não pode sobreviver a ela: sem o `Drop` da guarda, a
    /// pasta ficaria recusada até o app reiniciar — o modelo inteiro e todas as
    /// suas quants, com a UI dizendo que algo está baixando que já morreu.
    #[test]
    fn a_tarefa_que_panicou_devolve_a_pasta() {
        let ai = runtime_de_teste("downloads-panic");
        let remessa = ai
            .begin_download("qwen3-embedding-0.6b-q8_0", "qwen3-embedding-0.6b")
            .expect("a pasta livre aceita a primeira quant");
        let outro = Arc::clone(&ai);
        let panico = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _remessa = remessa;
            panic!("a tarefa morreu antes de publicar o arquivo");
        }));
        assert!(panico.is_err(), "o corpo tinha de morrer no meio da remessa");
        assert_eq!(ai.downloading(), Vec::<String>::new());
        // Livre de verdade: a irmã entra, e o cancelador é o dela, não um eco do
        // que afundou.
        let irma = ai
            .begin_download("qwen3-embedding-0.6b-f16", "qwen3-embedding-0.6b")
            .expect("a pasta devolvida pelo panic aceita a outra quant");
        assert!(!irma.cancel().load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(outro.downloading(), vec!["qwen3-embedding-0.6b-f16"]);
    }

    /// Vermelho-primeiro: o `esquecer` antigo fazia `loaded.lock()` e devolvia
    /// `()`. Com o motor preso (o turno o segura a geração inteira), ele esperava
    /// o turno todo — o `recv_timeout` abaixo expirava, e a thread da janela ficava
    /// congelada. Agora o lock é tentado: motor ocupado devolve o motivo real na
    /// hora, sem esperar. O guard fica preso de propósito para simular a geração.
    #[test]
    fn o_esquecer_nao_espera_o_motor_no_meio_do_turno() {
        let ai = runtime_de_teste("esquecer");
        let guard = ai.loaded.lock().expect("motor envenenado");

        let outro = Arc::clone(&ai);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(outro.esquecer());
        });

        let resultado = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("esquecer esperou o motor: a troca de conversa prenderia a UI o turno inteiro");
        assert!(
            resultado.is_err(),
            "com o motor ocupado o esquecer devia recusar com o motivo real, não bloquear"
        );
        drop(guard);
    }

    /// Vermelho-primeiro, e o vermelho foi visto na tela antes de escrito: com a trava
    /// do motor segurada pela tecla que adianta a carga (parte 28), `assumir_conversa`
    /// chamava `esquecer`, o `try_lock` devolvia `WouldBlock`, e o clique da pessoa virava a
    /// barra «o motor está ocupado carregando ou trocando o modelo» — lida 405 ms depois do
    /// toque em «Nova conversa» com a placa subindo de 40,5 para 718 MiB
    /// (`scratch/_29_irmas_nova_fria.log:5`) e 407 ms depois do toque numa conversa da lista
    /// com a placa em 2 574,9 MiB (`scratch/_29_irmas_abrir_fria.log:5`). Trocar de conversa
    /// não é trabalho para o motor: o que uma carga em curso atrasa é a limpeza do KV, e a
    /// limpeza foi para o `acquire`.
    #[test]
    fn a_troca_de_conversa_nao_recusa_enquanto_a_placa_esta_carregando() {
        let ai = runtime_de_teste("troca-quente");
        let raiz = std::env::temp_dir().join(format!(
            "aether-conversas-troca-quente-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&raiz);
        let conversas = crate::conversas::Conversas::novo(raiz);
        let uma = conversas.garantir().expect("a casa tem uma conversa");
        let outra = conversas.criar_sem_ativar().expect("a casa aceita outra");
        let frases = vec![ChatMessage::new("user", "a frase da pessoa")];
        conversas
            .gravar(&outra.id, &frases, None)
            .expect("gravou a segunda conversa");

        // Placa livre: a limpeza acontece na hora e nada fica devendo.
        ai.assumir_conversa(&conversas, &uma).expect("troca com a placa livre");
        assert!(
            !ai.kv_alheio.load(Ordering::SeqCst),
            "com o motor livre a conversa troca sem deixar dívida"
        );
        // A mesma conversa de novo: nem buffer nem KV se mexem — é aqui que o prefixo
        // que a tecla adiantou sobrevive ao turno seguinte.
        ai.assumir_conversa(&conversas, &uma).expect("reassumir a mesma conversa");
        assert_eq!(ai.conversa_no_buffer().as_deref(), Some(uma.as_str()));
        assert!(
            !ai.kv_alheio.load(Ordering::SeqCst),
            "reassumir a conversa do buffer não pode mandar o prefixo embora"
        );

        // A carga em curso segura a trava: o clique tem de passar, e a conta fica para
        // o `acquire`.
        let carga = ai.loaded.lock().expect("motor envenenado");
        ai.assumir_conversa(&conversas, &outra.id)
            .expect("uma carga em curso não é motivo para recusar o clique da pessoa");
        drop(carga);
        assert_eq!(
            ai.conversa_no_buffer().as_deref(),
            Some(outra.id.as_str()),
            "a troca aconteceu apesar da carga"
        );
        assert_eq!(
            crate::ai::session::trava_historico(&ai.history).len(),
            1,
            "o buffer é o histórico da conversa nova, não o da anterior"
        );
        assert!(
            ai.kv_alheio.load(Ordering::SeqCst),
            "limpeza adiada tem de ficar marcada para o próximo acquire"
        );
    }

    /// A conta que as quatro portas de troca passaram a fazer pela mesma agulha. Vermelho por
    /// mutação, porque o método tem de existir para o teste compilar: tirar a marca deixa o KV
    /// velho servindo a conversa nova (`o_turno_seguinte` continua a conversa anterior), tirar
    /// a folha deixa o buffer jurando pertencer a uma conversa que não é a do histórico carregado.
    #[test]
    fn o_adia_do_kv_marca_a_divida_e_troca_a_folha() {
        let ai = runtime_de_teste("adia-kv");
        assert!(
            ai.esquecer_ou_adia(Some("conversa-livre")),
            "com a placa livre a limpeza é agora e o método diz que foi"
        );
        assert_eq!(ai.conversa_no_buffer().as_deref(), Some("conversa-livre"));
        assert!(
            !ai.kv_alheio.load(Ordering::SeqCst),
            "limpeza feita na hora não deixa dívida"
        );

        let carga = ai.loaded.lock().expect("motor envenenado");
        assert!(
            !ai.esquecer_ou_adia(None),
            "com a placa em carga o método devolve falso — e não devolve erro"
        );
        drop(carga);
        assert_eq!(
            ai.conversa_no_buffer().as_deref(),
            None,
            "a folha do buffer troca mesmo com a carga em curso; o que atrasa é o cache"
        );
        assert!(
            ai.kv_alheio.load(Ordering::SeqCst),
            "adiar a limpeza sem marcar a dívida é deixar o prefixo errado na boca do modelo"
        );
        assert!(
            ai.reconciliar_kv(None),
            "a dívida marcada é paga pelo próximo acquire"
        );
    }

    /// A dívida é de uma carga só. Se a marca sobrevivesse ao pagamento, todo turno da
    /// mesma conversa derrubaria o KV e o cache de prefixo — o preço que a tecla de
    /// parte 28 pagou por adiantar a carga — e se ela não fosse consumida, a conversa
    /// errada ficaria na boca do modelo.
    #[test]
    fn a_marca_de_kv_alheio_e_paga_uma_vez_só() {
        let ai = runtime_de_teste("kv-alheio");
        assert!(
            !ai.reconciliar_kv(None),
            "sem troca pendente não há o que reconciliar"
        );
        ai.kv_alheio.store(true, Ordering::SeqCst);
        assert!(
            ai.reconciliar_kv(None),
            "a dívida marcada tem de ser paga por este acquire"
        );
        assert!(
            !ai.kv_alheio.load(Ordering::SeqCst),
            "pagar a dívida tem de apagá-la"
        );
        assert!(
            !ai.reconciliar_kv(None),
            "a mesma troca não é paga duas vezes"
        );
    }

    /// A fivela está no `acquire`, não só na marca: sem a chamada, o KV da conversa
    /// antiga continuaria servindo o turno — que é exatamente o que `esquecer` existe
    /// para impedir. Varredura porque carregar pesos de verdade não cabe num teste de
    /// unidade, e um contrato que só vive na cabeça de quem escreveu é contrato nenhum.
    #[test]
    fn a_carga_do_motor_reconcilia_o_kv() {
        let fonte = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/state.rs"),
        )
        .expect("li src/state.rs");
        let linhas: Vec<&str> = fonte.lines().collect();
        let começa = linhas
            .iter()
            .position(|l| l.contains("pub fn acquire("))
            .expect("o acquire existe em state.rs");
        let termina = linhas[começa + 1..]
            .iter()
            .position(|l| l.trim_end() == "    }")
            .map(|p| começa + 1 + p)
            .expect("o corpo do acquire fecha");
        let corpo = &linhas[começa..=termina];
        let trava = corpo
            .iter()
            .position(|l| l.contains("self.trava_motor()?"))
            .expect("o acquire toma a trava do motor");
        let chamadas: Vec<usize> = corpo
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains("self.reconciliar_kv("))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            chamadas.len(),
            1,
            "PROBE corpo=linha{}..{} reconcilia={:?} — a carga do motor tem de reconciliar o KV \
             exatamente uma vez",
            começa + 1,
            termina + 1,
            chamadas,
        );
        assert!(
            chamadas[0] > trava,
            "PROBE trava={} reconcilia={} — a reconciliação tem de correr com a placa já na mão",
            começa + 1 + trava,
            começa + 1 + chamadas[0],
        );
    }

    /// Vermelho-primeiro (CONC2, opção 2): `ai_ajustar` é comando síncrono, e
    /// `ajustar` chamava `unload`, que fazia `loaded.lock()` **bloqueante**. Com
    /// um turno em curso — ou uma carga em curso, que é o `preload` segurando a
    /// mesma trava por segundos — a thread da janela esperava ali, exatamente o
    /// congelamento que a regra de `CONTRIBUTING.md` proíbe. O guard preso abaixo
    /// é a geração em curso; a troca de janela tem de recusar na hora, com o
    /// motivo real, sem ter gravado nada.
    #[test]
    fn a_troca_de_janela_nao_espera_o_motor_na_thread_da_janela() {
        let ai = runtime_de_teste("janela");
        // Sem modelo em memória não há o que soltar, e o caminho nem tenta o
        // motor: é ele que precisa estar aberto para a barreira fazer sentido.
        *ai.loaded_id.lock().expect("modelo envenenado") =
            Some("granite-4.2-3b-Q4_K_M".to_string());
        let antes = ai.ajustes();
        let novos = geracao::Ajustes { contexto: antes.contexto + 4096, ..antes.clone() };

        let guard = ai.loaded.lock().expect("motor envenenado");
        let outro = Arc::clone(&ai);
        let (tx, rx) = mpsc::channel();
        // `thread::scope` travaria a suíte aqui: no estado vermelho o thread
        // chamado fica preso no `lock()`, e o join do scope espera esse mesmo
        // lock. Um thread comum devolve o controle e morre quando o
        // `guard` abaixo é solto.
        std::thread::spawn(move || {
            let _ = tx.send(outro.ajustar(novos));
        });

        // A barreira de 500 ms é a da casa (`o_estado_nao_espera_o_motor_da_varredura`).
        let chegou = rx.recv_timeout(Duration::from_millis(500));
        drop(guard);

        let resultado = chegou.expect(
            "ajustar esperou o motor: um comando síncrono prendeu a thread da janela a geração inteira",
        );
        let erro = resultado.expect_err("com o motor nas mãos de outra tarefa a troca de janela tinha de recusar");
        let motivo = erro.to_string();
        assert!(
            motivo.contains("motor"),
            "esperava o motivo real de motor ocupado, veio: {motivo}"
        );
        // Recusa limpa, sem efeito pela metade: nada foi gravado, nada mudou em
        // memória, e a reserva do turno foi devolvida.
        assert_eq!(ai.ajustes().contexto, antes.contexto, "a janela foi trocada apesar da recusa");
        assert!(!ai.is_busy(), "a reserva do turno ficou presa na recusa");
    }

    /// Vermelho-primeiro (A8): o `expect` na trava do motor derrubava a thread.
    /// Ela é segurada por código que pode panicar no meio — a carga dos pesos, a
    /// aplicação delta a delta dos adaptadores, uma geração — e nesses casos o
    /// `LoadedModel` dentro da trava **não** é um estado válido: seria continuar
    /// a conversa com pesos meio-aplicados, que não são modelo publicado nenhum.
    /// A resposta certa é o erro real, com o motor descartado, não um panic e
    /// também não uma recuperação silenciosa.
    #[test]
    fn o_motor_envenenado_devolve_o_motivo_real_e_descarta_o_motor() {
        let ai = runtime_de_teste("motor-envenenado");
        let dentro = Arc::clone(&ai);
        let envenenador = std::thread::spawn(move || {
            let _guard = dentro.loaded.lock().expect("motor envenenado");
            panic!("um panic segurando a trava do motor");
        });
        let _ = envenenador.join();
        assert!(ai.loaded.is_poisoned(), "o teste não envenenou a trava do motor");

        let spec = catalog::find("granite-4.2-3b-Q4_K_M").expect("modelo do catálogo");
        // `MutexGuard<Option<LoadedModel>>` não é `Debug`, e um motor em memória
        // não tem como ser impresso: é `err()`, não `expect_err()`.
        let adquirido = ai.acquire(spec);
        assert!(
            adquirido.is_err(),
            "com a trava envenenada o acquire tinha de devolver o motivo real, não panicar"
        );
        let erro = adquirido.err().expect("o acquire devolveu o motor");
        assert!(
            erro.to_string().contains("motor"),
            "esperava o motivo real do motor, veio: {erro}"
        );
        // Descartado, não reaproveitado: a trava volta a ser utilizável e o
        // próximo carregamento vem dos pesos em disco, não do payload suspeito.
        assert!(!ai.loaded.is_poisoned(), "a trava do motor continuou envenenada");
        assert!(ai.loaded.lock().expect("motor envenenado").is_none());
        assert_eq!(ai.loaded_id(), None, "o cache de modelo dizia haver motor");
    }

    /// Vermelho-primeiro (A8): o `esquecer` panicava na trava envenenada, e ele
    /// é chamado por comando síncrono da janela — panicar ali fecha a aplicação
    /// inteira no meio de um clique. A política do motor é uma só: motivo real.
    #[test]
    fn o_esquecer_devolve_o_motivo_real_quando_a_trava_do_motor_esta_envenenada() {
        let ai = runtime_de_teste("esquecer-envenenado");
        let dentro = Arc::clone(&ai);
        let envenenador = std::thread::spawn(move || {
            let _guard = dentro.loaded.lock().expect("motor envenenado");
            panic!("um panic segurando a trava do motor");
        });
        let _ = envenenador.join();

        let erro = ai
            .esquecer()
            .expect_err("com a trava envenenada o esquecer tinha de devolver o motivo real");
        assert!(erro.to_string().contains("motor"), "veio: {erro}");
        assert!(!ai.loaded.is_poisoned(), "a trava continuou envenenada");
    }

    /// A atomicidade que fecha o TOCTOU: enquanto a troca de conversa está dentro
    /// da reserva, um turno NÃO pode começar — o `begin` do `chat_send` é o mesmo
    /// CAS e a reserva o derrota. Antes, o comando olhava `is_busy` e só depois
    /// agia; um turno que começasse nesse gap disputava o KV e o histórico.
    #[test]
    fn a_troca_de_conversa_reserva_o_lugar_do_turno() {
        let ai = runtime_de_teste("reserva");
        let (entrou_tx, entrou_rx) = mpsc::channel();
        let (pode_sair_tx, pode_sair_rx) = mpsc::channel();

        let outro = Arc::clone(&ai);
        let troca = std::thread::spawn(move || {
            outro.troca_exclusiva(|| {
                entrou_tx.send(()).expect("canal da troca fechado");
                // Segura a reserva aberta para o teste tentar começar um turno.
                pode_sair_rx.recv().expect("canal da troca fechado");
                Ok(())
            })
        });

        entrou_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a troca não começou");
        assert!(
            ai.reservar().is_none(),
            "um turno começou no meio da troca de conversa: a reserva não é atômica"
        );
        pode_sair_tx.send(()).expect("canal da troca fechado");
        troca.join().expect("a thread da troca panicou").expect("a troca falhou");
        // Liberada a reserva, o turno volta a poder começar.
        assert!(ai.reservar().is_some(), "a reserva não foi liberada no fim da troca");
    }

    /// Nada simulado: com um turno já em curso, a troca recusa com o motivo real
    /// e o corpo da troca nem roda — não há sucesso falso nem efeito pela metade.
    #[test]
    fn a_troca_recusa_com_o_motivo_real_quando_ha_turno() {
        let ai = runtime_de_teste("recusa");
        let reserva = ai.reservar().expect("o turno de teste não começou");

        let executou = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&executou);
        let resultado = ai.troca_exclusiva(|| {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        });

        let erro = resultado.expect_err("a troca devia recusar com turno em curso");
        assert!(
            !executou.load(Ordering::SeqCst),
            "a troca rodou mesmo com um turno em curso"
        );
        let motivo = erro.to_string();
        assert!(
            motivo.contains("turno"),
            "esperava o motivo real de turno em curso, veio: {motivo}"
        );
        drop(reserva);
    }

    #[test]
    fn uma_reserva_recusada_nao_cancela_o_turno_ativo() {
        let ai = runtime_de_teste("cancelamento-independente");
        let ativo = ai.reservar().expect("o turno ativo não começou");

        assert!(ai.request_cancel(ativo.id()));
        assert!(
            ai.reservar().is_none(),
            "uma segunda reserva furou o turno ativo"
        );
        assert!(
            ai.reservar_dono().is_none(),
            "a variante dona furou o turno ativo"
        );
        assert!(
            ativo.cancel().load(Ordering::Relaxed),
            "a reserva recusada apagou o cancelamento do turno ativo"
        );
        assert!(
            ativo.token().is_cancelled(),
            "o token do turno não foi cancelado"
        );
        assert!(ai.is_busy(), "a recusa liberou o turno ativo");
    }

    #[test]
    fn cada_turno_tem_identidade_e_cancelamento_proprios() {
        let ai = runtime_de_teste("identidade-de-turno");
        let antigo = ai.reservar().expect("o turno antigo não começou");
        assert!(ai.request_cancel(antigo.id()));
        assert!(antigo.cancel().load(Ordering::Relaxed));

        ai.end(antigo.id());
        let novo = ai.reservar().expect("o turno novo não começou");
        assert_ne!(
            novo.id(),
            antigo.id(),
            "dois turnos receberam a mesma identidade"
        );
        assert!(
            !ai.request_cancel(antigo.id()),
            "um cancelamento atrasado alcançou o turno novo"
        );
        assert!(
            !novo.cancel().load(Ordering::Relaxed),
            "o cancelamento antigo vazou para o turno novo"
        );
        assert!(
            !novo.token().is_cancelled(),
            "o token antigo vazou para o novo"
        );

        ai.end(antigo.id());
        assert!(ai.is_busy(), "o fim antigo liberou o turno novo");
        drop(novo);
        assert!(!ai.is_busy(), "o fim do turno novo não liberou a reserva");
    }

    #[tokio::test]
    async fn a_reserva_dona_so_libera_quando_o_closure_termina() {
        let ai = runtime_de_teste("reserva-dona");
        let reserva = ai.reservar_dono().expect("o turno dono não começou");
        let id = reserva.id();
        let cancel = reserva.cancel();
        let token = reserva.token();
        let (entrou_tx, mut entrou_rx) = tokio::sync::mpsc::channel(1);
        let (sair_tx, sair_rx) = mpsc::channel();

        // O tipo só compila aqui se for Send + 'static. A reserva é movida, não
        // extraída: busy continua preso durante todo o corpo do closure.
        let tarefa = tokio::task::spawn_blocking(move || {
            let _reserva = reserva;
            entrou_tx
                .blocking_send(id)
                .expect("canal de entrada fechado");
            sair_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("o teste não soltou o closure");
        });

        assert_eq!(entrou_rx.recv().await.expect("o closure não começou"), id);
        assert!(ai.is_busy(), "a reserva dona liberou busy antes do closure");
        assert_eq!(ai.active_turn().map(|turno| turno.id), Some(id));
        assert!(ai.reservar().is_none(), "outro turno furou a reserva dona");
        assert!(
            ai.reservar_dono().is_none(),
            "outra reserva dona furou o turno"
        );
        assert!(ai.request_cancel(id), "o turno dono não foi cancelado");
        assert!(
            cancel.load(Ordering::Relaxed),
            "o cancelador dono não mudou"
        );
        assert!(token.is_cancelled(), "o token dono não foi cancelado");

        sair_tx.send(()).expect("canal de saída fechado");
        tokio::time::timeout(Duration::from_secs(5), tarefa)
            .await
            .expect("o closure não terminou")
            .expect("o closure panicou");
        assert!(!ai.is_busy(), "o fim do closure não liberou busy");
        assert!(
            ai.active_turn().is_none(),
            "o fim do closure não soltou o turno"
        );
    }

    #[tokio::test]
    async fn a_espera_so_aguarda_a_identidade_pedida() {
        let ai = runtime_de_teste("espera-por-turno");
        let ativo = ai.reservar_dono().expect("o turno ativo não começou");
        let id = ativo.id();
        let outro_id = id + 1;

        // Errar o id não pode esperar o busy alheio.
        tokio::time::timeout(Duration::from_millis(100), ai.wait_stopped(outro_id))
            .await
            .expect("a espera de outro id ficou presa no turno alheio");
        assert!(ai.is_busy(), "a espera errada liberou o turno alheio");

        // O future é habilitado e fica pendente enquanto este id está ativo.
        let mut espera = Box::pin(ai.wait_stopped(id));
        assert!(
            futures_util::poll!(espera.as_mut()).is_pending(),
            "a espera do turno ativo terminou cedo"
        );
        drop(ativo);
        assert!(
            futures_util::poll!(espera.as_mut()).is_ready(),
            "o fim do turno não acordou o future já habilitado"
        );

        // Um id encerrado também não espera o turno seguinte.
        let novo = ai.reservar_dono().expect("o turno novo não começou");
        assert_eq!(novo.id(), outro_id);
        tokio::time::timeout(Duration::from_millis(100), ai.wait_stopped(id))
            .await
            .expect("a espera do id antigo ficou presa no turno novo");
        assert!(ai.is_busy(), "a espera antiga liberou o turno novo");
    }

    // ─── O cache de fichas assinado ───────────────────────────────────────────

    /// Pasta de teste isolada por nome e por processo, limpa no fim — o contrato
    /// de `raiz_de_teste` do catálogo, que este módulo ainda não tinha porque os
    /// testes daqui não escreviam disco. Cada teste tem o seu nome: os testes
    /// correm em threads do mesmo processo, e duas fichas de teste no mesmo
    /// caminho pisariam uma na outra.
    fn raiz_de_teste(nome: &str) -> PathBuf {
        let raiz =
            std::env::temp_dir().join(format!("aether-fichas-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).expect("pasta de teste criada");
        raiz
    }

    fn runtime_em(raiz: &Path) -> Arc<AiRuntime> {
        Arc::new(AiRuntime::new(
            raiz.to_path_buf(),
            Vec::new(),
            raiz.join("geracao.json"),
            raiz.join("adaptadores.json"),
        ))
    }

    /// Um GGUF v3 de verdade, byte a byte, com só a geometria que `fichar` exige:
    /// arquitetura, `block_count`, `embedding_length` e `attention.head_count`.
    /// Os tipos são os do parser de `cabecalho::ler` (4 = U32, 8 = texto), e
    /// `marca` é um texto livre no cabeçalho: é ela que muda o **tamanho** do
    /// arquivo sem mudar o resto, que é o único tipo de mudança que a assinatura
    /// jura pegar — ver `a_assinatura_manda_na_ficha_guardada`.
    fn escreve_gguf(caminho: &Path, arquitetura: &str, camadas: u32, marca: &str) {
        const U32: u32 = 4;
        const STR: u32 = 8;
        fn texto(s: &str) -> Vec<u8> {
            let mut v = (s.len() as u64).to_le_bytes().to_vec();
            v.extend_from_slice(s.as_bytes());
            v
        }
        fn par(chave: &str, tipo: u32, corpo: Vec<u8>) -> Vec<u8> {
            let mut v = texto(chave);
            v.extend_from_slice(&tipo.to_le_bytes());
            v.extend_from_slice(&corpo);
            v
        }
        fn numero(v: u32) -> Vec<u8> {
            v.to_le_bytes().to_vec()
        }
        let p = |s: &str| format!("{arquitetura}.{s}");
        let kvs = vec![
            par("general.architecture", STR, texto(arquitetura)),
            par("general.marca", STR, texto(marca)),
            par(&p("block_count"), U32, numero(camadas)),
            par(&p("embedding_length"), U32, numero(2560)),
            par(&p("attention.head_count"), U32, numero(8)),
        ];
        let mut arquivo: Vec<u8> = b"GGUF".to_vec();
        arquivo.extend_from_slice(&3u32.to_le_bytes());
        // Nenhum tensor: o que a ficha precisa é do cabeçalho, e o peso inteiro
        // não precisa estar no disco para o cache ser medido.
        arquivo.extend_from_slice(&0u64.to_le_bytes());
        arquivo.extend_from_slice(&(kvs.len() as u64).to_le_bytes());
        for kv in kvs {
            arquivo.extend_from_slice(&kv);
        }
        std::fs::write(caminho, arquivo).expect("peso de teste escrito");
    }

    /// Uma ficha sem disco, para a poda medida pura: só os campos que as
    /// asserções olham.
    fn ficha_de_teste(arquivo: &str, camadas: usize) -> crate::ai::alojamento::Ficha {
        crate::ai::alojamento::Ficha {
            arquivo: arquivo.to_string(),
            arquitetura: "granite".to_string(),
            camadas,
            pesos_total: 0,
            camada: vec![0; camadas],
            fixo: 0,
            kv_por_token: 0,
            estado_recorrente: 0,
            janela_maxima: 0,
            template: None,
            eos: Vec::new(),
            paradas: Vec::new(),
        }
    }

    fn assinatura_de_teste(bytes: u64) -> catalog::Assinatura {
        catalog::Assinatura::Presente { bytes, modificado: None, criado: None }
    }

    /// A política de saída, medida com teto quatro: corta a de menor carimbo, uma
    /// por vez, até voltar para dentro do teto, e a última a chegar é a última a
    /// sair. Os carimbos são escritos à mão porque o que se mede é a ordem
    /// relativa entre eles — o `FICHA_CARIMBO` global avança com os outros testes
    /// do processo, e nenhum valor absoluto daqui é contrato.
    #[test]
    fn a_poda_corta_a_mais_velha_e_poupa_a_ultima_chegada() {
        let mut cache: HashMap<PathBuf, FichaGuardada> = HashMap::new();
        for i in 0..6u64 {
            let nome = format!("peso-{i}.gguf");
            cache.insert(
                PathBuf::from(&nome),
                FichaGuardada {
                    assinatura: assinatura_de_teste(1024 + i),
                    ficha: ficha_de_teste(&nome, 4),
                    carimbo: 10 + i,
                },
            );
        }

        poda(&mut cache, 4);

        assert_eq!(cache.len(), 4, "o teto é um teto, não uma média");
        assert!(
            !cache.contains_key(Path::new("peso-0.gguf"))
                && !cache.contains_key(Path::new("peso-1.gguf")),
            "as duas mais velhas em uso é que tinham de sair"
        );
        assert!(
            cache.contains_key(Path::new("peso-5.gguf")),
            "a recém-chegada é justamente a que a poda tem de poupar"
        );

        // Dentro do teto a poda é uma não-ação: não corta por cortar.
        poda(&mut cache, 4);
        assert_eq!(cache.len(), 4, "poda abaixo do teto mexeu no cache");

        // Um cache que chega acima do teto volta inteiro para dentro dele — é o
        // `while`, não um `if`: sete entradas fora para o teto dois saem as
        // cinco mais velhas, na ordem.
        let mut cheio: HashMap<PathBuf, FichaGuardada> = HashMap::new();
        for i in 0..9u64 {
            let nome = format!("cheio-{i}.gguf");
            cheio.insert(
                PathBuf::from(&nome),
                FichaGuardada {
                    assinatura: assinatura_de_teste(2048 + i),
                    ficha: ficha_de_teste(&nome, 4),
                    carimbo: i,
                },
            );
        }
        poda(&mut cheio, 2);
        assert_eq!(cheio.len(), 2, "o while não devolveu o cache ao teto");
        assert!(
            cheio.contains_key(Path::new("cheio-7.gguf"))
                && cheio.contains_key(Path::new("cheio-8.gguf")),
            "sobraram as duas mais novas em uso"
        );
    }

    /// O teto de produção pelo caminho de verdade, com o `TETO_DE_FICHAS` de
    /// sempre: um peso mínimo por entrada, escrito em disco, lido um por um. São
    /// 130 arquivos de ~120 bytes — o que o teste não faz é baixar o teto para si
    /// mesmo, porque um teto de teste não é o teto que roda.
    #[test]
    fn o_cache_de_fichas_para_no_teto_de_producao() {
        let raiz = raiz_de_teste("teto");
        let ai = runtime_em(&raiz);
        let pesos: Vec<PathBuf> = (0..TETO_DE_FICHAS + 2)
            .map(|i| {
                let caminho = raiz.join(format!("peso-{i:03}.gguf"));
                escreve_gguf(&caminho, "granite", 4, &format!("peso-{i:03}"));
                caminho
            })
            .collect();

        for caminho in &pesos {
            assert!(
                ai.ficha_do_caminho(caminho).is_some(),
                "o peso {} não fichou: o fixture não é um GGUF legível",
                caminho.display()
            );
        }

        let cache = trava_estado(&ai.fichas);
        assert_eq!(
            cache.len(),
            TETO_DE_FICHAS,
            "o cache passou do teto: a poda não está no caminho de leitura"
        );
        assert!(
            !cache.contains_key(&pesos[0]) && !cache.contains_key(&pesos[1]),
            "a vítima tinha de ser a mais velha em uso, e não a mais nova"
        );
        assert!(
            cache.contains_key(&pesos[pesos.len() - 1]),
            "a última ficha a chegar foi a primeira a sair"
        );
        drop(cache);
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// A assinatura é quem manda na entrada, e não o caminho.
    ///
    /// A reescrita muda **também o tamanho** do arquivo — nunca só o conteúdo. É
    /// a regra da casa, medida nesta máquina em
    /// `catalog::a_assinatura_muda_quando_o_arquivo_muda_de_tamanho`: o NTFS lê a
    /// hora de um relógio cacheado em tique de ~16 ms, então reescrever o mesmo
    /// comprimento pode deixar a assinatura idêntica. Um verde vindo de
    /// "reescrevi o mesmo tamanho e a assinatura mudou" seria falso.
    #[test]
    fn a_assinatura_manda_na_ficha_guardada() {
        let raiz = raiz_de_teste("assinatura");
        let ai = runtime_em(&raiz);
        let caminho = raiz.join("peso.gguf");

        escreve_gguf(&caminho, "granite", 4, "v1");
        let assinada_antes = catalog::Assinatura::de_arquivo(&caminho);
        let primeira = ai.ficha_do_caminho(&caminho).expect("o primeiro peso fichou");
        assert_eq!(primeira.camadas, 4);
        assert_eq!(
            trava_estado(&ai.fichas).get(&caminho).expect("uma entrada guardada").assinatura,
            assinada_antes,
            "a entrada entrou assinada por outro retrato do arquivo"
        );

        // Outro arquivo no mesmo caminho: outras camadas e outro comprimento.
        escreve_gguf(&caminho, "granite", 9, "v2-com-uma-marca-bem-maior");
        let assinatura_nova = catalog::Assinatura::de_arquivo(&caminho);
        assert_ne!(
            assinatura_nova, assinada_antes,
            "o fixture mudou de tamanho e a assinatura continuou igual: o teste não vale"
        );
        let segunda = ai.ficha_do_caminho(&caminho).expect("o peso reescrito fichou");
        assert_eq!(
            segunda.camadas, 9,
            "veio a ficha velha, guardada sob uma assinatura que já não é a do arquivo"
        );
        let cache = trava_estado(&ai.fichas);
        assert_eq!(cache.len(), 1, "a entrada antiga ficou ao lado da nova: o teto contaria RAM que não existe");
        assert_eq!(cache[&caminho].assinatura, assinatura_nova);
        drop(cache);

        // O arquivo some: `Ausente` responde antes do cache e a devolução é
        // `None`, não a ficha de um peso que não está mais lá. A entrada velha
        // continua no mapa até o cinto (`descartar_ficha`) ou o teto a cortar —
        // é o preço de a assinatura não poder ser conferida contra um arquivo que
        // não existe, e o teto é o que limita o lixo que um caminho apagado deixa.
        std::fs::remove_file(&caminho).expect("peso de teste apagado");
        assert_eq!(catalog::Assinatura::de_arquivo(&caminho), catalog::Assinatura::Ausente);
        assert!(
            ai.ficha_do_caminho(&caminho).is_none(),
            "peso apagado devolveu ficha: o roteador decidiria sobre um arquivo ausente"
        );

        // E o peso que volta por cima — o `.part` que renomeia, a cópia de fora —
        // é relido, não ressuscitado da entrada que ficou parada no mapa.
        escreve_gguf(&caminho, "gemma", 6, "v3");
        let terceira = ai.ficha_do_caminho(&caminho).expect("o peso que voltou fichou");
        assert_eq!(terceira.camadas, 6);
        assert_eq!(terceira.arquitetura, "gemma", "voltou a ficha do arquivo antigo");
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[tokio::test]
    async fn a_espera_do_slot_livre_acorda_com_o_fim_do_turno() {
        let ai = runtime_de_teste("espera-livre");
        tokio::time::timeout(Duration::from_millis(100), ai.wait_free())
            .await
            .expect("o slot livre não deixou a fila esperando");

        let ativo = ai.reservar_dono().expect("o turno ativo não começou");
        let mut espera = Box::pin(ai.wait_free());
        assert!(
            futures_util::poll!(espera.as_mut()).is_pending(),
            "a espera acordou com o turno alheio em curso"
        );
        drop(ativo);
        assert!(
            futures_util::poll!(espera.as_mut()).is_ready(),
            "o fim do turno não acordou a espera já habilitada"
        );
    }

    /// O carro-chefe: tocada depois, sobrevive. Medida pelo caminho de verdade —
    /// quem repõe o carimbo é o acerto dentro de `ficha_do_caminho`, não o teste
    /// escrevendo carimbo à mão; só o corte é que usa a função extraída, pelo
    /// motivo explicado na doc de `poda`.
    #[test]
    fn a_ficha_tocada_depois_e_a_que_sobrevive_a_poda() {
        let raiz = raiz_de_teste("lru");
        let ai = runtime_em(&raiz);
        let pesos: Vec<PathBuf> = ["a", "b", "c"]
            .iter()
            .map(|nome| {
                let caminho = raiz.join(format!("peso-{nome}.gguf"));
                escreve_gguf(&caminho, "granite", 4, nome);
                caminho
            })
            .collect();
        for caminho in &pesos {
            ai.ficha_do_caminho(caminho).expect("os três pesos ficharam");
        }
        {
            let cache = trava_estado(&ai.fichas);
            assert!(
                cache[&pesos[0]].carimbo < cache[&pesos[1]].carimbo
                    && cache[&pesos[1]].carimbo < cache[&pesos[2]].carimbo,
                "a ordem de chegada não virou ordem de carimbo"
            );
            let da_mais_velha = cache[&pesos[0]].carimbo;

            // O toque: a mesma leitura, agora servida pelo cache.
            drop(cache);
            ai.ficha_do_caminho(&pesos[0]).expect("a ficha tocada voltou");
            let mut cache = trava_estado(&ai.fichas);
            assert!(
                cache[&pesos[0]].carimbo > cache[&pesos[2]].carimbo,
                "o acerto não repôs a idade da entrada: ela continuaria a mais velha"
            );
            assert!(cache[&pesos[0]].carimbo > da_mais_velha);

            // Cortando para duas, quem sai é a B — a mais velha em uso — e nunca
            // a A, que é a que o roteador acabou de consultar.
            poda(&mut cache, 2);
            assert_eq!(cache.len(), 2);
            assert!(cache.contains_key(&pesos[0]), "a entrada tocada agora caiu na poda");
            assert!(cache.contains_key(&pesos[2]));
            assert!(!cache.contains_key(&pesos[1]), "a poda levou a mais nova em uso, não a mais velha");
        }
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// O cinto no ponto de escrita, provado no único ponto em que ele pode
    /// falhar: `descartar_ficha` recebe uma `ModelSpec` e recalcula o caminho, em
    /// vez de receber o caminho que `ficha_do_caminho` usou como chave. Se as
    /// duas contas divergirem, a chamada existe, roda, e não solta ficha nenhuma
    /// — e nenhuma asserção de leitura descobre isso sozinha.
    #[test]
    fn o_cinto_do_ponto_de_escrita_esquece_a_ficha_do_peso_lido_pelo_roteador() {
        let raiz = raiz_de_teste("cinto");
        let ai = runtime_em(&raiz);
        let conversa = catalog::find("granite-4.2-3b-Q4_K_M").expect("modelo do catálogo");
        let codificador = catalog::find("qwen3-embedding-0.6b-q8_0").expect("codificador do catálogo");
        for spec in [conversa, codificador] {
            let caminho = catalog::model_dir(&raiz, spec).join(spec.weights_file);
            std::fs::create_dir_all(caminho.parent().expect("pasta do peso")).expect("pasta criada");
            escreve_gguf(&caminho, "granite", 4, "instalado");
        }

        // A leitura vai pelo caminho público — `candidatos` é o que o roteador
        // chama, e é ele que escreve a chave que o cinto tem de alcançar.
        let lidos = ai.candidatos(&[conversa, codificador]);
        assert!(lidos.iter().all(|c| c.ficha.is_some()), "os dois pesos do catálogo não ficharam");
        let cache = trava_estado(&ai.fichas);
        assert_eq!(cache.len(), 2, "o cache não tem uma entrada por arquivo");
        assert!(
            cache.contains_key(&catalog::model_dir(&raiz, conversa).join(conversa.weights_file)),
            "a ficha foi guardada sob outro caminho: descartar_ficha nunca a alcançaria"
        );
        drop(cache);

        ai.descartar_ficha(conversa);
        let cache = trava_estado(&ai.fichas);
        assert_eq!(cache.len(), 1, "o cinto não soltou a ficha do peso escrito");
        assert!(!cache.contains_key(&catalog::model_dir(&raiz, conversa).join(conversa.weights_file)));
        drop(cache);

        // Solta e relê: o peso continua em disco, então o esquecimento foi de
        // memória, não de arquivo — a decisão seguinte do roteador volta a ter
        // ficha.
        assert!(ai.candidatos(&[conversa])[0].ficha.is_some());
        assert_eq!(trava_estado(&ai.fichas).len(), 2);
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// Que o acerto não reabre o arquivo, provado sem motor falso e sem contador
    /// em `fichar`: entre as duas leituras o próprio arquivo é negado para
    /// leitura. `share_mode(0)` nega a abertura e não nega o `stat`, que é o par
    /// de condições que a função exige — assinatura ainda conferível, `fichar`
    /// impossível. As duas asserções do meio são o cinto desta prova: se a
    /// premissa não valer nesta máquina, o teste falha dizendo isso, em vez de
    /// passar por um motivo errado.
    ///
    /// Windows porque é onde `share_mode` existe, e é onde o aplicativo roda a
    /// decisão de alojamento; `fichar` abre com `std::fs::File::open`
    /// (`cabecalho::ler`), que é exatamente o que a negação fecha.
    #[cfg(windows)]
    #[test]
    fn o_acerto_na_cache_nao_reabre_o_peso() {
        use std::os::windows::fs::OpenOptionsExt;
        let raiz = raiz_de_teste("acerto");
        let ai = runtime_em(&raiz);
        let caminho = raiz.join("peso.gguf");
        escreve_gguf(&caminho, "granite", 4, "unica");

        let primeira = ai.ficha_do_caminho(&caminho).expect("a primeira leitura fichou");
        let assinatura = catalog::Assinatura::de_arquivo(&caminho);
        let carimbo_da_primeira =
            trava_estado(&ai.fichas).get(&caminho).expect("a ficha ficou no cache").carimbo;

        let negado = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&caminho)
            .expect("negar o próprio arquivo de teste");
        assert_eq!(
            catalog::Assinatura::de_arquivo(&caminho),
            assinatura,
            "premissa caída: negar a leitura também negou o stat, e a função devolveria None por outro motivo"
        );
        assert!(
            crate::ai::alojamento::fichar(&caminho).is_err(),
            "premissa caída: fichar abriu um peso negado, então o teste abaixo não prova nada"
        );

        let segunda = ai.ficha_do_caminho(&caminho)
            .expect("com o disco negado a ficha só podia vir do cache");
        assert_eq!(segunda.camadas, primeira.camadas);
        assert_eq!(segunda.arquivo, primeira.arquivo);
        let cache = trava_estado(&ai.fichas);
        assert!(
            cache[&caminho].carimbo > carimbo_da_primeira,
            "a segunda leitura não passou pelo ramo do acerto"
        );
        assert_eq!(cache[&caminho].assinatura, assinatura);
        drop(cache);

        drop(negado);
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// Numa casa que nunca carregou um modelo não há o que descansar, e o descanso não
    /// pode fingir que há: folga de um instante, carimbo velho de uma vida passada, e a
    /// resposta é «nada a soltar» nos dois casos. A ponta que importa é a segunda — sem
    /// a olhada em `loaded`, um carimbo velho faria o ticker trabalhar sobre nada e
    /// ainda gravar nos caches que não havia nada para gravar.
    #[test]
    fn a_casa_sem_motor_nao_tem_o_que_descansar() {
        let ai = runtime_de_teste("descanso-fria");
        assert!(
            !ai.descansar_se_ocioso(Duration::ZERO),
            "nunca carregado é nada a soltar, mesmo com folga de um instante"
        );
        ai.usado_em
            .store(crate::agenda::agora_ms() - 20 * 60 * 1000, Ordering::Relaxed);
        assert!(
            !ai.descansar_se_ocioso(FOLGA_MOTOR),
            "carimbo velho sem pesos atrás da trava continua sendo nada"
        );
        assert!(ai.loaded_id().is_none(), "o descanso não pode descrever um motor");
        assert!(
            ai.janela().is_none(),
            "a janela lida pelo `ai_status` não pode nascer de um descanso sobre nada"
        );
    }

    /// O descanso passa a vez, não espera a geração. É a propriedade que permite
    /// chamá-lo do relógio de 30 s: um ticker parado no lock do motor atrasaria as
    /// aprovações e a agenda pela mesma porta que um turno está usando — e aqui o
    /// prejuízo seria maior que o do codificador, porque uma carga de gigabytes não é
    /// uma resposta de 1,9 s.
    #[test]
    fn o_descanso_do_motor_nao_espera_a_geracao() {
        let ai = runtime_de_teste("descanso-ocupado");
        ai.usado_em
            .store(crate::agenda::agora_ms() - 20 * 60 * 1000, Ordering::Relaxed);
        // O guard preso é a geração em curso: o turno segura `loaded` do primeiro
        // token ao último, por design (CONC2).
        let guard = ai.loaded.lock().expect("motor envenenado");
        let (tx, rx) = mpsc::channel();
        let outro = Arc::clone(&ai);
        std::thread::spawn(move || {
            let _ = tx.send(outro.descansar_se_ocioso(FOLGA_MOTOR));
        });
        let resposta = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("o descanso esperou o motor: o ticker de 30 s prenderia o turno inteiro");
        assert!(
            !resposta,
            "o descanso soltou pesos que alguém segurava — a geração perderia o motor no meio"
        );
        drop(guard);
    }

    /// Um turno em voo empurra o relógio do descanso. É a diferença entre contar a
    /// folga do começo e do fim do uso: com um modelo de 9B, cortar o descanso no meio
    /// de uma conversa longa e cobrar a recarga no instante em que a pessoa recebe a
    /// resposta seria o aplicativo punindo quem o usou.
    #[test]
    fn o_turno_em_curso_empurra_o_relogio_do_descanso() {
        let ai = runtime_de_teste("descanso-em-curso");
        ai.usado_em
            .store(crate::agenda::agora_ms() - 20 * 60 * 1000, Ordering::Relaxed);
        let reserva = ai.reservar().expect("a casa livre aceita a reserva");
        assert!(
            !ai.descansar_se_ocioso(FOLGA_MOTOR),
            "com turno em curso o descanso tem de passar a vez"
        );
        let tocado_agora = crate::agenda::agora_ms() - ai.usado_em.load(Ordering::Relaxed);
        assert!(
            tocado_agora < 60_000,
            "o turno em curso não empurrou o relógio: a folga contaria do começo do uso \
             e um turno longo seria cortado no meio ({tocado_agora} ms desde o toque)"
        );
        assert!(
            !ai.descansar_se_ocioso(FOLGA_MOTOR),
            "empurrado o relógio, o toque seguinte também tem de recusar"
        );
        drop(reserva);
        assert!(
            !ai.descansar_se_ocioso(FOLGA_MOTOR),
            "sem motor na mão a folga recém-empurrada ainda é cedo"
        );
    }

    /// A tecla não adianta trabalho que a placa já fez. É o que permite chamar
    /// `motor_aquecer` na primeira tecla de todo rascunho sem transformar digitar em fila
    /// de carga: com os pesos do modelo pedido de pé, a resposta é «não», e o direito tem
    /// de voltar intacto para a tecla que um dia tiver.
    #[test]
    fn os_pesos_vivos_nao_tem_o_que_adiantar() {
        let ai = runtime_de_teste("aquecer-vivo");
        assert!(
            ai.tomar_aquecimento("ornith-9b"),
            "casa sem pesos tem o que adiantar"
        );
        ai.devolver_aquecimento();

        *trava_estado(&ai.loaded_id) = Some("ornith-9b".to_string());
        assert!(
            !ai.tomar_aquecimento("ornith-9b"),
            "os pesos pedidos já estão de pé: a tecla tomou uma segunda carga por cima"
        );
        assert!(
            ai.tomar_aquecimento("ornith-35b"),
            "modelo diferente na placa é troca que o turno vai pagar igual, e adiantá-la é o trabalho da tecla"
        );
        assert!(
            !ai.tomar_aquecimento("outro-7b"),
            "quem aquece agora não é interrompido por outra tecla"
        );
        ai.devolver_aquecimento();
        assert!(
            ai.tomar_aquecimento("ornith-35b"),
            "a recusa de cima deixou o direito tomado na mão de ninguém"
        );
        ai.devolver_aquecimento();
    }

    /// Um adiantamento por vez, e por modelo: a placa é uma, e duas cargas em fila não
    /// são duas respostas mais rápidas — a segunda troca os pesos que a primeira acabou
    /// de pôr. O direito devolvido autoriza nova tentativa, porque uma carga que falhou
    /// não pode fechar a porta para sempre.
    #[test]
    fn um_adiantamento_por_vez() {
        let ai = runtime_de_teste("aquecer-fila");
        assert!(ai.tomar_aquecimento("ornith-9b"), "a primeira tecla leva o direito");
        assert!(
            !ai.tomar_aquecimento("ornith-9b"),
            "dois direitos tomados são duas cargas pelo mesmo modelo"
        );
        assert!(
            !ai.tomar_aquecimento("outro-9b"),
            "o direito é da placa, não do id: noutro modelo também não há segunda carga"
        );
        ai.devolver_aquecimento();
        assert!(
            ai.tomar_aquecimento("ornith-9b"),
            "findo o trabalho, a próxima tecla pode tentar de novo"
        );
        ai.devolver_aquecimento();
    }

    /// Turno em curso é a placa trabalhando. A tecla passa a vez em vez de pôr uma carga
    /// atrás da geração — que é exatamente o prejuízo que ela veio evitar, porque a
    /// pessoa digita a resposta seguinte enquanto o modelo ainda escreve a anterior.
    #[test]
    fn o_turno_em_curso_nao_empresta_a_placa_para_adiantar() {
        let ai = runtime_de_teste("aquecer-turno");
        let reserva = ai.reservar().expect("a casa livre aceita a reserva");
        assert!(
            !ai.tomar_aquecimento("ornith-9b"),
            "com turno em curso a tecla tomou o direito de carregar por cima da geração"
        );
        drop(reserva);
        assert!(
            ai.tomar_aquecimento("ornith-9b"),
            "findo o turno, a tecla seguinte vale de novo"
        );
        ai.devolver_aquecimento();
    }


}