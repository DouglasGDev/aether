import { useCallback, useEffect, useState } from "react";
import { api, message, onAgendaEvent } from "../lib/api";
import { data } from "../lib/display";
import { useIdioma } from "../lib/i18n";
import type { PainelAgenda } from "../lib/types";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
}

interface Ficha {
  titulo: string;
  minutos: string;
  recorrer: string;
  acao: "avisar" | "executar";
  texto: string;
}

const NOVA_FICHA: Ficha = {
  titulo: "",
  minutos: "5",
  recorrer: "",
  acao: "avisar",
  texto: "",
};

/// A agenda da tela é a agenda do núcleo: o mesmo `agenda.json` da pasta de
/// configuração, relido a cada operação. Não existe segunda lista guardada aqui
/// que possa disparar o que a pessoa acabou de tirar da tela.
export function AgendaDialog({ onClose }: Props) {
  useFecharComEscape(onClose);
  const { id, t } = useIdioma();
  const [painel, setPainel] = useState<PainelAgenda | null>(null);
  const [ficha, setFicha] = useState<Ficha | null>(null);
  const [ocupada, setOcupada] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  /// A primeira leitura terminou: sem isto, o `null` de um `agenda_listar` que
  /// ainda não respondeu viraria uma lista vazia que a pessoa lê como verdade.
  const [lido, setLido] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setPainel(await api.agendaListar());
      setLido(true);
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  /// O relógio do núcleo percorre a agenda a cada 30 s e reescreve o arquivo.
  /// Sem escutar o toque, a tela mostraria uma tarefa única que já saiu dela e
  /// o prazo da recorrente que já passou.
  useEffect(() => {
    let viva = true;
    const cancelamento = onAgendaEvent(() => {
      if (viva) void refresh();
    });
    return () => {
      viva = false;
      void cancelamento.then((parar) => parar());
    };
  }, [refresh]);

  async function marcar() {
    if (ficha === null) return;
    const bruto = ficha.minutos.trim();
    const minutos = bruto === "" ? Number.NaN : Number(bruto);
    if (!Number.isFinite(minutos)) {
      setErro(t("agenda.erro.prazoNumero"));
      return;
    }
    const recorrer = ficha.recorrer.trim();
    setOcupada(true);
    setErro(null);
    try {
      setPainel(
        await api.agendaCriar(
          ficha.titulo,
          minutos,
          recorrer === "" ? null : Number(recorrer),
          ficha.acao,
          ficha.texto,
        ),
      );
      setFicha(null);
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setOcupada(false);
    }
  }

  async function sair(tarefaId: string) {
    setOcupada(true);
    setErro(null);
    try {
      setPainel(await api.agendaCancelar(tarefaId));
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setOcupada(false);
    }
  }

  const itens = painel?.itens ?? [];

  return (
    <div
      className="modal"
      role="dialog"
      aria-modal="true"
      aria-label={t("agenda.titulo")}
    >
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("agenda.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        {!lido && erro === null && <Esqueleto linhas={2} />}

        {lido && (
          <>
            <p className="sheet-sep">
              {t("agenda.lista")}
              {painel !== null && painel.ilegiveis > 0
                ? t("agenda.ilegiveis", { n: painel.ilegiveis })
                : ""}
            </p>
            {itens.length === 0 ? (
              <p className="sheet-note">{t("agenda.vazia")}</p>
            ) : (
              <ul className="server-rows">
                {itens.map((item) => (
                  <li key={item.id} className="server-row">
                    <span className="server-name">{item.titulo}</span>
                    <div className="server-marcas">
                      <span
                        className="server-chip"
                        title={`${t("agenda.proximo")} · ${data(item.quando, id)}`}
                      >
                        {data(item.quando, id)}
                      </span>
                      <span className="server-chip">
                        {item.acao === "avisar"
                          ? t("agenda.avisar")
                          : t("agenda.executar")}
                      </span>
                      <span className={item.repetir > 0 ? "server-chip" : "server-chip aviso"}>
                        {item.repetir > 0
                          ? t("agenda.emMinutos", { n: item.repetir })
                          : t("agenda.umaVez")}
                      </span>
                    </div>
                    <div className="server-acoes">
                      <button
                        type="button"
                        className="danger icon-only"
                        onClick={() => void sair(item.id)}
                        disabled={ocupada}
                        aria-label={`${t("agenda.sair")} · ${item.titulo}`}
                      >
                        <Icon name="cross" />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}

        {ficha === null ? (
          <div className="sheet-actions">
            <button
              type="button"
              className="primary"
              onClick={() => {
                setErro(null);
                setFicha(NOVA_FICHA);
              }}
            >
              <Icon name="plus" />
              {t("agenda.nova")}
            </button>
          </div>
        ) : (
          <>
            <p className="sheet-sep">{t("agenda.nova")}</p>
            <div className="sheet-fields">
              <div className="field-row">
                <label>
                  {t("agenda.nome")}
                  <input
                    value={ficha.titulo}
                    onChange={(event) =>
                      setFicha({ ...ficha, titulo: event.target.value })
                    }
                    autoComplete="off"
                    spellCheck={false}
                  />
                </label>
                <label>
                  {t("agenda.minutos")}
                  <input
                    type="number"
                    min={0}
                    value={ficha.minutos}
                    onChange={(event) =>
                      setFicha({ ...ficha, minutos: event.target.value })
                    }
                  />
                </label>
              </div>

              <div className="field-row">
                <label>
                  {t("agenda.acao")}
                  <select
                    value={ficha.acao}
                    onChange={(event) =>
                      setFicha({
                        ...ficha,
                        acao: event.target.value as "avisar" | "executar",
                      })
                    }
                  >
                    <option value="avisar">{t("agenda.avisar")}</option>
                    <option value="executar">{t("agenda.executar")}</option>
                  </select>
                </label>
                <label>
                  {t("agenda.recorrer")}
                  <input
                    type="number"
                    min={0}
                    placeholder={t("agenda.umaVez")}
                    value={ficha.recorrer}
                    onChange={(event) =>
                      setFicha({ ...ficha, recorrer: event.target.value })
                    }
                  />
                </label>
              </div>

              <label>
                {t("agenda.conteudo")}
                <textarea
                  rows={3}
                  value={ficha.texto}
                  onChange={(event) =>
                    setFicha({ ...ficha, texto: event.target.value })
                  }
                  spellCheck={false}
                />
              </label>

              {erro !== null && (
                <p className="sheet-error" role="alert">
                  <Icon name="warning" />
                  {erro}
                </p>
              )}

              <div className="sheet-actions">
                <button
                  type="button"
                  className="ghost"
                  onClick={() => {
                    setFicha(null);
                    setErro(null);
                  }}
                >
                  {t("geral.cancelar")}
                </button>
                <button
                  type="button"
                  className="primary"
                  onClick={() => void marcar()}
                  disabled={ocupada}
                >
                  {t("agenda.marcar")}
                </button>
              </div>
            </div>
          </>
        )}

        {ficha === null && erro !== null && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            {erro}
          </p>
        )}
      </div>
    </div>
  );
}
