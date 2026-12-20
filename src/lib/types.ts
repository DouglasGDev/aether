export type ConnectorKind = "builtin" | "mcp";

export type ConnectorCategory =
  | "system"
  | "files"
  | "web"
  | "development"
  | "data"
  | "productivity";

export type McpAuth = "none" | "token" | "key" | "oauth" | "oauth-client";

export type DesktopOs = "windows" | "macos" | "linux";

export type McpEntry =
  | {
      transport: "stdio";
      command: string;
      args: string[];
      env: Record<string, string>;
    }
  | { transport: "http"; url: string; headers: Record<string, string> };

export interface ConnectorField {
  key: string;
  label: string;
  secret: boolean;
  required: boolean;
  placeholder?: string | null;
}

export interface Connector {
  id: string;
  name: string;
  description: string;
  kind: ConnectorKind;
  category: ConnectorCategory;
  docsUrl: string;
  routes: string[];
  auth: McpAuth;
  entry?: McpEntry | null;
  local: Partial<Record<DesktopOs, McpEntry>>;
  fields: ConnectorField[];
  env: string[];
  toolAllowlist?: string[] | null;
  toolsOff?: string[];
}

export type ToolEffect = "read-only" | "mutating" | "destructive" | "rede";

export interface ToolInfo {
  qualifiedName: string;
  connectorId: string;
  name: string;
  /// Nome legível no idioma atual, só das ferramentas do computador.
  titulo?: string;
  description: string;
  effect: ToolEffect;
  inputSchema: unknown;
}

export interface GrantedFolder {
  caminho: string;
  nome: string;
}

/** Uma ferramenta visível no grafo: a porta de um nó. */
export interface Porta {
  nome: string;
  /// O nome qualificado que o núcleo cobra em cada chamada
  /// (`conector__ferramenta`). É a identidade do fio e a chave com que o evento
  /// de turno avisa qual sinapse disparou.
  chave: string;
  titulo: string;
  descricao: string;
  efeito: ToolEffect;
  ligada: boolean;
}

/** Um conector no grafo, com tudo o que ele anunciou ao núcleo. */
export interface NoLigacao {
  id: string;
  nome: string;
  descricao: string;
  conectado: boolean;
  portas: Porta[];
}

export interface Posicao {
  id: string;
  x: number;
  y: number;
}

/** O desenho que a tela manda para o núcleo compilar na política real. */
export interface Plano {
  conectores: { id: string; ferramentas: string[] }[];
  pastas: string[];
}

export interface EstadoLigacoes {
  nos: NoLigacao[];
  pastas: GrantedFolder[];
  posicoes: Posicao[];
}

/** Uma linha do catálogo de servidores locais, com o estado real que o
 * aplicativo mede em disco e no gerente de conexões. */
export interface ServidorCatalogo {
  id: string;
  nome: string;
  descricao: string;
  categoria: ConnectorCategory;
  pacote: string;
  versao: string;
  instalada: string | null;
  requerPastas: boolean;
  rotas: string[];
  docsUrl: string;
  instalando: boolean;
  cadastrado: boolean;
  conectado: boolean;
  ferramentas: number;
}

/** O servidor MCP que o próprio aplicativo publica, lido do `Publicador`. */
/** O estado lido da tela: se a porta da placa está de pé, onde, qual modelo ela
 * serve agora e quantas recusas de estado ela devolveu. O token não atravessa para
 * cá — ele se copia, na conta do `mcpServidorToken`. */
/** O estado da rota opencode: o que a descoberta achou nos caminhos que ela
 * olha. `quebra` diz por que um executável encontrado não serve — a frase sai do
 * idioma na tela, o código é o que o teste compara. */
export type GarantiaOpencode =
  | { fase: "procurando" }
  | { fase: "instalando"; linha: string }
  | { fase: "pronto"; versao: string; caminho: string; instalou: boolean }
  | { fase: "falhou"; erro: string };

export interface DescobertaOpencode {
  situacao: "ausente" | "quebrado" | "pronto";
  caminho: string | null;
  versao: string | null;
  quebra: "nao-roda" | "pos-instalacao" | "sem-versao" | null;
  raiz: string;
}

/** O servidor filho de pé: onde ele escuta, qual dos dois braços responde pelos
 * pedidos dele e qual provedor ele viu na config que o Aether injetou. A senha do
 * filho não atravessa para cá. */
export interface ServindoOpencode {
  url: string;
  porta: number;
  braco: Braco;
  provedor: string;
  modelo: string;
}

/** De onde vem a resposta quando o turno escolhe o opencode. Os dois braços existem
 * na tela e nenhum cai no outro por conta própria. */
export type Braco = "placa" | "gratis";

/** As escolhas que a rota guarda em `opencode.json`: o braço, o modelo grátis que a
 * sonda provou e o executável apontado pela pessoa. */
export interface PreferenciasOpencode {
  braco: Braco;
  modelo: string;
  binario: string;
}

/** A conta de `opencode models --verbose`. `escolha` é nula quando o censo não acha
 * gratuito com que falar — e não um nome inventado. */
export interface CensoOpencode {
  vistos: number;
  gratis: number;
  uteis: number;
  escolha: string | null;
}

/** O que um candidato respondeu à sonda. */
export interface TentativaOpencode {
  id: string;
  ok: boolean;
  motivo: string | null;
}

/** O veredito de sondar: qual ficou e o que foi tentado até lá. */
export interface ProvaOpencode {
  modelo: string | null;
  tentativas: TentativaOpencode[];
}

/** A cadeia automática dita de uma vez: o binário, o filho, o censo e a sonda.
 * `faltaInstalar` é o único passo que ainda é da pessoa. As duas causas vêm ao lado da
 * medida ausente para a tela dizer por que o chip não está ali, em vez de sumir com ele. */
export interface CadeiaOpencode {
  descoberta: DescobertaOpencode;
  servindo: ServindoOpencode | null;
  censo: CensoOpencode | null;
  prova: ProvaOpencode | null;
  censoErro: string | null;
  provaErro: string | null;
  faltaInstalar: boolean;
}

export interface EstadoPonte {
  ativa: boolean;
  url: string;
  porta: number;
  modelo: string | null;
  recusas: number;
}

/** De que lado vem a mensagem de um canal. Hoje há uma só — a porta genérica, que
 * serve qualquer plataforma que saiba mandar um POST. As plataformas oficiais
 * entrariam como tipos novos, e nenhuma muda o que o cartão diz. */
export type TipoCanal = "http";

/** Um canal ligado na forma da lista: conta as sessões, não as traz. É índice — não
 * tem campo para o corpo de uma sessão —, e é por isso que a tela pode reler isto a
 * cada turno sem carregar o que mora dentro. */
export interface CanalCartao {
  id: string;
  nome: string;
  tipo: string;
  instrucoes: string;
  agente: string | null;
  ativo: boolean;
  criada: number;
  atualizada: number;
  sessoes: number;
}

/** Uma sessão definida pela pessoa: a chave que vem do lado de fora, a conversa onde
 * o trabalho acontece e as instruções que ela passou para esta sessão do canal.
 * Trocar de sessão é trocar de conversa. */
export interface SessaoCanal {
  id: string;
  chave: string;
  conversa: string;
  instrucoes: string;
  criada: number;
  atualizada: number;
}

/** Onde a porta de fora está de pé, para onde ela escuta e quantas recusas de estado
 * ela devolveu. O segredo não entra aqui — ele se copia, não se lê no painel. */
