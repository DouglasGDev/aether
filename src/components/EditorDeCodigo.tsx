import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Compartment, EditorSelection, EditorState } from "@codemirror/state";
import type { Extension } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";
import {
  defaultKeymap,
  deleteLine,
  history,
  historyKeymap,
  indentWithTab,
  redo,
  selectParentSyntax,
  toggleBlockComment,
  toggleLineComment,
} from "@codemirror/commands";
import {
  bracketMatching,
  foldGutter,
  foldKeymap,
  indentOnInput,
  indentUnit,
  syntaxHighlighting,
} from "@codemirror/language";
import {
  gotoLine,
  highlightSelectionMatches,
  search,
  searchKeymap,
  selectSelectionMatches,
} from "@codemirror/search";
import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap } from "@codemirror/autocomplete";
import { getChunks, rejectChunk, unifiedMergeView } from "@codemirror/merge";
import { forceLinting, lintGutter, linter, type Diagnostic } from "@codemirror/lint";
import { FRASES, gramaticaDe, realce } from "../lib/gramaticas";
import { useT } from "../lib/i18n";
import type { AlvoDeEdicao, Ponto, Problema, PropostaDeEdicao, SelecaoDoEditor } from "../lib/types";
import { Icon } from "./Icon";

/// Texto colado no trecho, de cada lado, que vai com o pedido de edição. O Rust corta
/// de novo para o prompt; isto é só para não atravessar o IPC com o arquivo inteiro.
const CONTEXTO_DO_PEDIDO = 4_000;

/// O Home do VS Code em código indentado: a tecla leva ao começo do conteúdo, a
/// segunda volta ao column 0, e do meio da linha ela só pula o espaço da
/// frente. Um cursor só não chega a lugar nenhum, então cada cursor da seleção
/// faz a própria viagem.
function homeInteligente(view: EditorView, extenso: boolean): boolean {
  const { state } = view;
  const selecoes = state.selection.ranges.map((r) => {
    const linha = state.doc.lineAt(r.head);
    const conteudo = linha.from + (linha.text.length - linha.text.trimStart().length);
    const alvo = r.head === conteudo ? linha.from : conteudo;
    return extenso ? EditorSelection.range(r.anchor, alvo) : EditorSelection.cursor(alvo);
  });
  view.dispatch({
    selection: EditorSelection.create(selecoes, state.selection.mainIndex),
    scrollIntoView: true,
  });
  return true;
}

/// Ctrl+Shift+L com a palavra sob o cursor e nada marcado: o mapa de casa só
/// olha correspondências de uma seleção existente, e deixar a tecla muda nesse
/// caso é o que faz um editor parecer um bloco de texto.
function selecionarTudo(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.some((r) => !r.empty)) return selectSelectionMatches(view);
  const palavras = EditorSelection.create(
    state.selection.ranges.map((r) => state.wordAt(r.head) ?? EditorSelection.cursor(r.head)),
    state.selection.mainIndex,
  );
  if (palavras.ranges.every((r) => r.empty)) return false;
  view.dispatch({ selection: palavras });
  return selectSelectionMatches(view);
}

/// O espaço da frente de uma linha, que a linha nova herdada do Ctrl+Shift+Enter
/// tem de repetir para não nascer desalinhada do código embaixo dela.
function recuo(texto: string): string {
  return texto.slice(0, texto.length - texto.trimStart().length);
}

