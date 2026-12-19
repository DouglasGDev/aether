# FOLHA — o registro do que a máquina fez (tarefa 9)

Frente deflagrada pelo pedido do dono: «veja o que temos de top no nosso assistente e
copie e aprimore o nosso com base nesse https://github.com/codeWithNitish01/OpenUltron,
pegue ideias e aprimore o atual... tudo de fato». O ancestral direto é o
`src/ultron/security/audit.py` do referencial (328 linhas em
`scratch/ref/OpenUltron/src/ultron/security/audit.py`), que já faz corrente de Merkle
num SQLite append-only. A cópia é da ideia, não do código. O caminho acima é do clone local,
apagado na limpeza de disco de 2026-12-15 — ele volta a existir clonando o endereço da linha 4.

Lado do Rust, os arquivos tocados por esta frente são `src-tauri/src/registro.rs` (novo,
2196 linhas), `src-tauri/src/local/vista.rs`, `src-tauri/src/mcp/execucao.rs`,
`src-tauri/src/mcp/manager.rs`, `src-tauri/src/mcp/servidor.rs`, `src-tauri/src/commands.rs`,
`src-tauri/src/lib.rs` e `src-tauri/src/ai/provedores.rs` (a guarda de isolamento que o
vermelho desta roda revelou — §10). Lado da tela: `src/components/AcoesDialog.tsx` (novo,
321 linhas), `src/App.tsx`, `src/lib/types.ts`, `src/lib/api.ts`, `src/lib/display.ts`,
`src/lib/telas.ts`, `src/styles.css` e os dois `locales/*.json`.

Nenhuma dependência nova: `rusqlite` (com `bundled`), `sha2` e `serde_json` já estavam no
manifesto. O `git diff --stat src-tauri/Cargo.toml` desta árvore mostra a feature
`oracle-real` da frente de bancos, não crate novo desta frente.

Nada foi aberto: nenhum app, nenhuma GUI. As pixels da folha são §11.

## 1. A corrente, e o que ela cobre

`hash = sha256(anterior ‖ corpo)`, com `RAIZ` = 64 zeros (`src-tauri/src/registro.rs:81`) servindo de
cabeça para a primeira linha (`src-tauri/src/registro.rs:743-745`). O corpo canônico é `corpo()`
(`src-tauri/src/registro.rs:496`) e traz doze campos — `ts`, `conector`, `ferramenta`, `efeito`, `modo`,
`veredicto`, `turno`, `duracao_ms`, `ok`, `alvo`, `segredos`, `bytes`. O `seq` fica de fora
de propósito: ele é dado pelo banco, e uma linha cujo hash dependesse dele não poderia ser
calculada antes do `INSERT` (`src-tauri/src/registro.rs:493-495`). Cada campo entra precedido do próprio
comprimento em `u64` little-endian (`pedaco`, `src-tauri/src/registro.rs:488-491`), que é o que impede
`["ab","c"]` e `["a","bc"]` de virarem os mesmos bytes.

O esquema (`src-tauri/src/registro.rs:623-644`) são catorze colunas e três índices — `ts DESC`,
`(ferramenta, seq DESC)`, `(veredicto, seq DESC)` — exatamente os três recortes que a
consulta aceita.

A transação é `TransactionBehavior::Immediate` (`src-tauri/src/registro.rs:740-742`). O que ela protege
não é um segundo fio deste processo — a `Mutex` do campo `conexao` já protege isso — é um
segundo processo com o mesmo arquivo, que acontece quando a pessoa abre dois Aether. Sob
`DEFERRED` os dois leriam a mesma cabeça e escreveriam duas linhas filhas dela; M-W7 mede
isso (§8). O par dele é `busy_timeout` de 5 s mais `journal_mode=WAL` e `synchronous=FULL`
(`src-tauri/src/registro.rs:1019-1038`).

## 2. O que a linha sabe, e o que ela nunca vê