export interface EstadoCanais {
  ativa: boolean;
  url: string;
  porta: number;
  recusas: number;
}

/** O webhook de um canal: para onde a plataforma de fora manda e com que segredo. Os
 * dois saem juntos porque um sem o outro não serve para nada, e o segredo só existe
 * enquanto a porta está de pé. */
export interface WebhookCanal {
  canal: string;
  url: string;
  sigilo: string;
}

/** Uma linha do seletor «quem responde»: o id que o cadastro grava e se o turno
 * sabe servir daquela fonte hoje. */
export interface FonteView {
  id: string;
  nome: string;
  responde: boolean;
}

/** A forma do pedido que um serviço cadastrado entende. */
export type FormatoFonte = "auto" | "chat" | "anthropic" | "completions";

/** Um serviço cadastrado como a tela o vê: sem a chave, só se existe uma. */
export interface ProvedorView {
  id: string;
  nome: string;
  base: string;
  modelo: string;
  contexto: number;
  janela: number;
  reserva: number;
  template: string;
  formato: FormatoFonte;
  temChave: boolean;
}

/** O que a tela manda para cadastrar ou editar um serviço. */
export interface FonteCadastro {
  id: string;
  nome: string;
  base: string;
  modelo: string;
  contexto: number;
  formato: FormatoFonte;
  chave: string | null;
  escolher: boolean;
}

/** O painel que `fonte_painel` devolve. Nenhum campo leva chave de serviço. */
export interface PainelFontes {
  itens: ProvedorView[];
  ativo: string;
  fontes: FonteView[];
  ilegiveis: number;
}

/** O que um `manifesto.json` de plugin declara. */
export interface PluginManifesto {
  id: string;
  nome: string;
  comando: string;
  argumentos: string[];
  contexto: number;
  prazo: number;
}

/** Um manifesto lido do disco, e onde ele mora. */
export interface PluginVisto {
  manifesto: PluginManifesto;
  caminho: string;
}

/** Uma pasta de plugin que não virou escolha, com o motivo dito. */
export interface PluginQuebrado {
  caminho: string;
  motivo: string;
}

/** O que `plugin_listar` devolve: os válidos e os quebrados. */
export interface PluginColecao {
  plugins: PluginVisto[];
  quebrados: PluginQuebrado[];
}

export interface ServidorMcpEstado {
  ativa: boolean;
  url: string;
  porta: number;
  ferramentas: number;
}

export type ServerEvent =
  | { type: "iniciou"; id: string; instalando: boolean }
  | { type: "linha"; id: string; texto: string }
  | { type: "concluiu"; id: string; versao: string }
  | { type: "removeu"; id: string }
  | { type: "falhou"; id: string; erro: string }
  | { type: "cancelou"; id: string };

export interface ApprovalRequest {
  id: string;
  connectorId: string;
  tool: string;
  arguments: unknown;
}

export interface PendingApproval {
  id: string;
  connectorId: string;
  tool: string;
  effect: ToolEffect;
  compound: boolean;
  ageSeconds: number;
  /// O que a ferramenta vai receber, em uma linha e sem credencial. Vem do
  /// snapshot, então é o que a tela lê quando o evento não passou por aqui.
  resumo: string;
}

export type AgentMode =
  | "plan"
  | "default"
  | "auto-accept"
  | "auto"
  | "full-access";

export type ContentBlock =
  | { type: "text"; text: string }
  | { type: "image"; data: string; mimeType: string }
  | { type: "audio"; data: string; mimeType: string }
  | { type: "resource"; resource: unknown }
  | { type: "resource_link"; uri: string; name?: string };

export interface CallToolResult {
  resultType?: string;
  content: ContentBlock[];
  structuredContent?: unknown;
  isError?: boolean;
}

export type McpEvent =
  | { type: "toolsDiscovered"; connectorId: string; tools: ToolInfo[] }
  | { type: "approvalRequested"; request: ApprovalRequest }
  | { type: "approvalSettled"; id: string; approved: boolean }
  | { type: "disconnected"; connectorId: string };

export type Tier = "leve" | "pesado";
export type GeneroModelo = "conversa" | "embeddings" | "visao";

export type Complexity = "trivial" | "media" | "alta" | "critica";

export type StopReason =
  | "eos"
  | "stopSequence"
  | "maxTokens"
  | "cancelled"
  | "contextFull";

export interface ModelStatus {
  id: string;
  display: string;
  series: string;
  tier: Tier;
  parametersB: number;
  license: string;
  quant: string;
  routable: boolean;
  contextLimit: number;
  weightsBytes: number;
  totalBytes: number;
  downloadedBytes: number;
  partialBytes: number;
  complete: boolean;
  missingSupport: string[];
  dir: string;
  genero: GeneroModelo;
}

/// Onde os bytes do modelo ficam, calculado com o cabeçalho do GGUF e a VRAM
/// livre medida antes da carga. Os nomes vêm do serde do núcleo, que pineia as
/// três formas em `alojamento.rs`.
export type Alojamento =
  | { tipo: "inteira"; pesos: number; kv: number; estado: number; livre: number }
  | {
      tipo: "dividida";
      camadas: number;
      total: number;
      naPlaca: number;
      emRam: number;
      estado: number;
      livre: number;
    }
  | { tipo: "soSistema"; pesos: number; kv: number; estado: number };

export interface Alojado {
  previsto: Alojamento;
  /// Bytes de VRAM que sumiram do livre entre antes e depois da carga. `null` é
  /// a carga que não pousou em placa nenhuma — o degrau de CPU, ou a sonda de
  /// depois que não respondeu — e nunca um zero lido.
  cedido: number | null;
}

/// O despacho de um carregamento: o `n_gpu_layers` entregue à biblioteca, a
/// conta que o produziu e, quando a conta não pôde ser feita, o motivo dela.
/// Espelho do `Despacho` do núcleo — as duas pontas do mesmo número, o do
/// modelo de conversa (`acelerador`) e o do codificador (`despacho`), nunca com
/// vocabulários diferentes.
export interface Despacho {
  camadasGpu: number;
  previsto: Alojamento | null;
  motivo: string | null;
}

export interface Acelerador {
  /** "gpu" ou "cpu" — o que foi usado, não o que foi pedido. */
  tipo: "gpu" | "cpu";
  /** Nome que a placa se deu no registro Vulkan; vazio na CPU. */
  dispositivo: string;
  /** Por que a placa não serviu, quando ela não serviu. */
  motivo: string | null;
  /**
   * Onde os bytes ficaram: na placa que serviu ou, no degrau sem placa, o
   * `soSistema` com os bytes que pousaram na RAM. `null` é a carga sem ficha —
   * sem cabeçalho GGUF lido não há conta de alojamento a mostrar.
   */
  alojado: Alojado | null;
  /**
   * A maior janela de potência de dois em que a carga inteira cabe na memória onde
   * ela de fato pousa: VRAM livre medida na placa, RAM livre medida no degrau sem
   * placa — o mesmo número, duas moedas, e `modelos`/`geracao` dizem qual. `null`
   * é a memória que não segura nem os pesos, ou a sonda que não respondeu; nunca
   * um zero.
   */
  janelaInteira: number | null;
}

/// As escalas que o dono da máquina escolheu em `geracao.json`. Cada uma delas
/// é lida pelo núcleo no momento em que o turno é montado.
export interface AjustesGeracao {
  /// Id do modelo fixado; vazio é o roteador quem decide.
  modelo: string;
  /// 0 é ganoso: sem sorteio.
  temperatura: number;
  /// 0 desliga o corte por top-k.
  topK: number;
  /// 1 desliga o top-p.
  topP: number;
  /// 1 desliga a penalidade de repetição.
  penalidade: number;
  janelaRepeticao: number;
  maxTokens: number;
  /// 0 sorteia a semente a cada turno.
  semente: number;
  contexto: number;
  pensamento: boolean;
  rodadas: number;
}