/// Ctrl+Shift+Enter do VS Code: abre uma linha vazia acima de cada cursor, no
/// recuo da linha que ela empurra para baixo, e leva o cursor para ela. O pacote
/// de casa só tem o caminho de baixo (`insertBlankLine`), e um editor que abre
/// linha para um lado tem de abrir para os dois.
function linhaAcima(view: EditorView): boolean {
  const { state } = view;
  /// A mesma cerca do `command` do pacote (@codemirror/commands/dist/index.js:16):
  /// `readOnly` é o estado que o IDE impõe para o próprio projeto, e um comando de
  /// casa que chama `view.dispatch` direto passa por cima dele. Medido na janela:
  /// sem esta linha o Ctrl+Shift+Enter criava linha numa aba cadeada.
  if (state.readOnly) return false;
  const mudancas: { from: number; insert: string }[] = [];
  const ponteiros: number[] = [];
  const vistas = new Set<number>();
  let empurra = 0;
  for (const rango of state.selection.ranges) {
    const linha = state.doc.lineAt(rango.head);
    if (vistas.has(linha.from)) continue;
    vistas.add(linha.from);
    const espaco = recuo(linha.text);
    /// O recuo vem antes da quebra: inserido no começo da linha do cursor ele
    /// forma a linha nova, e a quebra devolve a linha de baixo exatamente como
    /// ela era. Na ordem inversa a linha nasce vazia e o texto de baixo ganha um
    /// recuo que não é dele.
    mudancas.push({ from: linha.from, insert: espaco + "\n" });
    /// O `from` da mudança é coordenada do documento de antes e a seleção do de
    /// depois — por isso o deslocamento soma só no ponteiro, nunca no `from`.
    ponteiros.push(linha.from + empurra + espaco.length);
    empurra += espaco.length + 1;
  }
  if (!mudancas.length) return false;
  view.dispatch({
    changes: mudancas,
    selection: EditorSelection.create(
      ponteiros.map((pos) => EditorSelection.cursor(pos)),
      0,
    ),
    scrollIntoView: true,
  });
  return true;
}

/// Ctrl+L do VS Code: do cursor até o fim da linha no primeiro aperto, e da cada
/// aperto pega a linha inteira seguinte. O `selectLine` do pacote de casa marca a
/// linha e para ali, e sem estender a tecla não serve para nada em refactor.
function estenderLinha(view: EditorView): boolean {
  const { state } = view;
  const ultima = state.doc.lines;
  const selecoes = state.selection.ranges.map((rango) => {
    const fim = state.doc.lineAt(rango.to);
    if (rango.empty && rango.to < fim.to) return EditorSelection.range(rango.from, fim.to);
    if (fim.number === ultima) return EditorSelection.range(rango.from, fim.to);
    return EditorSelection.range(rango.from, state.doc.line(fim.number + 1).to);
  });
  view.dispatch({
    selection: EditorSelection.create(selecoes, state.selection.mainIndex),
    scrollIntoView: true,
  });
  return true;
}

/// Alt+Shift+I do VS Code — *Add Cursors to Line Ends*: uma seleção que atravessa
/// linhas vira um cursor no fim de cada uma delas, que é o jeito de mudar cinco
/// linhas de uma vez. Sem seleção de duas linhas a tecla não tem o que fazer, e
/// devolve `false` para não engolir o pressionamento à toa.
function cursoresNoFimDasLinhas(view: EditorView): boolean {
  const { state } = view;
  const atravessa = state.selection.ranges.some(
    (r) => !r.empty && state.doc.lineAt(r.from).number !== state.doc.lineAt(r.to).number,
  );
  if (!atravessa) return false;
  const ponteiros = new Set<number>();
  for (const rango of state.selection.ranges) {
    if (rango.empty) {
      ponteiros.add(rango.head);
      continue;
    }
    const inicio = state.doc.lineAt(rango.from).number;
    const fim = state.doc.lineAt(rango.to).number;
    for (let n = inicio; n <= fim; n++) ponteiros.add(state.doc.line(n).to);
  }
  view.dispatch({
    selection: EditorSelection.create(
      [...ponteiros].sort((a, b) => a - b).map((pos) => EditorSelection.cursor(pos)),
      0,
    ),
    scrollIntoView: true,
  });
  return true;
}

/// A unidade de recuo que o idioma do arquivo costuma usar, quando o arquivo
/// ainda não tem linha indentada nenhuma para dizer: o `.rs` e o `.py` querem
/// quatro espaços, o `.go` quer aba, e o resto da casa — TS, JSON, CSS, MD —
/// vive de dois.
const POR_IDIOMA: Record<string, string> = {
  rs: "    ",
  py: "    ",
  java: "    ",
  cs: "    ",
  go: "\t",
  cpp: "    ",
  c: "    ",
  php: "    ",
};

