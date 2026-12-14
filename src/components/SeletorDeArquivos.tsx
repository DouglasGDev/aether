import { useEffect, useRef, useState } from "react";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import { useFecharComEscape } from "../lib/teclado";
import type { NomeAchado } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  onAbrir: (caminho: string) => void;
  onClose: () => void;
}

/// Ctrl+P: o caminho mais curto entre a mão no teclado e o arquivo no editor.
/// A pontuação vem do Rust, que é quem já sabe o caminho relativo de cada nó.
export function SeletorDeArquivos({ onAbrir, onClose }: Props) {
  useFecharComEscape(onClose);
  const t = useT();
  const [termo, setTermo] = useState("");
  const [achados, setAchados] = useState<NomeAchado[]>([]);
  const [marca, setMarca] = useState(0);
  const [erro, setErro] = useState<string | null>(null);
  const [lendo, setLendo] = useState(false);
  const geracao = useRef(0);

  useEffect(() => {
    let vivo = true;
    const minha = ++geracao.current;
    if (!termo.trim()) {
      setAchados([]);
      return;
    }
    const relogio = setTimeout(() => {
      setLendo(true);
      api
        .arquivosPorNome(termo)
        .then((dito) => {
          if (!vivo || minha !== geracao.current) return;
          setAchados(dito.achados);
          setMarca(0);
          setErro(null);
        })
        .catch((cause) => {
          if (vivo && minha === geracao.current) setErro(message(cause));
        })
        .finally(() => {
          if (vivo && minha === geracao.current) setLendo(false);
        });
    }, 120);
    return () => {
      vivo = false;
      clearTimeout(relogio);
    };
  }, [termo]);

  function escolher(no: NomeAchado | undefined) {
    if (!no) return;
    if (no.pasta) {
      setTermo("");
      return;
    }
    onAbrir(no.caminho);
    onClose();
  }

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-label={t("ide.abrirArquivo")}>
      <div className="modal-card ide-pallete">
        <input
          autoFocus
          className="ide-pallete-campo"
          value={termo}
          placeholder={t("ide.abrirArquivo")}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setTermo(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setMarca((m) => Math.min(m + 1, achados.length - 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setMarca((m) => Math.max(m - 1, 0));
            } else if (e.key === "Enter") {
              e.preventDefault();
              escolher(achados[marca]);
            }
          }}
        />
        {erro !== null && (
          <p className="sheet-error" role="alert">
            <Icon name="warning" />
            {erro}
          </p>
        )}
        <ul className="ide-pallete-lista">
          {achados.map((no, i) => (
            <li key={no.caminho}>
              <button
                type="button"
                className={i === marca ? "ide-pallete-item is-marca" : "ide-pallete-item"}
                onMouseEnter={() => setMarca(i)}
                onClick={() => escolher(no)}
              >
                <Icon name={no.pasta ? "folder" : "file"} />
                <span className="ide-pallete-nome">{no.nome}</span>
                <span className="ide-pallete-relativo">{no.relativo}</span>
              </button>
            </li>
          ))}
          {!lendo && termo.trim() && achados.length === 0 && (
            <li className="ide-tree-aviso">{t("ide.nada")}</li>
          )}
          {lendo && <li className="ide-tree-aviso">{t("ide.carregando")}</li>}
        </ul>
        <p className="sheet-note">
          <kbd>↑↓</kbd> {t("ide.navegar")} · <kbd>Enter</kbd> {t("ide.abrir")}
        </p>
      </div>
    </div>
  );
}
