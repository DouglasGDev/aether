import { useCallback, useEffect, useMemo, useState } from "react";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type { CorridaDeProblemas, Problema } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  sinal: number;
  /** A raiz de verdade, para limpar a fila só quando o projeto troca. */
  raiz: string | null;
  onPular: (caminho: string, linha: number, coluna: number) => void;
  /** A fila inteira, para o editor pintar a ondulina do arquivo aberto. */
  onProblemas?: (lista: Problema[]) => void;
}

const ORDEM: Record<string, number> = { error: 0, warning: 1, note: 2 };

/// Os problemas que o próprio projeto confessa. Nada aqui é opinião do modelo:
/// é a saída do compilador que a pasta já usa, linha por linha, clicável até o
/// ponto exato. Um diagnóstico inventado custaria uma edição no lugar errado.
export function PainelDeProblemas({ sinal, raiz, onPular, onProblemas }: Props) {
  const t = useT();
  const [portador, setPortador] = useState<string | null>(null);
  const [problemas, setProblemas] = useState<Problema[]>([]);
  const [rodando, setRodando] = useState(false);
  const [codigo, setCodigo] = useState<number | null>(null);
  const [saida, setSaida] = useState<string | null>(null);
  // A plaquinha do portador que falou sem laudo: ela não é deduzida da lista
  // vazia — saída muda também é lista vazia, e aí «nenhum problema» é verdade. O
  // veredito vem de trás, onde o código de saída é conhecido: fala crua no stdout
  // ou corrida que terminou sem zero e sem diagnóstico é a mesma mentira de sempre.
  const [semLaudo, setSemLaudo] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  const [filtro, setFiltro] = useState<string | null>(null);

  useEffect(() => {
    let vivo = true;
    api
      .problemasPortador()
      .then((p) => vivo && setPortador(p))
      .catch((e) => vivo && setErro(message(e)));
    return () => {
      vivo = false;
    };
  }, [sinal]);

  // Uma corrida chega em lotes: o `rodando` sem problemas é a abertura, os
  // seguintes somam, o `pronto` fecha com o código de saída. Acumular aqui é o
  // que permite ver a lista crescer enquanto o compilador ainda trabalha.
  const receber = useCallback((corrida: CorridaDeProblemas) => {
    const lote = corrida.problemas ?? [];
    setSemLaudo(corrida.estado === "pronto" && !!corrida.semLaudo);
    if (corrida.estado === "pronto") {
      setRodando(false);
      setCodigo(corrida.codigo ?? null);
      setSaida(corrida.saida ?? null);
      if (lote.length) setProblemas((velhos) => [...velhos, ...lote]);
      return;
    }
    setRodando(true);
    setCodigo(null);
    setSaida(null);
    if (!lote.length) setProblemas([]);
    else setProblemas((velhos) => [...velhos, ...lote]);
  }, []);

  useEffect(() => {
    let vivo = true;
    api
      .problemasOuvir((corrida) => vivo && receber(corrida))
      .then((parar) => () => parar())
      .catch((e) => vivo && setErro(message(e)));
    return () => {
      vivo = false;
    };
  }, [receber]);

  async function correr() {
    setErro(null);
    setSaida(null);
    setCodigo(null);
    setSemLaudo(false);
    setProblemas([]);
    setRodando(true);
    try {
      const escolhido = await api.problemasRodar(portador);
      setPortador(escolhido);
    } catch (e) {
      setRodando(false);
      setErro(message(e));
    }
  }

  // Trocar de projeto deixa a lista do outro para trás: problema de outra pasta
  // não é problema desta IDE. É a raiz que importa, e não o `sinal` — medido na
  // janela, um `sinal` a cada arquivo criado no projeto apagava a fila inteira
  // junto da ondulina, e gravar o arquivo é justamente o que dispara o vigia.
  useEffect(() => {
    setProblemas([]);
    setRodando(false);
    setCodigo(null);
    setSaida(null);
    setSemLaudo(false);
    setErro(null);
  }, [raiz]);

  // A fila sobe para a tela na mesma medida em que cresce: limpar no começo da
  // corrida e trocar de raiz apagam a ondulina junto da lista, sem caminho próprio.
  useEffect(() => {
    onProblemas?.(problemas);
  }, [problemas, onProblemas]);

  const contagem = useMemo(() => {
    const c = { error: 0, warning: 0, note: 0 };
    for (const p of problemas) {
      if (p.severidade === "error") c.error++;
      else if (p.severidade === "warning") c.warning++;
      else c.note++;
    }
    return c;
  }, [problemas]);

  const visiveis = useMemo(() => {
    const lista = filtro ? problemas.filter((p) => p.severidade === filtro) : problemas;
    return [...lista].sort(
      (a, b) =>
        (ORDEM[a.severidade] ?? 3) - (ORDEM[b.severidade] ?? 3) ||
        a.arquivo.localeCompare(b.arquivo) ||
        a.linha - b.linha,
    );
  }, [problemas, filtro]);

  const porArquivo = useMemo(() => {
    const grupos = new Map<string, Problema[]>();
    for (const p of visiveis) {
      const velho = grupos.get(p.arquivo);
      if (velho) velho.push(p);
      else grupos.set(p.arquivo, [p]);
    }
    return [...grupos.entries()];
  }, [visiveis]);

  return (
    <div className="ide-painel ide-problemas">
      <div className="ide-painel-topo">
        <span className="ide-titulo">{t("ide.problemas")}</span>
        <span className="ide-nota">
          {portador ? t(`ide.portador.${portador}`) : t("ide.portador.nenhum")}
        </span>
        <span className="ide-flex" />
        <span className="ide-contagens" title={t("ide.problemas")}>
          <button
            type="button"
            className={`ide-chip ${filtro === "error" ? "ativo" : ""}`}
            onClick={() => setFiltro(filtro === "error" ? null : "error")}
          >
            <Icon name="warning" />
            {contagem.error}
          </button>
          <button
            type="button"
            className={`ide-chip ${filtro === "warning" ? "ativo" : ""}`}
            onClick={() => setFiltro(filtro === "warning" ? null : "warning")}
          >
            <Icon name="warning" />
            {contagem.warning}
          </button>
        </span>
        <button
          type="button"
          className="icon-only"
          title={t("ide.rodarPortador")}
          onClick={correr}
          disabled={rodando || !portador}
        >
          <Icon name="refresh" />
        </button>
      </div>

      {erro && <p className="ide-erro">{erro}</p>}

      {rodando && <p className="ide-nota ide-rodando">{t("ide.compilando")}</p>}

      {!portador && !erro && (
        <p className="ide-vazio">{t("ide.semPortador")}</p>
      )}

      {portador && !rodando && !visiveis.length && !erro && (
        <p className={semLaudo ? "ide-erro" : "ide-vazio"}>
          {semLaudo
            ? t("ide.portadorSemLaudo")
            : codigo === null
              ? t("ide.nuncaRodado")
              : t("ide.nenhumProblema")}
        </p>
      )}

      {!!visiveis.length && (
        <div className="ide-lista">
          {porArquivo.map(([arquivo, lista]) => (
            <section key={arquivo} className="ide-grupo">
              <header className="ide-grupo-titulo" title={arquivo}>
                <Icon name="file" />
                <span className="ide-grupo-nome">{arquivo}</span>
                <span className="ide-contagem">{lista.length}</span>
              </header>
              {lista.map((p, i) => (
                <button
                  key={`${p.linha}:${p.coluna}:${i}`}
                  type="button"
                  className={`ide-problema sev-${p.severidade}`}
                  onClick={() => onPular(p.arquivo, p.linha, p.coluna)}
                  title={`${p.arquivo}:${p.linha}:${p.coluna}`}
                >
                  <Icon name={p.severidade === "error" ? "warning" : "check"} />
                  <span className="ide-problema-texto">{p.mensagem}</span>
                  {p.codigo && <span className="ide-codigo">{p.codigo}</span>}
                  <span className="ide-posicao">
                    {p.linha}:{p.coluna}
                  </span>
                  <span className="ide-procedencia">{p.origem}</span>
                </button>
              ))}
            </section>
          ))}
        </div>
      )}

      {saida && <pre className="ide-saida">{saida}</pre>}
    </div>
  );
}
