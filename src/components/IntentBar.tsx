import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as TecladoEvent } from "react";
import {
  buscaDeAtalho,
  buscaDeMencao,
  filtrarAtalhos,
  type Atalho,
  type Mencao,
} from "../lib/atalhos";
import { avaliarExpressao, formatarResultado } from "../lib/calculadora";
import { contarTexto } from "../lib/devtools";
import { useT } from "../lib/i18n";
import { useFecharComEscape } from "../lib/teclado";
import { Icon } from "./Icon";

export interface AnexoChat {
  id: string;
  nome: string;
  tipo: "imagem" | "texto";
  mime: string;
  conteudo: string;
  descricaoLocal?: string;
  imagemLocal?: string;
  imagem?: string;
  descricaoOnline?: string;
  truncado?: boolean;
  processandoOnline?: boolean;
}

interface Props {
  value: string;
  busy: boolean;
  onChange: (value: string) => void;
  onSubmit: () => void;
  /// A tarefa entra na fila e corre quando o slot libera: não prende a barra
  /// nem espera o turno atual — o que a barra de envio direto não faz.
  onTarefa: () => void;
  onCancel?: () => void;
  /// O microfone só aparece quando a voz existe e um modelo de escuta está
  /// baixado: sem ele, a barra é só texto, como sempre foi.
  microfone: boolean;
  ouvindo: boolean;
  transcrevendo: boolean;
  nivel: number;
  onOuvir: () => void;
  onTranscrever: () => void;
  onDescartar: () => void;
  anexos: AnexoChat[];
  anexosCarregando: boolean;
  onAnexar: (files: FileList | null) => void;
  onRemoverAnexo: (id: string) => void;
  onDescreverOnline: (id: string) => void;
  onAjustarVisao: () => void;
  atalhos: Atalho[];
  mencoes: Mencao[];
  /** Cada mudança deste número pede o foco do campo. */
  foco?: number;
}

/// Uma linha da folha. O atalho age e limpa a barra; a menção só escreve.
interface Sugestao {
  id: string;
  gatilho: string;
  rotulo: string;
  icon: string;
  detalhe?: string;
  onEscolher: () => void;
}