Uma linha do registro é o que o gate respondeu, não o que a ferramenta devolveu. Os sete
veredictos de `Veredicto` (`src-tauri/src/registro.rs:124-140`, as palavras em `:154-160`) são
`permitida`, `aprovada`, `negada-modo`, `negada-card`, `cancelada`, `caiu-card`, `duplicada` — cinco
recusas com o mesmo peso de um
sucesso, porque a folha que só ganha linha quando a ferramenta roda não responde
«o que ele tentou?». As cinco portas de recusa escrevem no próprio lugar da decisão, em
`mcp/execucao.rs`:

| veredicto | onde nasce | linha |
| --- | --- | --- |
| `negada-modo` | `Veredicto::NegadaPeloModo` em `execucao.rs:252-259` | o modo vetou antes de perguntar |
| `duplicada` | `Veredicto::Duplicada` em `execucao.rs:292-297` | a mesma chamada já estava pendurada — recarga de janela reentrega o pedido (SEC) |
| `negada-card` | `Veredicto::NegadaNaAprovacao` em `execucao.rs:327-332` | a pessoa negou o card |
| `caiu-card` | `Veredicto::CaiuNaAprovacao` em `execucao.rs:335-340` | a espera caiu sem resposta |
| `cancelada` | `Veredicto::Cancelada` em `execucao.rs:246-247`, `:316-323`, `:345-346` | o Parar venceu antes de rodar |
| `permitida` / `aprovada` | `Veredicto::Aprovada` em `execucao.rs:348-350` | o `Decisao` que sai vivo |

