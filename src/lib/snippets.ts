/// Snippets: expansão de texto com variáveis dinâmicas.
/// Templates persistidos em localStorage. Variáveis: {{date}}, {{time}},
/// {{datetime}}, {{clipboard}}, {{uuid}}, {{random}}, {{line}}, {{cursor}}.

export interface Snippet {
  id: string;
  nome: string;
  gatilho: string;
  template: string;
  categoria: string;
  criadoEm: number;
}

const STORAGE_KEY = "aether-snippets";

export function carregarSnippets(): Snippet[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? JSON.parse(raw) : [];
  } catch {
    return [];
  }
}

export function salvarSnippets(snippets: Snippet[]) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(snippets));
}

export function criarSnippet(nome: string, gatilho: string, template: string, categoria: string): Snippet {
  return {
    id: crypto.randomUUID(),
    nome,
    gatilho: gatilho.toLowerCase().trim(),
    template,
    categoria,
    criadoEm: Date.now(),
  };
}

/// Expande as variáveis dinâmicas no template.
export function expandirSnippet(template: string, clipboardText?: string): string {
  const now = new Date();
  const replacements: Record<string, string> = {
    "{{date}}": now.toLocaleDateString("pt-BR"),
    "{{time}}": now.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" }),
    "{{datetime}}": now.toLocaleString("pt-BR"),
    "{{iso}}": now.toISOString(),
    "{{timestamp}}": String(Math.floor(now.getTime() / 1000)),
    "{{year}}": String(now.getFullYear()),
    "{{month}}": String(now.getMonth() + 1).padStart(2, "0"),
    "{{day}}": String(now.getDate()).padStart(2, "0"),
    "{{hour}}": String(now.getHours()).padStart(2, "0"),
    "{{minute}}": String(now.getMinutes()).padStart(2, "0"),
    "{{uuid}}": crypto.randomUUID(),
    "{{random}}": String(Math.floor(Math.random() * 1000000)),
    "{{clipboard}}": clipboardText ?? "",
    "{{newline}}": "\n",
    "{{tab}}": "\t",
  };

  let result = template;
  for (const [key, value] of Object.entries(replacements)) {
    result = result.replaceAll(key, value);
  }
  return result;
}

/// Busca snippet pelo gatilho (prefix match).
export function buscarSnippetPorGatilho(snippets: Snippet[], texto: string): Snippet | null {
  const partes = texto.split(/\s+/);
  const ultima = partes[partes.length - 1]?.toLowerCase();
  if (!ultima) return null;
  return snippets.find((s) => s.gatilho === ultima) ?? null;
}
