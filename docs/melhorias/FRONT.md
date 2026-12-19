# FRONT — interface (lote de melhorias)

Frente FRONT. Arquivos exclusivos tocados: `src/App.tsx`, `src/components/Chats.tsx`,
`src/lib/api.ts`, `src/components/GrafoNeural.tsx`, `src/components/MemoriaDialog.tsx`,
`src/components/VozDialog.tsx`, `src/components/ServerDialog.tsx`. Nenhum locale,
nenhum `.rs`, nenhum outro componente foi editado.

As linhas abaixo foram re-derivadas na passagem de 2026-11-20, depois das frentes
FRONT2/FRONT3 e da leva de contratos, que mexeram o `App.tsx` e os dialogs por
dentro. Cada âncora é lida no arquivo de hoje (`grep -n` do símbolo citado), não
copiada desta página.

## Verificação

- **Sem test runner no projeto.** `package.json` só tem `dev`/`build`/`preview`/`tauri`
  (sem vitest/jest/testing-library). Conforme o brief, NÃO adicionei runner. A
  verificação foi por leitura cuidadosa do fluxo real + type-check.
- **`npx tsc --noEmit` (raiz `C:/Aether AI`) → EXIT=0**, sem erros. Comando rodado
  depois de todas as edições; read-only, não escreve dist, não interfere nos agents Rust.
- O gate central (`cargo test --lib` + `npm run build`) NÃO foi rodado por esta frente
  (regra do lote). Nada aqui é dado como pronto sem o gate verde do maintainer.
- `git diff --stat` confirma que só os 7 arquivos da frente mudaram no frontend; os
  `.rs` modificados na árvore pertencem às frentes GATE/SEC paralelas.

## Mudanças (arquivo:linha, por quê, como verifiquei)

