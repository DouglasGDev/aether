/// Busca fuzzy: cada caractere da agulha aparece na haystack na mesma ordem,
/// mas não precisa ser contíguo. "mdl" acha "ModelManager". O score mede
/// qualidade: match contíguo vale mais, início de palavra vale mais, case match
/// vale mais. A lista volta ordenada por score descendente.

export interface FuzzyMatch {
  index: number;
  score: number;
  /// Posições dos caracteres matched, para highlight no render.
  positions: Set<number>;
}

export function fuzzy(haystack: string, needle: string): FuzzyMatch | null {
  if (needle === "") return { index: 0, score: 0, positions: new Set() };
  const hLow = haystack.toLowerCase();
  const nLow = needle.toLowerCase();
  const positions = new Set<number>();
  let ni = 0;
  for (let hi = 0; hi < hLow.length && ni < nLow.length; hi++) {
    if (hLow[hi] === nLow[ni]) {
      positions.add(hi);
      ni++;
    }
  }
  if (ni < nLow.length) return null;

  let score = 0;
  const chars = [...haystack];
  for (const pos of positions) {
    score += 1;
    if (pos === 0) score += 12;
    else if (/[\s\-_./\\]/.test(chars[pos - 1])) score += 8;
    else if (chars[pos] !== chars[pos]?.toLowerCase()) score += 4;
    if (pos > 0 && positions.has(pos - 1)) score += 3;
  }
  score -= haystack.length * 0.02;
  if (hLow.startsWith(nLow)) score += 20;
  if (hLow.includes(nLow)) score += 10;

  return { index: 0, score, positions };
}

export function fuzzyFilter<T>(
  items: T[],
  needle: string,
  key: (item: T) => string,
): { item: T; match: FuzzyMatch }[] {
  if (!needle.trim()) return items.map((item) => ({ item, match: { index: 0, score: 0, positions: new Set() } }));
  const results: { item: T; match: FuzzyMatch }[] = [];
  for (const item of items) {
    const m = fuzzy(key(item), needle.trim());
    if (m) results.push({ item, match: m });
  }
  results.sort((a, b) => b.match.score - a.match.score);
  return results;
}
