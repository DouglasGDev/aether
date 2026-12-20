# FRONT5 — a barra conhece as telas que nasceram e o `@` nomeia o que a ferramenta lê (tarefa 37)

Frente FRONT, continuação de `FRONT4.md`. O pedido do dono, na palavra dele:
*"as ferramentas ampliar o / e @ pra funcionar de acordo, apenas isso"*.

Arquivos tocados: `src/lib/telas.ts` (novo, 67 linhas), `src/lib/atalhos.ts` (89),
`src/components/IntentBar.tsx` (316), `src/components/AppMenu.tsx`, `src/App.tsx`,
`src-tauri/src/commands.rs` (2354) e as duas linhas 114 de `locales/pt-BR.json` e
`locales/en-US.json`. Nenhum `styles.css`, nenhum outro componente, nenhuma
ferramenta nova.

Nada foi aberto: nenhum app, nenhuma janela, nenhuma captura. O que este doc
descreve é o que está na árvore, lido com `grep -n` nos arquivos de hoje, mais as
o que foi medido (§1, §2, §4) e os gates do §5.

## 1. A tabela de telas saiu do menu — `src/lib/telas.ts`

`FRONT4.md:7` registrava que o menu não precisou ser tocado porque `TelaAjuste`
já era exportado dele. Isso deixou de ser verdade nesta onda: a tela `rede`
nasceu dentro do menu (`menu.conexoes`) e a barra continuou com a lista antiga.
Duas listas de telas em dois arquivos é o modo como uma tela nova fica invisível.

A tabela inteira (`TelaAjuste`, `Tela`, `SECOES`, `TELAS`) mudou-se para
`src/lib/telas.ts`, que é dado puro e não componente. O motivo de ser um arquivo
de `lib/` e não uma exportação a mais do `AppMenu.tsx`: `src/lib/atalhos.ts` é
camada de lógica e não importa `.tsx` nenhum — apontar a barra para o componente
seria inverter a camada para cima do registro.

- `telas.ts:3` `TelaAjuste` — as dezoito telas de hoje (treze na roda desta folha).
- `telas.ts:33` `SECOES` — as quatro seções do menu, 18 itens hoje.
- `telas.ts:77` `TELAS` — `SECOES.flatMap(...)`: a mesma lista, em fila, sem
  seção. É daqui que a folha do `/` nasce.
- `AppMenu.tsx:3` importa `SECOES` e `TelaAjuste` de `../lib/telas`; `App.tsx:4`
  importa só o tipo. O menu continua desenhando `SECOES` como desenhava.

**MEDIDO**: `git show HEAD:src/components/AppMenu.tsx | grep -c 'tela: "'` = **12**
telas no menu de ontem; `grep -c 'tela: "' src/lib/telas.ts` = **13** hoje (`rede`
é a décima terceira).

**DELTA, lido em 2026-12-19 com a janela aberta**: o painel do menu na tela tem as
mesmas quatro seções com 4 + 5 + 4 + 5 = **18** itens (`Motor`, `Conexões`, `Local`,
`Sistema`) e a tabela tem 18 linhas — o menu desenhado é a tabela, conferido item por
item contra `src/lib/telas.ts`, incluindo a ordem. Das treze daquela roda para as
dezoito de hoje houve cinco telas criadas por outras folhas (`canais`, `agenda`,
`acoes`, `agentes`, `bancada`: `git show d398a79:src/lib/telas.ts` devolve **17**), e
a roda da engrenagem acrescentou exatamente **uma**, que é a própria `ferramentas`. O
**13** do parágrafo acima continua sendo a leitura da roda, não a de hoje.

## 2. O `/` deriva da tabela — `src/lib/atalhos.ts`

`listaDeAtalhos` (`atalhos.ts:44`) tinha oito linhas escritas à mão ao lado do
menu. Agora ela deriva (`atalhos.ts:45`) uma porta por tela de `TELAS`, menos
`bancada`, e as quatro mãos que não são tela (`bancada`, `parar`, `compactar`,
`grafo`) continuam listadas uma a uma porque cada uma chama uma `Mãos` diferente.

`bancada` fica de fora da derivação porque o nome é da ação de rodar, não da
tela: `rodarBancada()` entra na mão de `/` em `App.tsx:1635`. A folha da bancada tem
abridor próprio — `setShowBancada` em `App.tsx:1623` — e continua sem nome na barra — quem quer a
janela aperta o menu; quem aperta `/bancada` quer o botão. Isso é escolha, não
descuido, e está escrito no comentário de `atalhos.ts:38-43`.

**MEDIDO** com `node scratch/mede_atalhos.mjs` (empacota `atalhos.ts` com o vite
do projeto, injeta um `Proxy` de mãos vazias e apaga a própria saída):