### F1 [HIGH] Troca de conversa no meio do turno corrompe história alheia
- `src/components/Chats.tsx:138` era o botão `chats-abrir`, e ele ganhou
  `disabled={ocupado}` naquela passagem. Na árvore de hoje a proteção saiu do botão e
  entrou no handler: `chats-abrir` é a `src/components/Chats.tsx:143`, sem `disabled`; o
  contrato do arquivo foi reescrito (`:10`: "Alterações destrutivas e criação aguardam o
  fim do turno; a navegação não") e `ocupado` só segura os dois destrutivos que restam —
  `:223` (apagar) e `:243` (limpar). `chats-nova` (`:86-90`) também não tem `disabled`:
  quem espera é `novaConversa` (`src/App.tsx:1148`).
- `src/App.tsx:1199` — `abrirConversa` tem guarda própria antes de qualquer efeito: a
  guarda é `emCurso` (`:1203-1207`, `talking || parando.current ||
  submissaoPendente.current !== null || turnoEmCurso.current !== null`) e, com qualquer
  termo ligado, a troca toma o ramo de leitura (`:1208-1230`), que não escreve `submissao`
  nem `turnoEmCurso` — isso só acontece no ramo livre (`:1232-1238`). Cobre quem chamar o
  handler direto (a guarda não depende só do botão). O `if (talking) return;` daquela
  passagem cresceu para estes quatro termos; `talking` continua lido do closure do render
  (`:1255`) e `aoAbrir` é hoje `useCallback` com `[abrirConversa]` (`:2016-2021`), então
  não há closure velho.
- **Por quê:** o handler de chat-event (`App.tsx:670-848`) anexa cada delta ao
  "último turno assistant" do buffer vivo. `abrirConversa` substitui a lista `turns` com
  `setTurns` (`App.tsx:1253`); trocar no meio do turno faria o handler escrever na história de
  OUTRA conversa. O núcleo já recusa a troca com o motor ocupado.
- **Verificação:** leitura do fluxo `ocupado={talking || calling}` (`App.tsx:2249`) →
  Chats; `talking` ligado no topo de `submitQuery` (`App.tsx:1781-1811`) e desligado no
  `finally` (`App.tsx:1834`). A guarda usa `talking` (não `calling`): só o turno de chat emite
  deltas para `turns`; uma chamada direta de ferramenta (`calling`) não anexa ao
  histórico, então a troca nesse caso é honrada pelo núcleo. tsc OK.

### F2 [MED] Edição otimista da política corre contra a resposta do núcleo
- `src/components/GrafoNeural.tsx:421` — novo `const pedido = useRef(0)`, contador
  monotônico compartilhado por `carregar` e `gravar`.
- `carregar` (`src/components/GrafoNeural.tsx:423-437`) e `gravar` (`:465-482`) recebem `const token = ++pedido.current`
  no início (síncrono, antes do primeiro await) e só escrevem `base`/`erro` se
  `token === pedido.current` depois do await — tanto no sucesso quanto no catch.
- **Por quê:** `alternar`/`todos` fazem `setBase(novo)` otimista e depois `gravar`;
  a resposta `setBase(estado)` de um pedido mais antigo podia chegar fora de ordem
  e sobrescrever o estado otimista mais novo, divergindo da allowlist que o núcleo
  cobra. Compartilhar o contador entre releitura e escrita também impede que um
  `carregar` (mount/idioma/sinal) atropele um gesto mais novo. No catch, `void carregar()`
  incrementa o token de novo: a releitura do estado real substitui a escrita que falhou.
- **Verificação:** leitura de `gravar`/`carregar`/`alternar`/`todos`/`cortarPasta`.
  O corpo de `gravar` roda síncrono até o primeiro await quando chamado via `void gravar(...)`,
  então o token é atribuído antes de qualquer resposta poder chegar. Dependências dos
  `useCallback` inalteradas (`carregar: []`, `gravar: [carregar, onChange]`); o ref é
  estável. tsc OK.

### F3 [MED] `refresh()` sem guarda de ordem atropela estado mais novo
- `src/App.tsx:387` — novo `const refreshPedido = useRef(0)`.
- `refresh` (`src/App.tsx:389-461`) recebe `const token = ++refreshPedido.current`; depois do
  `Promise.all` (`:396`) e no catch (`:451`) só aplica o snapshot se o token ainda é
  o último.
- **Por quê:** todo evento MCP (`App.tsx:943`), todo lagged (`:942`) e todo fim de
  turno (`:1961`) dispara `refresh()` concorrente. Um `Promise.all` mais antigo e mais
  lento podia sobrescrever `pending`/`connected`/`chats`/`capabilities` mais novos.
  A guarda no catch evita que a falha de um pedido já superado acenda a faixa de erro
  quando um refresh mais novo teve sucesso.
- **Verificação:** leitura de todos os chamadores (`void refresh()` e `await refresh()`,
  inclusive `RuntimeDialog onChange={refresh}` — `App.tsx:2629`). Todos passam pela
  mesma função guardada. `useCallback([])` inalterado (`App.tsx:461`); ref estável. tsc OK.

### F4 [MED] `message()` mostrava `"{}"` para um `Error`
- `src/lib/api.ts:524-530` — trata `string`, depois `Error` (`error.message`), depois
  o fallback `JSON.stringify(error)` para as outras formas.
- **Por quê:** `JSON.stringify(new Error(...))` devolve `"{}"`, exibido verbatim em
  toda faixa de falha. A mensagem real do `Error` é o que a pessoa precisa ler.
- **Verificação:** `error instanceof Error` narrow `unknown` para `Error`, `.message`
  é `string` — sem `any`, sem non-null assertion. Ramo string e fallback preservados.
  tsc OK.

### F5 [MED] Rejeições de invoke engolidas nos dialogs
- `src/components/MemoriaDialog.tsx:354` — `onCancelar` agora
  `void agir(() => api.modelDownloadCancel(modelo.id))`, igual a `onBaixar`/`onUsar`/`onExcluir`
  (`:353`, `:355`, `:356`).
- `src/components/MemoriaDialog.tsx:422` — parar varredura agora
  `aoCancelar={() => void agir(() => api.ragIndexarCancelar())}`, no `BarraDeTrabalho`
  que a frente FRONT3 extraiu; o `void agir` é o mesmo de antes da extração.
- `src/components/VozDialog.tsx:128-135` — nova `async function parar()` com
  `setErro(null)` + try/catch `setErro(message(cause))`, espelhando `prever`/`baixar`/
  `cancela`/`apagar`; botão em `:194` passa a `onClick={() => void parar()}`.
- **Por quê:** `void api.…()` sem catch gerava unhandled rejection e nenhum estado de
  erro. `agir` (MemoriaDialog) já faz `setOcupada`/try-catch/`ler`/`onChange`; VozDialog
  usa o padrão try-catch por ação. Uma falha agora aparece na faixa de erro existente.
- **Verificação:** leitura de `agir` (`src/components/MemoriaDialog.tsx:216-228`) e das funções irmãs de
  VozDialog. Nenhuma string nova; o caminho de erro já existe. tsc OK.

### F6 [MED] Cancelar instalação mapeava falha real para "nada para cancelar"
- `src/components/ServerDialog.tsx:267-278` — `cancelar` troca
  `await api.mcpInstallCancel(...).catch(() => false)` por try/catch: `false` legítimo
  do núcleo → `t("servidores.nadaParaCancelar", { nome })`; rejeição →
  `setErro(message(cause))`.
- **Por quê:** `.catch(() => false)` transformava qualquer falha real num falso
  "não há nada em curso". Agora a rejeição mostra o motivo real e o `false` genuíno
  continua com a mensagem própria.
- **Verificação:** leitura do handler e do padrão `agir`/`alternar` do mesmo arquivo
  (try/catch com `setErro(message(cause))`). `message` já importado. tsc OK.

## i18n

**Nenhuma chave nova.** Todas as correções reutilizam o caminho de erro existente
(`message(cause)` → faixa de erro) e chaves já presentes:
`servidores.nadaParaCancelar` (`locales/pt-BR.json:278`), `conversas.abrir`,
`memoria.parar`, `voz.pararFala`. Nenhum locale foi editado (arquivo compartilhado).

## Follow-ups: o que esta passagem deixou, e onde cada um está hoje (lido 2026-11-20)

- **Prosa na UI (F7) — fechado nesta passagem: saiu a prosa e saiu o que ela
  usava.** `servidores.catalogoNota` foi cortada dos dois JSON ao mesmo tempo
  (`locales/pt-BR.json` e `locales/en-US.json`, mesma linha `:194` antes do corte)
  e `.sheet-hint` saiu de `src/styles.css` — as duas ausências medidas antes do
  corte: `grep -rn "sheet-hint" src` devolvia só a regra do próprio CSS, e
  `grep -rn catalogoNota src src-tauri/src` devolvia zero linhas. Paridade
  conferida depois: `todos_os_idiomas_tem_exatamente_as_mesmas_chaves` (`src-tauri/src/idiomas.rs:196`)
  verde, e o total achatado passou de 1007 para **1006 chaves de cada lado**. Os
  `sheet-note` de estado vazio continuam legítimos e intocados: `App.tsx:2324` é
  "carregando" e `App.tsx:2393-2397` escolhe entre `app.semServidor` e
  `app.semFerramenta` — estado, não explicação.
- **Marca hardcoded — fechado.** `App.tsx:2268-2273` renderiza `{t("ligacoes.aether")}`
  (`:2264`), pela mesma chave que o hub do grafo usa (`src/components/GrafoNeural.tsx:985`).
- **Tooltip de 0 ms fabricado — fechado.** `src/components/GrafoNeural.tsx:931-934` só monta
  "N ms" quando `typeof pulso.ms === "number"`; sem medição o rótulo diz o que
  existe, não um zero inventado.
- **ResizeObserver ausente — fechado.** `src/components/GrafoNeural.tsx:801`
  (`new ResizeObserver(reenquadrar)`) reenquadra a lente quando a caixa muda; os
  `clientWidth` de `:792` e `:813` deixaram de ser a única fonte do enquadramento.
- **Poda do mapa `requests` — fechado.** A declaração é `src/App.tsx:193` e a poda
  mora no próprio `refresh` (`App.tsx:389`), no recorte de `setRequests` (`App.tsx:428-438`):
  recorta quem não voltou no
  snapshot e devolve o objeto atual quando nenhuma chave saiu, para não reacender
  render. No `refresh` e não no clique porque só ele conhece todas as formas de
  morrer de um pedido (resolvido, expirado, conector derrubado).
- **Exports mortos de `api.ts` — auditado, e resta um caso com dono.** O objeto
  `api` tem 78 métodos e os quatro candidatos desta página saíram: `toolCatalog`,
  `resolveIntent`, `chatHistory` e `connectorTools` não ocorrem em `src` nem em
  `src-tauri/src`. `bancosDescobrir` tem consumidor real: a chamada
  `bancosDescobrir` em `src/components/BancosDialog.tsx:197`. Um ficou: `vozFalar` (`src/lib/api.ts:327`) não é
  chamado pela
  interface, e o comando existe do outro lado (`src-tauri/src/commands.rs:3131`, registrado em
  `src-tauri/src/lib.rs:439`). Cortar o wrapper sem cortar o `pub fn` deixa um comando da
  interface pública sem dono; é frente Rust, com o `commands.rs` sob um único
  escritor — não uma linha a menos no `api.ts`.
- **Componente compartilhado (F16) — fechado.** `src/components/BarraDeTrabalho.tsx`
  traz a barra de Job (`BarraDeTrabalho`, `src/components/BarraDeTrabalho.tsx:43`) e a régua
  (`Regua`, `:139`, com o único `type="range"` do front em `:170`). Seis dialogs consomem a barra:
  `AdaptadoresDialog`, `GeracaoDialog`, `MemoriaDialog`, `ModelManager`,
  `RuntimeDialog`, `VozDialog`.