import { useState } from "react";
import { api, message } from "../lib/api";
import { useT } from "../lib/i18n";
import type { FormatoFonte, PainelFontes, ProvedorView } from "../lib/types";

/** Um ponto de partida para os serviços mais comuns. Tudo continua editável:
 * o nome do modelo muda com o tempo, e quem sabe qual usar é a pessoa. */
interface Modelo {
  nome: string;
  base: string;
  modelo: string;
  contexto: number;
  formato: FormatoFonte;
}

const MODELOS: Modelo[] = [
  {
    nome: "Claude",
    base: "https://api.anthropic.com",
    modelo: "claude-opus-5-5",
    contexto: 1_000_000,
    formato: "anthropic",
  },
  {
    nome: "OpenAI",
    base: "https://api.openai.com/v1",
    modelo: "gpt-5",
    contexto: 400_000,
    formato: "chat",
  },
  {
    nome: "Gemini",
    base: "https://generativelanguage.googleapis.com/v1beta/openai",
    modelo: "gemini-2.5-flash",
    contexto: 1_048_576,
    formato: "chat",
  },
  {
    nome: "Groq",
    base: "https://api.groq.com/openai/v1",
    modelo: "llama-3.3-70b-versatile",
    contexto: 131_072,
    formato: "chat",
  },
  {
    nome: "OpenRouter",
    base: "https://openrouter.ai/api/v1",
    modelo: "openrouter/auto",
    contexto: 128_000,
    formato: "chat",
  },
  {
    nome: "DeepSeek",
    base: "https://api.deepseek.com/v1",
    modelo: "deepseek-chat",
    contexto: 65_536,
    formato: "chat",
  },
  {
    nome: "LM Studio",
    base: "http://127.0.0.1:1234/v1",
    modelo: "",
    contexto: 8_192,
    formato: "chat",
  },
  {
    nome: "Ollama",
    base: "http://127.0.0.1:11434/v1",
    modelo: "",
    contexto: 8_192,
    formato: "chat",
  },
];

interface Props {
  /** O cadastro sendo editado; `null` cria um novo. */
  editando: ProvedorView | null;
  onPronto: (painel: PainelFontes) => void;
  onCancelar: () => void;
}

/** O formulário de um serviço com chave de API. A chave sai daqui direto para o
 * cofre do Windows (DPAPI) e nunca volta para a tela. */
export function CadastroDeFonte({ editando, onPronto, onCancelar }: Props) {
  const t = useT();
  const [nome, setNome] = useState(editando?.nome ?? "");
  const [base, setBase] = useState(editando?.base ?? "");
  const [modelo, setModelo] = useState(editando?.modelo ?? "");
  const [contexto, setContexto] = useState(String(editando?.contexto ?? 128_000));
  const [formato, setFormato] = useState<FormatoFonte>(editando?.formato ?? "auto");
  const [chave, setChave] = useState("");
  const [erro, setErro] = useState<string | null>(null);
  const [salvando, setSalvando] = useState(false);

  const aplicarModelo = (indice: string) => {
    const escolhido = MODELOS[Number(indice)];
    if (!escolhido) return;
    setNome(escolhido.nome);
    setBase(escolhido.base);
    setModelo(escolhido.modelo);
    setContexto(String(escolhido.contexto));
    setFormato(escolhido.formato);
  };

  const salvar = async (escolher: boolean) => {
    if (salvando) return;
    setSalvando(true);
    setErro(null);
    try {
      const painel = await api.fonteSalvar({
        id: editando?.id ?? "",
        nome,
        base,
        modelo,
        contexto: Number(contexto) || 0,
        formato,
        chave: chave.trim() ? chave : null,
        escolher,
      });
      setChave("");
      onPronto(painel);
    } catch (causa) {
      setErro(message(causa));
    } finally {
      setSalvando(false);
    }
  };

  return (
    <form
      className="fonte-form"
      onSubmit={(evento) => {
        evento.preventDefault();
        void salvar(true);
      }}
    >
      {!editando && (
        <label>
          <span>{t("fontes.modelo")}</span>
          <select defaultValue="" onChange={(e) => aplicarModelo(e.target.value)}>
            <option value="" disabled>
              —
            </option>
            {MODELOS.map((m, i) => (
              <option key={m.nome} value={i}>
                {m.nome}
              </option>
            ))}
          </select>
        </label>
      )}
      <label>
        <span>{t("fontes.nome")}</span>
        <input value={nome} onChange={(e) => setNome(e.target.value)} spellCheck={false} />
      </label>
      <label>
        <span>{t("fontes.base")}</span>
        <input
          value={base}
          onChange={(e) => setBase(e.target.value)}
          placeholder="https://api.exemplo.com/v1"
          spellCheck={false}
        />
      </label>
      <label>
        <span>{t("fontes.idModelo")}</span>
        <input value={modelo} onChange={(e) => setModelo(e.target.value)} spellCheck={false} />
      </label>
      <div className="fonte-form-linha">
        <label>
          <span>{t("fontes.contexto")}</span>
          <input
            type="number"
            min={2048}
            value={contexto}
            onChange={(e) => setContexto(e.target.value)}
          />
        </label>
        <label>
          <span>{t("fontes.formato")}</span>
          <select value={formato} onChange={(e) => setFormato(e.target.value as FormatoFonte)}>
            <option value="auto">{t("fontes.formatoAuto")}</option>
            <option value="chat">{t("fontes.formatoChat")}</option>
            <option value="anthropic">{t("fontes.formatoAnthropic")}</option>
            <option value="completions">{t("fontes.formatoCompletions")}</option>
          </select>
        </label>
      </div>
      <label>
        <span>{t("fontes.chave")}</span>
        <input
          type="password"
          value={chave}
          onChange={(e) => setChave(e.target.value)}
          placeholder={t(editando?.temChave ? "fontes.chaveGuardada" : "fontes.chaveOpcional")}
          autoComplete="off"
          spellCheck={false}
        />
      </label>
      <p className="fonte-form-aviso">{t("fontes.aviso")}</p>
      {erro && <p className="fonte-form-erro">{erro}</p>}
      <div className="server-acoes">
        <button type="button" className="ghost small" onClick={onCancelar} disabled={salvando}>
          {t("fontes.cancelar")}
        </button>
        <button
          type="button"
          className="ghost small"
          onClick={() => void salvar(false)}
          disabled={salvando}
        >
          {t("fontes.salvar")}
        </button>
        <button type="submit" className="primary small" disabled={salvando}>
          {t("fontes.salvarEUsar")}
        </button>
      </div>
    </form>
  );
}
