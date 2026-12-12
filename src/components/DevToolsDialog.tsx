import { useCallback, useState } from "react";
import {
  formatarJSON, base64Encode,
  gerarUUIDs, gerarHash, decodificarJWT,
  urlEncode, testarRegex, gerarLorem, converterCase,
  timestampParaData, dataParaTimestamp, hexParaRgb, rgbParaHex,
  rgbParaHsl, contarTexto, type HashAlgo, type CaseType,
} from "../lib/devtools";
import { Icon } from "./Icon";

interface Props { onClose: () => void }

type Ferramenta = "json" | "base64" | "uuid" | "hash" | "jwt" | "url" | "regex" | "lorem" | "case" | "timestamp" | "color" | "contador";

const FERRAMENTAS: { id: Ferramenta; nome: string; icon: string }[] = [
  { id: "json", nome: "JSON", icon: "codigo" },
  { id: "base64", nome: "Base64", icon: "cadeado" },
  { id: "uuid", nome: "UUID", icon: "identidade" },
  { id: "hash", nome: "Hash", icon: "hash" },
  { id: "jwt", nome: "JWT", icon: "token" },
  { id: "url", nome: "URL", icon: "link" },
  { id: "regex", nome: "Regex", icon: "busca" },
  { id: "lorem", nome: "Lorem", icon: "documento" },
  { id: "case", nome: "Case", icon: "texto" },
  { id: "timestamp", nome: "Timestamp", icon: "relogio" },
  { id: "color", nome: "Cor", icon: "cor" },
  { id: "contador", nome: "Contador", icon: "contagem" },
];

