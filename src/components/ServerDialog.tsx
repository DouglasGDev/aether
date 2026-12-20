import { useCallback, useEffect, useRef, useState } from "react";
import { api, message, onOpencodeEvent, onServerEvent } from "../lib/api";
import { useIdioma, useT } from "../lib/i18n";
import type {
  Braco,
  CadeiaOpencode,
  CensoOpencode,
  Connector,
  DescobertaOpencode,
  EstadoPonte,
  PainelFontes,
  PluginColecao,
  PreferenciasOpencode,
  ProvedorView,
  ProvaOpencode,
  ServerEvent,
  ServidorCatalogo,
  ServidorMcpEstado,
  ServindoOpencode,
} from "../lib/types";
import { CadastroDeFonte } from "./CadastroDeFonte";
import { ConnectorForm } from "./ConnectorForm";
import { Copiavel } from "./Copiavel";
import { useFecharComEscape } from "../lib/teclado";
import { Icon } from "./Icon";

interface Props {
  connectors: Connector[];
  onRemove: (id: string) => void;
  onSaved: () => void;
  onClose: () => void;
}

/** O que a fila de eventos sabe de um servidor enquanto o npm trabalha. */
interface Obra {
  fase: "instalando" | "removendo";
  linhas: string[];
}

/** O nome da pasta do plugin: o manifesto é sempre o último trecho do caminho. */
function pastaDe(caminho: string) {
  const partes = caminho.split(/[\\/]+/).filter(Boolean);
  return partes.length > 1 ? partes[partes.length - 2] : caminho;
}

