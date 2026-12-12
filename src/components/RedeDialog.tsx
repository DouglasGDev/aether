import { useCallback, useEffect, useState } from "react";
import { api, message } from "../lib/api";
import { inteiro } from "../lib/display";
import { useIdioma } from "../lib/i18n";
import type { EstadoRede } from "../lib/types";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
  /// Ligar ou desligar muda o catálogo que o modelo vê — a ferramenta entra ou
  /// sai da lista. Quem redesenha os cartões é o `App`, como já faz no idioma.
  onChange: () => void;
}

/// O interruptor da saída à web. Uma chave só, e ela é a mesma que o núcleo lê na
/// abertura (`rede.json`, `state.rede_path`): não existe segundo botão na tela
/// que possa divergir do primeiro. Sem texto explicativo — nesta casa um
/// interruptor se nomeia sozinho, e o que aparece aqui são estados e hosts.
export function RedeDialog({ onClose, onChange }: Props) {
  useFecharComEscape(onClose);
  const { id, t } = useIdioma();
  const [estado, setEstado] = useState<EstadoRede | null>(null);
  const [ocupada, setOcupada] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  /// A primeira leitura terminou: sem isto, o `null` de um `rede_estado` que
  /// ainda não respondeu viraria um botão cinza que a pessoa clica às cegas.
  const [lido, setLido] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setEstado(await api.redeEstado());
      setLido(true);
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function ajustar(ativa: boolean) {
    setOcupada(true);
    setErro(null);
    try {
      // A tela mostra o que o núcleo devolveu, não o que foi clicado: uma
      // gravação que estoura no disco não pode vencer a tela.
      setEstado(await api.redeAjustar(ativa));
      onChange();
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setOcupada(false);
    }
  }

  const ativa = estado?.ativa === true;
  const hosts = estado?.hosts ?? [];
  const acao = ativa ? "rede.desligar" : "rede.ligar";

  return (
    <div
      className="modal"
      role="dialog"
      aria-modal="true"
      aria-label={t("rede.titulo")}
    >
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("rede.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        <p className="vision-aviso">{t("rede.descricao")}</p>
        {!lido && erro === null && <Esqueleto linhas={2} />}

        {estado !== null && (
          <>
            <div className="field-row">
              <div className="field">
                <span className="field-label">{t("rede.estado")}</span>
                <span className="adaptador-chips">
                  <span className={ativa ? "memoria-chip gpu" : "memoria-chip aviso"}>
                    <Icon name={ativa ? "check" : "cross"} />
                    {t(ativa ? "rede.ligada" : "rede.desligada")}
                  </span>
                </span>
              </div>

              <div className="field">
                <span className="field-label">{t(acao)}</span>
                <span className="toggle-row">
                  <button
                    type="button"
                    className={ativa ? "toggle on" : "toggle"}
                    aria-pressed={ativa}
                    disabled={ocupada}
                    aria-label={`${t(acao)} · ${t("rede.titulo")}`}
                    title={t(acao)}
                    onClick={() => void ajustar(!ativa)}
                  >
                    <span className="toggle-knob" />
                  </button>
                </span>
              </div>
            </div>

            {hosts.length > 0 && (
              <div className="field">
                <span className="field-label">{t("rede.hosts")}</span>
                <span className="adaptador-chips">
                  {hosts.map((host) => (
                    <span key={host} className="memoria-chip">
                      {host}
                    </span>
                  ))}
                </span>
              </div>
            )}

            <div className="field">
              <span className="field-label">{t("rede.consultas")}</span>
              <span className="adaptador-chips">
                <span className="memoria-chip">{inteiro(estado.consultas, id)}</span>
              </span>
            </div>
          </>
        )}

        {erro !== null && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            <span>{erro}</span>
          </p>
        )}
      </div>
    </div>
  );
}
