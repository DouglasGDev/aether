import { Component, lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Dispatch, ReactNode, SetStateAction } from "react";
import { AppMenu, type Marca } from "./components/AppMenu";
import { type TelaAjuste } from "./lib/telas";
import { AbrirNaIde } from "./lib/ide";
import { FaixaOpencode } from "./components/FaixaOpencode";
import { CommandPalette, type PaletteItem } from "./components/CommandPalette";
import { ApprovalCard } from "./components/ApprovalCard";
import { ArgumentForm } from "./components/ArgumentForm";
import { Chats } from "./components/Chats";
import { ConnectorNodes } from "./components/ConnectorNodes";
import { Conversation, emptyTurn, turnsDe, type Turn } from "./components/Conversation";
import { Core, type CorePhase } from "./components/Core";
import type { Disparo } from "./components/GrafoNeural";
import { Icon } from "./components/Icon";
import { IntentBar, type AnexoChat } from "./components/IntentBar";
import { ResultCard } from "./components/ResultCard";
import { TrustDial } from "./components/TrustDial";
import { api, message, onAgendaEvent, onAgenteEvent, onBancadaEvent, onChatEvent, onMcpEvent, onMcpLagged, onTarefaEvent, onVozEvent } from "./lib/api";
import { listaDeAtalhos, resolverAtalho, type Mencao } from "./lib/atalhos";
import { toolTitle } from "./lib/display";
import { useIdioma } from "./lib/i18n";
import type {
  AgendaEvento,
  AgenteEvento,
  AgentMode,
  ContextoIde,
  AjustesGeracao,
  BancadaEvento,
  BancadaRodada,
  CallToolResult,
  ChatEvent,
  Conferencia,
  ConexaoBanco,
  Connector,
  EstadoConversas,
  EstadoRede,
  EstadoVoz,
  GrantedFolder,
  McpEvent,
  MedidorVoz,
  PendingApproval,
  RuntimePacote,
  PainelAgentes,
  PainelTarefas,
  TarefaEvento,
  ToolInfo,
  VozEvento,
} from "./lib/types";

/// Rota e dialogs por import dinâmico: nada aqui é pintado no primeiro quadro,
/// e o que só aparece num clique não precisa estar no arquivo que o aplicativo
/// lê ao abrir. Os componentes são exports nomeados, então `lazy` recebe o
/// adaptador que devolve o `default` — o chunk continua sendo o módulo próprio.
const GrafoNeural = lazy(() =>
  import("./components/GrafoNeural").then((m) => ({ default: m.GrafoNeural })),
);
const Ide = lazy(() =>
  import("./components/Ide").then((m) => ({ default: m.Ide })),
);
const AdaptadoresDialog = lazy(() =>
  import("./components/AdaptadoresDialog").then((m) => ({ default: m.AdaptadoresDialog })),
);
const AgendaDialog = lazy(() =>
  import("./components/AgendaDialog").then((m) => ({ default: m.AgendaDialog })),
);
const AcoesDialog = lazy(() =>
  import("./components/AcoesDialog").then((m) => ({ default: m.AcoesDialog })),
);
const AgentesDialog = lazy(() =>
  import("./components/AgentesDialog").then((m) => ({ default: m.AgentesDialog })),
);
const BancadaDialog = lazy(() =>
  import("./components/BancadaDialog").then((m) => ({ default: m.BancadaDialog })),
);
const BancosDialog = lazy(() =>
  import("./components/BancosDialog").then((m) => ({ default: m.BancosDialog })),
);
const BaseDialog = lazy(() =>
  import("./components/BaseDialog").then((m) => ({ default: m.BaseDialog })),
);
const CanaisDialog = lazy(() =>
  import("./components/CanaisDialog").then((m) => ({ default: m.CanaisDialog })),
);
/// Como toda tela do menu: a janela se baixa quando alguém a pede. A lista de
/// ferramentas vive só aqui, então não paga o peso do chunk de entrada.
const FerramentasDialog = lazy(() =>
  import("./components/FerramentasDialog").then((m) => ({ default: m.FerramentasDialog })),
);
const GeracaoDialog = lazy(() =>
  import("./components/GeracaoDialog").then((m) => ({ default: m.GeracaoDialog })),
);
const IdiomaDialog = lazy(() =>
  import("./components/IdiomaDialog").then((m) => ({ default: m.IdiomaDialog })),
);
const MemoriaDialog = lazy(() =>
  import("./components/MemoriaDialog").then((m) => ({ default: m.MemoriaDialog })),
);
const ModelManager = lazy(() =>
  import("./components/ModelManager").then((m) => ({ default: m.ModelManager })),
);
const PastasDialog = lazy(() =>
  import("./components/PastasDialog").then((m) => ({ default: m.PastasDialog })),
);
const RedeDialog = lazy(() =>
  import("./components/RedeDialog").then((m) => ({ default: m.RedeDialog })),
);
const RuntimeDialog = lazy(() =>
  import("./components/RuntimeDialog").then((m) => ({ default: m.RuntimeDialog })),
);
const ServerDialog = lazy(() =>
  import("./components/ServerDialog").then((m) => ({ default: m.ServerDialog })),
);
const VozDialog = lazy(() =>
  import("./components/VozDialog").then((m) => ({ default: m.VozDialog })),
);
const ClipboardDialog = lazy(() =>
  import("./components/ClipboardDialog").then((m) => ({ default: m.ClipboardDialog })),
);
const SystemPanel = lazy(() =>
  import("./components/SystemPanel").then((m) => ({ default: m.SystemPanel })),
);
const QuickLinksDialog = lazy(() =>
  import("./components/QuickLinksDialog").then((m) => ({ default: m.QuickLinksDialog })),
);
const FloatingMode = lazy(() =>
  import("./components/FloatingMode").then((m) => ({ default: m.FloatingMode })),
);
const DevToolsDialog = lazy(() =>
  import("./components/DevToolsDialog").then((m) => ({ default: m.DevToolsDialog })),
);
const SnippetsDialog = lazy(() =>
  import("./components/SnippetsDialog").then((m) => ({ default: m.SnippetsDialog })),
);
const TimerDialog = lazy(() =>
  import("./components/TimerDialog").then((m) => ({ default: m.TimerDialog })),
);
const VisionDialog = lazy(() =>
  import("./components/VisionDialog").then((m) => ({ default: m.VisionDialog })),
);

/// `Chats` é a folha que o item de performance pede memoizada, mas o arquivo é
/// de outro front e editá-lo abriria conflito. O `memo` entra aqui, no import,
/// sem tocar no componente: as props todas já vêm de estado ou de callbacks
/// estáveis, então é o wrapper que falta para o `memo` pegar.
const ChatsMemo = memo(Chats);

const SEM_MEDIDOR: MedidorVoz = { falando: false, ouvindo: false, nivel: 0 };

const SEM_RODADA: BancadaRodada = { resultados: {}, andando: false, atual: null, modelo: null };

interface TurnoEmCurso {
  sequencia: number;
  chave: string;
  turnId: number | null;
  conversationId: string | null;
}

/// Import dinâmico é leitura de disco: se o chunk não vier, o throw do React
/// desmontaria a árvore inteira e a tela ficaria branca no meio de um turno. A
/// borda devolve o motivo real na barra de falha que o aplicativo já usa.
class FronteiraDeCarregamento extends Component<
  { children: ReactNode },
  { erro: string | null }