export function DevToolsDialog({ onClose }: Props) {
  const [ferramenta, setFerramenta] = useState<Ferramenta>("json");
  const [input, setInput] = useState("");
  const [output, setOutput] = useState("");
  const [erro, setErro] = useState<string | null>(null);

  const copiar = useCallback(() => {
    if (output) navigator.clipboard.writeText(output);
  }, [output]);

  const executar = useCallback(() => {
    setErro(null);
    setOutput("");
    switch (ferramenta) {
      case "json": {
        const r = formatarJSON(input);
        if (r.ok) setOutput(r.resultado); else setErro(r.erro);
        break;
      }
      case "base64": {
        setOutput(base64Encode(input));
        break;
      }
      case "uuid": {
        const qtd = parseInt(input) || 1;
        setOutput(gerarUUIDs(qtd).join("\n"));
        break;
      }
      case "hash": {
        const algo = "SHA-256" as HashAlgo;
        void gerarHash(input, algo).then((h) => setOutput(h));
        break;
      }
      case "jwt": {
        const r = decodificarJWT(input);
        if (r.ok) setOutput(JSON.stringify(r.resultado, null, 2));
        else setErro(r.erro);
        break;
      }
      case "url": {
        setOutput(urlEncode(input));
        break;
      }
      case "lorem": {
        const par = parseInt(input) || 3;
        setOutput(gerarLorem(par));
        break;
      }
      case "contador": {
        const stats = contarTexto(input);
        setOutput(
          `Caracteres: ${stats.caracteres}\nSem espaços: ${stats.caracteresSemEspaco}\nPalavras: ${stats.palavras}\nLinhas: ${stats.linhas}\nLeitura: ~${stats.tempoLeituraMin} min`,
        );
        break;
      }
    }
  }, [ferramenta, input]);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card devtools-dialog" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2><Icon name="ferramenta" />DevTools</h2>
          <button type="button" className="icon-only" onClick={onClose}><Icon name="cross" /></button>
        </div>

        <div className="devtools-layout">
          <div className="devtools-sidebar">
            {FERRAMENTAS.map((f) => (
              <button
                key={f.id}
                className={`devtools-tool${ferramenta === f.id ? " active" : ""}`}
                onClick={() => { setFerramenta(f.id); setInput(""); setOutput(""); setErro(null); }}
              >
                <Icon name={f.icon} />
                {f.nome}
              </button>
            ))}
          </div>

          <div className="devtools-main">
            <div className="devtools-io">
              <div className="devtools-input-area">
                <label>Entrada</label>
                {ferramenta === "hash" && (
                  <div className="devtools-hash-options">
                    <span>SHA-256 (padrão)</span>
                  </div>
                )}
                {ferramenta === "case" ? (
                  <div className="devtools-case-area">
                    <textarea
                      value={input}
                      onChange={(e) => setInput(e.target.value)}
                      placeholder="Texto para converter..."
                      rows={4}
                    />
                    <div className="devtools-case-buttons">
                      {(["camel", "pascal", "snake", "kebab", "title", "upper", "lower", "constant"] as CaseType[]).map((c) => (
                        <button key={c} className="devtools-case-btn" onClick={() => setOutput(converterCase(input, c))}>
                          {c}
                        </button>
                      ))}
                    </div>
                  </div>
                ) : ferramenta === "timestamp" ? (
                  <div className="devtools-ts-area">
                    <input value={input} onChange={(e) => setInput(e.target.value)} placeholder="Timestamp ou data..." />
                    <div className="devtools-ts-buttons">
                      <button onClick={() => setOutput(input ? (dataParaTimestamp(input)?.toString() ?? "Data inválida") : String(Math.floor(Date.now() / 1000)))}>
                        Para timestamp
                      </button>
                      <button onClick={() => setOutput(input ? timestampParaData(parseInt(input)) : timestampParaData(Math.floor(Date.now() / 1000)))}>
                        Para data
                      </button>
                    </div>
                  </div>
                ) : ferramenta === "color" ? (
                  <div className="devtools-color-area">
                    <input value={input} onChange={(e) => setInput(e.target.value)} placeholder="#5eead4 ou 94,234,212" />
                    {(() => {
                      const rgb = hexParaRgb(input);
                      if (rgb) {
                        const hsl = rgbParaHsl(rgb.r, rgb.g, rgb.b);
                        return (
                          <div className="devtools-color-result">
                            <div className="devtools-color-preview" style={{ background: input }} />
                            <div>
                              <div>HEX: {rgbParaHex(rgb.r, rgb.g, rgb.b)}</div>
                              <div>RGB: {rgb.r}, {rgb.g}, {rgb.b}</div>
                              <div>HSL: {hsl.h}°, {hsl.s}%, {hsl.l}%</div>
                            </div>
                          </div>
                        );
                      }
                      return <span className="devtools-hint">Digite uma cor hex (#5eead4)</span>;
                    })()}
                  </div>
                ) : ferramenta === "regex" ? (
                  <div className="devtools-regex-area">
                    <input value={input} onChange={(e) => setInput(e.target.value)} placeholder="Texto para testar..." />
                    <input placeholder="/pattern/flags" id="regex-pattern" />
                    <button onClick={() => {
                      const pat = (document.getElementById("regex-pattern") as HTMLInputElement)?.value ?? "";
                      const match = /^\/(.+)\/([gimsuy]*)$/.exec(pat);
                      if (match) {
                        const r = testarRegex(match[1], match[2], input);
                        if (r.ok) setOutput(`${r.resultado.total} match(es)\n\n${r.resultado.matches.map((m, i) => `[${i}] "${m.value}" @ ${m.index}`).join("\n")}`);
                        else setErro(r.erro);
                      }
                    }}>Testar</button>
                  </div>
                ) : (
                  <textarea
                    value={input}
                    onChange={(e) => setInput(e.target.value)}
                    placeholder={
                      ferramenta === "json" ? '{"chave": "valor"}' :
                      ferramenta === "jwt" ? "eyJhbG..." :
                      ferramenta === "uuid" ? "Quantidade (ex: 5)" :
                      ferramenta === "lorem" ? "Parágrafos (ex: 3)" :
                      "Cole ou digite o texto..."
                    }
                    rows={8}
                  />
                )}
              </div>

              {ferramenta !== "case" && ferramenta !== "timestamp" && ferramenta !== "color" && ferramenta !== "regex" && (
                <button className="devtools-run" onClick={executar}>
                  <Icon name="spark" /> Executar
                </button>
              )}

              <div className="devtools-output-area">
                <div className="devtools-output-header">
                  <label>Saída</label>
                  {output && (
                    <button className="devtools-copy" onClick={copiar} title="Copiar">
                      <Icon name="copiar" />
                    </button>
                  )}
                </div>
                {erro ? (
                  <div className="devtools-error"><Icon name="warning" />{erro}</div>
                ) : (
                  <pre className="devtools-output">{output || "—"}</pre>
                )}
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