/// Um pacote do runtime nativo — as DLLs de que o motor e a voz dependem — nas
/// pastas que o carregador procura. `completo` exige UMA pasta com o conjunto
/// inteiro: a ggml.dll abre os próprios backends da pasta de onde foi carregada.
export interface RuntimePacote {
  id: string;
  nome: string;
  completo: boolean;
  /// A pasta que atendeu ao conjunto, ou `null` quando nenhuma atendeu.
  pasta: string | null;
  faltando: string[];
  arquivos: string[];
  /// Tamanho exato do pacote oficial, conferido no fim do download.
  bytesPacote: number;
}

/// Um arquivo conferido contra o SHA256SUMS.txt versionado. Presença não é
/// integridade: `bateu` só é verdadeiro quando o hash medido é o esperado.
export interface RuntimeConferido {
  nome: string;
  presente: boolean;
  bateu: boolean;
  medido: string;
  esperado: string;
}

export interface RuntimeVeredito {
  id: string;
  conferido: boolean;
  arquivos: RuntimeConferido[];
}

export type RuntimeEvento =
  | { type: "iniciou"; id: string; totalBytes: number }
  | {
      type: "progresso";
      id: string;
      doneBytes: number;
      totalBytes: number;
      bytesPorSegundo: number;
    }
  | { type: "extraindo"; id: string }
  | { type: "conferindo"; id: string }
  | { type: "concluiu"; id: string }
  | { type: "falhou"; id: string; erro: string }
  | { type: "cancelou"; id: string };

/// O veredito de um caso da bancada. `naoRodado` não é meio aprovado: é o caso
/// que não tinha como rodar nesta máquina.
export type BancadaEstado = "aprovado" | "reprovado" | "naoRodado";

export interface BancadaMedida {
  /// Chave de i18n: o motor devolve o valor, a tela traduz o rótulo.
  rotulo: string;
  valor: string;
}

export interface BancadaResultado {
  id: string;
  estado: BancadaEstado;
  medidas: BancadaMedida[];
  detalhe: string | null;
  ms: number;
}

export type BancadaEvento =
  | { type: "iniciou"; total: number; modelo: string | null }
  | { type: "caso"; id: string }
  | ({ type: "resultado" } & BancadaResultado);

/// A rodada como a tela a guarda: o veredito de cada caso e o que está em
/// curso. Mora no aplicativo, não na folha — fechar a bancada não apaga o que
/// ela mediu, e o núcleo continua mandando resultado para quem não está olhando.
export interface BancadaRodada {
  resultados: Record<string, BancadaResultado>;
  andando: boolean;
  atual: string | null;
  modelo: string | null;
}

export interface AiStatus {
  models: ModelStatus[];
  visionModel: ModelStatus;
  loaded: string | null;
  acelerador: Acelerador | null;
  ajustes: AjustesGeracao;
  /// A janela que o backend aceitou para o modelo em memória; `null` sem modelo.
  janela: number | null;
  busy: boolean;
  turns: number;
  downloading: string[];
  runtime: RuntimePacote[];
  /// Quem responde o turno: `local`, `opencode` ou o id do cadastrado escolhido.
  fonte: string;
}

export interface ModelLibrarySettings {
  activeRoot: string;
  nextRoot: string;
  restartRequired: boolean;
}

export type ModelEvent =
  | { type: "started"; id: string; totalBytes: number }
  | { type: "support"; id: string; file: string }
  | {
      type: "progress";
      id: string;
      doneBytes: number;
      totalBytes: number;
      bytesPerSecond: number;
    }
  | { type: "done"; id: string }
  | { type: "failed"; id: string; error: string }
  | { type: "cancelled"; id: string };

export interface Choice {
  modelId: string;
  display: string;
  complexity: Complexity;
  reason: string;
  signals: string[];
}

export interface ToolCall {
  name: string;
  arguments: unknown;
}

/// O Rust serializa ChatMessage sem rename_all: tool_calls fica em snake_case.
export interface ChatMessage {
  role: string;
  content: string;
  tool_calls?: ToolCall[];
}

/// A ficha de uma conversa salva: o que a lista mostra. O histórico fica no
/// arquivo dela e só entra na tela quando a conversa é aberta.
export interface FichaConversa {
  id: string;
  /// Vazio até o primeiro pedido — ou até a pessoa nomear.
  titulo: string;
  /// A pasta onde a conversa trabalha, que é o projeto que a IDE abre com ela na
  /// tela. `null` é conversa sem lugar.
  pasta: string | null;
  criada: number;
  atualizada: number;
  mensagens: number;
}

export interface EstadoConversas {
  ativa: string | null;
  conversas: FichaConversa[];
}

/// O que o turno mediu. Vem do motor, soma das rodadas.
export interface Medicao {
  promptTokens: number;
  /// Tokens do prompt que o KV cache já tinha: não passaram pela placa nesta
  /// rodada. Zero é um prefill inteiro.
  reusedTokens: number;
  generatedTokens: number;
  promptMs: number;
  decodeMs: number;
  /// Tokens por segundo na decodificação: o ritmo que a pessoa percebe.
  tokensPorSegundo: number;
  /// Tokens por segundo na leitura do prompt.
  prefillTokensPorSegundo: number;
  stop: StopReason;
  /// Mensagens que entraram no prompt como resumo em vez de como texto. Zero é
  /// a conversa inteira ao pé da letra.
  dobradas: number;
}

/// O resumo que um turno deixou para a conversa, e até onde ele cobre.
export interface Resumo {
  texto: string;
  ate: number;
}

export interface TurnOutcome {
  turnId: number;
  text: string;
  thinking: string;
  rounds: number;
  medicao: Medicao;
  resumo: Resumo | null;
}

/// O que uma dobra pedida com `/compactar` fez. Os números são os do evento
/// `resumo` — o mesmo que o turno emite quando a janela aperta — e `ordem` é
/// quantas dobras esta conversa já tem no registro da `.aether`.
export interface Compactacao {
  turnId: number;
  conversa: string;
  texto: string;
  lidas: number;
  descartadas: number;
  tokens: number;
  ordem: number;
}

interface ChatEventIdentity {
  turnId: number;
  conversationId: string;
}

