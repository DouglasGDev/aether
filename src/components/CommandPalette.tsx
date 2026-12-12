import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { fuzzyFilter, type FuzzyMatch } from "../lib/fuzzy";
import { Icon } from "./Icon";

export type PaletteCategory = "acao" | "config" | "ferramenta" | "conversa" | "navegacao" | "utilitario";

export interface PaletteItem {
  id: string;
  rotulo: string;
  categoria: PaletteCategory;
  icon: string;
  detalhe?: string;
  atalho?: string;
  onExecutar: () => void;
}

interface Props {
  aberto: boolean;
  onFechar: () => void;
  itens: PaletteItem[];
}

const CAT_ORDEM: PaletteCategory[] = ["acao", "utilitario", "ferramenta", "conversa", "config", "navegacao"];
const CAT_ROTULO: Record<PaletteCategory, string> = {
  acao: "Ações",
  config: "Configurações",
  ferramenta: "Ferramentas",
  conversa: "Conversas",
  navegacao: "Navegação",
  utilitario: "Utilitários",
};
const CAT_COR: Record<PaletteCategory, string> = {
  acao: "var(--accent)",
  config: "var(--muted)",
  ferramenta: "var(--read)",
  conversa: "var(--write)",
  navegacao: "var(--egress)",
  utilitario: "#60a5fa",
};

function highlight(texto: string, positions: Set<number>) {
  if (positions.size === 0) return texto;
  const parts: { text: string; hit: boolean }[] = [];
  for (let i = 0; i < texto.length; i++) {
    const hit = positions.has(i);
    const last = parts[parts.length - 1];
    if (last && last.hit === hit) last.text += texto[i];
    else parts.push({ text: texto[i], hit });
  }
  return parts.map((p, i) =>
    p.hit ? (
      <mark key={i} className="palette-hit">
        {p.text}
      </mark>
    ) : (
      <span key={i}>{p.text}</span>
    ),
  );
}

export function CommandPalette({ aberto, onFechar, itens }: Props) {
  const [busca, setBusca] = useState("");
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (aberto) {
      setBusca("");
      setCursor(0);
      setTimeout(() => inputRef.current?.focus(), 50);
    }
  }, [aberto]);

  const filtrados = useMemo(() => {
    const comScore = fuzzyFilter(itens, busca, (i) => i.rotulo);
    const byCategory = new Map<PaletteCategory, { item: PaletteItem; match: FuzzyMatch }[]>();
    for (const entry of comScore) {
      const cat = entry.item.categoria;
      if (!byCategory.has(cat)) byCategory.set(cat, []);
      byCategory.get(cat)!.push(entry);
    }
    const flat: { item: PaletteItem; match: FuzzyMatch }[] = [];
    for (const cat of CAT_ORDEM) {
      const group = byCategory.get(cat);
      if (group) flat.push(...group);
    }
    return flat;
  }, [itens, busca]);

  useEffect(() => {
    setCursor(0);
  }, [busca]);

  useEffect(() => {
    if (!listRef.current) return;
    const el = listRef.current.querySelector(`[data-idx="${cursor}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  const escolher = useCallback(
    (item: PaletteItem) => {
      onFechar();
      item.onExecutar();
    },
    [onFechar],
  );

  const onKey = useCallback(
    (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onFechar();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setCursor((c) => Math.min(c + 1, filtrados.length - 1));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setCursor((c) => Math.max(c - 1, 0));
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (filtrados[cursor]) escolher(filtrados[cursor].item);
      }
    },
    [filtrados, cursor, escolher, onFechar],
  );

  if (!aberto) return null;

  let flatIdx = -1;

  return (
    <div className="palette-overlay" onClick={onFechar}>
      <div className="palette-card" onClick={(e) => e.stopPropagation()} onKeyDown={onKey}>
        <div className="palette-input-row">
          <Icon name="busca" className="palette-search-icon" />
          <input
            ref={inputRef}
            className="palette-input"
            value={busca}
            onChange={(e) => setBusca(e.target.value)}
            placeholder="Comandos, configurações, ferramentas..."
            spellCheck={false}
          />
          <kbd className="palette-kbd">ESC</kbd>
        </div>
        <div className="palette-results" ref={listRef}>
          {filtrados.length === 0 && (
            <div className="palette-empty">
              <Icon name="busca" />
              <span>Nenhum resultado para "{busca}"</span>
            </div>
          )}
          {CAT_ORDEM.map((cat) => {
            const group = filtrados.filter((f) => f.item.categoria === cat);
            if (group.length === 0) return null;
            return (
              <div key={cat} className="palette-group">
                <div className="palette-group-label" style={{ color: CAT_COR[cat] }}>
                  {CAT_ROTULO[cat]}
                </div>
                {group.map(({ item, match }) => {
                  flatIdx++;
                  const idx = flatIdx;
                  return (
                    <button
                      key={item.id}
                      data-idx={idx}
                      className={`palette-item${idx === cursor ? " palette-item-active" : ""}`}
                      onClick={() => escolher(item)}
                      onMouseEnter={() => setCursor(idx)}
                    >
                      <span className="palette-item-icon" style={{ color: CAT_COR[cat] }}>
                        <Icon name={item.icon} />
                      </span>
                      <span className="palette-item-text">
                        <span className="palette-item-label">
                          {highlight(item.rotulo, match.positions)}
                        </span>
                        {item.detalhe && <span className="palette-item-detail">{item.detalhe}</span>}
                      </span>
                      {item.atalho && <kbd className="palette-item-shortcut">{item.atalho}</kbd>}
                    </button>
                  );
                })}
              </div>
            );
          })}
        </div>
        <div className="palette-footer">
          <span>
            <kbd>↑↓</kbd> navegar
          </span>
          <span>
            <kbd>↵</kbd> executar
          </span>
          <span>
            <kbd>esc</kbd> fechar
          </span>
          <span className="palette-footer-count">{filtrados.length} itens</span>
        </div>
      </div>
    </div>
  );
}