/// O recuo lido do próprio arquivo, como faz o VS Code: uma linha da frente com
/// aba é aba, e sem aba o divisor comum das larguras é a unidade. Sem isto o
/// `.rs` da casa — indentado em quatro pelo `cargo fmt` — abria com um Tab de
/// dois espaços, e cada linha digitada ali era um trabalho para o formatter.
function recuoDoArquivo(texto: string, linguagem: string): string {
  const larguras: number[] = [];
  for (const linha of texto.split("\n", 1000)) {
    const branco = /^[ \t]+/.exec(linha)?.[0] ?? "";
    if (!branco.length) continue;
    if (branco.includes("\t")) return "\t";
    larguras.push(branco.length);
  }
  if (!larguras.length) return POR_IDIOMA[linguagem] ?? "  ";
  const divisor = larguras.reduce((a, b) => gcd(a, b), larguras[0]);
  const unidade = Math.min(8, Math.max(2, divisor || 2));
  return " ".repeat(unidade);
}

function gcd(a: number, b: number): number {
  return b ? gcd(b, a % b) : a;
}

/** O vazio com identidade estável: um `[]` novo a cada render reacenderia o efeito
 * do lint sem nada para pintar. */
const NENHUM_PROBLEMA: Problema[] = [];

/** O diagnóstico do portador no ponto do documento. A linha chega 1-based da saída
 * do compilador e o documento pode ter andado desde a corrida: o que cai fora do
 * texto não pinta, e a lista do painel continua mostrando o que o portador falou. */
function diagsDoPortador(estado: EditorState, lista: readonly Problema[]): Diagnostic[] {
  const saem: Diagnostic[] = [];
  for (const p of lista) {
    if (p.linha < 1 || p.linha > estado.doc.lines) continue;
    const linha = estado.doc.line(p.linha);
    const cola = (coluna: number) =>
      Math.max(linha.from, Math.min(linha.from + Math.max(0, coluna - 1), linha.to));
    const de = cola(p.coluna);
    // Una célula o mais: o `tsc` aponta a coluna e não fecha intervalo, e uma
    // ondulina de largura zero não aparece na tela.
    const ate = Math.max(de + 1, p.fim ? cola(p.fim) : de);
    saem.push({
      from: de,
      to: Math.min(ate, linha.to),
      severity: p.severidade === "error" ? "error" : p.severidade === "warning" ? "warning" : "info",
      message: p.codigo ? `${p.mensagem} [${p.codigo}]` : p.mensagem,
      source: p.origem,
    });
  }
  return saem;
}

interface Props {
  /** Identidade da aba: é o caminho do arquivo, e trocar de aba troca o
   * documento e o histórico junto. */
  chave: string;
  conteudo: string;
  linguagem: string;
  /** O arquivo não pode ser alterado daqui: o cursor anda, a tecla não escreve. */
  trancado?: boolean;
  /** Salta para aqui quando a busca manda; `null` deixa o cursor em paz. */
  ponto?: Ponto | null;
  /** Quebra suave. O estado é da tela: o rodapé mostra a mesma tecla. */
  quebra?: boolean;
  /** Alt+Z pede a troca; quem decide e guarda é a tela. */
  onAlternarQuebra?: () => void;
  onTexto: (texto: string) => void;
  onCursor?: (linha: number, coluna: number) => void;
  /** A seleção principal, ou `null` quando ela é só um cursor. */
  onSelecao?: (selecao: SelecaoDoEditor | null) => void;
  /** Ctrl+Alt+I, o «abrir o chat» do VS Code: a conversa recebe o foco. */
  onPerguntar?: () => void;
  /** Ctrl+I, o «inline chat» do VS Code: pedir ao assistente uma reescrita do
   * trecho marcado. Sem seleção, o trecho é vazio no cursor — «escreva aqui». */
  onEditar?: (alvo: AlvoDeEdicao) => void;
  /** A proposta para revisar bloco a bloco, nesta aba. */
  proposta?: PropostaDeEdicao | null;
  /** Os diagnósticos do portador para este arquivo, na fila do painel. */
  problemas?: Problema[];
  /** A revisão acabou, ou não pôde começar porque o trecho mudou no meio-tempo. */
  onPropostaFim?: (como: "revisada" | "trecho-mudou") => void;
  onSalvar: () => void;
}

