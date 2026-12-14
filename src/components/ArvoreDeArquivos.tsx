import { useCallback, useEffect, useState } from "react";
import type { ReactElement } from "react";
import { api, message } from "../lib/api";
import { absolutoDaRaiz, chaveDeCaminho } from "../lib/caminhos";
import { useT } from "../lib/i18n";
import type { NoDaArvore } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  raiz: string;
  ativo: string | null;
  /** Mudou o disco fora daqui: o número sobe e a árvore relê os galhos abertos. */
  sinal: number;
  onAbrir: (caminho: string) => void;
  onMudou: (caminho: string) => void;
}

interface Ramo {
  nos: NoDaArvore[];
  carregando: boolean;
  truncado: boolean;
}

type Criação = { pasta: string; tipo: "arquivo" | "pasta" };

/// O lado de lá decide arquivo ou pasta pela presença do conteúdo: `null` é
/// pasta, texto é arquivo. Um `""` é um arquivo vazio de verdade.
const VAZIO = { nos: [], carregando: false, truncado: false };

function paiDe(caminho: string) {
  const corte = Math.max(caminho.lastIndexOf("/"), caminho.lastIndexOf("\\"));
  return corte <= 0 ? caminho : caminho.slice(0, corte);
}

/// A árvore do projeto, um nível por pergunta: um workspace Rust tem mais nós
/// debaixo de `target/` do que qualquer lista que caiba num clique.
export function ArvoreDeArquivos({ raiz, ativo, sinal, onAbrir, onMudou }: Props) {
  const t = useT();
  const [ramos, setRamos] = useState<Record<string, Ramo>>({});
  const [abertos, setAbertos] = useState<Set<string>>(new Set());
  const [ignoradas, setIgnoradas] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  const [criando, setCriando] = useState<Criação | null>(null);
  const [renomeando, setRenomeando] = useState<string | null>(null);
  // A letra do git ao lado do nome: um `status --porcelain` por sinal, não um
  // por nó. Fora de um repositório o mapa fica vazio e a árvore não inventa
  // insígnia.
  const [codigos, setCodigos] = useState<Map<string, string>>(new Map());

  useEffect(() => {
    let vivo = true;
    void api
      .gitEstado()
      .then((dito) => {
        if (!vivo) return;
        const mapa = new Map<string, string>();
        if (dito.repo) {
          for (const m of dito.mudancas) {
            mapa.set(chaveDeCaminho(absolutoDaRaiz(raiz, m.caminho)), m.codigo.trim() || "?");
          }
        }
        setCodigos(mapa);
      })
      .catch(() => {
        if (vivo) setCodigos(new Map());
      });
    return () => {
      vivo = false;
    };
  }, [raiz, sinal]);

  const carregar = useCallback(async (pasta: string, mostrar: boolean) => {
    setRamos((atual) => ({
      ...atual,
      [pasta]: { ...(atual[pasta] ?? VAZIO), carregando: true },
    }));
    try {
      const folha = await api.arvoreFilhos(pasta, mostrar);
      setRamos((atual) => ({
        ...atual,
        [pasta]: { nos: folha.nos, carregando: false, truncado: folha.truncado },
      }));
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
      setRamos((atual) => ({ ...atual, [pasta]: VAZIO }));
    }
  }, []);

  // Raiz nova, política nova ou uma escrita do agente: relê a raiz e tudo que
  // está de porta aberta, que é o que o dono está vendo.
  useEffect(() => {
    void carregar(raiz, ignoradas);
  }, [raiz, ignoradas, sinal, carregar]);

  useEffect(() => {
    for (const pasta of abertos) if (pasta !== raiz) void carregar(pasta, ignoradas);
    // `abertos` de fora da lista de propósito: quem abre um galho já o carrega
    // em `alternar`; este efeito só responde a um sinal de fora.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sinal]);

  function alternar(no: NoDaArvore) {
    if (!no.pasta) {
      onAbrir(no.caminho);
      return;
    }
    if (abertos.has(no.caminho)) {
      setAbertos((atual) => {
        const proximo = new Set(atual);
        proximo.delete(no.caminho);
        return proximo;
      });
      return;
    }
    setAbertos((atual) => new Set(atual).add(no.caminho));
    if (!ramos[no.caminho]) void carregar(no.caminho, ignoradas);
  }

  async function criar(nome: string) {
    const pedido = criando;
    setCriando(null);
    if (!pedido || !nome.trim()) return;
    try {
      const feito = await api.arquivoCriar(
        pedido.pasta,
        nome,
        pedido.tipo === "arquivo" ? "" : null,
      );
      await carregar(pedido.pasta, ignoradas);
      onMudou(feito.caminho);
      if (pedido.tipo === "arquivo") onAbrir(feito.caminho);
    } catch (cause) {
      setErro(message(cause));
    }
  }

  async function renomear(no: NoDaArvore, nome: string) {
    setRenomeando(null);
    if (!nome.trim() || nome === no.nome) return;
    try {
      const feito = await api.arquivoRenomear(no.caminho, nome);
      await carregar(paiDe(no.caminho), ignoradas);
      onMudou(feito.caminho);
    } catch (cause) {
      setErro(message(cause));
    }
  }

  async function apagar(no: NoDaArvore) {
    try {
      const sumido = await api.arquivoApagar(no.caminho, true);
      await carregar(paiDe(no.caminho), ignoradas);
      onMudou(sumido);
    } catch (cause) {
      setErro(message(cause));
    }
  }

  function linha(no: NoDaArvore, nivel: number): ReactElement[] {
    const ramo = ramos[no.caminho];
    const aberto = abertos.has(no.caminho);
    const codigo = !no.pasta ? codigos.get(chaveDeCaminho(no.caminho)) : undefined;
    const saida: ReactElement[] = [
      <div
        key={no.caminho}
        className={no.caminho === ativo ? "ide-tree-item is-ativo" : "ide-tree-item"}
        style={{ paddingInlineStart: `${nivel * 11 + 4}px` }}
        role="treeitem"
        aria-selected={no.caminho === ativo}
        aria-expanded={no.pasta ? aberto : undefined}
        tabIndex={0}
        onClick={() => alternar(no)}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            alternar(no);
          }
        }}
      >
        <span className={aberto ? "ide-tree-mark is-aberto" : "ide-tree-mark"}>
          {no.pasta && <Icon name="chevron" />}
        </span>
        <span className="ide-tree-glyph">
          <Icon name={no.pasta ? "folder" : "file"} />
        </span>
        {renomeando === no.caminho ? (
          <input
            className="ide-inline-input"
            autoFocus
            defaultValue={no.nome}
            spellCheck={false}
            onClick={(e) => e.stopPropagation()}
            onBlur={(e) => void renomear(no, e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void renomear(no, (e.target as HTMLInputElement).value);
              if (e.key === "Escape") setRenomeando(null);
            }}
          />
        ) : (
          <span className={no.ignorada ? "ide-tree-name is-apagada" : "ide-tree-name"}>
            {no.nome}
          </span>
        )}
        {!no.pasta && codigo && (
          <span
            className={`ide-tree-git ide-git-codigo c-${codigo.charAt(0)}`}
            title={t(`ide.codigo.${codigo.charAt(0)}`)}
          >
            {codigo.charAt(0)}
          </span>
        )}
        <span className="ide-tree-fim">
          {!no.pasta && no.bytes > 0 && <span className="ide-tree-size">{tamanho(no.bytes)}</span>}
          <span className="ide-tree-acoes">
            {no.pasta && (
              <button
                type="button"
                className="icon-only"
                title={t("ide.novoArquivo")}
                onClick={(e) => {
                  e.stopPropagation();
                  if (!abertos.has(no.caminho)) alternar(no);
                  setCriando({ pasta: no.caminho, tipo: "arquivo" });
                }}
              >
                <Icon name="plus" />
              </button>
            )}
            <button
              type="button"
              className="icon-only"
              title={t("ide.renomear")}
              onClick={(e) => {
                e.stopPropagation();
                setRenomeando(no.caminho);
              }}
            >
              <Icon name="pencil" />
            </button>
            <button
              type="button"
              className="icon-only is-perigo"
              title={t("ide.apagar")}
              onClick={(e) => {
                e.stopPropagation();
                void apagar(no);
              }}
            >
              <Icon name="trash" />
            </button>
          </span>
        </span>
      </div>,
    ];
    if (!no.pasta || !aberto) return saida;
    if (ramo?.carregando) {
      saida.push(
        <div key={`${no.caminho}#lendo`} className="ide-tree-aviso" style={{ paddingInlineStart: `${(nivel + 1) * 11 + 4}px` }}>
          {t("ide.carregando")}
        </div>,
      );
    }
    if (ramo && !ramo.carregando && ramo.nos.length === 0) {
      saida.push(
        <div key={`${no.caminho}#vazia`} className="ide-tree-aviso" style={{ paddingInlineStart: `${(nivel + 1) * 11 + 4}px` }}>
          {t("ide.vazio")}
        </div>,
      );
    }
    for (const filho of ramo?.nos ?? []) saida.push(...linha(filho, nivel + 1));
    if (ramo?.truncado) {
      saida.push(
        <div key={`${no.caminho}#corte`} className="ide-tree-aviso" style={{ paddingInlineStart: `${(nivel + 1) * 11 + 4}px` }}>
          {t("ide.truncado")}
        </div>,
      );
    }
    return saida;
  }

  const raizRamo = ramos[raiz] ?? VAZIO;

  return (
    <div className="ide-tree" role="tree" aria-label={t("ide.explorador")}>
      <div className="ide-panel-head">
        <span className="ide-panel-title">{t("ide.explorador")}</span>
        <button
          type="button"
          className="icon-only"
          title={t("ide.novoArquivo")}
          onClick={() => setCriando({ pasta: raiz, tipo: "arquivo" })}
        >
          <Icon name="plus" />
        </button>
        <button
          type="button"
          className="icon-only"
          title={t("ide.novaPasta")}
          onClick={() => setCriando({ pasta: raiz, tipo: "pasta" })}
        >
          <Icon name="folder" />
        </button>
        <button
          type="button"
          className={ignoradas ? "icon-only is-ativo" : "icon-only"}
          title={t("ide.mostrarIgnoradas")}
          aria-pressed={ignoradas}
          onClick={() => setIgnoradas((v) => !v)}
        >
          <Icon name="eye" />
        </button>
      </div>

      {criando && (
        <form
          className="ide-inline-form"
          style={{ paddingInlineStart: `${(criando.pasta === raiz ? 0 : 1) * 11 + 4}px` }}
          onSubmit={(e) => {
            e.preventDefault();
            const campo = e.currentTarget.elements.namedItem("nome") as HTMLInputElement | null;
            void criar(campo?.value ?? "");
          }}
        >
          <span className="ide-tree-mark" />
          <span className="ide-tree-glyph">
            <Icon name={criando.tipo === "pasta" ? "folder" : "file"} />
          </span>
          <input
            name="nome"
            autoFocus
            className="ide-inline-input"
            placeholder={criando.tipo === "pasta" ? t("ide.nomePasta") : t("ide.nomeArquivo")}
            spellCheck={false}
            autoComplete="off"
            onBlur={(e) => {
              if (!e.currentTarget.form) return;
              void criar(e.currentTarget.value);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") setCriando(null);
            }}
          />
        </form>
      )}

      {erro !== null && (
        <p className="ide-error" role="alert">
          <Icon name="warning" />
          {erro}
        </p>
      )}

      <div className="ide-tree-list">
        {raizRamo.carregando ? (
          <div className="ide-tree-aviso">{t("ide.carregando")}</div>
        ) : (
          raizRamo.nos.flatMap((no) => linha(no, 0))
        )}
        {!raizRamo.carregando && raizRamo.nos.length === 0 ? (
          <div className="ide-tree-aviso">{t("ide.vazio")}</div>
        ) : null}
      </div>
    </div>
  );
}

function tamanho(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)}K`;
  return `${(bytes / (1024 * 1024)).toFixed(1)}M`;
}
