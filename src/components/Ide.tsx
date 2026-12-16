import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open as abrirPastaNativa } from "@tauri-apps/plugin-dialog";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type {
  AlvoDeEdicao,
  BaseDoOriginal,
  ContextoIde,
  PropostaDeEdicao,
  EstadoDaIde,
  LoteDoVigia,
  MudancaGit,
  OriginalGit,
  Ponto,
  Problema,
  SelecaoDoEditor,
} from "../lib/types";
import { absolutoDaRaiz, chaveDeCaminho } from "../lib/caminhos";
import { ArvoreDeArquivos } from "./ArvoreDeArquivos";
import { DiffDeCodigo } from "./DiffDeCodigo";
import { EditorDeCodigo } from "./EditorDeCodigo";
import { Icon } from "./Icon";
import { PainelDeBusca } from "./PainelDeBusca";
import { PainelDeProblemas } from "./PainelDeProblemas";
import { PainelDeTerminal } from "./PainelDeTerminal";
import { PainelGit } from "./PainelGit";
import { SeletorDeArquivos } from "./SeletorDeArquivos";

/// A quebra suave é escolha da pessoa e sobrevive à sessão: o arquivo de 400
/// colunas que ela abriu uma vez não precisa ser relido na horizontal. A tecla
/// é a do VS Code (Alt+Z), e o estado mora aqui — o editor só recebe.
const CHAVE_QUEBRA = "aether.ide.quebra";

function lerQuebra(): boolean {
  return localStorage.getItem(CHAVE_QUEBRA) === "1";
}

function gravarQuebra(ligada: boolean): void {
  localStorage.setItem(CHAVE_QUEBRA, ligada ? "1" : "0");
}

/// Partilhar o editor com o assistente é escolha da pessoa e sobrevive à sessão.
const CHAVE_PARTILHAR = "aether.ide.partilhar";

/// O vazio de identidade estável: sem aba aberta, o editor recebe sempre o mesmo
/// array e não reacende o lint a cada render da tela.
const NENHUM: Problema[] = [];

interface Props {
  /** O que a IDE mostra agora, para ir junto com o próximo pedido. `null` é
   * nada: a IDE fechou, não há aba, ou a pessoa desligou a partilha. */
  onContexto: (contexto: ContextoIde | null) => void;
  /** Leva o foco à barra de pedido. */
  onPerguntar: () => void;
  /** Um arquivo que a conversa mandou abrir — o que o agente acabou de
   * escrever. `n` sobe a cada pedido, inclusive repetido para o mesmo caminho. */
  pedido: { caminho: string; n: number } | null;
  /** A pasta da conversa que está na tela. Ela é o projeto da IDE: o editor abre
   * onde a conversa mora, e não onde o aplicativo foi compilado. */
  pasta: string | null;
  /** Aviso de que a conversa na tela passou a morar em outra pasta — o que a
   * barra de status decide, a lista de conversas tem de mostrar. */
  onPasta: () => void;
}

interface Aba {
  /** `arquivo` é o texto em si; `diff` é o texto contra uma base do git. */
  tipo: "arquivo" | "diff";
  /** O que distingue uma aba da vizinha. Para o arquivo é o caminho; para o
   * diff é o par caminho+base, porque o mesmo arquivo pode estar aberto duas
   * vezes — ele, e ele contra a cabeça. */
  chave: string;
  caminho: string;
  nome: string;
  linguagem: string;
  /** O que está na janela agora. */
  texto: string;
  /** O que está no disco. Sujo é a diferença entre os dois. */
  gravado: string;
  /** O carimbo que veio da leitura: gravar sem ele passa por cima de alguém. */
  modificado: number | null;
  /** O disco mudou depois de nós — o agente escreveu, ou outra janela salvou. */
  conflito: boolean;
  /** O arquivo é do projeto de onde o Aether roda: o texto entra para leitura. */
  somenteLeitura: boolean;
  erro: string | null;
  /** Os campos abaixo são do diff: o caminho como o git o nomeia, se a
   * comparação é a encenada, a base do lado de lá, e o que ele respondeu. Um
   * arquivo não tem nenhum. */
  relativo?: string;
  encenada?: boolean;
  /** A mudança é um apagamento: o disco não responde, e a coluna dele vazia é a
   * resposta certa — não uma nota de erro. */
  apagado?: boolean;
  base?: BaseDoOriginal;
  original?: OriginalGit | null;
  /** O git não cortou em linhas — binário, ou grande demais: a aba mostra o
   * texto dele em vez de desenhar colunas. */
  nota?: string | null;
  somadas?: number;
  removidas?: number;
}

type Lado = "arvores" | "busca" | "git";
type Rodape = "terminal" | "problemas";

/// O que uma leitura das duas bases do git devolve: os dois documentos, a
/// contagem do unificado e o estado do arquivo do lado de cá.
interface LidoDeDiff {
  base: BaseDoOriginal;
  original: OriginalGit;
  somadas: number;
  removidas: number;
  nota: string | null;
  texto: string;
  modificado: number | null;
  somenteLeitura: boolean;
  linguagem: string;
}

const SEM_ESTADO: EstadoDaIde = {
  raiz: null,
  nome: null,
  abertas: [],
  ativa: null,
  recentes: [],
};

