import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentMode,
  AiStatus,
  AjustesAdaptadores,
  AjustesGeracao,
  AjustesMemoria,
  AjustesVoz,
  AgendaEvento,
  AgenteEvento,
  BancadaEvento,
  CallToolResult,
  ChatEvent,
  ChatMessage,
  ClipboardItem,
  Compactacao,
  CanalCartao,
  SessaoCanal,
  TipoCanal,
  WebhookCanal,
  ConexaoBanco,
  ConexaoRegistro,
  Connector,
  ArquivoGravado,
  AberturaDeTerminal,
  BaseDoOriginal,
  CorridaDeProblemas,
  DiffGit,
  EstadoGit,
  EstadoDaIde,
  FilaGit,
  FolhaDaArvore,
  LoteDoVigia,
  ContextoIde,
  SituacaoDoVigia,
  NomesEncontrados,
  OriginalGit,
  PedidoDeAcaoGit,
  PedidoDeBusca,
  ResultadoDeBusca,
  SessaoDeTerminal,
  SinalDeTerminal,
  TextoDoArquivo,
  TrocaDeBusca,
  EstadoAdaptadores,
  EstadoBase,
  EstadoCanais,
  EstadoConversas,
  EstadoLigacoes,
  EstadoMemoria,
  EstadoPonte,
  PainelFontes,
  PluginColecao,
  FonteCadastro,
  DescobertaOpencode,
  GarantiaOpencode,
  ServindoOpencode,
  Braco,
  PreferenciasOpencode,
  CadeiaOpencode,
  EstadoRede,
  EstadoVoz,
  VisionSettings,
  FichaConversa,
  GrantedFolder,
  InfoRede,
  InfoSistema,
  ListaNotas,
  McpEvent,
  MemoriaEvento,
  MedidorVoz,
  ModelEvent,
  ModelLibrarySettings,
  ModelStatus,
  NotaRemovida,
  PendingApproval,
  ProcessoInfo,
  PainelAgenda,
  PainelAgentes,
  PainelAcoes,
  PainelTarefas,
  Plano,
  Posicao,
  RecorteAcoes,
  RespostaMemoria,
  RuntimeEvento,
  RuntimePacote,
  RuntimeVeredito,
  ServerEvent,
  ServidorCatalogo,
  ServidorMcpEstado,
  Sincronizada,
  TarefaEvento,
  TarefaFila,
  ToolInfo,
  TurnOutcome,
  VozEvento,
} from "./types";

// A escuta `ide-terminal` é uma só para a página inteira. O painel da casca entra e
// sai com a barra de baixo, e desligar o listener na saída fazia os quadros que o
// leitor do PTY já tinha emitido baterem num id de callback que a WebView esqueceu
// — o runtime Tauri avisa disso no console. Assinar e soltar mexe só no conjunto.
const assinantesDoTerminal = new Set<(sinal: SinalDeTerminal) => void>();
let escutaDoTerminal: Promise<unknown> | null = null;

