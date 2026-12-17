import { useCallback, useEffect, useState } from "react";
import { api, message } from "../lib/api";
import { useIdioma } from "../lib/i18n";
import type {
  AgenteCartao,
  CanalCartao,
  EstadoCanais,
  SessaoCanal,
  WebhookCanal,
} from "../lib/types";
import { useFecharComEscape } from "../lib/teclado";
import { Copiavel } from "./Copiavel";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
  /** Abre a conversa de uma sessão. A conversa da sessão é da casa das conversas,
   * então é a mesma mão que abre a de qualquer outra. */
  onAbrirConversa: (id: string) => void;
}

/// Os canais de fora como o registro o tem: a lista, a porta e as sessões do canal
/// escolhido. Não há cópia local do registro — cada ação devolve o cartão que o
/// registro acabou de escrever, e uma segunda cópia na tela mostraria um canal que
/// já saiu.
export function CanaisDialog({ onClose, onAbrirConversa }: Props) {
  useFecharComEscape(onClose);
  const { t } = useIdioma();

  const [canais, setCanais] = useState<CanalCartao[]>([]);
  const [lido, setLido] = useState(false);
  const [estado, setEstado] = useState<EstadoCanais | null>(null);
  const [agentes, setAgentes] = useState<AgenteCartao[]>([]);
  const [erro, setErro] = useState<string | null>(null);
  /// Um clique por vez: publicar levanta um endereço com segredo, e dois cliques
  /// deixariam um webhook de canal velho na tela.
  const [ocupada, setOcupada] = useState(false);

  /// O canal aberto para ver as sessões, e as sessões dele. Aberto é um id e não
  /// uma lista: só o canal escolhido carrega o corpo das suas sessões.
  const [aberto, setAberto] = useState<string | null>(null);
  const [sessoes, setSessoes] = useState<SessaoCanal[]>([]);
  /// O que está sendo digitado, por sessão. Cada sessão tem a sua: um rascunho só
  /// serviria para a primeira e as outras mostrariam a instrução gravada por cima
  /// do que a pessoa estava escrevendo.
  const [rascunhos, setRascunhos] = useState<Record<string, string>>({});
  /// A ordem do canal aberto, também por id: trocar de canal troca o que está na
  /// tela, e um rascunho velho não é ordem de nada.
  const [rascunhosCanal, setRascunhosCanal] = useState<Record<string, string>>({});
  const [webhook, setWebhook] = useState<WebhookCanal | null>(null);

  /// O canal novo, em três campos. O id é um slug que a pessoa escreve e o registro
  /// confere; a ordem é opcional e vale para toda sessão do canal.
  const [novoId, setNovoId] = useState("");
  const [novoNome, setNovoNome] = useState("");
  const [novaOrdem, setNovaOrdem] = useState("");

  const refresh = useCallback(async () => {
    try {
      const [lista, porta] = await Promise.all([api.canaisListar(), api.canaisEstado()]);
      setCanais(lista);
      setEstado(porta);
      setLido(true);
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  useEffect(() => {
    void refresh();
    // Os agentes são lidos uma vez: reler a cada pintura custaria uma chamada por
    // nada, e quem cria um agente fecha e reabre esta janela para vê-lo no seletor.
    api
      .agentesListar()
      .then((painel) => setAgentes(painel.itens))
      .catch(() => setAgentes([]));
  }, [refresh]);

  /// Trocar de canal troca as sessões, e os rascunhos vão junto: digitado para uma
  /// sessão que já não está na tela não é instrução de nada — nem a ordem do canal
  /// que fechado.
  const abrirSessoes = useCallback(
    async (id: string) => {
      setRascunhos({});
      setRascunhosCanal({});
      if (aberto === id) {
        setAberto(null);
        setSessoes([]);
        return;
      }
      setAberto(id);
      try {
        setSessoes(await api.canaisSessoes(id));
      } catch (cause) {
        setErro(message(cause));
        setSessoes([]);
      }
    },
    [aberto],
  );

  /// O cinto e as suspensórias de todo clique: ocupado, sem erro velho, e a recusa
  /// dita com o texto que o registro deu — não com a chave dela.
  async function agir<T>(faz: () => Promise<T>): Promise<T | undefined> {
    setOcupada(true);
    setErro(null);
    try {
      return await faz();
    } catch (cause) {
      setErro(message(cause));
      return undefined;
    } finally {
      setOcupada(false);
    }
  }

  function trocar(cartao: CanalCartao) {
    setCanais((atuais) => atuais.map((c) => (c.id === cartao.id ? cartao : c)));
  }

  return (
    <div
      className="modal"
      role="dialog"
      aria-modal="true"
      aria-label={t("canais.titulo")}
    >
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("canais.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        <p className="sheet-note">{t("canais.descricao")}</p>

        {!lido && erro === null && <Esqueleto linhas={2} />}

        {lido && (
          <>
            {canais.length === 0 ? (
              <p className="sheet-note">{t("canais.vazio")}</p>
            ) : (
              <ul className="server-rows">
                {canais.map((canal) => (
                  <li key={canal.id} className="server-row server-catalogo">
                    <span className="server-name">{canal.nome}</span>
                    <p className="server-pacote">
                      {canal.id} · {t("canais.tipoHttp")}
                    </p>
                    {canal.instrucoes !== "" && aberto !== canal.id && (
                      <p className="server-descricao">{canal.instrucoes}</p>
                    )}
                    <div className="server-marcas">
                      <span className={`server-chip${canal.ativo ? " ok" : ""}`}>
                        {t(canal.ativo ? "canais.canalLigado" : "canais.canalDesligado")}
                      </span>
                      <span className="server-chip">
                        {t("canais.sessoesN", { n: canal.sessoes })}
                      </span>
                      {canal.agente !== null && (
                        <span className="server-chip ok">{canal.agente}</span>
                      )}
                    </div>

                    <div className="server-acoes">
                      <label>
                        <span className="server-valor-rotulo">
                          {t("canais.agente")}
                        </span>
                        <select
                          value={canal.agente ?? ""}
                          disabled={ocupada}
                          aria-label={`${t("canais.escolherAgente")} · ${canal.nome}`}
                          onChange={(evento) => {
                            const escolhido = evento.target.value;
                            void agir(async () => {
                              trocar(
                                await api.canaisVincularAgente(
                                  canal.id,
                                  escolhido === "" ? null : escolhido,
                                ),
                              );
                            });
                          }}
                        >
                          <option value="">{t("canais.semAgente")}</option>
                          {agentes.length === 0 && (
                            <option value="" disabled>
                              {t("canais.semAgentes")}
                            </option>
                          )}
                          {agentes.map((agente) => (
                            <option key={agente.id} value={agente.id}>
                              {agente.nome}
                            </option>
                          ))}
                        </select>
                      </label>

                      <button
                        type="button"
                        className="ghost small"
                        onClick={() => void abrirSessoes(canal.id)}
                        disabled={ocupada}
                      >
                        {t(
                          aberto === canal.id
                            ? "canais.esconderSessoes"
                            : "canais.verSessoes",
                        )}
                      </button>
                      <button
                        type="button"
                        className={canal.ativo ? "ghost small" : "primary small"}
                        onClick={() =>
                          void agir(async () => {
                            trocar(await api.canaisDefinirAtivo(canal.id, !canal.ativo));
                          })
                        }
                        disabled={ocupada}
                      >
                        {t(canal.ativo ? "canais.desligar" : "canais.ligar")}
                      </button>
                      <button
                        type="button"
                        className="ghost small"
                        onClick={() =>
                          void agir(async () => {
                            setWebhook(await api.canaisPublicar(canal.id));
                          })
                        }
                        disabled={ocupada || !canal.ativo || canal.agente === null}
                      >
                        <Icon name="plug" />
                        {t("canais.publicar")}
                      </button>
                      <button
                        type="button"
                        className="danger icon-only"
                        onClick={() =>
                          void agir(async () => {
                            await api.canaisRemover(canal.id);
                            setCanais((atuais) =>
                              atuais.filter((c) => c.id !== canal.id),
                            );
                            if (aberto === canal.id) {
                              setAberto(null);
                              setSessoes([]);
                            }
                          })
                        }
                        disabled={ocupada}
                        aria-label={`${t("canais.remover")} · ${canal.nome}`}
                      >
                        <Icon name="trash" />
                      </button>
                    </div>

                    {aberto === canal.id && (
                      <div className="server-valor-bloco">
                        <span className="server-valor-rotulo">
                          {t("canais.ordem")}
                        </span>
                        <p className="server-descricao">
                          {t("canais.ordemDica")}
                        </p>
                        <textarea
                          value={rascunhosCanal[canal.id] ?? canal.instrucoes}
                          disabled={ocupada}
                          aria-label={`${t("canais.ordem")} · ${canal.nome}`}
                          onChange={(evento) =>
                            setRascunhosCanal((atos) => ({
                              ...atos,
                              [canal.id]: evento.target.value,
                            }))
                          }
                        />
                        <div className="server-acoes">
                          <button
                            type="button"
                            className="ghost small"
                            onClick={() =>
                              void agir(async () => {
                                trocar(
                                  await api.canaisDefinirInstrucoes(
                                    canal.id,
                                    rascunhosCanal[canal.id] ?? canal.instrucoes,
                                  ),
                                );
                                setRascunhosCanal((atos) => {
                                  const novos = { ...atos };
                                  delete novos[canal.id];
                                  return novos;
                                });
                              })
                            }
                            disabled={ocupada}
                          >
                            {t("canais.gravar")}
                          </button>
                        </div>
                      </div>
                    )}

                    {aberto === canal.id && (
                      <div className="server-valor-bloco">
                        <span className="server-valor-rotulo">
                          {t("canais.sessoes")}
                        </span>
                        {sessoes.length === 0 && (
                          <p className="server-descricao">{t("canais.vazio")}</p>
                        )}
                        {sessoes.map((sessao) => (
                          <div key={sessao.id} className="server-valor">
                            <span className="server-valor-rotulo">
                              {t("canais.chave")}: {sessao.chave}
                            </span>
                            {sessao.instrucoes === "" && (
                              <p className="server-descricao">
                                {t("canais.semInstrucao")}
                              </p>
                            )}
                            <textarea
                              value={rascunhos[sessao.id] ?? sessao.instrucoes}
                              disabled={ocupada}
                              aria-label={`${t("canais.instrucoesSessao")} · ${sessao.chave}`}
                              onChange={(evento) =>
                                setRascunhos((atos) => ({
                                  ...atos,
                                  [sessao.id]: evento.target.value,
                                }))
                              }
                            />
                            <div className="server-acoes">
                              <button
                                type="button"
                                className="ghost small"
                                onClick={() =>
                                  void agir(async () => {
                                    await api.canaisDefinirInstrucoesSessao(
                                      canal.id,
                                      sessao.chave,
                                      rascunhos[sessao.id] ?? sessao.instrucoes,
                                    );
                                    setRascunhos((atos) => {
                                      const novos = { ...atos };
                                      delete novos[sessao.id];
                                      return novos;
                                    });
                                    setSessoes(await api.canaisSessoes(canal.id));
                                  })
                                }
                                disabled={ocupada}
                              >
                                {t("canais.gravar")}
                              </button>
                              <button
                                type="button"
                                className="ghost small"
                                onClick={() => onAbrirConversa(sessao.conversa)}
                              >
                                <Icon name="conversa" />
                                {t("canais.abrirConversa")}
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}

            <p className="sheet-sep">{t("canais.novoCanal")}</p>
            <div className="server-valor-bloco">
              <input
                value={novoId}
                placeholder={t("canais.id")}
                aria-label={t("canais.id")}
                onChange={(evento) => setNovoId(evento.target.value)}
              />
              <p className="server-pacote">{t("canais.idDica")}</p>
              <input
                value={novoNome}
                placeholder={t("canais.nome")}
                aria-label={t("canais.nome")}
                onChange={(evento) => setNovoNome(evento.target.value)}
              />
              <p className="server-pacote">{t("canais.nomeDica")}</p>
              <textarea
                value={novaOrdem}
                placeholder={t("canais.ordem")}
                aria-label={t("canais.ordem")}
                onChange={(evento) => setNovaOrdem(evento.target.value)}
              />
              <p className="server-pacote">{t("canais.ordemDica")}</p>
              <button
                type="button"
                className="primary small"
                onClick={() =>
                  void agir(async () => {
                    const criado = await api.canaisCriar(
                      novoId.trim(),
                      novoNome.trim(),
                      "http",
                      novaOrdem,
                    );
                    setCanais((atuais) => [...atuais, criado]);
                    setNovoId("");
                    setNovoNome("");
                    setNovaOrdem("");
                  })
                }
                disabled={
                  ocupada || novoId.trim() === "" || novoNome.trim() === ""
                }
              >
                <Icon name="plus" />
                {t("canais.criar")}
              </button>
            </div>

            <p className="sheet-sep">{t("canais.porta")}</p>
            <div className="server-marcas">
              <span className={`server-chip${estado?.ativa ? " ok" : " aviso"}`}>
                {t(estado?.ativa ? "canais.portaLigada" : "canais.portaFechada")}
              </span>
              {estado !== null && estado.recusas > 0 && (
                <span className="server-chip">
                  {t("canais.recusasN", { n: estado.recusas })}
                </span>
              )}
              {estado !== null && estado.recusas === 0 && (
                <span className="server-chip">{t("canais.semRecusas")}</span>
              )}
            </div>
            {estado?.ativa && estado.url !== "" && (
              <Copiavel rotulo={t("canais.porta")} valor={estado.url} />
            )}
            {webhook !== null && (
              <div className="server-valor-bloco">
                <span className="server-valor-rotulo">
                  {t("canais.webhook")} · {webhook.canal}
                </span>
                <Copiavel rotulo={t("canais.webhook")} valor={webhook.url} />
                <Copiavel rotulo={t("canais.sigilo")} valor={webhook.sigilo} oculto />
              </div>
            )}
            <div className="server-acoes">
              <button
                type="button"
                className={estado?.ativa ? "ghost small" : "primary small"}
                onClick={() =>
                  void agir(async () => {
                    await api.canaisDerrubar();
                    setWebhook(null);
                    await refresh();
                  })
                }
                disabled={ocupada || !estado?.ativa}
              >
                {t("canais.fecharPorta")}
              </button>
            </div>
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