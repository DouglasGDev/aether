import { useState } from "react";
import { useT } from "../lib/i18n";
import { Icon } from "./Icon";

/** Um valor que se cola, não se digita: o endereço e o segredo saem do
    aplicativo exatamente como um cliente externo precisa recebê-los. O segredo
    fica mascarado na tela — copiar é o único caminho dele sair daqui. */
export function Copiavel({
  rotulo,
  valor,
  oculto = false,
}: {
  rotulo: string;
  valor: string;
  oculto?: boolean;
}) {
  const t = useT();
  const podeCopiar =
    typeof navigator !== "undefined" &&
    typeof navigator.clipboard?.writeText === "function";
  const [estado, setEstado] = useState<"nenhum" | "copiado" | "falhou">("nenhum");

  async function copiar() {
    try {
      await navigator.clipboard.writeText(valor);
      setEstado("copiado");
    } catch {
      // A recusa é do ambiente, não um sucesso disfarçado.
      setEstado("falhou");
    }
  }

  return (
    <div className="server-valor">
      <span className="server-valor-rotulo">{rotulo}</span>
      <code className="server-valor-texto">
        {oculto ? "•".repeat(Math.min(valor.length, 24)) : valor}
      </code>
      {podeCopiar && (
        <button
          type="button"
          className="ghost small"
          onClick={() => void copiar()}
          title={t("conversa.copiar")}
        >
          <Icon name={estado === "copiado" ? "check" : "copiar"} />
          {estado === "copiado"
            ? t("conversa.copiado")
            : estado === "falhou"
              ? t("conversa.copiarFalhou")
              : t("conversa.copiar")}
        </button>
      )}
    </div>
  );
}