export const api = {
  listConnectors: () => invoke<Connector[]>("list_connectors"),
  saveConnector: (connector: Connector) =>
    invoke<void>("save_connector", { connector }),
  removeConnector: (id: string) => invoke<void>("remove_connector", { id }),
  connectConnector: (id: string) =>
    invoke<ToolInfo[]>("connect_connector", { id }),
  disconnectConnector: (id: string) =>
    invoke<void>("disconnect_connector", { id }),
  connectedConnectors: () => invoke<string[]>("connected_connectors"),
  allTools: () => invoke<ToolInfo[]>("all_tools"),
  callTool: (qualifiedName: string, args: unknown) =>
    invoke<CallToolResult>("call_tool", { qualifiedName, arguments: args }),
  pendingApprovals: () => invoke<PendingApproval[]>("pending_approvals"),
  resolveApproval: (id: string, approved: boolean) =>
    invoke<boolean>("resolve_approval", { id, approved }),
  permissionMode: () => invoke<AgentMode>("permission_mode"),
  setPermissionMode: (mode: AgentMode) =>
    invoke<void>("set_permission_mode", { mode }),
  sessionGrants: () => invoke<string[]>("session_grants"),
  grantSession: (connectorId: string) =>
    invoke<void>("grant_session", { connectorId }),
  revokeSession: (connectorId: string) =>
    invoke<void>("revoke_session", { connectorId }),
  aiStatus: () => invoke<AiStatus>("ai_status"),
  aiAjustar: (ajustes: AjustesGeracao) =>
    invoke<AjustesGeracao>("ai_ajustar", { ajustes }),
  modelDownload: (id: string) => invoke<void>("model_download", { id }),
  modelDownloadCancel: (id: string) =>
    invoke<boolean>("model_download_cancel", { id }),
  modelDelete: (id: string) => invoke<void>("model_delete", { id }),
  modelLoad: (id: string) => invoke<string>("model_load", { id }),
  modelSolto: () => invoke<AjustesGeracao>("model_solto"),
  modelLibrarySettings: () =>
    invoke<ModelLibrarySettings>("model_library_settings"),
  modelLibrarySet: (path: string) =>
    invoke<ModelLibrarySettings>("model_library_set", { path }),
  visionModelStatus: () => invoke<ModelStatus>("vision_model_status"),
  visionLocalDescrever: (imagens: string[], pergunta: string) =>
    invoke<string>("vision_local_descrever", { imagens, pergunta }),
  chatReset: () => invoke<void>("chat_reset"),
  chatCancel: () => invoke<void>("chat_cancel"),
  ideEditar: (pedido: {
    caminho: string;
    linguagem: string;
    instrucao: string;
    trecho: string;
    antes: string;
    depois: string;
  }) => invoke<string>("ide_editar", { pedido }),
  chatSend: (text: string, ide: ContextoIde | null = null) =>
    invoke<TurnOutcome>("chat_send", { text, ide }),
  imagemOcr: (imagem: string) => invoke<string>("imagem_ocr", { imagem }),
  visaoEstado: () => invoke<VisionSettings>("visao_estado"),
  visaoSalvar: (base: string, modelo: string, chave?: string) =>
    invoke<void>("visao_salvar", { base, modelo, chave }),
  visaoDescrever: (imagem: string, mime: string, pergunta: string) =>
    invoke<string>("visao_descrever", { imagem, mime, pergunta }),
  /// A fila de tarefas: enfileira e volta na hora — a resposta vem pelo
  /// `tarefa-evento`, com o par gravado na conversa pelo mesmo turno do chat.
  chatTarefa: (text: string) => invoke<TarefaFila>("chat_tarefa", { text }),
  tarefasListar: () => invoke<PainelTarefas>("tarefas_listar"),
  tarefaRemover: (id: string) => invoke<PainelTarefas>("tarefa_remover", { id }),
  chatCompactar: () => invoke<Compactacao>("chat_compactar"),
  conversasListar: () => invoke<EstadoConversas>("conversas_listar"),
  conversaNova: () => invoke<EstadoConversas>("conversa_nova"),
  conversaCriarEmFundo: () => invoke<FichaConversa>("conversa_criar_em_fundo"),
  conversaAbrir: (id: string) => invoke<ChatMessage[]>("conversa_abrir", { id }),
  conversaLer: (id: string) => invoke<ChatMessage[]>("conversa_ler", { id }),
  conversaRenomear: (id: string, titulo: string) =>
    invoke<FichaConversa>("conversa_renomear", { id, titulo }),
  conversaApagar: (id: string) => invoke<EstadoConversas>("conversa_apagar", { id }),
  grantedFolders: () => invoke<GrantedFolder[]>("granted_folders"),
  grantFolder: (caminho: string) =>
    invoke<GrantedFolder[]>("grant_folder", { caminho }),
  revokeFolder: (caminho: string) =>
    invoke<GrantedFolder[]>("revoke_folder", { caminho }),
  // A IDE. `ide_abrir` é o pedido do dono: concede a pasta do projeto no mesmo
  // ato, e a tela e o agente passam a ter exatamente o mesmo alcance de disco.
  // `ide_seguir` é a janela indo atrás da conversa — abre o projeto dela sem
  // conceder nada, para uma pasta revogada não voltar sozinha.
  ideEstado: () => invoke<EstadoDaIde>("ide_estado"),
  ideAbrir: (caminho: string) => invoke<EstadoDaIde>("ide_abrir", { caminho }),
  ideSeguir: (caminho: string) => invoke<EstadoDaIde>("ide_seguir", { caminho }),
  ideFechar: () => invoke<EstadoDaIde>("ide_fechar"),
  ideAbas: (abertas: string[], ativa: string | null) =>
    invoke<EstadoDaIde>("ide_abas", { abertas, ativa }),
  arvoreFilhos: (caminho: string, mostrarIgnoradas: boolean) =>
    invoke<FolhaDaArvore>("arvore_filhos", { caminho, mostrarIgnoradas }),
  arquivoAbrir: (caminho: string) =>
    invoke<TextoDoArquivo>("arquivo_abrir", { caminho }),
  arquivoGravar: (
    caminho: string,
    conteudo: string,
    esperado: number | null,
  ) => invoke<ArquivoGravado>("arquivo_gravar", { caminho, conteudo, esperado }),
  arquivoCriar: (pasta: string, nome: string, conteudo: string | null) =>
    invoke<ArquivoGravado>("arquivo_criar", { pasta, nome, conteudo }),
  arquivoRenomear: (caminho: string, nome: string) =>
    invoke<ArquivoGravado>("arquivo_renomear", { caminho, nome }),
  arquivoApagar: (caminho: string, recursivo: boolean) =>
    invoke<string>("arquivo_apagar", { caminho, recursivo }),
  arquivosPorNome: (termo: string) =>
    invoke<NomesEncontrados>("arquivos_por_nome", { termo }),
  buscaNoProjeto: (pedido: PedidoDeBusca) =>
    invoke<ResultadoDeBusca>("busca_no_projeto", { pedido }),
  buscaSubstituir: (pedido: PedidoDeBusca, por: string) =>
    invoke<TrocaDeBusca>("busca_substituir", { pedido, por }),
  // O terminal da IDE: uma casca real por aba. Os bytes andam em base64
  // porque um Enter é um byte e um acento são dois — nenhum dos dois é um char.
  terminalAbrir: (colunas: number, linhas: number) =>
    invoke<AberturaDeTerminal>("terminal_abrir", { colunas, linhas }),
  terminalEscrever: (sessao: string, dados: string) =>
    invoke<void>("terminal_escrever", { sessao, dados }),
  terminalRedimensionar: (sessao: string, colunas: number, linhas: number) =>
    invoke<void>("terminal_redimensionar", { sessao, colunas, linhas }),
  terminalFechar: (sessao: string) => invoke<boolean>("terminal_fechar", { sessao }),
  terminalListar: () => invoke<SessaoDeTerminal[]>("terminal_listar"),
  terminalOuvir: (aoSinal: (sinal: SinalDeTerminal) => void) => {
    assinantesDoTerminal.add(aoSinal);
    if (!escutaDoTerminal) {
      escutaDoTerminal = listen<SinalDeTerminal>("ide-terminal", (evento) => {
        for (const assinante of assinantesDoTerminal) assinante(evento.payload);
      }).catch((erro) => {
        // Sem isso a página ficaria presa numa promessa recusada e nunca tentaria de novo.
        escutaDoTerminal = null;
        assinantesDoTerminal.clear();
        throw erro;
      });
    }
    return escutaDoTerminal.then(() => () => {
      assinantesDoTerminal.delete(aoSinal);
    });
  },
  // O git da IDE: a CLI do sistema responde, então o `.gitconfig`, o
  // credential helper e os hooks do dono continuam valendo.
  gitEstado: () => invoke<EstadoGit>("git_estado"),
  gitFilas: () => invoke<FilaGit[]>("git_filas"),
  gitDiff: (caminho: string, encenado: boolean) =>
    invoke<DiffGit>("git_diff", { pedido: { caminho, encenado } }),
  gitOriginal: (caminho: string, base: BaseDoOriginal) =>
    invoke<OriginalGit>("git_original", { pedido: { caminho, base } }),
  gitAcao: (acao: PedidoDeAcaoGit) => invoke<string>("git_acao", { acao }),
  // Os problemas da IDE: quem compila o projeto é quem responde.
  problemasPortador: () => invoke<string | null>("problemas_portador"),
  problemasRodar: (portador?: string | null) =>
    invoke<string>("problemas_rodar", { portador: portador ?? null }),
  problemasOuvir: (aoCorrer: (corrida: CorridaDeProblemas) => void) =>
    listen<CorridaDeProblemas>("ide-problemas", (evento) => aoCorrer(evento.payload)),
  // O vigia de disco da IDE: a escuta é da raiz concedida, recursiva, e o que
  // volta é um lote curto por vez — uma linha por arquivo por janela, com o teto
  // dito quando o resto ficou de fora.
  ideVigiaLigar: () => invoke<SituacaoDoVigia>("ide_vigia_ligar"),
  ideVigiaDesligar: () => invoke<SituacaoDoVigia>("ide_vigia_desligar"),
  ideVigiaOuvir: (aoLote: (lote: LoteDoVigia) => void) =>
    listen<LoteDoVigia>("ide-vigia", (evento) => aoLote(evento.payload)),
  ligacoesObter: () => invoke<EstadoLigacoes>("ligacoes_obter"),
  ligacoesAplicar: (plano: Plano) =>
    invoke<EstadoLigacoes>("ligacoes_aplicar", { plano }),
  ligacoesLayout: (posicoes: Posicao[]) =>
    invoke<void>("ligacoes_layout", { posicoes }),
  mcpCatalog: () => invoke<ServidorCatalogo[]>("mcp_catalog"),
  mcpInstall: (id: string) => invoke<void>("mcp_install", { id }),
  mcpInstallCancel: (id: string) => invoke<boolean>("mcp_install_cancel", { id }),
  mcpUninstall: (id: string) => invoke<void>("mcp_uninstall", { id }),
  mcpServidorEstado: () => invoke<ServidorMcpEstado>("mcp_servidor_estado"),
  mcpServidorPublicar: () => invoke<ServidorMcpEstado>("mcp_servidor_publicar"),
  mcpServidorFechar: () => invoke<boolean>("mcp_servidor_fechar"),
  mcpServidorToken: () => invoke<string | null>("mcp_servidor_token"),
  ponteEstado: () => invoke<EstadoPonte>("ponte_estado"),
  pontePublicar: () => invoke<EstadoPonte>("ponte_publicar"),
  ponteFechar: () => invoke<boolean>("ponte_fechar"),
  ponteToken: () => invoke<string | null>("ponte_token"),
  canaisListar: () => invoke<CanalCartao[]>("canais_listar"),
  canaisSessoes: (id: string) => invoke<SessaoCanal[]>("canais_sessoes", { id }),
  canaisCriar: (id: string, nome: string, tipo: TipoCanal, instrucoes: string) =>
    invoke<CanalCartao>("canais_criar", { id, nome, tipo, instrucoes }),
  canaisRemover: (id: string) => invoke<void>("canais_remover", { id }),
  canaisDefinirInstrucoes: (id: string, texto: string) =>
    invoke<CanalCartao>("canais_definir_instrucoes", { id, texto }),
  canaisDefinirAtivo: (id: string, ativo: boolean) =>
    invoke<CanalCartao>("canais_definir_ativo", { id, ativo }),
  canaisVincularAgente: (id: string, agente: string | null) =>
    invoke<CanalCartao>("canais_vincular_agente", { id, agente }),
  canaisDefinirInstrucoesSessao: (canalId: string, chave: string, texto: string) =>
    invoke<SessaoCanal>("canais_definir_instrucoes_sessao", { canalId, chave, texto }),
  canaisEstado: () => invoke<EstadoCanais>("canais_estado"),
  canaisPublicar: (canalId: string) => invoke<WebhookCanal>("canais_publicar", { canalId }),
  canaisDerrubar: () => invoke<boolean>("canais_derrubar"),
  opencodeEstado: () => invoke<DescobertaOpencode>("opencode_estado"),
  opencodeServindo: () => invoke<ServindoOpencode | null>("opencode_servindo"),
  opencodeSaida: () => invoke<string[]>("opencode_saida"),
  opencodePreferencias: () => invoke<PreferenciasOpencode>("opencode_preferencias"),
  opencodeBracoEscolher: (braco: Braco) =>
    invoke<PreferenciasOpencode>("opencode_braco_escolher", { braco }),
  opencodeBinarioApontar: (caminho: string) =>
    invoke<DescobertaOpencode>("opencode_binario_apontar", { caminho }),
  opencodeCadeia: () => invoke<CadeiaOpencode>("opencode_cadeia"),
  opencodeInstalar: () => invoke<DescobertaOpencode>("opencode_instalar"),
  opencodeGarantir: () => invoke<GarantiaOpencode>("opencode_garantir"),
  opencodeAbrir: () => invoke<ServindoOpencode>("opencode_abrir"),
  opencodeFechar: () => invoke<boolean>("opencode_fechar"),
  opencodePerguntar: (texto: string) =>
    invoke<string>("opencode_perguntar", { texto }),
  fontePainel: () => invoke<PainelFontes>("fonte_painel"),
  fonteEscolher: (id: string) => invoke<PainelFontes>("fonte_escolher", { id }),
  fonteSalvar: (cadastro: FonteCadastro) =>
    invoke<PainelFontes>("fonte_salvar", { cadastro }),
  fonteRemover: (id: string) => invoke<PainelFontes>("fonte_remover", { id }),
  pluginListar: () => invoke<PluginColecao>("plugin_listar"),
  bancosListar: () => invoke<ConexaoBanco[]>("bancos_listar"),
  bancosSalvar: (conexao: ConexaoRegistro, senha: string | null) =>
    invoke<ConexaoBanco[]>("bancos_salvar", { conexao, senha }),
  bancosRemover: (id: string) => invoke<ConexaoBanco[]>("bancos_remover", { id }),
  bancosDescobrir: (conexao: ConexaoRegistro, senha: string | null) =>
    invoke<string[]>("bancos_descobrir", { conexao, senha }),
  definirIdioma: (id: string) => invoke<string>("set_locale", { id }),
  vozEstado: () => invoke<EstadoVoz>("voz_estado"),
  vozMedidor: () => invoke<MedidorVoz>("voz_medidor"),
  vozAjustar: (ajustes: AjustesVoz) =>
    invoke<AjustesVoz>("voz_ajustar", { ajustes }),
  vozFalar: (texto: string) => invoke<void>("voz_falar", { texto }),
  vozPrever: (texto: string, idVoz: string, sid: number, velocidade: number) =>
    invoke<void>("voz_prever", { texto, idVoz, sid, velocidade }),
  vozParar: () => invoke<void>("voz_parar"),
  vozOuvir: () => invoke<void>("voz_ouvir"),
  vozTranscrever: () => invoke<string>("voz_transcrever"),
  vozCancelarEscuta: () => invoke<void>("voz_cancelar_escuta"),
  vozBaixar: (id: string) => invoke<void>("voz_baixar", { id }),
  vozBaixarCancelar: (id: string) =>
    invoke<boolean>("voz_baixar_cancelar", { id }),
  vozApagar: (id: string) => invoke<void>("voz_apagar", { id }),
  ragEstado: () => invoke<EstadoMemoria>("rag_estado"),
  ragAjustar: (ajustes: AjustesMemoria) =>
    invoke<AjustesMemoria>("rag_ajustar", { ajustes }),
  ragIndexar: () => invoke<void>("rag_indexar"),
  ragIndexarCancelar: () => invoke<boolean>("rag_indexar_cancelar"),
  ragApagar: () => invoke<void>("rag_apagar"),
  memoriaBuscar: (consulta: string, trechos: number) =>
    invoke<RespostaMemoria>("memoria_buscar", { consulta, trechos }),
  memoriaAquecer: () => invoke<void>("memoria_aquecer"),
  /// A primeira tecla adianta também os pesos do conversa, não só os do codificador:
  /// o `void` não espera a carga, e o núcleo recusa quando não há o que adiantar.
  motorAquecer: () => invoke<void>("motor_aquecer"),
  /// A base de conhecimento: o censo da pasta `base/`, o que o índice lembra dela
  /// e as três mãos que mexem nela. Cada número dos retornos foi lido no disco ou
  /// no índice durante a própria chamada, então a tela não soma nada por conta.
  baseEstado: () => invoke<EstadoBase>("base_estado"),
  baseListar: () => invoke<ListaNotas>("base_listar"),
  /// `nota` ausente é o disco quem dá o id; `fixar` ausente continua a decisão
  /// que já estava na nota. Os dois são opcionais justamente para a tela não
  /// precisar reescrever o que não foi tocado.
  baseEscrever: (titulo: string, corpo: string, nota?: string, fixar?: boolean) =>
    invoke<Sincronizada>("base_escrever", { titulo, corpo, nota, fixar }),
  baseApagar: (id: string) => invoke<NotaRemovida>("base_apagar", { id }),
  baseFixar: (id: string, fixada: boolean) =>
    invoke<Sincronizada>("base_fixar", { id, fixada }),
  adaptadoresEstado: () =>
    invoke<EstadoAdaptadores>("adaptadores_estado"),
  adaptadoresAjustar: (ajustes: AjustesAdaptadores) =>
    invoke<EstadoAdaptadores>("adaptadores_ajustar", { ajustes }),
  adaptadorAdicionar: (caminho: string) =>
    invoke<EstadoAdaptadores>("adaptador_adicionar", { caminho }),
  adaptadorApagar: (caminho: string) =>
    invoke<EstadoAdaptadores>("adaptador_apagar", { caminho }),
  runtimeEstado: () => invoke<RuntimePacote[]>("runtime_estado"),
  runtimeVerificar: () => invoke<RuntimeVeredito[]>("runtime_verificar"),
  runtimeInstalar: (ids: string[]) => invoke<void>("runtime_instalar", { ids }),
  runtimeCancelar: () => invoke<void>("runtime_cancelar"),
  bancadaCasos: () => invoke<string[]>("bancada_casos"),
  bancadaRodar: () => invoke<void>("bancada_rodar"),
  bancadaParar: () => invoke<void>("bancada_cancelar"),
  redeEstado: () => invoke<EstadoRede>("rede_estado"),
  redeAjustar: (ativa: boolean) => invoke<EstadoRede>("rede_ajustar", { ativa }),
  agendaListar: () => invoke<PainelAgenda>("agenda_listar"),
  /// A tela cria pela mesma função que a ferramenta usa, com os mesmos nomes de
  /// argumento: uma validação só, uma régua só entre o que o modelo pode marcar e
  /// o que a pessoa marca a mão.
  agendaCriar: (
    titulo: string,
    emMinutos: number,
    recorrerMinutos: number | null,
    acao: string,
    texto: string,
  ) =>
    invoke<PainelAgenda>("agenda_criar", {
      titulo,
      emMinutos,
      recorrerMinutos,
      acao,
      texto,
    }),
  agendaCancelar: (id: string) => invoke<PainelAgenda>("agenda_cancelar", { id }),
  /// A folha de ações numa leitura só: as linhas do recorte, o tamanho da tabela
  /// inteira e a conferência da corrente. Separação em duas chamadas daria ao selo
  /// um instante diferente do da lista que ele descreve. Os nomes dos filtros são os
  /// mesmos da ferramenta — o que a tela corta é o que o modelo corta.
  acoesPainel: (recorte: RecorteAcoes = {}) =>
    invoke<PainelAcoes>("acoes_painel", {
      conector: recorte.conector ?? null,
      ferramenta: recorte.ferramenta ?? null,
      veredicto: recorte.veredicto ?? null,
      minutos: recorte.minutos ?? null,
      limite: recorte.limite ?? null,
    }),
  /// Agentes de fundo do registro persistente. A tela lista, pausa, retoma,
  /// para e remove; a criação continua sendo decisão do modelo.
  agentesListar: () => invoke<PainelAgentes>("agentes_listar"),
  agenteParar: (id: string) => invoke<PainelAgentes>("agente_parar", { id }),
  agentePausar: (id: string) => invoke<PainelAgentes>("agente_pausar", { id }),
  agenteRetomar: (id: string) => invoke<PainelAgentes>("agente_retomar", { id }),
  agenteRemover: (id: string) => invoke<PainelAgentes>("agente_remover", { id }),

  // Clipboard
  clipboardHistorico: () => invoke<ClipboardItem[]>("clipboard_historico"),
  clipboardFixar: (id: number) => invoke<boolean>("clipboard_fixar", { id }),
  clipboardRemover: (id: number) => invoke<boolean>("clipboard_remover", { id }),
  clipboardLimpar: () => invoke<void>("clipboard_limpar"),
  clipboardColar: (texto: string) => invoke<boolean>("clipboard_colar", { texto }),

  // System Utils
  sistemaInfo: () => invoke<InfoSistema>("sistema_info"),
  sistemaRede: () => invoke<InfoRede>("sistema_rede"),
  sistemaProcessos: () => invoke<ProcessoInfo[]>("sistema_processos"),
};

