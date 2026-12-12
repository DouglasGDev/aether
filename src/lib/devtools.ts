/// DevTools: suite de ferramentas para desenvolvedores.
/// JSON, Base64, UUID, Hash, JWT, URL, Regex, Lorem, Case, Timestamp, Color.
/// Cada função é pura e síncrona — sem I/O, sem dependências externas.

// ═══════════════════════════════════════════════════════════════════════════
// JSON FORMATTER
// ═══════════════════════════════════════════════════════════════════════════

export function formatarJSON(input: string, indent = 2): { ok: true; resultado: string } | { ok: false; erro: string } {
  try {
    const parsed = JSON.parse(input);
    return { ok: true, resultado: JSON.stringify(parsed, null, indent) };
  } catch (e) {
    return { ok: false, erro: e instanceof Error ? e.message : "JSON inválido" };
  }
}

export function minificarJSON(input: string): { ok: true; resultado: string } | { ok: false; erro: string } {
  try {
    const parsed = JSON.parse(input);
    return { ok: true, resultado: JSON.stringify(parsed) };
  } catch (e) {
    return { ok: false, erro: e instanceof Error ? e.message : "JSON inválido" };
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// BASE64
// ═══════════════════════════════════════════════════════════════════════════

export function base64Encode(input: string): string {
  try {
    return btoa(unescape(encodeURIComponent(input)));
  } catch {
    return "";
  }
}

export function base64Decode(input: string): { ok: true; resultado: string } | { ok: false; erro: string } {
  try {
    return { ok: true, resultado: decodeURIComponent(escape(atob(input.trim()))) };
  } catch {
    return { ok: false, erro: "Base64 inválido" };
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// UUID
// ═══════════════════════════════════════════════════════════════════════════

export function gerarUUID(): string {
  return crypto.randomUUID();
}

export function gerarUUIDs(qtd: number): string[] {
  return Array.from({ length: Math.min(qtd, 100) }, () => crypto.randomUUID());
}

// ═══════════════════════════════════════════════════════════════════════════
// HASH — usa SubtleCrypto (SHA-1, SHA-256, SHA-384, SHA-512)
// ═══════════════════════════════════════════════════════════════════════════

export type HashAlgo = "SHA-1" | "SHA-256" | "SHA-384" | "SHA-512";

export async function gerarHash(input: string, algo: HashAlgo): Promise<string> {
  const data = new TextEncoder().encode(input);
  const buffer = await crypto.subtle.digest(algo, data);
  return Array.from(new Uint8Array(buffer))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

/// MD5 puro em JS (sem SubtleCrypto, que não suporta MD5).
export function md5(input: string): string {
  function md5cycle(x: number[], k: number[]) {
    let a = x[0], b = x[1], c = x[2], d = x[3];
    a = ff(a, b, c, d, k[0], 7, -680876936); d = ff(d, a, b, c, k[1], 12, -389564586); c = ff(c, d, a, b, k[2], 17, 606105819); b = ff(b, c, d, a, k[3], 22, -1044525330);
    a = ff(a, b, c, d, k[4], 7, -176418897); d = ff(d, a, b, c, k[5], 12, 1200080426); c = ff(c, d, a, b, k[6], 17, -1473231341); b = ff(b, c, d, a, k[7], 22, -45705983);
    a = ff(a, b, c, d, k[8], 7, 1770035416); d = ff(d, a, b, c, k[9], 12, -1958414417); c = ff(c, d, a, b, k[10], 17, -42063); b = ff(b, c, d, a, k[11], 22, -1990404162);
    a = ff(a, b, c, d, k[12], 7, 1804603682); d = ff(d, a, b, c, k[13], 12, -40341101); c = ff(c, d, a, b, k[14], 17, -1502002290); b = ff(b, c, d, a, k[15], 22, 1236535329);
    a = gg(a, b, c, d, k[1], 5, -165796510); d = gg(d, a, b, c, k[6], 9, -1069501632); c = gg(c, d, a, b, k[11], 14, 643717713); b = gg(b, c, d, a, k[0], 20, -373897302);
    a = gg(a, b, c, d, k[5], 5, -701558691); d = gg(d, a, b, c, k[10], 9, 38016083); c = gg(c, d, a, b, k[15], 14, -660478335); b = gg(b, c, d, a, k[4], 20, -405537848);
    a = gg(a, b, c, d, k[9], 5, 568446438); d = gg(d, a, b, c, k[14], 9, -1019803690); c = gg(c, d, a, b, k[3], 14, -187363961); b = gg(b, c, d, a, k[8], 20, 1163531501);
    a = gg(a, b, c, d, k[13], 5, -1444681467); d = gg(d, a, b, c, k[2], 9, -51403784); c = gg(c, d, a, b, k[7], 14, 1735328473); b = gg(b, c, d, a, k[12], 20, -1926607734);
    a = hh(a, b, c, d, k[5], 4, -378558); d = hh(d, a, b, c, k[8], 11, -2022574463); c = hh(c, d, a, b, k[11], 16, 1839030562); b = hh(b, c, d, a, k[14], 23, -35309556);
    a = hh(a, b, c, d, k[1], 4, -1530992060); d = hh(d, a, b, c, k[4], 11, 1272893353); c = hh(c, d, a, b, k[7], 16, -155497632); b = hh(b, c, d, a, k[10], 23, -1094730640);
    a = hh(a, b, c, d, k[13], 4, 681279174); d = hh(d, a, b, c, k[0], 11, -358537222); c = hh(c, d, a, b, k[3], 16, -722521979); b = hh(b, c, d, a, k[6], 23, 76029189);
    a = hh(a, b, c, d, k[9], 4, -640364487); d = hh(d, a, b, c, k[12], 11, -421815835); c = hh(c, d, a, b, k[15], 16, 530742520); b = hh(b, c, d, a, k[2], 23, -995338651);
    a = ii(a, b, c, d, k[0], 6, -198630844); d = ii(d, a, b, c, k[7], 10, 1126891415); c = ii(c, d, a, b, k[14], 15, -1416354905); b = ii(b, c, d, a, k[5], 21, -57434055);
    a = ii(a, b, c, d, k[12], 6, 1700485571); d = ii(d, a, b, c, k[3], 10, -1894986606); c = ii(c, d, a, b, k[10], 15, -1051523); b = ii(b, c, d, a, k[1], 21, -2054922799);
    a = ii(a, b, c, d, k[8], 6, 1873313359); d = ii(d, a, b, c, k[15], 10, -30611744); c = ii(c, d, a, b, k[6], 15, -1560198380); b = ii(b, c, d, a, k[13], 21, 1309151649);
    a = ii(a, b, c, d, k[4], 6, -145523070); d = ii(d, a, b, c, k[11], 10, -1120210379); c = ii(c, d, a, b, k[2], 15, 718787259); b = ii(b, c, d, a, k[9], 21, -343485551);
    x[0] = add32(a, x[0]); x[1] = add32(b, x[1]); x[2] = add32(c, x[2]); x[3] = add32(d, x[3]);
  }
  function cmn(q: number, a: number, b: number, x: number, s: number, t: number) { return add32(rol(add32(add32(a, q), add32(x, t)), s), b); }
  function ff(a: number, b: number, c: number, d: number, x: number, s: number, t: number) { return cmn((b & c) | (~b & d), a, b, x, s, t); }
  function gg(a: number, b: number, c: number, d: number, x: number, s: number, t: number) { return cmn((b & d) | (c & ~d), a, b, x, s, t); }
  function hh(a: number, b: number, c: number, d: number, x: number, s: number, t: number) { return cmn(b ^ c ^ d, a, b, x, s, t); }
  function ii(a: number, b: number, c: number, d: number, x: number, s: number, t: number) { return cmn(c ^ (b | ~d), a, b, x, s, t); }
  function rol(n: number, c: number) { return (n << c) | (n >>> (32 - c)); }
  function add32(a: number, b: number) { return (a + b) & 0xffffffff; }
  function md5blk(s: string) {
    const blks: number[] = [];
    for (let i = 0; i < 64; i += 4) blks[i >> 2] = s.charCodeAt(i) + (s.charCodeAt(i + 1) << 8) + (s.charCodeAt(i + 2) << 16) + (s.charCodeAt(i + 3) << 24);
    return blks;
  }
  const str = unescape(encodeURIComponent(input));
  const n = str.length;
  const state = [1732584193, -271733879, -1732584194, 271733878];
  let i: number;
  for (i = 64; i <= n; i += 64) md5cycle(state, md5blk(str.substring(i - 64, i)));
  const tail = new Array(16).fill(0);
  const remaining = str.substring(i - 64);
  for (i = 0; i < remaining.length; i++) tail[i >> 2] |= remaining.charCodeAt(i) << ((i % 4) << 3);
  tail[i >> 2] |= 0x80 << ((i % 4) << 3);
  if (i > 55) { md5cycle(state, tail); for (i = 0; i < 16; i++) tail[i] = 0; }
  tail[14] = n * 8;
  md5cycle(state, tail);
  const hex = "0123456789abcdef";
  let hash = "";
  for (i = 0; i < 4; i++) {
    for (let j = 0; j < 4; j++) hash += hex.charAt((state[i] >> (j * 8 + 4)) & 0x0f) + hex.charAt((state[i] >> (j * 8)) & 0x0f);
  }
  return hash;
}

// ═══════════════════════════════════════════════════════════════════════════
// JWT DECODER
// ═══════════════════════════════════════════════════════════════════════════

export interface JWTDecodado {
  header: Record<string, unknown>;
  payload: Record<string, unknown>;
  expirado: boolean | null;
}

export function decodificarJWT(token: string): { ok: true; resultado: JWTDecodado } | { ok: false; erro: string } {
  try {
    const partes = token.trim().split(".");
    if (partes.length !== 3) return { ok: false, erro: "JWT deve ter 3 partes separadas por ponto" };
    const decode = (s: string) => JSON.parse(atob(s.replace(/-/g, "+").replace(/_/g, "/")));
    const header = decode(partes[0]);
    const payload = decode(partes[1]);
    let expirado: boolean | null = null;
    if (typeof payload.exp === "number") expirado = payload.exp * 1000 < Date.now();
    return { ok: true, resultado: { header, payload, expirado } };
  } catch {
    return { ok: false, erro: "JWT inválido" };
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// URL ENCODE/DECODE
// ═══════════════════════════════════════════════════════════════════════════

export function urlEncode(input: string): string {
  return encodeURIComponent(input);
}

export function urlDecode(input: string): { ok: true; resultado: string } | { ok: false; erro: string } {
  try {
    return { ok: true, resultado: decodeURIComponent(input) };
  } catch {
    return { ok: false, erro: "URL encoding inválido" };
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// REGEX TESTER
// ═══════════════════════════════════════════════════════════════════════════

export interface RegexResult {
  matches: { value: string; index: number; groups: Record<string, string> }[];
  total: number;
}

export function testarRegex(pattern: string, flags: string, input: string): { ok: true; resultado: RegexResult } | { ok: false; erro: string } {
  try {
    const re = new RegExp(pattern, flags);
    const matches: RegexResult["matches"] = [];
    if (flags.includes("g")) {
      let m: RegExpExecArray | null;
      while ((m = re.exec(input)) !== null) {
        const groups: Record<string, string> = {};
        if (m.groups) Object.assign(groups, m.groups);
        matches.push({ value: m[0], index: m.index, groups });
        if (!m[0]) re.lastIndex++;
      }
    } else {
      const m = re.exec(input);
      if (m) {
        const groups: Record<string, string> = {};
        if (m.groups) Object.assign(groups, m.groups);
        matches.push({ value: m[0], index: m.index, groups });
      }
    }
    return { ok: true, resultado: { matches, total: matches.length } };
  } catch (e) {
    return { ok: false, erro: e instanceof Error ? e.message : "Regex inválida" };
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// LOREM IPSUM
// ═══════════════════════════════════════════════════════════════════════════

const LOREM_WORDS = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua ut enim ad minim veniam quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur excepteur sint occaecat cupidatat non proident sunt in culpa qui officia deserunt mollit anim id est laborum".split(" ");

export function gerarLorem(paragrafos: number, palavrasPorParagrafo = 40): string {
  const result: string[] = [];
  for (let p = 0; p < Math.min(paragrafos, 20); p++) {
    const words: string[] = [];
    for (let w = 0; w < palavrasPorParagrafo; w++) {
      const word = LOREM_WORDS[Math.floor(Math.random() * LOREM_WORDS.length)];
      words.push(w === 0 ? word.charAt(0).toUpperCase() + word.slice(1) : word);
    }
    result.push(words.join(" ") + ".");
  }
  return result.join("\n\n");
}

// ═══════════════════════════════════════════════════════════════════════════
// CASE CONVERTER
// ═══════════════════════════════════════════════════════════════════════════

export type CaseType = "camel" | "pascal" | "snake" | "kebab" | "title" | "upper" | "lower" | "constant";

function splitWords(s: string): string[] {
  return s
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .replace(/[_\-\s]+/g, " ")
    .trim()
    .toLowerCase()
    .split(" ")
    .filter(Boolean);
}

export function converterCase(input: string, tipo: CaseType): string {
  const words = splitWords(input);
  switch (tipo) {
    case "camel": return words.map((w, i) => i === 0 ? w : w[0].toUpperCase() + w.slice(1)).join("");
    case "pascal": return words.map((w) => w[0].toUpperCase() + w.slice(1)).join("");
    case "snake": return words.join("_");
    case "kebab": return words.join("-");
    case "title": return words.map((w) => w[0].toUpperCase() + w.slice(1)).join(" ");
    case "upper": return words.join(" ").toUpperCase();
    case "lower": return words.join(" ").toLowerCase();
    case "constant": return words.join("_").toUpperCase();
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// TIMESTAMP CONVERTER
// ═══════════════════════════════════════════════════════════════════════════

export function timestampParaData(ts: number): string {
  const d = ts > 1e12 ? new Date(ts) : new Date(ts * 1000);
  return d.toLocaleString("pt-BR");
}

export function dataParaTimestamp(data: string): number | null {
  const d = new Date(data);
  return isNaN(d.getTime()) ? null : Math.floor(d.getTime() / 1000);
}

// ═══════════════════════════════════════════════════════════════════════════
// COLOR CONVERTER
// ═══════════════════════════════════════════════════════════════════════════

export interface RGB { r: number; g: number; b: number }
export interface HSL { h: number; s: number; l: number }

export function hexParaRgb(hex: string): RGB | null {
  const m = /^#?([a-f\d]{2})([a-f\d]{2})([a-f\d]{2})$/i.exec(hex.trim());
  if (!m) return null;
  return { r: parseInt(m[1], 16), g: parseInt(m[2], 16), b: parseInt(m[3], 16) };
}

export function rgbParaHex(r: number, g: number, b: number): string {
  return "#" + [r, g, b].map((c) => Math.max(0, Math.min(255, c)).toString(16).padStart(2, "0")).join("");
}

export function rgbParaHsl(r: number, g: number, b: number): HSL {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return { h: 0, s: 0, l: Math.round(l * 100) };
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
  else if (max === g) h = ((b - r) / d + 2) / 6;
  else h = ((r - g) / d + 4) / 6;
  return { h: Math.round(h * 360), s: Math.round(s * 100), l: Math.round(l * 100) };
}

export function hslParaRgb(h: number, s: number, l: number): RGB {
  h /= 360; s /= 100; l /= 100;
  if (s === 0) { const v = Math.round(l * 255); return { r: v, g: v, b: v }; }
  const hue2rgb = (p: number, q: number, t: number) => {
    if (t < 0) t += 1; if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  return {
    r: Math.round(hue2rgb(p, q, h + 1 / 3) * 255),
    g: Math.round(hue2rgb(p, q, h) * 255),
    b: Math.round(hue2rgb(p, q, h - 1 / 3) * 255),
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// CONTADOR DE TEXTO
// ═══════════════════════════════════════════════════════════════════════════

export interface TextoStats {
  caracteres: number;
  caracteresSemEspaco: number;
  palavras: number;
  linhas: number;
  tempoLeituraMin: number;
}

export function contarTexto(texto: string): TextoStats {
  const caracteres = texto.length;
  const caracteresSemEspaco = texto.replace(/\s/g, "").length;
  const palavras = texto.trim() ? texto.trim().split(/\s+/).length : 0;
  const linhas = texto ? texto.split("\n").length : 0;
  const tempoLeituraMin = Math.max(1, Math.ceil(palavras / 200));
  return { caracteres, caracteresSemEspaco, palavras, linhas, tempoLeituraMin };
}