export type ChatEvent = ChatEventIdentity & (
  | { type: "started" }
  | { type: "choice"; choice: Choice }
  | { type: "loading"; model: string }
  | { type: "thinking"; text: string }
  | { type: "delta"; text: string }
  | { type: "replace"; text: string }
  | {
      /// O modelo dobrou os turnos antigos no resumo para caber na janela. Não é
      /// rodapé: é o assistente dizendo que parou de ler aquilo ao pé da letra.
      /// `mensagens` é o que ele leu; `descartadas` é o que saiu do prompt sem
      /// ser lido nem condensado porque não coube na régua do resumo.
      type: "resumo";
      texto: string;
      mensagens: number;
      descartadas: number;
      tokens: number;
    }
  | { type: "toolCall"; name: string; arguments: unknown }
  | {
      /// O turno atolou e o mesmo problema foi perguntado a outra fonte. `quem` é
      /// o rótulo de quem respondeu (vazio quando ninguém respondeu), `motivo` é o
      /// que fez a escalada, `texto` é o parecer que entrou no prompt, `erro` é a
      /// frase quando a reserva também não devolveu nada.
      type: "escalada";
      quem: string;
      motivo: string;
      texto: string;
      erro: string | null;
      ms: number;
    }
  | {
      type: "toolResult";
      name: string;
      ok: boolean;
      text: string;
      vista: Vista | null;
      /// Milissegundos de execução da ferramenta: o tempo do fio no grafo.
      ms: number;
    }
  | {
      /// O bloco de memória que entrou no prompt antes do primeiro token. Não
      /// é uma ferramenta que o modelo pediu: é o que a casa sabia.
      type: "memoria";
      /// O nome qualificado da sinapse que autorizou a injeção — a mesma
      /// identidade que o fio tem no desenho do grafo.
      ferramenta: string;
      consulta: string;
      achados: TrechoMemoria[];
      /// O modo que ordenou esta lista, em palavra de máquina.
      modo: ModoMemoria;
      /// Quantos trechos entraram na ordem que produziu a lista, quando o `k`
      /// cortou o resto.
      total: number;
      ms: number;
    }
  | { type: "done"; text: string; rounds: number; medicao: Medicao }
);

export interface VistaEntrada {
  nome: string;
  pasta: boolean;
  bytes: number;
  /// Milissegundos desde 1970; formatado na data e no idioma do usuário.
  modificado: number | null;
}

export interface VistaAchado {
  caminho: string;
  nome: string;
  linha: number;
  texto: string;
}

/// Um trecho que a memória devolveu, com a medida que o classificou. É o mesmo
/// dado que sai da ferramenta `buscar_memoria` e do bloco injetado no prompt.
export interface TrechoMemoria {
  /// Caminho completo, como está no índice.
  arquivo: string;
  nome: string;
  linha: number;
  texto: string;
  /// Cosseno medido entre o vetor da consulta e o do trecho, de 0 a 1. É a
  /// mesma medida em qualquer modo: o que o modo muda é a ordem, não o número.
  pontuacao: number;
  /// O que trouxe o trecho: o vetor, a palavra escrita ou os dois.
  origem: OrigemMemoria;
  /// De onde ele saiu: arquivo concedido ou conversa salva.
  fonte: FonteMemoria;
  /// Instante da última fala da conversa, em milissegundos. Ausente no arquivo:
  /// a data que importa ali é a do trecho, e o índice não a tem.
  quando?: number;
}

export interface VistaTroca {
  antes: string;
  depois: string;
  linha: number;
}

export interface VistaPar {
  rotulo: string;
  valor: string;
  /// Quando a linha é uma medida, o número cru chega junto para a interface
  /// formatar com o separador decimal do idioma escolhido.
  numero?: number;
  unidade?: string;
}

/// Um trecho do cartão de memória: mesmo conteúdo do `TrechoMemoria` do
/// índice, com o caminho no nome que o protocolo dos cartões usa.
export interface VistaMemoria {
  caminho: string;
  nome: string;
  linha: number;
  texto: string;
  pontuacao: number;
  /// O que trouxe o trecho: o vetor, a palavra escrita ou os dois.
  origem: OrigemMemoria;
  /// Arquivo concedido ou conversa salva: muda como o cartão cita a origem.
  fonte: FonteMemoria;
  /// Instante da última fala da conversa, em milissegundos.
  quando?: number;
}

/// O cartão que o computador desenha no lugar de um despejo técnico. Vem sempre
/// do resultado real da ferramenta; uma ferramenta de servidor não tem vista.
export type Vista =
  | {
      type: "arquivo";
      caminho: string;
      nome: string;
      linhas: number;
      bytes: number;
      previa: string;
      linguagem: string;
      inicio: number;
      truncado: boolean;
    }
  | {
      type: "lista";
      caminho: string;
      entradas: VistaEntrada[];
      total: number;
      truncado: boolean;
    }
  | {
      type: "busca";
      termo: string;
      caminho: string;
      achados: VistaAchado[];
      total: number;
      truncado: boolean;
    }
  | {
      type: "memoria";
      consulta: string;
      achados: VistaMemoria[];
      /// O modo que ordenou a lista, em palavra de máquina.
      modo: ModoMemoria;
      /// Quantos trechos entraram na ordem; é o que permite escrever "e mais N".
      total: number;
      truncado: boolean;
    }
  | {
      type: "escrita";
      caminho: string;
      nome: string;
      bytes: number;
      linhas: number;
      criado: boolean;
    }
  | { type: "edicao"; caminho: string; nome: string; trocas: VistaTroca[]; aplicadas: number }
  | {
      /** A nota escrita na base de conhecimento e o que o índice aprendeu dela. */
      type: "base";
      id: string;
      arquivo: string;
      titulo: string;
      bytes: number;
      caracteres: number;
      linhas: number;
      notas: number;
      fixada: boolean;
      nova: boolean;
      pecas: number;
      removidas: number;
      tokens: number;
      ms: number;
    }
  | { type: "pasta"; caminho: string; nome: string }
  | { type: "movido"; origem: string; destino: string; nome: string }
  | { type: "apagado"; caminho: string; nome: string; pasta: boolean }
  | {
      type: "comando";
      comando: string;
      pasta: string;
      codigo: number | null;
      saida: string;
      erro: string;
      duracaoMs: number;
      estourou: boolean;
      truncado: boolean;
    }
  | { type: "sistema"; linhas: VistaPar[] }
  | {
      /** O aviso que saiu para a central de notificações do sistema. `cortado` é
       * o que o teto de 500 caracteres deixou de fora. */
      type: "notificacao";
      titulo: string;
      corpo: string;
      cortado: number;
    }
  | {
      /** Um pedaço de um resultado que o laço guardou no depósito de `resultados`. */
      type: "resultado";
      id: string;
      total: number;
      desde: number;
      ate: number;
      sobrou: number;
      texto: string;
    }
  | { type: "bancoConexoes"; itens: ConexaoCartao[] }
  | { type: "bancoFontes"; conexao: string; itens: FonteCartao[] }
  | { type: "bancoEsquema"; conexao: string; fonte: string; colunas: ColunaCartao[] }
  | {
      type: "bancoConsulta";
      conexao: string;
      fonte: string;
      colunas: string[];
      linhas: unknown[][];
      total: number;
      truncado: boolean;
      duracaoMs: number;
    }
  | {
      type: "bancoLinhas";
      conexao: string;
      fonte?: string;
      operacao: string;
      linhas: number;
      duracaoMs: number;
    }
  | {
      /** A tela capturada e o que o reconhecedor óptico leu nela. `textoOcr` é
       * o que o modelo recebeu, já truncado; a imagem é o PNG em base64, para a
       * pessoa conferir com os próprios olhos o que foi lido. */
      type: "tela";
      largura: number;
      altura: number;
      imagem: string;
      textoOcr: string;
      linhasOcr: number;
      duracaoMs: number;
    }
  | { type: "agenda"; itens: TarefaCartao[]; ilegiveis: number }
  | { type: "agentes"; itens: AgenteCartao[] }
  /** O parecer de uma cabeça de fora pedida pelo laço: quem respondeu, o que disse e
   * quanto demorou. É variante própria porque um texto sem dono na folha não se
   * distinguiria de uma frase que o próprio modelo escreveu. */
  | { type: "parecer"; quem: string; texto: string; ms: number };

