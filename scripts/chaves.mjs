// A guarda das chaves, nas duas direções: o que o front pede e o que o catálogo tem.
// Roda antes do `tsc` no `npm run build`.
//
// Por quê existe: `traduzir` (`src/lib/idiomas.ts:150`) devolve a própria chave
// quando ela não está no catálogo — «um defeito visível, nunca um texto inventado».
// Visível é diferente de vigiado: ninguém via, e a tela mostrava `ide.codigo.` no
// lugar de um rótulo. O núcleo já tem censo do lado Rust (`src-tauri/src/idiomas.rs`,
// paridade entre idiomas e irmãs `.um`); o lado do front não tinha nada, e é daqui
// que saem as chamadas.
//
// O que ela confere — três conferências, nas duas direções que custam pouco:
//
//   1. toda chave ESCRITA À MÃO pedida por `t()`/`traduzir()` existe em TODOS os
//      idiomas — não só no que está na tela agora, porque um idioma novo entra só
//      acrescentando um JSON e ninguém é obrigado a lembrar dessas;
//   2. toda FAMÍLIA montada em runtime (`t(\`modelos.${fase}\`)`) tem ao menos uma
//      chave em cada idioma, e as chaves da família são as mesmas de um lado e de
//      outro;
//   3. toda chave do catálogo é PEDIDA por alguém — varrida nos três lados (`src/`,
//      `src-tauri/src/`, `scripts/`), por literal ou por família montada em runtime.
//      É a direção contrária, e ela é cara de um jeito próprio: o catálogo é o
//      vocabulário do aplicativo, e uma palavra que ninguém diz é byte pago em todo
//      `locales/` e leitura que mente sobre o que a tela mostra.
//
// O que ela NÃO confere, dito para não virar confiança emprestada: o espaço de
// valores de uma família. `t(\`modelos.${job.fase}\`)` só falha se algum `fase` não
// tiver chave — e quem sabe os `fase` possíveis é o tipo, não o catálogo. Conferir
// isso exigiria declarar a tabela de valores por família; a família vazia e a
// família que diverge de idioma ficam cobertas, o valor específico não. Do lado da
// chave muda, o que fica por conta da lista MUDAS_ABAIXO é o pedido que não deixa
// rastro de texto — chave vinda de dado de fora, por exemplo.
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

/// Terceira conferência: chave do catálogo que nenhum fonte pede. Os três lados, porque
/// a palavra pode sair do núcleo (`tr(&format!("argumentos.{chave}"))`) tanto quanto da
/// tela, e a paridade entre idiomas não vê a chave que falta nos dois.
const LADOS = [PASTA_FRENTE, join(RAIZ, "src-tauri", "src"), join(RAIZ, "scripts")];

function arquivosDeLado(dir, acc = []) {
  for (const entrada of readdirSync(dir)) {
    const caminho = join(dir, entrada);
    if (statSync(caminho).isDirectory()) arquivosDeLado(caminho, acc);
    else if (/\.(ts|tsx|js|mjs|rs)$/.test(caminho)) acc.push(caminho);
  }
  return acc;
}