/// A IDE: o projeto na árvore, o arquivo no editor, o terminal embaixo e o
/// assistente do lado de fora, que é quem já conversava com esta janela.
export function Ide({ onContexto, onPerguntar, pedido, pasta, onPasta }: Props) {
  const t = useT();
  const [estado, setEstado] = useState<EstadoDaIde>(SEM_ESTADO);
  const [abas, setAbas] = useState<Aba[]>([]);
  const [ativa, setAtiva] = useState<string | null>(null);
  const [lado, setLado] = useState<Lado>("arvores");
  const [rodape, setRodape] = useState<Rodape | null>(null);
  const [ponto, setPonto] = useState<(Ponto & { caminho: string }) | null>(null);
  const [cursor, setCursor] = useState<{ linha: number; coluna: number } | null>(null);
  // A seleção carrega a aba de onde veio: o editor da aba nova não emite nada
  // ao nascer, e a seleção da anterior iria ao modelo como se fosse desta.
  const [selecao, setSelecao] = useState<{ chave: string; selecao: SelecaoDoEditor } | null>(null);
  const [partilhar, setPartilhar] = useState(
    () => localStorage.getItem(CHAVE_PARTILHAR) !== "0",
  );
  // Editar com o assistente: o trecho que o Ctrl+I marcou, o que a pessoa pediu, e a
  // proposta que volta para a revisão bloco a bloco.
  const [pedindo, setPedindo] = useState<(AlvoDeEdicao & { chave: string }) | null>(null);
  const [instrucao, setInstrucao] = useState("");
  const [gerando, setGerando] = useState(false);
  const [proposta, setProposta] = useState<PropostaDeEdicao | null>(null);
  // A fila do portador, espelhada do painel: o editor pinta a ondulina do arquivo
  // aberto com a mesma lista que a pessoa lê embaixo, e nenhuma das duas inventa.
  const [fila, setFila] = useState<Problema[]>([]);
  // Quebra suave é escolha da pessoa e sobrevive à sessão: o arquivo de 400
  // colunas que ela abriu uma vez não precisa ser relido na horizontal.
  const [quebra, setQuebra] = useState(lerQuebra);
  const [seletor, setSeletor] = useState(false);
  const [menu, setMenu] = useState(false);
  const [sinal, setSinal] = useState(0);
  const [largura, setLargura] = useState(272);
  const [altura, setAltura] = useState(220);
  const [fechando, setFechando] = useState<string | null>(null);
  const [caminhoNovo, setCaminhoNovo] = useState("");
  const [erro, setErro] = useState<string | null>(null);
  /// A leitura do arranque tem de terminar antes de a janela seguir a conversa:
  /// as duas chamadas escrevem `estado`, e uma resposta lenta do `ide_estado`
  /// chegando depois da troca jogaria o editor de volta para o projeto antigo.
  const [pronto, setPronto] = useState(false);

  // A aba ativa mora em ref porque o Ctrl+S do editor dispara de dentro de um
  // keymap montado uma vez: fechar sobre o estado velho salvaria a aba errada.
  const abasRef = useRef(abas);
  abasRef.current = abas;
  const ativaRef = useRef(ativa);
  ativaRef.current = ativa;
  // A raiz mora em ref porque `abrirDiff` é montado uma vez: lida pelo estado
  // velho, a aba de diff nasceria com o caminho do projeto anterior.
  const raizRef = useRef(estado.raiz);
  raizRef.current = estado.raiz;

  useEffect(() => {
    gravarQuebra(quebra);
  }, [quebra]);

  const alternarQuebra = useCallback(() => setQuebra((atual) => !atual), []);

  useEffect(() => {
    api
      .ideEstado()
      .then(async (dito) => {
        setEstado(dito);
        if (!dito.ativa || !dito.raiz) return;
        // As abas voltam com o que o disco tem agora, não com o texto de
        // ontem: reabrir o app não é reabrir a janela de um editor morto.
        const lidas = await Promise.all(
          dito.abertas.map((caminho): Promise<Aba | null> =>
            api
              .arquivoAbrir(caminho)
              .then((texto) => ({
                tipo: "arquivo" as const,
                chave: caminho,
                caminho,
                nome: texto.nome,
                linguagem: texto.linguagem,
                texto: texto.conteudo,
                gravado: texto.conteudo,
                modificado: texto.modificado,
                conflito: false,
                somenteLeitura: texto.somenteLeitura,
                erro: null,
              }))
              .catch(() => null),
          ),
        );
        setAbas(lidas.filter((aba): aba is Aba => aba !== null));
        setAtiva(dito.ativa);
      })
      .catch((cause) => setErro(message(cause)))
      .finally(() => setPronto(true));
  }, []);

  const raiz = estado.raiz;

  const abaAtiva = useMemo(
    () => abas.find((aba) => aba.chave === ativa) ?? null,
    [abas, ativa],
  );

  // O `arquivo` que o portador devolve é relativo à raiz, e a chave da aba é o
  // caminho absoluto que o núcleo respondeu ao `arquivo_abrir`. As duas pontas só
  // se encontram pelo mesmo truque do vigia: absoluto da raiz e `chaveDeCaminho`.
  // Medido na janela: comparar as duas strings direto deixa a fila cheia e a
  // ondulina ausente — o painel mostra o problema, o editor não pinta nada.
  const problemasDaAba = useMemo(() => {
    if (!raiz || !abaAtiva) return NENHUM;
    const alvo = chaveDeCaminho(abaAtiva.chave);
    return fila.filter((p) => chaveDeCaminho(absolutoDaRaiz(raiz, p.arquivo)) === alvo);
  }, [fila, abaAtiva, raiz]);

  // O que vai junto com o próximo pedido. A conta é toda daqui, e o `App` só
  // guarda num ref: um setState lá a cada tecla repintaria a conversa inteira.
  const aoContexto = useRef(onContexto);
  aoContexto.current = onContexto;
  const selecaoAtiva =
    selecao !== null && abaAtiva !== null && selecao.chave === abaAtiva.chave
      ? selecao.selecao
      : null;
  const sujaAtiva = abaAtiva !== null && abaAtiva.texto !== abaAtiva.gravado;
  const caminhosAbertos = [...new Set(abas.map((aba) => aba.caminho))];
  const chaveDosAbertos = caminhosAbertos.join("|");
  useEffect(() => {
    if (!partilhar || abaAtiva === null) {
      aoContexto.current(null);
      return;
    }
    aoContexto.current({
      arquivo: abaAtiva.caminho,
      linha: cursor?.linha ?? 1,
      coluna: cursor?.coluna ?? 1,
      selecao: selecaoAtiva,
      abertas: caminhosAbertos,
      sujo: sujaAtiva,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [partilhar, abaAtiva?.caminho, cursor, selecaoAtiva, chaveDosAbertos, sujaAtiva]);
  useEffect(() => () => aoContexto.current(null), []);
  useEffect(() => {
    localStorage.setItem(CHAVE_PARTILHAR, partilhar ? "1" : "0");
  }, [partilhar]);

  // A ordem das abas é estado do projeto: o Rust guarda a lista, a tela só fala.
  // O diff fica fora — ele é uma leitura do git de agora, e reabrir a janela com
  // uma aba de anteontem mostraria um estado que já morreu.
  useEffect(() => {
    if (!raiz) return;
    const arquivos = abas.filter((aba) => aba.tipo === "arquivo");
    void api.ideAbas(
      arquivos.map((aba) => aba.caminho),
      arquivos.find((aba) => aba.chave === ativa)?.caminho ?? null,
    );
  }, [raiz, abas.map((aba) => aba.chave).join("|"), ativa]);

  const abrir = useCallback(
    async (caminho: string) => {
      setErro(null);
      if (abasRef.current.some((aba) => aba.chave === caminho)) {
        setAtiva(caminho);
        return;
      }
      try {
        const lido = await api.arquivoAbrir(caminho);
        setAbas((atual) => [
          ...atual,
          {
            tipo: "arquivo",
            chave: lido.caminho,
            caminho: lido.caminho,
            nome: lido.nome,
            linguagem: lido.linguagem,
            texto: lido.conteudo,
            gravado: lido.conteudo,
            modificado: lido.modificado,
            conflito: false,
            somenteLeitura: lido.somenteLeitura,
            erro: null,
          },
        ]);
        setAtiva(lido.caminho);
      } catch (cause) {
        setErro(message(cause));
      }
    },
    [],
  );

  const salvar = useCallback(
    async (chave: string) => {
      const aba = abasRef.current.find((item) => item.chave === chave);
      // Numa aba do próprio projeto não há o que gravar, e o Ctrl+S não serve
      // nem para ouvir a recusa: o editor já chegou trancado para ela.
      if (!aba || aba.tipo !== "arquivo" || aba.somenteLeitura) return;
      try {
        const gravado = await api.arquivoGravar(aba.caminho, aba.texto, aba.modificado);
        setAbas((atual) =>
          atual.map((item) =>
            item.chave !== chave
              ? item
              : { ...item, gravado: aba.texto, modificado: gravado.modificado, conflito: false, erro: null },
          ),
        );
        setSinal((v) => v + 1);
      } catch (cause) {
        const dito = message(cause);
        // O carimbo é o que distingue "ou alguém escreveu" de "o disco está cheio":
        // o de lá sabe qual dos dois é, e a aba mostra o que fez.
        setAbas((atual) =>
          atual.map((item) => (item.chave !== chave ? item : { ...item, erro: dito })),
        );
      }
    },
    [],
  );

  async function pedirEdicao() {
    const alvo = pedindo;
    const aba = alvo ? abasRef.current.find((item) => item.chave === alvo.chave) : undefined;
    if (!alvo || !aba || gerando) return;
    setGerando(true);
    setErro(null);
    try {
      const texto = await api.ideEditar({
        caminho: aba.caminho,
        linguagem: aba.linguagem,
        instrucao,
        trecho: alvo.trecho,
        antes: alvo.antes,
        depois: alvo.depois,
      });
      setProposta({
        chave: alvo.chave,
        de: alvo.de,
        ate: alvo.ate,
        trecho: alvo.trecho,
        texto,
        n: Date.now(),
      });
      setPedindo(null);
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setGerando(false);
    }
  }

  function cancelarEdicao() {
    // O motor está reservado para o pedido: o mesmo Parar do chat o solta.
    if (gerando) void api.chatCancel();
    setPedindo(null);
  }

  async function reler(chave: string) {
    const aba = abasRef.current.find((item) => item.chave === chave);
    if (!aba) return;
    try {
      const lido = await api.arquivoAbrir(aba.caminho);
      setAbas((atual) =>
        atual.map((item) =>
          item.chave !== chave
            ? item
            : {
                ...item,
                texto: lido.conteudo,
                gravado: lido.conteudo,
                modificado: lido.modificado,
                conflito: false,
                somenteLeitura: lido.somenteLeitura,
                erro: null,
              },
        ),
      );
    } catch (cause) {
      setErro(message(cause));
    }
  }

  function fecharAba(chave: string) {
    const aba = abasRef.current.find((item) => item.chave === chave);
    if (!aba) return;
    if (aba.texto !== aba.gravado) {
      setFechando(chave);
      return;
    }
    descartar(chave);
  }

  function descartar(chave: string) {
    setFechando(null);
    setAbas((atual) => {
      const resto = atual.filter((item) => item.chave !== chave);
      if (ativaRef.current === chave) {
        const vizinha = resto[Math.max(0, atual.findIndex((i) => i.chave === chave) - 1)];
        setAtiva(vizinha?.chave ?? null);
      }
      return resto;
    });
  }

  /// O vigia de disco: a mudança de outra mão chegando à tela sem reabrir a aba.
  /// A escuta é ligada com o projeto e desligada quando ele fecha ou a janela
  /// desmonta; um vigia por raiz é conta do Rust, e o lote chega com teto.
  ///
  /// Três reações, e nenhuma delas pisa no que a pessoa estava escrevendo:
  /// a árvore relê, a aba limpa acompanha o disco, a aba suja continua quieta
  /// para a fita de conflito de sempre decidir — que é o comportamento de um
  /// editor sério.
  useEffect(() => {
    if (!raiz) return;
    let vivo = true;
    let parar: (() => void) | null = null;

    /// Traz o texto que o disco tem agora para a aba limpa. O carimbo do lote é o
    /// que evita a leitura inútil: se a aba já tem aquela versão, não há o que
    /// reler. Uma leitura que falha no meio da rajada é dita na aba, com o texto
    /// que o próprio Rust devolve — não na janela inteira.
    const trazerDoDisco = async (chave: string, carimbo: number | undefined) => {
      const aba = abasRef.current.find((item) => item.chave === chave);
      if (!aba) return;
      if (carimbo !== undefined && aba.modificado === carimbo) return;
      try {
        const lido = await api.arquivoAbrir(aba.caminho);
        if (!vivo) return;
        setAbas((atual) =>
          atual.map((item) =>
            item.chave !== chave
              ? item
              : {
                  ...item,
                  nome: lido.nome,
                  linguagem: lido.linguagem,
                  texto: lido.conteudo,
                  gravado: lido.conteudo,
                  modificado: lido.modificado,
                  somenteLeitura: lido.somenteLeitura,
                  conflito: false,
                  erro: null,
                },
          ),
        );
      } catch (cause) {
        if (!vivo) return;
        setAbas((atual) =>
          atual.map((item) => (item.chave !== chave ? item : { ...item, erro: message(cause) })),
        );
      }
    };

    const aoLote = (lote: LoteDoVigia) => {
      // Há um vigia por raiz: o lote nomeia a dele, e só o projeto que está na
      // frente reage.
      if (chaveDeCaminho(lote.raiz) !== chaveDeCaminho(raiz)) return;
      // (a) O nó afetado é relido — uma vez por lote, não uma por linha: duzentos
      // caminhos cortados são uma re-leitura da árvore, não duzentas.
      setSinal((v) => v + 1);

      const sumidas = new Set<string>();
      const limpas = new Map<string, number | undefined>();
      for (const linha of lote.linhas) {
        const chave = chaveDeCaminho(linha.caminho);
        for (const aba of abasRef.current) {
          if (aba.tipo !== "arquivo" || aba.texto !== aba.gravado) continue;
          if (chaveDeCaminho(aba.caminho) !== chave) continue;
          // (c) Apagado ou renomeado: o caminho não existe mais, e a aba limpa vai
          // junto, como já vai quando a árvore apaga. Suja não some — o texto da
          // pessoa não morre por causa de um gesto de fora.
          if (linha.tipo === "apagado" || linha.tipo === "renomeado") sumidas.add(aba.chave);
          // (b) Criado ou mudado: só a aba limpa acompanha o disco.
          else limpas.set(aba.chave, linha.carimbo);
        }
      }
      if (sumidas.size > 0) {
        setAbas((atual) => {
          const resto = atual.filter((item) => !sumidas.has(item.chave));
          if (ativaRef.current && sumidas.has(ativaRef.current)) {
            setAtiva(resto.length > 0 ? resto[resto.length - 1].chave : null);
          }
          return resto;
        });
      }
      for (const [chave, carimbo] of limpas) void trazerDoDisco(chave, carimbo);
    };

    api
      .ideVigiaLigar()
      .then(() => (vivo ? api.ideVigiaOuvir(aoLote) : null))
      .then((f) => {
        if (!f) return;
        if (vivo) parar = f;
        else f();
      })
      // O vigia que não abriu é dito pela janela, com o texto do Rust: sem ele a
      // tela continua mostrando um texto que o disco não tem mais, calada.
      .catch((cause) => vivo && setErro(message(cause)));

    return () => {
      vivo = false;
      parar?.();
      void api.ideVigiaDesligar().catch(() => {});
    };
  }, [raiz]);

  /// Os dois lados de uma comparação do git, lidos juntos: o documento da base,
  /// o outro lado — o blob encenado ou o arquivo no disco — e o que o diff
  /// unificado contou, que é o par de números da barra e a resposta do git para
  /// um arquivo que não tem linhas a desenhar.
  async function lerDiff(
    relativo: string,
    encenada: boolean,
    absoluto: string,
    apagado: boolean,
  ): Promise<LidoDeDiff> {
    const base: BaseDoOriginal = encenada ? "cabeca" : "indice";
    const [original, feito] = await Promise.all([
      api.gitOriginal(relativo, base),
      api.gitDiff(relativo, encenada),
    ]);
    // A direita de uma comparação encenada é o índice: o `git diff --cached` que
    // contou aquelas linhas compara a cabeça com o índice, não com o disco, e
    // desenhar o disco ao lado seria mostrar um par que nenhum git imprimiu.
    const indice = encenada ? await api.gitOriginal(relativo, "indice") : null;
    const recusa = await api
      .arquivoAbrir(absoluto)
      .then((lido) => ({ lido, erro: null as string | null }))
      .catch((cause) => ({ lido: null, erro: message(cause) as string | null }));
    const binario = original.binario || !!indice?.binario;
    // Apagado é o caso em que o disco não responde e a coluna vazia é a resposta
    // certa. Os outros silêncios (binário, grande demais) não têm coluna: o git
    // é quem fala.
    const nota = binario ? feito.texto : recusa.lido === null && !apagado ? recusa.erro : null;
    return {
      base,
      original,
      somadas: feito.somadas,
      removidas: feito.removidas,
      nota,
      texto: indice ? indice.conteudo : (recusa.lido?.conteudo ?? ""),
      modificado: recusa.lido?.modificado ?? null,
      somenteLeitura: recusa.lido?.somenteLeitura ?? true,
      linguagem: recusa.lido?.linguagem ?? "",
    };
  }

  /// A aba de diff do git: a linha da lista não abre um texto pintado à mão, ela
  /// abre as duas bases uma ao lado da outra. A comparação é a que o git faz —
  /// índice contra trabalho na mudança suja, cabeça contra índice na encenada.
  const abrirDiff = useCallback(
    async (m: MudancaGit) => {
      const raizAtual = raizRef.current;
      if (!raizAtual) return;
      const encenada = m.origem === "I";
      const chave = `diff:${m.caminho}:${encenada ? "cabeca" : "indice"}`;
      if (abasRef.current.some((aba) => aba.chave === chave)) {
        setAtiva(chave);
        return;
      }
      setErro(null);
      try {
        const absoluto = absolutoDaRaiz(raizAtual, m.caminho);
        const apagado = m.codigo.includes("D");
        const lido = await lerDiff(m.caminho, encenada, absoluto, apagado);
        setAbas((atual) => [
          ...atual,
          {
            tipo: "diff",
            chave,
            caminho: absoluto,
            relativo: m.caminho,
            base: lido.base,
            encenada,
            apagado,
            nome: m.nome,
            linguagem: lido.linguagem,
            texto: lido.texto,
            // O diff não tem versão suja: o que ele mostra é o que o git e o
            // disco respondem agora, e `gravado` é o mesmo número.
            gravado: lido.texto,
            original: lido.original,
            nota: lido.nota,
            somadas: lido.somadas,
            removidas: lido.removidas,
            modificado: lido.modificado,
            conflito: false,
            somenteLeitura: lido.somenteLeitura,
            erro: null,
          },
        ]);
        setAtiva(chave);
      } catch (cause) {
        setErro(message(cause));
      }
    },
    [],
  );

  /// O arquivo que a conversa manda abrir. Se o git o vê mudado, a aba é o diff
  /// da mudança no trabalho — é isso que se revisa depois do agente; fora de um
  /// repositório, ou sem mudança, é o próprio arquivo.
  const abrirDaConversa = useCallback(
    async (caminho: string) => {
      const raizAtual = raizRef.current;
      if (raizAtual) {
        const git = await api.gitEstado().catch(() => null);
        const alvo = chaveDeCaminho(caminho);
        const mudanca = git?.repo
          ? git.mudancas
              .filter((m) => chaveDeCaminho(absolutoDaRaiz(raizAtual, m.caminho)) === alvo)
              .sort((a, b) => Number(a.origem === "I") - Number(b.origem === "I"))[0]
          : undefined;
        if (mudanca) {
          await abrirDiff(mudanca);
          return;
        }
      }
      await abrir(caminho);
    },
    [abrir, abrirDiff],
  );

  const atendido = useRef(0);
  useEffect(() => {
    if (!pronto || pedido === null || pedido.n === atendido.current) return;
    atendido.current = pedido.n;
    void abrirDaConversa(pedido.caminho);
  }, [pronto, pedido, abrirDaConversa]);

  // Encenar, desencenar, commitar, gravar: qualquer um deles muda o que as duas
  // colunas mostram. As abas de diff relêem os próprios lados; a do arquivo fica
  // quieta porque foi ela que mudou o disco.
  useEffect(() => {
    const abertas = abas.filter((aba) => aba.tipo === "diff" && aba.relativo);
    if (!abertas.length || !raiz) return;
    let vivo = true;
    void Promise.all(
      abertas.map(async (aba) => {
        try {
          const lido = await lerDiff(aba.relativo!, !!aba.encenada, aba.caminho, !!aba.apagado);
          return { chave: aba.chave, lido };
        } catch {
          return null;
        }
      }),
    ).then((atualizados) => {
      if (!vivo) return;
      const porChave = new Map(
        atualizados.filter((item): item is { chave: string; lido: LidoDeDiff } => item !== null).map((item) => [item.chave, item.lido]),
      );
      if (!porChave.size) return;
      setAbas((atual) =>
        atual.map((item) => {
          const lido = porChave.get(item.chave);
          if (!lido) return item;
          return {
            ...item,
            texto: lido.texto,
            gravado: lido.texto,
            original: lido.original,
            nota: lido.nota,
            somadas: lido.somadas,
            removidas: lido.removidas,
            somenteLeitura: lido.somenteLeitura,
            linguagem: lido.linguagem,
          };
        }),
      );
    });
    return () => {
      vivo = false;
    };
    // `abas` de fora da lista de propósito: quem muda uma aba é este efeito, e
    // ele é chamado pelo sinal de fora — listar `abas` seria o laço.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sinal, raiz, abas.length]);

  /// Um projeto novo na tela: a raiz muda e as abas morrem com a raiz velha, que
  /// é o que o núcleo faz em `Projeto::abrir`. A tela só acompanha o veredito.
  function aplicarProjeto(dito: EstadoDaIde, trocou: boolean) {
    setEstado(dito);
    if (!trocou) return;
    setAbas([]);
    setAtiva(null);
    setSinal((v) => v + 1);
  }

  /// Abrir um projeto é dar a pasta à conversa que está na tela — decisão do
  /// núcleo, que a lista de conversas não pode adivinhar. `onPasta` é o aviso de
  /// que o cartão da conversa na lista mudou de conteúdo.
  async function abrirProjeto(caminho: string) {
    if (!caminho.trim()) return;
    setErro(null);
    try {
      const dito = await api.ideAbrir(caminho.trim());
      aplicarProjeto(dito, true);
      onPasta();
    } catch (cause) {
      setErro(message(cause));
    }
  }

  /// O seletor nativo de pasta, no formulário vazio e no menu do projeto. Digitar
  /// um caminho absoluto não é o que se faz numa janela; a tela tem de deixar o
  /// dono apontar a pasta com o mouse, e o resto é o mesmo `ide_abrir`.
  async function escolherPasta() {
    setMenu(false);
    try {
      const escolhida = await abrirPastaNativa({
        directory: true,
        multiple: false,
      });
      if (typeof escolhida === "string") await abrirProjeto(escolhida);
    } catch (cause) {
      setErro(message(cause));
    }
  }

  function fecharProjeto() {
    setMenu(false);
    api
      .ideFechar()
      .then((dito) => aplicarProjeto(dito, true))
      .catch((cause) => setErro(message(cause)));
  }

  /// A janela vai onde a conversa mora. `ide_seguir` não concede nada: se a pasta
  /// foi revogada na tela de pastas, a recusa aparece aqui — o editor não volta a
  /// trabalhar num lugar que o dono fechou, nem fica mudo no projeto de outra
  /// conversa.
  useEffect(() => {
    if (!pronto || !pasta || pasta === raizRef.current) return;
    setErro(null);
    api
      .ideSeguir(pasta)
      .then((dito) => aplicarProjeto(dito, true))
      .catch((cause) => setErro(message(cause)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pronto, pasta]);

  // Um clique na busca abre o arquivo e salta para a linha. O `ponto` ganha
  // identidade nova a cada clique para o mesmo achado funcionar duas vezes.
  function pular(caminho: string, linha: number, coluna: number) {
    void abrir(caminho);
    setPonto({ caminho, linha, coluna });
  }

  useEffect(() => {
    if (!ponto) return;
    if (abasRef.current.some((aba) => aba.chave === ponto.caminho)) setAtiva(ponto.caminho);
  }, [ponto]);

  // Ctrl+P abre o seletor dentro da IDE; o Ctrl+S do arquivo é do editor.
  useEffect(() => {
    const tecla = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      if (e.key === "p" || e.key === "P") {
        e.preventDefault();
        setSeletor((v) => !v);
      }
    };
    window.addEventListener("keydown", tecla);
    return () => window.removeEventListener("keydown", tecla);
  }, []);

  // Aberto pelo clique, fechado pelo Esc como qualquer menu da casa.
  useEffect(() => {
    if (!menu) return;
    const tecla = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenu(false);
    };
    window.addEventListener("keydown", tecla);
    return () => window.removeEventListener("keydown", tecla);
  }, [menu]);

  function arrastar(e: React.PointerEvent, horizontal: boolean) {
    e.preventDefault();
    const origen = e.clientX;
    const origemY = e.clientY;
    const base = horizontal ? largura : altura;
    const mexer = (m: PointerEvent) => {
      if (horizontal) setLargura(Math.min(560, Math.max(180, base + m.clientX - origen)));
      else setAltura(Math.min(620, Math.max(120, base + origemY - m.clientY)));
    };
    const soltar = () => {
      window.removeEventListener("pointermove", mexer);
      window.removeEventListener("pointerup", soltar);
    };
    window.addEventListener("pointermove", mexer);
    window.addEventListener("pointerup", soltar);
  }

  const sujas = abas.filter((aba) => aba.texto !== aba.gravado);
  const emConflito = abas.filter((aba) => aba.erro !== null);

  if (!raiz) {
    return (
      <div className="ide ide--vazia">
        <div className="ide-porta">
          <span className="ide-porta-titulo">{t("ide.titulo")}</span>
          <p className="sheet-note">{t("ide.descricao")}</p>
          <form
            className="ide-porta-form"
            onSubmit={(e) => {
              e.preventDefault();
              void abrirProjeto(caminhoNovo);
            }}
          >
            <input
              className="ide-porta-caminho"
              value={caminhoNovo}
              placeholder={t("ide.caminhoProjeto")}
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => setCaminhoNovo(e.target.value)}
            />
            <button type="submit" className="primary">
              <Icon name="folder" />
              {t("ide.abrirProjeto")}
            </button>
            <button type="button" onClick={() => void escolherPasta()}>
              {t("ide.navegar")}
            </button>
          </form>
          {erro !== null && (
            <p className="sheet-error" role="alert">
              <Icon name="warning" />
              {erro}
            </p>
          )}
          {estado.recentes.length > 0 && (
            <ul className="ide-recentes">
              {estado.recentes.map((rec) => (
                <li key={rec.caminho}>
                  <button type="button" onClick={() => void abrirProjeto(rec.caminho)}>
                    <Icon name="clock" />
                    <span className="ide-recente-nome">{rec.nome}</span>
                    <span className="ide-recente-caminho">{rec.caminho}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="ide" style={{ gridTemplateColumns: `44px ${largura}px 6px minmax(0, 1fr)` }}>
      <nav className="ide-rail" aria-label={t("ide.rail")}>
        {(
          [
            ["arvores", "folder", t("ide.explorador")],
            ["busca", "search", t("ide.busca")],
            ["git", "nodes", t("ide.git")],
          ] as [Lado, string, string][]
        ).map(([chave, icon, rotulo]) => (
          <button
            key={chave}
            type="button"
            className={lado === chave ? "ide-rail-item is-ativo" : "ide-rail-item"}
            aria-pressed={lado === chave}
            title={rotulo}
            onClick={() => setLado(chave)}
          >
            <Icon name={icon} />
          </button>
        ))}
        <span className="ide-rail-fim" />
        <button
          type="button"
          className={rodape === "terminal" ? "ide-rail-item is-ativo" : "ide-rail-item"}
          title={t("ide.terminal")}
          aria-pressed={rodape === "terminal"}
          onClick={() => setRodape((v) => (v === "terminal" ? null : "terminal"))}
        >
          <Icon name="terminal" />
        </button>
        <button
          type="button"
          className={rodape === "problemas" ? "ide-rail-item is-ativo" : "ide-rail-item"}
          title={t("ide.problemas")}
          aria-pressed={rodape === "problemas"}
          onClick={() => setRodape((v) => (v === "problemas" ? null : "problemas"))}
        >
          <Icon name="warning" />
        </button>
      </nav>

      <aside className="ide-lado">
        {lado === "arvores" && (
          <ArvoreDeArquivos
            raiz={raiz}
            ativo={ativa}
            sinal={sinal}
            onAbrir={(caminho) => void abrir(caminho)}
            onMudou={() => setSinal((v) => v + 1)}
          />
        )}
        {lado === "busca" && (
          <PainelDeBusca
            raiz={raiz}
            escopo={null}
            sinal={sinal}
            onPular={pular}
            onMudou={() => setSinal((v) => v + 1)}
          />
        )}
        {lado === "git" && (
          <PainelGit
            sinal={sinal}
            onPular={pular}
            onDiff={(mudanca) => void abrirDiff(mudanca)}
            onMudou={() => setSinal((v) => v + 1)}
          />
        )}
      </aside>

      <div
        className="ide-divisor"
        role="separator"
        aria-orientation="vertical"
        onPointerDown={(e) => arrastar(e, true)}
      />

      <div className="ide-centro">
        <div className="ide-abas">
          {abas.map((aba) => (
            <div
              key={aba.chave}
              className={aba.chave === ativa ? "ide-aba is-ativa" : "ide-aba"}
              onClick={() => setAtiva(aba.chave)}
              onMouseDown={(e) => {
                // Botão do meio fecha a aba, como em todo navegador.
                if (e.button !== 1) return;
                e.preventDefault();
                fecharAba(aba.chave);
              }}
              role="tab"
              aria-selected={aba.chave === ativa}
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === "Enter") setAtiva(aba.chave);
                if (e.key === "Delete") fecharAba(aba.chave);
              }}
            >
              {aba.tipo === "diff" && (
                <span
                  className="ide-aba-diff"
                  title={aba.base === "cabeca" ? t("ide.base.cabeca") : t("ide.base.indice")}
                >
                  <Icon name="camadas" />
                </span>
              )}
              <span className="ide-aba-nome">{aba.nome}</span>
              <button
                type="button"
                className="icon-only ide-aba-x"
                title={t("ide.fecharAba")}
                onClick={(e) => {
                  e.stopPropagation();
                  fecharAba(aba.chave);
                }}
              >
                <Icon name="cross" />
              </button>
              {aba.texto !== aba.gravado && <span className="ide-aba-ponto" title={t("ide.naoSalvo")} />}
              {aba.tipo === "arquivo" && aba.somenteLeitura && (
                <span className="ide-aba-cadeado" title={t("ide.somenteLeitura")}>
                  <Icon name="lock" />
                </span>
              )}
            </div>
          ))}
          <span className="ide-abas-fim" />
          {sujas.length > 0 && (
            <button
              type="button"
              className="ide-mini"
              onClick={() => {
                for (const aba of sujas) void salvar(aba.chave);
              }}
            >
              <Icon name="check" />
              {t("ide.salvarTudo", { n: sujas.length })}
            </button>
          )}
          <button type="button" className="ide-mini" onClick={() => setSeletor(true)}>
            <Icon name="search" />
            {t("ide.abrirArquivo")}
          </button>
        </div>

        <div className="ide-corpo">
          {erro !== null && (
            <p className="ide-error" role="alert">
              <Icon name="warning" />
              {erro}
              <button type="button" className="icon-only" onClick={() => setErro(null)}>
                <Icon name="cross" />
              </button>
            </p>
          )}
          {emConflito.length > 0 && abaAtiva?.erro && (
            <div className="ide-fitape" role="alert">
              <Icon name="warning" />
              <span>{abaAtiva.erro}</span>
              <button type="button" className="ide-mini" onClick={() => void reler(abaAtiva.chave)}>
                <Icon name="refresh" />
                {t("ide.reler")}
              </button>
              <button type="button" className="ide-mini" onClick={() => void salvar(abaAtiva.chave)}>
                {t("ide.manterMeu")}
              </button>
            </div>
          )}
          {pedindo !== null && pedindo.chave === abaAtiva?.chave && (
            <form
              className="ide-assistente"
              aria-label={t("ide.editarComAssistente")}
              onSubmit={(evento) => {
                evento.preventDefault();
                void pedirEdicao();
              }}
            >
              <Icon name="spark" />
              <input
                className="ide-assistente-campo"
                autoFocus
                value={instrucao}
                disabled={gerando}
                placeholder={t("ide.editarPlaceholder")}
                onChange={(evento) => setInstrucao(evento.target.value)}
                onKeyDown={(evento) => {
                  if (evento.key === "Escape") {
                    evento.preventDefault();
                    evento.stopPropagation();
                    cancelarEdicao();
                  }
                }}
              />
              {gerando && <span className="ide-assistente-estado">{t("ide.editarGerando")}</span>}
              <button type="button" className="ide-mini" onClick={cancelarEdicao}>
                {t("ide.editarCancelar")}
              </button>
            </form>
          )}
          {abaAtiva?.tipo === "diff" ? (
            <DiffDeCodigo
              chave={abaAtiva.chave}
              caminho={abaAtiva.relativo ?? abaAtiva.caminho}
              nome={abaAtiva.relativo ?? abaAtiva.nome}
              linguagem={abaAtiva.linguagem}
              esquerda={abaAtiva.original?.conteudo ?? ""}
              direita={abaAtiva.texto}
              nota={abaAtiva.nota ?? null}
              somadas={abaAtiva.somadas ?? 0}
              removidas={abaAtiva.removidas ?? 0}
              rotulo={abaAtiva.base === "cabeca" ? t("ide.base.cabeca") : t("ide.base.indice")}
              quebra={quebra}
              onAbrirArquivo={() => void abrir(abaAtiva.caminho)}
              onCursor={(linha, coluna) => setCursor({ linha, coluna })}
            />
          ) : abaAtiva ? (
            <EditorDeCodigo
              chave={abaAtiva.chave}
              conteudo={abaAtiva.texto}
              linguagem={abaAtiva.linguagem}
              trancado={abaAtiva.somenteLeitura}
              ponto={ponto && ponto.caminho === abaAtiva.caminho ? ponto : null}
              quebra={quebra}
              onAlternarQuebra={alternarQuebra}
              onTexto={(texto) =>
                setAbas((atual) =>
                  atual.map((item) => (item.chave !== abaAtiva.chave ? item : { ...item, texto })),
                )
              }
              onCursor={(linha, coluna) => setCursor({ linha, coluna })}
              onSelecao={(marcada) =>
                setSelecao(marcada === null ? null : { chave: abaAtiva.chave, selecao: marcada })
              }
              onPerguntar={onPerguntar}
              onEditar={(alvo) => {
                setInstrucao("");
                setPedindo({ ...alvo, chave: abaAtiva.chave });
              }}
              proposta={proposta?.chave === abaAtiva.chave ? proposta : null}
              problemas={problemasDaAba}
              onPropostaFim={(como) => {
                setProposta(null);
                if (como === "trecho-mudou") setErro(t("ide.editarTrechoMudou"));
              }}
              onSalvar={() => void salvar(abaAtiva.chave)}
            />
          ) : (
            <div className="ide-sem-aba">
              <Icon name="file" />
              <p>{t("ide.nenhumaAba")}</p>
            </div>
          )}
        </div>

        {rodape !== null && (
          <div
            className="ide-divisor ide-divisor--chao"
            role="separator"
            aria-orientation="horizontal"
            onPointerDown={(e) => arrastar(e, false)}
          />
        )}
        {rodape !== null && (
          <div className="ide-rodape" style={{ height: `${altura}px` }}>
            <div className="ide-panel-head">
              {(
                [
                  ["terminal", t("ide.terminal")],
                  ["problemas", t("ide.problemas")],
                ] as [Rodape, string][]
              ).map(([chave, rotulo]) => (
                <button
                  key={chave}
                  type="button"
                  className={rodape === chave ? "ide-chip is-ativo" : "ide-chip"}
                  onClick={() => setRodape(chave)}
                >
                  {rotulo}
                </button>
              ))}
              <span className="ide-abas-fim" />
              <button
                type="button"
                className="icon-only"
                title={t("ide.fecharPainel")}
                onClick={() => setRodape(null)}
              >
                <Icon name="cross" />
              </button>
            </div>
            {/* O terminal fica montado mesmo quando a outra aba está à frente:
                desmontar mataria a casca, e um `npm run dev` não morre porque a
                pessoa foi olhar os problemas. */}
            <PainelDeTerminal raiz={raiz} visivel={rodape === "terminal"} />
            {rodape === "problemas" && (
              <PainelDeProblemas
                sinal={sinal}
                raiz={raiz}
                onPular={pular}
                onProblemas={setFila}
              />
            )}
          </div>
        )}

        <footer className="ide-status">
          <span className="ide-porta-situacao">
            <button
              type="button"
              className={menu ? "ide-status-item is-ativo" : "ide-status-item"}
              onClick={() => setMenu((v) => !v)}
              title={raiz ?? t("ide.abrirProjeto")}
              aria-expanded={menu}
            >
              <Icon name="folder" />
              {estado.nome}
            </button>
            {menu && (
              <>
                <span
                  className="ide-menu-fundo"
                  onPointerDown={() => setMenu(false)}
                />
                <div className="ide-menu" role="menu">
                  <button type="button" role="menuitem" onClick={() => void escolherPasta()}>
                    <Icon name="folder" />
                    {t("ide.abrirPasta")}
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setMenu(false);
                      setSeletor(true);
                    }}
                  >
                    <Icon name="search" />
                    {t("ide.irAoArquivo")}
                  </button>
                  {estado.recentes.length > 0 && (
                    <ul className="ide-menu-recentes">
                      {estado.recentes.map((rec) => (
                        <li key={rec.caminho}>
                          <button
                            type="button"
                            role="menuitem"
                            disabled={rec.caminho === raiz}
                            onClick={() => {
                              setMenu(false);
                              void abrirProjeto(rec.caminho);
                            }}
                          >
                            <Icon name="clock" />
                            <span className="ide-recente-nome">{rec.nome}</span>
                            <span className="ide-recente-caminho">{rec.caminho}</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                  <button type="button" role="menuitem" onClick={fecharProjeto}>
                    <Icon name="cross" />
                    {t("ide.fecharProjeto")}
                  </button>
                </div>
              </>
            )}
          </span>
          {erro !== null && (
            <span className="ide-status-item ide-status-item--erro" title={erro}>
              <Icon name="warning" />
              {erro}
            </span>
          )}
          {abaAtiva && (
            <>
              <span className="ide-status-item">{abaAtiva.linguagem || "texto"}</span>
              <span className="ide-status-item">
                {abaAtiva.somenteLeitura
                  ? t("ide.somenteLeitura")
                  : abaAtiva.texto !== abaAtiva.gravado
                    ? t("ide.naoSalvo")
                    : t("ide.salvo")}
              </span>
              {cursor && (
                <span className="ide-status-item" title={t("ide.posicao")}>
                  {cursor.linha}:{cursor.coluna}
                </span>
              )}
              <button
                type="button"
                className={quebra ? "ide-status-item is-ativo" : "ide-status-item"}
                onClick={alternarQuebra}
              >
                {quebra ? t("ide.quebraSim") : t("ide.quebraNao")}
              </button>
              <button
                type="button"
                className={partilhar ? "ide-status-item is-ativo" : "ide-status-item"}
                aria-pressed={partilhar}
                title={partilhar ? t("ide.partilharSim") : t("ide.partilharNao")}
                onClick={() => setPartilhar((atual) => !atual)}
              >
                <Icon name="eye" />
                {partilhar &&
                  (selecaoAtiva
                    ? t("ide.assistenteVeLinhas", {
                        de: selecaoAtiva.de,
                        ate: selecaoAtiva.ate,
                      })
                    : t("ide.assistenteVe"))}
              </button>
              <button
                type="button"
                className="ide-status-item"
                title={t("ide.perguntarSobre")}
                onClick={() => {
                  setPartilhar(true);
                  onPerguntar();
                }}
              >
                <Icon name="conversa" />
              </button>
            </>
          )}
          <span className="ide-abas-fim" />
          {sujas.length > 0 && <span className="ide-status-item">{t("ide.naoSalvo")} · {sujas.length}</span>}
          <span className="ide-status-item">
            {abas.length === 1 ? t("ide.umaAba") : `${abas.length} ${t("ide.abas")}`}
          </span>
        </footer>
      </div>

      {seletor && (
        <SeletorDeArquivos
          onAbrir={(caminho) => void abrir(caminho)}
          onClose={() => setSeletor(false)}
        />
      )}

      {fechando && (
        <div className="modal" role="dialog" aria-modal="true" aria-label={t("ide.guardarAntes")}>
          <div className="modal-card ide-porta">
            <p>{t("ide.guardarAntes")}</p>
            <div className="ide-porta-acoes">
              <button
                type="button"
                className="primary"
                onClick={() => {
                  void salvar(fechando);
                  setFechando(null);
                }}
              >
                {t("ide.salvar")}
              </button>
              <button type="button" className="danger" onClick={() => descartar(fechando)}>
                {t("ide.descartar")}
              </button>
              <button type="button" onClick={() => setFechando(null)}>
                {t("geral.cancelar")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