export function onVozEvent(
  handler: (event: VozEvento) => void,
): Promise<UnlistenFn> {
  return listen<VozEvento>("voz-evento", (event) => handler(event.payload));
}

export function onChatEvent(
  handler: (event: ChatEvent) => void,
): Promise<UnlistenFn> {
  return listen<ChatEvent>("chat-event", (event) => handler(event.payload));
}

export function onMcpEvent(
  handler: (event: McpEvent) => void,
): Promise<UnlistenFn> {
  return listen<McpEvent>("mcp-event", (event) => handler(event.payload));
}

export function onMcpLagged(
  handler: (missed: number) => void,
): Promise<UnlistenFn> {
  return listen<number>("mcp-events-lagged", (event) => handler(event.payload));
}

export function onModelEvent(
  handler: (event: ModelEvent) => void,
): Promise<UnlistenFn> {
  return listen<ModelEvent>("model-event", (event) => handler(event.payload));
}

/** As linhas do npm durante a instalação da rota, na mesma janela que as mostra. */
export function onOpencodeEvent(handler: (linha: string) => void): Promise<UnlistenFn> {
  return listen<string>("opencode-event", (event) => handler(event.payload));
}

/** As fases da garantia do opencode: procurar, instalar, pronto ou falhou. */
export function onOpencodeGarantia(
  handler: (fase: GarantiaOpencode) => void,
): Promise<UnlistenFn> {
  return listen<GarantiaOpencode>("opencode-garantia", (event) => handler(event.payload));
}

