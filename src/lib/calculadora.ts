/// Avaliador matemático seguro: sem eval, sem Function. Tokeniza e avalia
/// expressões com +, -, *, /, ^, %, parênteses, funções (sqrt, sin, cos, etc).
/// Retorna null quando não é expressão válida (não é conta).

const FUNCS: Record<string, (x: number) => number> = {
  sqrt: Math.sqrt,
  abs: Math.abs,
  sin: Math.sin,
  cos: Math.cos,
  tan: Math.tan,
  log: Math.log10,
  ln: Math.log,
  exp: Math.exp,
  ceil: Math.ceil,
  floor: Math.floor,
  round: Math.round,
};

const CONSTS: Record<string, number> = {
  pi: Math.PI,
  e: Math.E,
};

type Token =
  | { kind: "num"; value: number }
  | { kind: "op"; value: string }
  | { kind: "fn"; value: string }
  | { kind: "paren"; value: "(" | ")" };

function tokenize(input: string): Token[] | null {
  const tokens: Token[] = [];
  let i = 0;
  const s = input.replace(/\s/g, "");
  while (i < s.length) {
    const c = s[i];
    if (/[\d.]/.test(c)) {
      let num = "";
      while (i < s.length && /[\d.]/.test(s[i])) {
        num += s[i++];
      }
      if (num.split(".").length > 2) return null;
      tokens.push({ kind: "num", value: parseFloat(num) });
    } else if (c === "(" || c === ")") {
      tokens.push({ kind: "paren", value: c });
      i++;
    } else if ("+-*/^%".includes(c)) {
      tokens.push({ kind: "op", value: c });
      i++;
    } else if (/[a-zA-Z]/.test(c)) {
      let name = "";
      while (i < s.length && /[a-zA-Z]/.test(s[i])) {
        name += s[i++];
      }
      const low = name.toLowerCase();
      if (low in FUNCS) tokens.push({ kind: "fn", value: low });
      else if (low in CONSTS) tokens.push({ kind: "num", value: CONSTS[low] });
      else return null;
    } else {
      return null;
    }
  }
  return tokens;
}

class Parser {
  private pos = 0;
  private tokens: Token[];
  constructor(tokens: Token[]) {
    this.tokens = tokens;
  }
  private peek(): Token | undefined {
    return this.tokens[this.pos];
  }
  private consume(): Token {
    return this.tokens[this.pos++];
  }
  parse(): number {
    const r = this.expr();
    if (this.pos !== this.tokens.length) throw new Error("extra tokens");
    return r;
  }
  private expr(): number {
    let left = this.term();
    while (this.peek()?.kind === "op" && (this.peek() as any).value !== "*" && (this.peek() as any).value !== "/" && (this.peek() as any).value !== "^" && (this.peek() as any).value !== "%") {
      const op = (this.consume() as { kind: "op"; value: string }).value;
      const right = this.term();
      left = op === "+" ? left + right : left - right;
    }
    return left;
  }
  private term(): number {
    let left = this.power();
    while (this.peek()?.kind === "op" && ("*/%".includes((this.peek() as any).value))) {
      const op = (this.consume() as { kind: "op"; value: string }).value;
      const right = this.power();
      if (op === "*") left *= right;
      else if (op === "/") left /= right;
      else left %= right;
    }
    return left;
  }
  private power(): number {
    const base = this.unary();
    if (this.peek()?.kind === "op" && (this.peek() as any).value === "^") {
      this.consume();
      return Math.pow(base, this.power());
    }
    return base;
  }
  private unary(): number {
    if (this.peek()?.kind === "op" && (this.peek() as any).value === "-") {
      this.consume();
      return -this.atom();
    }
    if (this.peek()?.kind === "op" && (this.peek() as any).value === "+") {
      this.consume();
    }
    return this.atom();
  }
  private atom(): number {
    const t = this.peek();
    if (!t) throw new Error("unexpected end");
    if (t.kind === "num") {
      this.consume();
      return t.value;
    }
    if (t.kind === "fn") {
      this.consume();
      const next = this.peek();
      if (next?.kind !== "paren" || next.value !== "(") throw new Error("expected (");
      this.consume();
      const arg = this.expr();
      if (this.peek()?.kind !== "paren" || (this.peek() as any).value !== ")") throw new Error("expected )");
      this.consume();
      return FUNCS[t.value](arg);
    }
    if (t.kind === "paren" && t.value === "(") {
      this.consume();
      const r = this.expr();
      if (this.peek()?.kind !== "paren" || (this.peek() as any).value !== ")") throw new Error("expected )");
      this.consume();
      return r;
    }
    throw new Error("unexpected token");
  }
}

export function avaliarExpressao(input: string): number | null {
  if (!input.trim()) return null;
  if (!/[\d]/.test(input)) return null;
  if (!/[+\-*/^%]/.test(input) && !/sqrt|sin|cos|tan|log|ln|exp/.test(input)) return null;
  try {
    const tokens = tokenize(input);
    if (!tokens || tokens.length === 0) return null;
    const result = new Parser(tokens).parse();
    if (!isFinite(result)) return null;
    return result;
  } catch {
    return null;
  }
}

export function formatarResultado(n: number): string {
  if (Number.isInteger(n) && Math.abs(n) < 1e15) return n.toLocaleString("pt-BR");
  if (Math.abs(n) < 0.001 || Math.abs(n) > 1e12) return n.toExponential(6);
  return n.toLocaleString("pt-BR", { maximumFractionDigits: 8 });
}
