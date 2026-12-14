import { useEffect, useRef } from "react";
import { Compartment, EditorState } from "@codemirror/state";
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
import { foldGutter, foldKeymap, syntaxHighlighting } from "@codemirror/language";
import { gotoLine, highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { MergeView, goToNextChunk, goToPreviousChunk } from "@codemirror/merge";
import { FRASES, gramaticaDe, realce } from "../lib/gramaticas";
import { useT } from "../lib/i18n";
import { Icon } from "./Icon";

interface Props {
  /** Identidade da aba: o mesmo arquivo contra a cabeça e contra o índice são
   * duas abas, e uma delas não pode herdar o documento da outra. */
  chave: string;
  caminho: string;
  nome: string;
  linguagem: string;
  /** A coluna da esquerda: o arquivo como a base do git o tem. */
  esquerda: string;
  /** A coluna da direita: o trabalho, ou o índice. */
  direita: string;
  /** O que o git respondeu quando duas colunas não têm o que desenhar — um
   * binário, um arquivo que ele não corta em linhas. Texto dele, não daqui. */
  nota: string | null;
  somadas: number;
  removidas: number;
  /** `cabeça` ou `índice`: a base que a coluna da esquerda mostra. */
  rotulo: string;
  quebra: boolean;
  onAbrirArquivo: () => void;
  onCursor: (linha: number, coluna: number) => void;
}

/// A cor de uma linha do diff unificado. Os cabeçalhos do próprio arquivo
/// (`--- a/…`, `+++ b/…`) também começam com sinal, e pintá-los de verde e
/// vermelho daria uma soma visual que o contador do Rust — que os deixa fora da
/// conta — nunca anunciou.
function classeDaLinha(linha: string) {
  if (linha.startsWith("+++") || linha.startsWith("---")) return "linha-neutra";
  if (linha.startsWith("+")) return "linha-soma";
  if (linha.startsWith("-")) return "linha-subtracao";
  if (linha.startsWith("@@")) return "linha-fachada";
  return "linha-neutra";
}

function trocarTexto(view: EditorView, texto: string) {
  const atual = view.state.doc.toString();
  if (atual === texto) return;
  view.dispatch({ changes: { from: 0, to: atual.length, insert: texto } });
}

/// A aba de diff: os dois documentos lado a lado, alinhados linha a linha, com o
/// que mudou marcado nas duas colunas e no filete entre elas. É o mesmo
/// `MergeView` que serve a uma resolução de conflito — aqui ele lê as duas bases
/// que o git separou em vez de um texto de hunk pintado à mão linha por linha.
///
/// As duas colunas são leitura: o que se escreve no arquivo se escreve na aba do
/// arquivo, e a barra tem o botão que leva até ela. Um diff editável ao lado de
/// uma aba do mesmo arquivo seriam dois donos para o mesmo texto.
export function DiffDeCodigo({
  chave,
  caminho,
  nome,
  linguagem,
  esquerda,
  direita,
  nota,
  somadas,
  removidas,
  rotulo,
  quebra,
  onAbrirArquivo,
  onCursor,
}: Props) {
  const t = useT();
  const host = useRef<HTMLDivElement | null>(null);
  const merge = useRef<MergeView | null>(null);
  const aoCursor = useRef(onCursor);
  aoCursor.current = onCursor;
  // A gramática já baixada deste tipo de arquivo, e os dois compartimentos da
  // vista montada: um lado e outro são estados separados.
  const gramatica = useRef<Extension[]>([]);
  const lados = useRef<{ idioma: Compartment; quebra: Compartment }[]>([]);
  // O que a tela mandou na última renderização, lido por quem monta a vista:
  // virar a quebra reconfigura, não recria.
  const quebraLigada = useRef(quebra);
  quebraLigada.current = quebra;

  useEffect(() => {
    const caixa = host.current;
    if (!caixa || nota !== null) return;
    const par: { idioma: Compartment; quebra: Compartment }[] = [];
    const coluna = (): Extension[] => {
      const idioma = new Compartment();
      const quebraAtual = new Compartment();
      par.push({ idioma, quebra: quebraAtual });
      return [
        lineNumbers(),
        highlightActiveLineGutter(),
        foldGutter(),
        drawSelection(),
        dropCursor(),
        rectangularSelection(),
        highlightActiveLine(),
        highlightSelectionMatches(),
        search({ top: true }),
        syntaxHighlighting(realce),
        EditorState.allowMultipleSelections.of(true),
        // `readOnly` e não `editable: false`: o cursor anda, o texto seleciona e
        // copia — o que some é a tecla que escreve.
        EditorState.readOnly.of(true),
        EditorState.phrases.of(FRASES),
        idioma.of(gramatica.current),
        quebraAtual.of(quebraLigada.current ? [EditorView.lineWrapping] : []),
        keymap.of([
          // F7 é a navegação do VS Code entre mudanças, e ela mora no mapa de
          // cada coluna: de qualquer uma das duas o salto é para o próximo bloco
          // que o diff desenhou.
          { key: "F7", run: goToNextChunk, preventDefault: true },
          { key: "Shift-F7", run: goToPreviousChunk, preventDefault: true },
          { key: "Mod-g", scope: "editor", run: gotoLine, preventDefault: true },
          ...searchKeymap,
          ...foldKeymap,
        ]),
        EditorView.updateListener.of((atualizacao) => {
          if (!atualizacao.selectionSet) return;
          const cabeca = atualizacao.state.selection.main.head;
          const linha = atualizacao.state.doc.lineAt(cabeca);
          aoCursor.current(linha.number, cabeca - linha.from + 1);
        }),
      ];
    };
    const instancia = new MergeView({
      a: { doc: esquerda, extensions: coluna() },
      b: { doc: direita, extensions: coluna() },
      parent: caixa,
      highlightChanges: true,
      gutter: true,
      collapseUnchanged: { margin: 3, minSize: 6 },
    });
    merge.current = instancia;
    lados.current = par;
    return () => {
      instancia.destroy();
      if (merge.current === instancia) merge.current = null;
      lados.current = [];
    };
    // `esquerda` e `direita` de fora de propósito: o documento acompanha a vista
    // no efeito abaixo, que não desfaz o que a pessoa já estava lendo.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chave, nota]);

  // O git mudou de ideia — encenar, desencenar, commitar — ou o disco mudou: o
  // documento entra na vista que já está montada. Recriar aqui jogaria a rolagem
  // para o topo no meio da leitura.
  useEffect(() => {
    const instancia = merge.current;
    if (!instancia) return;
    trocarTexto(instancia.a, esquerda);
    trocarTexto(instancia.b, direita);
  }, [esquerda, direita, nota]);

  useEffect(() => {
    let vivo = true;
    const aplicar = (extensoes: Extension[]) => {
      const instancia = merge.current;
      if (!instancia) return;
      instancia.a.dispatch({ effects: lados.current[0]?.idioma.reconfigure(extensoes) });
      instancia.b.dispatch({ effects: lados.current[1]?.idioma.reconfigure(extensoes) });
    };
    const carregar = gramaticaDe(linguagem, caminho);
    if (!carregar) {
      gramatica.current = [];
      aplicar([]);
      return;
    }
    void carregar().then((extensoes) => {
      if (!vivo) return;
      gramatica.current = extensoes;
      aplicar(extensoes);
    });
    return () => {
      vivo = false;
    };
  }, [linguagem, caminho]);

  useEffect(() => {
    const instancia = merge.current;
    if (!instancia) return;
    const views = [instancia.a, instancia.b];
    for (const [i, lado] of lados.current.entries()) {
      const view = views[i];
      if (!view || view.lineWrapping === quebra) continue;
      view.dispatch({ effects: lado.quebra.reconfigure(quebra ? [EditorView.lineWrapping] : []) });
    }
  }, [quebra]);

  function pular(proximo: boolean) {
    const instancia = merge.current;
    if (!instancia) return;
    (proximo ? goToNextChunk : goToPreviousChunk)(instancia.b);
  }

  return (
    <div className="ide-diff-aba">
      <header className="ide-diff-topo">
        <span className="ide-diff-nome" title={caminho}>
          {nome}
        </span>
        <span className="ide-chip">{rotulo}</span>
        <span className="ide-contagens">
          <span className="ide-soma">+{somadas}</span>
          <span className="ide-subtracao">−{removidas}</span>
        </span>
        <span className="ide-flex" />
        {nota === null && (
          <>
            <button
              type="button"
              className="icon-only"
              title={t("ide.trocaAnterior")}
              onClick={() => pular(false)}
            >
              <Icon name="chevron-alto" />
            </button>
            <button
              type="button"
              className="icon-only"
              title={t("ide.trocaProxima")}
              onClick={() => pular(true)}
            >
              <Icon name="chevron" />
            </button>
          </>
        )}
        <button type="button" className="ide-mini" title={t("ide.editar")} onClick={onAbrirArquivo}>
          <Icon name="pencil" />
          {t("ide.editar")}
        </button>
      </header>
      {nota !== null ? (
        <pre className="ide-diff-texto">
          {nota.split("\n").map((linha, i) => (
            <span key={i} className={classeDaLinha(linha)}>
              {linha}
              {"\n"}
            </span>
          ))}
        </pre>
      ) : (
        <div className="editor-host ide-diff-corpo" ref={host} data-caminho={caminho} />
      )}
    </div>
  );
}
