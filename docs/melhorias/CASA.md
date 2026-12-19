# CASA — cada conversa tem onde morar (tarefas 40 a 44)

Frente aberta pelo pedido do dono de que a conversa deixe de ser um rolo de
mensagens sem lugar: **a conversa ganha pasta própria**, a IDE acompanha a
conversa, o prompt diz ao agente onde o trabalho acontece e a tela mostra a pasta
onde ela está. As quatro pontas são uma coisa só — disco (`conversas.rs`),
autorização (`commands.rs`), tela (`Ide.tsx`, `Chats.tsx`, `App.tsx`) e palavra
(`bloco_de_pastas`) — e cada uma delas só vale se as outras três acompanharem.

O censo do que a frente escreveu: `conversas.rs` são **1.327 linhas** com
**33 testes**, seis deles desta frente (`:678`, `:703`, `:722`, `:758`, `:778`,
`:820`); `commands.rs` são **4.084 linhas** com **7 testes** desta frente
(`:3917`, `:3943`, `:3953`, `:3977`, `:3991`, `:4032`, `:4061`). A cerca do fonte
não é nova: `local/proprio.rs` (**180 linhas**, **6** testes, `:129` a `:171`) e a
poda do estado no arranque (`ide/mod.rs`, **152 linhas**, **4** testes em `:103`,
`:119`, `:130`, `:145`) vieram da tarefa #30 e esta frente os ligou ao caminho da
conversa. Na tela:
`Ide.tsx` **1.132**, `Chats.tsx` **249**, `App.tsx` **2.637**, `src/lib/types.ts`
**1.757**, `src/lib/api.ts` (`:166-168`), `src/styles.css` (`.chats-pasta`
`:5432`, `.ide-aba-cadeado` `:7564`, `.ide-menu-recentes` `:7777`,
`.ide-porta-caminho` `:8866`, `.ide-recente-nome` `:8913`) e **cinco chaves novas
por idioma**: `conversa.pastaDeTrabalho` (`:120`), `conversas.pasta` (`:1001`),
`ide.abrirProjeto`, `ide.abrirPasta` (`:1918`) e `ide.raizEFonte` (`:1921`) nos
dois catálogos.

## 1. O modelo: uma autorização, um lugar

A árvore já tinha um único dono para a palavra "disco": `local::pastas::Pastas`,
o `pastas.json`. Esta frente não criou uma segunda autorização — ela deu a cada
conversa um **lugar dentro** do que já estava liberado, e amarrou a IDE, o prompt
e a lista de conversas a esse lugar. As três regras que sustentam isto:

1. **A ficha da conversa conhece a pasta dela.** `Ficha.pasta`
   ([`conversas.rs:50`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L50)) é
   `Option<PathBuf>` com `#[serde(default)]`, e `Conversa.pasta`
   ([`:71`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L71)) é o mesmo campo
   dentro do arquivo de histórico — com a palavra do próprio campo: *"Não é
   autorização: autorizar é o papel de `pastas.json`"* (`:69`). Conversa gravada
   antes desta frente não tem a
   chave e abre normal — é o que `uma_conversa_de_antes_da_pasta_abre_e_ainda_recebe_uma`
   (`:722`) segura.
2. **Abrir um projeto é conceder, seguir a conversa não concede nada.** As duas
   intenções entram por `abrir_pasta` (`commands.rs:3889`) com uma `Abertura`
   ([`commands.rs:3839`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L3839)) e
   é ela que decide se a pasta entra no `pastas.json` junto.
3. **O fonte do aplicativo nunca é projeto.** A guarda antiga deixava abrir e
   marcava cada aba como somente-leitura; o que isso produziu foi medido — a
   janela inteira caída no checkout do Aether, um editor em que nada se edita. Ler
   o fonte continua livre; o que passou a ser recusado é ele ser a raiz da IDE
   ([`recusa_da_abertura:3382`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L3382),
   a cerca em `:3393`).

## 2. O disco da conversa (`conversas.rs`)

- **`definir_pasta(id, pasta)`** ([`:414`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L414))
  é a única escrita do campo. Ela pede `id_valido` (a mesma fronteira que
  `renomear` e `gravar` exigem — um id com `../` não escolhe arquivo fora da pasta
  das conversas), exige que a conversa esteja no índice, e **não reescreve quando
  o valor é o mesmo** (`:424-429`): apontar a pasta corre a cada troca de conversa
  e o arquivo de uma conversa longa é dezenas de megabytes — regravar um valor que
  não mudou é o trabalho que congela a janela.
- **`pasta_da(id)`** ([`:442`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L442))
  lê o índice, não o histórico. É o que a IDE pede ao trocar de conversa e o que o
  turno devolve ao modelo como diretório de trabalho.