/// Literal de chave em qualquer lugar do fonte: é assim que entram as tabelas
/// (`{ nome: "geral.fechar" }`), cujo valor nunca aparece dentro de um `t(`.
const LITERAL = /["'`]([A-Za-z0-9_]+(?:\.[A-Za-z0-9_-]+)+)["'`]/g;
/// Cabeça de template: o trecho colado numa aspa antes do primeiro `${`. Varredura de
/// literal inteiro não serve — template aninhado (`${t(`registro.motivo.${x}`)}`) engole a
/// crase de dentro e a família que some ficava invisível.
const CAB_JS = /["'`]([A-Za-z0-9_.-]{3,})\$\{/g;
/// Cauda: o que vem logo depois do último `${…}` do chamado — `.um` da regra de plural,
/// `Descricao` da tabela de argumentos.
const CAUDA_JS = /\$\{[^}]*\}([^`"'$\n,)\s;]{3,})/g;
const FORMATO = /format!\(\s*"([^"]*\{[^}]*\}[^"]*)"/g;
const JUNTA = /"([A-Za-z0-9_.-]*\.)"\s*\+/g;

/// Chave que a varredura de texto não alcança, cada uma com o motivo de estar aqui.
/// Acrescentar é confessar que o pedido não deixa rastro — a revisão tem de ler o motivo.
const MUDAS_ABAIXO = [];

function divide(tem, rx) {
  const partes = tem.split(rx);
  return [partes[0], partes.length > 1 ? partes[partes.length - 1] : ""];
}

const aceitaCab = (c) => c.includes(".") && c.length >= 3;
const aceitaCauda = (t) => /^\.[A-Za-z0-9_]+$/.test(t) || /^[A-Z][A-Za-z0-9_]{4,}$/.test(t);

const pedidas = new Set();
const cabecas = new Set();
const caudas = new Set();
let lidos = 0;
for (const lado of LADOS) {
  for (const caminho of arquivosDeLado(lado)) {
    lidos++;
    const texto = readFileSync(caminho, "utf8");
    for (const m of texto.matchAll(LITERAL)) pedidas.add(m[1]);
    for (const m of texto.matchAll(CAB_JS)) if (aceitaCab(m[1])) cabecas.add(m[1]);
    for (const m of texto.matchAll(CAUDA_JS)) if (aceitaCauda(m[1])) caudas.add(m[1]);
    for (const m of texto.matchAll(FORMATO)) {
      const [cab, cau] = divide(m[1], /\{[^}]*\}/);
      if (aceitaCab(cab)) cabecas.add(cab);
      if (aceitaCauda(cau)) caudas.add(cau);
    }
    for (const m of texto.matchAll(JUNTA)) cabecas.add(m[1]);
  }
}

const viva = (chave) =>
  pedidas.has(chave) ||
  [...cabecas].some((c) => chave.startsWith(c)) ||
  [...caudas].some((t) => chave.endsWith(t));

const mudas = [];
for (const [id, catalogo] of idiomas) {
  for (const chave of Object.keys(catalogo).sort()) {
    if (!viva(chave) && !MUDAS_ABAIXO.includes(chave)) mudas.push(`${id}:${chave}`);
  }
}

/// Os três pisos abaixo são medidas de hoje com folga, não palpites: um leitor que
/// parou de ver os arquivos tem de sair vermelho sozinho. Medido na roda de 2026-12-19:
/// 182 arquivos, 2 129 literais, 51 cabeças, 17 caudas.
///
/// Mutação provada (bateria K, `python scratch/mut-mudas.py` + dois casos corridos à mão):
/// K1 chave morta nos dois idiomas → vermelho nomeando «nenhum fonte pede (2)»; K2 a mesma
/// chave só em `pt-BR` → «(1)»; K3 o leitor de literal trocado por um padrão que não casa
/// → vermelho no piso de literais E em 1 748 chaves mudas; K4 o leitor de cabeça trocado
/// → 108 mudas; K5 a família de `AcoesDialog.tsx` renomeada → vermelho pela guarda de
/// família. O caso que **não** derruba nada, e é preciso dizer: trocar a cabeça
/// `registro.motivo.` por `registro.` deixa o gate verde, porque cabeça larga cobre de
/// propósito. O que a conferência garante é que nenhuma chave fique fora de todo padrão,
/// não que cada padrão seja estreito.
if (lidos < 150)
  falhas.push(`a varredura leu só ${lidos} arquivos dos três lados: o leitor de fonte quebrou`);
if (pedidas.size < 1200)
  falhas.push(`a varredura achou só ${pedidas.size} literais de chave: o leitor de aspas quebrou`);
if (cabecas.size < 15 || caudas.size < 3)
  falhas.push(
    `só ${cabecas.size} cabeças e ${caudas.size} caudas de família: o leitor de template quebrou`,
  );
if (mudas.length > 0)
  falhas.push(
    `chave do catálogo que nenhum fonte pede (${mudas.length}):\n      ` +
      mudas.slice(0, 40).join("\n      ") +
      (mudas.length > 40 ? `\n      … +${mudas.length - 40}` : ""),
  );

if (falhas.length > 0) {
  console.error(`a guarda das chaves do front achou ${falhas.length} problema(s):`);
  for (const f of falhas) console.error(`  - ${f}`);
  console.error("");
  console.error("toda chave que o front pede tem de existir em todo idioma de locales/, e toda");
  console.error("chave de locales/ tem de ser pedida por algum fonte — ou nomeada em MUDAS_ABAIXO.");
  process.exit(1);
}

console.log(
  `chaves do front: ${estaticas.size} escritas à mão em ${arquivos} arquivos, ` +
    `${familias.size} famílias montadas em runtime, conferidas em ${idiomas.size} idiomas ` +
    `(${[...idiomas.keys()].join(", ")}) — tudo presente, nenhuma família divergente`,
);
console.log(
  `chaves do catálogo: ${lidos} arquivos varridos nos três lados, ${pedidas.size} literais e ` +
    `${cabecas.size} cabeças + ${caudas.size} caudas de família montada em runtime — ` +
    `nenhuma chave muda em ${[...idiomas.values()].reduce((n, c) => n + Object.keys(c).length, 0)} chaves`,
);