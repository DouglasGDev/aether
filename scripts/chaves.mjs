// A guarda das chaves que o front pede. Roda antes do `tsc` no `npm run build`.
//
// Por quê existe: `traduzir` (`src/lib/idiomas.ts:150`) devolve a própria chave
// quando ela não está no catálogo — «um defeito visível, nunca um texto inventado».
// Visível é diferente de vigiado: ninguém via, e a tela mostrava `ide.codigo.` no
// lugar de um rótulo. O núcleo já tem censo do lado Rust (`src-tauri/src/idiomas.rs`,
// paridade entre idiomas e irmãs `.um`); o lado do front não tinha nada, e é daqui
// que saem as chamadas.
//
// O que ela confere, nas duas direções que custam pouco:
//
//   1. toda chave ESCRITA À MÃO pedida por `t()`/`traduzir()` existe em TODOS os
//      idiomas — não só no que está na tela agora, porque um idioma novo entra só
//      acrescentando um JSON e ninguém é obrigado a lembrar dessas;
//   2. toda FAMÍLIA montada em runtime (`t(\`modelos.${fase}\`)`) tem ao menos uma
//      chave em cada idioma, e as chaves da família são as mesmas de um lado e de
//      outro.
//
// O que ela NÃO confere, dito para não virar confiança emprestada: o espaço de
// valores de uma família. `t(\`modelos.${job.fase}\`)` só falha se algum `fase` não
// tiver chave — e quem sabe os `fase` possíveis é o tipo, não o catálogo. Conferir
// isso exigiria declarar a tabela de valores por família; a família vazia e a
// família que diverge de idioma ficam cobertas, o valor específico não.
//
// As línguas saem dos próprios arquivos: acrescentar um `locales/x.json` coloca o
// novo idioma na checagem sem que este script mude, igual ao glob não-eager de
// `src/lib/idiomas.ts:12`.

import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const RAIZ = process.cwd();
const PASTA_IDIOMAS = join(RAIZ, "locales");
const PASTA_FRENTE = join(RAIZ, "src");

/// Os mesmos dois chamados que a tela usa: `t()` vem de `useT()`
/// (`src/lib/i18n.tsx:78`) e `traduzir()` é chamado direto em `src/lib/display.ts`.
const CHAMADO = String.raw`\b(?:t|traduzir)\(\s*`;

/// Chave escrita à mão: aspas simples, duplas ou crase SEM `$` dentro. O `[,)]`
/// no fim é o que separa «é o primeiro argumento de um chamado» de «apareceu em
/// outro lugar da linha».
const ESTATICA = new RegExp(String.raw`${CHAMADO}(["'\`])([^"'\`$]+)\1\s*[,)]`, "g");

/// Família montada em runtime: a parte fixa antes do primeiro `${`.
const RUNTIME = new RegExp(String.raw`${CHAMADO}(["'\`])([^"'\`$]*)\$\{`, "g");

function arquivosDe(dir, acc = []) {
  for (const entrada of readdirSync(dir)) {
    const caminho = join(dir, entrada);
    if (statSync(caminho).isDirectory()) arquivosDe(caminho, acc);
    else if (/\.(ts|tsx)$/.test(caminho)) acc.push(caminho);
  }
  return acc;
}

/// O achatamento é o de `src/lib/idiomas.ts:42`, copiado e não importado: este
/// script roda fora do vite, onde `import.meta.glob` não existe.
function achatar(valor, prefixo, saida) {
  for (const [chave, filho] of Object.entries(valor)) {
    const caminho = prefixo === "" ? chave : `${prefixo}.${chave}`;
    if (typeof filho === "string") saida[caminho] = filho;
    else if (filho !== null && typeof filho === "object")
      achatar(filho, caminho, saida);
  }
  return saida;
}

const idiomas = new Map();
for (const arquivo of readdirSync(PASTA_IDIOMAS)) {
  if (!arquivo.endsWith(".json")) continue;
  const id = arquivo.slice(0, -".json".length);
  idiomas.set(id, achatar(JSON.parse(readFileSync(join(PASTA_IDIOMAS, arquivo), "utf8")), "", {}));
}
if (idiomas.size === 0) {
  console.error("nenhum catálogo em locales/: a guarda não tem com o que comparar");
  process.exit(1);
}

const estaticas = new Map();
const familias = new Map();
let arquivos = 0;
for (const caminho of arquivosDe(PASTA_FRENTE)) {
  arquivos++;
  const rel = caminho.slice(RAIZ.length + 1);
  const texto = readFileSync(caminho, "utf8");
  texto.split("\n").forEach((linha, i) => {
    for (const m of linha.matchAll(ESTATICA)) {
      const chave = m[2];
      if (!estaticas.has(chave)) estaticas.set(chave, []);
      estaticas.get(chave).push(`${rel}:${i + 1}`);
    }
    for (const m of linha.matchAll(RUNTIME)) {
      const prefixo = m[2];
      if (!familias.has(prefixo)) familias.set(prefixo, []);
      familias.get(prefixo).push(`${rel}:${i + 1}`);
    }
  });
}

const falhas = [];

for (const [chave, onde] of [...estaticas].sort()) {
  const sem = [...idiomas.keys()].filter((id) => !(chave in idiomas.get(id)));
  if (sem.length > 0)
    falhas.push(`chave ${chave} não existe em ${sem.join(", ")} — pedida em ${onde.join(", ")}`);
}

const conjuntos = new Map();
for (const [prefixo, onde] of [...familias].sort()) {
  const porIdioma = new Map();
  for (const [id, catalogo] of idiomas) {
    const chaves = Object.keys(catalogo).filter((k) => k.startsWith(prefixo)).sort();
    porIdioma.set(id, chaves);
    if (chaves.length === 0)
      falhas.push(
        `família ${prefixo || "(vazia)"} não tem nenhuma chave em ${id} — pedida em ${onde.join(", ")}`,
      );
  }
  const primeiro = [...porIdioma.entries()][0];
  for (const [id, chaves] of porIdioma) {
    if (id === primeiro[0]) continue;
    const soDeUmLado = chaves.filter((k) => !primeiro[1].includes(k));
    const soDoOutro = primeiro[1].filter((k) => !chaves.includes(k));
    if (soDeUmLado.length > 0 || soDoOutro.length > 0)
      falhas.push(
        `família ${prefixo || "(vazia)"} diverge entre ${primeiro[0]} e ${id}: ` +
          `só em ${primeiro[0]} ${soDoOutro.join(", ") || "—"}; só em ${id} ${soDeUmLado.join(", ") || "—"}`,
      );
  }
  conjuntos.set(prefixo, primeiro[1].length);
}

if (falhas.length > 0) {
  console.error(`a guarda das chaves do front achou ${falhas.length} problema(s):`);
  for (const f of falhas) console.error(`  - ${f}`);
  console.error("");
  console.error("toda chave que o front pede tem de existir em todo idioma de locales/.");
  process.exit(1);
}

console.log(
  `chaves do front: ${estaticas.size} escritas à mão em ${arquivos} arquivos, ` +
    `${familias.size} famílias montadas em runtime, conferidas em ${idiomas.size} idiomas ` +
    `(${[...idiomas.keys()].join(", ")}) — tudo presente, nenhuma família divergente`,
);