export function onServerEvent(
  handler: (event: ServerEvent) => void,
): Promise<UnlistenFn> {
  return listen<ServerEvent>("server-event", (event) => handler(event.payload));
}

export function onMemoriaEvent(
  handler: (event: MemoriaEvento) => void,
): Promise<UnlistenFn> {
  return listen<MemoriaEvento>("memoria-evento", (event) =>
    handler(event.payload),
  );
}

export function onRuntimeEvent(
  handler: (event: RuntimeEvento) => void,
): Promise<UnlistenFn> {
  return listen<RuntimeEvento>("runtime-evento", (event) =>
    handler(event.payload),
  );
}

export function onBancadaEvent(
  handler: (event: BancadaEvento) => void,
): Promise<UnlistenFn> {
  return listen<BancadaEvento>("bancada-evento", (event) =>
    handler(event.payload),
  );
}

export function onAgendaEvent(
  handler: (event: AgendaEvento) => void,
): Promise<UnlistenFn> {
  return listen<AgendaEvento>("agenda-evento", (event) =>
    handler(event.payload),
  );
}

export function onAgenteEvent(
  handler: (event: AgenteEvento) => void,
): Promise<UnlistenFn> {
  return listen<AgenteEvento>("agente-evento", (event) =>
    handler(event.payload),
  );
}

export function onTarefaEvent(
  handler: (event: TarefaEvento) => void,
): Promise<UnlistenFn> {
  return listen<TarefaEvento>("tarefa-evento", (event) =>
    handler(event.payload),
  );
}

export function message(error: unknown): string {
  if (typeof error === "string") return error;
  // Um `Error` serializa para "{}": a faixa de falha mostraria um objeto vazio
  // em vez do motivo real. A mensagem dele é o que a pessoa precisa ler.
  if (error instanceof Error) return error.message;
  return JSON.stringify(error);
}