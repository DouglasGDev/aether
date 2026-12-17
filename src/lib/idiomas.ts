import { ehSingular } from "./plural";

/// A pasta `locales/` na raiz do projeto é a fonte dos idiomas. Cada JSON ali
/// vira um idioma disponível: acrescentar um arquivo não exige mudar código.
///
/// O glob é NÃO-eager: o corpo de cada JSON vira um chunk assíncrono à parte,
/// então nada das tabelas entra no chunk de entrada. Só os NOMES dos arquivos
/// (as chaves do record) são conhecidos estáticos e baratos; as mensagens vêm
/// por `import()` dinâmico. `preparar()` carrega o idioma ativo + a referência
/// antes de o React montar, e `traduzir` continua síncrono lendo do mapa já
/// populado — sem flash de chave crua.
const importadores = import.meta.glob<Record<string, unknown>>(
  "../../locales/*.json",
  { import: "default" },
);

export const REFERENCIA = "pt-BR";

/// Onde a escolha de idioma persiste. Um só lugar: `preparar` lê e `definir`
/// (em i18n) escreve a mesma chave.
export const CHAVE_GUARDADO = "aether.idioma";

export type Mensagens = Record<string, string>;

export interface Idioma {
  id: string;
  nome: string;
  mensagens: Mensagens;
}

function idDoCaminho(caminho: string): string {
  return caminho.slice(caminho.lastIndexOf("/") + 1, -".json".length);
}

/// Os ids conhecidos saem só dos NOMES dos arquivos — nada de corpo é lido
/// para responder `existe`, `resolver` ou desenhar a lista de idiomas.
const ids: string[] = Object.keys(importadores)
  .map(idDoCaminho)
  .sort((a, b) => a.localeCompare(b, "pt-BR"));
const conjuntoIds = new Set(ids);

function achatar(
  valor: Record<string, unknown>,
  prefixo: string,
  saida: Mensagens,
): void {
  for (const [chave, filho] of Object.entries(valor)) {
    const caminho = prefixo === "" ? chave : `${prefixo}.${chave}`;
    if (typeof filho === "string") saida[caminho] = filho;
    else if (filho !== null && typeof filho === "object")
      achatar(filho as Record<string, unknown>, caminho, saida);
  }
}

/// Mensagens já baixadas, por id. É isto que `traduzir` lê de forma síncrona.
const carregadas = new Map<string, Mensagens>();

const emcurso = new Map<string, Promise<void>>();

/// Baixa UM idioma sob demanda. Idempotente: duas chamadas para o mesmo id
/// dividem a mesma `Promise`, e um idioma já carregado não re-importa.
export function carregar(id: string): Promise<void> {
  const existente = carregadas.get(id);
  if (existente !== undefined) return Promise.resolve();
  const em_andamento = emcurso.get(id);
  if (em_andamento !== undefined) return em_andamento;

  const importador = importadores[`../../locales/${id}.json`];
  if (importador === undefined) return Promise.resolve();

  const corrida = importador()
    .then((modulo) => {
      const mensagens: Mensagens = {};
      achatar((modulo ?? {}) as Record<string, unknown>, "", mensagens);
      carregadas.set(id, mensagens);
      emcurso.delete(id);
    })
    .catch((cause: unknown) => {
      // Um idioma que não baixou não pode travar os outros: a referência fica
      // por baixo e a chave ausente volta crua, como sempre.
      console.error(`falha ao carregar idioma ${id}`, cause);
      emcurso.delete(id);
    });
  emcurso.set(id, corrida);
  return corrida;
}

/// Resolve o idioma inicial e garante que ele e a referência estão no mapa
/// ANTES de o React montar. Devolve o id escolhido para o provedor começar já
/// com o texto certo — sem linha em branco, sem chave crua no primeiro paint.
export async function preparar(preferido: string | null | undefined): Promise<string> {
  const alvo = preferido !== null && preferido !== undefined && existe(preferido)
    ? preferido
    : idiomaDoSistema();
  await Promise.all([carregar(alvo), carregar(REFERENCIA)]);
  return alvo;
}

/// A lista completa com nomes, montada só quando o diálogo de idiomas abre.
/// Aqui SIM se paga o corpo de todo arquivo — mas fora do caminho de entrada,
/// e uma única vez por sessão (memoizado). Assim o diálogo continua lendo o
/// `idioma.nome` de cada JSON, igual ao Rust, sem segundo registro a divergir.
let lista: Promise<Idioma[]> | null = null;

export function carregarIdiomas(): Promise<Idioma[]> {
  if (lista === null) {
    lista = Promise.all(
      ids.map(async (id) => {
        await carregar(id);
        const mensagens = carregadas.get(id) ?? {};
        return { id, nome: mensagens["idioma.nome"] ?? id, mensagens };
      }),
    ).then((todos) => todos.sort((a, b) => a.nome.localeCompare(b.nome, "pt-BR")));
  }
  return lista;
}

export function existe(id: string): boolean {
  return conjuntoIds.has(id);
}

/// `pt`, `pt-PT` e `pt_BR` caem em `pt-BR`; um idioma sem tradução cai na
/// referência em vez de devolver a tela sem texto.
export function resolver(entrada: string | null | undefined): string {
  const bruto = (entrada ?? "").trim().replace(/_/g, "-").toLowerCase();
  if (bruto === "") return REFERENCIA;
  const exato = ids.find((id) => id.toLowerCase() === bruto);
  if (exato !== undefined) return exato;
  const prefixo = ids.find((id) => bruto.startsWith(`${id.toLowerCase()}-`));
  if (prefixo !== undefined) return prefixo;
  const base = bruto.split("-")[0];
  const familia = ids.find((id) => id.toLowerCase().split("-")[0] === base);
  return familia ?? REFERENCIA;
}

export function idiomaDoSistema(): string {
  return resolver(navigator.language);
}

export function traduzir(
  id: string,
  chave: string,
  valores?: Record<string, string | number>,
): string {
  const ativo = carregadas.get(id);
  const referencia = carregadas.get(REFERENCIA);
  let texto = ativo?.[chave] ?? referencia?.[chave];
  // Chave ausente volta como a própria chave: um defeito visível, nunca um
  // texto inventado no lugar do que deveria estar ali.
  if (texto === undefined) return chave;
  // A forma do singular entra quando o primeiro número do texto é um. Sem a irmã
  // `.um` no catálogo a chave dada volta — é o de sempre, e é por isso que as chaves
  // que não flexionam não precisam de nada escrito à mão.
  if (valores !== undefined && ehSingular(texto, valores)) {
    texto = ativo?.[`${chave}.um`] ?? referencia?.[`${chave}.um`] ?? texto;
  }
  if (valores === undefined) return texto;
  return texto.replace(/\{(\w+)\}/g, (marcador, nome: string) =>
    nome in valores ? String(valores[nome]) : marcador,
  );
}