/** Uma tarefa da agenda como o núcleo a devolve. O prazo vai cru, em
 * milissegundos: é a tela que formata na data do idioma, e `acao` é palavra de
 * máquina pela mesma razão — um cartão que embute texto traduzido congelaria a
 * língua do arquivo para toda as telas. */
export interface TarefaCartao {
  id: string;
  titulo: string;
  quando: number;
  /** Minutos do passo; zero é uma vez só. */
  repetir: number;
  acao: "avisar" | "executar";
}

/** O painel que `agenda_listar` devolve: os cartões na ordem do prazo e o censo
 * do arquivo que não é tarefa. */
export interface PainelAgenda {
  itens: TarefaCartao[];
  ilegiveis: number;
}

/** Por que uma chamada parou onde parou. São as seis palavras que o gate escreve
 * na folha — as mesmas que a ferramenta lê de volta —, e a união fechada é o que
 * faz a compilação reclamar se o núcleo acrescentar um veredicto novo. */
export type VeredictoAcao =
  | "permitida"
  | "aprovada"
  | "negada-modo"
  | "negada-card"
  | "cancelada"
  | "caiu-card"
  | "duplicada";

/** Uma linha da folha de ações. `efeito`, `modo` e `veredicto` chegam como
 * palavra de máquina, e o tempo cru em milissegundos: o rótulo legível e a data
 * saem do idioma na tela, para que a mesma linha servida ao modelo e à janela não
 * congele em nenhuma das duas. Não há corpo de argumento aqui — `alvo` é o
 * esqueleto, com todo segredo redigido, e `bytes` é a medida do que passou. */
export interface AcaoCartao {
  seq: number;
  ts: number;
  conector: string;
  ferramenta: string;
  efeito: ToolEffect;
  modo: AgentMode;
  veredicto: VeredictoAcao;
  /** `null` é chamada manual, feita fora de um turno de conversa. */
  turno: number | null;
  duracaoMs: number;
  ok: boolean;
  alvo: string;
  /** As classes de segredo que havia nos argumentos — nunca o segredo. */
  segredos: string[];
  bytes: number;
}

/** O estado da corrente de hashes. `cortada` é o estado normal de um histórico
 * vivido: a poda levou o começo, e as linhas que há fecham entre si. */
export type EstadoCorrente = "vazia" | "integra" | "cortada" | "rompida";

/** A conferência da folha: quantas linhas há, quantas a poda retirou e, quando há
 * defeito, onde e de que espécie. `motivo` é "elo" quando a linha não nasce da
 * vizinha e "conteudo" quando ela não bate consigo mesma. */
export interface Conferencia {
  estado: EstadoCorrente;
  linhas: number;
  podadas: number;
  seq: number | null;
  motivo: "elo" | "conteudo" | null;
  falhas: number;
  quarentena: string | null;
}

/** O que `acoes_painel` devolve: as linhas do recorte, o tamanho da folha inteira
 * e a corrente conferida — no mesmo instante, para o selo não descrever linhas
 * que ainda não estavam na tela. */
export interface PainelAcoes {
  itens: AcaoCartao[];
  total: number;
  corrente: Conferencia;
}

/** O recorte pedido, com os mesmos nomes da ferramenta `acoes_recentes`: o que a
 * tela filtra é o que o modelo filtra, e uma folha com duas linguagens de filtro
 * passa a responder a mesma pergunta de dois jeitos. */
export interface RecorteAcoes {
  conector?: string;
  ferramenta?: string;
  veredicto?: VeredictoAcao;
  /** Só o que aconteceu nos últimos N minutos. */
  minutos?: number;
  limite?: number;
}

/** O que a agenda publica. O balanço de um toque do relógio e o desfecho de um
 * turno que ela pôs para rodar — a janela descarta o `chat-event` de um turno que
 * não pediu, então é por aqui que ela sabe que a conversa mudou. */
export type AgendaEvento =
  | {
      type: "toque";
      disparadas: string[];
      adiadas: string[];
      erros: string[];
      ilegiveis: number;
    }
  | { type: "turno"; tarefa: string; conversa: string; ok: boolean; erro: string };

/** Uma tarefa da fila, como o núcleo devolve. O id é de processo e o prazo
 * vai cru em milissegundos, pela mesma razão do cartão da agenda: a tela
 * formata, o núcleo não traduz. */
export interface TarefaFila {
  id: string;
  texto: string;
  criadaMs: number;
}

/** O painel que `tarefas_listar` devolve: as pendentes na ordem de chegada e a
 * que está correndo, se houver. */
export interface PainelTarefas {
  pendentes: TarefaFila[];
  correndo: TarefaFila | null;
}

/** O que a fila publica pelo canal `tarefa-evento`. A conversa de
 * `iniciada`/`concluida` é onde o turno correu — pode não ser a que estava
 * aberta quando a tarefa entrou, e é do arquivo dela que a tela lê a resposta. */
export type TarefaEvento =
  | { type: "enfileirada"; id: string; texto: string; criadaMs: number; total: number }
  | { type: "iniciada"; id: string; conversa: string; turnoId: number }
  | { type: "concluida"; id: string; conversa: string; ok: boolean; erro: string }
  | { type: "removida"; id: string; total: number };

/** Um agente de fundo como o registro do aplicativo o devolve. O estado é palavra
 * de máquina — "fila", "correndo", "pausado", "interrompido", "concluido",
 * "parado", "erro" — e a tela traduz, pela mesma razão do `acao` da agenda. */
export interface AgenteCartao {
  id: string;
  nome: string;
  objetivo: string;
  /** A conversa que criou o agente, e a quem o resultado volta. `null` é agente
   * nascido de um turno agendado ou da fila de tarefas: trabalha e ninguém é
   * avisado, o resultado continua no arquivo dele. */
  pai: string | null;
  /** A conversa própria do agente — é o arquivo dela que a tela abre para ver o
   * trabalho turno a turno. */
  conversa: string;
  estado:
    | "fila"
    | "correndo"
    | "pausado"
    | "interrompido"
    | "concluido"
    | "parado"
    | "erro";
  resultado: string | null;
  erro: string | null;
  voltas: number;
  /** Ordens na fila para as próximas voltas; zero é agente sem nada novo. */
  ordens: number;
}

/** O painel que `agentes_listar` devolve. */
export interface PainelAgentes {
  itens: AgenteCartao[];
}

/** O que o bando publica pelo canal `agente-evento`. A conversa de `volta` é a do
 * agente e a de `aviso` é a do pai: nenhuma das duas é um turno que esta janela
 * lançou, então é por aqui que ela sabe que precisa reler o arquivo. */
export type AgenteEvento =
  | {
      type: "criada";
      id: string;
      nome: string;
      objetivo: string;
      pai: string | null;
      conversa: string;
    }
  | { type: "ordem"; id: string }
  | {
      type: "volta";
      id: string;
      conversa: string;
      turnoId: number;
      ok: boolean;
      erro: string;
    }
  | { type: "concluida"; id: string; pai: string | null; resultado: string }
  | { type: "parada"; id: string; motivo: string }
  | { type: "pausada"; id: string }
  | { type: "retomada"; id: string }
  | { type: "falhaPersistencia"; erro: string }
  | { type: "aviso"; conversa: string };

/** Um conector de banco cadastrado, como o núcleo devolve: a cifra nunca
 * atravessa a fronteira de volta, só o aviso de que existe. */
export interface ConexaoBanco {
  id: string;
  nome: string;
  tipo: string;
  host: string;
  porta: number | null;
  usuario: string;
  banco: string;
  arquivo: string;
  temSenha: boolean;
  limiteLinhas: number;
  /** O prazo que o dono pediu para esta conexão, em segundos; `null` é sem prazo. */
  prazoSegundos: number | null;
  sqlLivre: boolean;
  tlsVerificado: boolean;
  fontes: Record<string, FontePolitica>;
}

