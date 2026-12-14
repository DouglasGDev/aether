import type { Extension } from "@codemirror/state";
import { HighlightStyle, LanguageDescription, LanguageSupport, StreamLanguage } from "@codemirror/language";
import type { StreamParser } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

/// O que os dois editores de código da IDE têm em comum: as cores, as frases do
/// chrome e a gramática por sufixo. Mora fora dos componentes porque a aba de
/// diff é um segundo editor, e realce diferente entre as colunas seria o mesmo
/// arquivo contado duas vezes com duas histórias.

/// As cores vêm do `styles.css`, não de um tema embutido: o editor é uma janela
/// do app e tem de trocar de cor junto com ela.
export const realce = HighlightStyle.define([
  { tag: t.keyword, class: "cm-kw" },
  { tag: [t.controlKeyword, t.operatorKeyword], class: "cm-kw2" },
  { tag: t.comment, class: "cm-com" },
  { tag: [t.string, t.special(t.string)], class: "cm-str" },
  { tag: t.number, class: "cm-num" },
  { tag: [t.bool, t.null, t.atom], class: "cm-num" },
  { tag: [t.function(t.variableName), t.function(t.propertyName)], class: "cm-fn" },
  { tag: [t.typeName, t.className, t.namespace], class: "cm-tipo" },
  { tag: [t.propertyName, t.attributeName], class: "cm-prop" },
  { tag: [t.operator, t.punctuation], class: "cm-op" },
  { tag: [t.definition(t.variableName), t.local(t.variableName)], class: "cm-var" },
  { tag: t.heading, class: "cm-tipo" },
  { tag: t.link, class: "cm-str" },
]);

/// Um `mode/*` do `legacy-modes` é um analisador de fluxo, não uma extensão do
/// CodeMirror: o `StreamLanguage.define` é o que o faz ser idioma, e o
/// invólucro `LanguageSupport` é o que a cerca de um markdown aceita. Fica
/// numa função para nenhuma linha da tabela abaixo ter de repetir os dois.
const fluxo = async (
  carregar: () => Promise<StreamParser<unknown>>,
): Promise<LanguageSupport> => new LanguageSupport(StreamLanguage.define(await carregar()));

