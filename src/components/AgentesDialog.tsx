import { useCallback, useEffect, useState } from "react";
import { api, message, onAgenteEvent } from "../lib/api";
import { ESTADO_AGENTE_KEY } from "../lib/display";
import { useIdioma } from "../lib/i18n";
import type { AgenteCartao, PainelAgentes } from "../lib/types";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
  onAbrirConversa: (id: string) => void;
}

/// O chip que cada estado merece: o que anda acende, o que foi interrompido avisa,
/// e a fila ou pausa continua neutra.
function classeDaFicha(estado: AgenteCartao["estado"]): string {
  if (estado === "concluido" || estado === "correndo") return "server-chip ok";
  if (
    estado === "erro" ||
    estado === "parado" ||
    estado === "interrompido"
  ) {
    return "server-chip aviso";
  }
  return "server-chip";
}

/// O bando de fundo como o núcleo o tem. Não há lista própria aqui: as ações
/// devolvem o painel que o registro acabou de escrever, e um evento do
/// bando relê tudo — uma segunda cópia na tela mostraria um agente que já saiu.
export function AgentesDialog({ onClose, onAbrirConversa }: Props) {
  useFecharComEscape(onClose);
  const { t } = useIdioma();
  const [painel, setPainel] = useState<PainelAgentes | null>(null);
  const [ocupada, setOcupada] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  /// A primeira leitura terminou: o `null` de um `agentes_listar` que ainda não
  /// respondeu não é uma lista vazia, e a pessoa não pode ler vazio onde há
  /// agentes rodando.
  const [lido, setLido] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setPainel(await api.agentesListar());
      setLido(true);
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  /// Uma volta de agente grava na conversa dele e um aviso reescreve a do pai, e
  /// nenhum dos dois turnos passou por esta janela. O evento é o que diz que a
  /// lista mudou de estado; a conversa em si se relê pela faixa do app.
  useEffect(() => {
    let viva = true;
    const cancelamento = onAgenteEvent((evento) => {
      if (!viva) return;
      if (evento.type === "falhaPersistencia") {
        void refresh().finally(() => {
          if (viva) setErro(evento.erro);
        });
      } else {
        void refresh();
      }
    });
    return () => {
      viva = false;
      void cancelamento.then((parar) => parar());
    };
  }, [refresh]);

  async function agir(
    id: string,
    comando: "parar" | "pausar" | "retomar" | "remover",
  ) {
    setOcupada(true);
    setErro(null);
    try {
      if (comando === "parar") setPainel(await api.agenteParar(id));
      else if (comando === "pausar") setPainel(await api.agentePausar(id));
      else if (comando === "retomar") setPainel(await api.agenteRetomar(id));
      else setPainel(await api.agenteRemover(id));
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
      aria-label={t("agentes.titulo")}
    >
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("agentes.titulo")}</span>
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
            {itens.length === 0 ? (
              <p className="sheet-note">{t("agentes.vazio")}</p>
            ) : (
              <ul className="server-rows">
                {itens.map((item) => (
                  <li key={item.id} className="server-row server-catalogo">
                    <span className="server-name">{item.nome}</span>
                    <p className="server-pacote">{item.id}</p>
                    <p className="server-descricao">{item.objetivo}</p>
                    <div className="server-marcas">
                      <span className={classeDaFicha(item.estado)}>
                        {t(ESTADO_AGENTE_KEY[item.estado])}
                      </span>
                      <span className="server-chip">
                        {item.voltas === 1
                          ? t("agentes.umaVolta")
                          : t("agentes.voltasN", { n: item.voltas })}
                      </span>
                      {item.ordens > 0 && (
                        <span className="server-chip">
                          {t("agentes.ordensN", { n: item.ordens })}
                        </span>
                      )}
                    </div>
                    {item.resultado !== null && (
                      <div className="server-valor-bloco">
                        <span className="server-valor-rotulo">
                          {t("agentes.resultado")}
                        </span>
                        <p className="server-descricao">{item.resultado}</p>
                      </div>
                    )}
                    {item.erro !== null && (
                      <p className="server-falha">{item.erro}</p>
                    )}
                    <div className="server-acoes">
                      <button
                        type="button"
                        className="ghost small"
                        onClick={() => onAbrirConversa(item.conversa)}
                        aria-label={`${t("agentes.abrirConversa")} · ${item.nome}`}
                      >
                        <Icon name="conversa" />
                        {t("agentes.abrirConversa")}
                      </button>
                      {(item.estado === "fila" || item.estado === "correndo") && (
                        <button
                          type="button"
                          className="ghost small"
                          onClick={() => void agir(item.id, "pausar")}
                          disabled={ocupada}
                        >
                          {t("agentes.pausar")}
                        </button>
                      )}
                      {(item.estado === "pausado" ||
                        item.estado === "interrompido") && (
                        <button
                          type="button"
                          className="ghost small"
                          onClick={() => void agir(item.id, "retomar")}
                          disabled={ocupada}
                        >
                          <Icon name="play" />
                          {t("agentes.retomar")}
                        </button>
                      )}
                      {(item.estado === "fila" ||
                        item.estado === "correndo" ||
                        item.estado === "pausado" ||
                        item.estado === "interrompido") && (
                        <button
                          type="button"
                          className="ghost small"
                          onClick={() => void agir(item.id, "parar")}
                          disabled={ocupada}
                        >
                          <Icon name="stop" />
                          {t("agentes.parar")}
                        </button>
                      )}
                      <button
                        type="button"
                        className="danger icon-only"
                        onClick={() => void agir(item.id, "remover")}
                        disabled={ocupada || item.estado === "correndo"}
                        aria-label={`${t("agentes.remover")} · ${item.nome}`}
                      >
                        <Icon name="trash" />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}

        {erro !== null && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            {erro}
          </p>
        )}
      </div>
    </div>
  );
}