export function IntentBar({
  value,
  busy,
  onChange,
  onSubmit,
  onTarefa,
  onCancel,
  microfone,
  ouvindo,
  transcrevendo,
  nivel,
  onOuvir,
  onTranscrever,
  onDescartar,
  anexos,
  anexosCarregando,
  onAnexar,
  onRemoverAnexo,
  onDescreverOnline,
  onAjustarVisao,
  atalhos,
  mencoes,
  foco = 0,
}: Props) {
  const t = useT();
  const raiz = useRef<HTMLFormElement | null>(null);
  const campo = useRef<HTMLInputElement | null>(null);
  const lista = useRef<HTMLDivElement | null>(null);
  const [cursor, setCursor] = useState(0);
  const [ativo, setAtivo] = useState(0);
  /// Comprimento do pedido no momento em que a pessoa fechou a folha de
  /// propósito: enquanto ela não apagar nada, a folha não volta sozinha.
  const [dispensadoEm, setDispensadoEm] = useState<number | null>(null);
  /// Onde pôr o cursor depois de escrever uma menção — o campo é controlado,
  /// então o texto chega antes de o cursor ter para onde ir.
  const posicao = useRef<number | null>(null);

  const emAtalho = value.startsWith("/") && buscaDeAtalho(value) !== null;

  const sugestoes = useMemo<Sugestao[]>(() => {
    const busca = buscaDeAtalho(value);
    if (busca !== null)
      return filtrarAtalhos(atalhos, busca).map((atalho) => ({
        id: `/${atalho.nome}`,
        gatilho: `/${atalho.nome}`,
        rotulo: t(atalho.chave),
        icon: atalho.icon,
        onEscolher: () => {
          onChange("");
          setCursor(0);
          atalho.onDisparar();
        },
      }));
    const mencao = buscaDeMencao(value.slice(0, cursor));
    if (mencao === null) return [];
    return mencoes
      .filter((item) => item.nome.toLowerCase().includes(mencao.busca))
      .map((item) => ({
        id: `${item.chave}|${item.nome}`,
        gatilho: `@${item.nome}`,
        rotulo: t(item.chave),
        icon: item.icon,
        detalhe: item.detalhe,
        onEscolher: () => {
          const novo = mencao.desde + item.nome.length + 2;
          posicao.current = novo;
          /// O cursor do estado acompanha o do DOM: sem isto a folha se reabriria
          /// sobre a menção que acabou de ser escrita.
          setCursor(novo);
          onChange(
            `${value.slice(0, mencao.desde)}@${item.nome} ${value.slice(cursor)}`,
          );
        },
      }));
  }, [atalhos, mencoes, t, value, cursor, onChange]);

  const folha =
    sugestoes.length > 0 &&
    (dispensadoEm === null || value.length <= dispensadoEm);

  useEffect(() => setAtivo(0), [sugestoes]);

  /// A folha tem teto de altura (`max-height` em `styles.css`), e a lista de
  /// atalhos nasceu maior que ele no dia em que passou a acompanhar o menu: quem
  /// aperta a seta para baixo anda o `.ativo` para uma linha que não está na
  /// tela. O quadro não anda sozinho, então a conta é a do "nearest" — só que
  /// feita sobre a folha, para o palco não rolar junto com a lista.
  useEffect(() => {
    const quadro = lista.current;
    if (quadro === null) return;
    const linha = quadro.children[ativo];
    if (!(linha instanceof HTMLElement)) return;
    const caixa = quadro.getBoundingClientRect();
    const topo = linha.getBoundingClientRect().top - caixa.top;
    const fim = linha.getBoundingClientRect().bottom - caixa.bottom;
    if (topo < 0) quadro.scrollTop += topo;
    else if (fim > 0) quadro.scrollTop += fim;
  }, [ativo, folha]);

  useEffect(() => {
    if (foco > 0) campo.current?.focus();
  }, [foco]);

  useEffect(() => {
    if (posicao.current === null) return;
    const ate = posicao.current;
    posicao.current = null;
    campo.current?.focus();
    campo.current?.setSelectionRange(ate, ate);
  }, [value]);

  const fecharFolha = useCallback(() => {
    if (!folha) return;
    setDispensadoEm(value.length);
  }, [folha, value]);

  // O mesmo acordo do menu: clique fora fecha, e o Escape só é do app quando a
  // folha não o gastou — por isso `fecharFolha` previne antes de liberar a tecla.
  useFecharComEscape(fecharFolha);
  useEffect(() => {
    if (!folha) return;
    const fecharFora = (evento: MouseEvent) => {
      if (!raiz.current?.contains(evento.target as Node)) fecharFolha();
    };
    document.addEventListener("mousedown", fecharFora);
    return () => document.removeEventListener("mousedown", fecharFora);
  }, [folha, fecharFolha]);

  function escolher(sugestao: Sugestao) {
    setDispensadoEm(null);
    sugestao.onEscolher();
  }

  function teclar(evento: TecladoEvent<HTMLInputElement>) {
    if (!folha) return;
    if (evento.key === "ArrowDown" || evento.key === "ArrowUp") {
      evento.preventDefault();
      const passo = evento.key === "ArrowDown" ? 1 : -1;
      setAtivo((atual) => (atual + passo + sugestoes.length) % sugestoes.length);
      return;
    }
    if (evento.key === "Enter" || evento.key === "Tab") {
      evento.preventDefault();
      escolher(sugestoes[Math.min(ativo, sugestoes.length - 1)]);
      return;
    }
    if (evento.key === "Escape") {
      evento.preventDefault();
      fecharFolha();
    }
  }

  const escuta =
    microfone && ouvindo ? t("voz.gravando") : transcrevendo ? t("geral.carregando") : t("app.fale");

  // Calculadora inline: detecta expressão matemática e mostra resultado.
  const calcResult = useMemo(() => {
    if (value.startsWith("/") || value.startsWith("@")) return null;
    const resultado = avaliarExpressao(value);
    if (resultado === null) return null;
    return formatarResultado(resultado);
  }, [value]);

  // Smart input: contador discreto que aparece quando o texto tem substância.
  const inputStats = useMemo(() => {
    if (value.length < 20 || value.startsWith("/") || value.startsWith("@")) return null;
    return contarTexto(value);
  }, [value]);

  return (
    <form
      ref={raiz}
      className={ouvindo ? "intent ouvindo" : "intent"}
      onSubmit={(event) => {
        event.preventDefault();
        setDispensadoEm(null);
        onSubmit();
      }}
    >
      {(anexos.length > 0 || anexosCarregando) && (
        <div className="intent-attachments">
          {anexosCarregando && (
            <span className="intent-attachment" role="status">
              <Icon name="clock" />
              {t("anexos.processando")}
            </span>
          )}
          {anexos.map((anexo) => (
            <span className="intent-attachment" key={anexo.id}>
              <Icon name={anexo.tipo === "imagem" ? "camera" : "file"} />
              <span className="intent-attachment-name" title={anexo.nome}>{anexo.nome}</span>
              {anexo.tipo === "imagem" && (
                <button
                  type="button"
                  className="intent-attachment-action"
                  disabled={anexo.processandoOnline}
                  onClick={() => onDescreverOnline(anexo.id)}
                  aria-label={t("anexos.visaoOnline")}
                  title={t("anexos.visaoOnline")}
                >
                  <Icon name={anexo.processandoOnline ? "clock" : "globe"} />
                </button>
              )}
              <button
                type="button"
                className="intent-attachment-action"
                onClick={() => onRemoverAnexo(anexo.id)}
                aria-label={t("anexos.remover")}
              >
                <Icon name="cross" />
              </button>
            </span>
          ))}
        </div>
      )}
      <Icon name={ouvindo ? "wave" : "spark"} className="intent-icon" />
      <input
        ref={campo}
        className="intent-input"
        value={value}
        placeholder={escuta}
        autoComplete="off"
        spellCheck={false}
        aria-label={t("app.pedido")}
        aria-expanded={folha}
        aria-autocomplete="list"
        aria-controls={folha ? "intent-folha" : undefined}
        aria-activedescendant={
          folha ? `intent-opcao-${Math.min(ativo, sugestoes.length - 1)}` : undefined
        }
        onChange={(event) => {
          onChange(event.target.value);
          setCursor(event.target.selectionStart ?? event.target.value.length);
        }}
        onClick={(event) =>
          setCursor(event.currentTarget.selectionStart ?? 0)
        }
        onKeyUp={(event) => {
          const ate = event.currentTarget.selectionStart;
          if (ate !== null) setCursor(ate);
        }}
        onKeyDown={teclar}
      />
      {calcResult && (
        <span
          className="inline-calc"
          title="Clique para copiar"
          onClick={() => {
            navigator.clipboard.writeText(calcResult);
          }}
        >
          <Icon name="calculadora" className="inline-calc-icon" />
          = {calcResult}
        </span>
      )}
      {inputStats && !calcResult && (
        <span className="input-stats">
          {inputStats.palavras}p · {inputStats.caracteres}c
        </span>
      )}
      {folha && (
        <div
          ref={lista}
          id="intent-folha"
          className="intent-folha"
          role="listbox"
          aria-label={emAtalho ? t("atalhos.titulo") : t("mencao.titulo")}
        >
          {sugestoes.map((sugestao, at) => (
            <button
              type="button"
              role="option"
              id={`intent-opcao-${at}`}
              aria-selected={at === Math.min(ativo, sugestoes.length - 1)}
              key={sugestao.id}
              className={at === ativo ? "intent-item ativo" : "intent-item"}
              title={sugestao.detalhe ?? sugestao.gatilho}
              onMouseEnter={() => setAtivo(at)}
              onClick={() => escolher(sugestao)}
            >
              <Icon name={sugestao.icon} />
              <span className="intent-item-gatilho">{sugestao.gatilho}</span>
              <span className="intent-item-nome">{sugestao.rotulo}</span>
            </button>
          ))}
        </div>
      )}
      {ouvindo && (
        <span
          className="intent-nivel"
          role="progressbar"
          aria-label={t("voz.nivel")}
          aria-valuenow={Math.round(nivel * 100)}
          aria-valuemin={0}
          aria-valuemax={100}
        >
          <span className="intent-nivel-fill" style={{ width: `${Math.round(nivel * 100)}%` }} />
        </span>
      )}
      {microfone &&
        (ouvindo ? (
          <span className="intent-escuta">
            <button
              type="button"
              className="intent-send"
              disabled={transcrevendo}
              onClick={onTranscrever}
              aria-label={t("voz.transcrever")}
            >
              <Icon name="check" />
            </button>
            <button
              type="button"
              className="intent-send stop"
              onClick={onDescartar}
              aria-label={t("voz.descartar")}
            >
              <Icon name="cross" />
            </button>
          </span>
        ) : (
          <button
            type="button"
            className="intent-mic"
            disabled={busy}
            onClick={onOuvir}
            aria-label={t("voz.gravar")}
          >
            <Icon name="mic" />
          </button>
        ))}
      <label className="intent-attach" title={t("anexos.adicionar")}>
        <Icon name="file" />
        <input
          type="file"
          multiple
          accept="image/png,image/jpeg,image/webp,.txt,.md,.csv,.json,.html,.xml,.yaml,.yml,.toml,.log,.js,.jsx,.ts,.tsx,.rs,.py,.css,.sql"
          onChange={(event) => {
            onAnexar(event.currentTarget.files);
            event.currentTarget.value = "";
          }}
          aria-label={t("anexos.adicionar")}
        />
      </label>
      <button
        type="button"
        className="intent-attach"
        onClick={onAjustarVisao}
        aria-label={t("anexos.configurarVisao")}
        title={t("anexos.configurarVisao")}
      >
        <Icon name="globe" />
      </button>
      {busy && onCancel !== undefined ? (
        <button
          type="button"
          className="intent-send stop"
          onClick={onCancel}
          aria-label={t("app.parar")}
        >
          <Icon name="cross" />
        </button>
      ) : (
        <button
          type="submit"
          className="intent-send"
          disabled={busy || (value.trim() === "" && anexos.length === 0)}
          aria-label={t("app.enviar")}
        >
          <Icon name="send" />
        </button>
      )}
      <button
        type="button"
        className="intent-tarefa"
        disabled={value.trim() === "" || anexos.length > 0}
        onClick={onTarefa}
        aria-label={t("tarefas.enviar")}
        title={t("tarefas.enviar")}
      >
        <Icon name="clock" />
      </button>
    </form>
  );
}
