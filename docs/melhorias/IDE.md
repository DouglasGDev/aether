# IDE — o assistente com o projeto aberto na frente (tarefas 19 a 27, o editor de 32 e 33 e as gramáticas de 39)

Frente deflagrada pelo pedido do dono: «por ultimo deposi que ficar tudo pronto,
transforme o nosso numa ide de fato, pegue como base, pegue tudo que precisa pra uma ide e
coloque no nosso https://github.com/vastsa/pi-desktop, enfim adapte tanto que nosso
assitente seja completo...». A palavra que manda é **adaptar**: a conversa não foi para
dentro de uma aba da IDE, a IDE é que entrou como um palco do aplicativo e deixou a barra
de pedido e o histórico ao lado ([`App.tsx:269`](file:///C:/Aether%20AI/src/App.tsx#L269),
`:2273-2277`).

O segundo pedido da mesma frente apertou o critério: «o editor tem que ser editor... se
comportar como vs code, cursor e assim vai, mas mais completo». Ele veio apontando o
pi-desktop de novo, e o censo da §1 continua valendo — aquele repositório não tem editor
para ser copiado. O que mudou foi a régua: um buffer de texto com números de linha não é um
editor, então as tarefas 32 e 33 entraram para a tela o que VS Code e Cursor fazem e o
referencial não tem — seleção múltipla e os atalhos dele no arquivo
([`EditorDeCodigo.tsx`](file:///C:/Aether%20AI/src/components/EditorDeCodigo.tsx)), e o diff
do git como aba de duas colunas com as duas bases nomeadas mais as insígnias A/M/D/R/? na
árvore ([`DiffDeCodigo.tsx`](file:///C:/Aether%20AI/src/components/DiffDeCodigo.tsx), §6).
Nada de código dos dois referenciais entrou na árvore: o openbot é PolyForm Noncommercial, e
o que se aproveitou dele foram as ideias de multipessoas, que moram em outra frente.

O censo do que esta árvore tem hoje: `src-tauri/src/ide/` são **3.474 linhas** em sete
arquivos (`arvore.rs` 889, `busca.rs` 555, `git.rs` 767, `terminal.rs` 392,
`problemas.rs` 493, `projeto.rs` 314, `mod.rs` 64), **75 testes**; a tela nova são
**3.038 linhas** em onze arquivos (`Ide.tsx` 889, `PainelGit.tsx` 305,
`ArvoreDeArquivos.tsx` 372, `EditorDeCodigo.tsx` 297, `PainelDeBusca.tsx` 265,
`DiffDeCodigo.tsx` 265, `PainelDeTerminal.tsx` 212, `PainelDeProblemas.tsx` 208,
`SeletorDeArquivos.tsx` 121, `lib/gramaticas.ts` 88, `lib/caminhos.ts` 16).
Tocados por fora: `commands.rs` (as 25 portas em `:3341-3743`), `lib.rs`
(`:302-326` registro, `:53-55` estado, `:473` encerramento), `App.tsx`, `src/lib/api.ts`
(`:162-213`), `src/lib/types.ts` (`:1501-1720`), `src/styles.css` (o bloco
`7372`→`8847` = 1.476 linhas, mais `.stage--ide` em `:4583-4595`), `vite.config.ts`
(`:36-79`), `package.json` (`:8` o gate, `:25` a dependência do diff) e os dois
`locales/*.json` (98 chaves no bloco `ide`, 110 folhas contando os grupos aninhados,
`app.ide` à parte).

Nenhuma dependência de peso entrou sem medida: `@codemirror/*` — nove pacotes de gramática
(`src/lib/gramaticas.ts:32-58`), `state`, `view`, `commands`, `language`, `search`,
`autocomplete` e, desde a aba de diff, `@codemirror/merge ^6.13.0` declarado em
`package.json:25` — e `@xterm/*` no front; no Rust, `portable-pty = "0.9.0"`
(`Cargo.toml:106`) e `regex = "1"` (`:68`) declarado em vez de herdado de transitivo. Nada
de Monaco, nada de LSP, nada de tree-sitter. ~~Nada de `notify` tampoco: a vigia do disco não
existe (§14).~~ Corrigido por leitura em 2026-12-14: `notify = 6.1` está em
`src-tauri/Cargo.toml:79` e a vigia mora em `src-tauri/src/ide/vigia.rs` (1.202 linhas), com o
evento `ide-vigia` ouvido pela tela (§16). E `@codemirror/lint` não está no manifesto — ele só aparece em `node_modules`
como transitivo do `autocomplete`, o que quer dizer que diagnóstico inline ainda é um
`import()` que a casa não pode fazer sem declarar antes.

## 1. O que o referencial tem, e o que ele não tem

O censo foi lido no clone de `scratch/ref/pi-desktop` (v0.25.0-beta.4, 0.25.0 no
manifesto), não no prospeto da página. `apps/desktop/package.json` traz como dependências
de execução **três** pacotes: `@picovoice/pvrecorder-node`, `transcribe-cpp` e
`electron-updater`; o resto é workspace interno, React 19, Tailwind 4, Electron 43. Não há
`monaco`, `codemirror`, `@xterm` nem tree-sitter em manifesto algum do repositório — o
único `node-pty` (1.1.0) está em `apps/pi-host`, que é o executor de comandos do agente,
não uma janela de terminal. `apps/desktop/src/features/` são 15 pastas: app, chat,
computer-use, goals, lan-webui, modes, plugin-pages, plugins, projects, scheduled,
sessions, settings, startup, updates, voice, worktree — **nenhuma de edição**.

Ou seja: o que o dono apontou como base é um **workspace de agentes** com o código do lado
de fora, e a parte de IDE do pedido não existia lá para ser copiada. O que foi aproveitado
dele é a forma — §9. O que a IDE em si é veio do piso conhecido de qualquer editor
(árvore, abas, busca, terminal, git, diagnósticos) escrito do zero sobre o nosso próprio
núcleo, porque o nosso núcleo é o que já continha o disco, o segredo e o gate.

## 2. Uma porta de disco, a mesma do agente

Nenhum comando da IDE fala com `std::fs` por conta própria: todo caminho passa por
[`Pastas::resolver`](file:///C:/Aether%20AI/src-tauri/src/local/pastas.rs#L146)
(`pastas.rs:146`), o mesmo portão das ferramentas do assistente, e a pasta só entra na
lista quando alguém a concede por [`Pastas::conceder`](file:///C:/Aether%20AI/src-tauri/src/local/pastas.rs#L95)
(`pastas.rs:95`) — que é o que `ide_abrir` faz (`commands.rs:3362`). Abrir um projeto na
IDE é o ato de conceder aquela pasta; nada mais na máquina fica alcançável pela tela.

Toda escrita vai por [`arquivos::escrever_atomico`](file:///C:/Aether%20AI/src-tauri/src/local/arquivos.rs#L540)
(`arquivos.rs:540`), chamado em `arvore.rs:255` (gravar), `arvore.rs:304` (criar) e
`busca.rs:329` (substituir). É a mesma mão que o agente usa, o que quer dizer duas coisas
concretas: um arquivo meio escrito não sobrevive a uma queda, e a substituição global da
busca não é um caminho de gravação à parte que pudesse ter esquecido uma das regras.

E o cache de leitura acompanha: `escrever_atomico` chama
[`descartar_texto`](file:///C:/Aether%20AI/src-tauri/src/local/arquivos.rs#L463)
(`arquivos.rs:463`, ligado em `:579`) no fim de cada gravação, e `renomear`/`apagar` da
árvore chamam `descartar_textos_sob` (`arvore.rs:359-360`, `:395`) — um caminho morto no
cache da busca devolveria linha de arquivo que não existe mais.

## 3. A árvore, e o que ela se recusa a ler

`filhos` (`arvore.rs:98`) monta um nível por chamada, com `LIMITE_NOS` = 2.000
(`arvore.rs:45`) — a raiz de um monorepo não vira um payload de dez megabytes — e
`eh_ignorada` (`arvore.rs:80`) tira `node_modules`, `.git`, `target`, `dist` e companhia
**por nome**, não por lista fixa de caminhos: `node_modules` dentro de um subpacote é
barulho do mesmo jeito. O sinal `mostrar_ignoradas` devolve o barulho com a marca visível,
que é o que M-I3 mede (§10).

`ler` (`arvore.rs:179`) recusa o que não cabe: `TETO_DE_ABERTURA` = 4 MiB
(`arvore.rs:49`). Um `package-lock.json` de 127 kB abre; um dump de 2 GB não abre, e a tela
recebe o motivo em vez de um editor girando. E devolve `somenteLeitura`: o projeto de onde o
aplicativo roda abre para leitura (`arvore.rs:829`), porque o editor que esta frente abriu
não é licença para o assistente reescrever a própria fonte.

`carimbo` (`arvore.rs:550`) devolve o `mtime`-em-milissegundos do arquivo, e é por ele que
a IDE sabe que alguém de fora mexeu: as abas sujas e as em conflito saem contadas na barra
(`Ide.tsx:501`, `:848`), e o dono vê o disco contradizendo a tela em vez de perder a edição
por cima.

## 4. A busca é do projeto, não do modelo

`compilar` (`busca.rs:124`) aceita literal ou regex com um ligador que recusa padrão
inválido antes de varrer qualquer arquivo. `procurar` (`busca.rs:216`) percorre com
`PROFUNDIDADE_MAXIMA` = 24 (`busca.rs:39`), `LIMITE_ARQUIVOS` = 20.000 (`:33`),
`TETO_DE_LEITURA` = 2 MiB por arquivo (`:36`), `LIMITE_POR_ARQUIVO` = 200 trechos (`:31`)
e `LIMITE_TRECHOS` = 2.000 no total (`:28`), com `truncado` dito na cara do resultado. Cada
trecho traz `coluna` e `largura` do achado — é isso que permite ao clique colocar o cursor
**na coluna do termo**, e não na linha genérica.

`ocorrencias` (`busca.rs:101`) conta as vistas e não as devolvidas, e `varridos`
(`busca.rs:105`) diz quantos arquivos a varredura abriu: sem ele «zero achados» não separa
um projeto limpo de uma busca que não conseguiu ler nada. A linha de contagem da tela mostra
ocorrências, arquivos, segundos e o aviso de corte (`PainelDeBusca.tsx:197-204`); os dois
números de honestidade ficam no payload e o `varridos` é segurado por
`a_busca_devolve_a_linha_a_coluna_e_a_contagem_de_ocorrencias` (`busca.rs:375`).

`previa` (`busca.rs:136`) corta em `LARGURA_DA_PREVIA` = 400 caracteres com `…` — medida
por M-I2. `substituir` (`busca.rs:291`) escreve pelo `escrever_atomico` da §2 e devolve
`Troca` com arquivos tocados e estouros de limite, nunca um «feito» seco.

`procurar_nomes` (`arvore.rs:473`) é o que o `Ctrl+P` usa (`SeletorDeArquivos.tsx:35`,
montado em `Ide.tsx:856`, atalho em `Ide.tsx:471`). Busca por nome é outra pergunta que
busca por conteúdo, e as duas têm tetos próprios.

## 5. O terminal é uma casca de verdade

`casca` (`terminal.rs:75`) recebe duas funções — `procura_nome` e `variavel` — em vez de
ler o ambiente ele mesmo, e é por isso que a escolha é testável: procura `pwsh.exe`/`pwsh`,
depois `$COMSPEC`, depois `powershell.exe`, depois `cmd.exe` (M-I5 arranca o primeiro
degrau e o teste `casca_escolhe_o_powershell_moderno` vai ao vermelho).

As sessões vivem num mapa `Sessoes` criado vazio em `mapa_vazio` (`terminal.rs:61`) e
registrado no estado do aplicativo (`lib.rs:55`). `abrir` (`terminal.rs:126`) usa
`portable-pty` com ConPTY no Windows; `escrever` (`:239`) e `redimensionar` (`:251`) são o
que o xterm chama quando a pessoa digita ou arrasta a divisória; `fechar` (`:270`),
`listar` (`:283`) e `encerrar_tudo` (`:294`) fecham a porta. `encerrar_tudo` é chamado no
evento de saída da janela (`lib.rs:473`): fechar o aplicativo não deixa cascas órfãs na
máquina do dono.

Os bytes andam **em base64** nos dois sentidos — `paraB64`/`deB64` em
`PainelDeTerminal.tsx:15-26`, sobre o evento `ide-terminal` (`api.ts:198-199`):
uma sequência ANSI ou um UTF-8 de três bytes cortado no meio do chunk é o terminal
desenhando lixo, e não há sanitização na tela que conserte isso depois.

## 6. O git é a CLI do sistema, com um vocabulário fechado

`executar` (`git.rs:83`) chama o `git` instalado — sem shell, com stdin fechado — então o
`.gitconfig`, o credential helper e os hooks da pessoa continuam valendo, e nada de
reimplementar autenticação. `estado` (`git.rs:218`) lê
`status --porcelain=v1 -z --branch --untracked-files=all` (`git.rs:234`), e `ler_porcelain`
(`git.rs:114`) entende o par de códigos e a renomeação com o caminho velho logo depois do
novo: `-z` é a única forma de um caminho com espaço ou aspas sair inteiro, e o
`-c core.quotepath=false` que `executar` acrescenta (`git.rs:89`) é o que faz um acento
chegar escrito na lista em vez de `\303\251`. `ler_ramos` (`git.rs:158`) lê o bloco
`# branch.*`.

`agir` (`git.rs:466`) recebe um `Acao` fechado — a tela escolhe um verbo, o Rust monta o
argv; nenhuma string do usuário vira argumento. `dentro_do_projeto` (`git.rs:486`) é o que
impede um caminho de fora da raiz de ser levado ao `git`. `original` (`git.rs:360`) é a única
porta de leitura de blob e recusa caminho que começa com traço antes de chamar o git
(`git.rs:361`, medido por `caminho_que_parece_opção_não_rola`, `git.rs:558`).

`contar_linhas` (`git.rs:394`) deixa `+++`/`---` **fora** da conta (`git.rs:398-400`). É a
regra que a tela precisa respeitar na mesma direção: `classeDaLinha`
([`DiffDeCodigo.tsx:48-54`](file:///C:/Aether%20AI/src/components/DiffDeCodigo.tsx#L48))
pinta os dois cabeçalhos como `linha-neutra`. Este era um dos dois defeitos que a janela real
pegou (§11): o diff aparecia com uma verde e uma vermelha que nenhum contador anunciava. M-I1
prova que os três testes da regra estão acordados.

### 6.1 A aba de diff, e a base que cada coluna mostra

`estado` marca cada linha com a origem — `I` no índice, `W` no trabalho, `?` no nunca visto —
e a linha da lista não abre texto pintado à mão: `abrirDiff` (`Ide.tsx:348`) pede os dois
lados e monta uma aba `diff:<caminho>:<base>` (`Ide.tsx:353`). A regra é uma só, e ela é a
razão de existir da coluna da esquerda:

| linha | o diff que o git contou | coluna esquerda | coluna direita |
| --- | --- | --- | --- |
| suja (`origem W`) | `git diff` — índice contra trabalho | o índice (`":caminho"`) | o arquivo no disco |
| encenada (`origem I`) | `git diff --cached` — cabeça contra índice | a cabeça (`"HEAD:caminho"`) | o índice |
| nova (`origem ?`) | `git diff` não diz nada: `novo_como_diff` (`git.rs:372`, chamado em `git.rs:297`) fabrica o `@@ -0,0 +1,n @@` | vazia, e dito | o disco |

`Base` está em `git.rs:351`, `Original { presente, binario }` em `git.rs:317`, e `ler_show`
(`git.rs:329`) separa as três respostas de um `git show`: saiu texto, não havia nada, ou
saíram bytes com `\0`. Inverter os dois prefixos é o erro que nenhum par de contagem denuncia
— a coluna da esquerda continuaria plausível —, por isso ele está segurado por asserção
nominal em `git_real_roda_e_a_tela_lê_o_que_ele_fez` (`git.rs:741-756`): encenado um `2`
sobre um `1` commitado, `Indice` responde `2\n` e `Cabeca` continua respondendo `1\n`. M-I7
(§10) troca os dois e é exatamente aí que a suíte vai ao vermelho.

A porta é uma por base: `git_original` (`commands.rs:3663`, registrado em `lib.rs:323`),
`api.gitOriginal(caminho, base)` (`api.ts:206`) e
`BaseDoOriginal = "cabeca" | "indice"` (`types.ts:1684`). Do lado da tela, `lerDiff`
(`Ide.tsx:308-343`) pede base, diff e arquivo em paralelo: o carimbo e o `somenteLeitura`
vêm do `arquivo_abrir` da §2 e da §3, o `binario` vem do `show`, e o texto que não tem linhas
a desenhar — binário, grande demais, apagado sem deixar coluna — não inventa colunas: a aba
imprime o `git diff` unificado como ele veio (`DiffDeCodigo.tsx:251-259`), com o motivo
escrito em cima.

As colunas são um `MergeView` do `@codemirror/merge` (`DiffDeCodigo.tsx:143-149`, com
`highlightChanges`, `gutter` e `collapseUnchanged: { margin: 3, minSize: 6 }`), e as duas são
`EditorState.readOnly.of(true)` (`DiffDeCodigo.tsx:121`): o cursor anda, a seleção existe, o
texto não muda. Não é descuido — uma aba de diff editável ao lado da aba do arquivo seria
duas donas para a mesma sequência de bytes, e a casa não tem política para qual das duas
ganha. A aba carrega o cadeado «somente leitura» (`Ide.tsx:675`) e o botão «Editar o
arquivo» (`DiffDeCodigo.tsx:246-249`), que é o caminho do diff de volta ao texto editável.
`F7`/`Shift-F7` salta blocos e `Mod-g` vai à linha (`DiffDeCodigo.tsx:129-131`); o chrome do
CodeMirror vem traduzido por `EditorState.phrases.of(FRASES)` (`:122`), que é o que faz o
filete de região igualada ler «40 linhas iguais» em vez de «40 unchanged lines».

Fora da aba, o mesmo código do git pinta na árvore de arquivos: `ArvoreDeArquivos.tsx:207`
lê o `codigo` de `gitEstado` e escreve `ide-tree-git ide-git-codigo c-<letra>` com o
significado no `title` (`ide.codigo.*` nos dois locales); o painel repete a classe em
`PainelGit.tsx:113`. As cores estão em `styles.css:8349-8383` — amarelo para modificado,
verde para somado e não rastreado, rosa para apagado e conflito, violeta para renomeado e
copiado.

## 7. O diagnóstico vem do portador do projeto

`Portador::detectar` (`problemas.rs:57`) olha a raiz: `Cargo.toml` → cargo,
`tsconfig.json` → tsc, `package.json` → tsc, nada → nenhum. Não há instalador nem
adivinhação; a lista de problemas é o que o compilador daquele projeto confessou.
`linha_de_comando` (`problemas.rs:73`) é onde mora o detalhe do Windows: `npx` é um
`.cmd`, e um `.cmd` não é executável — chamar `npx` direto é o «não encontrado» que a tela
leria como projeto quebrado, por isso `npx.cmd` (`cfg!(windows)`).

`rodar` (`problemas.rs:232`) solta o processo, lê stdout/stderr linha a linha e emite o
evento `ide-problemas` (`problemas.rs:16`) com `Corrida` (`:108`) dentro: `andamento` com o
que já foi traduzido, `pronto` com o código de saída. A lista cresce enquanto o compilador
trabalha — é por isso que um `cargo check` de um minuto não é uma tela parada.
`ler_cargo` (`:134`) entende o JSON do `--message-format=json`, com o `span` primário
mandando sobre os filhos; `ler_tsc` (`:192`) entende `file(line,col): error TSxxxx: texto`;
`ler_linha` (`:222`) escolhe o analisador pelo portador, e nada que não se encaixe vira
linha na lista (o teste `texto_solto_na_saída_nao_vira_problema`, `:449`, fecha isso). Uma
linha clicável que levasse a posição errada custaria uma edição no lugar errado.

## 8. A tela, ao lado da conversa

O palco é `"orbe" | "grafo" | "ide"` (`App.tsx:269`) — e não um nome novo de folha: a IDE é
mais uma das coisas que a janela mostra, com a barra de pedido sempre visível ao lado.
`const Ide = lazy(...)` (`App.tsx:56`) mantém o CodeMirror fora do chunk de entrada
(§12). O botão do cabeçalho (`App.tsx:2236-2242`) tem `aria-pressed` e o título troca entre
`app.ide` e `app.orbe`; a classe `stage stage--ide` (`App.tsx:2201-2202`) é o que libera a
grade larga (`styles.css:4583-4595`, `max-width: none`). A segunda linha dessa grade é o que
dá altura ao editor: `grid-template-rows: auto minmax(0,1fr) minmax(96px,26vh) auto`
(`styles.css:4584`). Sem ela o `.stage-core` caía na linha `auto` do `.stage` (`:210`) e
encolhia para a altura mínima do conteúdo: media **198 px** de alto, `.ide` incluso, numa
janela de 800 px. Com a regra no lugar o par `.stage-core`/`.ide` mede **358 px** lidos no DOM
(§11). Não é a mesma régua repetida por acaso: os 198 px de hoje são o que sobra para a merge
view dentro dos 358 — o resto é a strip de abas, o cabeçalho do diff e o rodapé.

Chamou a atenção — e foi corrigido — o fato de existirem **dois botões escritos «Abrir a
bancada»**: a bancada deste aplicativo é a folha de medição que roda os casos
(`BancadaDialog.tsx`, `bancada.titulo`), desde antes desta frente. O palco passou a se
chamar `ide`/«IDE» no código, no CSS, nos locales e na prosa, e ganhou um glifo próprio
(`codigo` em `Icon.tsx`: `m9 7-4.5 5L9 17m6-10 4.5 5L15 17`).

A grade: rail de 44 px (`Ide.tsx:556-594`), painel lateral de 272 px com três folhas —
Explorador, Buscar, Git (`Ide.tsx:559-561`, montadas em `:596-620`) — alça de 6 px arrastável
(`arrastar`, `Ide.tsx:484`) e o centro com editor + rodapé (Terminal, Problemas). A barra de
estado embaixo tem o projeto, a linguagem, salvo/não salvo, **a posição do cursor**
(`Ide.tsx:826`, medida por `onCursor` em `:737` e `:753`), a contagem de abas no singular
quando é uma (`ide.umaAba`, `Ide.tsx:850`) e o botão «Perguntar sobre este arquivo»
(`Ide.tsx:837-842`), que escreve
`/nome-do-arquivo ` na barra de pedido do assistente — o atalho de slash já existia, e é
por ele que a conversa entende de qual arquivo a pessoa fala. Não é um prompt escondido: é
texto no campo, editável antes de enviar.

O projeto e as abas são persistidos (`lib.rs:53-55` carrega `ide::Projeto::carregar`,
`commands.rs:3401` grava dentro de `ide_abas`; `projeto.rs:89` limpa as abas quando a raiz
muda, `projeto.rs:108` mantém no máximo 10 recentes com `TETO_RECENTES`): reabrir a janela
devolve onde a pessoa estava. As abas de diff ficam fora dessa lista, de caso pensado
(`Ide.tsx:185`): o que elas mostram é uma leitura do git de agora, e reabrir uma janela com
um diff velho seria a tela contradizendo o índice.

## 9. Copiado, aprimorado, recusado

| o pi-desktop faz | o que esta árvore faz | |
| --- | --- | --- |
| Workspace de agentes em Electron, código fora da tela | a IDE é um palco do Tauri, com editor, terminal e git dentro da janela | **construído**, não havia no referencial (§1) |
| `Project → Session → Agent → Work` como unidades persistentes | projeto aberto + abas + conversa, tudo em `projeto.rs` e no histórico que já existia | **adotado** na forma, com o nosso estado |
| permission layer («You control the permissions») | o gate que já decidia cada ato do assistente, com a folha Merkle da FOLHA | **já existia**, e a IDE não o contorna: ela é o dono olhando o próprio disco |
| credenciais no OS Keychain | `ai/segredo.rs` com classes e cofre de valores registrados (tarefa #5) | **já existia** |
| LAN WebUI, continuar do telefone | nada | **fora desta frente** — é superfície de rede, não de editor |
| sistema de plugins com 11 capacidades (`Command`, `Panel`, `Work Panel View`, `Agent Tool`, `Skill`, `Theme`, `Service`, `Message Bus`…) | o catálogo MCP publicado + as telas de ajuste | **recusado como formato**: um market de plugins nosso exigiria política de terceiros que o dono não definiu |
| `node-pty` só no host do agente | ConPTY com janela de verdade na tela, base64 nos dois lados | **aprimorado**: o terminal é do usuário, não do modelo |
| modes Agent / Plan / Goal | o assistente já tem seus modos | **não duplicado** |
| — o segundo referencial é outro: o comportamento pedido foi «VS Code, Cursor, e mais completo» | diff de duas colunas na aba com as duas bases nomeadas, insígnias A/M/D/R/? na árvore, F7/Shift+F7 entre blocos, seleção múltipla e os atalhos do editor | **construído** sobre CodeMirror, sem Monaco e sem uma linha de código dos referenciais: o openbot é PolyForm Noncommercial, e dele só entraram as ideias de multipessoas, que ficam em outra frente |

Nenhuma dessas linhas é meia medida: o que está marcado como construído está inteiro nesta
árvore, e o que foi recusado tem o motivo escrito.

## 10. As mutações, cada uma com o vermelho que devolveu

Seis mutantes aplicados sobre o `cargo test --lib ide::` daquela passada, cada um revertido
pelo backup e conferido pelo sha256 do arquivo. Cinco voltaram byte a byte; `problemas.rs`
voltou com o portador no lugar e ficou **sete linhas maior** de propósito, porque o teste que
a M-I4 devia derrubar precisou ser escrito — o texto abaixo. A corrida de conferência no fim
deu `68 passed; 0 failed`. A sétima linha da tabela é da passada do diff (tarefas 32 e 33),
corrida sobre uma suíte que entretanto chegou a **75** verdes, e o vermelho foi lido no
módulo isolado (`cargo test --lib ide::git`): 20 testes, 1 vermelho.

| mutante | o que saiu de cena | vermelho |
| --- | --- | --- |
| **M-I1** | o `continue` dos cabeçalhos em `contar_linhas` (`git.rs:398-400`) | `contar_nao_confunde_cabeçalho_com_conteúdo`, `git_real_roda_e_a_tela_lê_o_que_ele_fez`, `um_arquivo_novo_entra_todo_somado` — 3 vermelhos, 65 verdes |
| **M-I2** | o corte em `LARGURA_DA_PREVIA` (`busca.rs:139-142`) | `a_previa_de_uma_linha_enorme_e_cortada_e_marcada` — 1 vermelho, 67 verdes |
| **M-I3** | `eh_ignorada` virando sempre falsa (`arvore.rs:80`) | `um_nivel_da_arvore_vem_pastas_primeiro_e_sem_o_barulho`, `mostrar_ignoradas_devolve_o_barulho_com_o_sinal_ligado`, `o_seletor_de_arquivos_prioriza_o_nome_e_o_comeco`, `node_modules_so_entra_quem_pediu` — 4 vermelhos, 64 verdes |
| **M-I4** | `Cargo.toml` conferido depois de `tsconfig.json` (`problemas.rs:58-63`) | `a_raiz_decide_quem_é_chamado` — `left: Some(Tsc), right: Some(Cargo)` em `problemas.rs:343`. **Não pegou de primeira**: ver o texto abaixo |
| **M-I5** | o degrau `pwsh` de `casca` (`terminal.rs:79`) | `casca_escolhe_o_powershell_moderno` — 1 vermelho, 67 verdes |
| **M-I6** | o `truncate(TETO_RECENTES)` (`projeto.rs:108`) | `recentes_nao_passam_do_teto` — 1 vermelho, 67 verdes |
| **M-I7** | os dois prefixos de `Base` trocados em `original` (`git.rs:365-366`): cabeça virou `":caminho"` e índice virou `"HEAD:caminho"` | `git_real_roda_e_a_tela_lê_o_que_ele_fez` — `assertion \`left == right\` failed: encenado é o índice, que já levou o 2`, `left: "1\n"`, `right: "2\n"` em `git.rs:751` — 1 vermelho, 19 verdes. Revertido pelo backup, o `sha256sum` voltou `42905a46…a14a98` e o módulo fechou `20 passed; 0 failed` |

M-I4 saiu **verde** na primeira aplicação, e isso era um buraco nosso, não do mutante: o
teste de detecção escrevia `package.json` e depois `Cargo.toml`, nunca `tsconfig.json` — a
prioridade entre o projeto compilado e o projeto tipado não estava segurada por nada. O
teste (`problemas.rs:330`) foi estendido com o `tsconfig.json` sozinho (responde tsc) e com
a raiz que tem os dois, que é exatamente a forma de um repositório Rust com front TypeScript.
Reaplicado o mutante: o vermelho acima, com nome e `left/right`. A suíte voltou a 68 verdes
com o portador no lugar. Aproveitou-se e pôs-se `remove_dir_all` antes do `create_dir_all`
naquele fixture, que era o único da casa sem essa linha — um fixture que herda o arquivo da
corrida anterior fica verde por sorte.

Nota de nome, para a tabela bater com a árvore: dois identificadores acima foram escritos
tortos na frente (`...pri_maliza...`, `...maracada`) e renomeados nesta passada de
fechamento. A medição não mudou — o renomeio é de identificador, e a corrida de conferência
depois dele voltou `68 passed; 0 failed`.

## 11. As pixels medidas na janela real

Nada desta seção vem de suíte: o executável foi aberto (`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
sobre o binário de debug, com o servidor do vite de pé) e lido por CDP, `Runtime.evaluate`
no documento da janela. A máquina do dono, o projeto do dono (`C:\Aether AI`, raiz
concedida pela própria tela).

- **Grade**: `grid-template-columns: 44px 272px 6px 660px`; `.ide` com 984 × 566 px; editor
  269 px de altura; rodapé 220 px. A classe do palco lida no DOM: `stage stage--ide`.
  Re-medido na janela do diff, com o mesmo executável e a janela em 1 012 × 800: `.stage-core`
  e `.ide` em **984 × 358 px**, e as cinco abas do projeto persistido voltaram na strip.
- **Árvore**: 14 nós na raiz (`docs`, `locales`, `scratch`, `src`, `src-tauri`,
  `.gitignore`, `CONTRIBUTING.md`, `index.html`, `LICENSE`, `package-lock.json`,
  `package.json`, `README.md`, `tsconfig.json`, `vite.config.ts`) — com os tamanhos que o
  `ler` devolve e a tela formata (`ArvoreDeArquivos.tsx:214`, com `tamanho` em `:368`):
  `.gitignore` `855 B`,
  `package.json` `1.8K`. Expandir `docs` deu 16 nós na
  passada anterior: o nível seguinte veio do disco, não de um payload cheio.
- **Busca**: termo `escrever_atomico` → 10 trechos em arquivos reais (`commands.rs`,
  `arvore.rs`, `busca.rs`, e o primeiro em `scratch/ide-tela5.mjs`). Clique no primeiro
  trecho abriu a aba, a linha ativa do editor foi a 76 (`set.call(campo, 'escrever_atomico');`)
  e a barra de estado mostrou `76:20` — a coluna do achado, não a linha sozinha. Contagem de
  abas: `2 abas`.
- **Problemas**: nota do portador `tsc --noEmit` (a raiz tem `package.json` e
  `tsconfig.json`, não tem `Cargo.toml`); botão «Rodar o portador» habilitado; estado antes
  da corrida `Nada foi rodado ainda.`; depois: chips `0`/`0`, `Nenhum problema relatado.` e
  a saída real do processo (`npm notice run aether@0.1.0 npx` /
  `npm notice run tsc --noEmit --pretty false`). Zero problemas aqui é o `tsc` limpo, não a
  tela vazia por falta de portador — as duas frases são chaves distintas.
- **Git**: cabeça `0d93975`, ramo `main`, **61 registros** na lista. Conferido com a CLI na
  mesma árvore com as mesmas flags de `git.rs:234`: `git status --porcelain=v1 -uall` são 61
  linhas = 37 `M` + 24 `??`, exatamente as cifras que o painel anunciou. O censo anda com a
  árvore: re-medido na janela da aba de duas colunas, a tela lista **66** e a CLI conta **66**
  — 37 ` M` + 29 `??` — no mesmo instante. Os dois números do painel são do instante em que a
  tela leu, e a conferência de CLI do instante da conferência.
- **Diff de duas colunas** (a janela aberta agora, o projeto do dono): a linha `en-US.json` do
  painel abriu a aba com o cabeçalho `locales/en-US.json`, a base dita por nome
  («contra o índice») e a conta `+387−3` — `styles.css` respondeu `+1625−3` na mesma régua. O
  `.cm-mergeView` montou `cm-merge-a` e `cm-merge-b` sobre os dois `.cm-editor` com colunas de
  **322 px** e **323 px**. Estilo computado lido na vista: `overflow-y: auto`, `flex: 1 1 0px`,
  `min-height: 0px`, com `scrollHeight` de 41 109 px contra 198 px visíveis — a própria merge
  view é o escrolador, e é por isso que a §8 precisa do `grid-template-rows` e não de um teto.
  A pintura: 31 `cm-changedLine` e 31 `cm-changedText` de cada lado, **2 filetes** de região
  igualada lendo `40 linhas iguais` (a frase vem de `FRASES`, `gramaticas.ts:86`, não do
  pacote) e **zero** botões de aceitar/recusar — `revertControls` não foi ligado, então nada
  na tela promete aplicar um bloco que a casa não decidiu como aplicar.
- **Somente leitura, medido e não declarado**: um `beforeinput` de `insertText` com `ZZZZ`
  despachado no `.cm-content` da coluna da direita deixou o texto em **1 809 caracteres antes e
  1 809 depois**, e a aba traz o cadeado com o título `somente leitura` (`Ide.tsx:675`).
- **F7, no escrolador certo**: com o foco na coluna da direita, o `scrollTop` da merge view
  andou `0 → 1 340 → 1 607` em dois F7 e voltou a `1 340` no Shift+F7; a linha ativa era
  `.card-diffs::-webkit-scrollbar,` — o bloco seguinte de `styles.css`, não um salto arbitrário.
- **Editar o arquivo**: o botão do topo do diff trocou a aba ativa para o arquivo e o
  `.cm-mergeView` saiu do DOM — a leitura velha não fica montada atrás do editor.
- **Insígnias na árvore**: 17 marcas com `src` e `src/components` expandidos = **10 `?`**
  (`c-?`, título `não rastreado`) + **7 `M`** (`c-M`, título `modificado`), exemplo
  `DiffDeCodigo.tsx ? 9.3K`. Foi aqui que a medição pegou um defeito de cor: o `?` saía em
  `rgb(142, 154, 180)` — o cinza do rótulo inerte, porque nenhuma regra casava com a classe
  `c-?` — e hoje sai em `rgb(94, 234, 212)`, a mesma verde do trecho somado (§6.1).
- **Fallback pintado** (o caso em que não há colunas): os **413** `<span>` lidos na passada da
  coluna única — 344 `linha-soma` + 2 `linha-subtracao` + 58 `linha-neutra` + 9 `linha-fachada`,
  somando os 413, com os dois cabeçalhos `--- a/locales/…` e `+++ b/locales/…` entre as neutras.
  O mesmo `classeDaLinha` pinta hoje o `<pre>` da nota (§6.1); a contagem acima é da tela
  daquele instante, não uma re-medição desta.
- **Terminal**: a casca respondeu `cargo 1.96.0 (30a34c682 2026-05-25)` digitada na sessão
  ConPTY (medida na passada anterior desta janela, mesmo executável).
- **Atalho de arquivos**: `Ctrl+P` abriu o seletor e `EditorDeCodigo.tsx` foi ao editor com
  63 spans de destaque de sintaxe (medida anterior; as 9 gramáticas da §1).
- **Mão para o assistente**: o botão da barra de estado escreveu `/ide-tela5.mjs ` no
  `input.intent-input` da barra de pedido — lido antes vazio, depois com o texto, e a janela
  seguiu com `stage stage--ide` e a conversa montada ao lado.
- **Persistência**: após recarga da página, o projeto e a aba `EditorDeCodigo.tsx` voltaram
  sem reabrir nada.

Quatro defeitos nasceram dessas duas passadas e foram consertados nelas: a pintura dos
cabeçalhos do diff (§6) e a barra de estado sem posição de cursor com a contagem de abas no
plural errado, os dois da primeira; e a altura do palco sem `grid-template-rows` (§8) com a
cor que o `?` não tinha (§6.1), os dois da passada do editor. Os três vermelhos de sonda da
primeira continuam valendo — re-clicar o item do rail fecha o painel, a busca roda no `submit`
e não no `input`, e um `JSON.stringify` sem `return` dentro do `await` do `Runtime.evaluate` lê
como timeout. A segunda acrescentou dois do mesmo tipo, e ambos eram a sonda errada: o clique
que abre a linha do git está no `.ide-git-nome`, não no `.ide-git-linha` que o envolve, e um
`F7` despachado sem dar foco ao `.cm-content` não anda bloco nenhum — a primeira medição
devolveu `mudou: false` e foi o `scrollTop` da merge view, com foco, que mostrou o salto real.

## 12. O peso: nada disso paga no boot

O gate é uma linha do `package.json:8`: o chunk de entrada `index-*.js` não pode passar de
160.000 B, e a mensagem do vermelho diz o que costuma causar isso. A regra de split está em
`vite.config.ts:36-79` para o que esta frente criou: `gramaticas` (7, `:38-50`, com o `maxSize`
90.000 em `:49`, deixando `@lezer/common|highlight` fora porque são o núcleo do editor) e
`editor` (5, `:51-60` — CodeMirror, xterm, `@lezer` e o apoio que nada mais alcança) — com
`react` (4, `:61-65`), `markdown` (3, `:66-73`) e `vendor` (2, `:74-78`) logo abaixo, na mesma
lista. Um módulo reivindicado por um grupo compartilhado com o `vendor` — que a entrada importa
cedo — vira peso de abertura, e foi exatamente isso que o grupo `editor` tirou de lá.

Medido nesta árvore (`npm run build`, rolldown, com as regras de insígnia da §6.1 já dentro):
**chunk de entrada 115.733 B** contra o teto de 160.000 B, `✓ built in 322 ms`, **57 artefatos**
em `dist/assets`. `vendor` **16,13 kB** — antes do grupo `editor` ele era **1.049.700 B**, que
era o custo de abrir a janela para quem nunca usa a IDE. Os pedaços da frente: `Ide` **51,34 kB**
(13,17 kB gzip), `editor` **355,59 kB** (89,92 kB), `react` 218,74 kB, `markdown` 164,15 kB e
**16 chunks `gramaticas`** entre 2,30 kB e 186,75 kB — cada linguagem entra sozinha quando o
arquivo abre, e a contagem é a de `ls dist/assets | grep -c '^gramaticas-'`, que deu 16. O CSS
do `editor` são 2,85 kB e o `index-*.css` 120,94 kB, que é onde cai o bloco da IDE do
`styles.css` — as 1.476 linhas entre `:7372` e o fim do arquivo, incluída a regra que dá cor ao
`?` da árvore (§6.1).

## 13. Gates

- `cargo test --lib` → **1378 passed; 0 failed; 34 ignored** em **10,77 s**, lido na linha
  `test result:` da saída, com o `aether.exe` fechado antes da corrida (0 processos). A suíte
  cheia exige isto: o executável de debug trava o `target/` («O arquivo já está sendo usado por
  outro processo», os error 32), e um wrapper com exit 0 não prova nada. Na passada anterior,
  duas corridas feitas *junto* com `npm run build` — erro meu, os dois no mesmo bloco paralelo —
  devolveram um vermelho nomeado `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`
  ([`execucao.rs:998`](file:///C:/Aether%20AI/src-tauri/src/mcp/execucao.rs#L998)): é o teste que
  dá ao Parar 120 ms de antecedência e um prazo de 3 s de parede (`execucao.rs:1023-1028`) para
  derrubar um `cmd.exe` rodando `ping`, e com a máquina ocupada criando a cadeia do node o prazo
  vence. Cinco corridas isoladas dele: 5/5 verdes em 1,74–1,76 s. Nesta corrida, com o build
  feito antes e separado, não houve vermelho nenhum. O conserto — medir o processo em vez do
  relógio — mexe em arquivo de outra frente e continua sem ser feito aqui de passagem.
- `cargo test --lib ide::` → **75 passed; 0 failed** (0,92 s). Por módulo, cada um corrido
  isolado: arvore **16**, busca **11**, git **20**, problemas **10**, projeto **9**, terminal
  **9** = 75. A soma bate com a suíte cheia por outro caminho: a corrida isolada filtrou 1.337,
  1.337 + 75 = 1.412, e 1.412 é 1.378 + 34.
- `cargo build --lib` (depois de `touch src/lib.rs`) → **0** linhas de aviso.
- `npm run build` → `tsc` limpo, `✓ built in 322 ms`, gate do chunk de entrada verde
  (**115.733 B ≤ 160.000 B**) — as duas últimas linhas que o script imprime.
- Locales: paridade pt/en é teste do crate (`idiomas.rs:150`
  `todos_os_idiomas_tem_exatamente_as_mesmas_chaves`), e o bloco `ide` tem hoje **98 chaves** —
  **110 folhas** em cada um dos dois arquivos, com os dois conjuntos idênticos conferidos por
  script, como as **1.749 folhas** do arquivo inteiro nos dois idiomas. As chaves que as duas
  passadas do editor acrescentaram são `ide.umaAba`, `ide.posicao`, `ide.editar`,
  `ide.trocaAnterior`, `ide.trocaProxima`, `ide.base.{cabeca,indice}` e
  `ide.codigo.{A,M,D,R,C,U}`.
- A janela real foi aberta e medida (§11) — nada aqui é «build verde, presumo a tela».

## 14. O que a IDE ainda não é

- ~~**Sem vigia do disco**~~ — **corrigido, lido em 2026-12-14**: a vigia existe
  (`ide/vigia.rs`, evento `ide-vigia`); a aba limpa acompanha o disco e a suja fica para a fita de
  conflito (§16). O texto abaixo é o de quando ela não existia:
  nada re-lê um arquivo com a aba aberta. O outro escriba aparece só no
  momento em que este editor tenta escrever — o carimbo da última leitura vai junto com o pedido
  (`Ide.tsx:236`), a recusa do Rust vira a fita de alerta com «Reler» e «Manter meu»
  (`Ide.tsx:710-721`) — e um `cargo` rodando no terminal ao lado, que só lê, passa despercebido.
  Não há watcher de eventos em lugar nenhum: `notify` não está em `src-tauri/Cargo.toml`. É a
  primeira linha da tarefa 34.
- **Sem diagnóstico inline**: a lista de Problemas existe (§7) e é clicável até a linha, mas o
  editor não pinta a ondulina embaixo do erro. `@codemirror/lint` não está declarado em
  `package.json` — ele só aparecia no grafo transitoriamente, pelo `@codemirror/autocomplete`, e
  contar com um pacote que o manifesto não nomeia é o tipo de dependência que some numa
  atualização de outra coisa.
- **Sem formatar-ao-salvar**: o salvar escreve byte por byte o que o buffer tem; não há
  chamada a formatador nenhum, e a tecla não existe em lugar algum da tela. Um formatador por
  linguagem é runtime emprestado de fora, e o núcleo deste aplicativo é ser dono do que roda na
  máquina — a decisão é a mesma da linha do LSP abaixo.
- **Sem LSP**: não há conclusão, nem «ir à definição», nem rename de símbolo. O que existe é
  a gramática do CodeMirror para pintar e o compilador do projeto para acusar. Um servidor
  de linguagem por linguagem é outro contrato de runtime — e o núcleo deste aplicativo é
  justamente ser dono do que roda na máquina.
- **Sem depurador**: nenhum breakpoint, nenhuma pilha. O que a IDE dá é o terminal com a
  casca real, onde `cargo run` funciona.
- **Uma raiz por janela**: `projeto.rs:89` limpa as abas ao trocar de raiz, e o teste
  `trocar_de_projeto_esvazia_as_abas` (`projeto.rs:209`) garante que isso é regra, não acidente.
  Multi-projeto na mesma janela não foi feito, e a janela nova já existe no aplicativo.
- **A aba de diff não se edita e não sobrevive**: as duas colunas nascem com
  `EditorState.readOnly.of(true)` (`DiffDeCodigo.tsx:121`) — o cursor anda, seleciona e copia, o
  que não existe é a tecla que escreve, porque aplicar uma mudança de diff é decisão de `git`,
  não arrastar texto — e a persistência grava só as abas `tipo === "arquivo"`
  (`Ide.tsx:187-194`), porque reabrir a janela com um diff de anteontem mostraria um estado que
  já morreu. O botão «Editar o arquivo» (`DiffDeCodigo.tsx:246-249`) é a saída prevista.
- **Sem visualizador de binário**: imagem, PDF e `.glb` abrem como recusa legível, não como
  preview.
- **Substituir é em disco**, com o resumo devolvido; não há prévia por arquivo antes de
  aplicar.

Nada disso foi escondido atrás de botão desabilitado: as nove linhas acima são escolhas
escritas, e as que o dono pedir viram tarefa com porta no mesmo `src-tauri/src/ide/`.

## 15. A passada 39: o sufixo que mentia e a tecla que faltava

O pedido voltou repetido — «o editor, tem que ser editor... se comportar como vs code, cursor e
assim vai, mas mais completo» — e a segunda vez mudou o que a frente olhava: não mais o que falta
de tela, e sim onde o editor **fingia**. Duas coisas estavam erradas ali antes de faltar alguma.

**As duas mentiras.** `sh` apontava para `@codemirror/lang-sql` e `toml` para
`@codemirror/lang-yaml` (`gramaticas.ts:55` e `:57` da versão anterior). Não é questão de gosto: o
analisador de SQL lê `#` como começo de número, e da primeira linha de comentário adiante o arquivo
todo cai dentro de um nó de erro — o `.sh` abria com o realce quebrado e o quebrado parecia bug do
arquivo. A regra está escrita no topo da tabela de agora, em `gramaticas.ts:41-48`: um sufixo entra
com a gramática do próprio idioma, ou não entra; onde a gramática é de família vizinha — `.vue` em
HTML, `.scss` em CSS, `.jsonc` no JSON estrito — a linha diz em comentário o que está aproximando.

**A tabela.** Vinte e três chaves viram **70** (`gramaticas.ts:49-197`). Cinco pacotes `lang-*`
entraram no manifesto, com a versão batida no que o registry devolve: `lang-cpp` (`package.json:15`),
`lang-go` (`:17`), `lang-java` (`:19`), `lang-php` (`:23`), `lang-xml` (`:27`), mais
`@codemirror/legacy-modes` (`:30`) — e é dele que vêm os idiomas que não têm pacote próprio: shell,
toml, powershell, properties (`.ini`/`.cfg`/`.conf`/`.env`), dockerfile, cmake, groovy, lua, ruby,
perl, swift, haskell, protobuf, http, e o `clike`, que cobre C#, Kotlin, Scala e Dart num analisador
só. O `.php` — um dos stacks da casa — não tinha chave nenhuma: abria sem cor nenhuma. O `.h`, que
existe quatro vezes neste repositório, também não.

**A cerca de código.** Um ` ```rs ` dentro de um `.md` saía cinzento porque `markdown()` era chamado
sem `codeLanguages`. A tabela de **33 descrições** (`gramaticas.ts:238-351`) monta cada linha com
`LanguageDescription.of` e o `load` de cada uma é o mesmo `import()` da tabela principal: um
documento com duas cercas de shell não baixa os parsers de Java e PHP junto.

Ela teve de ser corrigida duas vezes, e a segunda correção é a que a régua pegou. A linha 84 do
`lang-markdown` resolve o nome da cerca com `LanguageDescription.matchLanguageName`, que consulta o
**`alias`** da descrição — o nome e os apelidos — e nunca as `extensions`, campo que é do
`matchFilename`, o caminho do arquivo na aba. Como as linhas passavam os sufixos só em `extensions`,
toda cerca de nome curto estava muda: ` ```ts `, ` ```js `, ` ```sh `, ` ```bash `, ` ```py `,
` ```cs ` e ` ```cpp ` abriam sem cor nenhuma, e só o que coincidia com o nome inteiro da linha —
` ```rust `, ` ```sql `, ` ```toml `, ` ```go ` — passava. Agora os sufixos entram nos dois campos
(`gramaticas.ts:353-366`), as listas ganharam as formas longas que as pessoas escrevem (`python`,
`csharp`, `kotlin`, `ruby`, `powershell`, `golang`, `posix`), e a tabela de cercas cobre os mesmos
idiomas da tabela de arquivos, mais a cerca de `md` — o documento que documenta outro. Lida no
módulo, a resposta de 52 nomes sai toda certa: `ts=TypeScript`, `sh=Shell`, `bash=Shell`,
`py=Python`, `cs=C#`, `xml=XML`, `ini=INI`, `ps1=PowerShell`, `docker=Dockerfile`; os que ainda não
têm gramática em pacote nenhum continuam sem resposta, que é a resposta honesta.

**O nome sem sufixo.** `local/vista.rs:429` devolve o sufixo minúsculo e `""` para `Dockerfile`,
`.env`, `.gitignore` — os arquivos que todo repositório tem e nenhuma aba realçava. `gramaticaDe`
(`gramaticas.ts:219`) consulta o nome inteiro **antes** do sufixo, de propósito: um
`tsconfig.json` tem sufixo `json` e é JSONC, e a exceção tem de ganhar do geral. Os dois editores
passaram a chamar o resolver — `EditorDeCodigo.tsx:417` e `DiffDeCodigo.tsx:181` — em vez de
indexar o mapa direto, e os dois efeitos ganharam o caminho nas dependências, porque a gramática de
um arquivo sem sufixo é o nome dele.

**O recuo lido do arquivo.** `EditorState.tabSize` e `indentUnit` não existiam no componente: todo
arivo abria com a unidade de dois espaços que o CodeMirror prefere, o que num `.rs` de quatro — o
formato que o `cargo fmt` da casa escreve — significava que cada linha digitada no editor era
trabalho de novo para o formatter. `recuoDoArquivo` (`EditorDeCodigo.tsx:194`) faz o que o VS Code
faz com `editor.detectIndentation` ligado, que é o padrão dele: as mil primeiras linhas do documento
são olhadas, uma linha da frente com aba é aba, e sem aba o divisor comum das larguras é a unidade,
entre dois e oito; sem linha indentada nenhuma, o idioma responde (`POR_IDIOMA` em `:179` — quatro
para Rust/Python/Java/C#/C/PHP, aba para Go, dois para o resto). Entra no estado da aba no momento em
que ela monta (`:359`, `:371`) e não depois: trocar o recuo no meio de uma edição jogaria fora o
desfazer de quem digita.

**As teclas.** O mapa de casa já trazia metade do VS Code — Alt+seta move linha, Alt+Shift+seta
copia, Ctrl+Alt+seta acrescenta cursor, Ctrl+Enter abre linha abaixo, Ctrl+[ e Ctrl+] indentam,
Ctrl+Shift+\ pula para o colchete — e faltavam exatamente as que a documentação do VS Code registra
e o CodeMirror não tem: **Ctrl+Shift+Enter** abre a linha de *cima* (`linhaAcima`,
`EditorDeCodigo.tsx:88`, no recuo da linha que ela empurra), **Ctrl+L** estende a seleção linha a
linha em vez de marcar uma só vez (`:129`), **Ctrl+Shift+Z** refaz, **Ctrl+Shift+→** é o smart select
(`selectParentSyntax`, `:324`). Uma tecla estava **errada**, não faltando: Alt+Shift+I era
`selectSelectionMatches` — o Ctrl+Shift+L de outra roupa — e o *Add Cursors to Line Ends* do VS Code,
que é o que a tecla significa, não existia; virou `cursoresNoFimDasLinhas` (`:149`). Ao lado do
teclado, **Alt+clique acrescenta um cursor** (`EditorView.clickAddsSelectionRange` em `:284`): o
gesto de casa é Ctrl+clique, e quem vem do editor de referência clica com Alt, não vê nada e conclui
que o multi-cursor está quebrado.

**O Ctrl+Shift+Enter estava escrito e não fazia.** A régua pegou duas coisas que a função errada
escondia, e as duas saíram do texto do documento, não de ler o código. A primeira: ela inseria
`"\n" + recuo` no **começo** da linha do cursor, o que cria a linha nova *vazia* e empurra o recuo
para dentro da linha de baixo — `quatro.rs` saiu do aperto com uma linha em branco e um
`        if amostra == 0 {` de oito espaços onde eram quatro. A ordem certa é `recuo + "\n"`: o
espaço forma a linha nova, a quebra devolve a linha de baixo byte por byte, e o cursor cai no fim do
recuo da linha que acabou de nascer — que é o caminho do `EnterOperation.lineInsertBefore` do VS Code
(`editor.action.insertLineBefore`, o mesmo `CtrlCmd+Shift+Enter` da documentação dele). A segunda só
aparece com dois cursores: os `from` de um array de mudanças do CodeMirror são coordenadas do
documento **de antes** — o docstring de `changeByRange` no `@codemirror/state` diz, em
`dist/index.d.ts:1131-1135` — e a função somava o deslocamento no `from` de novo, então o segundo
cursor inseria cinco caracteres dentro do recuo da linha seguinte e partia o espaço em dois
(`"             "` em cima de `"   amostra * 2"`). O deslocamento agora entra só no ponteiro, que é a
coordenada do documento de depois.

**A precedência na janela.** `App.tsx:521` ganha o `if (e.defaultPrevented) return;` que
`src/lib/teclado.ts:13` já usa: o handler global de mosaicar a janela escuta no `document`, depois do
editor, e o `preventDefault` do CodeMirror não detém a propagação — Ctrl+Alt+↑ no editor acrescentava
o cursor **e** encostava a janela num canto, as duas coisas ao mesmo tempo. A régua da casa é o
`defaultPrevented`, não a lista de teclas: quem tinha a tecla primeiro, fica com ela.

**Os gates desta passada.** `npx tsc --noEmit` mudo. `npm run build` passou com o chunk de entrada em
**115 929 B** contra o teto de 160 000, o chunk `editor` em **355,60 kB** — o mesmo de antes das
gramáticas novas, das cercas e das duas correções de tecla, porque nenhuma delas toca o que a IDE paga
inteira: o `test` do grupo `gramaticas` em `vite.config.ts:47` ganhou `legacy-modes[\\/]`, então os
parsers novos ficam atrás de um `import()`. A conta está em **67 artefatos** com **26 chunks
`gramaticas-*`** — os mesmos 26 de antes da tabela de cercas crescer de 17 para 33 linhas, que é a
prova de que cerca não é peso: é o mesmo módulo, chamado por outro caminho.

**A medição.** O lote foi aberto de verdade, e não na janela nativa de propósito: enquanto o vigia
escrevia `src-tauri/src/ide/vigia.rs` (§14, tarefa 34), manter um `aether.exe` vivo é o
`os error 32` na compilação dele. Nada neste lote depende de Rust — o que se mede é React e
CodeMirror — então o `EditorDeCodigo` de verdade foi montado num DOM (`scratch/sonda-editor.html`,
importando o mesmo componente e o mesmo `styles.css`), o texto veio do disco pelo `?raw` do servidor
de desenvolvimento, e a `linguagem` foi derivada como `local/vista.rs:429` deriva: o sufixo depois do
último ponto, vazio quando não há ponto. Doze arquivos reais — `.sh`, `.php`, `.h`, `Dockerfile` sem
sufixo, `.toml`, `.ini`, `.xml`, `.cs`, `.go`, `.md`, `.rs`, `.ts` —, código de verdade em cada um, e
a régua são as classes `cm-*` que o `HighlightStyle` escreveu. Todos os doze saem com realce; a
contagem completa está em `scratch/sonda-medidas.txt`. Os casos que interessam:

- `medida.sh` → `lng=sh`, 21 linhas, `cm-str:14 cm-var:11 cm-kw:9 cm-op:4 cm-num:2 cm-com:1 cm-prop:1`.
  Com o SQL no lugar do shell, como estava, a primeira linha de `#` derrubava o resto do arquivo.
- `portal.php` → 26 linhas, dez classes diferentes, `cm-tipo:6` e `cm-fn:2` — o `.php` não tinha chave
  nenhuma antes desta passada e abria cinzento.
- `Dockerfile` → `lng=—` (vazio, como o Rust devolve) e ainda assim `cm-kw:14 cm-str:3 cm-num:1`, que é
  o `POR_NOME` funcionando pelo nome inteiro.
- As cercas do `.md`: ` ```rust `, ` ```sql `, ` ```toml `, ` ```ini `, ` ```xml `, ` ```py `, ` ```ts `,
  ` ```sh ` e ` ```bash ` — as quatro últimas **sem cor nenhuma antes** de os sufixos entrarem como
  `alias`. Depois, `def{cm-kw} soma{cm-var} #{cm-com}`, `const{cm-kw} quadros{cm-var} number{cm-tipo}`,
  `[banco]{cm-tipo}`, `<quadro{cm-tipo} nome{cm-prop} "sonda"{cm-str}>`. O que a cerca de shell não
  pinta é o comando nu: `npm run build` sai sem span, e é o que o analisador devolve — a linha 73 do
  `mode/shell.js` retorna `null` para palavra que não está na lista de comandos. Não é a tabela
  mentindo; é o teto do pacote.

As teclas entraram pelo `Input.dispatchKeyEvent` do CDP, com a máscara de modificadores (Alt=1,
Ctrl=2, Shift=8) e o `code` de teclado físico, e foram lidas no `EditorView` que o próprio
`findFromDOM` devolve — não no que o DOM pintou. Isso importa: a primeira versão da sonda disparava
`new KeyboardEvent(...)` dentro da página, e o Alt+Shift+I respondia `defaultPrevented: false` com o
documento intacto, o que parecia tecla morta e era evento não-confiável. Medido com evento de verdade,
na `quatro.rs` de vinte linhas: **Tab** abre quatro espaços no `.rs`, dois no `.ts` e uma aba no
`.go`, com o cursor na coluna zero; **Ctrl+Shift+Enter** cria a linha `"    "` acima e deixa
`    if amostra == 0 {` como era, cursor em 4:4, 20 → 21 linhas — e com dois cursores (4:4 e 8:8) cria
as duas, `"    "` e `"        "`, 20 → 22 linhas, nenhuma das duas linhas originais tocada;
**Ctrl+Shift+K** apaga a linha do cursor, **Ctrl+Z** devolve (documento idêntico ao de depois da
linha acima) e **Ctrl+Shift+Z** refaz o apagamento; **Ctrl+L** três vezes seleciona uma, duas e três
linhas; **Alt+Shift+I** vira três cursores vazios em 3:37, 4:21 e 5:9; **Alt+clique** deixa duas
gamas, 4:4 e 7:4; **Shift+Alt+→** cresce `amostra` → `amostra == 0` → o bloco `if` inteiro; **Home**
em coluna 10 cai em 4 e depois em 0. O desfazer precisou de 600 ms entre os apertos para virar régua:
o histórico do CodeMirror junta mudanças próximas num grupo só (`newGroupDelay` de 500 ms), e sem a
espera um Ctrl+Z desfazia as duas edições, os três estados ficavam com o mesmo texto e o teste passava
sem medir nada.

**O que esta passada não deixa de fora.** Ficam escritas, e medidas como ausentes: o encadeamento
Ctrl+K do VS Code (a paleta do aplicativo é dona dessa tecla, `App.tsx:515-521`), o *shrink* do smart
select (Ctrl+Shift+←), que não tem comando equivalente no CodeMirror, o recorte de linha inteira no
Ctrl+X vazio — ler a área de transferência assíncrona no meio de um atalho é o tipo de coisa que
falha calada — e um analisador de `Makefile`, que não existe em pacote nenhum dos que o próprio
CodeMirror publica.

**A janela nativa rodou, e bate.** A mesma passada foi feita no WebView2 do app com
`--remote-debugging-port=9222` — arquivo saindo do disco pelo Rust, `linguagem` vindo de
`local/vista.rs`, tecla entrando como evento confiável — e o resultado é o teste de paridade que
esta seção pediu: **os doze arquivos abrem com a mesma contagem de linhas e as mesmas classes
`cm-*` da régua headless** (`medida.sh` 21 com `str:14 var:11 kw:9`, `portal.php` 26 com
`op:38 kw:10 tipo:6`, `Dockerfile` 14 com `kw:14`, `tabulado.go` 20 com `op:36 prop:9`), e as
**16 cercas** do `notas.md` respondem igual — ` ```rust ` com `kw:2 op:5 tipo:3`, ` ```ts ` com
`kw:1 num:2 op:8`, ` ```ini ` com `[banco] tipo:3`, ` ```xml ` com `tipo/prop/str` — e as mesmas
duas linhas que o headless confessava: `npm run build` dentro de ` ```bash ` sem token nenhum, e
` ```sh ` idem, que é o teto do `mode/shell.js` e não a tabela mentindo. As teclas: **Tab** abre os
quatro espaços do `.rs` com o cursor em 3:4; **Ctrl+Shift+Enter** com 1, 2, 3 e 4 cursores cresce o
documento de **exatamente 1, 2, 3 e 4 linhas**, cada linha nova herdando o recuo da linha que ela
empurra (os cursores terminam em 3:0, 5:4, 7:8, 9:4 — o recuo certo de `pub fn`, `    if`,
`        0`, `    } else {`); **Ctrl+L** estende, **Shift+Alt+→** cresce o nó, **Home** esperto faz
2 → 4 → 0 → 4. O agrupamento do desfazer foi medido à parte porque a régua longa dava a impressão
errada: dois Ctrl+Shift+Enter separados por 700 ms fizeram 20 → 21 → 22 e **um Ctrl+Z por comando**
devolveu 22 → 21 → 20 — uma edição, um passo, como no editor de referência. A impressão de que um
aperto só desfazia quatro linhas vinha da própria sonda, que perdeu um Ctrl+Z no meio da sequência
e navegou o lote seguinte com o documento sujo; a régua agora confere, antes de cada tecla, que o
texto é o do disco.

**Duas coisas a janela mostrou que o DOM de teste não podia.** A primeira é do app: `linhaAcima`
chamava `view.dispatch` direto e, com isso, **criava linha numa aba cadeada** — o `readOnly` que
`arvore.rs:211` impõe a tudo que está dentro do próprio projeto não segurava a tecla, porque o
pacote só aplica a cerca dentro do próprio wrapper `command`
(`@codemirror/commands/dist/index.js:16`), e um comando de casa não passa por ele. Medido antes:
`trancado=true`, `linhas 20 -> 21`. Agora a tecla pergunta o estado antes de despachar
(`EditorDeCodigo.tsx:94`), e a medição devolve `20 -> 20`, `doc mudou: false`, `suja: false`, com
**Ctrl+Shift+K** (do pacote), a tecla `x` crua e o **Ctrl+L** ao lado: os três também não mudam uma
aba trancada, e o `Ctrl+L` ainda marca 37 caracteres — selecionar continua livre, que é o que o
VS Code faz com arquivo somente leitura. A segunda é da régua e vale registrar para a próxima: o
caminho `import()` + `EditorView.findFromDOM` **para de funcionar depois de a janela viver tempo
suficiente**, porque o buffer de recursos do WebView2 descarta os URLs do CodeMirror e
`findFromDOM` só reconhece o nó se o módulo importado for a mesma instância — 12 abas abertas,
editores pintados, `findFromDOM` devolvendo nulo para todos. O acesso que não depende de instância
é o que o próprio nó carrega: `node.cmTile` (`view/dist/index.js:1822`), subindo `parent` até o
`DocTile`, que guarda a vista em `.view` (`:1945`). Foi assim que a janela foi medida.

**Fica aberto, e é da tela, não do editor:** com um projeto já aberto, **não há como abrir ou trocar
de pasta**. `abrirProjeto` (`Ide.tsx:549`) tem exatamente dois chamadores — o formulário do campo de
caminho (`:618`) e a lista de recentes (`:644`) — e os dois vivem dentro do estado vazio `if (!raiz)`.
O chip da barra de status (`:915`) abre `SeletorDeArquivos` (`:959`), que só sabe devolver um
*arquivo* (`onAbrir={(caminho) => void abrir(caminho)}`); caminho de projeto não é um campo dele.
Medido na janela: com `raiz` posta, `document.querySelector(".ide-porta-caminho")` não existe, e foi
preciso editar o `%APPDATA%\ai.aether.core\ide.json` com o app fechado para a régua abrir uma raiz
fora do repositório. Um projeto alheio é justamente o caso em que o editor tem de ser editável
(`arvore.rs:211` tranca o que é do Aether), então a falta é da frente do IDE e vai com a paleta
(tarefa 37), onde `Abrir pasta...` tem lugar natural.

## 16. A conversa e o editor se enxergam

Pedido do dono, em 2026-12-14: «faca esse asssitente ser uma ide e asssitente ao memso tempo, tudo
em um». Até aqui eram duas janelas lado a lado que não se conheciam: o modelo não sabia qual arquivo
estava aberto, nem a linha, nem o trecho marcado, e o único elo era o botão que escrevia `/nome` na
barra. Uma edição do agente aparecia na conversa como cartão e na IDE só se a aba já estivesse
aberta. Esta passada fecha as duas pontas.

**O assistente vê a IDE.** Com o palco da IDE aberto, cada pedido digitado leva o arquivo ativo, a
linha e a coluna do cursor, as outras abas, se a aba está suja e o trecho selecionado
([`ide/contexto.rs`](file:///C:/Aether%20AI/src-tauri/src/ide/contexto.rs), `bloco` em `:50`). Três
regras saem do núcleo e não da tela:

- O arquivo só entra se a contenção de pastas o aceitar (`:51`, `pastas.resolver` + `is_file`) — a
  mesma regra de `bloco_de_pastas`: apontar ao modelo um arquivo que a contenção vai recusar é
  mandá-lo bater na parede. As abas passam pelo mesmo filtro, com teto de 12 (`:21`).
- A seleção passa por `segredo::redigir` (`:85`) antes de ir ao prompt: um `.env` selecionado iria a
  um provedor remoto sem a pessoa ter digitado nada. Teto de 6.000 caracteres (`:17`), com o corte
  dito; a cerca do trecho é mais comprida que qualquer corrida de crases dele (`cerca_para`, `:110`).
- Aba suja vira aviso (`:75`, `conversa.ideSujo`): `ler_arquivo` lê o disco, e sem o aviso o modelo
  responderia sobre a versão de antes do que a pessoa acabou de digitar e editaria por cima.

**Onde o bloco entra no prompt é decisão de desempenho.** O bloco de pastas fica no topo; este não
pode, porque o cursor muda a cada pedido e mudar os primeiros tokens derruba o cache de prefixo da
conversa inteira — a lentidão que `session.rs` já documenta para a memória. Por isso ele vai pelo
mesmo trilho dela, colado no último pedido: `colado_no_pedido`
([`commands.rs:347`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L347)), IDE primeiro e memória
depois, entregue em `memoria:` (`:2399`). O histórico gravado não muda. Só o pedido digitado traz o
contexto (`chat_send`, `:1619`): a agenda, a fila e o agente de fundo passam `None` em
`lancar_turno` (`:1805`), porque não são a pessoa olhando para um arquivo.

**A tela.** O editor relata a seleção principal (`EditorDeCodigo.tsx:358`) e ganhou **Ctrl+Alt+I**,
o «abrir o chat» do VS Code, que leva o foco à barra de pedido (`:338`; `IntentBar.tsx:170`). A IDE
monta o contexto (`Ide.tsx:230`) e o entrega a um `ref` do `App` (`App.tsx:199`) — um `setState` lá a
cada tecla repintaria a conversa inteira —, que vai no envio (`App.tsx:1894`); ao desmontar, a IDE
zera o ref (`Ide.tsx:240`), então fora do palco dela nada vai junto. A seleção carrega a aba de onde
veio: o editor da aba nova não emite nada ao nascer, e a seleção da anterior iria ao modelo como se
fosse desta. Na barra de estado, um interruptor com `aria-pressed` diz o que o assistente vê —
«Assistente vê» ou «Assistente vê 3–9» com seleção — e desliga a partilha (`Ide.tsx:1166`,
guardada em `aether.ide.partilhar`, `:40`); o botão de perguntar religa e leva o foco (`:1181`).

**A edição do agente vira revisão.** Os cartões de escrita e de edição ganharam «Ver na IDE»
(`ToolCard.tsx:21`, usados em `:178` e `:206`), por um contexto React (`src/lib/ide.ts`) provido em
volta da conversa (`App.tsx:2357`). O clique troca o palco para a IDE (`App.tsx:281`) e quem decide a
aba é o git (`abrirDaConversa`, `Ide.tsx:564`): se o arquivo está nas mudanças do `git status`, abre a
aba de diff de duas colunas da §6.1 — exatamente o que o agente mudou contra o índice —; fora de um
repositório, ou sem mudança, abre o arquivo.

### 16.1 Provas

| mutante | o que tira | vermelho medido |
| --- | --- | --- |
| M-C1 | a contenção: `PathBuf::from(&contexto.arquivo)` no lugar de `pastas.resolver(...)` (`contexto.rs:51`) | só `arquivo_fora_das_pastas_nao_entra_no_prompt` |
| M-C2 | a rubrica: `selecao.texto.clone()` no lugar de `segredo::redigir` (`:85`) | só `a_selecao_entra_rubricada_cercada_e_com_teto` |
| M-C3 | o aviso de aba suja: `if false && contexto.sujo` (`:75`) | só `a_aba_suja_avisa_que_o_disco_esta_atras` |
| M-C4 | a ordem: memória antes da IDE em `colado_no_pedido` (`commands.rs:347`) | `a_ide_vai_colada_no_pedido_antes_da_memoria`, `left: Some("MEMORIA\n\nIDE")` |

Os quatro foram revertidos e o md5 de `contexto.rs` e `commands.rs` conferido contra a cópia de antes.
A primeira tentativa da M-C4 não aplicou (o `sed` não casou, contagem 0) e aquela rodada verde não foi
contada como sobrevivência: refeita com edição literal, avermelhou.

Gates desta passada: `cargo test --lib` → **1.434 passaram, 1 falhou, 34 ignorados**, 0 avisos, com
`Compiling aether` de verdade. A falha é `ai::cabecalho::tests::o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo`,
e não é desta passada: o diff não toca `cabecalho.rs` nem o catálogo, e o teste lê
`%LOCALAPPDATA%\ai.aether.core\models\gemma-4-12b-it\gemma-4-12b-it-Q6_K.gguf`, regravado em
2026-12-14 12:58:57 — depois da rodada verde anterior —, cujos tensores somam 9.786.021.376 B contra
9.786.022.720 B do arquivo (1.344 B a mais no disco). `npm run build` → chunk de entrada 117.274 B
contra o teto de 160.000 B. i18n: 1.792 chaves em cada língua, zero de um lado só, zero
placeholders divergentes.

**A janela.** `npm run tauri dev` compilou em 1m 37s e subiu `target\debug\aether.exe` (processo
14220, 2026-12-14 20:03:05), janela `Aether` respondendo, com o Vite do projeto de pé.

**O que não foi medido.** O front não tem executor de testes; a montagem do contexto e o «Ver na
IDE» foram provados por compilação, não por teste nem por clique na janela — clicar exigiria
entrada sintética, que aqui não se usa. Um turno real com o
contexto não foi disparado daqui: escreveria na conversa dele.

### 16.2 O que a IDE ainda não é, depois desta passada

Diagnóstico inline (a ondulina), formatar ao salvar, LSP (conclusão, ir à definição, renomear),
edição em linha pedida ao modelo no próprio editor (o Ctrl+K do Cursor — a paleta é dona dessa
tecla), aceitar/recusar a edição do agente por bloco, depurador, preview de imagem/PDF/CSV e os
comandos da IDE na paleta. Continuam as tarefas 34 a 38.

## 17. Editar com o assistente dentro do editor, revisando bloco a bloco (2026-12-14)

É o `Ctrl+K` do Cursor e o *inline chat* (`Ctrl+I`) do VS Code. Aqui a tecla é **Ctrl+I**: o
`Ctrl+K` é da paleta do aplicativo (§15), e o `Mod-i` de casa do CodeMirror — crescer a seleção pela
sintaxe — continua no `Shift+Alt+→`, que é a tecla do VS Code para isso.

**O gesto.** Marcar um trecho (ou só pôr o cursor: trecho vazio é «escreva aqui») e apertar
`Ctrl+I` (`EditorDeCodigo.tsx:370`). Acima do editor abre o campo «O que mudar neste trecho?»
(`Ide.tsx:1027`); `Enter` pede, `Esc` ou «Cancelar» solta — inclusive no meio da geração, pelo mesmo
`chat_cancel` do chat. A proposta volta como **edição do documento com o original ao lado**: a visão
unificada do `@codemirror/merge` (`unifiedMergeView`, `EditorDeCodigo.tsx:565`), que já estava no
manifesto para a aba de diff, desenha cada bloco mudado com os botões de aceitar e recusar dele. A
barra acima diz quantos blocos faltam, com «Aceitar tudo» e «Recusar tudo» (`encerrar`, `:533`);
decididos todos um a um, a revisão acaba sozinha. Recusar devolve bloco a bloco (`rejectChunk`), não
o arquivo inteiro de uma vez, para o cursor e o `Ctrl+Z` continuarem de pé — a proposta é uma edição
como outra qualquer, e a aba fica suja até salvar.

**A guarda do meio-tempo.** Se a pessoa escreveu no trecho enquanto o modelo pensava, a proposta não
é aplicada: trocaria outra coisa. A tela diz «O trecho mudou…» e pede de novo.

**O núcleo** ([`ide/assistente.rs`](file:///C:/Aether%20AI/src-tauri/src/ide/assistente.rs), 257
linhas): `mensagens` (`:41`) monta sistema + pedido com o trecho e até 3.000 caracteres de cada lado,
cortados na ponta que encosta no trecho (`:20`); `editar` (`:105`) roda no motor com teto de resposta
próprio, 4.096 tokens (`:24`) — o `max_tokens` das Escalas é de conversa (900 hoje) e cortaria cem
linhas reescritas no meio — e parada no marcador de turno; `extrair` (`:70`) pega o primeiro bloco
cercado (uma cerca aberta e nunca fechada vale até o fim; uma crase dentro do código não fecha) e
faz a quebra de linha final seguir a do trecho original, senão toda proposta comeria ou acrescentaria
uma linha na emenda. O comando `ide_editar` (`commands.rs:2649`) reserva o motor como um turno e vai
**direto no motor local**, mesmo com a rota do `opencode` escolhida: um trecho curto sem ferramentas
pelo agente de fora custaria dezenas de segundos (§11 do `ROTA.md`). O modelo é o que já está na
placa, senão o fixado nas Escalas, senão o menor completo (`modelo_para_ferramenta`, `:2682`) —
trocar pesos para reescrever cinco linhas seria o pedido mais caro do dia.

### 17.1 Provas

Cinco testes em `assistente.rs`: a cerca e a quebra final (`:140`), sem cerca e cerca aberta (`:150`),
o marcador de turno (`:159`), o pedido inteiro passando por um gerador falso com teto próprio e
parada (`:216`), e o contexto cortado na ponta certa (`:239`). Mutações, aplicadas e revertidas com
md5 conferido: **M-A1** herdar o `max_tokens` das Escalas e **M-A2** tirar a parada → o teste do
gerador falso vermelho; **M-A3** sem a quebra final → os dois testes que dependem dela. A primeira
tentativa da M-A3 não aplicou (contagem 0) e a rodada verde dela não foi contada.

Gates: `cargo test --lib` → **1.447 passaram, 1 falhou, 35 ignorados**, 0 avisos (a falha é a do
`cabecalho`, §16.1). Numa rodada anterior da mesma árvore caiu também
`mcp::execucao::tests::o_parar_derruba_o_processo_do_comando` («o comando sobreviveu ao Parar e
escreveu a marca»): sozinho ele passou três vezes seguidas (1,75–1,77 s), a rodada inteira seguinte
passou, e `src/mcp/` não tem diff — é um teste sensível a tempo sob a carga da suíte, registrado aqui
para não virar surpresa. `npm run build` → entrada 119.044 B. i18n: 1.817 chaves em cada língua, zero
de um lado só, zero placeholders divergentes.

**Não medido.** Nenhuma proposta real foi pedida ao motor daqui — exigiria digitar na janela. A
qualidade do código que o 9B devolve, o tempo de uma proposta e o desenho dos botões por bloco na
tela são o teste dele.