export function EditorDeCodigo({
  chave,
  conteudo,
  linguagem,
  trancado = false,
  ponto,
  quebra = false,
  onAlternarQuebra,
  onTexto,
  onCursor,
  onSelecao,
  onPerguntar,
  onEditar,
  proposta = null,
  problemas = NENHUM_PROBLEMA,
  onPropostaFim,
  onSalvar,
}: Props) {
  const t = useT();
  const aoEditar = useRef(onEditar);
  aoEditar.current = trancado ? undefined : onEditar;
  const aoPropostaFim = useRef(onPropostaFim);
  aoPropostaFim.current = onPropostaFim;
  // A revisão é um compartimento: entra e sai sem recriar o editor, então o Ctrl+Z
  // atravessa a proposta e volta ao texto de antes dela.
  const revisao = useRef(new Compartment());
  const revisando = useRef(false);
  // O lint mora em compartimento próprio: entrar e sair dele não toca no documento
  // nem no desfazer, e sem problemas a tela fica exatamente como era antes.
  const raia = useRef(new Compartment());
  const lintMontado = useRef(false);
  const aosProblemas = useRef<readonly Problema[]>(NENHUM_PROBLEMA);
  aosProblemas.current = problemas;
  // Uma vez só: o `linter` é uma extensão, e recriá-la a cada render reacenderia o
  // lint do editor inteiro. A lista entra pela ref, não pelo fechamento.
  const [lintador] = useState(() =>
    linter((v) => diagsDoPortador(v.state, aosProblemas.current), { delay: 0 }),
  );
  /** Blocos ainda por decidir; `null` fora da revisão. */
  const [blocos, setBlocos] = useState<number | null>(null);
  const caixas = useRef<HTMLDivElement | null>(null);
  const view = useRef<EditorView | null>(null);
  // Os callbacks moram em refs: um EditorView recriado a cada render perderia o
  // histórico de desfazer e o foco de quem digita.
  const aoTexto = useRef(onTexto);
  const aoSalvar = useRef(onSalvar);
  const aoCursor = useRef(onCursor);
  const aoQuebra = useRef(onAlternarQuebra);
  const aoSelecao = useRef(onSelecao);
  const aoPerguntar = useRef(onPerguntar);
  aoTexto.current = onTexto;
  aoSalvar.current = onSalvar;
  aoCursor.current = onCursor;
  aoQuebra.current = onAlternarQuebra;
  aoSelecao.current = onSelecao;
  aoPerguntar.current = onPerguntar;

  const idioma = useRef(new Compartment());
  // Um compartimento para a quebra: ligar linha quebrada tem de ser virar um
  // botão, e não recriar o editor — histórico e foco não podem morrer ali.
  const quebraAtual = useRef(new Compartment());
  // O que a tela mandou na última renderização. Lido no efeito que monta a
  // instância, que não pode depender dele: virar a quebra reconfigura, não
  // recria.
  const quebraLigada = useRef(quebra);
  quebraLigada.current = quebra;
  // A gramática já baixada deste tipo de arquivo: uma aba nova do mesmo tipo
  // monta com ela no estado, senão o segundo `.rs` da sessão sairia cinza.
  const gramatica = useRef<Extension[]>([]);
  // O texto que nós mesmos publicamos volta como prop. Sem esta marca, o eco
  // reescreveria o documento no meio de uma composição e jogaria o cursor fora.
  const publicado = useRef(conteudo);

  const extensoes = useMemo<Extension[]>(
    () => [
      lineNumbers(),
      highlightActiveLineGutter(),
      foldGutter(),
      history(),
      drawSelection(),
      dropCursor(),
      rectangularSelection(),
      // Alt+clique acrescenta um cursor, como no VS Code. O gesto de casa é
      // Ctrl+clique, e quem chega do editor de referência clica com Alt e não
      // vê nada acontecer — o que parece bug de multi-cursor é só a tecla errada.
      EditorView.clickAddsSelectionRange.of((evento) => evento.altKey),
      indentOnInput(),
      bracketMatching(),
      closeBrackets(),
      autocompletion(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      // O painel de buscar e substituir dentro do arquivo. Sem a extensão o
      // `searchKeymap` tinha as teclas mas não tinha o estado em que elas
      // mexem: Ctrl+F não abria nada.
      search({ top: true }),
      syntaxHighlighting(realce),
      // Um cursor só não é um editor: multi-seleção é o chão de tudo que o
      // VS Code faz com o mouse e com Ctrl+D, e o CodeMirror vem com ela
      // desligada por padrão.
      EditorState.allowMultipleSelections.of(true),
      EditorState.phrases.of(FRASES),
      keymap.of([
        { key: "Mod-s", run: () => { aoSalvar.current(); return true; }, preventDefault: true },
        // Os atalhos do VS Code entram antes dos mapas de casa porque alguns
        // batem: o `Mod-g` do searchKeymap é o próximo-acerto *com o painel
        // aberto* (escopo), e aqui é a linha — o painel continua com o F3 dele.
        { key: "Mod-g", scope: "editor", run: gotoLine, preventDefault: true },
        { key: "Mod-/", run: toggleLineComment, preventDefault: true },
        { key: "Mod-Shift-/", run: toggleBlockComment, preventDefault: true },
        { key: "Mod-Shift-k", run: deleteLine, preventDefault: true },
        { key: "Mod-Shift-l", run: selecionarTudo, preventDefault: true },
        // Alt+Shift+I é *Add Cursors to Line Ends* no VS Code, não "selecionar
        // todas as ocorrências" — o que a tecla fazia aqui antes era o Ctrl+Shift+L
        // de cima com outro nome, e a tecla de verdade do refactor estava muda.
        { key: "Alt-Shift-i", run: cursoresNoFimDasLinhas, preventDefault: true },
        // As outras três linhas do VS Code que o mapa de casa não tem: a linha
        // acima, a seleção que estende linha a linha e o Ctrl+Shift+Z do refazer
        // (o de casa é Ctrl+Y no Windows, que é o do Ctrl+Shift+Z no macOS).
        { key: "Mod-Shift-Enter", run: linhaAcima, preventDefault: true },
        { key: "Mod-l", run: estenderLinha, preventDefault: true },
        { key: "Mod-Shift-z", run: redo, preventDefault: true },
        // Ctrl+Shift+→ do VS Code = *Select by Line/Token* (smart select): pega o
        // nó da sintaxe sob o cursor. O Shrink (←) não tem comando equivalente no
        // CodeMirror, então a tecla fica com o navegador.
        { key: "Shift-Alt-ArrowRight", run: selectParentSyntax, preventDefault: true },
        { key: "Home", run: (v) => homeInteligente(v, false), preventDefault: true },
        { key: "Shift-Home", run: (v) => homeInteligente(v, true), preventDefault: true },
        { key: "Alt-z", run: () => { aoQuebra.current?.(); return true; }, preventDefault: true },
        { key: "Mod-Alt-i", run: () => { aoPerguntar.current?.(); return true; }, preventDefault: true },
        {
          // Antes do mapa de casa, onde Mod-i é crescer a seleção pela sintaxe — que
          // aqui continua no Shift+Alt+→, a tecla do VS Code para isso.
          key: "Mod-i",
          run: (v) => {
            const editar = aoEditar.current;
            if (!editar || revisando.current) return false;
            const { from, to } = v.state.selection.main;
            editar({
              de: from,
              ate: to,
              trecho: v.state.sliceDoc(from, to),
              antes: v.state.sliceDoc(Math.max(0, from - CONTEXTO_DO_PEDIDO), from),
              depois: v.state.sliceDoc(to, Math.min(v.state.doc.length, to + CONTEXTO_DO_PEDIDO)),
            });
            return true;
          },
          preventDefault: true,
        },
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        ...foldKeymap,
        ...completionKeymap,
        indentWithTab,
      ]),
      EditorView.updateListener.of((atualizacao) => {
        if (atualizacao.docChanged) {
          const texto = atualizacao.state.doc.toString();
          publicado.current = texto;
          aoTexto.current(texto);
        }
        if (revisando.current && (atualizacao.docChanged || atualizacao.transactions.length > 0)) {
          setBlocos(getChunks(atualizacao.state)?.chunks.length ?? 0);
        }
        if (atualizacao.selectionSet) {
          const estado = atualizacao.state;
          const principal = estado.selection.main;
          const linha = estado.doc.lineAt(principal.head);
          aoCursor.current?.(linha.number, principal.head - linha.from + 1);
          aoSelecao.current?.(
            principal.empty
              ? null
              : {
                  de: estado.doc.lineAt(principal.from).number,
                  ate: estado.doc.lineAt(principal.to).number,
                  texto: estado.sliceDoc(principal.from, principal.to),
                },
          );
        }
      }),
    ],
    [],
  );

  // Uma aba é um editor: trocar de arquivo troca o documento e o histórico
  // junto, senão o Ctrl+Z da volta do `main.rs` desfaz o que foi escrito no
  // teste que já fechou.
  useEffect(() => {
    const host = caixas.current;
    if (!host) return;
    // Um editor novo nasce com o compartimento da revisão vazio.
    revisando.current = false;
    setBlocos(null);
    lintMontado.current = false;
    publicado.current = conteudo;
    const recuo = indentUnit.of(recuoDoArquivo(conteudo, linguagem));
    const instancia = new EditorView({
      state: EditorState.create({
        doc: conteudo,
        // Os dois compartimentos entram montados com o valor de agora: a aba
        // nova de um tipo já visto precisa nascer com a gramática dela, e a
        // quebra suave não pode se apagar sozinha ao trocar de arquivo.
        extensions: [
          ...extensoes,
          // Uma aba é um recuo: lido do arquivo no instante em que ele abriu, e
          // não mexido depois — quem muda a tabulação do arquivo muda por
          // decisão própria, não por o cursor ter passado numa linha vazia.
          EditorState.tabSize.of(4),
          recuo,
          idioma.current.of(gramatica.current),
          quebraAtual.current.of(quebraLigada.current ? EditorView.lineWrapping : []),
          revisao.current.of([]),
          raia.current.of([]),
          // `readOnly` e não `editable: false`: o cursor continua andando e o
          // texto continua selecionável para copiar — o que some é a tecla
          // escrever, que é exatamente o que se quer de uma aba trancada.
          ...(trancado ? [EditorState.readOnly.of(true)] : []),
        ],
      }),
      parent: host,
    });
    view.current = instancia;
    return () => {
      instancia.destroy();
      if (view.current === instancia) view.current = null;
    };
    // `conteudo` entra de propósito: é a leitura inicial desta aba, e o efeito
    // roda quando `chave` muda — um reabrir do mesmo arquivo vem por `ponto`.
    // `linguagem` fica fora de disseno: ela só muda junto com o caminho, e
    // recriar o editor por uma troca de sufixo mataria o desfazer de quem digita.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chave, extensoes, trancado]);

  // O disco falou mais alto que a janela: o agente editou este arquivo, ou ele
  // foi reaberto. Só reescrevemos quando a mudança não saiu daqui.
  useEffect(() => {
    const instancia = view.current;
    if (!instancia) return;
    if (conteudo === publicado.current) return;
    publicado.current = conteudo;
    const atual = instancia.state.doc.toString();
    if (conteudo === atual) return;
    const marca = instancia.state.selection.main.head;
    instancia.dispatch({
      changes: { from: 0, to: atual.length, insert: conteudo },
      selection: { anchor: Math.min(marca, conteudo.length) },
    });
    instancia.focus();
  }, [conteudo]);

  // A fila do painel vira ondulina. O `linter` aqui não corre nada: ele só entrega
  // a lista que o portador já falou — quem mede é o compilador do projeto, e a
  // tecla que escreve continua sendo a de quem lê.
  useEffect(() => {
    const instancia = view.current;
    if (!instancia) return;
    const quer = problemas.length > 0;
    if (quer !== lintMontado.current) {
      lintMontado.current = quer;
      instancia.dispatch({
        effects: raia.current.reconfigure(quer ? [lintador, lintGutter()] : []),
      });
    }
    if (quer) forceLinting(instancia);
  }, [problemas, chave]);

  // A gramática deste arquivo: o sufixo primeiro e, quando o sufixo não existe,
  // o nome inteiro — é o `Dockerfile` e o `.env` da raiz, que o Rust devolve sem
  // linguagem nenhuma e chegavam cinzentos.
  useEffect(() => {
    let vivo = true;
    const carregar = gramaticaDe(linguagem, chave);
    if (!carregar) {
      gramatica.current = [];
      view.current?.dispatch({ effects: idioma.current.reconfigure([]) });
      return;
    }
    void carregar().then((extensoes) => {
      if (!vivo) return;
      gramatica.current = extensoes;
      view.current?.dispatch({ effects: idioma.current.reconfigure(extensoes) });
    });
    return () => {
      vivo = false;
    };
  }, [linguagem, chave]);

  // A tecla vira, a tela decide, o compartimento troca: quebrar linha não pode
  // recriar o EditorView — histórico de desfazer e o foco de quem digita
  // morrirem ali é o jeito antigo de fazer isso parecer um bug do editor.
  useEffect(() => {
    const instancia = view.current;
    if (!instancia || instancia.lineWrapping === quebra) return;
    instancia.dispatch({
      effects: quebraAtual.current.reconfigure(quebra ? EditorView.lineWrapping : []),
    });
  }, [quebra]);

  useEffect(() => {
    const instancia = view.current;
    if (!instancia || !ponto) return;
    const linha = Math.min(Math.max(ponto.linha, 1), instancia.state.doc.lines);
    const registro = instancia.state.doc.line(linha);
    const coluna = Math.min(Math.max(ponto.coluna - 1, 0), registro.length);
    const alvo = registro.from + coluna;
    instancia.dispatch({ selection: { anchor: alvo }, scrollIntoView: true });
    instancia.focus();
  }, [ponto]);

  /// Sai da revisão. Aceitar é ficar com o documento como está — os blocos já
  /// recusados voltaram um a um; recusar devolve os que sobraram, também um a um, para
  /// o desfazer e o cursor continuarem de pé.
  const encerrar = useCallback((aceitar: boolean) => {
    const instancia = view.current;
    if (!instancia || !revisando.current) return;
    if (!aceitar) {
      for (let volta = 0; volta < 10_000; volta += 1) {
        const resto = getChunks(instancia.state)?.chunks ?? [];
        if (resto.length === 0) break;
        rejectChunk(instancia, resto[0].fromB);
      }
    }
    revisando.current = false;
    instancia.dispatch({ effects: revisao.current.reconfigure([]) });
    setBlocos(null);
    aoPropostaFim.current?.("revisada");
  }, []);

  // A proposta entra como edição do documento, com o original ao lado: a visão
  // unificada desenha cada bloco com os botões de aceitar e recusar dele.
  useEffect(() => {
    const instancia = view.current;
    if (!instancia || proposta === null) return;
    // O trecho de onde o pedido saiu tem de estar lá ainda: escrito por cima do que
    // a pessoa digitou enquanto o modelo pensava, a proposta trocaria outra coisa.
    if (instancia.state.sliceDoc(proposta.de, proposta.ate) !== proposta.trecho) {
      aoPropostaFim.current?.("trecho-mudou");
      return;
    }
    const original = instancia.state.doc;
    revisando.current = true;
    instancia.dispatch({
      changes: { from: proposta.de, to: proposta.ate, insert: proposta.texto },
      effects: revisao.current.reconfigure(
        unifiedMergeView({ original, mergeControls: true, gutter: true }),
      ),
      scrollIntoView: true,
    });
    setBlocos(getChunks(instancia.state)?.chunks.length ?? 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [proposta?.n]);

  // Todos os blocos decididos um a um: a revisão acabou sozinha.
  useEffect(() => {
    if (blocos === 0) encerrar(true);
  }, [blocos, encerrar]);

  return (
    <>
      {blocos !== null && blocos > 0 && (
        <div className="ide-assistente" role="status">
          <Icon name="spark" />
          <span>{t("ide.propostaBlocos", { n: blocos })}</span>
          <button type="button" className="ide-mini" onClick={() => encerrar(true)}>
            {t("ide.propostaAceitarTudo")}
          </button>
          <button type="button" className="ide-mini" onClick={() => encerrar(false)}>
            {t("ide.propostaRecusarTudo")}
          </button>
        </div>
      )}
      <div
        className={trancado ? "editor-host is-trancado" : "editor-host"}
        ref={caixas}
        data-caminho={chave}
      />
    </>
  );
}
