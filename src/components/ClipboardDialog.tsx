import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, message } from "../lib/api";
import { listen } from "@tauri-apps/api/event";
import type { ClipboardItem } from "../lib/types";
import { Icon } from "./Icon";
import { fuzzyFilter } from "../lib/fuzzy";

interface Props {
  onClose: () => void;
}

function tempoDecorrido(ms: number): string {
  const diff = Date.now() - ms;
  const seg = Math.floor(diff / 1000);
  if (seg < 60) return "agora";
  const min = Math.floor(seg / 60);
  if (min < 60) return `${min}min`;
  const h = Math.floor(min / 60);
  if (h < 24) return `${h}h`;
  const d = Math.floor(h / 24);
  return `${d}d`;
}

const KIND_ICON: Record<string, string> = {
  texto: "documento",
  link: "link",
  email: "email",
  codigo: "codigo",
  cor: "cor",
};

export function ClipboardDialog({ onClose }: Props) {
  const [itens, setItens] = useState<ClipboardItem[]>([]);
  const [busca, setBusca] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  const carregar = useCallback(async () => {
    try {
      const lista = await api.clipboardHistorico();
      setItens(lista);
    } catch (e) {
      console.error(message(e));
    }
  }, []);

  useEffect(() => {
    void carregar();
    inputRef.current?.focus();
  }, [carregar]);

  // Escuta novos itens copiados enquanto o dialog está aberto
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<ClipboardItem>("clipboard-novo", () => {
      void carregar();
    }).then((fn) => { unlisten = fn; });
    return () => { unlisten?.(); };
  }, [carregar]);

  const filtrados = useMemo(() => {
    if (!busca.trim()) return itens;
    return fuzzyFilter(itens, busca, (i) => i.preview).map((r) => r.item);
  }, [itens, busca]);

  const copiar = useCallback(async (texto: string) => {
    await api.clipboardColar(texto);
  }, []);

  const fixar = useCallback(async (id: number) => {
    await api.clipboardFixar(id);
    await carregar();
  }, [carregar]);

  const remover = useCallback(async (id: number) => {
    await api.clipboardRemover(id);
    await carregar();
  }, [carregar]);

  const limpar = useCallback(async () => {
    await api.clipboardLimpar();
    await carregar();
  }, [carregar]);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card clipboard-dialog" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2>
            <Icon name="clipboard" />
            Clipboard
          </h2>
          <button type="button" className="icon-only" onClick={onClose} aria-label="Fechar">
            <Icon name="cross" />
          </button>
        </div>

        <div className="clipboard-search">
          <Icon name="busca" />
          <input
            ref={inputRef}
            type="text"
            value={busca}
            onChange={(e) => setBusca(e.target.value)}
            placeholder="Pesquisar no histórico..."
          />
          {busca && (
            <button type="button" className="icon-only" onClick={() => setBusca("")}>
              <Icon name="cross" />
            </button>
          )}
        </div>

        <div className="clipboard-list">
          {filtrados.length === 0 && (
            <div className="clipboard-empty">
              <Icon name="clipboard" />
              <span>{busca ? "Nenhum resultado" : "Clipboard vazio"}</span>
            </div>
          )}
          {filtrados.map((item) => (
            <div
              key={item.id}
              className={`clipboard-item${item.pinned ? " pinned" : ""}`}
            >
              <div className="clipboard-item-kind">
                <Icon name={KIND_ICON[item.kind] ?? "documento"} />
                <span>{item.kind}</span>
                <span className="clipboard-item-time">{tempoDecorrido(item.timestamp_ms)}</span>
              </div>
              <div className="clipboard-item-preview">{item.preview}</div>
              <div className="clipboard-item-actions">
                <button
                  type="button"
                  title="Copiar"
                  onClick={() => item.text && void copiar(item.text)}
                >
                  <Icon name="copiar" />
                </button>
                <button
                  type="button"
                  title={item.pinned ? "Desafixar" : "Fixar"}
                  onClick={() => void fixar(item.id)}
                  className={item.pinned ? "active" : ""}
                >
                  <Icon name="pin" />
                </button>
                <button
                  type="button"
                  title="Remover"
                  onClick={() => void remover(item.id)}
                >
                  <Icon name="lixo" />
                </button>
              </div>
            </div>
          ))}
        </div>

        <div className="clipboard-footer">
          <span className="clipboard-count">{filtrados.length} itens</span>
          <button type="button" className="ghost" onClick={() => void limpar()}>
            <Icon name="lixo" />
            Limpar histórico
          </button>
        </div>
      </div>
    </div>
  );
}
