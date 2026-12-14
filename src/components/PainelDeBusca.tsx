import { useEffect, useMemo, useRef, useState } from "react";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type { ResultadoDeBusca, TrechoDeBusca } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  raiz: string | null;
  /** Pasta do explorador quando o dono clicou numa: a busca desce dali. */
  escopo: string | null;
  sinal: number;
  onPular: (caminho: string, linha: number, coluna: number) => void;
  onMudou: (caminho: string) => void;
}

/// A busca por arquivo inteiro. O termo não sai daqui para o modelo: é o disco
/// falando, e um resultado inventado custaria uma edição no arquivo errado.
export function PainelDeBusca({ raiz, escopo, sinal, onPular, onMudou }: Props) {
  const t = useT();
  const [termo, setTermo] = useState("");
  const [por, setPor] = useState("");
  const [filtro, setFiltro] = useState("");
  const [regex, setRegex] = useState(false);
  const [caixa, setCaixa] = useState(false);
  const [palavra, setPalavra] = useState(false);
  const [abertos, setAbertos] = useState<Set<string>>(new Set());
  const [resultado, setResultado] = useState<ResultadoDeBusca | null>(null);
  const [ocupada, setOcupada] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  const geracao = useRef(0);

  const pedido = useMemo(
    () => ({
      termo,
      regex,
      ignorarCaixa: !caixa,
      palavraInteira: palavra,
      incluir: filtro.trim() ? filtro.trim() : null,
      caminho: escopo && raiz && escopo !== raiz ? escopo : null,
    }),
    [termo, regex, caixa, palavra, filtro, escopo, raiz],
  );

  async function buscar() {
    if (!raiz || !termo) return;
    const minha = ++geracao.current;
    setOcupada(true);
    setErro(null);
    try {
      const dito = await api.buscaNoProjeto(pedido);
      if (minha !== geracao.current) return;
      setResultado(dito);
      // O arquivo com achado já é um grupo aberto: ninguém procura para ver uma
      // lista de nomes dobrados.
      setAbertos(new Set(dito.trechos.map((trecho) => trecho.caminho)));
    } catch (cause) {
      if (minha === geracao.current) setErro(message(cause));
    } finally {
      if (minha === geracao.current) setOcupada(false);
    }
  }

  useEffect(() => {
    if (!termo) {
      geracao.current++;
      setResultado(null);
      setErro(null);
      return;
    }
    // 300 ms é o intervalo em que a pessoa continua digitando: antes disso a
    // varredura seria desperdiçada num termo que ainda não existe.
    const relogio = setTimeout(() => void buscar(), 300);
    return () => clearTimeout(relogio);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [termo, regex, caixa, palavra, filtro, escopo, sinal]);

  async function substituir(trecho?: TrechoDeBusca) {
    if (!raiz || !termo) return;
    setOcupada(true);
    setErro(null);
    try {
      const troca = await api.buscaSubstituir(
        trecho ? { ...pedido, caminho: trecho.caminho } : pedido,
        por,
      );
      onMudou(raiz);
      await buscar();
      if (troca.pulados.length) setErro(troca.pulados.slice(0, 4).join(" · "));
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setOcupada(false);
    }
  }

  const grupos = useMemo(() => {
    if (!resultado) return [];
    const mapa = new Map<string, TrechoDeBusca[]>();
    for (const trecho of resultado.trechos) {
      const grupo = mapa.get(trecho.caminho);
      if (grupo) grupo.push(trecho);
      else mapa.set(trecho.caminho, [trecho]);
    }
    return [...mapa.entries()];
  }, [resultado]);

  return (
    <div className="ide-busca">
      <div className="ide-busca-form">
        <input
          className="ide-busca-termo"
          value={termo}
          placeholder={t("ide.buscar")}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setTermo(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void buscar();
          }}
        />
        <button
          type="button"
          className={caixa ? "icon-only is-ativo" : "icon-only"}
          title={t("ide.distinguirCaixa")}
          aria-pressed={caixa}
          onClick={() => setCaixa((v) => !v)}
        >
          <span className="ide-flag">Aa</span>
        </button>
        <button
          type="button"
          className={palavra ? "icon-only is-ativo" : "icon-only"}
          title={t("ide.palavraInteira")}
          aria-pressed={palavra}
          onClick={() => setPalavra((v) => !v)}
        >
          <span className="ide-flag">W</span>
        </button>
        <button
          type="button"
          className={regex ? "icon-only is-ativo" : "icon-only"}
          title={t("ide.regex")}
          aria-pressed={regex}
          onClick={() => setRegex((v) => !v)}
        >
          <span className="ide-flag">.*</span>
        </button>
        <button type="button" className="primary" onClick={() => void buscar()} disabled={ocupada || !termo}>
          <Icon name="search" />
        </button>
      </div>

      <div className="ide-busca-form">
        <input
          className="ide-busca-termo"
          value={por}
          placeholder={t("ide.substituir")}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setPor(e.target.value)}
        />
        <button
          type="button"
          className="icon-only"
          title={t("ide.substituirTudo")}
          disabled={ocupada || !termo || !resultado?.ocorrencias}
          onClick={() => void substituir()}
        >
          <Icon name="check" />
        </button>
        <input
          className="ide-busca-filtro"
          value={filtro}
          placeholder={t("ide.incluirGlob")}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setFiltro(e.target.value)}
        />
      </div>

      {escopo && escopo !== raiz && (
        <p className="ide-busca-escopo">
          <Icon name="folder" />
          {escopo.replace(raiz ?? "", "")}
        </p>
      )}

      {erro !== null && (
        <p className="ide-error" role="alert">
          <Icon name="warning" />
          {erro}
        </p>
      )}

      <div className="ide-busca-lista">
        {resultado && !erro && (
          <p className="ide-busca-conta">
            {t("ide.contagemBusca", {
              ocorrencias: resultado.ocorrencias,
              arquivos: resultado.arquivos,
              segundos: (resultado.milissegundos / 1000).toFixed(2),
            })}
            {resultado.truncado ? ` · ${t("ide.truncado")}` : ""}
          </p>
        )}
        {grupos.map(([caminho, trechos]) => {
          const aberto = abertos.has(caminho);
          return (
            <div key={caminho} className="ide-busca-arquivo">
              <button
                type="button"
                className="ide-busca-cabeca"
                onClick={() =>
                  setAbertos((atual) => {
                    const proximo = new Set(atual);
                    if (aberto) proximo.delete(caminho);
                    else proximo.add(caminho);
                    return proximo;
                  })
                }
              >
                <Icon name={aberto ? "chevron" : "folder"} />
                <span className="ide-busca-nome">{trechos[0].nome}</span>
                <span className="ide-busca-relativo">{trechos[0].relativo}</span>
                <span className="ide-busca-um">{trechos.length}</span>
                {por !== "" && (
                  <span
                    className="ide-busca-troca"
                    role="button"
                    title={t("ide.substituirAqui")}
                    onClick={(e) => {
                      e.stopPropagation();
                      void substituir(trechos[0]);
                    }}
                  >
                    <Icon name="refresh" />
                  </span>
                )}
              </button>
              {aberto &&
                trechos.map((trecho, i) => (
                  <button
                    key={`${trecho.caminho}:${trecho.linha}:${i}`}
                    type="button"
                    className="ide-trecho"
                    onClick={() => onPular(trecho.caminho, trecho.linha, trecho.coluna)}
                  >
                    <span className="ide-trecho-linha">{trecho.linha}</span>
                    <span className="ide-trecho-texto">
                      <span>{trecho.texto.slice(0, trecho.coluna - 1)}</span>
                      <mark>{trecho.texto.slice(trecho.coluna - 1, trecho.coluna - 1 + trecho.largura)}</mark>
                      <span>{trecho.texto.slice(trecho.coluna - 1 + trecho.largura)}</span>
                    </span>
                  </button>
                ))}
            </div>
          );
        })}
        {resultado && grupos.length === 0 && !erro && (
          <p className="ide-busca-conta">{t("ide.nada")}</p>
        )}
      </div>
    </div>
  );
}
