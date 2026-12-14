import { useCallback, useEffect, useMemo, useState } from "react";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type { EstadoGit, FilaGit, MudancaGit, PedidoDeAcaoGit } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  sinal: number;
  onPular: (caminho: string, linha: number, coluna: number) => void;
  /** A linha da lista abre a aba de diff, não um texto dentro do painel: as
   * duas colunas moram no centro, onde há largura para elas. */
  onDiff: (mudanca: MudancaGit) => void;
  onMudou: () => void;
}

/// O git da IDE fala com a CLI do sistema, então o `.gitconfig`, o
/// credential helper e os hooks do dono continuam valendo aqui. A tela não
/// escreve linha de comando: pede uma ação fechada e o Rust monta o argv.
export function PainelGit({ sinal, onPular, onDiff, onMudou }: Props) {
  const t = useT();
  const [estado, setEstado] = useState<EstadoGit | null>(null);
  const [filas, setFilas] = useState<FilaGit[]>([]);
  const [mostrarFilas, setMostrarFilas] = useState(false);
  const [mensagem, setMensagem] = useState("");
  const [ocupada, setOcupada] = useState(false);
  const [erro, setErro] = useState<string | null>(null);
  const [aviso, setAviso] = useState<string | null>(null);

  const ler = useCallback(async () => {
    try {
      const [novo, lista] = await Promise.all([api.gitEstado(), api.gitFilas()]);
      setEstado(novo);
      setFilas(lista);
      setErro(null);
    } catch (e) {
      setErro(message(e));
    }
  }, []);

  // O `sinal` é o que a IDE sobe quando o disco mexeu: gravar um arquivo é
  // uma mudança que a lista precisa mostrar sem a pessoa pedir.
  useEffect(() => {
    ler();
  }, [ler, sinal]);

  const [encenadas, mudadas, novas] = useMemo(() => {
    const lista = estado?.mudancas ?? [];
    return [
      lista.filter((m) => m.origem === "I"),
      lista.filter((m) => m.origem === "T"),
      lista.filter((m) => m.origem === "?"),
    ] as [MudancaGit[], MudancaGit[], MudancaGit[]];
  }, [estado]);

  async function agir(acao: PedidoDeAcaoGit, depois?: () => void) {
    setOcupada(true);
    setErro(null);
    setAviso(null);
    try {
      const saida = await api.gitAcao(acao);
      if (saida.trim()) setAviso(saida.trim().slice(0, 400));
      await ler();
      depois?.();
      onMudou();
    } catch (e) {
      setErro(message(e));
      await ler();
    } finally {
      setOcupada(false);
    }
  }

  function comitar() {
    if (!mensagem.trim()) {
      setErro(t("ide.mensagemVazia"));
      return;
    }
    agir({ tipo: "comitar", mensagem: mensagem.trim() }, () => setMensagem(""));
  }

  if (!estado) {
    return (
      <div className="ide-painel ide-git">
        {erro ? <p className="ide-erro">{erro}</p> : <p className="ide-vazio">{t("ide.carregando")}</p>}
      </div>
    );
  }

  if (!estado.repo) {
    return (
      <div className="ide-painel ide-git">
        <div className="ide-painel-topo">
          <span className="ide-titulo">{t("ide.git")}</span>
        </div>
        <p className="ide-vazio">{t("ide.naoERepo")}</p>
      </div>
    );
  }

  const linhas = (
    lista: MudancaGit[],
    acao: "encenar" | "desencenar" | "descartar" | null,
  ) =>
    lista.map((m) => (
      <div key={`${m.origem}:${m.caminho}`} className="ide-git-linha">
        <button
          type="button"
          className="ide-git-nome"
          onClick={() => onDiff(m)}
          title={m.caminho}
        >
          <span
            className={`ide-git-codigo c-${m.codigo.trim().charAt(0)}`}
            title={t(`ide.codigo.${m.codigo.trim().charAt(0)}`)}
          >
            {m.codigo}
          </span>
          <span className="ide-git-arquivo">{m.nome}</span>
          {m.antigo && <span className="ide-git-antigo">{m.antigo}</span>}
        </button>
        <span className="ide-flex" />
        {acao && (
          <button
            type="button"
            className="icon-only"
            title={t(`ide.acao.${acao}`)}
            disabled={ocupada}
            onClick={() => agir({ tipo: acao, caminhos: [m.caminho] })}
          >
            <Icon name={acao === "encenar" ? "plus" : acao === "desencenar" ? "cross" : "trash"} />
          </button>
        )}
        <button
          type="button"
          className="icon-only"
          title={t("ide.abrirArquivo")}
          onClick={() => onPular(m.caminho, 1, 1)}
        >
          <Icon name="pencil" />
        </button>
      </div>
    ));

  return (
    <div className="ide-painel ide-git">
      <div className="ide-painel-topo">
        <div className="ide-git-ramo">
          <button
            type="button"
            className="ide-chip"
            onClick={() => setMostrarFilas((v) => !v)}
            title={t("ide.trocarRamo")}
          >
            <Icon name="camadas" />
            {estado.ramo ?? t("ide.cabecaSolt")}
            {estado.cabeca && <span className="ide-git-cabeca">{estado.cabeca}</span>}
          </button>
          {mostrarFilas && (
            <div className="ide-git-filas">
              {filas.map((f) => (
                <button
                  key={f.nome}
                  type="button"
                  className={f.atual ? "ide-git-fila atual" : "ide-git-fila"}
                  disabled={ocupada}
                  onClick={() => {
                    setMostrarFilas(false);
                    agir({ tipo: "trocar", nome: f.nome });
                  }}
                >
                  {f.nome}
                  {f.remota && <span className="ide-git-antigo">{f.remota}</span>}
                </button>
              ))}
              {!filas.length && <p className="ide-vazio">{t("ide.nenhumaFila")}</p>}
            </div>
          )}
        </div>
        <span className="ide-nota">
          {estado.adiante > 0 && `+${estado.adiante}`}
          {estado.atras > 0 && ` −${estado.atras}`}
        </span>
        <span className="ide-flex" />
        <button
          type="button"
          className="icon-only"
          title={t("ide.trazer")}
          disabled={ocupada}
          onClick={() => agir({ tipo: "trazer" })}
        >
          <Icon name="download" />
        </button>
        <button
          type="button"
          className="icon-only"
          title={t("ide.puxar")}
          disabled={ocupada || !estado.montante}
          onClick={() => agir({ tipo: "puxar" })}
        >
          <Icon name="arrow" />
        </button>
        <button
          type="button"
          className="icon-only"
          title={t("ide.empurrar")}
          disabled={ocupada}
          onClick={() => agir({ tipo: "empurrar" })}
        >
          <Icon name="send" />
        </button>
        <button
          type="button"
          className="icon-only"
          title={t("ide.atualizar")}
          disabled={ocupada}
          onClick={ler}
        >
          <Icon name="refresh" />
        </button>
      </div>

      <div className="ide-git-mensagem">
        <textarea
          value={mensagem}
          rows={2}
          placeholder={t("ide.mensagemCommit")}
          onChange={(e) => setMensagem(e.target.value)}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") comitar();
          }}
        />
        <div className="ide-git-acoes">
          <button
            type="button"
            className="ide-botao"
            disabled={ocupada || !encenadas.length}
            title={t("ide.comitar")}
            onClick={comitar}
          >
            <Icon name="check" />
            {t("ide.comitar")}
          </button>
          {!!mudadas.length && (
            <button
              type="button"
              className="icon-only"
              title={t("ide.acao.encenar")}
              disabled={ocupada}
              onClick={() => agir({ tipo: "encenar", caminhos: mudadas.map((m) => m.caminho) })}
            >
              <Icon name="plus" />
            </button>
          )}
        </div>
      </div>

      {erro && <p className="ide-erro">{erro}</p>}
      {aviso && <p className="ide-nota">{aviso}</p>}

      <div className="ide-lista">
        {!!encenadas.length && (
          <section className="ide-grupo">
            <header className="ide-grupo-titulo">
              {t("ide.encenadas")}
              <span className="ide-contagem">{encenadas.length}</span>
              <span className="ide-flex" />
              <button
                type="button"
                className="icon-only"
                title={t("ide.acao.desencenar")}
                disabled={ocupada}
                onClick={() => agir({ tipo: "desencenar", caminhos: encenadas.map((m) => m.caminho) })}
              >
                <Icon name="cross" />
              </button>
            </header>
            {linhas(encenadas, "desencenar")}
          </section>
        )}

        {!!mudadas.length && (
          <section className="ide-grupo">
            <header className="ide-grupo-titulo">
              {t("ide.mudancas")}
              <span className="ide-contagem">{mudadas.length}</span>
            </header>
            {linhas(mudadas, "encenar")}
          </section>
        )}

        {!!novas.length && (
          <section className="ide-grupo">
            <header className="ide-grupo-titulo">
              {t("ide.naoRastreadas")}
              <span className="ide-contagem">{novas.length}</span>
            </header>
            {linhas(novas, "encenar")}
          </section>
        )}

        {estado.limpo && <p className="ide-vazio">{t("ide.arvoreLimpa")}</p>}
      </div>
    </div>
  );
}