export function ServerDialog({ connectors, onRemove, onSaved, onClose }: Props) {
  useFecharComEscape(onClose);
  const t = useT();
  const { id: idioma } = useIdioma();
  const [catalogo, setCatalogo] = useState<ServidorCatalogo[] | null>(null);
  const [obras, setObras] = useState<Record<string, Obra>>({});
  const [falhas, setFalhas] = useState<Record<string, string>>({});
  const [erro, setErro] = useState<string | null>(null);
  const [estadoServidor, setEstadoServidor] = useState<ServidorMcpEstado | null>(null);
  const [token, setToken] = useState<string | null>(null);
  const [ponte, setPonte] = useState<EstadoPonte | null>(null);
  const [tokenPonte, setTokenPonte] = useState<string | null>(null);
  // Um clique por vez: levantar a ponte é abrir um ouvinte na placa de retorno.
  const abrindoPonte = useRef(false);
  const [rota, setRota] = useState<DescobertaOpencode | null>(null);
  const [servindo, setServindo] = useState<ServindoOpencode | null>(null);
  // As escolhas da rota (braço, modelo grátis, binário apontado) e as duas contas que a
  // cadeia devolve: o censo que o binário anuncia e a sonda que respondeu. Quando uma das
  // duas não veio, vem a causa no lugar — sem ela o chip simplesmente sumiria da linha.
  const [escolhas, setEscolhas] = useState<PreferenciasOpencode | null>(null);
  const [censo, setCenso] = useState<CensoOpencode | null>(null);
  const [prova, setProva] = useState<ProvaOpencode | null>(null);
  const [censoErro, setCensoErro] = useState<string | null>(null);
  const [provaErro, setProvaErro] = useState<string | null>(null);
  const [apontado, setApontado] = useState("");
  // O turno de prova: uma pergunta escrita à mão que a rota responde sem abrir
  // conversa nenhuma. A cadeia sonda se o binário responde; isto diz o que ele
  // responde, com as palavras de quem está olhando.
  const [turno, setTurno] = useState("");
  const [resposta, setResposta] = useState<string | null>(null);
  // As últimas linhas do filho, vivas ou mortas: é depois de ele cair que a pessoa
  // vai querer ler o que ele disse antes de cair.
  const [eco, setEco] = useState<string[]>([]);
  const [fontes, setFontes] = useState<PainelFontes | null>(null);
  // As pastas de plugin que não viraram escolha: o motivo vem do núcleo dito, e
  // sem ele a pessoa reinstala a pasta sem entender o que estava torto.
  const [plugins, setPlugins] = useState<PluginColecao | null>(null);
  // O formulário de serviço com chave: `null` fechado, "novo" criando, ou a linha
  // que está sendo editada.
  const [cadastroFonte, setCadastroFonte] = useState<ProvedorView | "novo" | null>(null);
  // Um clique por vez também aqui: a escolha grava o cadastro que o turno lê.
  const escolhendo = useRef(false);
  // As últimas linhas do npm: a janela é um painel, não um terminal.
  const [obra, setObra] = useState<string[]>([]);
  const [acao, setAcao] = useState<
    "nenhuma" | "instalando" | "abrindo" | "conferindo" | "validando" | "provando"
  >("nenhuma");
  // Um clique por servidor: o npm não aceita duas escritas na mesma árvore.
  const ocupado = useRef<Set<string>>(new Set());
  // Abrir a conexão escreve no mcp.json e levanta um ouvinte: dois cliques
  // ao mesmo tempo pediriam duas portas para a mesma conexão.
  const publicando = useRef(false);

  const recarregar = useCallback(async () => {
    try {
      setCatalogo(await api.mcpCatalog());
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const recarregarServidor = useCallback(async () => {
    try {
      const estado = await api.mcpServidorEstado();
      setEstadoServidor(estado);
      setToken(estado.ativa ? await api.mcpServidorToken() : null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const recarregarRota = useCallback(async () => {
    try {
      setRota(await api.opencodeEstado());
      setServindo(await api.opencodeServindo());
      setEscolhas(await api.opencodePreferencias());
      setEco(await api.opencodeSaida());
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const recarregarPonte = useCallback(async () => {
    try {
      const estado = await api.ponteEstado();
      setPonte(estado);
      setTokenPonte(estado.ativa ? await api.ponteToken() : null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const recarregarFontes = useCallback(async () => {
    try {
      setFontes(await api.fontePainel());
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const recarregarPlugins = useCallback(async () => {
    try {
      setPlugins(await api.pluginListar());
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  const escolherFonte = useCallback(async (id: string) => {
    if (escolhendo.current) return;
    escolhendo.current = true;
    try {
      setFontes(await api.fonteEscolher(id));
    } catch (cause) {
      setErro(message(cause));
    } finally {
      escolhendo.current = false;
    }
  }, []);

  const removerFonte = useCallback(async (id: string) => {
    try {
      setFontes(await api.fonteRemover(id));
    } catch (cause) {
      setErro(message(cause));
    }
  }, []);

  useEffect(() => {
    void recarregar();
    void recarregarServidor();
    void recarregarPonte();
    void recarregarRota();
    void recarregarFontes();
    void recarregarPlugins();
  }, [
    recarregar,
    recarregarServidor,
    recarregarPonte,
    recarregarRota,
    recarregarFontes,
    recarregarPlugins,
    idioma,
  ]);

  useEffect(() => {
    let desligar: (() => void) | undefined;
    let desfeita = false;
    void onOpencodeEvent((linha) => {
      setObra((atual) => [...atual, linha].slice(-6));
    }).then((un) => {
      if (desfeita) un();
      else desligar = un;
    });
    return () => {
      desfeita = true;
      desligar?.();
    };
  }, []);

  useEffect(() => {
    let desfeita = false;
    let desligar: (() => void) | undefined;
    const tratar = (evento: ServerEvent) => {
      const fechar = (id: string) =>
        setObras((atual) => {
          const proxima = { ...atual };
          delete proxima[id];
          return proxima;
        });
      switch (evento.type) {
        case "iniciou":
          setFalhas((atual) => ({ ...atual, [evento.id]: "" }));
          setObras((atual) => ({
            ...atual,
            [evento.id]: { fase: evento.instalando ? "instalando" : "removendo", linhas: [] },
          }));
          break;
        case "linha":
          setObras((atual) => {
            const obra = atual[evento.id] ?? { fase: "instalando", linhas: [] };
            // Guardar só o fim da fila: o npm escreve centenas de linhas e esta
            // janela não é um terminal.
            return {
              ...atual,
              [evento.id]: { ...obra, linhas: [...obra.linhas, evento.texto].slice(-6) },
            };
          });
          break;
        case "concluiu":
        case "removeu":
        case "cancelou":
          fechar(evento.id);
          void recarregar();
          onSaved();
          break;
        case "falhou":
          fechar(evento.id);
          setFalhas((atual) => ({ ...atual, [evento.id]: evento.erro }));
          void recarregar();
          break;
      }
    };
    void onServerEvent(tratar).then((un) => {
      if (desfeita) un();
      else desligar = un;
    });
    return () => {
      desfeita = true;
      desligar?.();
    };
  }, [recarregar, onSaved]);

  const agir = async (
    servidor: ServidorCatalogo,
    acao: "instalar" | "remover" | "conectar" | "desconectar",
  ) => {
    if (ocupado.current.has(servidor.id)) return;
    ocupado.current.add(servidor.id);
    setErro(null);
    try {
      // A barra de trabalho não é adivinhada aqui: o aplicativo emite "iniciou"
      // dizendo o que começou a fazer, e a linha segue o que ele informar.
      if (acao === "instalar") await api.mcpInstall(servidor.id);
      else if (acao === "remover") await api.mcpUninstall(servidor.id);
      else if (acao === "conectar") await api.connectConnector(servidor.id);
      else await api.disconnectConnector(servidor.id);
    } catch (cause) {
      setErro(message(cause));
      setObras((atual) => {
        const proxima = { ...atual };
        delete proxima[servidor.id];
        return proxima;
      });
    } finally {
      ocupado.current.delete(servidor.id);
      await recarregar();
      onSaved();
    }
  };

  const cancelar = async (servidor: ServidorCatalogo) => {
    setErro(null);
    try {
      const obtido = await api.mcpInstallCancel(servidor.id);
      // `false` é a resposta real do núcleo: não havia obra em curso. Uma
      // rejeição é outra coisa — o motivo real vai para a faixa de erro, em
      // vez de virar um "nada para cancelar" que não aconteceu.
      if (!obtido) setErro(t("servidores.nadaParaCancelar", { nome: servidor.nome }));
    } catch (cause) {
      setErro(message(cause));
    }
  };

  const alternar = async () => {
    if (publicando.current) return;
    publicando.current = true;
    setErro(null);
    try {
      if (estadoServidor?.ativa) await api.mcpServidorFechar();
      else await api.mcpServidorPublicar();
    } catch (cause) {
      setErro(message(cause));
    } finally {
      publicando.current = false;
      await recarregarServidor();
      onSaved();
    }
  };

  const alternarPonte = async () => {
    if (abrindoPonte.current) return;
    abrindoPonte.current = true;
    setErro(null);
    try {
      if (ponte?.ativa) await api.ponteFechar();
      else await api.pontePublicar();
    } catch (cause) {
      setErro(message(cause));
    } finally {
      abrindoPonte.current = false;
      await recarregarPonte();
      onSaved();
    }
  };

  const instalar = async () => {
    if (acao !== "nenhuma") return;
    setAcao("instalando");
    setObra([]);
    setErro(null);
    try {
      setRota(await api.opencodeInstalar());
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
      await recarregarRota();
      onSaved();
    }
  };

  const alternarServidor = async () => {
    if (acao !== "nenhuma") return;
    setAcao("abrindo");
    setErro(null);
    try {
      if (servindo) await api.opencodeFechar();
      else await api.opencodeAbrir();
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
      await recarregarRota();
      onSaved();
    }
  };

  // A cadeia inteira ditada de uma vez: descobrir, levantar o filho e — no braço grátis,
  // com modelo escolhido ou não — contar o catálogo e sondar até algum responder. O censo
  // não troca uma escolha já gravada; só elege onde não havia nenhuma. Instalar é da
  // garantia que roda na abertura (`FaixaOpencode`); o botão daqui é o refazer à mão.
  const aplicar = (cadeia: CadeiaOpencode) => {
    setRota(cadeia.descoberta);
    setServindo(cadeia.servindo);
    setCenso(cadeia.censo);
    setProva(cadeia.prova);
    setCensoErro(cadeia.censoErro);
    setProvaErro(cadeia.provaErro);
  };

  const conferir = async () => {
    if (acao !== "nenhuma") return;
    setAcao("conferindo");
    setErro(null);
    try {
      aplicar(await api.opencodeCadeia());
      setEscolhas(await api.opencodePreferencias());
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
      await recarregarRota();
      onSaved();
    }
  };

  // Trocar de braço grava e confere na mesma batida: o clique em «grátis» tem de
  // terminar com um modelo que respondeu, e não com um botão que escolhe nada.
  const escolherBraco = async (braco: Braco) => {
    if (acao !== "nenhuma" || escolhas?.braco === braco) return;
    setAcao("conferindo");
    setErro(null);
    try {
      setEscolhas(await api.opencodeBracoEscolher(braco));
      aplicar(await api.opencodeCadeia());
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
      await recarregarRota();
      onSaved();
    }
  };

  // Um executável que já existe na máquina, validado por versão. A string vazia desfaz
  // o apontamento e devolve a procura de casa.
  const validarBinario = async (caminho: string) => {
    if (acao !== "nenhuma") return;
    setAcao("validando");
    setErro(null);
    try {
      setRota(await api.opencodeBinarioApontar(caminho));
      setEscolhas(await api.opencodePreferencias());
      setApontado("");
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
      await recarregarRota();
      onSaved();
    }
  };

  // Um turno pela rota, sem conversa nenhuma no meio: o núcleo monta a mesma rota
  // que um turno real monta, com as escalas salvas do dono, e devolve o texto. A
  // cadeia sonda se o binário responde; isto diz o que ele responde.
  //
  // O portão do botão é `servindo`, e não «rota pronta»: `rota()` recusa sem filho de
  // pé, então com o portão errado o clique só enchia a faixa de erro.
  const provarTurno = async () => {
    if (acao !== "nenhuma" || turno.trim() === "") return;
    setAcao("provando");
    setErro(null);
    setResposta(null);
    try {
      setResposta(await api.opencodePerguntar(turno.trim()));
    } catch (cause) {
      setErro(message(cause));
    } finally {
      setAcao("nenhuma");
    }
  };

  // O conector embutido não é um servidor que o usuário cadastrou, e os do
  // catálogo já têm linha própria: aqui sobram só os cadastrados à mão.
  const ids = new Set(
    (catalogo ?? [])
      .filter((servidor) => servidor.cadastrado)
      .map((servidor) => servidor.id),
  );
  const manuais = connectors.filter(
    (connector) => connector.kind !== "builtin" && !ids.has(connector.id),
  );

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("servidores.titulo")}>
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("servidores.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        <p className="sheet-sep">{t("servidores.catalogo")}</p>
        <ul className="server-rows">
          {catalogo === null && (
            /* `<ul>` só aceita `<li>`: aqui o esqueleto é um item, não a janela. */
            <li className="skeleton" aria-hidden="true">
              <span className="skeleton-row" />
              <span className="skeleton-row" />
              <span className="skeleton-row" />
            </li>
          )}
          {catalogo?.map((servidor) => {
            const obra = obras[servidor.id];
            const falha = falhas[servidor.id];
            const atualizada = servidor.instalada === servidor.versao;
            return (
              <li key={servidor.id} className="server-row server-catalogo">
                <span className="server-name">{servidor.nome}</span>
                <p className="server-pacote">
                  {servidor.pacote}@{servidor.versao}
                </p>
                <p className="server-descricao">{servidor.descricao}</p>
                <div className="server-marcas">
                  {atualizada ? (
                    <span className="server-chip ok">
                      {t("servidores.versaoInstalada", { versao: servidor.instalada ?? "" })}
                    </span>
                  ) : servidor.instalada ? (
                    <span className="server-chip aviso">
                      {t("servidores.versaoDivergente", {
                        instalada: servidor.instalada,
                        versao: servidor.versao,
                      })}
                    </span>
                  ) : (
                    <span className="server-chip">{t("servidores.naoInstalado")}</span>
                  )}
                  {servidor.requerPastas && (
                    <span className="server-chip">{t("servidores.requerPastas")}</span>
                  )}
                  {servidor.conectado && (
                    <span className="server-chip ok">
                      {t("servidores.ferramentas", { n: servidor.ferramentas })}
                    </span>
                  )}
                </div>
                {obra && (
                  <div className="server-obra">
                    <span className="server-obra-fase">
                      {t(obra.fase === "removendo" ? "servidores.removendo" : "servidores.instalando")}
                    </span>
                    <button
                      type="button"
                      className="ghost small"
                      onClick={() => void cancelar(servidor)}
                    >
                      {t("geral.cancelar")}
                    </button>
                    {obra.linhas.length > 0 && (
                      <pre className="server-log">{obra.linhas.join("\n")}</pre>
                    )}
                  </div>
                )}
                {!obra && (
                  <div className="server-acoes">
                    {atualizada && servidor.cadastrado && !servidor.conectado && (
                      <button
                        type="button"
                        className="primary small"
                        onClick={() => void agir(servidor, "conectar")}
                      >
                        {t("servidores.conectar")}
                      </button>
                    )}
                    {servidor.conectado && (
                      <button
                        type="button"
                        className="ghost small"
                        onClick={() => void agir(servidor, "desconectar")}
                      >
                        {t("servidores.desconectar")}
                      </button>
                    )}
                    {!atualizada && (
                      <button
                        type="button"
                        className="primary small"
                        onClick={() => void agir(servidor, "instalar")}
                      >
                        {servidor.instalada
                          ? t("servidores.atualizar", { versao: servidor.versao })
                          : t("servidores.instalar")}
                      </button>
                    )}
                    {atualizada && !servidor.cadastrado && (
                      <button
                        type="button"
                        className="primary small"
                        onClick={() => void agir(servidor, "instalar")}
                      >
                        {t("servidores.adicionar")}
                      </button>
                    )}
                    {servidor.instalada && (
                      <button
                        type="button"
                        className="danger icon-only"
                        onClick={() => void agir(servidor, "remover")}
                        aria-label={t("servidores.desinstalar", { nome: servidor.nome })}
                      >
                        <Icon name="cross" />
                      </button>
                    )}
                  </div>
                )}
                {!obra && falha && <p className="server-falha">{falha}</p>}
              </li>
            );
          })}
        </ul>

        <p className="sheet-sep">{t("servidorMcp.estado")}</p>
        <ul className="server-rows">
          <li className="server-row server-catalogo">
            <span className="server-name">{t("servidorMcp.nome")}</span>
            <div className="server-marcas">
              <span
                className={`server-chip${estadoServidor?.ativa ? " ok" : ""}`}
              >
                {t(estadoServidor?.ativa ? "servidorMcp.servindo" : "servidorMcp.parada")}
              </span>
              {estadoServidor && (
                <span className="server-chip">
                  {t("servidores.ferramentas", { n: estadoServidor.ferramentas })}
                </span>
              )}
            </div>
            {estadoServidor?.ativa && (
              <>
                <Copiavel rotulo={t("servidorMcp.endereco")} valor={estadoServidor.url} />
                {token && (
                  <Copiavel rotulo={t("servidorMcp.token")} valor={token} oculto />
                )}
              </>
            )}
            <div className="server-acoes">
              <button
                type="button"
                className={estadoServidor?.ativa ? "ghost small" : "primary small"}
                onClick={() => void alternar()}
              >
                {t(estadoServidor?.ativa ? "servidorMcp.fechar" : "servidorMcp.abrir")}
              </button>
            </div>
          </li>
        </ul>

        <p className="sheet-sep">{t("fontes.titulo")}</p>
        <ul className="server-rows">
          <li className="server-row server-catalogo">
            <div className="server-marcas">
              {(fontes?.fontes ?? []).map((fonte) => (
                <button
                  key={fonte.id}
                  type="button"
                  className={
                    fontes?.ativo === fonte.id ? "primary small" : "ghost small"
                  }
                  disabled={!fonte.responde || fontes?.ativo === fonte.id}
                  onClick={() => void escolherFonte(fonte.id)}
                >
                  {fonte.nome}
                </button>
              ))}
            </div>
          </li>
          {(fontes?.itens ?? []).map((item) => (
            <li key={item.id} className="server-row">
              <span className="server-name">{item.nome}</span>
              <div className="server-marcas">
                <span className="server-chip">{item.modelo}</span>
                <span className="server-chip">{item.formato}</span>
                <span className={`server-chip${item.temChave ? " ok" : ""}`}>
                  {t(item.temChave ? "fontes.temChave" : "fontes.semChave")}
                </span>
              </div>
              <div className="server-acoes">
                <button
                  type="button"
                  className="ghost small"
                  onClick={() => setCadastroFonte(item)}
                >
                  {t("fontes.editar")}
                </button>
                <button
                  type="button"
                  className="ghost small"
                  onClick={() => void removerFonte(item.id)}
                >
                  {t("fontes.remover")}
                </button>
              </div>
            </li>
          ))}
          <li className="server-row">
            {cadastroFonte ? (
              <CadastroDeFonte
                key={cadastroFonte === "novo" ? "novo" : cadastroFonte.id}
                editando={cadastroFonte === "novo" ? null : cadastroFonte}
                onPronto={(painel) => {
                  setFontes(painel);
                  setCadastroFonte(null);
                }}
                onCancelar={() => setCadastroFonte(null)}
              />
            ) : (
              <button
                type="button"
                className="ghost small"
                onClick={() => setCadastroFonte("novo")}
              >
                {t("fontes.cadastrar")}
              </button>
            )}
          </li>
        </ul>

        {!!plugins?.quebrados.length && (
          <>
            <p className="sheet-sep">{t("fontes.pluginsQuebrados")}</p>
            <ul className="server-rows">
              {plugins.quebrados.map((quebrado) => (
                <li key={quebrado.caminho} className="server-row">
                  <span className="server-name">{pastaDe(quebrado.caminho)}</span>
                  <div className="server-marcas">
                    <span className="server-chip aviso">{quebrado.motivo}</span>
                  </div>
                </li>
              ))}
            </ul>
          </>
        )}

        <p className="sheet-sep">{t("ponte.titulo")}</p>
        <ul className="server-rows">
          <li className="server-row server-catalogo">
            <span className="server-name">{t("ponte.nome")}</span>
            <div className="server-marcas">
              <span className={`server-chip${ponte?.ativa ? " ok" : ""}`}>
                {t(ponte?.ativa ? "ponte.servindo" : "ponte.parada")}
              </span>
              <span className={`server-chip${ponte?.modelo ? " ok" : " aviso"}`}>
                {ponte?.modelo ?? t("ponte.semModelo")}
              </span>
              {!!ponte?.recusas && (
                <span className="server-chip aviso">
                  {t("ponte.recusas", { n: ponte.recusas })}
                </span>
              )}
            </div>
            {ponte?.ativa && (
              <>
                <Copiavel rotulo={t("ponte.endereco")} valor={ponte.url} />
                {tokenPonte && (
                  <Copiavel rotulo={t("ponte.token")} valor={tokenPonte} oculto />
                )}
              </>
            )}
            <div className="server-acoes">
              <button
                type="button"
                className={ponte?.ativa ? "ghost small" : "primary small"}
                onClick={() => void alternarPonte()}
              >
                {t(ponte?.ativa ? "ponte.fechar" : "ponte.abrir")}
              </button>
            </div>
          </li>
        </ul>

        <p className="sheet-sep">{t("opencode.titulo")}</p>
        <ul className="server-rows">
          <li className="server-row server-catalogo">
            <span className="server-name">{t("opencode.nome")}</span>
            <div className="server-marcas">
              <span
                className={`server-chip${rota?.situacao === "pronto" ? " ok" : " aviso"}`}
              >
                {t(
                  rota?.situacao === "pronto"
                    ? "opencode.pronto"
                    : rota?.situacao === "quebrado"
                      ? "opencode.quebrado"
                      : "opencode.ausente",
                )}
              </span>
              {rota?.versao && (
                <span className="server-chip">
                  {t("opencode.versao", { versao: rota.versao })}
                </span>
              )}
              {rota?.quebra && (
                <span className="server-chip aviso">
                  {t(
                    rota.quebra === "pos-instalacao"
                      ? "opencode.posInstalacao"
                      : rota.quebra === "sem-versao"
                        ? "opencode.semVersao"
                        : "opencode.naoRoda",
                  )}
                </span>
              )}
              {servindo && (
                <span className="server-chip ok">
                  {t("opencode.provedor", {
                    provedor: servindo.provedor,
                    modelo: servindo.modelo,
                  })}
                </span>
              )}
              {/* O braço escolhido não vira etiqueta: os dois botões abaixo já dizem
                  qual está ativo, e repetir a palavra numa linha cheia de chips é
                  encher a linha sem dizer nada novo. */}
              {escolhas?.modelo && !servindo && (
                <span className="server-chip">{escolhas.modelo}</span>
              )}
              {censo && (
                <span className="server-chip">
                  {t("opencode.censo", {
                    vistos: censo.vistos,
                    gratis: censo.gratis,
                    uteis: censo.uteis,
                  })}
                </span>
              )}
              {/* A sonda que respondeu só precisa ser dita quando não há servidor de pé
                  nomeando o mesmo par: com ele de pé, os dois chips seriam um espelho. */}
              {prova?.modelo && !servindo && (
                <span className="server-chip ok">
                  {t("opencode.provou", { modelo: prova.modelo })}
                </span>
              )}
              {escolhas?.binario && (
                <span className="server-chip">
                  {t("opencode.apontado", { caminho: escolhas.binario })}
                </span>
              )}
            </div>
            {/* A causa de não ter conta. Sem estas duas linhas a tela só cala: o chip do
                censo desaparece e quem olha não tem como saber se a conta não tem nada,
                se o catálogo não respondeu, ou se a cadeia nem tentou. */}
            {censoErro && (
              <div className="server-eco">
                <span className="server-sub">{t("opencode.censoFalhou")}</span>
                <pre className="server-log">{censoErro}</pre>
              </div>
            )}
            {provaErro && (
              <div className="server-eco">
                <span className="server-sub">{t("opencode.provaFalhou")}</span>
                <pre className="server-log">{provaErro}</pre>
              </div>
            )}
            {servindo && (
              <Copiavel rotulo={t("opencode.endereco")} valor={servindo.url} />
            )}
            {obra.length > 0 && <pre className="server-log">{obra.join("\n")}</pre>}
            {prova && prova.tentativas.some((tenta) => !tenta.ok) && (
              <div className="server-eco">
                <span className="server-sub">{t("opencode.tentativas")}</span>
                <pre className="server-log">
                  {prova.tentativas
                    .filter((tenta) => !tenta.ok)
                    .map((tenta) => `${tenta.id}: ${tenta.motivo ?? ""}`)
                    .join("\n")}
                </pre>
              </div>
            )}
            {eco.length > 0 && (
              <div className="server-eco">
                <span className="server-sub">{t("opencode.eco")}</span>
                <pre className="server-log">{eco.join("\n")}</pre>
              </div>
            )}
            <div className="server-acoes">
              <div
                className="server-bracos"
                role="group"
                aria-label={t("opencode.braco")}
              >
                <button
                  type="button"
                  className={escolhas?.braco === "placa" ? "primary small" : "ghost small"}
                  onClick={() => void escolherBraco("placa")}
                  disabled={acao !== "nenhuma"}
                >
                  {t("opencode.placa")}
                </button>
                <button
                  type="button"
                  className={escolhas?.braco === "gratis" ? "primary small" : "ghost small"}
                  onClick={() => void escolherBraco("gratis")}
                  disabled={acao !== "nenhuma"}
                >
                  {t("opencode.gratis")}
                </button>
              </div>
              <button
                type="button"
                className="ghost small"
                onClick={() => void conferir()}
                disabled={acao !== "nenhuma"}
              >
                {t(acao === "conferindo" ? "opencode.conferindo" : "opencode.conferir")}
              </button>
              {rota && rota.situacao !== "pronto" && (
                <button
                  type="button"
                  className="primary small"
                  onClick={() => void instalar()}
                  disabled={acao !== "nenhuma"}
                >
                  {t("opencode.instalar")}
                </button>
              )}
              {rota?.situacao === "pronto" && (
                <button
                  type="button"
                  className={servindo ? "ghost small" : "primary small"}
                  onClick={() => void alternarServidor()}
                  disabled={acao !== "nenhuma"}
                >
                  {t(servindo ? "opencode.fechar" : "opencode.abrir")}
                </button>
              )}
            </div>
            <div className="server-caminho">
              <input
                type="text"
                value={apontado}
                onChange={(evento) => setApontado(evento.target.value)}
                placeholder={t("opencode.apontar")}
                spellCheck={false}
              />
              <button
                type="button"
                className="ghost small"
                onClick={() => void validarBinario(apontado)}
                disabled={acao !== "nenhuma"}
              >
                {t("opencode.validar")}
              </button>
              {escolhas?.binario && (
                <button
                  type="button"
                  className="ghost icon-only"
                  onClick={() => void validarBinario("")}
                  disabled={acao !== "nenhuma"}
                  aria-label={t("opencode.desapontar")}
                >
                  <Icon name="cross" />
                </button>
              )}
            </div>
            <div className="server-caminho">
              <input
                type="text"
                value={turno}
                onChange={(evento) => setTurno(evento.target.value)}
                placeholder={t("opencode.turnoLugar")}
                spellCheck={false}
                onKeyDown={(evento) => {
                  if (evento.key === "Enter") void provarTurno();
                }}
              />
              <button
                type="button"
                className="ghost small"
                onClick={() => void provarTurno()}
                disabled={
                  acao !== "nenhuma" ||
                  turno.trim() === "" ||
                  servindo === null
                }
              >
                {t(acao === "provando" ? "opencode.provando" : "opencode.provarTurno")}
              </button>
            </div>
            {resposta !== null && <pre className="server-log">{resposta}</pre>}
          </li>
        </ul>

        {erro && <p className="sheet-error">{erro}</p>}
        {manuais.length > 0 && (
          <>
            <p className="sheet-sep">{t("servidores.cadastrados")}</p>
            <ul className="server-rows">
              {manuais.map((connector) => (
                <li key={connector.id} className="server-row">
                  <span className="server-name">{connector.name}</span>
                  <button
                    type="button"
                    className="danger icon-only"
                    onClick={() => onRemove(connector.id)}
                    aria-label={t("servidores.remover", { nome: connector.name })}
                  >
                    <Icon name="cross" />
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}
        <ConnectorForm onSaved={onSaved} />
      </div>
    </div>
  );
}
