/// Conversor de unidades: temperatura, comprimento, peso, volume, área, velocidade, tempo, dados.
/// Cada categoria tem suas unidades e fatores de conversão relativos a uma base.

interface Unidade {
  id: string;
  nome: string;
  /// Fator para converter da unidade para a base e vice-versa.
  fator: number;
  /// Offset para conversões não-lineares (temperatura).
  offset?: number;
  sigla: string;
}

interface Categoria {
  id: string;
  nome: string;
  icon: string;
  unidades: Unidade[];
}

export const CATEGORIAS: Categoria[] = [
  {
    id: "temperatura",
    nome: "Temperatura",
    icon: "temperatura",
    unidades: [
      { id: "c", nome: "Celsius", sigla: "°C", fator: 1, offset: 0 },
      { id: "f", nome: "Fahrenheit", sigla: "°F", fator: 5 / 9, offset: -32 },
      { id: "k", nome: "Kelvin", sigla: "K", fator: 1, offset: -273.15 },
    ],
  },
  {
    id: "comprimento",
    nome: "Comprimento",
    icon: "regua",
    unidades: [
      { id: "mm", nome: "Milímetro", sigla: "mm", fator: 0.001 },
      { id: "cm", nome: "Centímetro", sigla: "cm", fator: 0.01 },
      { id: "m", nome: "Metro", sigla: "m", fator: 1 },
      { id: "km", nome: "Quilômetro", sigla: "km", fator: 1000 },
      { id: "in", nome: "Polegada", sigla: "in", fator: 0.0254 },
      { id: "ft", nome: "Pé", sigla: "ft", fator: 0.3048 },
      { id: "yd", nome: "Jarda", sigla: "yd", fator: 0.9144 },
      { id: "mi", nome: "Milha", sigla: "mi", fator: 1609.344 },
    ],
  },
  {
    id: "peso",
    nome: "Peso",
    icon: "peso",
    unidades: [
      { id: "mg", nome: "Miligrama", sigla: "mg", fator: 0.000001 },
      { id: "g", nome: "Grama", sigla: "g", fator: 0.001 },
      { id: "kg", nome: "Quilograma", sigla: "kg", fator: 1 },
      { id: "t", nome: "Tonelada", sigla: "t", fator: 1000 },
      { id: "oz", nome: "Onça", sigla: "oz", fator: 0.0283495 },
      { id: "lb", nome: "Libra", sigla: "lb", fator: 0.453592 },
    ],
  },
  {
    id: "volume",
    nome: "Volume",
    icon: "volume",
    unidades: [
      { id: "ml", nome: "Mililitro", sigla: "mL", fator: 0.001 },
      { id: "l", nome: "Litro", sigla: "L", fator: 1 },
      { id: "m3", nome: "Metro cúbico", sigla: "m³", fator: 1000 },
      { id: "gal", nome: "Galão (US)", sigla: "gal", fator: 3.78541 },
      { id: "cup", nome: "Xícara (US)", sigla: "cup", fator: 0.236588 },
      { id: "floz", nome: "Onça fluida", sigla: "fl oz", fator: 0.0295735 },
    ],
  },
  {
    id: "area",
    nome: "Área",
    icon: "area",
    unidades: [
      { id: "mm2", nome: "mm²", sigla: "mm²", fator: 0.000001 },
      { id: "cm2", nome: "cm²", sigla: "cm²", fator: 0.0001 },
      { id: "m2", nome: "m²", sigla: "m²", fator: 1 },
      { id: "km2", nome: "km²", sigla: "km²", fator: 1000000 },
      { id: "ha", nome: "Hectare", sigla: "ha", fator: 10000 },
      { id: "ft2", nome: "pé²", sigla: "ft²", fator: 0.092903 },
      { id: "ac", nome: "Acre", sigla: "ac", fator: 4046.86 },
    ],
  },
  {
    id: "velocidade",
    nome: "Velocidade",
    icon: "velocidade",
    unidades: [
      { id: "ms", nome: "m/s", sigla: "m/s", fator: 1 },
      { id: "kmh", nome: "km/h", sigla: "km/h", fator: 1 / 3.6 },
      { id: "mph", nome: "mph", sigla: "mph", fator: 0.44704 },
      { id: "kn", nome: "Nó", sigla: "kn", fator: 0.514444 },
    ],
  },
  {
    id: "tempo",
    nome: "Tempo",
    icon: "relogio",
    unidades: [
      { id: "ms", nome: "Milissegundo", sigla: "ms", fator: 0.001 },
      { id: "s", nome: "Segundo", sigla: "s", fator: 1 },
      { id: "min", nome: "Minuto", sigla: "min", fator: 60 },
      { id: "h", nome: "Hora", sigla: "h", fator: 3600 },
      { id: "d", nome: "Dia", sigla: "d", fator: 86400 },
    ],
  },
  {
    id: "dados",
    nome: "Dados",
    icon: "disco",
    unidades: [
      { id: "b", nome: "Byte", sigla: "B", fator: 1 },
      { id: "kb", nome: "Kilobyte", sigla: "KB", fator: 1024 },
      { id: "mb", nome: "Megabyte", sigla: "MB", fator: 1048576 },
      { id: "gb", nome: "Gigabyte", sigla: "GB", fator: 1073741824 },
      { id: "tb", nome: "Terabyte", sigla: "TB", fator: 1099511627776 },
    ],
  },
];

export function converter(valor: number, deId: string, paraId: string, categoriaId: string): number | null {
  const cat = CATEGORIAS.find((c) => c.id === categoriaId);
  if (!cat) return null;
  const de = cat.unidades.find((u) => u.id === deId);
  const para = cat.unidades.find((u) => u.id === paraId);
  if (!de || !para) return null;

  if (cat.id === "temperatura") {
    const celsius = (valor + (de.offset ?? 0)) * de.fator;
    return celsius / para.fator - (para.offset ?? 0);
  }

  const base = valor * de.fator;
  return base / para.fator;
}
