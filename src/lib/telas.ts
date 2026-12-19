/// Cada tela de ajuste do app. O menu é a única porta: quem abre o sheet e
/// guarda o estado continua sendo App.tsx, que só recebe o nome da tela.
export type TelaAjuste =
  | "modelos"
  | "runtime"
  | "geracao"
  | "ajuste"
  | "canais"
  | "servidores"
  | "ferramentas"
  | "bancos"
  | "rede"
  | "pastas"
  | "memoria"
  | "base"
  | "voz"
  | "idioma"
  | "agenda"
  | "acoes"
  | "agentes"
  | "bancada";

/// Uma linha do menu: a tela, o rótulo dela e o desenho. Um Record fechado sobre
/// `TelaAjuste` em App.tsx é o que garante que toda tela desta união tem mão que
/// a abra — falta uma e a compilação para.
export interface Tela {
  tela: TelaAjuste;
  chave: string;
  icon: string;
}

/// As seções do menu, na ordem em que aparecem.
export const SECOES: { chave: string; itens: Tela[] }[] = [
  {
    chave: "menu.motor",
    itens: [
      { tela: "modelos", chave: "modelos.titulo", icon: "cube" },
      { tela: "runtime", chave: "runtime.titulo", icon: "cpu" },
      { tela: "geracao", chave: "geracao.titulo", icon: "escalas" },
      { tela: "ajuste", chave: "adaptadores.titulo", icon: "camadas" },
    ],
  },
  {
    chave: "menu.conexoes",
    itens: [
      { tela: "canais", chave: "canais.titulo", icon: "porta" },
      { tela: "servidores", chave: "servidores.titulo", icon: "plug" },
      { tela: "ferramentas", chave: "ferramentas.titulo", icon: "ferramenta" },
      { tela: "bancos", chave: "bancos.titulo", icon: "banco" },
      { tela: "rede", chave: "rede.titulo", icon: "globe" },
    ],
  },
  {
    chave: "menu.local",
    itens: [
      { tela: "pastas", chave: "pastas.titulo", icon: "folder" },
      { tela: "memoria", chave: "memoria.titulo", icon: "memoria" },
      { tela: "base", chave: "base.titulo", icon: "file" },
      { tela: "voz", chave: "voz.titulo", icon: "wave" },
    ],
  },
  {
    chave: "menu.sistema",
    itens: [
      { tela: "idioma", chave: "idioma.titulo", icon: "globe" },
      { tela: "agenda", chave: "agenda.titulo", icon: "clock" },
      { tela: "acoes", chave: "registro.titulo", icon: "shield" },
      { tela: "agentes", chave: "agentes.titulo", icon: "nodes" },
      { tela: "bancada", chave: "bancada.titulo", icon: "bancada" },
    ],
  },
];

/// As telas em fila, sem as seções: é daqui que a folha do `/` nasce. Copiar a
/// lista ao lado do menu era a segunda maneira de esquecer a tela que acabou de
/// nascer — `rede` abriu porta no menu e continuou invisível na barra.
export const TELAS: Tela[] = SECOES.flatMap((secao) => secao.itens);
