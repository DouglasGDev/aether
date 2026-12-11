import { useEffect, useState } from "react";
import { useIdioma } from "../lib/i18n";
import { carregarIdiomas, resolver, type Idioma } from "../lib/idiomas";
import { useFecharComEscape } from "../lib/teclado";
import { Esqueleto } from "./Esqueleto";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
}

/// Uma linha por arquivo da pasta de idiomas. Acréscimo de idioma não pede
/// código: o catálogo é lido de `locales/`. As tabelas chegam só quando este
/// diálogo abre — o componente já é `lazy` em App, então nada do corpo das
/// línguas pesa no chunk de entrada. Enquanto baixa, o chrome (título, nota)
/// já está traduzido pelo idioma ativo: só as linhas demoram um instante.
export function IdiomaDialog({ onClose }: Props) {
  useFecharComEscape(onClose);
  const { id, definir, t, falha } = useIdioma();
  const doSistema = resolver(navigator.language);
  const [lista, setLista] = useState<Idioma[]>([]);

  useEffect(() => {
    let vivo = true;
    void carregarIdiomas().then((todos) => {
      if (vivo) setLista(todos);
    });
    return () => {
      vivo = false;
    };
  }, []);

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("idioma.titulo")}>
      <div className="modal-card">
        <header className="sheet-head">
          <span className="sheet-title">{t("idioma.titulo")}</span>
          <button
            type="button"
            className="sheet-close"
            onClick={onClose}
            aria-label={t("geral.fechar")}
          >
            <Icon name="cross" />
          </button>
        </header>

        <p className="sheet-note">{t("idioma.descricao")}</p>

        {lista.length === 0 && <Esqueleto linhas={2} />}

        <ul className="locale-rows">
          {lista.map((idioma) => (
            <li key={idioma.id}>
              <button
                type="button"
                className={idioma.id === id ? "locale-row on" : "locale-row"}
                onClick={async () => {
                  // Fecha só com o núcleo confirmado no mesmo idioma: fechar
                  // antes era mostrar a tela nova com o assistente ainda na
                  // língua antiga, sem nenhum aviso.
                  if ((await definir(idioma.id)) === null) onClose();
                }}
                aria-pressed={idioma.id === id}
              >
                <span className="locale-name">{idioma.nome}</span>
                {idioma.id === doSistema && (
                  <span className="locale-tag">{t("idioma.sistema")}</span>
                )}
                {idioma.id === id && (
                  <span className="locale-check">
                    <Icon name="check" />
                  </span>
                )}
              </button>
            </li>
          ))}
        </ul>

        {falha !== null && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            <span>{t("idioma.recusa", { motivo: falha })}</span>
          </p>
        )}
      </div>
    </div>
  );
}
