/// Quick Links: atalhos customizados para URLs, ações e comandos.
/// Cada link tem nome, URL/ação, ícone e hotkey opcional.
/// Os dados são persistidos em quicklinks.json na pasta de config.

import { useCallback, useState } from "react";
import { Icon } from "./Icon";

export interface QuickLink {
  id: string;
  nome: string;
  url: string;
  icon: string;
  categoria: string;
}

const STORAGE_KEY = "aether-quicklinks";

function carregarLinks(): QuickLink[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? JSON.parse(raw) : [];
  } catch {
    return [];
  }
}

function salvarLinks(links: QuickLink[]) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(links));
}

export function useQuickLinks() {
  const [links, setLinks] = useState<QuickLink[]>(carregarLinks);

  const adicionar = useCallback((link: Omit<QuickLink, "id">) => {
    const novo: QuickLink = { ...link, id: crypto.randomUUID() };
    setLinks((prev) => {
      const next = [...prev, novo];
      salvarLinks(next);
      return next;
    });
  }, []);

  const remover = useCallback((id: string) => {
    setLinks((prev) => {
      const next = prev.filter((l) => l.id !== id);
      salvarLinks(next);
      return next;
    });
  }, []);

  const executar = useCallback((link: QuickLink) => {
    if (link.url.startsWith("http://") || link.url.startsWith("https://")) {
      window.open(link.url, "_blank");
    } else {
      // Ação interna: pode ser expandida para comandos do sistema
      console.log("QuickLink action:", link.url);
    }
  }, []);

  return { links, adicionar, remover, executar };
}

interface Props {
  onClose: () => void;
}

export function QuickLinksDialog({ onClose }: Props) {
  const { links, adicionar, remover } = useQuickLinks();
  const [nome, setNome] = useState("");
  const [url, setUrl] = useState("");
  const [categoria, setCategoria] = useState("geral");

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!nome.trim() || !url.trim()) return;
    adicionar({
      nome: nome.trim(),
      url: url.trim(),
      icon: "link",
      categoria,
    });
    setNome("");
    setUrl("");
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card quicklinks-dialog" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2>
            <Icon name="link" />
            Quick Links
          </h2>
          <button type="button" className="icon-only" onClick={onClose} aria-label="Fechar">
            <Icon name="cross" />
          </button>
        </div>

        <form className="quicklinks-form" onSubmit={submit}>
          <input
            type="text"
            value={nome}
            onChange={(e) => setNome(e.target.value)}
            placeholder="Nome do link..."
          />
          <input
            type="text"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="URL ou comando..."
          />
          <select value={categoria} onChange={(e) => setCategoria(e.target.value)}>
            <option value="geral">Geral</option>
            <option value="dev">Dev</option>
            <option value="trabalho">Trabalho</option>
            <option value="pessoal">Pessoal</option>
          </select>
          <button type="submit" className="primary">
            <Icon name="mais" />
            Adicionar
          </button>
        </form>

        <div className="quicklinks-list">
          {links.length === 0 && (
            <p className="quicklinks-empty">Nenhum quick link cadastrado</p>
          )}
          {links.map((link) => (
            <div key={link.id} className="quicklinks-item">
              <Icon name={link.icon} />
              <div className="quicklinks-item-info">
                <span className="quicklinks-item-name">{link.nome}</span>
                <span className="quicklinks-item-url">{link.url}</span>
              </div>
              <span className="quicklinks-item-cat">{link.categoria}</span>
              <button
                type="button"
                className="icon-only"
                onClick={() => remover(link.id)}
                title="Remover"
              >
                <Icon name="lixo" />
              </button>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
