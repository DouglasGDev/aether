/// A forma do singular mora no catálogo como chave `.um` irmã da dada —
/// `"faltando.um"` ao lado de `"faltando"` — escrita pela varredura de
/// `scratch/plural-singular.cjs`. Este arquivo é a regra que escolhe entre as duas.
///
/// Separado de `idiomas.ts` por um motivo só: aquele monta `import.meta.glob`, macro do
/// Vite, e importado fora do bundler ele não chega ao fim. O repo não tem runner de
/// teste de front, então a regra só pode ser provada por um script que a leia direto —
/// `scratch/prova-plural.mjs` faz isto e confere contra os dois catálogos reais. Aqui
/// não há macro nem estado: entra texto e valores, sai um veredicto.

/// O primeiro buraco do texto cujo valor é inteiro: é ele que conta a coisa.
///
/// Um marcador que não é número não decide nada e a varredura passa adiante —
/// `erros.cabecalhoDimensoes` começa com `{nome}` (o nome do tensor) e só depois traz
/// `{n}`, e parar no primeiro buraco daria o plural para um tensor de uma dimensão só.
/// O número também tem de ser inteiro escrito: `"1.000"` e `"1,000"` são mil, `"1,5"`
/// é um com e meio — os três vêm de `inteiro()`/`numero()` com o separador do idioma e
/// nenhum deles é um.
export function primeiroNumero(
  texto: string,
  valores: Record<string, string | number>,
): string | undefined {
  for (const marca of texto.matchAll(/\{(\w+)\}/g)) {
    const valor = valores[marca[1]];
    if (valor === undefined) continue;
    const cortado = String(valor).trim();
    if (!/^[+-]?\d+$/.test(cortado)) continue;
    return cortado;
  }
  return undefined;
}

/// Verdadeiro quando a forma `.um` é a que sai na tela. Sem valores não há contagem, e
/// sem contagem não há singular: a chave dada volta sempre.
export function ehSingular(texto: string, valores?: Record<string, string | number>): boolean {
  if (valores === undefined) return false;
  return primeiroNumero(texto, valores) === "1";
}