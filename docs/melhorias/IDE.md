# IDE — o assistente com o projeto aberto na frente (tarefas 19 a 27, o editor de 32 e 33 e as gramáticas de 39)

Frente deflagrada pelo pedido do dono: «por ultimo deposi que ficar tudo pronto,
transforme o nosso numa ide de fato, pegue como base, pegue tudo que precisa pra uma ide e
coloque no nosso https://github.com/vastsa/pi-desktop, enfim adapte tanto que nosso
assitente seja completo...». A palavra que manda é **adaptar**: a conversa não foi para
dentro de uma aba da IDE, a IDE é que entrou como um palco do aplicativo e deixou a barra
de pedido e o histórico ao lado ([`App.tsx:287`](file:///C:/Aether%20AI/src/App.tsx#L287),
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

O censo do que esta árvore tem hoje, **recontado em 2026-12-15** (de novo no fim da passada da
pintura, §19.6) — o número de antes
(3.474 linhas em sete arquivos, 75 testes, 3.038 linhas na tela) estava três lotes atrás:
`src-tauri/src/ide/` são **5.822 linhas** em dez arquivos (`vigia.rs` 1.202,
`problemas.rs` 1.071, `arvore.rs` 902, `git.rs` 767, `busca.rs` 555, `terminal.rs` 392,
`projeto.rs` 314, `assistente.rs` 257, `contexto.rs` 208, `mod.rs` 154) e **118
testes**; a tela nova são **4.188 linhas** em onze arquivos (`Ide.tsx` 1.343,
`EditorDeCodigo.tsx` 661, `lib/gramaticas.ts` 396, `ArvoreDeArquivos.tsx` 372,
`PainelDeGit.tsx` 305, `PainelDeBusca.tsx` 265, `DiffDeCodigo.tsx` 265,
`PainelDeProblemas.tsx` 232, `PainelDeTerminal.tsx` 212, `SeletorDeArquivos.tsx` 121,
`lib/caminhos.ts` 16).
Tocados por fora, com os intervalos re-derivados no mesmo dia: `commands.rs` (4.517
linhas; as **29 portas** da IDE no bloco `:3723-4247`, de `ide_estado` a
`ide_vigia_estado`, mais `ide_editar` em `:2649`), `lib.rs` (531 linhas; `:293` o
`invoke_handler`, `:315-343` o registro das portas da IDE, `:366` o `ide_editar`,
`:54-67` o estado, `:494-498` o encerramento), `App.tsx`, `src/lib/api.ts` (492
linhas; `:178-239` as portas da IDE, `:146` o `ideEditar`, e os três `listen` em
`:216`, `:231` e `:239`), `src/lib/types.ts` (1.837 linhas; `:1540-1837`, de
`EstadoDaIde` a `SituacaoDoVigia`), `src/styles.css` (9.041 linhas; o bloco da IDE
`:7443-9041` = 1.599 linhas, mais `.stage--ide` em `:4643`), `vite.config.ts` (85
linhas; o `codeSplitting` em `:36-81`), `package.json` (54 linhas; `:8` o gate de
160.000 B, `:32` a dependência do diff) e os dois `locales/*.json` (**127 folhas** no
bloco `ide` — 115 entradas diretas, com os grupos aninhados `portador`=4, `acao`=3,
`base`=2 e `codigo`=7 — e `app.ide` à parte).

Nenhuma dependência de peso entrou sem medida: `@codemirror/*` — **23 pacotes** em
`package.json:13-35`, sendo 14 `lang-*` mais `state`, `view`, `commands`, `language`,
`search`, `autocomplete`, `legacy-modes`, `lint` e, desde a aba de diff, `merge ^6.13.0`
em `:32` — e `@xterm/*` no front (`:39-40`); a tabela que casa sufixo com gramática é
`GRAMATICAS` em `src/lib/gramaticas.ts:49-197`, **70 chaves**, cada uma com `import()`
para não pesar no chunk de entrada, e `POR_NOME` em `:203` cobre os nomes sem sufixo.
No Rust, `portable-pty = "0.9.0"` (`Cargo.toml:118`) e `regex = "1"` (`:68`) declarado em
vez de herdado de transitivo. Nada de Monaco, nada de LSP, nada de tree-sitter.
~~Nada de `notify` tampoco: a vigia do disco não existe (§14).~~ Corrigido por leitura em
2026-12-14: `notify = 6.1` está em `src-tauri/Cargo.toml:79` e a vigia mora em
`src-tauri/src/ide/vigia.rs` (1.202 linhas), com o evento `ide-vigia` ouvido pela tela
(§16). ~~E `@codemirror/lint` não está no manifesto — ele só aparece em `node_modules`
como transitivo do `autocomplete`, o que quer dizer que diagnóstico inline ainda é um
`import()` que a casa não pode fazer sem declarar antes.~~ Corrigido por medida em
2026-12-15: `@codemirror/lint ^6.9.8` está declarado em `package.json:31` e é o que a
ondulina usa — `EditorDeCodigo.tsx:42` importa `linter`, `lintGutter` e `forceLinting`, o
`linter(...)` com `delay: 0` mora em `:317` e a raia é montada por `reconfigure` em
`:543`. É por isso que a fila de problemas pinta ondulina e marca de raia (§19.5).

## 1. O que o referencial tem, e o que ele não tem

O censo foi lido no clone de `scratch/ref/pi-desktop` (v0.25.0-beta.4, 0.25.0 no
manifesto), não no prospeto da página. **Aviso de proveniência (2026-12-15):** os três clones de
`scratch/ref/` foram apagados da máquina numa limpeza de disco, então a conferência volta a passar
por clonar o repositório — o que está registrado aqui é o que foi lido nele na data da medida.
`apps/desktop/package.json` traz como dependências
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
[`Pastas::resolver`](file:///C:/Aether%20AI/src-tauri/src/local/pastas.rs#L149)
(`pastas.rs:149`), o mesmo portão das ferramentas do assistente, e a pasta só entra na
lista quando alguém a concede por [`Pastas::conceder`](file:///C:/Aether%20AI/src-tauri/src/local/pastas.rs#L98)
(`pastas.rs:98`). É o que `ide_abrir` faz (`commands.rs:3931`) — abrir um projeto na
IDE é o ato de conceder aquela pasta; nada mais na máquina fica alcançável pela tela.

Toda escrita vai por [`arquivos::escrever_atomico`](file:///C:/Aether%20AI/src-tauri/src/local/arquivos.rs#L540)
(`arquivos.rs:540`), chamado em `arvore.rs:255` (gravar), `arvore.rs:304` (criar) e
`busca.rs:329` (substituir). É a mesma mão que o agente usa, o que quer dizer duas coisas
concretas: um arquivo meio escrito não sobrevive a uma queda, e a substituição global da
busca não é um caminho de gravação à parte que pudesse ter esquecido uma das regras.

E o cache de leitura acompanha: `escrever_atomico` chama
[`descartar_texto`](file:///C:/Aether%20AI/src-tauri/src/local/arquivos.rs#L463)
(`arquivos.rs:463`, ligado em `:584`) no fim de cada gravação, e `renomear`/`apagar` da
árvore chamam `descartar_textos_sob` (`arvore.rs:369-370`, `:406`) — um caminho morto no
cache da busca devolveria linha de arquivo que não existe mais.

## 3. A árvore, e o que ela se recusa a ler

`filhos` (`arvore.rs:98`) monta um nível por chamada, com `LIMITE_NOS` = 2.000
(`arvore.rs:45`) — a raiz de um monorepo não vira um payload de dez megabytes — e
`eh_ignorada` (`arvore.rs:80`) tira `node_modules`, `.git`, `target`, `dist` e companhia
**por nome**, não por lista fixa de caminhos: `node_modules` dentro de um subpacote é
barulho do mesmo jeito. O sinal `mostrar_ignoradas` devolve o barulho com a marca visível,
que é o que M-I3 mede (§10).

`ler` (`arvore.rs:179`) recusa o que não cabe. O teto é `TETO_DE_ABERTURA` = 4 MiB, a constante
em `arvore.rs:49`. Um `package-lock.json` de 127 kB abre; um dump de 2 GB não abre, e a tela
recebe o motivo em vez de um editor girando. E devolve `somenteLeitura`: o projeto de onde o
aplicativo roda abre para leitura (`arvore.rs:211`), porque o editor que esta frente abriu
não é licença para o assistente reescrever a própria fonte.

`carimbo` (`arvore.rs:563`) devolve o `mtime`-em-milissegundos do arquivo, e é por ele que
a IDE sabe que alguém de fora mexeu: as abas sujas saem contadas na barra
(`Ide.tsx:819-820`, `:1302`), as em conflito acendem a fita que oferece reler ou manter o
meu (`:1031-1042`), e o dono vê o disco contradizendo a tela em vez de perder a edição por
cima.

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

`procurar_nomes` (`arvore.rs:484`) é o que o `Ctrl+P` usa — o `arquivosPorNome` de `SeletorDeArquivos.tsx:35`,
montado em `Ide.tsx:856`, atalho em `Ide.tsx:471`). Busca por nome é outra pergunta que
busca por conteúdo, e as duas têm tetos próprios.

## 5. O terminal é uma casca de verdade

`casca` (`src-tauri/src/ide/terminal.rs:84`) recebe duas funções — `procura_nome` e `variavel` — em vez de
ler o ambiente ele mesmo, e é por isso que a escolha é testável: procura `pwsh.exe`/`pwsh`,
depois `$COMSPEC`, depois `powershell.exe`, depois `cmd.exe` (M-I5 arranca o primeiro
degrau e o teste `casca_escolhe_o_powershell_moderno` vai ao vermelho).

As sessões vivem num mapa `Sessoes` criado vazio em `mapa_vazio` (`ide/terminal.rs:70`) e
registrado no estado do aplicativo (`lib.rs:55`). `abrir` (`src-tauri/src/ide/terminal.rs:135`) usa
`portable-pty` com ConPTY no Windows; `escrever` (`:239`) e `redimensionar` (`:251`) são o
que o xterm chama quando a pessoa digita ou arrasta a divisória; `fechar` (`:270`),
`listar` (`:283`) e `encerrar_tudo` (`:294`) fecham a porta. `encerrar_tudo` é chamado no
evento de saída da janela (`lib.rs:473`): fechar o aplicativo não deixa cascas órfãs na
máquina do dono.

Os bytes andam **em base64** nos dois sentidos — `paraB64`/`deB64` em
`PainelDeTerminal.tsx:16-27`, sobre o evento `ide-terminal` (`api.ts:228-230`):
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
e a linha da lista não abre texto pintado à mão: `abrirDiff` (`Ide.tsx:576`) pede os dois
lados e monta uma aba `diff:<caminho>:<base>` (`Ide.tsx:581`). A regra é uma só, e ela é a
razão de existir da coluna da esquerda:

| linha | o diff que o git contou | coluna esquerda | coluna direita |
| --- | --- | --- | --- |
| suja (`origem W`) | `git diff` — índice contra trabalho | o índice (`":caminho"`) | o arquivo no disco |
| encenada (`origem I`) | `git diff --cached` — cabeça contra índice | a cabeça (`"HEAD:caminho"`) | o índice |
| nova (`origem ?`) | `git diff` não diz nada: `novo_como_diff` (`git.rs:372`, chamado em `git.rs:297`) fabrica o `@@ -0,0 +1,n @@` | vazia, e dito | o disco |

`Base` está em `git.rs:351`, o `Original` em `git.rs:317`, e `ler_show`
(`git.rs:329`) separa as três respostas de um `git show`: saiu texto, não havia nada, ou
saíram bytes com `\0`. Inverter os dois prefixos é o erro que nenhum par de contagem denuncia
— a coluna da esquerda continuaria plausível —, por isso ele está segurado por asserção
nominal em `git_real_roda_e_a_tela_lê_o_que_ele_fez` (`git.rs:741-756`): encenado um `2`
sobre um `1` commitado, `Indice` responde `2\n` e `Cabeca` continua respondendo `1\n`. M-I7
(§10) troca os dois e é exatamente aí que a suíte vai ao vermelho.

A porta é uma por base: `git_original` (`commands.rs:4238`, registrado em `lib.rs:355`),
`api.gitOriginal(caminho, base)` (`src/lib/api.ts:247`) e
`BaseDoOriginal = "cabeca" | "indice"` (`types.ts:1723`). Do lado da tela, `lerDiff`
(`Ide.tsx:536-571`) pede base, diff e arquivo em paralelo: o carimbo e o `somenteLeitura`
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
`PainelGit.tsx:113`. As cores estão em `styles.css:8544-8578` — amarelo para modificado,
verde para somado e não rastreado, rosa para apagado e conflito, violeta para renomeado e
copiado.

## 7. O diagnóstico vem do portador do projeto

`Portador::detectar` (`problemas.rs:57`) olha a raiz: `Cargo.toml` → cargo,
`tsconfig.json` → tsc, `package.json` → tsc, nada → nenhum. Não há instalador nem
adivinhação; a lista de problemas é o que o compilador daquele projeto confessou.
`linha_de_comando` (`problemas.rs:73`) é onde mora o detalhe do Windows: `npx` é um
`.cmd`, e um `.cmd` não é executável — chamar `npx` direto é o «não encontrado» que a tela
leria como projeto quebrado, por isso `npx.cmd` (`cfg!(windows)`).

`rodar` (`problemas.rs:450`) solta o processo e entrega a colheita a `colher` (`:390`), que lê
stdout e stderr **ao mesmo tempo** — o stderr numa thread própria, porque os dois tubos do Windows
têm dezenas de quilobytes e um `cargo check` grande passa disso só de JSON (§19.2) — e emite o
evento `ide-problemas` (`problemas.rs:16`), com o corpo `Corrida` (`problemas.rs:108`) dentro: `andamento` com o
que já foi traduzido, `pronto` com o código de saída e com o veredito de `sem_laudo` (`:123`).
A lista cresce enquanto o compilador
trabalha — é por isso que um `cargo check` de um minuto não é uma tela parada.
`ler_cargo` (`:139`) entende o JSON do `--message-format=json`, com o `span` primário
mandando sobre os filhos; `ler_tsc` (`:197`) entende `file(line,col): error TSxxxx: texto`;
`ler_linha` (`:227`) escolhe o analisador pelo portador, e nada que não se encaixe vira
linha na lista (o teste `texto_solto_na_saída_nao_vira_problema`, `:647`, fecha isso). Uma
linha clicável que levasse a posição errada custaria uma edição no lugar errado.

## 8. A tela, ao lado da conversa

O palco é `"orbe" | "grafo" | "ide"` (`App.tsx:287`) — e não um nome novo de folha: a IDE é
mais uma das coisas que a janela mostra, com a barra de pedido sempre visível ao lado.
`const Ide = lazy(...)` (`App.tsx:59`) mantém o CodeMirror fora do chunk de entrada
(§12). O botão do cabeçalho (`App.tsx:2287-2293`) tem `aria-pressed` e o título troca entre
`app.ide` e `app.orbe`; o `palco` ide veste a classe `stage stage--ide` (`App.tsx:2255`), e é ela que libera a
grade larga (`styles.css:4678-4683`, `max-width: none`). A segunda linha dessa grade é o que
dá altura ao editor: `grid-template-rows: auto minmax(0,1fr) minmax(96px,26vh) auto`
(`styles.css:4686`). Sem ela o `.stage-core` caía na linha `auto` do `.stage` (`:210`) e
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
(`arrastar`, `Ide.tsx:802`) e o centro com editor + rodapé (Terminal, Problemas). A barra de
estado embaixo tem o projeto, a linguagem, salvo/não salvo, **a posição do cursor**
(`Ide.tsx:1261`, medida por `onCursor` em `:1089` e `:1105`), a contagem de abas no singular
quando é uma (`ide.umaAba`, `Ide.tsx:1304`) e o botão «Perguntar sobre este arquivo»
(`Ide.tsx:1288-1298`), que escreve
`/nome-do-arquivo ` na barra de pedido do assistente — o atalho de slash já existia, e é
por ele que a conversa entende de qual arquivo a pessoa fala. Não é um prompt escondido: é
texto no campo, editável antes de enviar.

O projeto e as abas são persistidos (`lib.rs:53-55` carrega `ide::Projeto::carregar`,
o comando `ide_abas` (`commands.rs:3973`) grava a sessão; o `abrir` de `projeto.rs:92` limpa as abas quando a raiz
muda, `projeto.rs:108` mantém no máximo 10 recentes com `TETO_RECENTES`): reabrir a janela
devolve onde a pessoa estava. As abas de diff ficam fora dessa lista, de caso pensado
(`Ide.tsx:273-277`): o que elas mostram é uma leitura do git de agora, e reabrir uma janela com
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
| **M-I4** | `Cargo.toml` conferido depois de `tsconfig.json` (`problemas.rs:58-63`) | `a_raiz_decide_quem_é_chamado` — «o portador compilado manda sobre o interpretado»: o `assert_eq!` com `Portador::Cargo` em `problemas.rs:541` dizia `left: Some(Tsc)`, `right: Some(Cargo)` (re-derivado em 2026-12-15 no fim da passada da pintura; `:475` e `:465` eram as linhas de antes, quando o arquivo tinha 900 linhas). **Não pegou de primeira**: ver o texto abaixo |
| **M-I5** | o degrau `pwsh` de `casca` (`src-tauri/src/ide/terminal.rs:88`) | `casca_escolhe_o_powershell_moderno` — 1 vermelho, 67 verdes |
| **M-I6** | o `truncate(TETO_RECENTES)` (`projeto.rs:108`) | `recentes_nao_passam_do_teto` — 1 vermelho, 67 verdes |
| **M-I7** | os dois prefixos de `Base` trocados em `original` (`git.rs:365-366`): cabeça virou `":caminho"` e índice virou `"HEAD:caminho"` | `git_real_roda_e_a_tela_lê_o_que_ele_fez` — `assertion \`left == right\` failed: encenado é o índice, que já levou o 2`, `left: "1\n"`, `right: "2\n"` em `git.rs:751` — 1 vermelho, 19 verdes. Revertido pelo backup, o `sha256sum` voltou `42905a46…a14a98` e o módulo fechou `20 passed; 0 failed` |

M-I4 saiu **verde** na primeira aplicação, e isso era um buraco nosso, não do mutante: o
teste de detecção escrevia `package.json` e depois `Cargo.toml`, nunca `tsconfig.json` — a
prioridade entre o projeto compilado e o projeto tipado não estava segurada por nada. O
teste (`problemas.rs:527`) foi estendido com o `tsconfig.json` sozinho (responde tsc) e com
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
  igualada lendo `40 linhas iguais` (a frase vem de `FRASES`, `gramaticas.ts:372`, não do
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
`vite.config.ts:36-79` para o que esta frente criou: `gramaticas` (7, `:38-51`, com o `maxSize`
90.000 em `:50`, deixando `@lezer/common|highlight` fora porque são o núcleo do editor) e
`editor` (5, `:52-61` — CodeMirror, xterm, `@lezer` e o apoio que nada mais alcança) — com
`react` (4, `:62-66`), `markdown` (3, `:67-74`) e `vendor` (2, `:75-79`) logo abaixo, na mesma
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
  ([`execucao.rs` naquela forma](file:///C:/Aether%20AI/src-tauri/src/mcp/execucao.rs#L1628) — escrito na linha 1007 daquele dia; hoje o teste mora em `:1628`
  e não tem mais essa régua, ver a décima segunda leitura de `MCP.md`): ele dava ao Parar 120 ms
  de antecedência contra um `ping -n 2` escrito com `>nul` — e `ping` de loopback com `>nul` leva ~0,13 s,
  medido no tubo; a marca nascia antes da parada, então o verde dependia de o `spawn_blocking` atrasar, e
  não da árvore ter caído. Cinco corridas isoladas dele: 5/5 verdes em 1,74–1,76 s. O conserto — medir o
  processo em vez do relógio — foi feito adiante, na mesma frente do eco do filho.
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
- ~~**Sem diagnóstico inline**~~ — **corrigido, medido na janela em 2026-12-14 (§18)**: a fila do
  portador desenha a ondulina e a marca de raia no arquivo aberto, na linha e coluna nomeadas.
  `@codemirror/lint@^6.9.8` agora está declarado em `package.json:31`; antes ele só aparecia no
  grafo de carona no `@codemirror/autocomplete`, e contar com um pacote que o manifesto não nomeia
  é o tipo de dependência que some numa atualização de outra coisa.
- ~~**O portador pode ser um impostor silencioso**~~ — **corrigido, medido na janela em 2026-12-15
  (§19)**: sem o compilador instalado, o `npx.cmd tsc` caía no pacote-brincadeira `tsc`, falava no
  stdout e a tela anunciava «Nenhum problema relatado» sobre um laudo que nenhuma ferramenta
  escreveu. A colheita agora mede o que nenhuma régua traduziu (`problemas.rs:357`), guarda essas
  linhas no rodapé (`:248`) e manda o veredito `sem_laudo` (`:265`) para a placa do painel
  (`PainelDeProblemas.tsx:189`). Na mesma função foi achado um buraco pior — o stderr era lido até
  o fim antes do stdout, o que trava qualquer `cargo check` grande no tubo (§19.2) — e ele também
  está fechado. O texto abaixo é o de quando o buraco existia: `rodar` guardava só o stderr como
  `saida` (forma antiga de `problemas.rs`, re-derivada no §19), e o código de saída 0 parecia um
  laudo limpo. Medido em §18.2.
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
  `trocar_de_projeto_esvazia_as_abas` (`projeto.rs:212`) garante que isso é regra, não acidente.
  Multi-projeto na mesma janela não foi feito, e a janela nova já existe no aplicativo.
- **A aba de diff não se edita e não sobrevive**: as duas colunas nascem com
  `EditorState.readOnly.of(true)` (`DiffDeCodigo.tsx:121`) — o cursor anda, seleciona e copia, o
  que não existe é a tecla que escreve, porque aplicar uma mudança de diff é decisão de `git`,
  não arrastar texto — e a persistência grava só as abas `tipo === "arquivo"`
  (`Ide.tsx:275-282`), porque reabrir a janela com um diff de anteontem mostraria um estado que
  já morreu. O botão «Editar o arquivo» (`DiffDeCodigo.tsx:246-249`) é a saída prevista.
- **Sem visualizador de binário**: imagem, PDF e `.glb` abrem como recusa legível, não como
  preview.
- **Substituir é em disco**, com o resumo devolvido; não há prévia por arquivo antes de
  aplicar.

Nada disso foi escondido atrás de botão desabilitado: as dez linhas acima são escolhas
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
sem `codeLanguages`. A tabela `LINHAS_DE_CERCA`, com suas 33 linhas (`gramaticas.ts:238`), monta cada descrição com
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
trabalho de novo para o formatter. `recuoDoArquivo` (`EditorDeCodigo.tsx:202`) faz o que o VS Code
faz com `editor.detectIndentation` ligado, que é o padrão dele: as mil primeiras linhas do documento
são olhadas, uma linha da frente com aba é aba, e sem aba o divisor comum das larguras é a unidade,
entre dois e oito; sem linha indentada nenhuma, o idioma responde (`POR_IDIOMA` em `:187` — quatro
para Rust/Python/Java/C#/C/PHP, aba para Go, dois para o resto). Entra no estado da aba no momento em
que ela monta (`:478`, `:491`) e não depois: trocar o recuo no meio de uma edição jogaria fora o
desfazer de quem digita.

**As teclas.** O mapa de casa já trazia metade do VS Code — Alt+seta move linha, Alt+Shift+seta
copia, Ctrl+Alt+seta acrescenta cursor, Ctrl+Enter abre linha abaixo, Ctrl+[ e Ctrl+] indentam,
Ctrl+Shift+\ pula para o colchete — e faltavam exatamente as que a documentação do VS Code registra
e o CodeMirror não tem: **Ctrl+Shift+Enter** abre a linha de *cima* (`linhaAcima`,
`EditorDeCodigo.tsx:96`, no recuo da linha que ela empurra), **Ctrl+L** estende a seleção linha a
linha em vez de marcar uma só vez (`:137`), **Ctrl+Shift+Z** refaz, **Ctrl+Shift+→** é o smart select
(`selectParentSyntax`, `:406`). Uma tecla estava **errada**, não faltando: Alt+Shift+I era
`selectSelectionMatches` — o Ctrl+Shift+L de outra roupa — e o *Add Cursors to Line Ends* do VS Code,
que é o que a tecla significa, não existia; virou `cursoresNoFimDasLinhas` (`:157`). Ao lado do
teclado, **Alt+clique acrescenta um cursor** (`EditorView.clickAddsSelectionRange` em `:366`): o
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
documento **de antes** — o docstring de `changeByRange`
(as linhas 1131 a 1135 de `index.d.ts` de `@codemirror/state`, em `node_modules` — fora da árvore que o registro desta casa aponta) — e a função somava o deslocamento no `from` de
novo, então o segundo cursor inseria cinco caracteres dentro do recuo da linha seguinte e partia o
espaço em dois (`"             "` em cima de `"   amostra * 2"`). O deslocamento agora entra só no
ponteiro, que é a coordenada do documento de depois.

**A precedência na janela.** `App.tsx:550` ganha o `if (e.defaultPrevented) return;` que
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
de desenvolvimento, e a `linguagem` foi derivada como `local/vista.rs:449` deriva: o sufixo depois do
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
(`EditorDeCodigo.tsx:102`), e a medição devolve `20 -> 20`, `doc mudou: false`, `suja: false`, com
**Ctrl+Shift+K** (do pacote), a tecla `x` crua e o **Ctrl+L** ao lado: os três também não mudam uma
aba trancada, e o `Ctrl+L` ainda marca 37 caracteres — selecionar continua livre, que é o que o
VS Code faz com arquivo somente leitura. A segunda é da régua e vale registrar para a próxima: o
caminho `import()` + `EditorView.findFromDOM` **para de funcionar depois de a janela viver tempo
suficiente**, porque o buffer de recursos do WebView2 descarta os URLs do CodeMirror e
`findFromDOM` só reconhece o nó se o módulo importado for a mesma instância — 12 abas abertas,
editores pintados, `findFromDOM` devolvendo nulo para todos. O acesso que não depende de instância
é o que o próprio nó carrega: `node.cmTile` (`@codemirror/view/dist/index.js:1822`), subindo
`parent` até o `DocTile`, que guarda a vista em `.view` (`:1945`). Foi assim que a janela foi medida.

**Trocar de pasta saiu do «fica aberto».** O chip da barra de status (`Ide.tsx:1183`) abre o menu
do projeto, e ele tem o que faltava: «Abrir pasta…» (`:1200`, e o botão do estado vazio em `:847`)
chama `escolherPasta` (`:732`), o `open` do `@tauri-apps/plugin-dialog` importado em `:2`; «Ir ao
arquivo» (`:1204`) abre `SeletorDeArquivos` (`:1310`), que só sabe devolver um *arquivo* (`:1311`);
as recentes (`:1215`, desligadas quando já são a raiz em `:1222`) e «Fechar projeto» (`:1236`, com
`api.ideFechar` em `:748`) completam. `abrirProjeto` (`Ide.tsx:717`) tem quatro chamadores — o
formulário do estado vazio (`:832`), as recentes dele (`:861`), o menu (`:1225`) e o seletor nativo
(`:739`) — e o que decide é o disco: `arvore.rs:211` tranca o que é do Aether e deixa editável o
projeto alheio. O campo `.ide-porta-caminho` só existe no estado vazio, e foi por isso que a régua
abriu a raiz de fora editando o `%APPDATA%\ai.aether.core\ide.json` com o app fechado.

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
([`commands.rs:335-342`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L335)), IDE primeiro e memória
depois, entregue em `memoria:` (`:2536-2539`). O histórico gravado não muda. Só o pedido
digitado traz o contexto (`chat_send`, `:1631-1635`): a agenda, a fila e o agente de fundo
passam `None` em `lancar_turno` (`:1819-1821`), porque não são a pessoa olhando para um
arquivo.

**A tela.** O editor relata a seleção principal (`EditorDeCodigo.tsx:452`) e ganhou **Ctrl+Alt+I**,
o «abrir o chat» do VS Code, que leva o foco à barra de pedido (`:410`; `IntentBar.tsx:170`). A IDE
monta o contexto (`Ide.tsx:252-266`) e o entrega ao `contextoIde` (`App.tsx:203`), um ref e não
um estado: um estado a cada tecla repintaria a conversa inteira. O contexto vai no envio
(`App.tsx:1911`); ao desmontar, a
IDE zera o ref (`Ide.tsx:267`), então fora do palco dela nada vai junto. A seleção carrega a aba de
onde veio: o editor da aba nova não emite nada ao nascer, e a seleção da anterior iria ao modelo
como se fosse desta. Na barra de estado, um interruptor com `aria-pressed` diz o que o assistente vê
— «Assistente vê» ou «Assistente vê 3–9» com seleção — e desliga a partilha (`Ide.tsx:1272-1277`,
guardada em `aether.ide.partilhar`, `:43`); o botão de perguntar religa e leva o foco (`:1292-1294`).

**A edição do agente vira revisão.** Os cartões de escrita e de edição ganharam «Ver na IDE»
(`ToolCard.tsx:21`, usados em `:192` e `:220`), por um contexto React (`src/lib/ide.ts`) provido em
volta da conversa (`App.tsx:2358`). O clique troca o palco para a IDE (`App.tsx:283`) e quem decide a
aba é o git (`abrirDaConversa`, `Ide.tsx:628`): se o arquivo está nas mudanças do `git status`, abre a
aba de diff de duas colunas da §6.1 — exatamente o que o agente mudou contra o índice —; fora de um
repositório, ou sem mudança, abre o arquivo.

### 16.1 Provas

| mutante | o que tira | vermelho medido |
| --- | --- | --- |
| M-C1 | a contenção: `PathBuf::from(&contexto.arquivo)` no lugar de `pastas.resolver(...)` (`contexto.rs:51`) | só `arquivo_fora_das_pastas_nao_entra_no_prompt` |
| M-C2 | a rubrica: `selecao.texto.clone()` no lugar de `segredo::redigir` (`:85`) | só `a_selecao_entra_rubricada_cercada_e_com_teto` |
| M-C3 | o aviso de aba suja: `if false && contexto.sujo` (`:75`) | só `a_aba_suja_avisa_que_o_disco_esta_atras` |
| M-C4 | a ordem: memória antes da IDE em `colado_no_pedido` (`commands.rs:337`) | `a_ide_vai_colada_no_pedido_antes_da_memoria`, `left: Some("MEMORIA\n\nIDE")` |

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
`Ctrl+I` (`EditorDeCodigo.tsx:414`). Acima do editor abre o campo «O que mudar neste trecho?»
(`Ide.tsx:1059`); `Enter` pede, `Esc` ou «Cancelar» solta — inclusive no meio da geração, pelo mesmo
`chat_cancel` do chat. A proposta volta como **edição do documento com o original ao lado**: a visão
unificada do `@codemirror/merge` (`unifiedMergeView`, `EditorDeCodigo.tsx:627`), que já estava no
manifesto para a aba de diff, desenha cada bloco mudado com os botões de aceitar e recusar dele. A
barra acima diz quantos blocos faltam, com «Aceitar tudo» e «Recusar tudo» (`encerrar`, `:643-651`);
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
uma linha na emenda. O comando `ide_editar` (`commands.rs:2759`) reserva o motor como um turno e vai
**direto no motor local**, mesmo com a rota do `opencode` escolhida: um trecho curto sem ferramentas
pelo agente de fora custaria dezenas de segundos (§11 do `ROTA.md`). O modelo é o que já está na
placa, senão o fixado nas Escalas, senão o menor completo (`modelo_para_ferramenta`, `:2792`) —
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
passou, e `src/mcp/` não tem diff — era o relógio do fixture: o `ping` com `>nul` leva ~0,13 s e
escrevia a marca antes do `cancel`, não sobrava janela. Achado e trocado depois (`ROTA.md` §13.2). `npm run build` → entrada 119.044 B. i18n: 1.817 chaves em cada língua, zero
de um lado só, zero placeholders divergentes.

**Não medido.** Nenhuma proposta real foi pedida ao motor daqui — exigiria digitar na janela. A
qualidade do código que o 9B devolve, o tempo de uma proposta e o desenho dos botões por bloco na
tela são o teste dele.

## 18. A ondulina: o que o portador falou chega escrito embaixo do código (2026-12-14)

A fila de Problemas era clicável até a linha, mas o editor não pintava nada — a pessoa tinha de
ler a lista num painel e procurar o lugar no outro. Agora a mesma fila desenha a ondulina no
arquivo aberto, na linha e coluna que o compilador nomeou, com a mensagem pendurada na marca da
raia. Nada aqui é opinião do modelo: é a saída da ferramenta que a pasta já usa (§7).

**A dependência, dessa vez nomeada.** `@codemirror/lint@^6.9.8` entrou no manifesto
([`package.json:31`](file:///C:/Aether%20AI/package.json#L31)). O pacote já aparecia no grafo, mas
só de carona no `@codemirror/autocomplete`; a linha anterior deste documento (§14) dizia exatamente
isso, e contar com o que o manifesto não nomeia é depender da sorte de outra pessoa.

**O mapeamento** ([`EditorDeCodigo.tsx:227`](file:///C:/Aether%20AI/src/components/EditorDeCodigo.tsx#L227)):
`diagsDoPortador` pega a fila do arquivo e devolve `Diagnostic[]` — linha e coluna aparadas no que o
buffer tem (a fila é de antes da última tecla), severidade traduzida, o código do compilador
acrescentado à mensagem (`[TS2322]`) e a ferramenta como `source`. Com o `tsc` o trecho sublinhado é
de **uma célula**: o portador roda `tsc --noEmit --pretty false` (`problemas.rs:93`), cuja saída nomeia
uma posição e fecha `fim: None` (`:218`), e uma ondulina de largura zero não aparece na tela. Onde a
ferramenta nomeia o fim — o `column_end` do cargo, `:186` — a ondulina vai até ele. Inventar o resto
do intervalo seria adivinhar onde o compilador queria dizer.

**Quem corre é o compilador, não o editor**
([`:536`](file:///C:/Aether%20AI/src/components/EditorDeCodigo.tsx#L536)): o `linter` montado aqui não
analisa nada — ele só entrega a lista que já chegou (`:312`). Ele vive num `Compartment` (`:310`)
que fica vazio enquanto a aba não tem problema, então uma aba limpa é pixel por pixel o editor de
ontem, sem raia extra e sem custo no boot; a troca de arquivo derruba o estado montado (`:476`).

**A fila sobe e desce pelo caminho certo.** O painel publica a lista inteira
([`PainelDeProblemas.tsx:110`](file:///C:/Aether%20AI/src/components/PainelDeProblemas.tsx#L110)),
`Ide` guarda em `fila` (`Ide.tsx:154`) e filtra pela aba ativa (`:235`).

### 18.1 As duas mentiras que só a janela real contou

Nada disso apareceu no `tsc`: as duas linhas compilam e passam. Foram medidas na janela, e as duas
estavam erradas.

**A junção.** `Problema.arquivo` vem relativo à raiz (`problemas.rs:23` — «src/ondulina.ts») e a
`chave` da aba é o caminho absoluto que o núcleo respondeu ao `arquivo_abrir`, como o comentário de `arquivo_abrir` em `Ide.tsx:231` avisa: o
`lido.caminho` é o que vira a chave, na linha 297 do mesmo arquivo.
Comparar as duas strings direto, como a primeira versão fazia, deixa o painel cheio e o editor em
branco: **medido 0 ondulinas com 2 problemas na fila**. A correção é o truque que o vigia já usa
para achar a aba de um arquivo modificado (`Ide.tsx:588`): `absolutoDaRaiz` + `chaveDeCaminho`
(`src/lib/caminhos.ts:7`, `:14`), que também equaliza a caixa e o separador no Windows. Depois:
**2 ondulinas e 2 marcas de raia nas linhas 2 e 8**, exatamente as que o `tsc` nomeou, e a aba sem
problema do mesmo projeto continua com **zero** com a fila em 2.

**A limpeza.** O painel zerava a fila no efeito indexado pelo `sinal`, e o `sinal` sobe a cada
mudança da árvore — inclusive a do próprio Ctrl+S, que chama `setSinal` ao gravar (`Ide.tsx:332`).
O resultado medido: nascer um arquivo no projeto apagava a fila inteira e a ondulina junto, no meio
do trabalho de quem estava lendo. A guarda agora é a raiz de verdade
([`PainelDeProblemas.tsx:105`](file:///C:/Aether%20AI/src/components/PainelDeProblemas.tsx#L105)); o
`raiz` veio como prop nova (`:10`, montado em `Ide.tsx:1171`). Re-medido: criar
`src/novo-sonda.ts` com a corrida já feita deixa fila 2 e ondulinas 2 intactas.

### 18.2 Como foi medido, e por que não foi neste projeto

O plano era apontar a IDE para o próprio `C:\Aether AI` e pintar a ondulina de um arquivo-sonda em
`src/`. A janela recusou, e a recusa é a regra: `recusa_da_abertura` (`commands.rs:3851`) fecha a
porta para o fonte do aplicativo («`...` é o fonte do próprio Aether», `ide.raizEFonte`,
`locales/pt-BR.json:1981`) — ler o fonte continua livre, o que não pode é ele virar raiz. A medida
foi então para um projeto de fora: `Temp/aether-sonda/projeto`, com `package.json`, `tsconfig.json`
em `strict`, `src/ondulina.ts` recebendo `string` num `number` (linha 2) e `number` num `string`
(linha 8), `src/limpo.ts` sem nada, e **typescript instalado ali**. A receita está no topo de
[`scratch/cdp-ondulina.mjs`](file:///C:/Aether%20AI/scratch/cdp-ondulina.mjs), que roda a sequência
pela janela — porta da IDE digitando a raiz, rail «Problemas», botão do portador, paleta «Ir ao
arquivo», leitura do `cm-lintRange` e do `cm-lint-marker` — e não por montagem: nenhum clique de SO,
nenhuma captura de tela.

**A folga do portador, descoberta no caminho.** Sem o typescript instalado no projeto, o
`npx.cmd tsc` do portador não acha o compilador e cai no pacote-brincadeira chamado `tsc`, que
imprime «this is not the tsc command you are looking for», sai com código **0** e não compila nada.
O painel mostrou «Nenhum problema relatado». Isso era um buraco de honestidade aberto naquela data:
`rodar` mandava o stdout direto para o parser — linha 278 da forma antiga do arquivo — e guardava só
o stderr como `saida` (linhas 263 e 305 daquela forma), então o que a ferramenta falsificada gritava
nunca chegava à tela, e um código de saída 0 parecia um laudo limpo. Não foi consertado aqui porque a escolha não é de linha de código — é
quanto do que a ferramenta falou vale mostrar. Está na lista do §14.
**Fecho e correção de ponteiro (2026-12-15, re-derivado no fim da passada da pintura):** os três
números acima são da forma antiga do
arquivo. Onde cada coisa está hoje: o stdout ia e vai direto para a régua do portador —
`colher` (`:390`) lê linha por linha em `:417` e entrega cada uma a `ler_cargo` (`:139`) ou
`ler_tsc` (`:197`), sem intermediário; o stderr fica guardado em `Colhida.stderr` (`:240`),
preenchido em `:443`, e só se torna rodapé por `saida()` (`:248`). O que mudou desde esta medida é
que o stdout agora alimenta também o registro de fala crua em `:421-425`, então a fala do impostor não
fica mais sem lugar: ela desce ao rodapé e a placa diz «sem laudo» (`sem_laudo()`, `:265`) — medido
no §19. E a saída do impostor foi remedida no mesmo projeto: o banner vai ao stdout e o processo sai
com código **1** (não 0) — o que só reforça que o código de saída sozinho não segura nada, e é a fala
crua que entrega o impostor.

### 18.3 Provas

Medidas na janela, nesta ordem: fila 2 → ondulinas 2 / marcas 2 / linhas [2, 8] / texto sublinhado
["c", "t"]; aba limpa do mesmo projeto → 0 com fila 2; de volta → 2; hover na marca →
«Type 'string' is not assignable to type 'number'. [TS2322] tsc»; corrigido o arquivo no disco e
rodada de novo → fila 0 e ondulinas 0. O vermelho das duas junções está registrado acima (0 com
fila 2 antes da correção; fila 0 depois de nascer um arquivo), e ele é a prova de mutação deste
capítulo: as duas versões erradas estavam compilando e buildando verdes.

Gates: `npm run build` → `tsc` limpo, entrada **119.044 B** ≤ 160.000 B, 430 ms. Nenhuma linha Rust
mexeu nesta passada, então a suíte de `src-tauri` não foi re-rodada aqui (o último estado contado é
o do §17.1 do `ROTA.md` e o §16.1 deste arquivo). Estado da janela devolvido como estava: `ide.json`
e os dois arquivos de conversa restaurados byte a byte dos backups em `Temp`, e a IDE reaberta em
`E:\teste` com a aba `landing_page.html` — conferido pelo CDP antes do fechamento.

**Medido no §19.5, depois desta passada.** O `cargo` como portador: a fila de um projeto Rust
**pinta** ondulina e marca de raia com a aba aberta — medido 1 e 1 em `src/lib.rs` na janela real,
em 2026-12-15. Com o arquivo fechado a contagem é 0: a ondulina só aparece quando o editor tem o
buffer do arquivo na tela, e a frase que estava aqui não dizia qual das duas metades era.

**Não medido.** A ondulina em arquivo com o buffer sujo — linha e coluna
são as do disco, e aparar no tamanho do texto evita o estouro, mas o deslocamento depois de uma
edição não foi perseguido — e o desenho da tooltip em tela de toque. Também não foi medida a
regra do parágrafo anterior com o `tsc` ausente: a janela que mostrou «Nenhum problema relatado»
era a mesma que, dois minutos depois, com o compilador instalado, mostrou as duas ondulinas.

## 19. A colheita: o impostor perde a máscara e o tubo deixa de prender (2026-12-15)

O buraco do §14 tinha uma linha de descrição e um parágrafo de medida (§18.2). Ao fechar a linha, a
mesma função revelou um defeito maior que o registrado: ela lia o stderr **até o fim** antes de abrir
o stdout. Os dois tubos de um processo no Windows têm dezenas de quilobytes; um `cargo check
--message-format=json` de projeto grande passa disso só de JSON. O filho fica preso na escrita do
stdout porque ninguém lê, o stderr nunca fecha porque o filho não morre, e a placa fica em
«compilando» para sempre — sem lista, sem rodapé, sem erro. Não foi inventado caso: é a forma como
`colher` foi escrita e lida em [`problemas.rs:390`](file:///C:/Aether%20AI/src-tauri/src/ide/problemas.rs#L390).

### 19.1 O que foi medido na ferramenta, antes de escrever a régua

A régua de «linha crua» dependia de saber o que o `tsc --noEmit --pretty false` realmente fala. As
quatro formas abaixo foram medidas no comando, na máquina do dono, em três pastas de fora
([`scratch/sonda-fixtures.sh`](file:///C:/Aether%20AI/scratch/sonda-fixtures.sh), typescript 7.0.2
instalado ali com `npm install` — a quarta linha é a pasta `limpo` com um `tsconfig` que o compilador
não entende). Rodar o script de novo imprime as quatro linhas da tabela; foi o que ele devolveu em
2026-12-15:

| corrida | código | stdout | stderr |
| --- | --- | --- | --- |
| projeto limpo | 0 | **0 B** — nada | 81 B: duas linhas `npm notice run …` |
| dois erros de tipo | 1 | 172 B: `src/ondulina.ts(2,7): error TS2322: …` (2 linhas localizadas) | 81 B: os mesmos notices |
| opção mal escrita no `tsconfig` | 1 | 69 B: `tsconfig.json(1,60): error TS5023: Unknown compiler option 'modulo'.` | idem |
| sem compilador no projeto | 1 | 544 B: o banner `This is not the tsc command you are looking for` com sequências ANSI, mais as três linhas de conselho | 84 B: os mesmos notices, três bytes maiores pelo nome do pacote |

Duas suposições minhas caíram nessa medição, e as duas estavam no código que eu tinha escrito:

- **Não existe «Found N errors» no stdout** com `--pretty false`. Eu tinha aberto um ramo na régua
  para tratar essa frase como contabilidade do compilador. Como ela não acontece, o ramo era código
  morto — saiu, e a regra do `tsc` ficou a mais simples que a saída permite: **linha não vazia que
  nenhuma régua traduziu é fala crua** (`problemas.rs:357`).
- **O erro de configuração nomeia arquivo.** `tsconfig.json(1,60)` cai na lista como linha clicável,
  não no rodapé. A régua não precisa de exceção para ele.

A quarta linha da tabela é o impostor do §18.2, e ela é pior do que foi registrado: o `npx` **não**
respeita o compilador instalado à mão. Com `node_modules/typescript` copiado e um `.bin/tsc.cmd`
escrito por mim, `npx.cmd tsc` ainda caiu no pacote-brincadeira (cache `_npx` da corrida anterior).
Só com o install de verdade — `.bin/tsc`, `.bin/tsc.cmd`, `.bin/tsc.ps1` e `package-lock.json` — o
compilador do projeto venceu. Ninguém precisa disso para consertar a tela, mas explica por que a
saída do impostor aparece em pastas que «têm typescript»: o portador deste aplicativo chama `npx`, e
quem decide o binário é o npm.

### 19.2 O conserto, em três partes

**As duas pontas, ao mesmo tempo** (`problemas.rs:396`). O stderr vai para uma
`std::thread::spawn` própria antes de qualquer leitura no stdout; a mãe fica no stdout traduzindo
lote a lote. A thread devolve o eco já podado, e o `join` só acontece depois que o filho terminou.
O teto de 400 linhas continua (`:399`), e o corte de bytes ganhou função própria (`podar`, `:344`) porque
fatiar no meio de um caractere UTF-8 panicaria a thread da colheita — e o preço do panic seria
perder justamente o texto que explica a falha.

**O registro do que não foi lido** (`Colhida`, `:238`, campo `nao_lidas` em `:241`). Cada linha de
stdout que não virou diagnóstico e que a régua do portador não sabe explicar (`fala_nao_lida`, `:357`)
entra em `nao_lidas` (`:422`), com cap de `2 * FALA_GUARDADA` (`:338`, `:423-424`) — as últimas 80,
porque as que explicam são as do fim. `saida()` (`:248`) emite o stderr primeiro e a fala crua
depois: o que vem do stderr é falha do portador, o que vem do stdout é eco dele.

**O veredito.** `sem_laudo` (`:265`) responde «a lista vazia desta corrida é laudo ou é mudez de
leitor?»: é verdade quando há fala crua **ou** quando o código de saída não é zero. A cláusula do
código não é decoração — o impostor de hoje sai com 1 e o do §18.2 saiu com 0; as duas máscaras
existem, e só a primeira seria pega sem ela. O campo sobe no `pronto` (`:503`, `Corrida.sem_laudo`
`:123`), chega ao front como `semLaudo` (`types.ts:1837`), é guardado no estado do painel
(`PainelDeProblemas.tsx:52`) e decide a placa de vazio (`:189`): «a corrida terminou e nada do que o
portador falou foi entendido como diagnóstico» em vez de «Nenhum problema relatado»
(`locales/pt-BR.json:2029`, espelhado em `en-US.json`). A frase é a mesma para as duas causas porque
a causa única é uma só: quem falou não foi o compilador.

### 19.3 As seis provas que nasceram desta passada

Todas em [`problemas.rs`](file:///C:/Aether%20AI/src-tauri/src/ide/problemas.rs), módulo `testes`
(`:511`), e cada uma com o mutante que a desliga. As linhas são as de hoje: o arquivo cresceu
de 900 para **1.071** com o dedup (§19.5) e com a pintura (§19.6), que trouxeram mais três testes
— `o_diagnostico_repetido_do_cargo_vira_um_problema` (`:972`),
`a_pintura_do_portador_sai_antes_da_regua` (`:724`) e
`a_fala_pintada_chega_na_tela_sem_pintura` (`:910`), que se contam nos §§19.5 e 19.6:

| teste | o que segura |
| --- | --- |
| `a_fala_que_nenhum_leitor_entende_esta_medida_por_portador` (`:693`) | a régua por portador: banner do impostor, prosa de shell e JSON sem `reason` são fala crua; linha em branco e JSON com `reason` não |
| `saida_crua_anuncia_que_o_laudo_nao_existe` (`:766`) | ordem do rodapé (grito antes do eco) e os quatro casos de `sem_laudo`, inclusive **código 0 sobre fala crua** — a máscara medida em 2026-12-14 |
| `o_stdout_que_enche_o_tubo_nao_prende_a_corrida` (`:810`) | 20.000 linhas (~800 KB) por `cmd /c type`, com teto de 15 s (`:806`) contado por `mpsc::recv_timeout`, não por sono: a espera diz «travou no tubo» se travar, e «a colheita morreu» se o worker panejar |
| `a_linha_que_virou_problema_nao_volta_como_fala_crua` (`:867`) | a fronteira do registro: `src/lib.rs(12,5)` vira linha clicável e não sobe para o rodapé; só a linha do impostor sobe |
| `o_grito_do_portador_chega_na_colheita` (`:1035`) | o stderr do processo chega em `Colhida`, com fixture real (`cmd /c echo … 1>&2 & exit 1`) |
| `o_corte_do_eco_nao_cai_no_meio_de_um_acento` (`:1058`) | `podar` num eco de 24.001 B onde o corte cai no meio de um `€`: a string cortada abre no caractere, não depois dele |

O script [`scratch/mut-portador-sem-laudo.sh`](file:///C:/Aether%20AI/scratch/mut-portador-sem-laudo.sh)
aplica cada mutação literal no fonte, corre a vítima e devolve o arquivo da cópia pristine. Vinte e
um mutantes, vinte e um vermelhos — as linhas abaixo são do batimento de 2026-12-15, medido depois
de o dedup do §19.5 e a pintura do §19.6 encostarem o arquivo; cada pânico foi conferido contra a
asserção que começa naquela linha de `problemas.rs`:

| mutante | corte | vermelho devolvido |
| --- | --- | --- |
| M-P1 | `Portador::Tsc => false` | `assertion failed: fala_nao_lida(Portador::Tsc,` em `:697` — a faixa do impostor deixa de ser fala crua |
| M-P2 | `Err(_) => false` no JSON inválido | `fala_nao_lida(Portador::Cargo,` em `:718` — a linha de progresso do cargo deixa de ser eco |
| M-P3 | JSON válido sempre «explicado» (mata a checagem de `reason`) | `JSON sem \`reason\`` em `:719` |
| M-P4 | linha em branco passa a ser fala crua | `assertion failed: !fala_nao_lida(Portador::Tsc, "")` em `:709` |
| M-P5 | cai a guarda `novos.is_empty() &&` | `só sobe para o rodapé o que nenhuma régua leu` em `:895` |
| M-P6 | cap do registro desligado | `o rodapé cresceu sem régua` em `:857` |
| M-P7 | stderr lido até o fim antes do stdout | **15,02 s** e «a colheita travou no tubo» em `:847` (o mutante acrescenta seis linhas acima; o pânico medido sai em `:853:17`) |
| M-P8 | `stderr: String::new()` na `Colhida` | `colhida.stderr.contains("nao achei o pacote")` em `:1051` |
| M-P9 | volta do limite de caractere desligada | pânico de fatiamento em `:352` (`eco[corte..]`) |
| M-P9b | andar para a frente em vez de para trás | `o corte abriu o sinal` (`podado.starts_with('€')`) em `:1067` |
| M-P10 | `nao_lidas.join("\n")` virando vazio | `impostor.saida() == Some("This is not the tsc command")` em `:787` |
| M-P11 | `sem_laudo()` sempre falsa | `código que não é zero sem diagnóstico também é corrida sem laudo` em `:777` |
| M-P12 | `sem_laudo()` só com a fala crua (sem o código de saída) | o mesmo `:777` — o fixture fala só no stderr, então sem o código a corrida parece limpa |
| M-P13 | `if true \|\| vistos.insert(…)` — o dedup desligado | `dois erros reais, cada um dito duas vezes pelo cargo` em `:1017` com **quatro** problemas na fila: linha 2, 2, 3, 3 |
| M-P14 | `… && lote.len() < 1` — o dedup engolindo o distinto | o mesmo `:1017` com **um** problema só |
| M-P15 | `if true { return Cow::Borrowed(texto) }` — o `descorar` desligado inteiro | o `assert_eq!` da faixa medida no impostor, em `:727` |
| M-P16 | cai o `descorar` da ponta do stdout | pânico no **caminho**, em `:948` (`("src/lib.rs", 12)`): a tinta entra no arquivo parseado |
| M-P17 | cai o `descorar` da ponta do stderr | `a pintura chegou na tela` em `:958` |
| M-P18 | terminador `ESC \` da ostentação trocado por `!` | `descorar("\x1b]0;título\x1b\\src/a.tsx")` em `:743` |
| M-P19 | o `i += 1` do Fe de dois bytes virando `{}` | `descorar("fim\x1bM")` em `:748` |
| M-P20 | a faixa do byte final do CSI perdendo `@`–`_` | `descorar("andamento\x1b[2Kpronto")` em `:753` — o `K` de apagar linha para de terminar a sequência |

As duas mutações do dedup quase não entraram, e é isso que a tabela guarda: `if true {` e `if false {`
não compilam — o `HashSet` só aprende o tipo do elemento na chamada `insert`, e sem ela o rustc
devolve `E0282: type annotations needed`. A primeira versão de M-P13 foi `false &&`, que também
compila mas **desliga o `push`** junto com o dedup: a fila veio vazia, e um vermelho por um motivo
que não é o dedup não prova o dedup. O que vale é a guarda sempre verdadeira com o `insert` ainda no
código (`||` de curto-circuito nunca o roda, mas o tipo fica inferível).

Três batimentos, três `md5sum` redondos: o do §19 terminou com o fonte igual ao do início
(`648eb01d3b980357f3237cf2b9c46639`); o de 2026-12-15, com os quatorze de antes da pintura,
terminou igual a ele (`cc61b9666d2e1c3e495fbb9548303b0c`); e o de hoje, com os vinte e um,
terminou em `0f78fefde1fd7a390785a30170ff39f5` — o que prova que nenhuma mutação ficou no arquivo.
M-P7 foi o mutante que quase não entrou: a primeira versão esperava o handle do stderr fechar, e como o `cmd` do
fixture quase não fala no stderr o ciclo fechava rápido demais; a mutação certa é o `read_to_string`
na ponta antes do stdout, que é exatamente o bug que estava lá.

### 19.4 A janela real, e o que ela mostrou

O app nativo de debug, com o vite de pé e `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`,
lido por CDP em [`scratch/cdp-portador-sem-laudo.mjs`](file:///C:/Aether%20AI/scratch/cdp-portador-sem-laudo.mjs):
nenhum clique de SO, nenhuma captura de tela, nenhuma montagem — a pasta é digitada na porta da IDE,
a corrida é o botão do painel, e o `npx` roda de verdade.

| raiz aberta | fila | chips | placa de vazio | rodapé |
| --- | --- | --- | --- | --- |
| `aether-sonda/impostor` | 0 | `0`/`0` | `ide-erro`: «a corrida terminou e nada do que o portador falou foi entendido como diagnóstico…» | 750 B, com as três linhas do npm e o banner `This is not the tsc command you are looking for` |
| `aether-sonda/projeto` | 2 | `2`/`0` | nenhuma (a lista manda) | 206 B de notices do npm |
| `aether-sonda/limpo` | 0 | `0`/`0` | `ide-vazio`: «Nenhum problema relatado.» | 206 B |

Com `src/ondulina.ts` aberto no projeto que compila: **ondulinas 2, marcas de raia 2** — a régua do
§18 continua desenhando onde o `tsc` nomeou, e o campo novo não mexeu nela. A máscara velha aparece
na primeira linha da tabela: antes desta passada, era «Nenhum problema relatado.» ali.

**Gates.** `cargo test --lib` → **1.463 passed, 0 failed, 35 ignored** em 11,13 s (eram 1.457 no
fechamento do §13 do `ROTA.md`; os seis testes novos são os da tabela acima). O falso-vermelho
isolado daquela passada, `mcp::execucao::o_parar_derruba_o_processo_do_comando`, correu verde nesta
corrida paralela — verde que não sustentava o diagnóstico de carga: a causa era o relógio do próprio
fixture, medida e trocada depois (`ROTA.md` §13.2). `cargo check --lib` com o fonte
tocado: **zero avisos**. `npm run build` → `tsc` limpo, chunk de entrada **119.044 B** ≤ 160.000 B,
406 ms. Catálogo de idioma: **1.823 chaves** nos dois idiomas, paridade conferida, JSON parseia. O
estado da janela foi devolvido como estava: `ide.json` restaurado byte a byte do backup
`%TEMP%/ide.json.medbak` (raiz `E:\teste`, aba `landing_page.html`), conferido com `cmp`; a árvore do
`tauri dev` desta medição foi derrubada e as portas 5173 e 9222 voltaram a estar livres. Duas coisas
que só o teardown ensinou: enquanto a janela tem uma das pastas aberta, o `rm -rf` do `sonda-fixtures.sh`
recusa o diretório (`Device or resource busy`), então a régua só roda depois de fechar o app; e o laço
precisa do `|| codigo=$?`, porque com `set -eu` o impostor — que sai 1 de propósito — derrubava o script
antes de imprimir a primeira linha.

**Não medido.** O `clippy` como portador numa corrida grande de verdade — o `cargo` foi medido no
§19.5, e o `clippy` é o mesmo caminho de JSON com outro comando (`problemas.rs:82-88`), mas a
corrida dele nunca foi contada. As sequências ANSI do banner aparecem no texto do rodapé e não
são filtradas: na tela elas são invisíveis, e o recorte visual não foi perseguido. O impostor com
código 0 não voltou a acontecer nesta máquina (só com 1), então aquela máscara está segurada pelo
teste de unidade, não pela janela. E o `tsc` fora do Windows não foi rodado.

### 19.5 O `cargo` numa corrida grande de verdade, e o eco que a fila contava duas vezes (2026-12-15)

O §19.4 deixava o `cargo` como portador na lista do «não medido»: a trava do tubo tinha sido provada
com `cmd /c type` de 800 KB, que é a mesma forma de saída aos tubos, mas não com o JSON de um
projeto desta casa. A régua é [`scratch/portador-cargo.sh`](file:///C:/Aether%20AI/scratch/portador-cargo.sh):
monta `%TEMP%/aether-cargo/projeto` fora do fonte do Aether — a janela recusa o próprio checkout
(`recusa_da_abertura`, [`commands.rs:3851`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L3851)) —
com vinte e uma dependências em faixa solta e um erro único de propósito em `src/lib.rs:11`, e roda o
comando exato do portador (`problemas.rs:75-81`) frio, depois de `cargo clean`. A faixa solta não é
estilo: `serde = "=1.0.229"` devolve «version 1.0.229 is yanked» e a corrida morre antes do
compilador — código 101 em 1 s, medido.

**A corrida fria.** Código **101**, stdout **115.002 B** em **145 linhas**, stderr **4.079 B**,
**17.868 ms**. O histograma dos `reason` é **121** `compiler-artifact`, **19** `build-script-executed`,
**4** `compiler-message`, **1** `build-finished`. Os 115 KB passam dos ~64 KB do tubo anônimo do
Windows: é o caso que prendia a colheita antes do §19.2, e a colheita não prendeu — a corrida
terminou e a fila recebeu o que tinha que receber.

**O que os quatro `compiler-message` dizem.** `error E0308 src\lib.rs:11:23 mismatched types`
**duas vezes, byte por byte**, e «For more information about this error…» duas vezes como
`failure-note` sem span. O `ler_cargo` (`problemas.rs:139`) descartou os dois `failure-note` — não
há span primário (`:174`) — e traduziu os dois E0308. O `tests/fio.rs`, que também tem erro de
propósito, não apareceu: com erro na lib, o `--all-targets` para nos alvos de baixo, e bin e teste
nunca foram checados.

**O defeito.** A cópia byte por byte é do `--all-targets`, que checa a lib duas vezes — a lib e a
lib de teste — e cada diagnóstico sai duas vezes. Nada deduplicava: o `colher` empurrava cada
`Problema` traduzido e `PainelDeProblemas.receber` só soma lotes
([`PainelDeProblemas.tsx:57`](file:///C:/Aether%20AI/src/components/PainelDeProblemas.tsx#L57) e
`#L64`). Na janela real, com um erro único na fila, a contagem era **fila=2, chips `2`/`0`** —
medido antes do conserto, com o rodapé de 11.978 B de progresso do cargo.

**O conserto.** Dedup por corrida dentro do `colher`, e ela cabe num `HashSet<Problema>` local: o
`vistos` (`problemas.rs:414`) guarda o que já colhido, o `insert` da linha 428 só deixa passar a
primeira vez, e o derive `Eq, Hash` está na linha 20. O lugar é depois da
régua da fala crua (`:421`) de propósito: aquela classificação olha a linha crua antes de ela virar
problema, e uma cópia repetida não pode virar eco sem tradução. É por corrida, não global — o
painel esvazia no primeiro `rodando` de cada corrida (`problemas.rs:471-481`,
[`PainelDeProblemas.tsx:63`](file:///C:/Aether%20AI/src/components/PainelDeProblemas.tsx#L63)), então
não há o que acumular entre duas.

**A prova.** `o_diagnostico_repetido_do_cargo_vira_um_problema` (`problemas.rs:972`) roda o `cargo`
de verdade num projetinho sem dependências, com dois erros distintos, e conta primeiro o que o
portador disse (`ditas > 2`) para não virar vaca se o cargo um dia deixar de repetir. As duas
mutações que a desligam estão na tabela do §19.3.

**Depois, na janela.** Mesma pasta, mesma régua por CDP
([`scratch/cdp-portador-sem-laudo.mjs`](file:///C:/Aether%20AI/scratch/cdp-portador-sem-laudo.mjs)):
corrida fria → **fila=1, chips `1`/`0`**, rodapé 11.919 B; corrida quente → **fila=1**, rodapé
420 B. Com `lib.rs` aberto no editor: **ondulinas 1, marcas de raia 1** — a fila Rust pinta, e a
frase do §18 que dizia o contrário está corrigida lá. Dois detalhes do pallete que a medição
trouxe: o item se chama pelo nome do arquivo («lib.rs»; o caminho relativo «src/lib.rs» devolveu
«pallete sem o item»), e o menu do projeto precisa de espera por polling — 400 ms fixos já falharam
com o projeto grande aberto.

**Gates.** `cargo test --lib` → **1.464 passed, 0 failed, 35 ignored** em 11,60 s (eram 1.463 no
§19.4; o teste novo é o sétimo da colheita). `cargo check --lib` com o fonte tocado: **zero
avisos**. O estado da janela foi devolvido como estava: `ide.json` restaurado byte a byte do backup
`%TEMP%/ide.json.medbak` (raiz `E:\teste`, aba `landing_page.html`), conferido com `cmp`; a árvore
do `tauri dev` desta medição foi derrubada, as portas 5173 e 9222 voltaram a estar livres e o
`target` do fixture — 164 MiB da corrida quente — foi removido no fim.

**Não medido.** A árvore do próprio Aether como portador: um `cargo check` frio dela seria de
vários gigabytes e o C: está em 99% com 11 GB livres — a régua foi montada numa pasta de fora
justamente por isso. O `clippy` continua sem corrida contada.

### 19.6 A pintura do portador, e o `descorar` na entrada das duas pontas (2026-12-15)

A régua do §19 media a fala crua como ela chega. O que ninguém tinha medido é que ela chega
**pintada**: o `npx` impostor põe a faixa vermelha em volta da frase e em volta do caminho, e o
`cargo` com `CARGO_TERM_COLOR=always` pinta o stderr inteiro. Com a tinta dentro, `relativo_de`
(`problemas.rs:133`) devolve um arquivo com byte de controle no meio, e o rodapé leva `ESC` para
a tela.

**O que foi medido.** [`scratch/pintura-censo.log`](file:///C:/Aether%20AI/scratch/pintura-censo.log),
três corridas com os bytes contados e o `ESC` visto como `^[` por `cat -v`:

| corrida | stdout | stderr |
| --- | --- | --- |
| o impostor — `npx.cmd tsc --noEmit --pretty false` num projeto sem `typescript` | 544 B, 9 linhas, **6 com `ESC`** | 84 B, 2 linhas, **0 com `ESC`** |
| o cargo limpo — `CARGO_TERM_COLOR=always cargo check --message-format=json --all-targets`, saída 0 | 3.870 B, 5 linhas, **0 com `ESC`** | 162 B, 2 linhas, **2 com `ESC`** |
| o cargo com erro — mesmo comando, saída 101 | 13.240 B, 9 linhas, **0 com `ESC`** | 325 B, 4 linhas, **4 com `ESC`** |

A tinta do impostor é `ESC[41m` … `ESC[0m` na faixa e `ESC[96m` em volta de `src/lib.rs`; a do
cargo é `ESC[1m ESC[92m` no `Checking` e no `Finished`, `ESC[1m ESC[91m` no `error:` e
`ESC[1m ESC[93m` no `warning: build failed`. O JSON do stdout sai limpo mesmo com a cor forçada:
a régua nunca viu tinta — quem via era o rodapé, e o caminho parseado.

**O conserto.** `descorar` ([`problemas.rs:285`](file:///C:/Aether%20AI/src-tauri/src/ide/problemas.rs#L285)),
chamada na entrada das duas pontas: `:401` no `acumulado` da thread do stderr e `:419` no laço do
stdout, antes de `ler_linha` (`:227`). Quatro formas, e só quatro — a de controle (`ESC [` até o
byte final `@`–`~`), a de ostentação (`ESC ]` até o BEL ou até `ESC \`), a de dois bytes
(`ESC` + `@`–`_`) e o `ESC` que não abre nada. O byte 0x1b nunca aparece dentro de um caractere
UTF-8 multi-byte, então cortar por ele não abre um acento: a mesma régua que o `podar` (`:344`)
respeita. Sem cópia quando não há tinta — `Cow::Borrowed` na guarda `:287` — porque as duas
corridas do cargo devolvem zero `ESC` no stdout e o `descorar` não pode custar uma alocação por
linha.

Na entrada e não na saída, porque a classificação olha a linha crua antes de ela virar problema:
tirar a tinta só na hora de mostrar deixaria o byte de controle dentro do caminho que a ondulina
aponta. A prova de que é isso está no M-P16 abaixo.

**As duas provas.** `a_pintura_do_portador_sai_antes_da_regua` (`:724`) são treze asserções sobre
`descorar`, todas com byte de fio: a faixa medida no impostor, `error: could not compile`, o
acento ao lado da tinta (`ESC[1mcoraçãoESC[0m`), as duas formas de fechar a ostentação (BEL e
`ESC \`), a ostentação sem terminador — que vai até o fim da linha, e é o único estrago que a
função aceita fazer —, `ESC M`, o `ESC` sozinho, `aESC[31;1mb`, o `ESC[2K` de apagar linha, e
três caminhos sem cópia (`Cow::Borrowed`).

`a_fala_pintada_chega_na_tela_sem_pintura` (`:910`, `#[cfg(windows)]`) é a ponta a ponta: um
`falar.bat` (`type eco.txt` e `type grito.txt 1>&2`) fala pintado nas duas pontas, o `cmd` é
spawnado de verdade e a colheita corre com `Portador::Tsc`. Segura que o diagnóstico pintado vira
**um** problema com `("src/lib.rs", 12)` e mensagem `tipo errado`; que o rodapé leva a frase sem
byte de controle; que `saida()` não tem `ESC` e ainda leva «could not compile `creta` (lib)»; e
que `sem_laudo()`. A fixture se guarda sozinha: um `assert` exige tinta nos dois arquivos antes
da corrida, ou devolve «fixture sem tinta não prova nada» (`:928`).

**Os seis mutantes.** M-P15 a M-P20, na tabela do §19.3 — um para desligar o `descorar` inteiro,
um por ponta do tubo, e um por forma de sequência que ficou sem prova (o terminador `ESC \`, o Fe
de dois bytes, o byte final abaixo do `m` das cores). E a honestidade que eles trazem: **M-P16 não
cai na asserção da pintura, cai no caminho** (`:948`). Com o `descorar` do stdout desligado o
`ESC[96m` entra no arquivo parseado e o par `("src/lib.rs", 12)` deixa de bater — o que prova que
a tinta chega à régua, não que ela chega à tela. Quem prova a tela é o **M-P17**, na outra ponta:
«a pintura chegou na tela» em `:958`. É por isso que a pintura tem uma mutação por ponta e não
uma só.

**Gates.** `cargo test --lib` → **1.469 passed, 0 failed, 35 ignored** em 10,83 s (eram 1.464 no
§19.5: +2 desta pintura e +3 da conta de tokens da ROTA §8, conferidos um a um contra o `#[test]`
de cada arquivo — `opencode.rs` 52 → 55, `problemas.rs` 17 → 19). `cargo check --lib` com o fonte
tocado: **zero avisos**, em 3 min 28 s.

**Uma afirmação que a medição corrigiu.** A doc de `a_fala_pintada_chega_na_tela_sem_pintura`
dizia que `CARGO_TERM_COLOR=always` «pinta as quatro linhas do stderr do cargo» — escrito antes
de medir. Medido, são **quatro com erro de compilação e duas na corrida limpa**; o comentário
agora traz os dois números, e o «zero `ESC` no stdout mesmo com a cor forçada» saiu verdadeiro
(5 e 9 linhas, nenhuma pintada).

**Não medido.** A árvore do próprio Aether como portador, pelo motivo do §19.5. E a pintura de
ferramentas que não são `cargo`, `clippy` nem `tsc`: a régua só conhece as três, então para
qualquer outra o `descorar` é o que sobra — e é por isso que ele é chamado na entrada, antes de
qualquer régua olhar a linha.
