import { useT } from "../lib/i18n";
import { useFecharComEscape } from "../lib/teclado";
import type { Connector, ToolInfo } from "../lib/types";
import { CapabilityCards } from "./CapabilityCards";
import { Icon } from "./Icon";

interface Props {
  tools: ToolInfo[];
  connectors: Connector[];
  onPick: (tool: ToolInfo) => void;
  onClose: () => void;
}

/// A lista de ferramentas saiu da folha da conversa para cá: no começo dela a tela
/// é do que se diz, e o que se pode chamar é pedido pelo menu ou pelo `/` da barra.
/// Escolher uma fecha a janela e abre o formulário do argumento — a mesma mão do
/// `onPick` de sempre, sem a lista pendurada embaixo do pedido.
export function FerramentasDialog({ tools, connectors, onPick, onClose }: Props) {
  useFecharComEscape(onClose);
  const t = useT();

  const escolher = (tool: ToolInfo) => {
    onClose();
    onPick(tool);
  };

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("ferramentas.titulo")}>
      <div className="modal-card ferramentas-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("ferramentas.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        {tools.length === 0 ? (
          <p className="sheet-note">
            {connectors.length === 0 ? t("app.semServidor") : t("app.semFerramenta")}
          </p>
        ) : (
          <CapabilityCards tools={tools} connectors={connectors} onPick={escolher} />
        )}
      </div>
    </div>
  );
}