```text
ATALHOS: 16
→ bancada, parar, compactar, modelos, runtime, geracao, ajuste, servidores,
  bancos, rede, pastas, memoria, base, voz, idioma, grafo
repetidos: nenhum
/-re → rede          /-ba → bancada, bancos, base
/-me → memoria       /-id → idioma
Enter "/rede" → rede        Enter "/bancada" → bancada
Enter "/n" → escreve no pedido     Enter "/rede x" → escreve no pedido
```

`git show HEAD:src/lib/atalhos.ts | grep -c 'nome: "'` = **8** é o antes: das 12
telas de ontem, quatro tinham porta (`modelos`, `bancos`, `memoria`, `base`) e
oito não. Das 13 de hoje, doze têm nome digitável — as oito que estavam
invisíveis (`rede`, `runtime`, `geracao`, `ajuste`, `servidores`, `pastas`,
`voz`, `idioma`) ganharam a sua, e a décima terceira (`bancada`) continua pelo
nome da ação, como dito acima. Nenhuma repetida: a derivação não colide com as
quatro ações porque `bancada` é a única tela excluída.

`Record<TelaAjuste, () => void>` (`App.tsx:1605`) é o que fecha o circuito: se
nascer uma tela nova em `telas.ts` sem abridor em `App.tsx`, o `tsc` recusa o
build antes de qualquer teste.

## 3. A folha anda junto com a seta — `src/components/IntentBar.tsx`

Dezesseis linhas não cabem na folha: `styles.css:698` `.intent-folha` tem
`max-height: min(46vh, 320px)` (`styles.css:707`) e `overflow-y: auto`, e a
contagem de linhas era o dobro quando a lista tinha oito. A seta já mudava o
`.ativo` (`IntentBar.tsx:169`), mas quem usa o teclado não vê a classe mudar — vê
uma lista que para de responder.

`IntentBar.tsx:117-132`: o efeito lê `lista.current` (`:62`, preso em `:226`),
pega o filho de índice `ativo` e mede os dois retângulos. Rola só o que falta, e
só dentro da folha (`IntentBar.tsx:130`):

```ts
if (topo < 0) quadro.scrollTop += topo;
else if (fim > 0) quadro.scrollTop += fim;
```

`scrollIntoView` faria a mesma conta, mas anda todos os ancestrais roláveis — e o
palco de conversa é um deles. O hover (`IntentBar.tsx:241`) também chama
`setAtivo`, e não mexe no quadro: a linha sobre o cursor já está visível, então
as duas condições ficam falsas.

**ALEGADO, não medido**: que a folha de fato estoura os 320 px na tela. O número
vem de `styles.css:707` lido, não de um pixel renderizado; nenhuma janela foi
aberta nesta roda, e o projeto não tem test runner de front (nem vitest nem jest
em `package.json:19-26`) — o gate do front é o `tsc` do `npm run build`. Ver
§6, item 1.

## 4. O `@` escreve um nome que o modelo leu — `src-tauri/src/commands.rs`

O `@` escreve texto puro no pedido: quem resolve é o modelo, e o núcleo não tem
parser de menção. Então a menção só "funciona de acordo" se a palavra que ela
escreve estiver no prompt. Havia duas divergências:

- **Conexões de banco**: certo antes e depois. `conexao` é argumento obrigatório
  de oito das nove ferramentas de `bancos/ferramentas.rs` (`:30`, `:41`, `:58`,
  `:71`, `:84`, `:98`, `:111`, `:124`) e o valor é o nome do cadastro — que é o
  que `App.tsx:1288` já escrevia.
- **Pastas**: errado. A barra escrevia `pasta.nome`, que é o último trecho do
  caminho (`commands.rs:230`), e o prompt listava só os caminhos
  (`commands.rs:1162`, antes: `.map(|r| r.display().to_string())`). O modelo
  recebia `@docs` sem nunca ter visto a palavra `docs`, e o `resolver` de
  `local/pastas.rs:127` não aceita nome de raiz — ele junta o texto relativo à
  primeira raiz, então `docs` vira `<primeira raiz>/docs`, que não é a pasta
  concedida.

O conserto é de uma função: `nome_da_raiz` (`commands.rs:282`) passou a ser a
fonte única do nome — a vista que a barra desenha (`commands.rs:241`) e a linha
que o prompt ensina (`pasta_nomendada`, `commands.rs:304`) chamam a mesma função,
e o bloco de pastas (`commands.rs:1159`) agora escreve `nome (caminho)`. O texto
do idioma, nos dois catálogos (`locales/pt-BR.json:114`, `locales/en-US.json:114`),
diz ao modelo que quando o pedido chama uma pasta pelo nome é aquela que a pessoa
quer, e que o caminho entre parênteses é onde ela está.

