import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
  },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    rolldownOptions: {
      output: {
        /// O que dá para tirar do caminho da abertura já saiu: os dialogs, a tela
        /// do grafo, o parser de markdown (via `import()` em
        /// `src/components/MarkdownParser.tsx`) e — desde este lote — as tabelas de
        /// idioma, que `src/lib/idiomas.ts` agora carrega por `import.meta.glob`
        /// NÃO-eager: cada JSON vira um chunk assíncrono, só o idioma ativo (e a
        /// referência) são baixados antes do mount em `src/main.tsx`, e o resto
        /// chega quando o `IdiomaDialog` abre. O que resta no chunk inicial é
        /// react-dom e o esqueleto da aplicação.
        /// Agrupar por biblioteca não baixa menos bytes; corta o caminho inicial
        /// em arquivos que o WebView lê em paralelo e que não se invalidam juntos
        /// a cada mudança de tela. A `priority` é o que decide, e a ordem abaixo é
        /// de dependência, não de generalidade: `react` precisa vencer `markdown`
        /// porque, se o grupo do markdown ganhar, o rolldown estaciona
        /// `react/index.js` e o `react/jsx-runtime.js` dentro do chunk do markdown
        /// — e como a entrada usa React, ela fica obrigada a importar aquele chunk
        /// estaticamente, que é exatamente como os 172 kB do parser voltavam para
        /// o `modulepreload` do `index.html` mesmo pedidos por `import()`. O
        /// `vendor` continua por baixo dos dois: sem isto ele engoliria react e o
        /// markdown antes deles.
        codeSplitting: {
          groups: [
            {
              name: "gramaticas",
              priority: 7,
              /// Cada `lang-*`, cada `legacy-modes/mode/*` e o lezer do próprio
              /// idioma só são chamados quando um arquivo daquela extensão abre:
              /// `src/components/EditorDeCodigo.tsx` monta a gramática por
              /// `import()`. Agrupar tudo aqui deixa o núcleo do editor à parte, e
              /// o Python não pesa num projeto Rust.
              test: (id) =>
                /[\\/]@codemirror[\\/](lang-|legacy-modes[\\/])/.test(id) ||
                (/[\\/]@lezer[\\/]/.test(id) &&
                  !/[\\/]@lezer[\\/](common|highlight)[\\/]/.test(id)),
              maxSize: 90_000,
            },
            {
              name: "editor",
              priority: 5,
              /// CodeMirror, o xterm e o resto do editor só existem na IDE,
              /// que é um `import()` atrasado. Sem este grupo eles caem no
              /// `vendor`, que a entrada já importa — e abrir o app passava a
              /// custar um megabyte de coisa que a pessoa talvez nunca use.
              /// Os pacotes de apoio entram junto porque nada mais os alcança.
              test: /[\\/](@codemirror|@lezer|@xterm|w3c-keyname|style-mod|crelt)[\\/]/,
            },
            {
              name: "react",
              priority: 4,
              test: /[\\/](react|react-dom|scheduler)[\\/]/,
            },
            {
              name: "markdown",
              priority: 3,
              test: (id) =>
                /[\\/](react-markdown|remark-gfm|micromark[^\\/]*|mdast[^\\/]*|hast[^\\/]*|unist[^\\/]*|vfile[^\\/]*)[\\/]/.test(
                  id,
                ),
            },
            {
              name: "vendor",
              priority: 2,
              test: /[\\/]node_modules[\\/]/,
            },
          ],
        },
      },
    },
  },
});
