/// O git devolve `src/ide/git.rs`, o disco devolve `src\ide\git.rs`, e a árvore
/// mostra o que o lado de lá do sistema arquivos respondeu. As duas funções
/// abaixo são o único lugar onde essa diferença vira uma comparação.

/** O caminho absoluto de um caminho relativo à raiz do projeto, com o separador
 * que a raiz já usa. */
export function absolutoDaRaiz(raiz: string, relativo: string) {
  const separador = raiz.includes("\\") ? "\\" : "/";
  return `${raiz}${separador}${relativo.replace(/[\\/]/g, separador)}`;
}

/** O que comparar: separador único e caixa indiferente, porque no Windows as
 * duas escritas do mesmo arquivo não precisam concordar em letra. */
export function chaveDeCaminho(caminho: string) {
  return caminho.replace(/[\\/]+/g, "/").toLowerCase();
}