As duas mãos que gravam são [`Execucao::recusa`](file:///C:/Aether AI/src-tauri/src/mcp/execucao.rs#L383)
(`execucao.rs:383-394`, uma linha por chamada vetada) e
[`Decisao::registrar`](file:///C:/Aether AI/src-tauri/src/mcp/execucao.rs#L82)
(`execucao.rs:82-86`, chamada por [`Execucao::concluir`](file:///C:/Aether AI/src-tauri/src/mcp/execucao.rs#L541),
`execucao.rs:541-555`, que fecha também o erro da própria ferramenta). A entrada nasce em
`Execucao::abrir` (`execucao.rs:357-379`) no instante em que o pedido chegou, com o
`Instant::now()` ao lado, então `duracao_ms` conta a espera do card — o número que alguém
consulta justamente quando quer saber quanto o assistente ficou parado na sua frente.

Privacidade: a coluna `alvo` é o esqueleto dos argumentos (`esqueleto`, `src-tauri/src/registro.rs:540`,
com `espremer` descendo no máximo `PROFUNDIDADE` = 3 níveis, `AMOSTRA_LISTA` = 3 elementos
e `cortar` marcando o que ficou de fora como `…(+N)` — `src-tauri/src/registro.rs:466-473`). O byte de um
segredo não entra: a coluna `segredos` leva as **classes** detectadas por
`ai/segredo.rs` (`forma.nome()`: `chave-provedor`, `token-jwt`, `chave-privada`,
`token-telegram`, `senha-rotulada`, `codigo-descarte`, `cartao-bancario`,
`valor-do-cofre`) ordenadas e deduplicadas em `nomes_de_formas` (`src-tauri/src/registro.rs:477-483`), e
a coluna `bytes` diz o tamanho real do argumento integral. A folha conta que houve uma chave
de provedor naquela chamada sem carregar a chave.

## 3. Conferir é duas perguntas, não uma

`verificar()` (`src-tauri/src/registro.rs:859-889`) percorre a tabela inteira de `seq` crescente
(`src-tauri/src/registro.rs:860`) e separa os dois defeitos possíveis em `corrente_quebrada`
(`src-tauri/src/registro.rs:950-969`):

- **`elo`** — a linha não nasce da cabeça visível de cima (`acao.anterior != espera`,
  `src-tauri/src/registro.rs:960-962`): apagaram o meio do histórico;
- **`conteudo`** — a linha não bate consigo mesma (`conteudo_errado`, `src-tauri/src/registro.rs:974-979`):
  reescreveram seu texto no disco, ou ela saiu de um vocabulário que este código já não
  conhece. Um `Acao::entrada()` que recusa conta como conteúdo errado — sem ler a linha não
  há como recalcular o fecho, e chamar aquilo de `integra` seria afirmar o que não se
  conferiu.

A primeira linha da tabela nunca é conferida contra a `RAIZ`. Ela pode nascer da raiz (num
histórico que a poda ainda não tocou é o que acontece) ou nascer duma cabeça que a poda
cortou, e as duas situações são legais. O estado sai de `vazia | rompida | cortada | integra`
(`src-tauri/src/registro.rs:865-875`), com `cortada` reservado ao caso previsto — sem defeito algum e a
cabeça nascendo de outra coisa que não a raiz — e `rompida` só para o defeito real. É o
ponto onde o ancestral erra: `verify_chain` do ancestral `audit.py` (linhas 238 a 239 do script de referência, que não está nesta árvore) faz `if not stored_hash:
continue`, ou seja, uma linha sem hash simplesmente não é conferida.

A conferência é sempre a inteira: um recorte filtra as linhas e não o `total` (§6), porque
conferir só o recorte não prova nada.

## 4. A poda não apaga a promessa

`TETO_LINHAS` = 20 000 (`src-tauri/src/registro.rs:86`) e a poda só roda quando `seq % PASSO_PODA == 0`,
com `PASSO_PODA` = 512 (`src-tauri/src/registro.rs:772-782`). Entre duas podas a tabela pode passar do
teto em até 512 linhas, e o doc do constante diz isso em vez de esconder. O `DELETE` usa
`OFFSET teto - 1` porque a linha contada é a que fica.

Uma poda é corte, não defeito: as linhas cortadas viram `podadas = topo - linhas`
(`src-tauri/src/registro.rs:863`) e aparecem na conferência (`Verificacao.podadas`), junto do estado
`cortada`. O teto é campo do `Registro` (`src-tauri/src/registro.rs:649-652`) e não constante de
módulo porque a regra só é conferível passando dela — reimplementá-la num teste provaria a
reimplementação. Por isso `a_poda_so_roda_no_passo_e_o_teto_e_um_piso` e
`a_poda_corta_a_cabeca_sem_quebrar_o_resto` usam um teto pequeno e o `recentes` real.

## 5. Quando o arquivo não colabora

Duas recusas de abertura são mantidas separadas (`enum Recusa`, `src-tauri/src/registro.rs:986-989`): um
banco **ilegível** é posto de lado sob um nome `.danificado-` para o aplicativo voltar a
funcionar, mas um banco de um **executável mais novo** é exatamente o arquivo que a pessoa
quer — movê-lo apagaria o histórico dela porque este binário é que é velho
(`um_banco_de_futuro_nao_e_reescrito_por_baixo`). A nota do que foi posto de lado sobrevive
em `quarentena` (`src-tauri/src/registro.rs:1083`, truncada em `LIMITE_QUARENTENA` = 300) e é devolvida
pela conferência.

Um acréscimo que a tabela recusou não parte a corrente — a linha nunca existiu — mas
incrementa `falhas: AtomicU64` (`recusa_erro`, `src-tauri/src/registro.rs:803-808`), porque um histórico
mudo sobre o próprio buraco não é histórico. O erro do acréscimo é entregue ao contador e
não à conversa (`execucao.rs:76-79`): uma linha que não entrou não muda o que a ferramenta
fez.

`Registro::abrir` (`lib.rs:131-133`) monta um registro por processo, na pasta padrão de
dados locais, e o `Arc` desce pelo `McpManager::new` (`lib.rs:125`).
[`McpManager::registro`](file:///C:/Aether AI/src-tauri/src/mcp/manager.rs#L222)
(`manager.rs:218-223`) é a única mão que a tela usa: um segundo `Registro::abrir` sobre o
mesmo arquivo daria duas noções do que foi feito, e o contador de recusas é por instância.

## 6. Duas portas de leitura, um só recorte

As ferramentas ([`catalogo`](file:///C:/Aether AI/src-tauri/src/registro.rs#L1104),
`src-tauri/src/registro.rs:1104-1127`) são `acoes_recentes` e `acoes_verificar`, ambas
`ToolEffect::ReadOnly`, com os cinco campos de recorte anunciados no esquema. A folha
publicada pelo servidor MCP entra por
`servidor.rs:367` (`.chain(crate::registro::catalogo())`), então quem conecta de fora
pergunta o que foi feito na mesma língua do modelo.

A tela lê por [`acoes_painel`](file:///C:/Aether AI/src-tauri/src/commands.rs#L1964)
(`commands.rs:1964-1984`), registrado em `lib.rs:317`. É `async` com
`spawn_blocking` porque a conferência percorre a tabela toda recomputando cada hash —
dezenas de milhões de bytes de sha256 no pior caso — e a tela relê a folha enquanto está
aberta; na thread da janela isso seria um travamento periódico causado por uma pergunta que
só quer informar. Ela não passa pelo gate de propósito: é o dono do arquivo olhando o que
foi feito nele, e uma consulta sua não é um ato do assistente (o que já é coberto por
`a_consulta_devolve_cartao_e_texto_pela_mesma_conta` — a consulta do **modelo** registra a
si mesma, porque essa é um ato).

O recorte é um só, montado em [`recorte`](file:///C:/Aether AI/src-tauri/src/registro.rs#L1164)
(`src-tauri/src/registro.rs:1164-1192`) e chamado pelas duas portas: `conector`, `ferramenta`,
`veredicto` (recusado se não existir, com a lista), `minutos` (janela relativa a
`agora_ms`) e `limite` (`LIMITE_PADRAO` = 50, `LIMITE_MAXIMO` = 500, recusado em zero e
acima do teto). Duas validações de porta são dois acordos, e um deles sempre fica mais
velho que o outro.

O `Painel` (`src-tauri/src/registro.rs:1262-1266`) traz `itens`, `total` e `corrente` numa chamada só.
Separar em duas leituras daria ao selo um instante diferente do da lista que ele descreve.
O recorte entra nas `itens` e não no `total`: a tela mostra «12 de 4.318», e o número grande
é a folha inteira — esconder o resto atrás de um filtro seria a folha mentindo.

## 7. A folha na tela

`src/components/AcoesDialog.tsx` é uma folha como as outras (`modal` / `modal-card` /
`sheet-head`), aberta pelo menu em Sistema (`telas.ts:63`, `chave: "registro.titulo"`,
`icon: "shield"`) e pelo `/acoes` da paleta, que deriva de `TELAS` sem linha nova. A porta
de abertura é uma linha do `aberturas: Record<TelaAjuste, () => void>` em `App.tsx:1566`:
o `Record` é fechado, então o `tsc` recusa toda tela listada em `TELAS` que não tenha mão
(M-W12). O render preguiçoso está em `App.tsx:2490-2495` (chunk lazy de 5,89 kB, §12).

O que ela mostra, na ordem:

- o selo da corrente (`CORRENTE_KEY`, `display.ts:133-138`), em `aviso` quando
  `estado == "rompida"` **ou** `falhas > 0` (`AcoesDialog.tsx:111`), mais `linhas`,
  `podadas`, `falhas`, e `linha-defeito` com o motivo (`elo` / `conteudo`) quando há
  defeito (`AcoesDialog.tsx:150-155`);
- o aviso de quarentena (`AcoesDialog.tsx:159-164`), quando houver;
- dois pares de filtro: janela (1 h / 4 h / 24 h / 7 d / toda) e decisão, ferramenta e
  limite (`AcoesDialog.tsx:166-233`);
- uma linha por ação com `#seq`, o título da ferramenta, e as marcas data, conector,
  efeito, decisão (tintada), modo, duração, turno, classes de segredo (chip de cadeado com
  o nome das classes no `title`), e resultado; embaixo, o esqueleto com os `bytes`
  (`AcoesDialog.tsx:246-301`).

Nenhuma frase explicativa na tela: controles e estado, como o resto do aplicativo.

A releitura: 250 ms de atraso depois de cada mudança de recorte (`AcoesDialog.tsx:96-99`,
para a digitação no filtro de ferramenta não reconsultar a cada tecla), um relógio de 5 s
enquanto a folha está aberta (`AcoesDialog.tsx:101-105`, `vigia` é argumento) e um botão de
reler.

O selo sobe para o app por `onCorrente` (`App.tsx:2593`), e uma linha só é lida na abertura
(`App.tsx:818-823`) para que uma corrente rompida se anuncie antes de a pessoa abrir a tela
que ela descreve: `marcas.acoes = "aviso"` em `App.tsx:1590-1591`, com `selo` nas
dependências do `useMemo` (`App.tsx:1560-1593`). Uma leitura que falha deixa `selo === null` — o
ponto do menu é a ausência dele, não um verde inventado.

Palavra de máquina viaja, frase traduzida na tela: `efeito`, `modo`, `veredicto` e `estado`
saem crus do Rust e viram texto nos três mapas fechados de `display.ts`
(`VEREDICTO_KEY` `:111`, `MODO_ACAO_KEY` `:122`, `CORRENTE_KEY` `:133`). Uma linha gravada
em português continua legível em inglês. O teto de 500 aparece escrito duas vezes — `LIMITE_MAXIMO`
em `src-tauri/src/registro.rs:97` no servidor, e o `max={500}` do campo com o `Math.min(500, …)` da leitura em
`AcoesDialog.tsx:221` e `AcoesDialog.tsx:227`; a
autoridade é o Rust, e se a tela deixar passar o servidor recusa com a mensagem traduzida.

## 8. As mutações, e o vermelho com nome

Nove mutantes nesta roda. Cada um foi aplicado, medido e revertido; os vermelhos abaixo são
o texto que o `cargo test`/`tsc` devolveu, não o que a intenção dizia.

| mutante | o que saiu de cena | vermelho |
| --- | --- | --- |
| **M-W6** | `.chain(crate::registro::catalogo())` de `servidor.rs:367` | `mcp::servidor::tests::o_cliente_do_aplicativo_descobre_e_roda_uma_ferramenta` em `servidor.rs:843` — 1 vermelho, 12 verdes |
| **M-W7** | `TransactionBehavior::Immediate` em vez de adiado (`src-tauri/src/registro.rs:746`) | `registro::tests::cinco_conexoes_o_mesmo_arquivo_e_a_corrente_fecha` (`src-tauri/src/registro.rs:1989`) — `SQLITE_BUSY` esperado na gravação de `:2006` e contagem errada em `:2016` — 1 vermelho, 36 verdes |
| **M-W8** | condição `veredicto = ?` fora de `Registro::recentes` (`src-tauri/src/registro.rs:823-826`) | `os_filtros_recortam_e_a_injecao_nao_vira_sql` (`src-tauri/src/registro.rs:1614`) **e** `o_recorte_da_tela_e_o_mesmo_da_ferramenta` (`src-tauri/src/registro.rs:2114`) — 2 vermelhos, 35 verdes |
| **M-W9** | recusa de veredicto desconhecido virando nada (`src-tauri/src/registro.rs:1170`) | `um_veredicto_escrito_de_outro_modo_recusa_com_a_lista` (`src-tauri/src/registro.rs:1724`) **e** `o_recorte_recusa_o_que_a_folha_nao_sabe_filtrar` (`src-tauri/src/registro.rs:2156`) — 2 vermelhos |
| **M-W9b** | teto do limite fora (`limite > LIMITE_MAXIMO`) | `o_limite_zero_e_o_limite_grande_demais_recusam` (`src-tauri/src/registro.rs:1709`) **e** `o_recorte_recusa_o_que_a_folha_nao_sabe_filtrar` (`src-tauri/src/registro.rs:2156`) — 2 vermelhos |
| **M-W10** | prefixo de comprimento fora de `pedaco` (`src-tauri/src/registro.rs:493`) | `campos_adjacentes_nao_se_confundem` (`src-tauri/src/registro.rs:1520`) — 1 vermelho, 36 verdes |
| **M-W11** | chave `"caiu-card"` fora de `VEREDICTO_KEY` | `tsc` → `src/lib/display.ts(111,14): error TS2741: Property '"caiu-card"' is missing` |
| **M-W12** | `acoes` fora do `Record<TelaAjuste, () => void>` | `tsc` → `src/App.tsx(1551,11): error TS2741: Property 'acoes' is missing` |
| **M-W13** | `remove_dir_all` fora do `pasta()` de `ai/provedores.rs` | `o_id_que_nao_existe_devolve_os_que_existem` — `left: 2` na corrida e `left: 3` na seguinte (§10) |

Um mutante desta roda não sobreviveu: `campos_que_se_somam_nao_fechariam_o_mesmo_hash` foi
**apagado** depois de M-W10. A asserção dele comparava os `hash` de duas linhas da mesma
corrente, que sempre diferem porque o `anterior` de cada uma é outro — o teste estava verde
com o prefixo de comprimento arrancado e não provaria nada com ele no lugar. A propriedade
já é segurada por `campos_adjacentes_nao_se_confundem` (`src-tauri/src/registro.rs:1515`), que fixa
`b.ts = a.ts` e compara os **corpos** (`assert_ne!(corpo(&a), corpo(&b), "a fronteira entre
campos não separa nada")`), que é a comparação que pode falhar. Um teste decorativo é pior
que nenhum: ele conta no censo.

## 9. A contagem de testes

`cargo test --lib registro::` → **37** testes nas 2196 linhas do módulo. Dois entraram
nesta roda de tela: `o_recorte_da_tela_e_o_mesmo_da_ferramenta` (seis linhas, uma por
veredicto, duas delas com `ts` retrodatado em uma hora; confere que o recorte corta as
`itens` e não o `total`) e `o_recorte_recusa_o_que_a_folha_nao_sabe_filtrar` (veredicto que
não existe, limite zero e limite acima do teto). Os dois são os que M-W8, M-W9 e M-W9b
pegam. Uma terceira que esta roda escreveu — a de fronteira de campos — foi apagada, §8.

A guarda de idioma é real e não decorativa: `todo_veredicto_e_todo_estado_tem_palavra_em_todo_idioma`
chama `idiomas::tem_texto` (`src/idiomas.rs:125-127`), que exige a chave em **todos** os
catálogos e não só no escolhido. E `nenhuma_ferramenta_deste_modulo_tira_bytes_da_maquina`
segura o que a folha promete: as duas portas são `ReadOnly`, os nomes de máquina não têm
espaço e o catálogo tem exatamente duas ferramentas.

## 10. O vermelho que não era desta frente, e a guarda que o fechou

A primeira corrida cheia depois da série de mutações saiu `1218 passed; 1 failed`. Não era
da FOLHA: `ai::provedores::testes::o_id_que_nao_existe_devolve_os_que_existem`, com
`left: 2, right: 1` na asserção de contagem — `provedores.rs:2435` na árvore daquele
momento, hoje `:2439` com as quatro linhas da guarda dentro.

Mecanismo provado em vez de invocado. O `pasta(nome)` daquele módulo montava
`aether-provedores-{pid}-{nome}` e fazia `create_dir_all` **sem tirar o arquivo do
caminho** — o único dos oito auxiliares de *scratch* do crate que não o fazia (os outros
sete, em `adaptadores.rs:527`, `src-tauri/src/ai/base.rs:508`, `catalog.rs:1564`, `compactacao.rs:317`,
`download.rs:1274`, `instalador.rs:565` e `src-tauri/src/registro.rs:1304`, removem primeiro;
`derrame.rs:317` chama `limpar` no início de cada teste). Como o pid é reentregue quando um
processo morre, uma corrida pode herdar o `provedores.json` que a anterior deixou ali. Para
medir isso sem depender de sorteio de pid, o nome foi reduzido temporariamente a
`aether-provedores-{nome}` — caminho fixo, dois processos batendo no mesmo arquivo — e a
suíte rodou duas vezes com a guarda ligada: 41/41 verde nas duas. Com a guarda arrancada, no
mesmo caminho fixo: o mesmo teste vermelho, `left: 2` na primeira e `left: 3` na segunda. O
arquivo cresce uma linha por corrida, que é exatamente o `left: 2` observado.

A correção é a linha que os irmãos já tinham (`let _ = std::fs::remove_dir_all(&raiz);`,
`provedores.rs:1497`) e o nome com pid voltou como estava. Entre a primeira corrida vermelha
e o conserto houve 16 corridas cheias de `cargo test --lib`: 2 vermelhas — as duas no mesmo
teste, uma delas a que deu o nome ao defeito — e 14 verdes; depois do conserto, as duas da
§12, verdes. Somam-se 8 corridas de `mcp::execucao::` (todas verdes) e as 4 de
`ai::provedores::` no caminho fixo: 2 verdes com a guarda, 2 vermelhas sem.

## 11. Copiado, aprimorado, recusado

O censo do `audit.py` (328 linhas, o script de referência que nunca esteve neste repo), ponto por ponto, com o que esta árvore faz de fato:

| o referencial faz | a FOLHA faz | o ganho |
| --- | --- | --- |
| `prev_hash\|ts\|etype\|fj\|preview\|action` por concatenação com `\|` (linhas 129 a 132 do `audit.py` ancestral, fora desta árvore) | doze campos com prefixo de comprimento (`pedaco`) | um `\|` dentro de um campo não move a fronteira dos outros; M-W10 |
| `content_preview` e `matched_text` crus (linhas 67 e 113 do `audit.py` ancestral, fora desta árvore) | esqueleto dos argumentos + **classes** de segredo + `bytes` verdadeiros | o texto que provocou o achado não vai para o disco |
| `verify_chain` com `if not stored_hash: continue` (linhas 238 a 239 do `audit.py` ancestral, fora desta árvore) | `elo` separado de `conteudo`, com a primeira linha fora da comparação com a raiz | uma linha sem hash não é «conferida»; e um histórico podado não é chamado de rompido |
| `prev_hash DEFAULT ''` e nenhuma poda | `podadas` contado, `TETO_LINHAS` = 20 000, `PASSO_PODA` = 512 | a tabela não cresce sem teto, e o corte é previsto, não defeito |
| `BEGIN IMMEDIATE` (linha 126 do `audit.py` ancestral, fora desta árvore) | `TransactionBehavior::Immediate` + WAL + `synchronous=FULL` + `busy_timeout` | mesma ideia, com o cenário de dois processos medido (M-W7) |
| só o que o EventBus publica (linhas 83, 265 e 299 do `audit.py` ancestral, fora desta árvore) | cada chamada gateada — quatro recusas e duas aceitações — na porta da decisão | o que o modo vetou antes de perguntar também aparece |
| nada | `modo`, `efeito`, `duracao_ms`, `turno`, `ok`, `quarentena`, `falhas` | a folha responde «o que ele pôde fazer», não só «o que ele fez» |
| nenhuma porta de leitura fora do processo | duas ferramentas no catálogo MCP publicado | o modelo e um cliente externo perguntam o que foi feito |
| nada | a tela (`AcoesDialog.tsx`) com selo, recorte e relógio de 5 s | a pessoa vê sem perguntar |

Ideias do mesmo referencial que **não** entraram nesta frente, com o motivo de cada uma:
`ssrf.py` (209 linhas) — a porta de saída do Aether já confere IP privado, link-local,
`::ffff:` embutido, resolução de nome e redirecionamento (`local/web.rs:415-561`);
`injection_scanner.py` (196 linhas) — é lista de padrões, e a casa não usa detector de
injeção para decidir nada: o que protege é o gate e a folha; `credential_stripper.py`
(31 linhas) — essa foi **adotada e reescrita**, é `ai/segredo.rs` (1212 linhas, classes com
contexto e cofre de valores registrados), tarefa #5; `rate_limiter.py` (118 linhas, token
bucket por ferramenta) e `signing.py` (132 linhas, Ed25519 em manifestos) — o primeiro não
tem onde cair sem uma política nova do dono, e o segundo pressupõe um mercado de *skills*
assinadas que este aplicativo não tem; `taint.py` (143 linhas) — o gate por efeito já é o
ponto de decisão, e um rótulo de fluxo sem porta que o cobre seria um segundo vocabulário
para a mesma pergunta. Nenhuma dessas foi feita pela metade: ou está inteira nesta árvore, ou
não está.

## 12. Gates

Medidos nesta árvore, com todos os mutantes revertidos:

- `cargo test --lib` → `1219 passed; 0 failed; 31 ignored; 0 measured`, 10,55 s. Duas
  corridas seguidas verdes depois do conserto da §10.
- `cargo test --lib registro::` → `37 passed; 0 failed`.
- `cargo build --lib` → 0 avisos.
- `npm run build` → `tsc` limpo, `✓ built in 242 ms`, chunk de entrada **112 220 B** contra
  o teto de 160 000 B; `AcoesDialog` é um chunk *lazy* de **5,89 kB** (1,94 kB gzip).
- Locales: 138 chaves novas contra o `HEAD` nos dois arquivos, 1788 linhas cada um, zero
  chaves removidas. Deste total, 52 são `registro.*` — as 31 da roda de tela
  (`titulo`, `janela*`, `filtro*`, `limite`, `todos`, `linhas`, `podadas`, `falhas`,
  `linhaDefeito`, `motivo.elo`, `motivo.conteudo`, `quarentenaTela`, `vazia`, `deUmTotal`,
  `turno`, `reler`, `segredos` e as 8 `segredo.<classe>`) mais as 21 do módulo em si
  (`veredicto.*`, `estado.*`, `estado*`, `recentes*`, `quarentena`, `resultado*`,
  `comSegredo`, `nenhumaAcao` — as que o texto que o Rust devolve ao modelo monta).
  As outras 86 são das frentes #5 a #7.

**ALEGADO, não medido:** as pixels da folha. Nenhum aplicativo foi aberto nesta frente — o
depósito não tem porta de automação de tela, e teclado sintético iria para a janela em foco
na máquina do dono. O que está provado da folha para cima é a contratipagem: os registros
fechados (`Record<VeredictoAcao, string>`, `Record<TelaAjuste, () => void>`) são validados
pelo `tsc` e M-W11/M-W12 medem que essa validação pega, e o recorte comum às duas portas é
medido de trás para frente por M-W8/M-W9/M-W9b. O que não foi medido é que a linha desenhada
corresponde ao cartão que o Rust montou: o caminho serialização → `useIdioma` → chip não tem
teste, e os formatadores (`data`, `duracao`, `inteiro`, `bytes`) só foram conferidos por
tipo.