Por que escrever o nome e não o caminho: **MEDIDO** com o mesmo instrumento,
`buscaDeMencao("olha @C:\\Aether AI")` devolve **`nenhuma`** — o token do `@` para
no espaço (`atalhos.ts:86`, `/@([^\s@]*)$/`). Um caminho com espaço fecharia a
folha no instante em que a escolha é inserida, e é o que `FRONT4.md` já registrava
como item 9 (`FRONT4.md:248`). O nome curto continua sendo o que se escreve;
o que mudou é que agora ele significa alguma coisa para quem lê.

Testes novos (`commands.rs:2323`, `commands.rs:2349`) e a prova de mutante:

| Mutante | Resultado |
|---|---|
| `pasta_nomendada` devolve só o caminho (o comportamento de antes) | **vermelho** em `commands.rs:2349`: `left: "C:concedida\\docs"`, `right: "docs (C:concedida\\docs)"` |
| `{lista}` trocado por `{list}` em `locales/pt-BR.json:114` | **vermelho** em `commands.rs:2339`, com a frase inteira impressa — o buraco esquecido fica visível no texto |
| `commands.rs:1162` volta a `.map(\|r\| r.display().to_string())` | **verde** — a suíte não enxerga o ponto de uso |

A terceira linha é um ponto cego registrado, não um sucesso: `run_chat_turn` pede
`AppHandle`, então nenhum teste offline chega à linha que monta o prompt. O que a
suíte garante é a função e a frase do idioma; a linha que as junta é de leitura.

## 5. Gates

- `cargo test --lib` → **`906 passed; 0 failed; 12 ignored`** em **14,95 s** = censo
  **918**.
- `cargo check --all-targets` com `touch src/commands.rs` antes →
  **`Checking aether v0.1.0`** impresso, `Finished` em **4,80 s**, **zero** linhas
  de `warning:`. (A corrida anterior, cacheada, disse só `Finished in 12,67 s` e
  não mede nada — foi refeita por isso.)
- `npm run build` → **`✓ built in 760 ms`**, chunk de entrada **77.872 B** contra
  o teto de 160.000 B. O número não se moveu entre as duas corridas da roda
  (antes e depois da frase nova no `locales/`), e os chunks de idioma mexeram só
  eles: **58,63 → 58,78 kB** (`en-US`) e **60,72 → 60,87 kB** (`pt-BR`). É a
  prova de que o texto novo não voltou para dentro do bundle de entrada.

**Deriva de censo, registrada sem reescrever a linha anterior**: a última
passagem do maintainer em `PLANO.md` (décima sexta leva) escreveu **916** como o
censo, lido de `886 + 30`. A contagem de hoje é **918** — os dois testes novos de
`commands.rs` nasceram depois daquela leitura. Não se refaz o número de uma
rodada passada; anota-se o delta.

## 6. O que ficou de fora, e por quê

1. **A janela.** §3 desta roda deve o que `FRONT4.md` já devia:
   o teclado rolando a folha nunca foi visto num app real. Isso é da tarefa #6.
2. **`fonte` não tem chip.** Seis ferramentas de banco exigem a tabela
   (`bancos/ferramentas.rs:41,58,71,84,98,111`) e nada na barra a oferece: o
   caminho oficial é chamar `bancos_tabelas`. Pôr cada tabela dentro do `@`
   significaria abrir conexão de rede a cada cadastro, na hora de digitar — e
   ler o cadastro sem o dono pedir seria inventar dado. Ficou como está.
3. **Nome de pasta repetido.** `nome_da_raiz` é o último trecho, então
   `C:\projetos\docs` e `C:\work\docs` viram os dois `@docs`. O prompt agora
   mostra as duas linhas com caminhos diferentes, e o modelo pergunta ou escolhe;
   antes ele não tinha nenhuma das duas informações atreladas ao nome.
4. **O chip do modelo.** `App.tsx:1288` oferece o modelo carregado, e
   nenhuma ferramenta tem argumento de modelo (`local/memoria.rs` e
   `local/base.rs` não pedem id nenhum). É prosa do pedido, não handle — fica
   porque dizer `@modelo` numa frase faz sentido para quem lê.
5. **Ferramentas de terceiros.** O que um servidor MCP expõe vem do fio
   (`mcp/manager.rs`), schema incluído. Não há o que nomear na barra sem
   inventar uma semântica que o servidor não promete.
6. **`/bancada` abre a bancada?** Não: roda (§2). Registrado como escolha.
