import type { Traduzir } from "./i18n";
import type {
  Alojamento,
  AgenteCartao,
  AgentMode,
  EstadoCorrente,
  FonteMemoria,
  GeneroVoz,
  ModoMemoria,
  OrigemMemoria,
  ServicoVoz,
  StopReason,
  ToolEffect,
  ToolInfo,
  VeredictoAcao,
  VistaPar,
} from "./types";

/// Nomes de ferramenta de servidor de terceiros: sem título nosso, a interface
/// legibiliza o nome que o servidor anunciou.
export function humanize(name: string): string {
  return name
    .replace(/[-_]+/g, " ")
    .replace(/\b\w/g, (character) => character.toUpperCase());
}

export function toolTitle(tool: ToolInfo): string {
  if (tool.titulo !== undefined) return tool.titulo;
  return humanize(tool.name);
}

export const EFFECT_KEY: Record<ToolEffect, string> = {
  "read-only": "efeito.soLe",
  mutating: "efeito.altera",
  destructive: "efeito.podeApagar",
  rede: "efeito.saiDaMaquina",
};

export const EFFECT_ICON: Record<ToolEffect, string> = {
  "read-only": "eye",
  mutating: "pencil",
  destructive: "warning",
  rede: "globe",
};

/// Os dois serviços do catálogo de voz. O núcleo manda a variante do enum; a
/// palavra que a tela mostra é nossa e sai da pasta de idiomas.
export const SERVICO_KEY: Record<ServicoVoz, string> = {
  fala: "voz.servicoFala",
  escuta: "voz.servicoEscuta",
};

export const GENERO_KEY: Record<GeneroVoz, string> = {
  feminina: "voz.generoFeminina",
  masculina: "voz.generoMasculina",
};

/// A ordem que a busca usou. O núcleo devolve a palavra de máquina do modo; a
/// tela só traduz, inclusive no cartão da conversa, para que as duas visões da
/// mesma busca digam a mesma coisa.
export const MODO_KEY: Record<ModoMemoria, string> = {
  vetorial: "memoria.modoVetorial",
  hibrido: "memoria.modoHibrido",
  lexico: "memoria.modoLexico",
};

/// O que trouxe um achado: o vetor, a palavra escrita, os dois — ou nenhuma
/// busca: a nota presa entra no turno por decisão do dono, e o cartão diz isso em
/// vez de mostrar o zero de uma medida que ninguém fez.
export const ORIGEM_KEY: Record<OrigemMemoria, string> = {
  vetorial: "memoria.origemVetorial",
  lexica: "memoria.origemLexica",
  ambas: "memoria.origemAmbas",
  fixada: "memoria.origemFixada",
};

/// De onde saiu um achado. Um trecho de conversa não se cita como um de
/// arquivo — "linha 12" de um código não é a fala 12 de um papo.
export const FONTE_KEY: Record<FonteMemoria, string> = {
  arquivo: "memoria.fonteArquivo",
  conversa: "memoria.fonteConversa",
  documento: "memoria.fonteDocumento",
};

/// Por que o motor parou. A palavra é nossa; o motivo vem medido do motor.
export const STOP_KEY: Record<StopReason, string> = {
  eos: "conversa.paradaFim",
  stopSequence: "conversa.paradaSequencia",
  maxTokens: "conversa.paradaLimite",
  cancelled: "conversa.paradaCancelada",
  contextFull: "conversa.paradaJanela",
};

/// O estado de um agente de fundo. O núcleo manda a palavra de máquina — "fila",
/// "correndo", "concluido", "parado", "erro" — e a tela traduz, para que o painel
/// e o cartão da conversa digam a mesma coisa no idioma de agora.
export const ESTADO_AGENTE_KEY: Record<AgenteCartao["estado"], string> = {
  fila: "agentes.fila",
  correndo: "agentes.correndo",
  pausado: "agentes.pausado",
  interrompido: "agentes.interrompido",
  concluido: "agentes.concluido",
  parado: "agentes.parado",
  erro: "agentes.erro",
};

/// Por que a chamada terminou onde terminou, segundo o portão. O núcleo escreve a
/// palavra de máquina na folha e a tela traduz: é assim que uma linha gravada em
/// português continua legível em inglês, e é assim que as quatro recusas aparecem
/// com o mesmo peso de um sucesso em vez de sumirem da lista.
export const VEREDICTO_KEY: Record<VeredictoAcao, string> = {
  permitida: "registro.veredicto.permitida",
  aprovada: "registro.veredicto.aprovada",
  "negada-modo": "registro.veredicto.negada-modo",
  "negada-card": "registro.veredicto.negada-card",
  cancelada: "registro.veredicto.cancelada",
  "caiu-card": "registro.veredicto.caiu-card",
  duplicada: "registro.veredicto.duplicada",
};

