import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type { SessaoDeTerminal } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  raiz: string | null;
  /** O painel fica montado atrás do outro; esconder não é desmontar. */
  visivel: boolean;
}

function paraB64(bytes: Uint8Array): string {
  let cru = "";
  for (const b of bytes) cru += String.fromCharCode(b);
  return btoa(cru);
}

function deB64(texto: string): Uint8Array {
  const cru = atob(texto);
  const bytes = new Uint8Array(cru.length);
  for (let i = 0; i < cru.length; i++) bytes[i] = cru.charCodeAt(i);
  return bytes;
}

/// O núcleo numera as sessões na ordem em que foram abertas (`s1`, `s2`, …) e a
/// lista vem de um HashMap, cuja ordem ninguém promete. Ordenar aqui é o que faz
/// «reaparelhar» pegar sempre a mesma casca — a mais velha ainda de pé.
function numeroDaSessao(id: string): number {
  return Number.parseInt(id.slice(1), 10) || 0;
}

function maisVelhaPrimeiro(a: SessaoDeTerminal, b: SessaoDeTerminal): number {
  return numeroDaSessao(a.sessao) - numeroDaSessao(b.sessao);
}

/// A casca real da IDE: um ConPTY do lado de lá, o xterm.js do lado de cá.
/// Os bytes viajam em base64 porque a saída de um programa não é texto — é
/// UTF-8 que pode partir um acento exatamente no meio de dois eventos.
export function PainelDeTerminal({ raiz, visivel }: Props) {
  const t = useT();
  const moldura = useRef<HTMLDivElement | null>(null);
  const [sessao, setSessao] = useState<string | null>(null);
  const [casca, setCasca] = useState("");
  const [pid, setPid] = useState<number | null>(null);
  const [morta, setMorta] = useState<number | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const sessaoRef = useRef<string | null>(null);
  sessaoRef.current = sessao;
  const [pedida, setPedida] = useState(0);
  /// As cascas que vivem no núcleo e não são desta tela. Um reload da webview não
  /// roda a limpeza do React: o ConPTY fica de pé sem dono, e sem esta lista ele só
  /// apareceria como um processo a mais na máquina.
  const [soltas, setSoltas] = useState<SessaoDeTerminal[]>([]);

  useEffect(() => {
    const dono = moldura.current;
    if (!dono) return;
    const termo = new Terminal({
      convertEol: false,
      cursorBlink: true,
      fontFamily:
        "ui-monospace, SFMono-Regular, Cascadia Mono, Consolas, monospace",
      fontSize: 13,
      scrollback: 4000,
      theme: { background: "transparent" },
    });
    const fit = new FitAddon();
    termo.loadAddon(fit);
    termo.open(dono);
    termRef.current = termo;
    fitRef.current = fit;
    return () => {
      termRef.current = null;
      fitRef.current = null;
      termo.dispose();
    };
  }, []);

  // A escuta é uma vez só para todas as sessões: o Rust manda o id no sinal.
  useEffect(() => {
    let vivo = true;
    let parar: (() => void) | null = null;
    api
      .terminalOuvir((sinal) => {
        if (!vivo) return;
        if (sinal.sessao !== sessaoRef.current) return;
        if (sinal.dados) termRef.current?.write(deB64(sinal.dados));
        if (sinal.codigo !== undefined) {
          setMorta(sinal.codigo);
          termRef.current?.writeln(
            `\r\n\x1b[90m${t("ide.cascaFechou")} (${sinal.codigo})\x1b[0m`,
          );
        }
        if (sinal.erro) {
          setErro(sinal.erro);
          termRef.current?.writeln(`\r\n\x1b[31m${sinal.erro}\x1b[0m`);
        }
      })
      .then((f) => {
        if (vivo) parar = f;
        else f();
      })
      .catch((e) => vivo && setErro(message(e)));
    return () => {
      vivo = false;
      parar?.();
    };
  }, [t]);

  // O que a pessoa digita — inclusive colar e o Enter — volta como bytes.
  useEffect(() => {
    const termo = termRef.current;
    if (!termo) return;
    const codificador = new TextEncoder();
    const escuta = termo.onData((dados) => {
      const id = sessaoRef.current;
      if (!id) return;
      api.terminalEscrever(id, paraB64(codificador.encode(dados))).catch((e) =>
        setErro(message(e)),
      );
    });
    return () => escuta.dispose();
  }, []);

  function ajustar(dono: string | null = sessaoRef.current) {
    const fit = fitRef.current;
    const termo = termRef.current;
    if (!fit || !termo) return;
    try {
      fit.fit();
    } catch {
      return;
    }
    if (!dono || termo.cols < 2 || termo.rows < 2) return;
    api
      .terminalRedimensionar(dono, termo.cols, termo.rows)
      .catch(() => undefined);
  }

  /// Quem lê a lista é esta tela. Sem dono explícito, o dono é o que a tela tem
  /// quando a resposta chega: ler o ref na hora da resposta é o que evita a
  /// corrida entre a lista da montagem e a da casca que acabou de abrir.
  function relerSoltas(dono: string | null = null) {
    api
      .terminalListar()
      .then((todas) => {
        const meu = dono ?? sessaoRef.current;
        setSoltas(
          todas
            .filter((s) => s.viva && s.sessao !== meu)
            .sort(maisVelhaPrimeiro),
        );
      })
      .catch((e) => setErro(message(e)));
  }

  /// Voltar para uma casca que já está de pé. O xterm começa limpo de propósito: o
  /// núcleo não guarda o histórico dela, então o que a linha cinza diz é a verdade
  /// — o que volta é o que a casca tiver a partir de agora.
  function reaparelhar(alvo: SessaoDeTerminal) {
    const termo = termRef.current;
    termo?.clear();
    termo?.writeln(`\r\n\x1b[90m${t("ide.reaparelhou")}\x1b[0m`);
    setSessao(alvo.sessao);
    setPid(alvo.pid);
    setMorta(null);
    setErro(null);
    termo?.focus();
    ajustar(alvo.sessao);
    relerSoltas(alvo.sessao);
  }

  /// Encerrar as cascas sem dono: são processos do dono que esta tela não lê e não
  /// fecha. `terminalFechar` devolve falso quando a sessão já era — isso não é
  /// falha; falha é o invoke recusar, e aí o motivo vai para a faixa de erro.
  function fecharSoltas() {
    void Promise.allSettled(
      soltas.map((s) => api.terminalFechar(s.sessao)),
    ).then((results) => {
      const recusada = results.find((resultado) => resultado.status === "rejected");
      if (recusada?.status === "rejected") setErro(message(recusada.reason));
      relerSoltas();
    });
  }

  // Ler a lista na montagem é o que traz as cascas sem dono para a tela: depois de
  // um reload a limpeza do React não roda, e o núcleo fica com processos de pé que
  // esta tela não sabe que tem.
  useEffect(() => {
    relerSoltas();
  }, []);

  // Abrir a casca pertence à pasta aberta: trocar de projeto é abrir outra.
  useEffect(() => {
    if (!raiz) return;
    let vivo = true;
    let id: string | null = null;
    const colunas = termRef.current?.cols ?? 80;
    const linhas = termRef.current?.rows ?? 24;
    api
      .terminalAbrir(Math.max(2, colunas), Math.max(2, linhas))
      .then((abertura) => {
        if (!vivo) {
          api.terminalFechar(abertura.sessao).catch(() => undefined);
          return;
        }
        setSessao(abertura.sessao);
        // O nome da casca, não o caminho inteiro: a barra diz o que está
        // rodando, e o caminho integral é informação de terminal, não de tela.
        setCasca(abertura.casca.split(/[\\/]/).pop() ?? abertura.casca);
        setPid(abertura.pid);
        setMorta(null);
        setErro(null);
        id = abertura.sessao;
        termRef.current?.focus();
        ajustar();
        relerSoltas(abertura.sessao);
      })
      .catch((e) => {
        if (!vivo) return;
        setErro(message(e));
        relerSoltas();
      });
    return () => {
      vivo = false;
      const fechar = id ?? sessaoRef.current;
      if (fechar) api.terminalFechar(fechar).catch(() => undefined);
      setSessao(null);
    };
  }, [raiz, pedida]);

  // Trocar de aba não desfaz o terminal, mas um painel escondido tem largura
  // zero: ajustar ali daria colunas 2 e a casca escreveria num cano estreito.
  useEffect(() => {
    if (!visivel) return;
    // O quadro chega com o tempo do relógio, e `ajustar` lê o dono do ref: passar a
    // função direto a tomaria pelo id da casca.
    const medir = requestAnimationFrame(() => ajustar());
    return () => cancelAnimationFrame(medir);
  }, [visivel]);

  useEffect(() => {
    const dono = moldura.current;
    if (!dono || typeof ResizeObserver === "undefined") return;
    const olho = new ResizeObserver(() => {
      if (dono.clientWidth > 0) ajustar();
    });
    olho.observe(dono);
    return () => olho.disconnect();
  }, []);

  return (
    <div className={`ide-terminal ${visivel ? "" : "oculto"}`}>
      <div className="ide-terminal-topo">
        <Icon name="terminal" />
        <span className="ide-nota">
          {casca || t("ide.abrindoCasca")}
          {pid !== null && ` · ${pid}`}
        </span>
        <span className="ide-flex" />
        {soltas.length > 0 && (
          <>
            <span className="ide-chip">
              {t("ide.cascasSoltas", { n: soltas.length })}
            </span>
            <button
              type="button"
              className="ide-chip"
              onClick={() => reaparelhar(soltas[0])}
            >
              <Icon name="refresh" />
              {t("ide.reaparelhar")}
            </button>
            <button
              type="button"
              className="ide-chip"
              onClick={fecharSoltas}
              aria-label={t("ide.fecharSoltas")}
            >
              <Icon name="trash" />
            </button>
          </>
        )}
        {morta !== null && (
          <button
            type="button"
            className="ide-chip"
            onClick={() => setPedida((n) => n + 1)}
            disabled={!raiz}
          >
            <Icon name="refresh" />
            {t("ide.reabrirCasca")}
          </button>
        )}
      </div>
      {erro && <p className="ide-erro">{erro}</p>}
      <div
        className="ide-terminal-corpo"
        ref={moldura}
        onClick={() => termRef.current?.focus()}
      />
    </div>
  );
}
