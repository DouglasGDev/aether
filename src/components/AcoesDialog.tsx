import { useCallback, useEffect, useState } from "react";
import { api, message } from "../lib/api";
import {
  CORRENTE_KEY,
  EFFECT_ICON,
  EFFECT_KEY,
  MODO_ACAO_KEY,
  VEREDICTO_KEY,
  acaoTitulo,
  bytes as bytesTxt,
  data,
  duracao,
  inteiro,
} from "../lib/display";
import { useIdioma } from "../lib/i18n";
import type { Conferencia, PainelAcoes, VeredictoAcao } from "../lib/types";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
  /// A folha muda enquanto a tela está aberta — cada turno escreve linhas. Um
  /// toque no relógio de 5 s é o preço de a lista não ficar descrevendo o turno
  /// que já passou enquanto a pessoa lê a linha anterior.
  vigia?: number;
  /// A conferência sobe para o app: o ponto do menu é o selo da corrente, e ele tem
  /// de valer o que a última leitura mediu, não o que a janela achava ao abrir.
  onCorrente?: (corrente: Conferencia) => void;
}

const JANELAS: { minutos: number | null; chave: string }[] = [
  { minutos: 60, chave: "registro.janela1h" },
  { minutos: 240, chave: "registro.janela4h" },
  { minutos: 1440, chave: "registro.janela24h" },
  { minutos: 10080, chave: "registro.janela7d" },
  { minutos: null, chave: "registro.janelaToda" },
];

const VEREDICTOS: (VeredictoAcao | "todos")[] = [
  "todos",
  "permitida",
  "aprovada",
  "negada-modo",
  "negada-card",
  "cancelada",
  "caiu-card",
  "duplicada",
];

/// O recorte mora num estado só, não um por campo: a leitura é função dele, e
/// partes que precisam bater entre si é como a folha passa a ter duas respostas
/// para a mesma pergunta.
interface Filtro {
  ferramenta: string;
  veredicto: VeredictoAcao | "todos";
  /// `null` é a janela toda: o recorte do histórico que a poda deixou.
  minutos: number | null;
  limite: number;
}

const RECORTE_INICIAL: Filtro = {
  ferramenta: "",
  veredicto: "todos",
  minutos: 1440,
  limite: 200,
};

