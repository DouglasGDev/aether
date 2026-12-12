import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import { api, message } from "../lib/api";
import { useIdioma } from "../lib/i18n";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
}

export function VisionDialog({ onClose }: Props) {
  const { t } = useIdioma();
  const [base, setBase] = useState("");
  const [modelo, setModelo] = useState("");
  const [chave, setChave] = useState("");
  const [temChave, setTemChave] = useState(false);
  const [carregando, setCarregando] = useState(true);
  const [salvando, setSalvando] = useState(false);
  const [erro, setErro] = useState<string | null>(null);

  useFecharComEscape(onClose);

  useEffect(() => {
    let vivo = true;
    void api.visaoEstado().then((estado) => {
      if (!vivo) return;
      setBase(estado.base);
      setModelo(estado.modelo);
      setTemChave(estado.temChave);
    }).catch((cause) => {
      if (vivo) setErro(message(cause));
    }).finally(() => {
      if (vivo) setCarregando(false);
    });
    return () => { vivo = false; };
  }, []);

  async function salvar(event: FormEvent) {
    event.preventDefault();
    setSalvando(true);
    setErro(null);
    try {
      await api.visaoSalvar(base.trim(), modelo.trim(), chave.trim() || undefined);
      onClose();
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setSalvando(false);
    }
  }

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("anexos.configurarVisao")}>
      <form className="modal-card" onSubmit={(event) => void salvar(event)}>
        <header className="sheet-head">
          <span className="sheet-title">{t("anexos.configurarVisao")}</span>
          <button type="button" className="sheet-close" onClick={onClose} aria-label={t("geral.fechar")}>
            <Icon name="cross" />
          </button>
        </header>
        <p className="vision-aviso">{t("anexos.visaoAviso")}</p>
        {carregando ? <Esqueleto linhas={3} /> : (
          <div className="sheet-fields">
            <label className="field">
              <span className="field-label">{t("anexos.urlBase")}</span>
              <input value={base} onChange={(event) => setBase(event.target.value)} type="url" required placeholder="https://api.example.com/v1" />
            </label>
            <label className="field">
              <span className="field-label">{t("anexos.modelo")}</span>
              <input value={modelo} onChange={(event) => setModelo(event.target.value)} required />
            </label>
            <label className="field">
              <span className="field-label">{t("anexos.chave")}</span>
              <input
                value={chave}
                onChange={(event) => setChave(event.target.value)}
                type="password"
                autoComplete="new-password"
                placeholder={temChave ? t("anexos.chaveSalva") : ""}
              />
            </label>
          </div>
        )}
        {erro !== null && <div className="fault-bar" role="alert"><Icon name="warning" />{erro}</div>}
        <footer className="sheet-actions">
          <button type="button" className="secondary" onClick={onClose}>{t("geral.cancelar")}</button>
          <button type="submit" className="primary" disabled={carregando || salvando}>
            {salvando ? t("geral.salvando") : t("geral.salvar")}
          </button>
        </footer>
      </form>
    </div>
  );
}