/// A extensão que o Rust devolve em `TextoDoArquivo.linguagem` é o sufixo do
/// nome (`rs`, `tsx`), a mesma resposta que o cartão do agente dá. Aqui o sufixo
/// vira a gramática — carregada por `import()` para que nenhuma delas pese no
/// chunk de entrada.
///
/// A regra da tabela: um sufixo entra com a gramática do próprio idioma, ou não
/// entra. Antes deste lote havia duas linhas que mentiam — `sh` apontava para o
/// SQL, que lê `#` como começo de número e come o arquivo inteiro a partir da
/// primeira linha de comentário, e `toml` apontava para o YAML. Um arquivo sem
/// chave na tabela abre sem realce, que é a resposta honesta; onde a gramática é
/// de família vizinha — CSS em `.scss`, HTML em `.vue` — a linha diz o que está
/// aproximando.
export const GRAMATICAS: Record<string, () => Promise<Extension[]>> = {
  // — os que têm pacote próprio (`@codemirror/lang-*`) —
  rs: async () => [(await import("@codemirror/lang-rust")).rust()],
  ts: async () => [(await import("@codemirror/lang-javascript")).javascript({ typescript: true })],
  mts: async () => [(await import("@codemirror/lang-javascript")).javascript({ typescript: true })],
  tsx: async () => [
    (await import("@codemirror/lang-javascript")).javascript({ typescript: true, jsx: true }),
  ],
  js: async () => [(await import("@codemirror/lang-javascript")).javascript()],
  mjs: async () => [(await import("@codemirror/lang-javascript")).javascript()],
  cjs: async () => [(await import("@codemirror/lang-javascript")).javascript()],
  jsx: async () => [(await import("@codemirror/lang-javascript")).javascript({ jsx: true })],
  json: async () => [(await import("@codemirror/lang-json")).json()],
  // Não há chave de comentário no `json()` do `lang-json` 6.0.2: o `.jsonc` e o
  // `tsconfig.json` da casa são lidos pela gramática estrita, a linha de `//` sai
  // como nó de erro e o resto do arquivo continua com as cores dele. É o melhor
  // que o pacote faz, e é diferente de apontar o arquivo para outro idioma.
  jsonc: async () => [(await import("@codemirror/lang-json")).json()],
  html: async () => [(await import("@codemirror/lang-html")).html()],
  htm: async () => [(await import("@codemirror/lang-html")).html()],
  // Aproximação declarada: o template é HTML de verdade, o `<script>` dentro
  // dele é que sai sem o JS do Vue/Svelte — gramática própria desses dois não
  // existe em pacote `lang-*` algum.
  vue: async () => [(await import("@codemirror/lang-html")).html()],
  svelte: async () => [(await import("@codemirror/lang-html")).html()],
  php: async () => [(await import("@codemirror/lang-php")).php()],
  phtml: async () => [(await import("@codemirror/lang-php")).php()],
  go: async () => [(await import("@codemirror/lang-go")).go()],
  java: async () => [(await import("@codemirror/lang-java")).java()],
  c: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  h: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  cpp: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  cc: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  cxx: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  hpp: async () => [(await import("@codemirror/lang-cpp")).cpp()],
  xml: async () => [(await import("@codemirror/lang-xml")).xml()],
  svg: async () => [(await import("@codemirror/lang-xml")).xml()],
  xsl: async () => [(await import("@codemirror/lang-xml")).xml()],
  xsd: async () => [(await import("@codemirror/lang-xml")).xml()],
  plist: async () => [(await import("@codemirror/lang-xml")).xml()],
  py: async () => [(await import("@codemirror/lang-python")).python()],
  md: async () => [(await import("@codemirror/lang-markdown")).markdown({ codeLanguages: CERCA })],
  markdown: async () => [
    (await import("@codemirror/lang-markdown")).markdown({ codeLanguages: CERCA }),
  ],
  yaml: async () => [(await import("@codemirror/lang-yaml")).yaml()],
  yml: async () => [(await import("@codemirror/lang-yaml")).yaml()],
  sql: async () => [(await import("@codemirror/lang-sql")).sql()],
  // Os três sufixos de pacote Oracle: aqui o dialeto muda o conjunto de
  // palavras, e o standard não conhece `BEGIN`/`END`/`%ROWTYPE`.
  pls: async () => {
    const { sql, PLSQL } = await import("@codemirror/lang-sql");
    return [sql({ dialect: PLSQL })];
  },
  pks: async () => {
    const { sql, PLSQL } = await import("@codemirror/lang-sql");
    return [sql({ dialect: PLSQL })];
  },
  pkb: async () => {
    const { sql, PLSQL } = await import("@codemirror/lang-sql");
    return [sql({ dialect: PLSQL })];
  },
  // — os que vêm do `@codemirror/legacy-modes` —
  sh: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/shell")).shell)],
  bash: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/shell")).shell),
  ],
  zsh: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/shell")).shell),
  ],
  ksh: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/shell")).shell),
  ],
  toml: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/toml")).toml),
  ],
  // O modo `properties` é `chave = valor` com `#`/`;` e seção entre colchetes,
  // que é exatamente o que `.ini`, `.cfg`, `.conf` e `.env` são.
  ini: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/properties")).properties),
  ],
  cfg: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/properties")).properties),
  ],
  conf: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/properties")).properties),
  ],
  properties: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/properties")).properties),
  ],
  ps1: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/powershell")).powerShell),
  ],
  psm1: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/powershell")).powerShell),
  ],
  psd1: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/powershell")).powerShell),
  ],
  dockerfile: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/dockerfile")).dockerFile),
  ],
  cmake: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/cmake")).cmake),
  ],
  groovy: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/groovy")).groovy),
  ],
  gradle: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/groovy")).groovy),
  ],
  lua: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/lua")).lua)],
  rb: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/ruby")).ruby)],
  pl: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/perl")).perl)],
  pm: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/perl")).perl)],
  swift: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/swift")).swift),
  ],
  hs: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/haskell")).haskell),
  ],
  proto: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/protobuf")).protobuf),
  ],
  http: async () => [await fluxo(async () => (await import("@codemirror/legacy-modes/mode/http")).http)],
  // `clike` é o analisador compartilhado da família C: o mesmo arquivo serve
  // C#, Kotlin, Scala e Dart, cada um com a própria lista de palavras.
  cs: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).csharp),
  ],
  kt: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).kotlin),
  ],
  kts: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).kotlin),
  ],
  scala: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).scala),
  ],
  dart: async () => [
    await fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).dart),
  ],
  css: async () => [(await import("@codemirror/lang-css")).css()],
  // Aproximação declarada: o `.scss` é lido pela gramática de CSS, que entende
  // aninhamento, chaves e comentário — o que sai cru é a linha de variável
  // (`$cor: #fff;`) e o `@mixin`, porque o pré-processador não tem pacote próprio.
  scss: async () => [(await import("@codemirror/lang-css")).css()],
  less: async () => [(await import("@codemirror/lang-css")).css()],
};

