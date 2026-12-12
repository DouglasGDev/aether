/// Modo flutuante: janela compacta always-on-top com input e última resposta.
/// Redimensiona a janela principal e ativa always-on-top. Um botão ou hotkey
/// alterna entre modo normal e flutuante.

import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { Icon } from "./Icon";
import type { Turn } from "./Conversation";

interface Props {
  ativo: boolean;
  onToggle: () => void;
  query: string;
  onQueryChange: (value: string) => void;
  onSubmit: () => void;
  busy: boolean;
  ultimoTurno: Turn | null;
  microfone: boolean;
  ouvindo: boolean;
  onOuvir: () => void;
}

const LARGURA_FLUTUANTE = 420;
const ALTURA_FLUTUANTE = 520;
const LARGURA_NORMAL = 1280;
const ALTURA_NORMAL = 800;

export async function ativarModoFlutuante() {
  const win = getCurrentWindow();
  await win.setSize(new LogicalSize(LARGURA_FLUTUANTE, ALTURA_FLUTUANTE));
  await win.setAlwaysOnTop(true);
  await win.setResizable(false);
  await win.center();
}

export async function desativarModoFlutuante() {
  const win = getCurrentWindow();
  await win.setAlwaysOnTop(false);
  await win.setResizable(true);
  await win.setSize(new LogicalSize(LARGURA_NORMAL, ALTURA_NORMAL));
  await win.center();
}

function formatarResposta(turn: Turn): string {
  if (!turn.text) return "";
  const texto = turn.text
    .replace(/```[\s\S]*?```/g, "[código]")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/[*_~`#]/g, "")
    .trim();
  return texto.length > 400 ? texto.slice(0, 400) + "..." : texto;
}

export function FloatingMode({
  ativo,
  onToggle,
  query,
  onQueryChange,
  onSubmit,
  busy,
  ultimoTurno,
  microfone,
  ouvindo,
  onOuvir,
}: Props) {
  if (!ativo) return null;

  return (
    <div className="floating-container">
      <div className="floating-header">
        <span className="floating-brand">
          <span className="brand-mark" aria-hidden="true" />
          Aether
        </span>
        <div className="floating-actions">
          <button
            type="button"
            className="floating-btn"
            onClick={onToggle}
            title="Voltar ao modo normal (Ctrl+Shift+F)"
          >
            <Icon name="maximizar" />
          </button>
        </div>
      </div>

      <div className="floating-content">
        {ultimoTurno && ultimoTurno.role === "assistant" && (
          <div className="floating-response">
            <div className="floating-response-label">Aether</div>
            <div className="floating-response-text">
              {formatarResposta(ultimoTurno) || "…"}
            </div>
          </div>
        )}
        {busy && (
          <div className="floating-thinking">
            <span className="floating-dot" />
            <span className="floating-dot" />
            <span className="floating-dot" />
          </div>
        )}
      </div>

      <form
        className="floating-input-row"
        onSubmit={(e) => {
          e.preventDefault();
          onSubmit();
        }}
      >
        <input
          className="floating-input"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder="Pergunte algo..."
          autoFocus
          autoComplete="off"
          spellCheck={false}
        />
        {microfone && (
          <button
            type="button"
            className={`floating-mic${ouvindo ? " ativo" : ""}`}
            onClick={onOuvir}
          >
            <Icon name={ouvindo ? "wave" : "mic"} />
          </button>
        )}
        <button type="submit" className="floating-send" disabled={busy || !query.trim()}>
          <Icon name="enviar" />
        </button>
      </form>
    </div>
  );
}
