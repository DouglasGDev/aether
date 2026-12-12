import { useCallback, useState } from "react";
import { carregarSnippets, salvarSnippets, criarSnippet, expandirSnippet, type Snippet } from "../lib/snippets";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
  onCopiar?: (texto: string) => void;
}

const CATEGORIAS = ["geral", "email", "codigo", "data", "dev"];

export function SnippetsDialog({ onClose, onCopiar }: Props) {
  const [snippets, setSnippets] = useState<Snippet[]>(carregarSnippets);
  const [editando, setEditando] = useState(false);
  const [nome, setNome] = useState("");
  const [gatilho, setGatilho] = useState("");
  const [template, setTemplate] = useState("");
  const [categoria, setCategoria] = useState("geral");
  const [preview, setPreview] = useState<string | null>(null);

  const salvar = useCallback(() => {
    if (!nome.trim() || !gatilho.trim() || !template.trim()) return;
    const novo = criarSnippet(nome, gatilho, template, categoria);
    const next = [...snippets, novo];
    setSnippets(next);
    salvarSnippets(next);
    setEditando(false);
    setNome(""); setGatilho(""); setTemplate(""); setCategoria("geral");
  }, [nome, gatilho, template, categoria, snippets]);

  const remover = useCallback((id: string) => {
    const next = snippets.filter((s) => s.id !== id);
    setSnippets(next);
    salvarSnippets(next);
  }, [snippets]);

  const usar = useCallback((s: Snippet) => {
    const expandido = expandirSnippet(s.template);
    if (onCopiar) {
      onCopiar(expandido);
    } else {
      navigator.clipboard.writeText(expandido);
    }
    setPreview(expandido);
    setTimeout(() => setPreview(null), 2000);
  }, [onCopiar]);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card snippets-dialog" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2><Icon name="snippet" />Snippets</h2>
          <div className="snippets-header-actions">
            <button className="ghost" onClick={() => setEditando(!editando)}>
              <Icon name={editando ? "cross" : "mais"} />
              {editando ? "Cancelar" : "Novo"}
            </button>
            <button type="button" className="icon-only" onClick={onClose}><Icon name="cross" /></button>
          </div>
        </div>

        {editando && (
          <div className="snippets-form">
            <input value={nome} onChange={(e) => setNome(e.target.value)} placeholder="Nome do snippet..." />
            <input value={gatilho} onChange={(e) => setGatilho(e.target.value)} placeholder="Gatilho (ex: email1)" />
            <select value={categoria} onChange={(e) => setCategoria(e.target.value)}>
              {CATEGORIAS.map((c) => <option key={c} value={c}>{c}</option>)}
            </select>
            <textarea
              value={template}
              onChange={(e) => setTemplate(e.target.value)}
              placeholder={"Template com variáveis:\n{{date}}, {{time}}, {{clipboard}}, {{uuid}}..."}
              rows={5}
            />
            <div className="snippets-vars-hint">
              <span>Variáveis:</span>
              {["{{date}}", "{{time}}", "{{datetime}}", "{{uuid}}", "{{clipboard}}", "{{newline}}"].map((v) => (
                <code key={v} onClick={() => setTemplate(template + v)}>{v}</code>
              ))}
            </div>
            <button className="primary" onClick={salvar} disabled={!nome.trim() || !gatilho.trim() || !template.trim()}>
              <Icon name="check" /> Salvar
            </button>
          </div>
        )}

        <div className="snippets-list">
          {snippets.length === 0 && !editando && (
            <div className="snippets-empty">
              <Icon name="snippet" />
              <span>Nenhum snippet. Crie um para expandir texto rapidamente.</span>
            </div>
          )}
          {snippets.map((s) => (
            <div key={s.id} className="snippets-item">
              <div className="snippets-item-info">
                <span className="snippets-item-name">{s.nome}</span>
                <span className="snippets-item-trigger">/{s.gatilho}</span>
                <span className="snippets-item-cat">{s.categoria}</span>
              </div>
              <div className="snippets-item-preview">{s.template.slice(0, 60)}{s.template.length > 60 ? "..." : ""}</div>
              <div className="snippets-item-actions">
                <button onClick={() => usar(s)} title="Copiar expandido">
                  <Icon name="copiar" />
                </button>
                <button onClick={() => remover(s.id)} title="Remover">
                  <Icon name="lixo" />
                </button>
              </div>
            </div>
          ))}
        </div>

        {preview && (
          <div className="snippets-toast">
            <Icon name="check" /> Copiado para o clipboard
          </div>
        )}
      </div>
    </div>
  );
}