/** O que atravessa para o núcleo ao salvar: a senha vai num campo à parte e
 * morre na cifra DPAPI. */
export interface ConexaoRegistro {
  id: string;
  nome: string;
  tipo: string;
  host: string;
  porta: number | null;
  usuario: string;
  banco: string;
  arquivo: string;
  limiteLinhas: number;
  prazoSegundos: number | null;
  sqlLivre: boolean;
  tlsVerificado: boolean;
  fontes: Record<string, FontePolitica>;
}

export interface FontePolitica {
  ler: boolean;
  inserir: boolean;
  atualizar: boolean;
  apagar: boolean;
}

export interface ConexaoCartao {
  nome: string;
  tipo: string;
  destino: string;
  fontes: number;
  limiteLinhas: number;
  sqlLivre: boolean;
}

export interface FonteCartao {
  nome: string;
  ler: boolean;
  inserir: boolean;
  atualizar: boolean;
  apagar: boolean;
}

export interface ColunaCartao {
  nome: string;
  tipo: string;
}

/** Para que serve um modelo de voz: fala (texto → áudio) ou escuta (microfone
 * → texto). Vem do catálogo Rust, que é quem sabe de cada entrada. */
export type ServicoVoz = "fala" | "escuta";

/// O alto-falante que o Kokoro anuncia, com o gênero já classificado por ele.
export type GeneroVoz = "feminina" | "masculina";

export interface VozInfo {
  sid: number;
  nome: string;
  genero: GeneroVoz;
}

export interface StatusVoz {
  id: string;
  nome: string;
  servico: ServicoVoz;
  bytes: number;
  baixado: boolean;
  faltando: string[];
}

export interface AjustesVoz {
  autoFalar: boolean;
  modeloFala: string;
  sid: number;
  velocidade: number;
  modeloEscuta: string;
  entrada: string;
}

/// Os aparelhos que o sistema abriu quando o aplicativo ligou a voz.
export interface DispositivosVoz {
  saida: string | null;
  entrada: string | null;
  entradas: string[];
}

export interface EstadoVoz {
  disponivel: boolean;
  motivo: string | null;
  ajustes: AjustesVoz;
  modelos: StatusVoz[];
  vozes: VozInfo[];
  falando: boolean;
  ouvindo: boolean;
  nivel: number;
  erro: string | null;
  dispositivos: DispositivosVoz;
  baixando: string[];
}

/// O pulso lido a cada quadro: três atômicos do motor, nenhum acesso a disco.
export interface MedidorVoz {
  falando: boolean;
  ouvindo: boolean;
  nivel: number;
}

export type VozEvento =
  | { type: "iniciou"; id: string; totalBytes: number }
  | {
      type: "progresso";
      id: string;
      doneBytes: number;
      totalBytes: number;
      bytesPorSegundo: number;
    }
  | { type: "extraindo"; id: string }
  | { type: "concluiu"; id: string }
  | { type: "falhou"; id: string; erro: string }
  | { type: "cancelou"; id: string };

/// Como a busca ordena os trechos. Palavra de máquina, como o núcleo a escreve
/// em `rag.json`; a tela traduz.
export type ModoMemoria = "vetorial" | "hibrido" | "lexico";

/// O que trouxe um achado: a proximidade entre vetores, a palavra escrita ou os
/// dois caminhos na fusão.
export type OrigemMemoria = "vetorial" | "lexica" | "ambas" | "fixada";

/// De onde saiu um trecho: um arquivo das pastas concedidas ou uma conversa
/// salva. As duas fontes se citam de jeitos diferentes — caminho e linha contra
/// conversa e fala — e a tela não pode usar uma só etiqueta para as duas.
export type FonteMemoria = "arquivo" | "conversa" | "documento";

/// O que a tela da memória edita, e que vale em `rag.json`.
export interface AjustesMemoria {
  /// Id do codificador; vazio é o primeiro completo em disco.
  modelo: string;
  /// Quantos trechos entram no prompt a cada pedido. 0 desliga a injeção.
  trechos: number;
  /// Tokens-alvo de uma peça do índice.
  peca: number;
  /// Tokens da peça anterior que reabrem a seguinte. O teto é metade da peça.
  sobreposicao: number;
  /// Piso de similaridade de cosseno, de 0 a 1, abaixo do qual o trecho fica fora.
  piso: number;
  /// Como a busca ordena.
  modo: ModoMemoria;
}

/// O andamento da varredura, medido arquivo a arquivo.
export interface ProgressoMemoria {
  concluidos: number;
  total: number;
  arquivo: string;
  trechos: number;
}

/// Por que a injeção automática está ou não valendo. Máquina: a tela traduz.
export type AutoMemoria =
  | "semFio"
  | "trechosZero"
  | "semModelo"
  | "indiceVazio"
  | "fatiamentoNovo"
  | "ligada";

export interface ResumoMemoria {
  arquivos: number;
  relidos: number;
  trechos: number;
  /// Conversas que ficaram lembradas nesta varredura.
  conversas: number;
  ms: number;
  truncado: boolean;
  cancelado: boolean;
}

/// Tudo que o núcleo sabe sobre a memória agora. Cada número aqui é lido do
/// motor ou do disco no instante da chamada.
export interface EstadoMemoria {
  escolhido: string;
  modelo: string;
  instalado: boolean;
  carregado: boolean;
  dispositivo: string;
  naPlaca: boolean;
  agrupamento: string;
  dimensao: number;
  /// Tokens que cabem numa peça só — o teto real do lote.
  lote: number;
  peca: number;
  sobreposicao: number;
  trechos: number;
  piso: number;
  /// O modo que a busca está usando agora.
  modo: ModoMemoria;
  indexados: number;
  arquivos: number;
  /// Conversas salvas que hoje têm trechos no índice.
  conversas: number;
  /// Dos `indexados`, quantos saíram de conversa e não de arquivo.
  trechosConversas: number;
  /// Notas que o índice lembra, lidas na última sincronização. O censo da pasta é
  /// `base_estado.notas`: os dois diferem exatamente quando a base foi escrita com
  /// o codificador descarregado, e a tela diz isso com os dois números.
  notas: number;
  /// Dos `indexados`, quantos são peças de nota.
  trechosNotas: number;
  /// Notas presas na ficha do índice — o que a memória sabia estar preso.
  fixadas: number;
  /// Quantas camadas do codificador foram para a placa, com a conta que as
  /// contou ou o motivo de não ter havido conta. `null` é "nenhum codificador
  /// carregado nesta execução" — não é zero, e não é placa.
  despacho: Despacho | null;
  bytes: number;
  indexando: boolean;
  progresso: ProgressoMemoria;
  erro: string | null;
  concluidoEm: number | null;
  auto: AutoMemoria;
  /// As quants do codificador, com o estado medido em disco.
  codificadores: ModelStatus[];
}

/// O que uma busca devolve: os melhores trechos na ordem do modo escolhido e
/// quantos entraram nas listas — o segundo número é o que diz se a lista parou
/// por acabar ou por cortar no `k`.
export interface RespostaMemoria {
  achados: TrechoMemoria[];
  alcancados: number;
  /// O modo que produziu esta lista.
  modo: ModoMemoria;
}

