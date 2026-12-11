import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ProvedorIdioma } from "./lib/i18n";
import { CHAVE_GUARDADO, preparar } from "./lib/idiomas";
import "./styles.css";

/// O mapa de mensagens do idioma ativo (e a referência) precisa estar cheio
/// ANTES do primeiro render: trocar o eager por `import()` dinâmico deixaria a
/// tela montar com todas as chaves cruas por um frame. `preparar` resolve o
/// idioma, baixa só ele e a referência, e devolve o id para o provedor nascer
/// já com texto. Nenhum flash, nenhuma tabela de idioma no chunk de entrada.
async function iniciar(): Promise<void> {
  const raiz = document.getElementById("root");
  if (raiz === null) return;
  const idioma = await preparar(localStorage.getItem(CHAVE_GUARDADO));
  ReactDOM.createRoot(raiz).render(
    <React.StrictMode>
      <ProvedorIdioma idiomaInicial={idioma}>
        <App />
      </ProvedorIdioma>
    </React.StrictMode>,
  );
}

void iniciar();
