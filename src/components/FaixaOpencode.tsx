import { useCallback, useEffect, useState } from "react";
import { api, message, onOpencodeGarantia } from "../lib/api";
import { useT } from "../lib/i18n";
import type { GarantiaOpencode } from "../lib/types";
import { Icon } from "./Icon";

/// O opencode garantido na abertura: procura e, faltando, instala sem pedir clique.
/// Achado de primeira, a faixa nem aparece; o que ela mostra é a instalação, o fim
/// dela por alguns segundos, ou a falha com o «Tentar de novo».
export function FaixaOpencode() {
  const t = useT();
  const [fase, setFase] = useState<GarantiaOpencode | null>(null);
  const [linha, setLinha] = useState("");

  const aplicar = useCallback((nova: GarantiaOpencode) => {
    setFase(nova);
    if (nova.fase === "instalando" && nova.linha) setLinha(nova.linha);
  }, []);

  const garantir = useCallback(() => {
    setLinha("");
    api
      .opencodeGarantir()
      .then(aplicar)
      .catch((causa) => aplicar({ fase: "falhou", erro: message(causa) }));
  }, [aplicar]);

  useEffect(() => {
    let parar: (() => void) | undefined;
    let vivo = true;
    void onOpencodeGarantia(aplicar).then((f) => {
      if (vivo) parar = f;
      else f();
      if (vivo) garantir();
    });
    return () => {
      vivo = false;
      parar?.();
    };
  }, [aplicar, garantir]);

  const instalou = fase?.fase === "pronto" && fase.instalou;
  useEffect(() => {
    if (!instalou) return;
    const relogio = window.setTimeout(() => setFase(null), 6000);
    return () => window.clearTimeout(relogio);
  }, [instalou]);

  if (fase === null || fase.fase === "procurando") return null;
  if (fase.fase === "pronto" && !fase.instalou) return null;

  return (
    <div className="tarefas-fila" role="status">
      {fase.fase === "instalando" && (
        <span className="tarefa correndo">
          <Icon name="clock" className="tarefa-icon" />
          <span className="tarefa-texto" title={linha}>
            {t("opencode.faixaInstalando")}
            {linha && ` · ${linha}`}
          </span>
        </span>
      )}
      {fase.fase === "pronto" && (
        <span className="tarefa">
          <Icon name="check" className="tarefa-icon" />
          <span className="tarefa-texto">{t("opencode.faixaPronto", { versao: fase.versao })}</span>
        </span>
      )}
      {fase.fase === "falhou" && (
        <span className="tarefa">
          <Icon name="warning" className="tarefa-icon" />
          <span className="tarefa-texto" title={fase.erro}>
            {t("opencode.faixaFalhou", { erro: fase.erro })}
          </span>
          <button type="button" className="tarefa-acao" onClick={garantir}>
            {t("opencode.tentarDeNovo")}
          </button>
          <button
            type="button"
            className="tarefa-acao"
            onClick={() => setFase(null)}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </span>
      )}
    </div>
  );
}