export type MemoriaEvento =
  | {
      type: "progresso";
      arquivo: string;
      concluidos: number;
      total: number;
      trechos: number;
    }
  | { type: "concluido"; resumo: ResumoMemoria }
  | { type: "cancelado"; resumo: ResumoMemoria }
  | { type: "falhou"; erro: string };

/// Uma nota da base de conhecimento, como o arquivo `.md` a guarda. O `id` é o
/// nome do arquivo sem extensão e é a identidade: trocar o título não troca o id.
export interface NotaBase {
  id: string;
  titulo: string;
  /// O corpo, sem a linha de título e sem o marcador de fixada. Vazio é válido.
  texto: string;
  /// Zero é o disco dizendo que não sabe a data de nascimento — não é hoje.
  criado: number;
  /// Ordena a lista: a nota mexida por último vem na frente.
  atualizado: number;
  fixada: boolean;
}

/// O que uma escrita devolve: a nota e as medidas lidas do disco depois dela.
export interface RegistroNota {
  nota: NotaBase;
  bytes: number;
  caracteres: number;
  linhas: number;
  /// Notas na pasta agora, contadas no disco depois da escrita.
  notas: number;
}

/// O que uma leitura da pasta devolve.
export interface ListaNotas {
  itens: NotaBase[];
  notas: number;
  bytes: number;
  fixadas: number;
}

/// O que uma remoção devolve.
export interface NotaRemovida {
  id: string;
  titulo: string;
  /// Bytes do arquivo que estava lá, lidos antes de ele sair.
  bytes: number;
  notas: number;
}

/// O que uma sincronização da base fez, medido durante ela. `pecas` zero com
/// `notas` maior que zero tem duas respostas no estado: pasta já lembrada ou
/// codificador ausente.
export interface Sincronia {
  notas: number;
  pecas: number;
  removidas: number;
  tokens: number;
  ms: number;
}

/// O disco e o índice juntos: uma escrita pela tela é o ciclo inteiro, e mostrar
/// só a primeira metade diria "salvo" quando nenhuma peça entrou.
export interface Sincronizada {
  registro: RegistroNota;
  sincronia: Sincronia;
  /// `false` quando a chamada reescreveu ou apenas prendeu uma nota que já estava lá.
  nova: boolean;
}

/// O censo da pasta `base/` com o que o índice hoje sabe dela.
export interface EstadoBase {
  notas: number;
  bytes: number;
  fixadas: number;
  /// Peças de nota que têm vetor no índice.
  trechosNotas: number;
  /// A varredura está segurando o índice: sincronizar agora daria zero peças.
  indexando: boolean;
  auto: AutoMemoria;
}

/// O que um arquivo de adaptador declara no próprio cabeçalho GGUF. Nada aqui é
/// catálogo: nome, tipo, base e contagem de deltas saem do arquivo, e o tamanho
/// é o que o disco respondeu.
export interface FichaAdaptador {
  caminho: string;
  nome: string;
  tipo: string;
  base: string;
  arquitetura: string;
  tensores: number;
  /// `true` quando o arquivo traz magnitudes DoRA junto dos deltas. É o que o
  /// cabeçalho dele declara, não uma promessa da biblioteca: ela monta os pares
  /// `.lora_a`/`.lora_b` e deixa a normalização por magnitude de fora.
  dora: boolean;
  /// `true` quando o arquivo declara tokens de invocação (a chave alora do
  /// cabeçalho): especialista que só age onde o token dele aparece.
  invocado: boolean;
  bytes: number;
}

/// A linha da tela: o arquivo, a escolha do dono e o que o motor fez com ela.
/// As três coisas são diferentes e a interface mostra cada uma no seu lugar.
export interface ItemAdaptador {
  ficha: FichaAdaptador;
  ativo: boolean;
  forca: number;
  aplicada: boolean;
  /// `true` só nesta linha aplicada sobre os pesos agora (`aplicada`) quando o
  /// arquivo declara magnitudes DoRA: as deltas entraram e a normalização por
  /// magnitude ficou de fora da montagem desta linha.
  magnitudeFora: boolean;
  erro: string | null;
}

/// Um pin de `adaptadores.json`.
export interface PinoAdaptador {
  caminho: string;
  forca: number;
  ativo: boolean;
}

export interface AjustesAdaptadores {
  pinos: PinoAdaptador[];
}

export interface EstadoAdaptadores {
  pasta: string;
  /// O modelo em memória, sobre o qual os deltas agem. Sem ele, nada vale ainda.
  modelo: string | null;
  naPlaca: boolean;
  itens: ItemAdaptador[];
}

/// O estado da porta de saída: o botão que vale e os hosts que o validador
/// aceita. Não há campo de texto aqui — o que a tela mostra é o que o núcleo
/// consulta, lido do mesmo arquivo que `web.rs` leu na abertura.
export interface EstadoRede {
  ativa: boolean;
  hosts: string[];
  consultas: number;
}

export interface VisionSettings {
  base: string;
  modelo: string;
  temChave: boolean;
}

// ═══════════════════════════════════════════════════════════════════════════
// CLIPBOARD HISTORY
// ═══════════════════════════════════════════════════════════════════════════

export interface ClipboardItem {
  id: number;
  kind: string;
  text: string | null;
  preview: string;
  timestamp_ms: number;
  pinned: boolean;
}

// ═══════════════════════════════════════════════════════════════════════════
// SYSTEM UTILS
// ═══════════════════════════════════════════════════════════════════════════

export interface InfoSistema {
  cpu_nome: string;
  cpu_cores: number;
  ram_total_mb: number;
  ram_uso_mb: number;
  ram_pct: number;
  discos: DiscoInfo[];
}

export interface DiscoInfo {
  letra: string;
  nome: string;
  total_gb: number;
  livre_gb: number;
  uso_pct: number;
}

export interface InfoRede {
  interfaces: InterfaceRede[];
}

export interface InterfaceRede {
  nome: string;
  ip: string;
  tipo: string;
  ativa: boolean;
}

export interface ProcessoInfo {
  pid: number;
  nome: string;
  memoria_mb: number;
}
// ---------------------------------------------------------------------------
// A IDE — o que a tela recebe do Rust. Cada interface aqui espelha
// um `serde(rename_all = "camelCase")` de `src-tauri/src/ide/`: o nome é o do
// lado de lá, e um campo que diverge é a tela desenhando `undefined`.
// ---------------------------------------------------------------------------

export interface RecenteDoProjeto {
  caminho: string;
  nome: string;
  /** Milissegundos desde 1970 da última vez que este projeto foi aberto. */
  aberto: number;
}

export interface EstadoDaIde {
  raiz: string | null;
  nome: string | null;
  abertas: string[];
  ativa: string | null;
  recentes: RecenteDoProjeto[];
}

export interface NoDaArvore {
  nome: string;
  caminho: string;
  pasta: boolean;
  bytes: number;
  modificado: number | null;
  oculto: boolean;
  /** A pasta tem filhos: é a seta, sem o nível de baixo ter sido lido. */
  ramificado: boolean;
  ignorada: boolean;
}

export interface FolhaDaArvore {
  caminho: string;
  nos: NoDaArvore[];
  total: number;
  truncado: boolean;
}

export interface TextoDoArquivo {
  caminho: string;
  nome: string;
  conteudo: string;
  /** A extensão, a mesma resposta que o cartão do agente dá para o arquivo. */
  linguagem: string;
  bytes: number;
  linhas: number;
  /** O carimbo que volta em `arquivo_gravar`: sem ele, gravar passa por cima. */
  modificado: number | null;
  /** O arquivo mora no projeto de onde o próprio Aether roda: abre para ler. */
  somenteLeitura: boolean;
}

