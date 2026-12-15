import { createContext } from "react";

/// Abre um caminho na IDE, como diff quando o git o vê mudado. `null` fora da
/// árvore que o `App` provê: o cartão então não mostra o botão.
export const AbrirNaIde = createContext<((caminho: string) => void) | null>(null);