/// A confiança que valia no momento do ato, não a de agora. A folha responde «o que
/// ele pôde fazer», e isso só faz sentido com o modo escrito na linha.
export const MODO_ACAO_KEY: Record<AgentMode, string> = {
  plan: "confianca.observar",
  default: "confianca.perguntar",
  "auto-accept": "confianca.aceitar",
  auto: "confianca.confiar",
  "full-access": "confianca.total",
};

/// O selo da corrente de hashes. Os quatro estados têm frase própria porque a
/// diferença entre eles é o que se faz depois: `cortada` é a poda prevista,
/// `rompida` é o arquivo que alguém mexeu.
export const CORRENTE_KEY: Record<EstadoCorrente, string> = {
  vazia: "registro.estado.vazia",
  integra: "registro.estado.integra",
  cortada: "registro.estado.cortada",
  rompida: "registro.estado.rompida",
};

/// O nome legível de uma ferramenta da folha. As do computador têm título nosso; as
/// de servidor de terceiros só têm o nome que o servidor anunciou, e a tela
/// humaniza em vez de inventar uma tradução.
export function acaoTitulo(t: Traduzir, ferramenta: string): string {
  const chave = `ferramentas.${camelCase(ferramenta)}.titulo`;
  const titulo = t(chave);
  return titulo === chave ? humanize(ferramenta) : titulo;
}

/// "escrever_arquivo" → "escreverArquivo", a forma que a chave de idioma usa.
function camelCase(nome: string): string {
  return nome.replace(/_([a-z0-9])/g, (_, letra: string) => letra.toUpperCase());
}

/// Unidades binárias com o separador decimal do idioma escolhido.
export function bytes(quantidade: number, idioma: string): string {
  const unidades = ["B", "KiB", "MiB", "GiB", "TiB"];
  let valor = quantidade;
  let unidade = 0;
  while (valor >= 1024 && unidade < unidades.length - 1) {
    valor /= 1024;
    unidade += 1;
  }
  const formatado = new Intl.NumberFormat(idioma, {
    maximumFractionDigits: unidade === 0 ? 0 : 1,
  }).format(valor);
  return `${formatado} ${unidades[unidade]}`;
}

export function numero(valor: number, idioma: string, casas = 1): string {
  return new Intl.NumberFormat(idioma, { maximumFractionDigits: casas }).format(
    valor,
  );
}

export function inteiro(valor: number, idioma: string): string {
  return new Intl.NumberFormat(idioma).format(valor);
}

export function data(milissegundos: number, idioma: string): string {
  return new Intl.DateTimeFormat(idioma, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(milissegundos));
}

/// A data de uma conversa na lista: cabe numa linha estreita. O valor completo
/// continua disponível no `title` da linha.
export function dataCurta(milissegundos: number, idioma: string): string {
  return new Intl.DateTimeFormat(idioma, {
    day: "2-digit",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(milissegundos));
}

/// Duração de comando: abaixo de um segundo o valor cru em milissegundos é mais
/// útil que "0,0 s".
export function duracao(ms: number, idioma: string): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${numero(ms / 1000, idioma, 1)} s`;
}

/// Uma linha de medida: o número cru vem do Rust e é formatado aqui, para que
/// "31,9 GiB" em português seja "31.9 GiB" em inglês.
export function medida(linha: VistaPar, idioma: string): string {
  if (linha.numero === undefined) return linha.valor;
  const valor = numero(linha.numero, idioma, 1);
  return linha.unidade === undefined ? valor : `${valor} ${linha.unidade}`;
}

/// As palavras do veredito de alojamento. Uma só versão porque o gerenciador de
/// modelos e a tela de memória mostram a mesma conta — duas formulações do mesmo
/// número é como uma delas envelhece torto. A variante `Estado` é a dos arquivos
/// híbridos: o estado recorrente das camadas de atenção linear é fixo por
/// sequência e não cabe dentro da palavra "cache" do caso denso.
export function previsao(
  previsto: Alojamento,
  traduzir: Traduzir,
  idioma: string,
): string {
  return previsto.tipo === "inteira"
    ? traduzir(
        previsto.estado > 0 ? "modelos.placaInteiraEstado" : "modelos.placaInteira",
        {
          pesos: bytes(previsto.pesos, idioma),
          kv: bytes(previsto.kv, idioma),
          estado: bytes(previsto.estado, idioma),
        },
      )
    : previsto.tipo === "dividida"
      ? traduzir("modelos.placaDividida", {
          camadas: inteiro(previsto.camadas, idioma),
          total: inteiro(previsto.total, idioma),
          emRam: bytes(previsto.emRam, idioma),
        })
      : traduzir(
          previsto.estado > 0 ? "modelos.placaSistemaEstado" : "modelos.placaSistema",
          {
            pesos: bytes(previsto.pesos, idioma),
            kv: bytes(previsto.kv, idioma),
            estado: bytes(previsto.estado, idioma),
          },
        );
}