export function AcoesDialog({ onClose, vigia = 5000, onCorrente }: Props) {
  useFecharComEscape(onClose);
  const { id, t } = useIdioma();
  const [recorte, setRecorte] = useState<Filtro>(RECORTE_INICIAL);
  const [painel, setPainel] = useState<PainelAcoes | null>(null);
  const [lido, setLido] = useState(false);
  const [erro, setErro] = useState<string | null>(null);

  const ler = useCallback(async () => {
    try {
      const saida = await api.acoesPainel({
        ferramenta: recorte.ferramenta.trim() === "" ? undefined : recorte.ferramenta.trim(),
        veredicto: recorte.veredicto === "todos" ? undefined : recorte.veredicto,
        minutos: recorte.minutos ?? undefined,
        limite: recorte.limite,
      });
      setPainel(saida);
      onCorrente?.(saida.corrente);
      setLido(true);
      setErro(null);
    } catch (cause) {
      setErro(message(cause));
    }
  }, [recorte, onCorrente]);

  /// A digitação no filtro de ferramenta não reconsulta a cada tecla: 250 ms de
  /// espera e uma leitura só, sobre a janela que já estava pedida.
  useEffect(() => {
    const atraso = setTimeout(() => void ler(), 250);
    return () => clearTimeout(atraso);
  }, [ler]);

  useEffect(() => {
    if (vigia <= 0) return;
    const relogio = setInterval(() => void ler(), vigia);
    return () => clearInterval(relogio);
  }, [ler, vigia]);

  const corrente = painel?.corrente ?? null;
  const itens = painel?.itens ?? [];
  /// O selo é a única parte desta tela que não é lista: `rompida` e `falhas` são o
  /// que a pessoa precisa ver antes de confiar no que está abaixo dele.
  const selo = corrente?.estado ?? "vazia";
  const seloRuim = corrente !== null && (corrente.estado === "rompida" || corrente.falhas > 0);

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("registro.titulo")}>
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("registro.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        {!lido && erro === null && <Esqueleto linhas={4} />}

        {corrente !== null && (
          <div className="registro-cabeca">
            <span className={`server-chip ${seloRuim ? "aviso" : "ok"}`}>
              <Icon name={seloRuim ? "warning" : "shield"} />
              {t(CORRENTE_KEY[selo])}
            </span>
            <span className="server-chip">
              {t("registro.linhas", { n: inteiro(corrente.linhas, id) })}
            </span>
            {corrente.podadas > 0 && (
              <span className="server-chip" title={t("registro.podadas")}>
                {t("registro.podadas", { n: inteiro(corrente.podadas, id) })}
              </span>
            )}
            {corrente.falhas > 0 && (
              <span className="server-chip aviso" title={t("registro.falhas")}>
                {t("registro.falhas", { n: inteiro(corrente.falhas, id) })}
              </span>
            )}
            {corrente.estado === "rompida" && corrente.seq !== null && (
              <span className="server-chip aviso">
                {t("registro.linhaDefeito", { n: corrente.seq })}
                {corrente.motivo ? ` · ${t(`registro.motivo.${corrente.motivo}`)}` : ""}
              </span>
            )}
          </div>
        )}

        {corrente?.quarentena && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            {t("registro.quarentenaTela", { arquivo: corrente.quarentena })}
          </p>
        )}

        <div className="sheet-fields registro-filtros">
          <div className="field-row">
            <label>
              {t("registro.janela")}
              <select
                value={String(recorte.minutos)}
                onChange={(event) => {
                  const bruto = event.target.value;
                  setRecorte({ ...recorte, minutos: bruto === "null" ? null : Number(bruto) });
                }}
              >
                {JANELAS.map((janela) => (
                  <option key={janela.chave} value={String(janela.minutos)}>
                    {t(janela.chave)}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t("registro.filtroVeredicto")}
              <select
                value={recorte.veredicto}
                onChange={(event) =>
                  setRecorte({
                    ...recorte,
                    veredicto: event.target.value as VeredictoAcao,
                  })
                }
              >
                {VEREDICTOS.map((veredicto) => (
                  <option key={veredicto} value={veredicto}>
                    {veredicto === "todos"
                      ? t("registro.todos")
                      : t(VEREDICTO_KEY[veredicto])}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <div className="field-row">
            <label>
              {t("registro.filtroFerramenta")}
              <input
                value={recorte.ferramenta}
                onChange={(event) => setRecorte({ ...recorte, ferramenta: event.target.value })}
                autoComplete="off"
                spellCheck={false}
              />
            </label>
            <label>
              {t("registro.limite")}
              <input
                type="number"
                min={1}
                max={500}
                value={recorte.limite}
                onChange={(event) => {
                  const bruto = Number(event.target.value);
                  setRecorte({
                    ...recorte,
                    limite: Number.isFinite(bruto) ? Math.min(500, Math.max(1, bruto)) : 200,
                  });
                }}
              />
            </label>
          </div>
        </div>

        {lido && (
          <>
            <p className="sheet-sep">
              {itens.length === 0
                ? t("registro.vazia")
                : t("registro.deUmTotal", {
                    n: inteiro(itens.length, id),
                    total: inteiro(painel?.total ?? 0, id),
                  })}
            </p>
            {itens.length > 0 && (
              <ul className="server-rows">
                {itens.map((acao) => (
                  <li key={acao.seq} className="server-row registro-linha">
                    <span className="registro-seq">#{acao.seq}</span>
                    <span className="server-name" title={acao.alvo}>
                      {acaoTitulo(t, acao.ferramenta)}
                    </span>
                    <div className="server-marcas">
                      <span className="server-chip">{data(acao.ts, id)}</span>
                      <span className="server-chip">{acao.conector}</span>
                      <span className="server-chip" title={t(EFFECT_KEY[acao.efeito])}>
                        <Icon name={EFFECT_ICON[acao.efeito]} />
                        {t(EFFECT_KEY[acao.efeito])}
                      </span>
                      <span
                        className={`server-chip ${
                          acao.veredicto === "permitida" || acao.veredicto === "aprovada"
                            ? "ok"
                            : "aviso"
                        }`}
                      >
                        {t(VEREDICTO_KEY[acao.veredicto])}
                      </span>
                      <span className="server-chip" title={t(MODO_ACAO_KEY[acao.modo])}>
                        {t(MODO_ACAO_KEY[acao.modo])}
                      </span>
                      <span className="server-chip">{duracao(acao.duracaoMs, id)}</span>
                      {acao.turno !== null && (
                        <span className="server-chip">
                          {t("registro.turno", { n: acao.turno })}
                        </span>
                      )}
                      {acao.segredos.length > 0 && (
                        <span
                          className="server-chip aviso"
                          title={acao.segredos
                            .map((forma) => t(`registro.segredo.${forma}`))
                            .join(", ")}
                        >
                          <Icon name="lock" />
                          {t("registro.segredos", { n: acao.segredos.length })}
                        </span>
                      )}
                      <span className={`server-chip ${acao.ok ? "ok" : "aviso"}`}>
                        {acao.ok ? t("registro.resultadoOk") : t("registro.resultadoFalha")}
                      </span>
                    </div>
                    {acao.alvo !== "" && (
                      <p className="registro-alvo" title={acao.alvo}>
                        {acao.alvo}
                        {acao.bytes > 0 ? ` · ${bytesTxt(acao.bytes, id)}` : ""}
                      </p>
                    )}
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

        <div className="sheet-actions">
          <button type="button" className="ghost" onClick={() => void ler()}>
            <Icon name="refresh" />
            {t("registro.reler")}
          </button>
        </div>
      </div>
    </div>
  );
}