> {
  state: { erro: string | null } = { erro: null };

  static getDerivedStateFromError(cause: unknown) {
    return { erro: message(cause) };
  }

  render() {
    if (this.state.erro !== null) {
      return (
        <div className="stage-alertas">
          <div className="fault-bar" role="alert">
            <Icon name="warning" />
            <span>{this.state.erro}</span>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

export default function App() {
  const { id: idioma, t } = useIdioma();
  const [connectors, setConnectors] = useState<Connector[]>([]);
  const [connected, setConnected] = useState<string[]>([]);
  const [mode, setMode] = useState<AgentMode | null>(null);
  const [pending, setPending] = useState<PendingApproval[]>([]);
  const [requests, setRequests] = useState<Record<string, Record<string, unknown>>>({});
  const [capabilities, setCapabilities] = useState<ToolInfo[]>([]);
  const [pastas, setPastas] = useState<GrantedFolder[]>([]);
  const [concedidas, setConcedidas] = useState<string[]>([]);
  /// As conexões de banco cadastradas, para o `@` saber nomear o que as
  /// ferramentas de consulta já sabem abrir. Não entram no refresh geral: o
  /// cadastro muda num só lugar — a folha de bancos — e é ali que ele é relido.
  const [bancos, setBancos] = useState<ConexaoBanco[]>([]);

  const [query, setQuery] = useState("");
  /// Sobe a cada Ctrl+Alt+I do editor: a barra de pedido pega o foco.
  const [focoPedido, setFocoPedido] = useState(0);
  /// Os pesos do codificador da memória levam ~3 s para levantar, e os do modelo de
  /// conversa levam muito mais: 15 483 ms para um 9B na placa desta máquina, e o primeiro
  /// turno depois de a folga devolvê-la respondeu uma palavra em 18 239 ms. A primeira
  /// tecla adianta as duas cargas para o tempo de digitar; apagar o campo rearma, e o
  /// núcleo recusa o que não é trabalho adiantável — aquecimento em curso, turno na
  /// placa, ou uma fonte que responde de fora.
  const aquecido = useRef(false);
  const digitarPedido = useCallback((texto: string) => {
    setQuery(texto);
    if (texto.trim() !== "" && !aquecido.current) {
      aquecido.current = true;
      void api.memoriaAquecer();
      void api.motorAquecer();
    }
  }, []);
  // Campo vazio por qualquer caminho — envio, atalho, apagar na mão — devolve a
  // barra à primeira tecla: é ela que chama o aquecimento da frase seguinte.
  useEffect(() => {
    if (query.trim() === "") aquecido.current = false;
  }, [query]);
  /// O que a IDE mostra agora. Ref e não estado: muda a cada tecla do editor, e
  /// só é lido no instante do envio.
  const contextoIde = useRef<ContextoIde | null>(null);
  const definirContextoIde = useCallback((contexto: ContextoIde | null) => {
    contextoIde.current = contexto;
  }, []);
  const [pedidoIde, setPedidoIde] = useState<{ caminho: string; n: number } | null>(null);
  const [anexos, setAnexos] = useState<AnexoChat[]>([]);
  const [processandoAnexos, setProcessandoAnexos] = useState(false);
  const [chosen, setChosen] = useState<ToolInfo | null>(null);
  const [result, setResult] = useState<CallToolResult | null>(null);
  const [resultTitle, setResultTitle] = useState("");

  const [calling, setCalling] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showServers, setShowServers] = useState(false);
  /// A lista de ferramentas que antes abria a folha da conversa. Ela saiu de lá: no
  /// começo dela a tela é do que se diz, e o que se pode chamar vem pelo menu.
  const [showFerramentas, setShowFerramentas] = useState(false);
  const [showGeracao, setShowGeracao] = useState(false);
  const [showModels, setShowModels] = useState(false);
  const [showPastas, setShowPastas] = useState(false);
  const [showMemoria, setShowMemoria] = useState(false);
  const [showBase, setShowBase] = useState(false);
  const [showAjuste, setShowAjuste] = useState(false);
  const [showIdioma, setShowIdioma] = useState(false);
  const [showVoz, setShowVoz] = useState(false);
  const [showRuntime, setShowRuntime] = useState(false);
  const [showBancada, setShowBancada] = useState(false);
  const [showRede, setShowRede] = useState(false);
  const [showAgenda, setShowAgenda] = useState(false);
  const [showAcoes, setShowAcoes] = useState(false);
  /// O selo da folha de ações, lido na abertura e actualizado enquanto a tela está
  /// aberta. Uma corrente rompida é a única coisa desta casa que a pessoa precisa
  /// ver antes de abrir a folha que ela descreve.
  const [selo, setSelo] = useState<Conferencia | null>(null);
  const [showAgentes, setShowAgentes] = useState(false);
  /// A folha dos canais de fora. Fica ao lado da dos agentes porque é ela que liga um
  /// agente a cada sessão de entrada — as duas telas são metades da mesma decisão.
  const [showCanais, setShowCanais] = useState(false);
  /// A linha da rodada na conversa. Ocultar não apaga a medição: a folha continua
  /// com os mesmos números, e a próxima rodada faz a linha voltar sozinha.
  const [rodadaOculta, setRodadaOculta] = useState(false);
  const [showBancos, setShowBancos] = useState(false);
  const [showPalette, setShowPalette] = useState(false);
  const [showClipboard, setShowClipboard] = useState(false);
  const [showSystem, setShowSystem] = useState(false);
  const [showQuickLinks, setShowQuickLinks] = useState(false);
  const [showDevTools, setShowDevTools] = useState(false);
  const [showSnippets, setShowSnippets] = useState(false);
  const [showTimer, setShowTimer] = useState(false);
  const [showVision, setShowVision] = useState(false);
  const [flutuante, setFlutuante] = useState(false);
  /// A rodada da bancada mora aqui, não no dialog. A folha é desmontada quando
  /// fecha, e com ela sumia o que cada caso mediu — reabrir era obrigatório
  /// rodar tudo de novo contra a placa. Pior: o núcleo continua correndo depois
  /// de a folha fechar, e sem ouvinte aqui os resultados caiam no vazio.
  const [bancadaCasos, setBancadaCasos] = useState<string[]>([]);
  const [bancada, setBancada] = useState<BancadaRodada>(SEM_RODADA);
  const [bancadaErro, setBancadaErro] = useState<string | null>(null);
  /// O runtime nativo nas pastas do carregador. Incompleto é o estado de um PC
  /// novo: os pesos baixam e a inferência não abre porque a DLL não está lá.
  const [runtime, setRuntime] = useState<RuntimePacote[]>([]);
  /// Se a porta de saída está ligada. `null` é "ainda não se sabe", nunca
  /// "desligada": o ponto do menu não acende sobre uma suposição.
  const [rede, setRede] = useState<EstadoRede | null>(null);
  const [talking, setTalking] = useState(false);
  /// A fila de tarefas: o que a pessoa mandou correr depois. A faixa lê o
  /// painel do núcleo, que os eventos dizem quando mudou.
  const [tarefas, setTarefas] = useState<PainelTarefas>({ pendentes: [], correndo: null });
  /// O bando de fundo, lido do registro do aplicativo e reescrito a cada evento do
  /// canal. Aqui e não dentro da folha: o ponto do menu precisa acender com a
  /// folha fechada, e o efeito de uma volta na conversa se vê na conversa.
  const [agentes, setAgentes] = useState<PainelAgentes>({ itens: [] });
  const [loaded, setLoaded] = useState<string | null>(null);
  /// Quem responde o turno: `local`, `opencode` ou o id de um cadastrado. Lido do
  /// mesmo snapshot que diz o modelo em memória, porque a escolha mora no núcleo.
  const [fonte, setFonte] = useState<string>("local");
  /// As conversas salvas e qual delas está no buffer vivo. A lista vem do índice
  /// no disco: um turno grava a conversa e a lista relê título, data e contagem.
  const [chats, setChats] = useState<EstadoConversas>({ ativa: null, conversas: [] });
  const [showChats, setShowChats] = useState(true);

  /// O palco é o orbe, o grafo ou a IDE — e nunca uma folha por cima da
  /// conversa: a barra de pedido e o histórico ficam ao lado dos três, porque
  /// ligar um fio, abrir um arquivo e perguntar sobre ele é a mesma tarefa.
  /// Chama-se `ide` e não `bancada` porque a bancada deste app já tem dono: é a
  /// folha de medição que roda os casos (`bancada.titulo`).
  const [palco, setPalco] = useState<"orbe" | "grafo" | "ide">("orbe");
  const abrirNaIde = useCallback((caminho: string) => {
    setPalco("ide");
    setPedidoIde((anterior) => ({ caminho, n: (anterior?.n ?? 0) + 1 }));
  }, []);
  /// Qual sinapse disparou no turno em curso, keyed pelo nome qualificado que o
  /// núcleo cobra — a mesma identidade que o fio tem no desenho.
  const [disparos, setDisparos] = useState<Record<string, Disparo>>({});
  const [ajustes, setAjustes] = useState<AjustesGeracao | null>(null);
  /// Algum adaptador está sobre os pesos agora. É o que acende o botão do ajuste
  /// fino — a escolha gravada não acende nada, porque escolha não é execução.
  const [ajustado, setAjustado] = useState(false);

  const [voz, setVoz] = useState<EstadoVoz | null>(null);
  const [medidor, setMedidor] = useState<MedidorVoz>(SEM_MEDIDOR);
  const [transcrevendo, setTranscrevendo] = useState(false);
  const [execucoesChat, setExecucoesChat] = useState<
    Record<string, "processando" | "concluido" | "erro" | "interrompido">
  >({});
  const [chatVista, setChatVista] = useState<string | null>(null);
  const conversaVista = useRef<string | null>(null);
  const turnosPorConversa = useRef(new Map<string, Turn[]>());
  const [turns, setTurnsAtual] = useState<Turn[]>([]);
  const turnosVisiveis = useRef<Turn[]>([]);
  const setTurns = useCallback<Dispatch<SetStateAction<Turn[]>>>(
    (update) => {
      setTurnsAtual((current) => {
        const next = typeof update === "function" ? update(current) : update;
        turnosVisiveis.current = next;
        if (conversaVista.current !== null) {
          turnosPorConversa.current.set(conversaVista.current, next);
        }
        return next;
      });
    },
    [],
  );

  // O ouvinte da conversa é montado uma vez e vive mais que qualquer troca de
  // catálogo: ele resolve a ferramenta por aqui, não por um valor capturado.
  const ferramentas = useRef<Map<string, ToolInfo>>(new Map());
  const conversaVisivel = useRef<string | null>(null);
  const turnoEmCurso = useRef<TurnoEmCurso | null>(null);
  const ultimoTurno = useRef(0);
  const submissao = useRef(0);
  const aberturaPedido = useRef(0);
  /// Parar solta a pintura na hora, mas outro envio só começa quando o
  /// `chatSend` anterior assenta. Sem isto, um `started` atrasado do turno
  /// cancelado ainda poderia vincular o próximo turno.
  const submissaoPendente = useRef<number | null>(null);
  const parando = useRef(false);
  /// O rascunho do turno em curso: o texto e os anexos exatamente como estavam antes de
  /// enviar, marcados pela sequência do envio. O Parar devolve isto à barra, porque o turno
  /// que não aconteceu não tem o direito de levar o que a pessoa digitou — e a sequência é
  /// o que impede um texto velho de voltar quando o turno parado é de outra origem, como a
  /// dobra, que abre turno sem pedido nenhum.
  const rascunhoDoTurno = useRef<{ sequencia: number; texto: string; anexos: AnexoChat[] } | null>(null);
  /// Só uma operação de conversa por vez. O objeto é o token da operação: o
  /// `finally` de um pedido antigo não pode liberar o de um pedido novo.
  const operacaoConversa = useRef<object | null>({});

  const atualizarTurnosConversa = useCallback(
    (id: string, update: (current: Turn[]) => Turn[]) => {
      const current = turnosPorConversa.current.get(id);
      if (current !== undefined) {
        const next = update(current);
        turnosPorConversa.current.set(id, next);
        if (conversaVista.current === id) setTurns(next);
      } else if (conversaVista.current === id) {
        setTurns((visiveis) => {
          const next = update(visiveis);
          turnosPorConversa.current.set(id, next);
          return next;
        });
      }
    },
    [setTurns],
  );

  const atualizarAssistente = useCallback(
    (id: string, chave: string, update: (turn: Turn) => Turn) => {
      atualizarTurnosConversa(id, (current) => {
        const indice = current.findIndex(
          (turn) => turn.role === "assistant" && turn.chave === chave,
        );
        if (indice < 0) return current;
        return [
          ...current.slice(0, indice),
          update(current[indice]),
          ...current.slice(indice + 1),
        ];
      });
    },
    [atualizarTurnosConversa],
  );

  /// Cada evento MCP e cada fim de turno dispara um refresh concorrente: sem
  /// ordem, um snapshot mais antigo e mais lento atropela `pending`/`connected`/
  /// `chats` mais novos. Só o último pedido iniciado tem o direito de escrever.
  const refreshPedido = useRef(0);

  const refresh = useCallback(async () => {
    const token = ++refreshPedido.current;
    try {
      const [
        nextConnectors,
        nextConnected,
        nextMode,
        nextPending,
        nextTools,
        nextAi,
        nextAjuste,
        nextPastas,
        nextConcedidas,
        nextChats,
      ] = await Promise.all([
          api.listConnectors(),
          api.connectedConnectors(),
          api.permissionMode(),
          api.pendingApprovals(),
          api.allTools(),
          api.aiStatus(),
          api.adaptadoresEstado(),
          api.grantedFolders(),
          api.sessionGrants(),
          api.conversasListar(),
        ]);
      // Um pedido mais novo já começou: este snapshot é velho e não escreve.
      if (token !== refreshPedido.current) return;
      setConnectors(nextConnectors);
      setConnected(nextConnected);
      setMode(nextMode);
      setPending(nextPending);
      /// `requests` só existe para segurar os argumentos que o evento
      /// `approvalRequested` trouxe e que o `pending_approvals` não devolve.
      /// O pedido morre no núcleo — resolvido, expirado ou derrubado com o
      /// conector — então o snapshot que manda o cartão ir embora é também o
      /// que manda a entrada ir junto: sem isto o mapa cresceria uma chave por
      /// aprovação da vida inteira do processo. A poda é aqui, e não no clique
      /// de resolver, porque só o refresh conhece todas as formas de morrer.
      setRequests((current) => {
        const vivos = new Set(nextPending.map((entrada) => entrada.id));
        const proximo: Record<string, Record<string, unknown>> = {};
        for (const [id, args] of Object.entries(current)) {
          if (vivos.has(id)) proximo[id] = args;
        }
        // Nenhuma chave fora: devolve o objeto atual para não reacender render.
        return Object.keys(proximo).length === Object.keys(current).length
          ? current
          : proximo;
      });
      setCapabilities(nextTools);
      setPastas(nextPastas);
      setConcedidas(nextConcedidas);
      setLoaded(nextAi.loaded);
      setFonte(nextAi.fonte);
      setAjustes(nextAi.ajustes);
      setRuntime(nextAi.runtime);
      setAjustado(nextAjuste.itens.some((item) => item.aplicada));
      /// O snapshot renova a lista, mas não escolhe outra conversa. A identidade
      /// vem do turno vinculado ou da última escolha explícita da tela; assim um
      /// pedido lento não troca `chats.ativa` por um estado anterior do disco.
      setChats((current) => {
        const ativa = turnoEmCurso.current?.conversationId ?? conversaVisivel.current ?? current.ativa;
        return nextChats.ativa === ativa ? nextChats : { ...nextChats, ativa };
      });
      ferramentas.current = new Map(nextTools.map((tool) => [tool.qualifiedName, tool]));
    } catch (cause) {
      // A falha de um pedido já superado não é a falha do estado atual: um
      // refresh mais novo pode ter sucedido depois deste ter falhado.
      if (token !== refreshPedido.current) return;
      setError(message(cause));
    }
  }, []);

  /// O estado da voz relê o disco dos modelos, então é pedido quando a voz muda
  /// de mãos — um comando, um download que chega, um turno que falou — e não a
  /// cada quadro; o que anda a cada quadro é só o pulso, em `pulsar`.
  const refreshVoz = useCallback(async () => {
    try {
      setVoz(await api.vozEstado());
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  /// O cadastro de bancos é lido uma vez na abertura e de novo quando a folha
  /// fecha: é o único lugar onde ele muda, e o `@` tem de nomear o que existe.
  const atualizarBancos = useCallback(async () => {
    try {
      setBancos(await api.bancosListar());
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  useEffect(() => {
    void atualizarBancos();
  }, [atualizarBancos]);

  /// A escolha da porta de saída mora num arquivo do núcleo, e a tela só a lê:
  /// um estado próprio no `App` seria o segundo interruptor que o
  /// `CONTRIBUTING.md` proíbe. Muda de valor em um clique, e em mais nada.
  const refreshRede = useCallback(async () => {
    try {
      setRede(await api.redeEstado());
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  useEffect(() => {
    void refreshRede();
  }, [refreshRede]);

  // Trocar o idioma remonta o catálogo no núcleo: os nomes que voltam daqui já
  // vêm na língua nova, e os cartões se redrawem com eles.
  useEffect(() => {
    void refresh();
    void refreshVoz();
  }, [refresh, refreshVoz, idioma]);

  const pulsar = useCallback(async () => {
    try {
      setMedidor(await api.vozMedidor());
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  /// O medidor de voz é um IPC de leitura, e ele só serve para desenhar o pulso.
  /// A regra do relógio tem três andares, e o critério é sempre o mesmo — existe
  /// um medidor a mostrar?
  ///   • `falando`/`ouvindo`: 250 ms, porque aí a barra e o orbe mostram o nível a
  ///     cada quadro e um pulso lento seria o medidor mentindo;
  ///   • ocioso armado (folha de voz aberta ou auto-falar ligado, sem áudio):
  ///     1000 ms, só para não perder o instante em que a fala começa sozinha;
  ///   • janela oculta: parado. Não há o que mostrar, e nenhuma das duas
  ///     perguntas faz sentido contra um WebView que ninguém está vendo.
  /// `visibilitychange` reacende o efeito quando a aba volta; o `interval` é
  /// desmontado no cleanup, então fechar a folha de voz também desliga.
  const vivo =
    medidor.falando ||
    medidor.ouvindo ||
    showVoz ||
    voz?.ajustes.autoFalar === true;
  const [aparecendo, setAparecendo] = useState(
    typeof document === "undefined" ? true : document.visibilityState === "visible",
  );
  useEffect(() => {
    const marcar = () =>
      setAparecendo(document.visibilityState === "visible");
    document.addEventListener("visibilitychange", marcar);
    return () => document.removeEventListener("visibilitychange", marcar);
  }, []);

  // Ctrl+K abre a Command Palette de qualquer lugar do app.
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      // Quem já gastou a tecla manda: o Ctrl+Alt+seta do editor é *adicionar
      // cursor acima/abaixo*, e o mesmo gesto aqui mosaico a janela — sem esta
      // linha os dois aconteciam ao mesmo tempo.
      if (e.defaultPrevented) return;
      if ((e.ctrlKey || e.metaKey) && e.key === "k") {
        e.preventDefault();
        setShowPalette((v) => !v);
      }
      // Ctrl+Shift+F alterna modo flutuante
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === "F") {
        e.preventDefault();
        toggleFlutuante();
      }
      // Ctrl+Alt+Setas: window tiling
      if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey) {
        const posMap: Record<string, "left" | "right" | "top" | "bottom"> = {
          ArrowLeft: "left", ArrowRight: "right", ArrowUp: "top", ArrowDown: "bottom",
        };
        const pos = posMap[e.key];
        if (pos) {
          e.preventDefault();
          void import("./lib/windowManager").then((m) => m.tileWindow(pos));
        }
      }
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  }, []);

  // Toggle do modo flutuante: redimensiona a janela e ativa always-on-top.
  const toggleFlutuante = useCallback(async () => {
    const { ativarModoFlutuante, desativarModoFlutuante } = await import("./components/FloatingMode");
    setFlutuante((prev) => {
      const next = !prev;
      if (next) {
        void ativarModoFlutuante();
      } else {
        void desativarModoFlutuante();
      }
      return next;
    });
  }, []);

  // Global shortcut do Tauri (Ctrl+Space) também abre a palette.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    import("@tauri-apps/api/event").then((mod) => {
      mod.listen("global-shortcut", () => {
        setShowPalette((v) => !v);
      }).then((fn) => { unlisten = fn; });
    });
    return () => { unlisten?.(); };
  }, []);
  useEffect(() => {
    if (!vivo || !aparecendo) return;
    const cadencia = medidor.falando || medidor.ouvindo ? 250 : 1000;
    void pulsar();
    const relogio = setInterval(() => void pulsar(), cadencia);
    return () => clearInterval(relogio);
  }, [vivo, aparecendo, medidor.falando, medidor.ouvindo, pulsar]);

  // O download de um modelo de voz termina por evento, não por consulta: a
  // lista de discos precisa voltar a ser lida quando ele chega ou falha.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: VozEvento) => {
      if (event.type === "falhou" && !showVoz) setError(event.erro);
      if (
        event.type === "concluiu" ||
        event.type === "cancelou" ||
        event.type === "falhou"
      )
        void refreshVoz();
    };
    void onVozEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refreshVoz, showVoz]);

  // Ao abrir, a conversa ativa volta do disco: o histórico sobreviveu à janela
  // fechada, e o núcleo põe o arquivo no buffer vivo antes do primeiro pedido.
  useEffect(() => {
    let cancelled = false;
    const operacao = {};
    operacaoConversa.current = operacao;
    void (async () => {
      try {
        const estado = await api.conversasListar();
        if (cancelled || operacaoConversa.current !== operacao) return;
        // A lista é publicada pelo que o disco respondeu, antes de abrir a ativa:
        // se aquele um arquivo estiver ilegível a janela ainda tem de mostrar as
        // outras conversas. Perder a lista inteira seria dizer "você não tem
        // conversas" quando a verdade é "não consegui abrir esta".
        setChats(estado);
        conversaVisivel.current = estado.ativa;
        conversaVista.current = estado.ativa;
        setChatVista(estado.ativa);
        const historico =
          estado.ativa !== null ? await api.conversaAbrir(estado.ativa) : [];
        if (cancelled || operacaoConversa.current !== operacao) return;
        setTurns(turnsDe(historico));
      } catch (cause) {
        if (!cancelled && operacaoConversa.current === operacao) {
          setError(message(cause));
        }
      } finally {
        if (operacaoConversa.current === operacao) operacaoConversa.current = null;
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: ChatEvent) => {
      /// Um `started` chegado depois de Parar não desenha nada, mas ainda
      /// precisa entrar no piso dos IDs para não ser reutilizado no turno novo.
      if (event.type === "started" && turnoEmCurso.current === null) {
        ultimoTurno.current = Math.max(ultimoTurno.current, event.turnId);
        return;
      }
      const ativo = turnoEmCurso.current;
      if (ativo === null) return;
      /// Nenhum evento anterior a `started` identifica o turno. O primeiro e
      /// único `started` aceito faz a ligação; os demais já não podem rebindá-lo.
      if (event.type === "started") {
        if (ativo.turnId !== null || event.turnId <= ultimoTurno.current) return;
        if (ativo.conversationId !== null && event.conversationId !== ativo.conversationId) {
          return;
        }
        if (
          conversaVisivel.current !== null &&
          event.conversationId !== conversaVisivel.current
        ) {
          return;
        }
        ativo.turnId = event.turnId;
        ativo.conversationId = event.conversationId;
        ultimoTurno.current = Math.max(ultimoTurno.current, event.turnId);
        conversaVisivel.current = event.conversationId;
        const rascunho = turnosPorConversa.current.get(`turno:${ativo.chave}`);
        if (rascunho !== undefined) {
          turnosPorConversa.current.set(event.conversationId, rascunho);
          turnosPorConversa.current.delete(`turno:${ativo.chave}`);
        } else if (conversaVista.current === null) {
          turnosPorConversa.current.set(event.conversationId, turnosVisiveis.current);
        }
        if (conversaVista.current === null) {
          conversaVista.current = event.conversationId;
          setChatVista(event.conversationId);
          setTurns(turnosPorConversa.current.get(event.conversationId) ?? []);
        }
        setExecucoesChat((current) => ({
          ...current,
          [event.conversationId]: "processando",
        }));
        setChats((current) =>
          current.ativa === event.conversationId
            ? current
            : { ...current, ativa: event.conversationId },
        );
        return;
      }
      if (ativo.turnId === null || ativo.conversationId === null) return;
      if (event.turnId !== ativo.turnId || event.conversationId !== ativo.conversationId) {
        return;
      }
      if (conversaVisivel.current !== null && event.conversationId !== conversaVisivel.current) {
        return;
      }

      // O pulso do fio vem do mesmo evento que preenche o cartão da ferramenta:
      // o grafo não tem uma segunda fonte de verdade para inventar.
      if (event.type === "toolCall" || event.type === "toolResult") {
        const chave = event.name;
        setDisparos((atual) => ({
          ...atual,
          [chave]: {
            emCurso: event.type === "toolCall",
            ok: event.type === "toolResult" ? event.ok : undefined,
            ms: event.type === "toolResult" ? event.ms : undefined,
            n: (atual[chave]?.n ?? 0) + 1,
          },
        }));
      }
      // A injeção automática não é um pedido do modelo, mas é o mesmo fio do
      // grafo que a autoriza: por isso o pulso sai na mesma sinapse, com o
      // tempo medido na busca e nunca com um disparo inventado.
      if (event.type === "memoria") {
        setDisparos((atual) => ({
          ...atual,
          [event.ferramenta]: {
            emCurso: false,
            ok: true,
            ms: event.ms,
            n: (atual[event.ferramenta]?.n ?? 0) + 1,
          },
        }));
      }
      atualizarTurnosConversa(event.conversationId, (current) => {
        const indice = current.findIndex(
          (turn) => turn.role === "assistant" && turn.chave === ativo.chave,
        );
        if (indice < 0) return current;
        const turn: Turn = { ...current[indice] };
        switch (event.type) {
          case "choice":
            turn.choice = event.choice;
            turn.loading = null;
            break;
          case "loading":
            // Vazio é o turno dizendo que o carregamento acabou. Sem isto, um braço
            // que não emite `choice` — o plugin do manifesto — deixaria o rótulo na
            // tela até o último token, dizendo que carrega um modelo enquanto o
            // filho já está falando.
            turn.loading = event.model || null;
            break;
          case "thinking":
            turn.thinking += event.text;
            break;
          case "delta":
            turn.text += event.text;
            break;
          case "replace":
            turn.text = event.text;
            break;
          case "resumo":
            turn.resumo = {
              texto: event.texto,
              mensagens: event.mensagens,
              descartadas: event.descartadas,
            };
            break;
          case "escalada":
            turn.escalada = {
              quem: event.quem,
              motivo: event.motivo,
              texto: event.texto,
              erro: event.erro,
              ms: event.ms,
            };
            break;
          case "memoria":
            turn.memoria = {
              type: "memoria",
              consulta: event.consulta,
              achados: event.achados.map((achado) => ({
                caminho: achado.arquivo,
                nome: achado.nome,
                linha: achado.linha,
                texto: achado.texto,
                pontuacao: achado.pontuacao,
                origem: achado.origem,
                fonte: achado.fonte,
                quando: achado.quando,
              })),
              modo: event.modo,
              total: event.total,
              truncado: event.total > event.achados.length,
            };
            break;
          case "toolCall":
            turn.tools = [
              ...turn.tools,
              { name: event.name, info: ferramentas.current.get(event.name) },
            ];
            break;
          case "toolResult": {
            const tools = [...turn.tools];
            for (let at = tools.length - 1; at >= 0; at -= 1) {
              if (tools[at].name === event.name && tools[at].ok === undefined) {
                tools[at] = {
                  ...tools[at],
                  ok: event.ok,
                  text: event.text,
                  vista: event.vista,
                };
                break;
              }
            }
            turn.tools = tools;
            break;
          }
          case "done":
            turn.text = event.text;
            turn.medicao = event.medicao;
            turn.loading = null;
            turn.streaming = false;
            break;
        }
        return [
          ...current.slice(0, indice),
          turn,
          ...current.slice(indice + 1),
        ];
      });
    };
    void onChatEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [atualizarTurnosConversa, setTurns]);

  useEffect(() => {
    void api
      .bancadaCasos()
      .then(setBancadaCasos)
      .catch((cause) => setBancadaErro(message(cause)));
  }, []);

  /// A conferência que o menu mostra antes de qualquer folha abrir: uma linha só,
  /// porque o que vale aqui é o `corrente`, não a lista. Um erro de leitura deixa o
  /// selo em `null` — o ponto do menu é a ausência dele, e não um verde inventado.
  useEffect(() => {
    void api
      .acoesPainel({ limite: 1 })
      .then((painel) => setSelo(painel.corrente))
      .catch(() => setSelo(null));
  }, []);

  /// O ouvido fica aqui, vivo enquanto o aplicativo existe. A folha é só o
  /// desenho: fechar a bancada no meio de uma rodada não desliga mais o
  /// ouvinte, então o que o núcleo medir depois continua chegando.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: BancadaEvento) => {
      setBancada((atual) => {
        switch (event.type) {
          case "iniciou":
            return { resultados: {}, andando: true, atual: null, modelo: event.modelo };
          case "caso":
            return { ...atual, atual: event.id };
          case "resultado":
            return {
              ...atual,
              atual: null,
              resultados: { ...atual.resultados, [event.id]: event },
            };
        }
      });
    };
    void onBancadaEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const rodarBancada = useCallback(async () => {
    setBancadaErro(null);
    setRodadaOculta(false);
    try {
      await api.bancadaRodar();
    } catch (cause) {
      setBancadaErro(message(cause));
    } finally {
      setBancada((atual) => ({ ...atual, andando: false, atual: null }));
    }
  }, []);

  const pararBancada = useCallback(async () => {
    try {
      await api.bancadaParar();
    } catch (cause) {
      setBancadaErro(message(cause));
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlistenEvent: (() => void) | undefined;
    let unlistenLagged: (() => void) | undefined;
    const handle = (event: McpEvent) => {
      if (event.type === "approvalRequested") {
        const args = event.request.arguments;
        setRequests((current) => ({
          ...current,
          [event.request.id]:
            args !== null && typeof args === "object" && !Array.isArray(args)
              ? (args as Record<string, unknown>)
              : {},
        }));
      }
      void refresh();
    };
    void onMcpEvent(handle).then((unlisten) => {
      if (cancelled) unlisten();
      else unlistenEvent = unlisten;
    });
    void onMcpLagged(() => void refresh()).then((unlisten) => {
      if (cancelled) unlisten();
      else unlistenLagged = unlisten;
    });
    return () => {
      cancelled = true;
      unlistenEvent?.();
      unlistenLagged?.();
    };
  }, [refresh]);

  const phase: CorePhase =
    error !== null
      ? "fault"
      : pending.length > 0
        ? "awaiting"
        : calling || talking
          ? "working"
          : medidor.ouvindo
            ? "listening"
            : query.trim() !== ""
              ? "listening"
              : connected.length > 0 || loaded !== null
                ? "ready"
                : "dormant";


  /// O `/compactar` da barra: um turno sem pedido. A bolha não tem texto porque o
  /// modelo não respondeu a nada — o que ela mostra é o resumo que a dobra
  /// escreveu, pelo mesmo evento e pela mesma identidade que o turno usa quando a
  /// janela aperta. Por isso o Parar vale aqui também.
  const compactarAgora = useCallback(async () => {
    if (
      talking ||
      parando.current ||
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null ||
      operacaoConversa.current !== null
    ) {
      return;
    }
    setError(null);
    /// A dobra não é um pedido: não tem o direito de limpar a caixa. Quando ela vem do
    /// atalho digitado, quem apaga o texto é o próprio atalho; quando vem do cartão, o
    /// rascunho da pessoa fica onde estava.
    const assistente = { ...emptyTurn("assistant"), streaming: true };
    const conversaDoTurno = conversaVisivel.current;
    const sequencia = ++submissao.current;
    submissaoPendente.current = sequencia;
    turnoEmCurso.current = {
      sequencia,
      chave: assistente.chave,
      turnId: null,
      conversationId: conversaVisivel.current,
    };
    setTurns((current) => [...current, assistente]);
    if (conversaDoTurno !== null) {
      setExecucoesChat((current) => ({
        ...current,
        [conversaDoTurno]: "processando",
      }));
    }
    setTalking(true);
    try {
      const dobra = await api.chatCompactar();
      if (sequencia !== submissao.current || turnoEmCurso.current?.sequencia !== sequencia) {
        return;
      }
      ultimoTurno.current = Math.max(ultimoTurno.current, dobra.turnId);
      setExecucoesChat((current) => ({
        ...current,
        [dobra.conversa]: "concluido",
      }));
      /// O evento já pintou a folha; isto assenta a mesma bolha quando o `started`
      /// atrasado não chegou (conversa aberta por outro caminho, evento perdido).
      atualizarAssistente(dobra.conversa, assistente.chave, (turn) => ({
        ...turn,
        resumo: { texto: dobra.texto, mensagens: dobra.lidas, descartadas: dobra.descartadas },
        loading: null,
        streaming: false,
      }));
    } catch (cause) {
      if (sequencia !== submissao.current || turnoEmCurso.current?.sequencia !== sequencia) {
        return;
      }
      setError(message(cause));
      const id = turnoEmCurso.current.conversationId ?? conversaDoTurno;
      if (id !== null) {
        setExecucoesChat((current) => ({ ...current, [id]: "erro" }));
        atualizarTurnosConversa(id, (current) => {
          const indice = current.findIndex((turn) => turn.chave === assistente.chave);
          if (indice < 0) return current;
          const settled = { ...current[indice], loading: null, streaming: false };
          return settled.resumo === null
            ? [...current.slice(0, indice), ...current.slice(indice + 1)]
            : [...current.slice(0, indice), settled, ...current.slice(indice + 1)];
        });
      }
    } finally {
      if (sequencia === submissao.current && turnoEmCurso.current?.sequencia === sequencia) {
        turnoEmCurso.current = null;
        setTalking(false);
      }
      if (submissaoPendente.current === sequencia) {
        submissaoPendente.current = null;
      }
      await refresh();
    }
  }, [atualizarAssistente, atualizarTurnosConversa, refresh, talking]);

  /// Devolve à barra o rascunho do turno que não aconteceu. O Parar e o erro do envio
  /// são os dois caminhos em que o pedido volta a ser palavra digitada em vez de linha
  /// de registro — o núcleo desfaz a mensagem dele no mesmo instante, e seria a pessoa
  /// perder o texto duas vezes. O que já está escrito na caixa manda: nada por cima.
  const devolverRascunho = useCallback((sequencia?: number) => {
    const rascunho = rascunhoDoTurno.current;
    if (rascunho === null) return;
    if (sequencia !== undefined && rascunho.sequencia !== sequencia) return;
    rascunhoDoTurno.current = null;
    setQuery((atual) => (atual.trim() === "" ? rascunho.texto : atual));
    setAnexos((atual) => (atual.length === 0 ? rascunho.anexos : atual));
  }, []);

  const cancelTalk = useCallback(async () => {
    if (parando.current || operacaoConversa.current !== null) return;
    parando.current = true;
    const ativo = turnoEmCurso.current;
    /// Invalida a submissão antes de qualquer await: o resultado antigo não pode
    /// reabrir a UI nem escrever no assistente novo enquanto o cancelamento voa.
    submissao.current += 1;
    turnoEmCurso.current = null;
    setTalking(false);
    if (ativo !== null) devolverRascunho(ativo.sequencia);
    if (ativo !== null) {
      const id = ativo.conversationId ?? conversaVisivel.current;
      if (id !== null) {
        setExecucoesChat((current) => ({ ...current, [id]: "interrompido" }));
      }
      if (id !== null) atualizarAssistente(id, ativo.chave, (turn) => ({
        ...turn,
        loading: null,
        streaming: false,
        tools: turn.tools.map((tool) =>
          tool.ok === undefined
            ? {
                ...tool,
                ok: false,
                cancelado: true,
                text: t("erros.pedidoCancelado"),
              }
            : tool,
        ),
      }));
    }
    setDisparos((atual) => {
      const proximo = { ...atual };
      for (const [chave, disparo] of Object.entries(proximo)) {
        if (disparo.emCurso) proximo[chave] = { ...disparo, emCurso: false, ok: false };
      }
      return proximo;
    });
    try {
      await api.chatCancel();
    } catch (cause) {
      setError(message(cause));
    } finally {
      parando.current = false;
      await refresh();
    }
  }, [atualizarAssistente, refresh, t, devolverRascunho]);

  const resetTalk = useCallback(async () => {
    if (
      parando.current ||
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null ||
      operacaoConversa.current !== null
    ) {
      return;
    }
    const operacao = {};
    operacaoConversa.current = operacao;
    setError(null);
    submissao.current += 1;
    turnoEmCurso.current = null;
    setTalking(false);
    try {
      const id = conversaVista.current;
      if (id !== null && id !== conversaVisivel.current) {
        const historico = await api.conversaAbrir(id);
        if (operacaoConversa.current !== operacao) return;
        conversaVisivel.current = id;
        setChats((current) => ({ ...current, ativa: id }));
        setTurns(turnsDe(historico));
      }
      await api.chatReset();
      if (operacaoConversa.current !== operacao) return;
      setTurns([]);
      if (id !== null) {
        turnosPorConversa.current.set(id, []);
        setExecucoesChat((current) => {
          const next = { ...current };
          delete next[id];
          return next;
        });
      }
      await refresh();
    } catch (cause) {
      if (operacaoConversa.current === operacao) setError(message(cause));
    } finally {
      if (operacaoConversa.current === operacao) operacaoConversa.current = null;
    }
  }, [refresh]);

  const novaConversa = useCallback(async () => {
    if (parando.current || operacaoConversa.current !== null) return;
    const emCurso =
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null;
    if (emCurso) {
      const operacao = {};
      operacaoConversa.current = operacao;
      try {
        const ficha = await api.conversaCriarEmFundo();
        if (operacaoConversa.current !== operacao) return;
        setChats((current) => ({
          ...current,
          conversas: [
            ficha,
            ...current.conversas.filter((conversa) => conversa.id !== ficha.id),
          ],
        }));
        conversaVista.current = ficha.id;
        setChatVista(ficha.id);
        setTurns([]);
        setResult(null);
        setChosen(null);
      } catch (cause) {
        if (operacaoConversa.current === operacao) setError(message(cause));
      } finally {
        if (operacaoConversa.current === operacao) operacaoConversa.current = null;
      }
      return;
    }
    const operacao = {};
    operacaoConversa.current = operacao;
    setError(null);
    submissao.current += 1;
    turnoEmCurso.current = null;
    try {
      const estado = await api.conversaNova();
      if (operacaoConversa.current !== operacao) return;
      conversaVisivel.current = estado.ativa;
      conversaVista.current = estado.ativa;
      setChatVista(estado.ativa);
      setChats(estado);
      setTurns([]);
      setResult(null);
      setChosen(null);
    } catch (cause) {
      if (operacaoConversa.current === operacao) setError(message(cause));
    } finally {
      if (operacaoConversa.current === operacao) operacaoConversa.current = null;
    }
  }, []);

  const abrirConversa = useCallback(async (id: string) => {
    if (id === conversaVista.current) return;
    const anterior = conversaVista.current;
    if (anterior !== null) {
      turnosPorConversa.current.set(anterior, turnosVisiveis.current);
    } else if (turnoEmCurso.current !== null) {
      turnosPorConversa.current.set(
        `turno:${turnoEmCurso.current.chave}`,
        turnosVisiveis.current,
      );
    }
    const emCurso =
      talking ||
      parando.current ||
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null;
    if (emCurso) {
      const pedido = ++aberturaPedido.current;
      try {
        const historico =
          execucoesChat[id] === "processando"
            ? null
            : await api.conversaLer(id);
        if (pedido !== aberturaPedido.current) return;
        conversaVista.current = id;
        setChatVista(id);
        const salvo = turnosPorConversa.current.get(id);
        setTurns(
          execucoesChat[id] === "processando" && salvo !== undefined
            ? salvo
            : turnsDe(historico ?? []),
        );
        setResult(null);
        setChosen(null);
      } catch (cause) {
        if (pedido === aberturaPedido.current) setError(message(cause));
      }
      return;
    }
    if (operacaoConversa.current !== null) return;
    aberturaPedido.current += 1;
    const operacao = {};
    operacaoConversa.current = operacao;
    setError(null);
    submissao.current += 1;
    turnoEmCurso.current = null;
    try {
      const historico = await api.conversaAbrir(id);
      if (operacaoConversa.current !== operacao) return;
      const estado = await api.conversasListar();
      if (operacaoConversa.current !== operacao) return;
      conversaVisivel.current = estado.ativa ?? id;
      conversaVista.current = id;
      setChatVista(id);
      setTurns(turnsDe(historico));
      setResult(null);
      setChosen(null);
      setChats(estado);
    } catch (cause) {
      if (operacaoConversa.current === operacao) setError(message(cause));
    } finally {
      if (operacaoConversa.current === operacao) operacaoConversa.current = null;
    }
  }, [execucoesChat, setTurns, talking]);

  const renomearConversa = useCallback(async (id: string, titulo: string) => {
    setError(null);
    try {
      await api.conversaRenomear(id, titulo);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  const apagarConversa = useCallback(async (id: string) => {
    if (
      talking ||
      parando.current ||
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null ||
      operacaoConversa.current !== null
    ) {
      return;
    }
    const operacao = {};
    operacaoConversa.current = operacao;
    setError(null);
    const eraVista = conversaVista.current === id;
    submissao.current += 1;
    turnoEmCurso.current = null;
    try {
      const estado = await api.conversaApagar(id);
      if (operacaoConversa.current !== operacao) return;
      conversaVisivel.current = estado.ativa;
      setChats(estado);
      turnosPorConversa.current.delete(id);
      setExecucoesChat((current) => {
        const next = { ...current };
        delete next[id];
        return next;
      });
      if (eraVista) {
        conversaVista.current = estado.ativa;
        setChatVista(estado.ativa);
        const historico =
          estado.ativa !== null ? await api.conversaLer(estado.ativa) : [];
        if (operacaoConversa.current !== operacao) return;
        setTurns(turnsDe(historico));
      }
    } catch (cause) {
      if (operacaoConversa.current === operacao) setError(message(cause));
    } finally {
      if (operacaoConversa.current === operacao) operacaoConversa.current = null;
    }
  }, []);

  /// O turno que a agenda dispara não passa por esta janela: ele nasce no
  /// relógio do núcleo, com outra identidade, e a conversa viva descarta eventos
  /// de turno que não lançou. O que chega aqui é o aviso de que terminou — e a
  /// leitura do arquivo é o que põe o par novo na tela.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: AgendaEvento) => {
      if (cancelled || event.type !== "turno" || !event.ok) return;
      // A conversa que a pessoa está vendo ganha o par novo lido do disco; as
      // outras só precisam aparecer na lista com o título certo. Os guardas de
      // turno em curso são do próprio `abrirConversa`.
      if (event.conversa === conversaVisivel.current) void abrirConversa(event.conversa);
      else void refresh();
    };
    void onAgendaEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [abrirConversa, refresh]);

  /// A fila de tarefas é ouvida, não consultada: cada evento diz que a lista
  /// mudou, e a leitura vem do núcleo — o mesmo acordo do refresh. O fim de
  /// uma tarefa põe o par novo na conversa pelo mesmo caminho da agenda: os
  /// `chat-event` do turno que esta janela não lançou são descartados, e é a
  /// leitura do arquivo que pinta a resposta. A falha de uma tarefa que correu
  /// noutra conversa não some: o motivo é o mesmo que o turno teria dito.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: TarefaEvento) => {
      if (cancelled) return;
      void api.tarefasListar().then((painel) => {
        if (!cancelled) setTarefas(painel);
      });
      if (event.type !== "concluida") return;
      if (event.conversa === conversaVisivel.current) {
        void abrirConversa(event.conversa);
      }
      if (!event.ok) setError(event.erro);
    };
    void api.tarefasListar().then((painel) => {
      if (!cancelled) setTarefas(painel);
    });
    void onTarefaEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [abrirConversa]);

  /// O bando de fundo é ouvido pelo mesmo acordo da fila de tarefas: a ficha muda
  /// de estado no núcleo e cada volta escreve num arquivo de conversa que esta
  /// janela não lançou — o `chat-event` dele é descartado, e só a leitura do
  /// disco põe o par novo na tela. `aviso` é a conversa do pai: o turno que
  /// conta o resultado do agente também nasce fora da barra.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const recarregar = (conversa: string) => {
      if (conversa === conversaVisivel.current) void abrirConversa(conversa);
      else void refresh();
    };
    const handle = (event: AgenteEvento) => {
      if (cancelled) return;
      void api.agentesListar().then((painel) => {
        if (!cancelled) setAgentes(painel);
      });
      if (event.type === "criada") {
        // A conversa do agente acabou de nascer: ela entra na lista, e o arquivo
        // ainda vazio não tem nada para reler na tela.
        void refresh();
        return;
      }
      if (event.type === "volta") {
        if (!event.ok) setError(event.erro);
        else recarregar(event.conversa);
        return;
      }
      if (event.type === "aviso") recarregar(event.conversa);
    };
    void api.agentesListar().then((painel) => {
      if (!cancelled) setAgentes(painel);
    });
    void onAgenteEvent(handle).then((un) => {
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [abrirConversa, refresh]);

  /// Abre o microfone; a transcrição vem depois, no segundo clique.
  const startMic = useCallback(async () => {
    setError(null);
    try {
      await api.vozOuvir();
      await pulsar();
    } catch (cause) {
      setError(message(cause));
    }
  }, [pulsar]);

  /// Solta o microfone e traz o texto. O Whisper roda na máquina e leva mais
  /// tempo que um clique: a barra fica sabendo que está transcrevendo.
  const stopMic = useCallback(async () => {
    setTranscrevendo(true);
    setError(null);
    try {
      setQuery(await api.vozTranscrever());
    } catch (cause) {
      setError(message(cause));
    } finally {
      setTranscrevendo(false);
      await Promise.all([pulsar(), refreshVoz()]);
    }
  }, [pulsar, refreshVoz]);

  /// Botão solto em cancelamento: o áudio vai fora e o microfone fecha.
  const discardMic = useCallback(async () => {
    setError(null);
    try {
      await api.vozCancelarEscuta();
    } catch (cause) {
      setError(message(cause));
    } finally {
      await pulsar();
    }
  }, [pulsar]);

  const pick = useCallback((tool: ToolInfo) => {
    setError(null);
    setResult(null);
    setChosen(tool);
  }, []);

  const run = useCallback(async (tool: ToolInfo, args: Record<string, unknown>) => {
    setCalling(true);
    setError(null);
    setResult(null);
    try {
      const outcome = await api.callTool(tool.qualifiedName, args);
      setResult(outcome);
      setResultTitle(toolTitle(tool));
      setChosen(null);
      setQuery("");
      await refresh();
    } catch (cause) {
      setError(message(cause));
      setChosen(null);
    } finally {
      setCalling(false);
    }
  }, [refresh]);

  const toggleConnector = useCallback(async (id: string) => {
    setBusy(id);
    setError(null);
    try {
      if (connected.includes(id)) await api.disconnectConnector(id);
      else await api.connectConnector(id);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    } finally {
      setBusy(null);
    }
  }, [connected, refresh]);

  const removeConnector = useCallback(async (id: string) => {
    setError(null);
    try {
      await api.removeConnector(id);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  const changeMode = useCallback(async (next: AgentMode) => {
    setError(null);
    try {
      await api.setPermissionMode(next);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  const resolveApproval = useCallback(async (id: string, approved: boolean) => {
    setError(null);
    try {
      await api.resolveApproval(id, approved);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  /// Confiar na sessão é a aprovação deste pedido e o fim das perguntas para
  /// este servidor até a conversa recomeçar.
  const trustSession = useCallback(async (approvalId: string, connectorId: string) => {
    setError(null);
    try {
      await api.grantSession(connectorId);
      await api.resolveApproval(approvalId, true);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  const revokeSession = useCallback(async (id: string) => {
    setError(null);
    try {
      await api.revokeSession(id);
      await refresh();
    } catch (cause) {
      setError(message(cause));
    }
  }, [refresh]);

  const approval = pending[0] ?? null;

  /// O microfone só aparece com a voz disponível e um modelo de escuta escolhido
  /// e baixado: sem os dois, a barra é só texto, como sempre foi.
  const escuta =
    voz !== null &&
    voz.disponivel &&
    voz.ajustes.modeloEscuta !== "" &&
    voz.modelos.some(
      (modelo) => modelo.id === voz.ajustes.modeloEscuta && modelo.baixado,
    );

  /// Um pacote incompleto é o PC novo sem DLL: a faixa leva direto ao
  /// instalador, em vez de deixar o erro do carregador ser a única pista.
  const runtimeFalta = runtime.some((pacote) => !pacote.completo);

  /// O que está valendo agora, levado ao menu para que o estado não suma junto
  /// com os botões que mostravam cada ajuste na barra. Memoizado porque o
  /// `AppMenu` é uma folha: um Record novo a cada passe desfaria o `memo` dele
  /// por nada — e é o mesmo Record que a barra já não pinta mais.
  const marcasMenu = useMemo<Partial<Record<TelaAjuste, Marca>>>(() => {
    const marcas: Partial<Record<TelaAjuste, Marca>> = {};
    if (runtimeFalta) marcas.runtime = "aviso";
    // A porta ligada se vê do lado de fora da folha: fechar o sheet não apaga o
    // que está valendo, e o interruptor é justamente o que este ponto conta.
    if (rede?.ativa === true) marcas.rede = "ligada";
    // Quem responde fora da placa é estado, não detalhe da folha: fechar o sheet
    // não devolve o turno para a GPU, e a pessoa precisa saber disso daqui.
    if (fonte !== "local") marcas.servidores = "ligada";
    if (medidor.falando) marcas.voz = "pulso";
    if (ajustado) marcas.ajuste = "ligada";
    if (
      ajustes !== null &&
      (ajustes.modelo !== "" || ajustes.pensamento || ajustes.semente !== 0)
    )
      marcas.geracao = "ligada";
    // A bancada também se vê daqui: uma rodada em curso continuava correndo sem
    // ninguém olhando, e uma reprovada some quando a folha fecha.
    if (bancada.andando) marcas.bancada = "pulso";
    else if (
      Object.values(bancada.resultados).some((r) => r.estado === "reprovado")
    )
      marcas.bancada = "aviso";
    // O bando também se vê daqui: uma volta em curso é a placa ocupada com um
    // trabalho que entrou por conversa, não pela barra, e fechar a folha não
    // apaga o que continua rodando.
    if (agentes.itens.some((a) => a.estado === "correndo")) marcas.agentes = "pulso";
    else if (agentes.itens.some((a) => a.estado === "fila")) marcas.agentes = "ligada";
    // A folha se vê do lado de fora dela: uma corrente rompida não pode esperar a
    // pessoa abrir a tela que ela descreve para então ser anunciada.
    if (selo !== null && (selo.estado === "rompida" || selo.falhas > 0))
      marcas.acoes = "aviso";
    return marcas;
  }, [runtimeFalta, rede?.ativa, fonte, medidor.falando, ajustado, ajustes, bancada, agentes, selo]);

  /// Uma linha por tela: o Record completo é o que impede o menu de anunciar
  /// uma porta que o app não abre. É a mesma mão que o atalho da barra aperta.
  const abrirAjuste = useCallback((tela: TelaAjuste) => {
    const aberturas: Record<TelaAjuste, () => void> = {
      modelos: () => setShowModels(true),
      runtime: () => setShowRuntime(true),
      geracao: () => setShowGeracao(true),
      ajuste: () => setShowAjuste(true),
      canais: () => setShowCanais(true),
      servidores: () => setShowServers(true),
      ferramentas: () => setShowFerramentas(true),
      bancos: () => setShowBancos(true),
      rede: () => setShowRede(true),
      pastas: () => setShowPastas(true),
      memoria: () => setShowMemoria(true),
      base: () => setShowBase(true),
      voz: () => setShowVoz(true),
      idioma: () => setShowIdioma(true),
      agenda: () => setShowAgenda(true),
      agentes: () => setShowAgentes(true),
      acoes: () => setShowAcoes(true),
      bancada: () => setShowBancada(true),
    };
    aberturas[tela]();
  }, []);

  /// O que `/` da barra sabe fazer. Só portas que já existem: a lista não abre
  /// caminho novo, e por isso ela não tem estado nenhum para divergir.
  const atalhos = useMemo(
    () =>
      listaDeAtalhos({
        abrir: abrirAjuste,
        grafico: () => setPalco("grafo"),
        rodarBancada: () => void rodarBancada(),
        pararBancada: () => void pararBancada(),
        compactar: () => void compactarAgora(),
      }),
    [abrirAjuste, rodarBancada, pararBancada, compactarAgora],
  );

  /// A tarefa não reserva slot nem prende a barra: entra na fila e volta por
  /// evento, com o par gravado na conversa pelo mesmo turno do chat. A barra
  /// continua livre para quem quer seguir usando o aplicativo.
  const enviarTarefa = useCallback(async () => {
    const trimmed = query.trim();
    if (trimmed === "") return;
    setError(null);
    setQuery("");
    try {
      await api.chatTarefa(trimmed);
    } catch (cause) {
      setError(message(cause));
    }
  }, [query]);

  /// Parar a corrente é o mesmo `chat_cancel` da barra: um turno por vez
  /// significa que o turno ativo é o da tarefa, e um segundo cancelador seria
  /// um segundo acordo sobre quem solta o slot.
  const pararTarefa = useCallback(async () => {
    try {
      await api.chatCancel();
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  const removerTarefa = useCallback(async (id: string) => {
    try {
      setTarefas(await api.tarefaRemover(id));
    } catch (cause) {
      setError(message(cause));
    }
  }, []);

  async function anexarArquivos(files: FileList | null) {
    if (!files || processandoAnexos) return;
    setProcessandoAnexos(true);
    setError(null);
    try {
      for (const file of Array.from(files)) {
        if (file.size > 10 * 1024 * 1024) {
          setError(t("anexos.arquivoGrande", { nome: file.name }));
          continue;
        }
        const extensao = file.name.split(".").pop()?.toLowerCase() ?? "";
        const imagem = file.type.startsWith("image/") ||
          ["png", "jpg", "jpeg", "webp"].includes(extensao);
        const id = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
        if (imagem) {
          try {
            const bitmap = await createImageBitmap(file);
            const escala = Math.min(1, 2048 / Math.max(bitmap.width, bitmap.height));
            const canvas = document.createElement("canvas");
            canvas.width = Math.max(1, Math.round(bitmap.width * escala));
            canvas.height = Math.max(1, Math.round(bitmap.height * escala));
            const context = canvas.getContext("2d");
            if (!context) throw new Error(t("anexos.imagemInvalida"));
            context.fillStyle = "#fff";
            context.fillRect(0, 0, canvas.width, canvas.height);
            context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
            bitmap.close();
            const dataUrl = canvas.toDataURL("image/png");
            const dados = dataUrl.slice(dataUrl.indexOf(",") + 1);
            const onlineDataUrl = canvas.toDataURL("image/jpeg", 0.85);
            const onlineDados = onlineDataUrl.slice(onlineDataUrl.indexOf(",") + 1);
            let texto = "";
            try {
              texto = await api.imagemOcr(dados);
            } catch (cause) {
              setError(message(cause));
            }
            setAnexos((current) => [...current, {
              id,
              nome: file.name,
              tipo: "imagem",
              mime: "image/jpeg",
              conteudo: texto,
              truncado: texto.length >= 100_000,
              imagemLocal: dados,
              imagem: onlineDados,
            }]);
          } catch (cause) {
            setError(message(cause));
          }
          continue;
        }
        if (!["txt", "md", "csv", "json", "html", "xml", "yaml", "yml", "toml", "log", "js", "jsx", "ts", "tsx", "rs", "py", "css", "sql"].includes(extensao)) {
          setError(t("anexos.formatoNaoSuportado", { nome: file.name }));
          continue;
        }
        try {
          const conteudo = await file.text();
          const truncado = conteudo.length > 100_000;
          setAnexos((current) => [...current, {
            id,
            nome: file.name,
            tipo: "texto",
            mime: file.type || "text/plain",
            conteudo: conteudo.slice(0, 100_000),
            truncado,
          }]);
        } catch (cause) {
          setError(message(cause));
        }
      }
    } finally {
      setProcessandoAnexos(false);
    }
  }

  async function descreverAnexoOnline(id: string) {
    const anexo = anexos.find((item) => item.id === id);
    if (!anexo?.imagem || anexo.processandoOnline) return;
    setError(null);
    setAnexos((current) => current.map((item) =>
      item.id === id ? { ...item, processandoOnline: true } : item,
    ));
    try {
      const descricaoOnline = await api.visaoDescrever(
        anexo.imagem,
        anexo.mime,
        query.trim(),
      );
      setAnexos((current) => current.map((item) =>
        item.id === id ? { ...item, descricaoOnline } : item,
      ));
    } catch (cause) {
      setError(message(cause));
    } finally {
      setAnexos((current) => current.map((item) =>
        item.id === id ? { ...item, processandoOnline: false } : item,
      ));
    }
  }

  /// O envio mora depois de `atalhos` porque é ali que ele resolve o atalho
  /// escrito por inteiro — `atalhos` é um `const`, então a ordem é a que o
  /// closures respeitam. A barra pertence ao `App` por fora: o texto sobe a cada
  /// tecla e é daqui que ele volta quando um atalho é aceito ou enviado.
  async function submitQuery() {
    const trimmed = query.trim();
    const prompt = trimmed || (anexos.length > 0 ? t("anexos.pedidoPadrao") : "");
    if (
      prompt === "" ||
      processandoAnexos ||
      anexos.some((anexo) => anexo.processandoOnline) ||
      talking ||
      parando.current ||
      submissaoPendente.current !== null ||
      turnoEmCurso.current !== null ||
      operacaoConversa.current !== null
    ) {
      return;
    }
    /// Um atalho escrito por inteiro é uma ação, não um pedido: Enter sem
    /// escolher na folha dispara o mesmo que a folha dispararia.
    const atalho =
      trimmed === "" || anexos.length > 0
        ? null
        : resolverAtalho(atalhos, trimmed);
    if (atalho !== null) {
      setQuery("");
      atalho.onDisparar();
      return;
    }
    let conversaAlvo = conversaVista.current;
    if (conversaAlvo !== null && conversaAlvo !== conversaVisivel.current) {
      const operacao = {};
      operacaoConversa.current = operacao;
      setTalking(true);
      try {
        while (
          conversaAlvo !== null &&
          conversaAlvo !== conversaVisivel.current
        ) {
          const id: string = conversaAlvo;
          const historico = await api.conversaAbrir(id);
          if (operacaoConversa.current !== operacao) return;
          conversaVisivel.current = id;
          setChats((current) => ({ ...current, ativa: id }));
          if (conversaVista.current === id) {
            const salvo = turnosPorConversa.current.get(id);
            setTurns(salvo ?? turnsDe(historico));
          }
          conversaAlvo = conversaVista.current;
        }
      } catch (cause) {
        if (operacaoConversa.current === operacao) setError(message(cause));
        return;
      } finally {
        if (operacaoConversa.current === operacao) {
          operacaoConversa.current = null;
          setTalking(false);
        }
      }
    }
    const conversaDoPedido = conversaVisivel.current;
    setError(null);
    let descricaoVisualLocal = "";
    const anexosParaVisaoLocal = anexos.filter(
      (anexo) =>
        anexo.tipo === "imagem" &&
        anexo.imagemLocal !== undefined &&
        !anexo.descricaoOnline,
    );
    const imagensLocais = anexosParaVisaoLocal.flatMap((anexo) =>
      anexo.imagemLocal ? [anexo.imagemLocal] : [],
    );
    if (imagensLocais.length > 0) {
      try {
        setProcessandoAnexos(true);
        const modeloVisual = await api.visionModelStatus();
        if (modeloVisual.complete) {
          descricaoVisualLocal = await api.visionLocalDescrever(
            imagensLocais,
            `${prompt}\nAnexos na ordem enviada: ${anexosParaVisaoLocal
              .map((anexo, indice) => `${indice + 1}. ${anexo.nome}`)
              .join("; ")}`,
          );
        }
      } catch (cause) {
        setError(message(cause));
        return;
      } finally {
        setProcessandoAnexos(false);
      }
    }
    if (
      conversaVista.current !== conversaDoPedido ||
      conversaVisivel.current !== conversaDoPedido
    ) {
      setError(t("anexos.conversaMudou"));
      return;
    }
    setResult(null);
    setChosen(null);
    const contextoAnexos = anexos.map((anexo) => {
      const texto = [
        anexo.conteudo && `${t("anexos.textoExtraido")}:\n${anexo.conteudo}`,
        anexo.descricaoOnline && `${t("anexos.descricaoOnline")}:\n${anexo.descricaoOnline}`,
        anexo.truncado && t("anexos.textoTruncado"),
        anexo.tipo === "imagem" &&
          !anexo.conteudo &&
          !anexo.descricaoOnline &&
          !descricaoVisualLocal &&
          t("anexos.semTexto"),
      ].filter(Boolean).join("\n\n");
      return `\n\n[${t("anexos.anexo")}: ${anexo.nome}]${texto ? `\n${texto}` : ""}`;
    }).join("");
    const mensagemComAnexos = `${prompt}${contextoAnexos}${
      descricaoVisualLocal
        ? `\n\n[${t("anexos.descricaoLocal")}]\n${descricaoVisualLocal}`
        : ""
    }`;
    setQuery("");
    setAnexos([]);
    const usuario = { ...emptyTurn("user"), text: mensagemComAnexos };
    const assistente = { ...emptyTurn("assistant"), streaming: true };
    const sequencia = ++submissao.current;
    /// O rascunho é marcado pela sequência deste envio: é por ela que o Parar sabe se o
    /// texto devolvido é do turno que acabou de ser cortado ou de um envio que já virou
    /// conversa — `query` e `anexos` aqui ainda são os valores de antes do corte.
    rascunhoDoTurno.current = { sequencia, texto: query, anexos };
    submissaoPendente.current = sequencia;
    turnoEmCurso.current = {
      sequencia,
      chave: assistente.chave,
      turnId: null,
      conversationId: conversaVisivel.current,
    };
    setTurns((current) => [...current, usuario, assistente]);
    if (conversaVisivel.current !== null) {
      const id = conversaVisivel.current;
      setExecucoesChat((current) => ({
        ...current,
        [id]: "processando",
      }));
    }
    setTalking(true);
    try {
      // A IDE zera este ref ao desmontar: fora do palco dela, nada vai junto.
      const outcome = await api.chatSend(mensagemComAnexos, contextoIde.current);
      if (sequencia !== submissao.current || turnoEmCurso.current?.sequencia !== sequencia) {
        return;
      }
      ultimoTurno.current = Math.max(ultimoTurno.current, outcome.turnId);
      /// O turno aconteceu: o rascunho deixou de ser palavra digitada e virou
      /// conversa, e um Parar daqui pra frente não tem o que devolver daquele envio.
      rascunhoDoTurno.current = null;
      const id = turnoEmCurso.current.conversationId ?? conversaVisivel.current;
      if (id !== null) {
        setExecucoesChat((current) => ({ ...current, [id]: "concluido" }));
      }
      if (id !== null) atualizarAssistente(id, assistente.chave, (turn) => ({
        ...turn,
        text: outcome.text,
        thinking: outcome.thinking,
        medicao: outcome.medicao,
        loading: null,
        streaming: false,
      }));
    } catch (cause) {
      if (sequencia !== submissao.current || turnoEmCurso.current?.sequencia !== sequencia) {
        return;
      }
      setError(message(cause));
      /// A casa respondeu com erro, então o turno não aconteceu — e o núcleo já tirou a
      /// linha dele do registro (`desfazer_pedido`). O pedido volta para a caixa em vez
      /// de morrer com a barra de falha: é dali que a pessoa conserta o motivo e reenvia.
      devolverRascunho(sequencia);
      const id = turnoEmCurso.current.conversationId ?? conversaVisivel.current;
      if (id !== null) {
        setExecucoesChat((current) => ({ ...current, [id]: "erro" }));
        atualizarTurnosConversa(id, (current) => {
          const indice = current.findIndex((turn) => turn.chave === assistente.chave);
          if (indice < 0) return current;
          const settled = { ...current[indice], loading: null, streaming: false };
          const empty =
            settled.text === "" &&
            settled.thinking === "" &&
            settled.tools.length === 0;
          return empty
            ? [...current.slice(0, indice), ...current.slice(indice + 1)]
            : [
                ...current.slice(0, indice),
                settled,
                ...current.slice(indice + 1),
              ];
        });
      }
    } finally {
      if (sequencia === submissao.current && turnoEmCurso.current?.sequencia === sequencia) {
        turnoEmCurso.current = null;
        setTalking(false);
      }
      if (submissaoPendente.current === sequencia) {
        submissaoPendente.current = null;
      }
      await refresh();
    }
  }

  /// O que `@` sabe nomear: as pastas que o agente pode ler, os bancos que as
  /// ferramentas de consulta abrem e o modelo em memória. É a conta que a tela já
  /// tem — nenhuma consulta nova, e o pedido sai com a menção escrita como texto,
  /// para o agente ler. O nome é o que a ferramenta cobra: `conexao` é o nome do
  /// cadastro, e o detalhe diz onde ele aponta.
  const mencoes = useMemo<Mencao[]>(
    () => [
      ...pastas.map((pasta) => ({
        nome: pasta.nome,
        chave: "pastas.titulo",
        icon: "folder",
        detalhe: pasta.caminho,
      })),
      ...bancos.map((conexao) => ({
        nome: conexao.nome,
        chave: "bancos.titulo",
        icon: "banco",
        detalhe:
          conexao.tipo === "sqlite"
            ? conexao.arquivo
            : `${conexao.host} · ${conexao.banco}`,
      })),
      ...(loaded === null
        ? []
        : [{ nome: loaded, chave: "modelos.titulo", icon: "cube" }]),
    ],
    [pastas, bancos, loaded],
  );

  /// A linha da rodada só existe quando a bancada mediu alguma coisa nesta
  /// janela; antes do primeiro `iniciou` não há número a mostrar. Memoizada pelo
  /// mesmo motivo do menu: `Conversation` é folha, e a prop nova a cada passe
  /// anularia o `memo` mesmo sem a bancada ter se mexido.
  const rodada = useMemo(
    () =>
      rodadaOculta ||
      (!bancada.andando &&
        bancada.modelo === null &&
        Object.keys(bancada.resultados).length === 0)
        ? null
        : bancada,
    [rodadaOculta, bancada],
  );

  /// As mãos das folhas. Um `() => void fn()` escrito no JSX nasce novo a cada
  /// passe e desfaz o `memo` da folha por nada — estas sete linhas são o que
  /// faz a folha parar de redesenhar quando o que mudou foi só outra parte da
  /// tela. `void` dentro porque o handler do componente filho espera `() => void`.
  const aoNova = useCallback(() => {
    void novaConversa();
  }, [novaConversa]);
  const aoAbrir = useCallback(
    (id: string) => {
      void abrirConversa(id);
    },
    [abrirConversa],
  );
  const aoRenomear = useCallback(
    (id: string, titulo: string) => {
      void renomearConversa(id, titulo);
    },
    [renomearConversa],
  );
  const aoApagar = useCallback(
    (id: string) => {
      void apagarConversa(id);
    },
    [apagarConversa],
  );
  const aoLimpar = useCallback(() => {
    void resetTalk();
  }, [resetTalk]);
  const aoFecharChats = useCallback(() => setShowChats(false), []);
  /// A IDE adotou uma pasta para a conversa da tela, e a lista mostra o disco: a
  /// mudança aconteceu fora de qualquer pedido da lista, então a lista relê. Só as
  /// conversas — o `refresh` inteiro faria isto e mais nove pedidos por um clique.
  /// A identidade da conversa continua sendo a da tela, como no `refresh`.
  const aoAdotarPasta = useCallback(async () => {
    try {
      const estado = await api.conversasListar();
      setChats((current) => {
        const ativa =
          turnoEmCurso.current?.conversationId ?? conversaVisivel.current ?? current.ativa;
        return estado.ativa === ativa ? estado : { ...estado, ativa };
      });
    } catch (cause) {
      setError(message(cause));
    }
  }, []);
  const aoToggle = useCallback((id: string) => {
    void toggleConnector(id);
  }, [toggleConnector]);
  const aoAbrirServidores = useCallback(() => setShowServers(true), []);
  const aoAbrirBancada = useCallback(() => setShowBancada(true), []);
  const aoDispensarRodada = useCallback(() => setRodadaOculta(true), []);
  const aoDispensarErro = useCallback(() => setError(null), []);

  // Itens da Command Palette: ações, configurações, ferramentas, conversas.
  const paletteItens = useMemo<PaletteItem[]>(() => {
    const itens: PaletteItem[] = [];
    itens.push({
      id: "nova-conversa",
      rotulo: "Nova conversa",
      categoria: "acao",
      icon: "conversa",
      onExecutar: () => { void aoNova(); },
    });
    itens.push({
      id: "toggle-chats",
      rotulo: showChats ? "Esconder conversas" : "Mostrar conversas",
      categoria: "acao",
      icon: "conversa",
      onExecutar: () => setShowChats((v) => !v),
    });
    itens.push({
      id: "toggle-grafo",
      rotulo: palco === "grafo" ? "Voltar ao orbe" : "Abrir grafo neural",
      categoria: "acao",
      icon: "nodes",
      onExecutar: () => setPalco((v) => (v === "grafo" ? "orbe" : "grafo")),
    });
    itens.push({
      id: "compactar",
      rotulo: "Compactar conversa",
      categoria: "acao",
      icon: "camadas",
      onExecutar: () => { void compactarAgora(); },
    });
    for (const atalho of atalhos) {
      itens.push({
        id: `config-${atalho.nome}`,
        rotulo: t(atalho.chave),
        categoria: "config",
        icon: atalho.icon,
        onExecutar: atalho.onDisparar,
      });
    }
    for (const tool of capabilities) {
      itens.push({
        id: `tool-${tool.qualifiedName}`,
        rotulo: tool.name,
        categoria: "ferramenta",
        icon: "ferramenta",
        detalhe: tool.description?.slice(0, 60),
        onExecutar: () => pick(tool),
      });
    }
    for (const chat of chats.conversas) {
      itens.push({
        id: `chat-${chat.id}`,
        rotulo: chat.titulo || "Sem título",
        categoria: "conversa",
        icon: "conversa",
        detalhe: `${chat.mensagens} mensagens`,
        onExecutar: () => { void aoAbrir(chat.id); },
      });
    }
    itens.push({
      id: "util-clipboard",
      rotulo: "Histórico do clipboard",
      categoria: "utilitario",
      icon: "clipboard",
      onExecutar: () => setShowClipboard(true),
    });
    itens.push({
      id: "util-sistema",
      rotulo: "Informações do sistema",
      categoria: "utilitario",
      icon: "info",
      onExecutar: () => setShowSystem(true),
    });
    itens.push({
      id: "util-quicklinks",
      rotulo: "Quick Links",
      categoria: "utilitario",
      icon: "link",
      onExecutar: () => setShowQuickLinks(true),
    });
    itens.push({
      id: "util-flutuante",
      rotulo: flutuante ? "Sair do modo flutuante" : "Modo flutuante",
      categoria: "utilitario",
      icon: "maximizar",
      atalho: "Ctrl+Shift+F",
      onExecutar: () => { void toggleFlutuante(); },
    });
    itens.push({
      id: "util-devtools",
      rotulo: "DevTools",
      categoria: "utilitario",
      icon: "ferramenta",
      onExecutar: () => setShowDevTools(true),
    });
    itens.push({
      id: "util-snippets",
      rotulo: "Snippets",
      categoria: "utilitario",
      icon: "snippet",
      onExecutar: () => setShowSnippets(true),
    });
    itens.push({
      id: "util-timer",
      rotulo: "Timer / Cronômetro",
      categoria: "utilitario",
      icon: "relogio",
      onExecutar: () => setShowTimer(true),
    });
    itens.push({
      id: "tile-left",
      rotulo: "Janela: metade esquerda",
      categoria: "utilitario",
      icon: "maximizar",
      atalho: "Ctrl+Alt+←",
      onExecutar: () => { void import("./lib/windowManager").then((m) => m.tileWindow("left")); },
    });
    itens.push({
      id: "tile-right",
      rotulo: "Janela: metade direita",
      categoria: "utilitario",
      icon: "maximizar",
      atalho: "Ctrl+Alt+→",
      onExecutar: () => { void import("./lib/windowManager").then((m) => m.tileWindow("right")); },
    });
    itens.push({
      id: "tile-top",
      rotulo: "Janela: metade superior",
      categoria: "utilitario",
      icon: "maximizar",
      atalho: "Ctrl+Alt+↑",
      onExecutar: () => { void import("./lib/windowManager").then((m) => m.tileWindow("top")); },
    });
    itens.push({
      id: "tile-bottom",
      rotulo: "Janela: metade inferior",
      categoria: "utilitario",
      icon: "maximizar",
      atalho: "Ctrl+Alt+↓",
      onExecutar: () => { void import("./lib/windowManager").then((m) => m.tileWindow("bottom")); },
    });
    itens.push({
      id: "tile-center",
      rotulo: "Janela: centralizar",
      categoria: "utilitario",
      icon: "maximizar",
      onExecutar: () => { void import("./lib/windowManager").then((m) => m.tileWindow("center")); },
    });
    return itens;
  }, [atalhos, capabilities, chats.conversas, showChats, palco, t, aoNova, compactarAgora, pick, aoAbrir, flutuante, toggleFlutuante]);

  return (
    <div className={showChats ? "app app--chats" : "app"}>
      {/* Modo flutuante: overlay compacto always-on-top */}
      <FronteiraDeCarregamento>
        <Suspense fallback={null}>
          <FloatingMode
            ativo={flutuante}
            onToggle={() => { void toggleFlutuante(); }}
            query={query}
            onQueryChange={setQuery}
            onSubmit={() => { void submitQuery(); }}
            busy={calling || talking}
            ultimoTurno={turns.length > 0 ? turns[turns.length - 1] : null}
            microfone={escuta}
            ouvindo={medidor.ouvindo}
            onOuvir={() => { void startMic(); }}
          />
        </Suspense>
      </FronteiraDeCarregamento>

      {/* UI normal: escondida quando o modo flutuante está ativo */}
      {!flutuante && (
      <>
      {showChats && (
        <ChatsMemo
          estado={{ ...chats, ativa: chatVista }}
          execucoes={execucoesChat}
          ocupado={talking || calling}
          onNova={aoNova}
          onAbrir={aoAbrir}
          onRenomear={aoRenomear}
          onApagar={aoApagar}
          onLimpar={aoLimpar}
          onFechar={aoFecharChats}
        />
      )}
      <div
        className={
          palco === "grafo"
            ? "stage stage--grafo"
            : palco === "ide"
              ? "stage stage--ide"
              : "stage"
        }
      >
        <header className="stage-top">
          <span className="brand">
            <span className="brand-mark" aria-hidden="true" />
            {/* A marca é uma string visível como qualquer outra: vem do locale,
                pela mesma chave que o hub do grafo já usa. */}
            {t("ligacoes.aether")}
          </span>
          <span className="stage-actions">
            <button
              type="button"
              className={showChats ? "icon-only ligado" : "icon-only"}
              onClick={() => setShowChats((atual) => !atual)}
              aria-pressed={showChats}
              aria-label={showChats ? t("conversas.esconder") : t("conversas.mostrar")}
              title={showChats ? t("conversas.esconder") : t("conversas.mostrar")}
            >
              <Icon name="conversa" />
            </button>
            <button
              type="button"
              className={palco === "grafo" ? "icon-only ligado" : "icon-only"}
              onClick={() => setPalco((atual) => (atual === "grafo" ? "orbe" : "grafo"))}
              aria-pressed={palco === "grafo"}
              aria-label={palco === "grafo" ? t("app.orbe") : t("app.grafo")}
              title={palco === "grafo" ? t("app.orbe") : t("app.grafo")}
            >
              <Icon name="nodes" />
            </button>
            <button
              type="button"
              className={palco === "ide" ? "icon-only ligado" : "icon-only"}
              onClick={() => setPalco((atual) => (atual === "ide" ? "orbe" : "ide"))}
              aria-pressed={palco === "ide"}
              aria-label={palco === "ide" ? t("app.orbe") : t("app.ide")}
              title={palco === "ide" ? t("app.orbe") : t("app.ide")}
            >
              <Icon name="codigo" />
            </button>
            <AppMenu onAbrir={abrirAjuste} marcas={marcasMenu} />
            {mode !== null && (
              <TrustDial
                mode={mode}
                granted={concedidas.map((id) => ({
                  id,
                  nome:
                    connectors.find((entry) => entry.id === id)?.name ?? id,
                }))}
                onChange={changeMode}
                onRevoke={(id) => void revokeSession(id)}
              />
            )}
          </span>
        </header>

        <div className="stage-core">
          {palco === "grafo" ? (
            <FronteiraDeCarregamento>
              <Suspense fallback={<p className="sheet-note">{t("geral.carregando")}</p>}>
                <GrafoNeural
                  disparos={disparos}
                  sinal={connected.join("|")}
                  onConectar={(id) => void toggleConnector(id)}
                  onAdicionar={() => setShowServers(true)}
                  onChange={() => void refresh()}
                />
              </Suspense>
            </FronteiraDeCarregamento>
          ) : palco === "ide" ? (
            <FronteiraDeCarregamento>
              <Suspense fallback={<p className="sheet-note">{t("geral.carregando")}</p>}>
                <Ide
                  pasta={chats.conversas.find((c) => c.id === chatVista)?.pasta ?? null}
                  onContexto={definirContextoIde}
                  pedido={pedidoIde}
                  onPerguntar={() => setFocoPedido((n) => n + 1)}
                  onPasta={() => void aoAdotarPasta()}
                />
              </Suspense>
            </FronteiraDeCarregamento>
          ) : (
            <Core phase={phase} />
          )}
        </div>

        <div className="stage-sheet">
          {approval !== null ? (
            <ApprovalCard
              approval={approval}
              tool={ferramentas.current.get(
                `${approval.connectorId}__${approval.tool}`,
              )}
              source={
                connectors.find((entry) => entry.id === approval.connectorId)?.name
              }
              args={requests[approval.id] ?? null}
              granted={concedidas.includes(approval.connectorId)}
              onResolve={resolveApproval}
              onTrust={() => void trustSession(approval.id, approval.connectorId)}
              onRevoke={() => void revokeSession(approval.connectorId)}
            />
          ) : chosen !== null ? (
            <ArgumentForm
              key={chosen.qualifiedName}
              tool={chosen}
              busy={calling}
              onCancel={() => setChosen(null)}
              onRun={(args) => void run(chosen, args)}
            />
          ) : result !== null ? (
            <ResultCard
              title={resultTitle}
              result={result}
              onClose={() => setResult(null)}
            />
          ) : turns.length > 0 || rodada !== null ? (
            <AbrirNaIde.Provider value={abrirNaIde}>
              <Conversation
                turns={turns}
                aguardando={pending.length > 0}
                rodada={rodada}
                totalDeCasos={bancadaCasos.length}
                onAbrirRodada={aoAbrirBancada}
                onDispensarRodada={aoDispensarRodada}
              />
            </AbrirNaIde.Provider>
          ) : capabilities.length === 0 ? (
            <p className="sheet-note">
              {connectors.length === 0
                ? t("app.semServidor")
                : t("app.semFerramenta")}
            </p>
          ) : null}
        </div>

        <FaixaOpencode />

        {(tarefas.correndo !== null || tarefas.pendentes.length > 0) && (
          <div className="tarefas-fila" aria-label={t("tarefas.titulo")}>
            {tarefas.correndo !== null && (
              <span className="tarefa correndo">
                <Icon name="clock" className="tarefa-icon" />
                <span className="tarefa-texto" title={tarefas.correndo.texto}>
                  {tarefas.correndo.texto}
                </span>
                <span className="tarefa-estado">{t("tarefas.correndo")}</span>
                <button
                  type="button"
                  className="tarefa-acao"
                  onClick={() => void pararTarefa()}
                  aria-label={t("app.parar")}
                >
                  <Icon name="stop" />
                </button>
              </span>
            )}
            {tarefas.pendentes.map((tarefa) => (
              <span className="tarefa" key={tarefa.id}>
                <Icon name="clock" className="tarefa-icon" />
                <span className="tarefa-texto" title={tarefa.texto}>
                  {tarefa.texto}
                </span>
                <span className="tarefa-estado">{t("tarefas.naFila")}</span>
                <button
                  type="button"
                  className="tarefa-acao"
                  onClick={() => void removerTarefa(tarefa.id)}
                  aria-label={t("tarefas.remover")}
                >
                  <Icon name="cross" />
                </button>
              </span>
            ))}
          </div>
        )}

        <IntentBar
          value={query}
          busy={calling || talking || processandoAnexos || anexos.some((anexo) => anexo.processandoOnline)}
          onChange={digitarPedido}
          onSubmit={() => void submitQuery()}
          onTarefa={() => void enviarTarefa()}
          onCancel={talking ? () => void cancelTalk() : undefined}
          microfone={escuta}
          ouvindo={medidor.ouvindo}
          transcrevendo={transcrevendo}
          nivel={medidor.nivel}
          onOuvir={() => void startMic()}
          onTranscrever={() => void stopMic()}
          onDescartar={() => void discardMic()}
          anexos={anexos}
          anexosCarregando={processandoAnexos}
          onAnexar={(files) => void anexarArquivos(files)}
          onRemoverAnexo={(id) => setAnexos((current) => current.filter((item) => item.id !== id))}
          onDescreverOnline={(id) => void descreverAnexoOnline(id)}
          onAjustarVisao={() => setShowVision(true)}
          atalhos={atalhos}
          mencoes={mencoes}
          foco={focoPedido}
        />

        {/* No palco do grafo os cartões já são esta faixa: um servidor aparece
            duas vezes na tela quando há chips e nós para o mesmo plug. */}
        {palco !== "grafo" && (
          <ConnectorNodes
            connectors={connectors}
            connected={connected}
            busy={busy}
            onToggle={aoToggle}
            onAdd={aoAbrirServidores}
          />
        )}

        {(runtimeFalta || error !== null) && (
          <div className="stage-alertas">
            {runtimeFalta && (
              <div className="fault-bar runtime-falta" role="alert">
                <Icon name="warning" />
                <span>{t("runtime.faltaRuntime")}</span>
                <button
                  type="button"
                  className="primary"
                  onClick={() => setShowRuntime(true)}
                >
                  <Icon name="download" />
                  {t("runtime.instalar")}
                </button>
              </div>
            )}
            {error !== null && (
              <div className="fault-bar" role="alert">
                <Icon name="warning" />
                <span>{error}</span>
                <button
                  type="button"
                  className="icon-only"
                  onClick={aoDispensarErro}
                  aria-label={t("geral.dispensar")}
                >
                  <Icon name="cross" />
                </button>
              </div>
            )}
          </div>
        )}

        {/* Os dialogs são o caminho lento do import dinâmico: nada aqui existe
            antes de um clique, então nada aqui pesa no chunk da abertura. A
            moldura vazia enquanto o módulo chega é o estado real — não há
            cartão para meio mostrar. */}
        <FronteiraDeCarregamento>
          <Suspense fallback={null}>
            {showModels && (
              <ModelManager
                onClose={() => setShowModels(false)}
                onLoaded={() => void refresh()}
              />
            )}

            {showServers && (
              <ServerDialog
                connectors={connectors}
                onRemove={(id) => void removeConnector(id)}
                onSaved={() => void refresh()}
                onClose={() => setShowServers(false)}
              />
            )}

            {showPastas && (
              <PastasDialog
                pastas={pastas}
                onChange={setPastas}
                onClose={() => setShowPastas(false)}
              />
            )}

            {showMemoria && (
              <MemoriaDialog
                onClose={() => setShowMemoria(false)}
                onChange={() => void refresh()}
              />
            )}

            {showBase && (
              <BaseDialog
                onClose={() => setShowBase(false)}
                onChange={() => void refresh()}
                onAbrirMemoria={() => {
                  setShowBase(false);
                  setShowMemoria(true);
                }}
              />
            )}

            {showGeracao && (
              <GeracaoDialog
                onClose={() => setShowGeracao(false)}
                onChange={() => void refresh()}
              />
            )}

            {showAjuste && (
              <AdaptadoresDialog
                onClose={() => setShowAjuste(false)}
                onChange={() => void refresh()}
              />
            )}

            {showIdioma && <IdiomaDialog onClose={() => setShowIdioma(false)} />}

            {showRede && (
              <RedeDialog
                onClose={() => setShowRede(false)}
                onChange={() => {
                  // O estado novo é o que o núcleo escreveu, e o catálogo também
                  // mudou: a ferramenta entra ou sai da lista que o modelo lê.
                  void refreshRede();
                  void refresh();
                }}
              />
            )}

            {showVision && <VisionDialog onClose={() => setShowVision(false)} />}

            {showAgenda && <AgendaDialog onClose={() => setShowAgenda(false)} />}

            {showAcoes && (
              <AcoesDialog
                onClose={() => setShowAcoes(false)}
                onCorrente={setSelo}
              />
            )}

            {showAgentes && (
              <AgentesDialog
                onClose={() => setShowAgentes(false)}
                onAbrirConversa={(id) => {
                  setShowAgentes(false);
                  void abrirConversa(id);
                }}
              />
            )}

            {showCanais && (
              <CanaisDialog
                onClose={() => setShowCanais(false)}
                onAbrirConversa={(id) => {
                  setShowCanais(false);
                  void abrirConversa(id);
                }}
              />
            )}

            {showFerramentas && (
              <FerramentasDialog
                tools={capabilities}
                connectors={connectors}
                onPick={pick}
                onClose={() => setShowFerramentas(false)}
              />
            )}

            {showRuntime && (
              <RuntimeDialog onClose={() => setShowRuntime(false)} onChange={refresh} />
            )}

            {showBancada && (
              <BancadaDialog
                casos={bancadaCasos}
                rodada={bancada}
                erro={bancadaErro}
                onRodar={() => void rodarBancada()}
                onParar={() => void pararBancada()}
                onClose={() => setShowBancada(false)}
              />
            )}

            {showBancos && (
              <BancosDialog
                onClose={() => {
                  setShowBancos(false);
                  // A folha é o único lugar onde o cadastro muda; fechar é o
                  // momento em que o `@` precisa saber o que existe agora.
                  void atualizarBancos();
                }}
              />
            )}

            {showVoz && (
              <VozDialog
                estado={voz}
                medidor={medidor}
                onClose={() => setShowVoz(false)}
                onRefresh={() => void refreshVoz()}
              />
            )}

            {showClipboard && (
              <ClipboardDialog onClose={() => setShowClipboard(false)} />
            )}

            {showSystem && (
              <SystemPanel onClose={() => setShowSystem(false)} />
            )}

            {showQuickLinks && (
              <QuickLinksDialog onClose={() => setShowQuickLinks(false)} />
            )}

            {showDevTools && (
              <DevToolsDialog onClose={() => setShowDevTools(false)} />
            )}

            {showSnippets && (
              <SnippetsDialog onClose={() => setShowSnippets(false)} />
            )}

            {showTimer && (
              <TimerDialog onClose={() => setShowTimer(false)} />
            )}
          </Suspense>
        </FronteiraDeCarregamento>

        <CommandPalette
          aberto={showPalette}
          onFechar={() => setShowPalette(false)}
          itens={paletteItens}
        />
      </div>
      </>
      )}
    </div>
  );
}