export interface ArquivoGravado {
  caminho: string;
  bytes: number;
  linhas: number;
  modificado: number | null;
  criado: boolean;
}

export interface NomeAchado {
  nome: string;
  caminho: string;
  relativo: string;
  pasta: boolean;
  pontuacao: number;
}

export interface NomesEncontrados {
  achados: NomeAchado[];
  truncado: boolean;
}

export interface PedidoDeBusca {
  termo: string;
  regex?: boolean;
  ignorarCaixa?: boolean;
  palavraInteira?: boolean;
  incluir?: string | null;
  caminho?: string | null;
  mostrarIgnoradas?: boolean;
}

export interface TrechoDeBusca {
  caminho: string;
  relativo: string;
  nome: string;
  linha: number;
  coluna: number;
  texto: string;
  /** Largura do achado em caracteres, para o grifo da lista. */
  largura: number;
}

/** Para onde o editor salta quando alguém clica num achado. Um-based, igual ao
 * `TrechoDeBusca`: linha 1 é a primeira linha do arquivo. */
export interface Ponto {
  linha: number;
  coluna: number;
}

export interface ResultadoDeBusca {
  termo: string;
  trechos: TrechoDeBusca[];
  arquivos: number;
  ocorrencias: number;
  truncado: boolean;
  varridos: number;
  milissegundos: number;
}

export interface TrocaDeBusca {
  arquivos: number;
  ocorrencias: number;
  pulados: string[];
  truncado: boolean;
}

// --- O terminal da IDE -------------------------------------------------

/** O que `terminal_abrir` devolve: o id com que o front escreve nesta sessão e a
 * casca real que foi levantada. */
export interface AberturaDeTerminal {
  sessao: string;
  pid: number | null;
  casca: string;
  colunas: number;
  linhas: number;
}

export interface SessaoDeTerminal {
  sessao: string;
  pid: number | null;
  viva: boolean;
}

/** Bytes de saída da casca, em base64. `codigo` chega uma vez, quando o processo
 * morre; `erro` é a fala do Rust, não da shell. */
export interface SinalDeTerminal {
  sessao: string;
  dados?: string;
  codigo?: number;
  erro?: string;
}

// --- O git da IDE ------------------------------------------------------

export interface MudancaGit {
  /** `M`, `A`, `D`, `R`, `?`... o código cru do porcelain. */
  codigo: string;
  /** `I` no índice, `T` no trabalho, `?` não rastreado. */
  origem: string;
  caminho: string;
  nome: string;
  antigo?: string;
}

export interface EstadoGit {
  repo: boolean;
  ramo?: string;
  cabeca?: string;
  montante?: string;
  adiante: number;
  atras: number;
  mudancas: MudancaGit[];
  limpo: boolean;
}

export interface FilaGit {
  nome: string;
  atual: boolean;
  remota?: string;
}

export interface DiffGit {
  caminho: string;
  texto: string;
  somadas: number;
  removidas: number;
}

/** O outro lado do diff: `git show HEAD:caminho` (`cabeca`) ou `git show
 * :caminho` (`indice`). O Rust não inventa conteúdo — `presente: false` é um
 * arquivo que ainda não entrou naquela base, `binario: true` é um que não cabe
 * numa coluna de texto. */
export interface OriginalGit {
  caminho: string;
  conteudo: string;
  presente: boolean;
  binario: boolean;
}

/** A base que o git compara com o trabalho: o `git diff` da linha suja tem o
 * índice do lado de lá, o `--cached` da linha encenada tem a cabeça. */
export type BaseDoOriginal = "cabeca" | "indice";

/** A enum fechada do Rust: não existe comando git livre vindo da tela. */
export type PedidoDeAcaoGit =
  | { tipo: "encenar"; caminhos: string[] }
  | { tipo: "desencenar"; caminhos: string[] }
  | { tipo: "comitar"; mensagem: string }
  | { tipo: "descartar"; caminhos: string[] }
  | { tipo: "trocar"; nome: string; criar?: boolean }
  | { tipo: "trazer" }
  | { tipo: "puxar" }
  | { tipo: "empurrar" };

// --- Os problemas da IDE ----------------------------------------------

export interface Problema {
  arquivo: string;
  linha: number;
  coluna: number;
  fim?: number;
  /** `error` | `warning` | `note`. */
  severidade: string;
  mensagem: string;
  codigo?: string;
  /** Quem falou: `cargo`, `clippy`, `tsc`. */
  origem: string;
}

/** Um pedaço de uma corrida do portador, pelo evento `ide-problemas`. */
export interface CorridaDeProblemas {
  portador: string;
  /** `rodando` traz um lote parcial, `pronto` encerra com o código de saída. */
  estado: string;
  problemas?: Problema[];
  codigo?: number;
  saida?: string;
  /**
   * `true` quando a corrida terminou com saída que nenhum leitor daqui traduz.
   * Sem ela a tela teria de chamar «nenhum problema» a um turno em que nenhuma
   * ferramenta respondeu à pergunta.
   */
  semLaudo?: boolean;
}

// --- O vigia de disco da IDE -------------------------------------------

/** O que aconteceu com um caminho, na palavra que o Rust serializa. `criado` e
 * `mudado` re-lêem; `apagado` e `renomeado` tiram o caminho da tela. */
export type TipoDoVigia = "criado" | "mudado" | "apagado" | "renomeado";

/** Uma linha do lote do vigia: o caminho como a árvore o devolve, o mesmo
 * caminho visto de dentro da raiz (o texto com que a árvore risca o nó) e o
 * carimbo novo. Sem carimbo o campo falta — arquivo apagado não tem data, e um
 * zero lido como 1970 viraria conflito falso na próxima gravação. */
export interface LinhaDoVigia {
  caminho: string;
  relativo: string;
  tipo: TipoDoVigia;
  carimbo?: number;
}

/** Um lote entregue pelo evento `ide-vigia`, com teto de linhas: `cortadas` é o
 * que ficou de fora e volta no próximo lote, dito em vez de calado. `raiz`
 * nomeia o projeto vigiado, porque há um vigia por raiz. */
export interface LoteDoVigia {
  raiz: string;
  linhas: LinhaDoVigia[];
  cortadas: number;
}

/** O que o Ctrl+I do editor entrega: o trecho marcado, em offsets do documento, e o
 * texto colado nele dos dois lados. */
export interface AlvoDeEdicao {
  de: number;
  ate: number;
  trecho: string;
  antes: string;
  depois: string;
}

/** A proposta do assistente para um trecho, na aba de onde o pedido saiu. `n` muda a
 * cada proposta, inclusive repetida. */
export interface PropostaDeEdicao {
  chave: string;
  de: number;
  ate: number;
  trecho: string;
  texto: string;
  n: number;
}

/** O trecho marcado no editor, com as linhas contadas de 1. */
export interface SelecaoDoEditor {
  de: number;
  ate: number;
  texto: string;
}

/** O que a IDE mostra agora, levado junto com o pedido digitado. */
export interface ContextoIde {
  arquivo: string;
  linha: number;
  coluna: number;
  selecao: SelecaoDoEditor | null;
  abertas: string[];
  sujo: boolean;
}

/** O estado que a tela consulta: há vigia ligado nesta raiz, qual raiz está
 * vigiada, e quantas raízes este processo vigia. */
export interface SituacaoDoVigia {
  ligado: boolean;
  raiz: string | null;
  raizes: string[];
}