/// Os nomes que não têm sufixo — o Rust devolve `""` para eles, e era assim que
/// o `Dockerfile` da raiz abria cinzento. A chave é o nome inteiro minúsculo, o
/// valor é a chave de `GRAMATICAS` que ele deve usar. Um `Makefile` fica de
/// fora: não há analisador dele em pacote nenhum, e o arquivo abre sem realce.
const POR_NOME: Record<string, string> = {
  dockerfile: "dockerfile",
  "cmakelists.txt": "cmake",
  gemfile: "rb",
  vagrantfile: "rb",
  rakefile: "rb",
  jenkinsfile: "groovy",
  ".editorconfig": "ini",
  ".gitconfig": "ini",
  ".env": "ini",
};

/// O carregador desta aba. O nome inteiro vem antes do sufixo de propósito: um
/// `tsconfig.json` tem sufixo `json`, mas é JSONC, e a exceção precisa ganhar do
/// geral. Devolve `undefined` sem cerimônia — sem gramática o texto abre com a
/// cor de corpo, e é melhor isso do que o realce de outro idioma.
export function gramaticaDe(
  linguagem: string,
  caminho: string,
): (() => Promise<Extension[]>) | undefined {
  const nome = caminho.split(/[\\/]/).pop()?.toLowerCase() ?? "";
  const sufixo = POR_NOME[nome] ?? (nome.startsWith(".env") ? "ini" : undefined);
  if (sufixo && GRAMATICAS[sufixo]) return GRAMATICAS[sufixo];
  return GRAMATICAS[linguagem];
}

/// Uma cerca ```rs dentro de um `.md` tem de sair com o mesmo realce do `.rs`
/// aberto na aba: o `lang-markdown` só faz isso com uma lista de descrições, e
/// cada `load` dela é o mesmo `import()` preguiçoso da tabela — um documento com
/// duas cercas de shell não baixa os parsers de Java e PHP junto. A linha é
/// `[nome, sufixos da cerca, carregador]`, e o carregador devolve o
/// `LanguageSupport` (a cerca quer a gramática sozinha) em vez da lista de
/// extensões que o editor monta.
type LinhaDeCerca = [string, readonly string[], () => Promise<LanguageSupport>];