- **`reconstruir_indice`** ([`:233`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L233))
  carrega a pasta junto com o resto da ficha, então um `indice.json` perdido ou
  envenenado devolve as conversas **com** seus lugares, e o canônico volta a ser o
  nome do arquivo (`:254-256`).
- **`ficha()`** ([`:93`](file:///C:/Aether%20AI/src-tauri/src/conversas.rs#L93)) é o
  único lugar onde a ficha é montada, e ela promete ao disco as chaves que a tela
  lê — `id`, `titulo`, `pasta`, `criada`, `atualizada`, `mensagens`. Isso é
  contrato, não coincidência, e tem teste próprio (§7).

## 3. A abertura (`commands.rs`)

`abrir_pasta` ([`:3415`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L3415)) é
uma função só para dois comandos — `ide_abrir` (`:3457`, o pedido do dono) e
`ide_seguir` (`:3469`, a janela indo atrás da conversa) — porque são uma coisa só:
o projeto aberto é o da conversa na tela, e a conversa na tela é a dona do projeto
aberto. A ordem dentro dela é deliberada:

1. `Pastas::real` canonicaliza antes de qualquer julgamento.
2. `recusa_da_abertura` diz não, com a frase do idioma, **antes** de escrever
   qualquer coisa.
3. Se não estava liberada e foi **pedido**, concede e reata os conectores locais
   (`:3431-3438`) — o agente passa a enxergar o mesmo alcance que a janela.
4. Aponta a conversa ativa para a pasta (`:3442-3445`) **antes** de abrir o
   projeto: se apontar falhar, nada da janela mudou e a recusa é verdadeira. Na
   ordem inversa ficaria um projeto aberto que nenhuma conversa reconhece.
5. Grava `ide.json`.

`ide_fechar` (`:3481`) fecha o projeto e deixa as pastas concedidas onde o dono as
deixou — fechar a janela não é revogar a permissão que ele deu. A poda do
a raiz do app sai da lista em `podar_proprio` no arranque ([`lib.rs:60`](file:///C:/Aether%20AI/src-tauri/src/lib.rs#L60),
`ide::podar_proprio` em [`ide/mod.rs:73`](file:///C:/Aether%20AI/src-tauri/src/ide/mod.rs#L73))
tira do estado salvo o projeto que é o checkout, porque um `ide.json` de versão
antiga acordaria a IDE na própria casa do Aether.

## 4. A tela

- **A porta da conversa.** `Ide` recebe `pasta: string | null`
  ([`Ide.tsx:43`](file:///C:/Aether%20AI/src/components/Ide.tsx#L43)) do App, que a
  lê da ficha da conversa vista
  ([`App.tsx:2297`](file:///C:/Aether%20AI/src/App.tsx#L2297)). O efeito de
  acompanhamento ([`Ide.tsx:615-623`](file:///C:/Aether%20AI/src/components/Ide.tsx#L615))
  só chama `ide_seguir` quando a pasta da conversa é outra que a raiz atual, e um
  `erro !== null` cai na barra de status como selo com o motivo no `title`
  (`ide-status-item--erro`, `:1053`).
- **O projeto na barra de status.** `ide-status-item` (`:993`) é o nome do projeto
  aberto; o menu que sai dele tem "Abrir pasta…" (o seletor nativo), "Ir ao
  arquivo", os recentes com nome e caminho (`ide-recente-nome`, `:1037`) e "Fechar
  projeto".
- **O cartão na lista de conversas.** `chats-pasta`
  ([`Chats.tsx:177`](file:///C:/Aether%20AI/src/components/Chats.tsx#L177)) mostra o
  nome da pasta com o caminho inteiro no `title`
  (`conversas.pasta`), e some quando a conversa não tem lugar — `pasta()` (`:46`) é
  o basename, `null` é "sem pasta".
- **O aviso de que a lista mudou.** `abrirProjeto` chama `onPasta()`
  ([`Ide.tsx:723`](file:///C:/Aether%20AI/src/components/Ide.tsx#L723)) depois do
  `ide_abrir` bem-sucedido, e o App relê só as conversas
  ([`App.tsx:2009`](file:///C:/Aether%20AI/src/App.tsx#L2009)), preservando a
  conversa da tela. **Isto nasceu de medir, não de prever**: sem o aviso a janela
  ficava mostrando o cartão da pasta antiga depois de abrir um projeto — o disco
  dizia `aether-area-um`, a lista dizia `aether-area-dois` (medido na §7, antes e
  depois). O `refresh` inteiro faria a mesma coisa e mais nove pedidos por clique,
  então a lista pede só o que mudou.

## 5. O prompt (`bloco_de_pastas`)

[`commands.rs:329`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L329), chamado
na montagem do turno ([`:2070-2076`](file:///C:/Aether%20AI/src-tauri/src/commands.rs#L2070)).
Duas linhas, nesta ordem:

1. **`conversa.pastaDeTrabalho`** — "Pasta desta conversa — {pasta}. É onde o
   trabalho acontece: arquivo novo, comando de terminal e busca partem daqui,
   salvo pedido contrário."
2. **`conversa.pastasConcedidas`** — a lista do que mais está liberado, cada uma
   como `nome (caminho)`.

A pasta da conversa só entra se **ainda estiver liberada** (`:336-338`): mandar o
modelo escrever num lugar que o dono revogou é trocar de lugar a parede no meio do
turno. `nome_da_raiz` (`:292`) e `pasta_nomendada` (`:314`) são os mesmos nomes que
a barra de status e a lista de recentes mostram — `@Documentos` no pedido e
"Documentos" no cartão são a mesma pasta porque a mesma função os nomeia.

## 6. Ports

`src/lib/types.ts:618-624` (`FichaConversa.pasta: string | null`),
`src/lib/api.ts:188-190` (`ideEstado` / `ideAbrir` / `ideSeguir`) e
`lib.rs:333-336` no registro dos quatro comandos.

## 7. Provas

### 7.1 Mutantes

Cada teste novo da frente foi escrito contra um mutante aplicado, medido, revertido
e conferido por hash. Os números de linha marcados com ✱ são da **árvore mutante**:
deletar linhas desloca o `assert`, e o nome do teste é o que não muda.

| # | Mutante | Caiu | O que ele disse |
|---|---|---|---|
| M-P1 | `ficha()` com `pasta: None` no lugar de `self.pasta.clone()` | `a_pasta_da_conversa_volta_do_disco_e_vai_para_o_indice` (conversas.rs:685) | `assertion 'left == right' failed — left: None, right: Some("C:\\projetos\\landing")` |
| M-P2 | Guarda do "sem mudança não há escrita" fora (conversas.rs:424-429) | `reapontar_a_mesma_pasta_nao_reescreve_a_conversa` :711✱ (pristine :717) | `a mesma pasta apontada de novo não pode regravar a conversa` — com os dois `SystemTime` impressos |
| M-P3 | `id_valido` fora de `definir_pasta` | **sobreviveu** na primeira série (31/31 verdes) | o índice recusava o id antes da guarda; a série fechou o buraco com `um_id_forasteiro_no_indice_nao_escreve_fora_da_pasta_das_conversas` (conversas.rs:778) e o `definir_pasta` no laço de ids de `um_id_com_caminho_e_recusado` — re-medido: :802✱ (pristine :805), **31 passed; 1 failed** |
| M-P4 | Cerca do `Abertura::Seguindo` fora (commands.rs:3875-3880) | `a_ide_que_segue_a_conversa_nao_reconcede_nada` :4067✱ | só essa linha vermelha, 8/9 |
| M-P5 | Cerca do fonte fora (commands.rs:3393-3398) | `abrir_pasta_nunca_e_o_fonte_do_aplicativo` :4035✱ | `o próprio fonte não vira projeto, nem pedido` (scratch/m-p5.log) |
| M-P6 | `.filter(starts_with)` do diretório de trabalho fora (commands.rs:336-338) | `a_pasta_revogada_nao_vira_diretorio_de_trabalho` :3982✱ **e** `sem_pasta_liberada_nao_ha_bloco_de_disco` :3993✱ | **7 passed; 2 failed** — a revogada voltava para o prompt |
| M-P7 | Ordem invertida no bloco (lista antes do trabalho) | `a_pasta_da_conversa_abre_o_bloco_e_a_lista_vem_depois` :3962✱ | `o diretório de trabalho não abriu o bloco: {bloco}` |
| M-P8 | `pasta_nomendada` devolvendo só o caminho | `a_barra_e_o_prompt_chamam_a_pasta_pelo_mesmo_nome` :3924✱ | a barra diz "docs", o prompt diria "C:…" |
| M-P9 | `#[serde(rename = "pastaDaConversa")]` na ficha | `a_ficha_promete_ao_disco_as_chaves_que_a_tela_ler` (conversas.rs:820) | `a ficha mudou de chave: {"id":…,"pastaDaConversa":"C:\\projetos\\landing",…} — left: Null, right: "C:\\projetos\\landing"` (scratch/m-p9.log) |

M-P3 e M-P9 não são decoração: o primeiro mostrou um teste que não chegava à
guarda que devia provar, e o segundo é a cerca contra a tela ler `pasta` e o disco
gravar outra coisa — um contrato de fio, que nenhum `tsc` vê.

### 7.2 A janela (`scratch/cdp-area6.mjs`, app real, WebView2 CDP)

Medido na janela do `aether.exe` de desenvolvimento com a folha de estilos e os
comandos do app — nenhum `invoke` solto decide o estado da tela; cada projeto foi
aberto pelo menu da barra de status e cada conversa foi trocada por clique na
lista. As três passadas anteriores a esta foram refeitas por supor o DOM (a árvore
é `div.ide-tree-item`, não `.ide-tree button`) e por chamar comandos por fora, o
que não mexe no que a janela mostra. Nada aqui imprime texto de conversa: a
fotografia é recorte da `.ide` (`scratch/workspace-janela.png`), e as duas
conversas da sonda são vazias, nomeadas pela tela como `sonda-um` / `sonda-dois`.

| Fato | Medida |
|---|---|
| O projeto sobrevive ao arranque | reload: `.ide` nem estava na tela e `ide_estado.raiz` já era `aether-area-dois`; ao entrar na IDE pelo botão da barra, selo `aether-area-dois` e árvore `["outro.txt"]` |
| O nome do projeto na barra | `selo: "aether-area-um"` depois do clique no recente |
| A árvore é a da conversa | `["codigo","nota.md"]` na área um, `["outro.txt"]` na área dois |
| O arquivo do projeto abre editável | clique em `nota.md` → `contenteditable="true"`, aba `nota.md=editavel` (sem `.ide-aba-cadeado`) |
| A lista mostra a pasta adotada | depois de abrir a área um pelo menu: `cartao: {texto: "aether-area-um", titulo: "Pasta desta conversa: C:\\…\\aether-area-um"}` — **sem** a leitura é `aether-area-dois` (pass 4, antes do `onPasta`) |
| A janela vai atrás da conversa | `clique em sonda-dois` → raiz `aether-area-dois`; `clique em sonda-um` → raiz `aether-area-um`; ida e volta, nenhuma mão no menu |
| Conversa sem lugar não move a janela | `sonda-um` antes de ter pasta: selo continua `aether-area-dois` |
| Pasta revogada é recusada, com motivo | `revoke_folder` + clique: `recusa: "C:\\…\\aether-area-um está fora das pastas concedidas"`, `raiz` ficou `aether-area-dois`, `umLiberada: false`, e a árvore não mudou pela metade |
| O fonte do app não é projeto | porta vazia + caminho digitado + submit: `recusa: "C:\\Aether AI é o fonte do próprio Aether: a IDE não abre o aplicativo como projeto"`, `raiz: null`, a porta continua na tela |
| Ler o fonte segue livre | `arquivo_abrir("C:\\Aether AI\\README.md")` → `somenteLeitura: true`, `linguagem: "md"`, `linhas: 576` (o arquivo tem 575 quebras: a última linha não termina em `\n`) |

### 7.3 Gates

- `cargo test --lib` com `touch src/commands.rs src/conversas.rs` antes →
  **`Compiling aether v0.1.0`**, `Finished in 20,46 s`, **`1414 passed; 0 failed;
  34 ignored`** (censo **1448**) em **10,91 s**, **zero** linhas de `warning:`. A
  corrida cacheada anterior (1414/10,76 s) não media o censo de avisos, por isso
  foi refeita.
- `npm run build` → `✓ built in 412 ms`, chunk de entrada **116.481 B** contra o
  teto de **160.000 B**. O `tsc` é o gate do contrato da frente: `Props` de `Ide`
  exige `onPasta`, e `FichaConversa.pasta` é `string | null` — neither optional.

## 8. O que ficou de fora, e por quê

1. **Atribuir pasta a uma conversa sem abrir projeto.** Não há botão "escolher a
   pasta desta conversa" na lista: o lugar da conversa é decidido pela janela
   (`ide_abrir`), porque abrir o projeto e dar a pasta são a mesma intenção. Fazer
   o contrário — escolher a pasta na lista e deixar o agente escrever nela sem a
   IDE ter ido — é o que a `Abertura::Seguindo` recusa.
2. **Pasta por mensagem.** O lugar é da conversa. Uma mensagem não muda de
   diretório no meio de um pedido.
3. **O `arquivo_abrir` do fonte nasce `somenteLeitura: true`.** É a regra da
   frente anterior (tarefa #30), mantida de propósito: ler o próprio código continua
   liberado, o que passou a ser recusado é ele ser raiz da IDE.
4. **Estado restaurado.** A sonda rodou no app de desenvolvimento e mexeu em
   `%APPDATA%\ai.aether.core` (`ide.json`, `pastas.json`, `conversas/`). A
   instância foi fechada e os arquivos voltaram ao instantâneo `pré-teste` por
   hash; as duas conversas de sonda e as duas pastas temporárias de projeto
   (`aether-area-um`, `aether-area-dois`) foram apagadas. A conversa antiga do dono
   não foi tocada — o arquivo dela está byte a byte como estava.