const LINHAS_DE_CERCA: LinhaDeCerca[] = [
  ["Rust", ["rs"], async () => (await import("@codemirror/lang-rust")).rust()],
  [
    "TypeScript",
    ["ts", "tsx", "mts", "cts"],
    async () => (await import("@codemirror/lang-javascript")).javascript({ typescript: true, jsx: true }),
  ],
  [
    "JavaScript",
    ["js", "jsx", "mjs", "cjs"],
    async () => (await import("@codemirror/lang-javascript")).javascript(),
  ],
  ["JSON", ["json", "jsonc", "json5"], async () => (await import("@codemirror/lang-json")).json()],
  ["HTML", ["html", "htm", "vue", "svelte"], async () => (await import("@codemirror/lang-html")).html()],
  ["CSS", ["css", "scss", "less"], async () => (await import("@codemirror/lang-css")).css()],
  ["Python", ["py", "python"], async () => (await import("@codemirror/lang-python")).python()],
  ["PHP", ["php", "phtml"], async () => (await import("@codemirror/lang-php")).php()],
  ["Go", ["go", "golang"], async () => (await import("@codemirror/lang-go")).go()],
  ["Java", ["java"], async () => (await import("@codemirror/lang-java")).java()],
  [
    "C++",
    ["cpp", "c", "h", "cc", "cxx", "hpp"],
    async () => (await import("@codemirror/lang-cpp")).cpp(),
  ],
  [
    "C#",
    ["cs", "csharp"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).csharp),
  ],
  [
    "Kotlin",
    ["kt", "kts", "kotlin"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).kotlin),
  ],
  [
    "Scala",
    ["scala", "sc"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).scala),
  ],
  [
    "Dart",
    ["dart"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/clike")).dart),
  ],
  [
    "Ruby",
    ["rb", "ruby", "gemfile"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/ruby")).ruby),
  ],
  [
    "Perl",
    ["pl", "pm", "perl"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/perl")).perl),
  ],
  [
    "Swift",
    ["swift"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/swift")).swift),
  ],
  [
    "Haskell",
    ["hs"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/haskell")).haskell),
  ],
  ["Lua", ["lua"], async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/lua")).lua)],
  [
    "Protocol Buffers",
    ["proto", "protobuf"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/protobuf")).protobuf),
  ],
  ["HTTP", ["http"], async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/http")).http)],
  [
    "Groovy",
    ["groovy", "gradle", "jenkinsfile"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/groovy")).groovy),
  ],
  [
    "CMake",
    ["cmake", "cmakelists.txt"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/cmake")).cmake),
  ],
  ["SQL", ["sql", "pls", "pks", "pkb"], async () => (await import("@codemirror/lang-sql")).sql()],
  ["XML", ["xml", "svg", "xsl", "plist"], async () => (await import("@codemirror/lang-xml")).xml()],
  [
    "Shell",
    ["sh", "bash", "zsh", "ksh", "posix"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/shell")).shell),
  ],
  [
    "PowerShell",
    ["ps1", "psm1", "psd1", "powershell"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/powershell")).powerShell),
  ],
  [
    "INI",
    ["ini", "cfg", "conf", "properties", "env"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/properties")).properties),
  ],
  ["YAML", ["yaml", "yml"], async () => (await import("@codemirror/lang-yaml")).yaml()],
  ["TOML", ["toml"], async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/toml")).toml)],
  [
    "Dockerfile",
    ["dockerfile", "docker"],
    async () => fluxo(async () => (await import("@codemirror/legacy-modes/mode/dockerfile")).dockerFile),
  ],
  // Cerca de markdown dentro de um `.md` é o documento que documenta outro: o
  // `CERCA` que ela referencia já está pronto quando o `load()` roda, porque a
  // tabela inteira é construída antes de qualquer cerca carregar.
  [
    "Markdown",
    ["md", "markdown"],
    async () => (await import("@codemirror/lang-markdown")).markdown({ codeLanguages: CERCA }),
  ],
];

export const CERCA: LanguageDescription[] = LINHAS_DE_CERCA.map(([nome, extensoes, carregar]) =>
  /// Os sufixos entram como `alias`, não só como `extensions`: a linha 84 do
  /// `lang-markdown` resolve a cerca com `matchLanguageName`, que consulta o
  /// `alias` da descrição — nome e apelidos — e nunca `extensions` (esse campo é
  /// do `matchFilename`, que é o caminho do arquivo na aba). Sem isto,
  /// ```ts, ```sh e ```bash abrem sem cor nenhuma e só ```typescript e ```shell
  /// passam, que é exatamente a mentira que esta tabela existe para não contar.
  LanguageDescription.of({
    name: nome,
    alias: [...extensoes],
    extensions: extensoes,
    load: carregar,
  }),
);

/// O chrome do CodeMirror — o painel de buscar, o de substituir, o diálogo da
/// linha, o cabeçalho do autocompletar e os botões do diff — pede a frase em
/// inglês e devolve a própria chave quando não tem tradução. Estas são as
/// chaves que os pacotes citam; o `$` é o buraco onde o número entra.
export const FRASES: Record<string, string> = {
  Find: "Buscar",
  Replace: "Substituir",
  next: "próximo",
  previous: "anterior",
  "match case": "maiúsculas",
  regexp: "regular",
  "by word": "palavra inteira",
  all: "tudo",
  replace: "substituir",
  "replace all": "substituir tudo",
  close: "fechar",
  "current match": "acerto atual",
  "on line": "na linha",
  "Go to line": "Ir para a linha",
  go: "ir",
  Completions: "Autocompletar",
  "replaced $ matches": "$ acertos substituídos",
  "replaced match on line $": "acerto substituído na linha $",
  Accept: "aceitar",
  Reject: "recusar",
  "Revert this chunk": "passar este bloco",
  "$ unchanged lines": "$ linhas iguais",
  "$ more lines": "$ linhas a mais",
};
