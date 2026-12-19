# SEC — contenção e injeção (registro da frente)

Lote de 2026-11-20, brief em `PLANO.md`, regras de `CONTRIBUTING.md`.
Arquivos desta frente (um escritor por arquivo): `src-tauri/src/local/arquivos.rs`,
`src-tauri/src/mcp/execucao.rs`, `src-tauri/src/bancos/motor/mongo.rs`,
`src-tauri/src/bancos/ferramentas.rs`. Nenhum outro arquivo de código foi tocado.

**Verificação:** por leitura + testes escritos + raciocínio de tipos/borrow, como
manda a regra 7 do PLANO (agents não rodam `cargo`/`npm`). Em cada arquivo os
testes foram escritos ANTES da correção (estado vermelho estabelecido pela
assertiva que o código antigo viola; o gate central confirma). Nada simulado:
toda recusa nova devolve erro real com chave de i18n existente.

---

## S1 [HIGH] Escape por symlink em `buscar`/`arvore` + raiz renomeável em `mover`

### O que foi lido para confirmar o defeito

- `arquivos.rs:239` (antes): `arvore()` usava `item.metadata()`. No Windows o
  `DirEntry::metadata` NÃO segue symlink: um link-para-arquivo entrava como
  arquivo na lista de candidatos.
- `arquivos.rs:279` (antes): ramo não-recursivo filtrava com `p.is_file()`, que
  SEGUE o link — o mesmo escape pela outra porta.
- `arquivos.rs`, linhas 289 e 293 de antes: `fs::metadata`/`fs::read` no laço de leitura
  seguem o link e liam o alvo FORA da pasta concedida, sem nunca passar por
  `pastas.resolver`. `buscar_texto` é ReadOnly (`local/mod.rs`), então no Plan
  roda sem aprovação: exfiltração silenciosa.
- `local/pastas.rs:127-174`: `resolver` canonicaliza o ancestral existente
  (seguindo links), remove o prefixo verbatim `\\?\` e exige
  `alvo.starts_with(raiz)` — re-resolver um candidato é exatamente a contenção
  que faltava. `raizes` guarda caminhos reais canonicalizados sem verbatim
  (`conceder`, `pastas.rs:97-120`).
- `arquivos.rs`, linha 524 de antes: `apagar` já recusava a raiz concedida
  (`pastas.raizes.contains`); `mover` (`:492-504` antes) não — renomear a raiz
  revogaria a concessão por dentro.

### O que mudou

- `arvore()` (`arquivos.rs:233`): o `item.file_type()` (vê o link em
  si, sem seguir) e o pulo das entradas `is_symlink()` estão em `arquivos.rs:247-248`, antes de
  qualquer metadata.
  No Windows isso também barra junctions/mount points (reparse points).
- `arquivos.rs:291-293` — ramo não-recursivo troca `p.is_file()` por
  `p.symlink_metadata().map(|m| m.is_file())`: o link em si não é arquivo.
- `arquivos.rs:303-306` — cada candidato é re-resolvido por
  `pastas.resolver(&arquivo.to_string_lossy())` antes de `fs::metadata`/`fs::read`.
  Fecha a janela TOCTOU entre listar e ler: link que aponta para fora é
  canonicalizado e recusado (`erros.foraDasPastas`); link para dentro da
  concessão resolve para o alvo contido e segue legítimo. Como `alvo` já vem
  canonicalizado do resolver/`raiz_de_trabalho`, o caminho exibido nos achados
  não muda para arquivos normais.
- `arquivos.rs:708-716` — `mover` recusa `origem` que seja raiz concedida
  (`pastas.raizes.contains(&origem)`), com a mesma chave `erros.raizProtegida`
  de `apagar`. O destino já não pode existir (`:727`), então raiz como destino
  já era recusada.

### Testes vermelho-primeiro (escritos antes da correção)

- `buscar_nao_le_link_simbolico_que_aponta_para_fora` (`arquivos.rs:1225`):
  pasta concedida + `segredo.txt` FORA com "SEGREDOFORA"; symlink de arquivo
  dentro da raiz apontando para ele. Assertiva: para `recursivo` true E false,
  `total == 0`, `achados.is_empty()` e o texto não contém "SEGREDOFORA".
  Vermelho antes: nos dois ramos o link era lido e o termo achado (Windows:
  `item.metadata` não segue → entra como arquivo; Unix: segue → entra como
  arquivo; `is_file()` segue nos dois).
- `buscar_nao_desce_em_link_de_pasta_que_aponta_para_fora` (`arquivos.rs:1266`):
  symlink de PASTA para fora, com `sub/segredo.txt`. Assertiva: `total == 0` e
  texto sem "SEGREDOFORA". Vermelho antes no Unix (a travessia descia pelo link);
  no Windows o código antigo já não lia (metadata do link não é dir → entra como
  arquivo → `fs::read` de diretório falha), mas o teste vigia a regressão.
- `mover_a_propria_raiz_concedida_e_recusado` (`arquivos.rs:1297`): assertiva
  `mover(origem=raiz, destino=fora)` é `Err` contendo "pasta concedida", a raiz
  continua existindo e o destino não nasce. Vermelho antes: o rename acontecia.
- Guarda de privilégio: `criar_link` (`local/arquivos.rs:1200`) usa
  `std::os::windows::fs::symlink_file/symlink_dir` (Unix: `symlink`). Se a
  criação falhar por falta de privilégio (Windows sem modo desenvolvedor), o
  teste NÃO finge sucesso: ainda afirma que `pastas.resolver` recusa o alvo do
  link (a mesma regra de contenção) e retorna — mesmo padrão de
  `pastas.rs:345 link_simbolico_para_fora_e_recusado`. Os links são encenados
  sobre `pastas.raizes[0]` (caminho real sem `\\?\`), não sobre o canonicalize
  verbatim que `cenario()` devolve.

### i18n

Nenhuma chave nova. Reuso: `erros.foraDasPastas` (recusa do resolver, já
existente no caminho) e `erros.raizProtegida` no `mover`.

---

## S3 [MED] Detector de comando composto ignorava separadores do cmd.exe

### O que foi lido para confirmar o defeito

- `execucao.rs:248-253` (antes): o scan só flagrava `|`, `;`, `&&`, `$(` e `>`.
  `cmd /C "echo ok & payload"` passava como não-composto; `argumentos_contem_composto`
  alimenta `gate.decide(..., compound)` (`execucao.rs:249-250`), e o compound é
  o que revoga o benefício do grant de sessão (`permissions/mod.rs:73-76`, lido
  sem editar). Faltavam `&` simples, `\n`, `\r`, `<`, `^` (escape do cmd) e `%`
  (expansão `%VAR%`).

### O que mudou

- `execucao.rs:611-640` — o scan agora flagra também `&` (que cobre `&&`, por
  isso o teste literal `"&&"` foi substituído pelo caractere simples), `<`,
  `\n`, `\r`, `^`, `%`. `$(` e crase continuam. Comentário acima da função
  explica o porquê (separadores do cmd.exe, não só do sh). Comando único sem
  separadores continua simples — o detector é conservador por desenho: um
  `%` legítimo (ex.: `echo 100%`) passa a reperguntar, nunca a executar sem
  prompt; esse é o lado seguro da troca.

### Testes vermelho-primeiro

- `separadores_do_cmd_tambem_tornam_composto` (`execucao.rs:779-793`): para cada um
  de `"echo ok & payload"`, `"echo ok\npayload"`, `"echo ok\rpayload"`,
  `"type saida < entrada.txt"`, `"echo ^escapado"`, `"echo %PATH%"`, assertiva
  `argumentos_contem_composto(...) == true`. Vermelho antes: todos passavam
  como simples.
- `comando_unico_sem_separadores_continua_simples` (`execucao.rs:796-799`):
  `"git status --short"` continua não-composto (não quebra comando legítimo).
- Os testes antigos do arquivo (`pipe_...`, `substituicao_...`,
  `a_deteccao_..._listas_e_objetos`, `argumentos_simples_...`) foram relidos e
  permanecem verdadeiros com o conjunto novo (`"a && b"` casa via `&`).
  `permissions/mod.rs` recebe `compound: bool` direto nos testes — nenhum
  fixture de outro arquivo depende do scan antigo (grep conferido).

### i18n

Nenhuma chave nova (o detector não emite string; o re-prompt usa o fluxo existente).

---

## S4 [MED] Injeção de operador Mongo por valor de filtro com chave `$`

### O que foi lido para confirmar o defeito

- `mongo.rs`, linhas 120-141 de antes: `json_para_bson` convertia QUALQUER objeto em
  subdocumento BSON, inclusive chaves `$`. Um valor `{"$ne": null, "x": 1}`
  virava documento de operadores → consulta sempre-verdadeira em
  consultar/atualizar/apagar → update/delete em massa dentro da tabela autorizada.
- `motor/mod.rs:85-116` (lido, NÃO editado — arquivo de ninguém desta frente):
  `filtro_de` só recusa objeto de UMA chave sem `"op"`; objeto com 2+ chaves
  (`{"$ne":null,"x":1}`) cai no ramo `outro => (Igual, outro.clone())` e chega
  inteiro ao motor. Portanto a correção tinha de estar no motor, e
  `json_para_bson` (mongo.rs, desta frente) é o ponto por onde TODOS os valores
  passam (filtro, inserir, atualizar). Nenhuma mudança em mod.rs é necessária.
- `sqlite.rs:556` (lido): os demais motores ligam objeto como texto JSON
  parametrizado (`outro.to_string()`), sem semântica de operador — o defeito é
  específico do Mongo; nada a fazer nos outros motores.
- `conferir_campo` (`mongo.rs:46-52`) já recusava `$` no NÍVEL DE CIMA, e com
  `erros.bancoCampoInvalido` — não com `bancoColunaInexistente`, como este
  documento dizia antes da recontagem de 2026-12-18; as três réguas mongo
  (`conferir_campo:49`, `conferir_caminho:68`, `conferir_caminho_de_campo:83`)
  grafam a mesma chave, e a recusa nova seguiu o mesmo padrão.

### O que mudou

- `mongo.rs:193-223` — `json_para_bson` agora devolve `Result<Bson>` e recusa
  chave com `$` inicial em QUALQUER profundidade (objetos aninhados e dentro de
  arrays), com erro real nomeando a chave (`erros.bancoCampoInvalido`, a mesma
  chave que as três réguas de nome já usam). Operadores legítimos que o
  próprio motor constrói (`$ne`, `$gt`, `$regex` em `filtro_bson`) não passam
  por `json_para_bson` — continuam funcionando.
- Propagação do `?` em todos os call sites, recontados em 2026-12-18:
  `filtro_bson` (`:158`, `:165`, `:184`), ramo Array (`:204`,
  `collect::<Result<Vec<_>>>()?`), `documento_de` (`:244`) e `atualizar`
  (`:616`). Grep conferiu que não sobrou chamada sem `?`.

### Testes vermelho-primeiro (módulo `tests` novo — o arquivo não tinha)

- `filtro_com_operador_embutido_nao_vira_consulta` (`mongo.rs:1045`): o teste
  que compila contra o código ANTIGO e falha na assertiva — `filtro_de` +
  `filtro_bson` com `{"campo":{"$ne":null,"x":1}}` e com
  `{"campo":{"op":"igual","valor":{"$ne":null}}}`; assertiva `is_err()`.
  Vermelho antes: `filtro_bson` devolvia `Ok` com o documento de operadores.
- `chave_de_operador_no_valor_e_recusada_em_qualquer_profundidade`
  (`mongo.rs:1032`): `json_para_bson({"$ne":null})` é `Err` contendo "$ne";
  aninhado `{"a":{"b":{"$gt":1}}}` e em array `[{"$exists":true}]` são `Err`;
  `documento_de({"campo":{"$ne":null,"x":1}})` é `Err`. (Contra a assinatura
  antiga este teste nem compila — `unwrap_err` em `Bson`; o vermelho-primeiro
  compilável é o teste acima, do `filtro_bson`.)
- `objeto_sem_operador_continua_entrando_como_subdocumento` (`mongo.rs:1055`):
  `{"a":1,"b":{"c":"x"}}` continua `Ok` (Int64 conferido) e filtro com valor
  objeto sem `$` continua `Ok` — a recusa é do `$`, não de valor composto.

### i18n

Nenhuma chave nova — e a reuso correta é `erros.bancoCampoInvalido`
("o campo {coluna} não é um identificador válido neste banco"), grafada em
`mongo.rs:216` e já usada por `conferir_campo` (`:49`), `conferir_caminho`
(`:68`) e `conferir_caminho_de_campo` (`:83`). O texto estava errado aqui antes
da recontagem de 2026-12-18, que apontava `bancoColunaInexistente`; essa chave não
aparece uma vez sequer em `mongo.rs`. A redação serve o valor aninhado, então o
follow-up opcional abaixo foi retirado.

---

## LOW `colunas` divulgava esquema de tabela não-legível

### O que foi lido para confirmar o defeito

- `bancos/ferramentas.rs`, linha 301 de antes: `colunas` usava `fonte_exposta` (só existência
  no cadastro), enquanto `consultar`/`contar` (`:367,:384` antes) usam
  `fonte_pedida(..., Operacao::Ler)`, que cobra `fonte.ler` via
  `Fonte::permite` (`bancos/config.rs:87-94`). Tabela exposta com `ler=false` tinha o
  esquema descrito mesmo assim.

### O que mudou

- `ferramentas.rs:318-323` — `colunas` passa a usar
  `fonte_pedida(&conexao, args, Operacao::Ler)?`, exatamente o padrão das
  demais leituras. Recusa antes de o motor abrir, com
  `erros.bancoOperacaoNegada` existente. `fonte_exposta` continua em uso por
  `fonte_pedida` (sem dead code).

### Testes vermelho-primeiro

- `colunas_de_fonte_nao_legivel_sao_recusadas` (`ferramentas.rs:1201`): bancada
  SQLite real (mesmo fixture dos testes vizinhos), `fonte.ler=false` salvo no
  `bancos.json`; assertiva: `executar("bancos_colunas", ...)` é `Err` contendo
  "ler" e "clientes". Vermelho antes: descrevia o esquema (`expect_err`
  panicava). O caminho positivo segue coberto pelo teste existente
  `colunas_da_fonte_exposta_vem_do_banco_real` (Fonte::default tem ler=true).

### i18n

Nenhuma chave nova. Reuso: `erros.bancoOperacaoNegada` (via `fonte_pedida`).

---

## HIGH A janela de aprovação recebia os argumentos crus

### O que foi lido para confirmar o defeito

- `scratch/cdp-resumo.mjs` no aplicativo real (WebView2, porta 9222): um `call_tool` de
  `computador__executar_comando` com uma chave falsa no meio dos argumentos. O cartão saiu
  com o valor escrito — `Comando cmd /C echo …  Chave sk-…` — enquanto a linha do snapshot
  já vinha mascarada. As duas portas do mesmo cartão discordavam, e a que a pessoa lê é a
  que o evento desenha (`ApprovalCard.tsx:47-64`).
- `lib.rs:251`, com o `emit` em `:259`: um só assinante dos eventos do MCP em produção, e ele
  só publica para a janela. Nada nesse fio executa ferramenta — o que roda usa o pedido
  bruto guardado no `Execucao`. Por isso a máscara podia entrar ali sem tocar na execução.

### O que mudou

- `mcp/approval.rs:25` — `ApprovalRequest::para_tela`, a cópia que sai para a janela; o
  evento passou a sair por ela em `mcp/execucao.rs:299-300`.
- `permissions/mod.rs:169` + `:176` — `argumentos_mascarados`/`varre_valor`: `•` por nome de
  chave, `[redigido]` por forma de valor, descendo objeto e array (o token dentro de
  `auth.bearer` e de `extra[0].senha` também).
- `permissions/mod.rs:148` — `pedaco_da_valor` rubrica antes de cortar; sem isso um segredo
  cortado ao meio perdia a forma e passava inteiro pela régua de forma.

### Testes

- `o_resumo_do_pedido_mascara_quem_fala_de_credencial`, `o_resumo_rubrica_o_que_nao_tem_nome_de_segredo`,
  `a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar` (`permissions/mod.rs`),
  `o_cartao_pendente_carrega_a_linha_dos_argumentos_sem_o_segredo` (`mcp/execucao.rs:997`) e
  `a_janela_ve_mascarado_e_a_ferramenta_recebe_o_bruto` (`mcp/execucao.rs:1059`) — este último
  escreve um arquivo de verdade com a linha crua, para provar que mascarar a janela não
  mascara a execução).
- Régua viva: `scratch/cdp-resumo.mjs` (porta do evento) e `scratch/cdp-resumo-recarga.mjs`
  (porta do snapshot depois do F5), as duas verdes; transcrições em `FRONT2.md`.
- Braços M-R6 a M-R10 em `scratch/muta-resumo.py`, corrida e hashes em `MCP.md`.

### i18n

Nenhuma chave nova: a máscara reusa `crate::ai::segredo::MARCA` (`[redigido]`), que já é a
palavra da casa para conteúdo rubricado.

---

## HIGH Recarga de janela reentregava a chamada pendente e rodava o efeito duas vezes

### O que foi lido para confirmar o defeito

- `scratch/cdp-recarga-dup.mjs` dispara **uma** `call_tool` cujo comando anexa um carimbo
  único num arquivo de scratch, e conta as fichas. Controle sem recarga:
  `depois do disparo: ["apr-7"]` → `EXECUÇÕES: 1 para 1 cartões`. Com `Page.reload` do CDP:
  duas fichas. Com recarga vinda da própria página (`setTimeout(() => location.reload(), 250)`),
  sem CDP no meio do caminho: `["apr-10","apr-11"]`. Aprovadas as duas, a folha
  (`scratch/cdp-folha.mjs`) devolveu duas linhas independentes:
  `{"seq":616,…,"veredicto":"aprovada","ok":true,"dur":17203}` e
  `{"seq":617,…,"veredicto":"aprovada","ok":true,"dur":17491}` — duas execuções reais, com
  tempos próprios, não um cartão desenhado duas vezes.
- `scratch/cdp-posta-contagem.mjs` separa a culpa: a página postou **uma** mensagem rubricada
  (`pw: 1`, contador no `sessionStorage`, lido depois do reload) e o núcleo pendurou **duas**
  fichas (`["apr-12","apr-13"]`). Em `src/` não há fila de reenvio — `grep` de
  `sessionStorage`/`localStorage` só acha `main.tsx:16` (idioma) e `snippets.ts` (templates),
  e nada monkey-patchia `__TAURI_INTERNALS__.invoke`. O reenvio está no transporte
  WebView2/Tauri abaixo do código do aplicativo.

### O que mudou

O aplicativo não é dono do transporte, então a guarda fica no ponto onde o efeito é decidido:

- `permissions/mod.rs:236` — `chave_do_pedido`: conector + ferramenta + turno + argumentos em
  forma canônica (`:253`: chaves de objeto ordenadas, array na ordem recebida, porque
  `[a,b]` e `[b,a]` são pedidos diferentes).
- `permissions/mod.rs:366` — `PermissionGate::pendurar`: conferir e registrar dentro da mesma
  trava, para que duas entregas simultâneas não passem ambas pelo «não tem».
- `mcp/execucao.rs:261-298` — o ramo `Ask` pendura por ela. Cópia não ganha cartão, não
  dispara evento, desamarra o `waiter` que ela mesma registrou (`:291`) e sai com o veredicto
  novo `Veredicto::Duplicada` (`src-tauri/src/registro.rs:139`), cuja palavra da folha e do filtro
  e `duplicada` (`:161`).
- Front acompanhou a palavra: `src/lib/types.ts:980`, `src/lib/display.ts:118`,
  `src/components/AcoesDialog.tsx:48`. A união fechada em TS é justamente o que fazia a
  compilação reclamar quando o núcleo acrescenta um veredicto — reclamou, e os três lugares
  foram junto com `tsc` limpo.

### Testes

- `a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita` (`mcp/execucao.rs:1121-1126`):
  a cópia é recusada nomeando o cartão que espera, nenhum evento extra sai, uma ficha fica
  pendurada, a folha ganha uma linha `duplicada`, o arquivo é escrito uma vez, `cancel_turn`
  não acha espera órfã, e — o limite da guarda — repetir **depois** de resolvido volta a abrir
  cartão com id novo. Sem esta última assertiva a guarda viraria buraco: o modelo não poderia
  repetir uma escrita legítima.
- `a_mesma_chamada_nao_pende_duas_vezes`, `pedido_diferente_tem_cartao_novo`,
  `a_chave_canonica_ordena_objeto_e_preserva_array` (`permissions/mod.rs`).
- `registro.rs`: os testes que varriam `Veredicto::TODOS` passaram a cobrir a palavra nova
  sozinhos; a contagem fixa `6`/`4` do recorte virou `Veredicto::TODOS.len()` para o teste não
  sobreviver a um veredicto novo dizendo mentira sobre o tamanho da folha.
- Braços M-R11 a M-R17 em `scratch/muta-resumo.py`.

### Re-medido no aplicativo real depois do conserto

As duas recargas, com aprovação de tudo o que tinha o carimbo da corrida:

```
depois do disparo: ["apr-1"] → cartões com este carimbo: ["apr-1"] → EXECUÇÕES: 1 para 1 cartões   (Page.reload)
depois do disparo: ["apr-3"] → EXECUÇÕES: 1 para 1 cartões                                          (location.reload)
```

E a folha conta a cópia sem esconder nada: `seq 620` e `seq 622` com
`"veredicto":"duplicada","ok":false,"dur":0`, cada um ao lado do `aprovada` da mesma linha de
comando. Transcrições completas em `MCP.md` (décima quarta leitura).

### i18n

- `erros.chamadaDuplicada` (pt-BR/en-US, placeholder `{id}`) — é o texto que o modelo lê, então
  diz o que fazer, não só que falhou.
- `registro.veredicto.duplicada` (os dois catálogos), porque `palavra()` monta a chave em
  runtime e a varredura estática não a vê.
- `registro.veredictoDescricao` reescrita nos dois idiomas para listar a palavra nova; as duas
  frases têm formas diferentes de propósito, já que os nomes de máquina não se traduzem.

### O que fica aberto

- A guarda cobre o caminho que **pede cartão**. Uma chamada que o modo deixa passar sem
  pergunta (`auto-accept`, ou efeito de leitura) continua rodando duas vezes se o transporte
  reentregar — a folha mostra duas linhas `permitida`, e nenhum cartão avisa. Medido, não
  corrigido: estender a digital para o ramo `Allow` recusa chamadas idênticas legítimas de
  agentes em paralelo, e isso merece uma decisão do dono antes do código.
- O reenvio em si não é nosso para consertar: é do transporte WebView2/Tauri. Registrar aqui
  para que ninguém volte a chamar isso de artefato de instrumento.

**Fechado em 2026-12-17** — o ramo `Allow` ganhou guarda própria, e o recorte que este item
reservava para o dono saiu de ler o código, não de medir.

O que fecha não é estender a digital: é uma **reserva em voo**
(`permissions/mod.rs:391 reservar_em_voo`, com o `ReservaEmVoo` de `permissions/mod.rs:476`
que devolve a chave no `Drop` de `permissions/mod.rs:487`). A tomada é a chamada
`reserva_em_voo` em `mcp/execucao.rs:455`, logo depois da decisão do gate e antes de
qualquer efeito. Diferente da ficha pendurada, ela não é permanente — a
chave volta embora quando a chamada acaba, então a mesma escrita repetida depois rola de
novo. `Decision::Allow` (`mcp/execucao.rs:260`) é exatamente o ramo que não abre cartão, e
por isso a reserva é a única defesa que resta nele.

**O recorte.** A reserva só vale quando `turn_id` é `None` e o efeito não é `ReadOnly`
(`mcp/execucao.rs:122 reserva_em_voo`). As duas metades saíram de pontos únicos:

- A porta sem turno é a única onde o transporte reentrega: `commands.rs:208 call_tool`
  cai em `mcp/manager.rs:542`, que passa `None` e um `CancellationToken::new()`.
- Todo chamado do motor tem turno: `RegistroTurnoMcp::novo` (`commands.rs:49-56`) faz
  `register_turn` antes de rodar, e o `run_tool` do laço (`commands.rs:2557-2568`) leva o
  token do turno para `call_tool_cancellable`, que lê o `turn_id` dele
  (`mcp/manager.rs:552`). O lote paralelo (`ai/session.rs:1179 roda_em_lote`) compartilha
  esse token — então duas escritas idênticas de dois agentes ao mesmo tempo continuam
  podendo rodar, cada uma com o seu cartão. Era o custo que este item punha na mesa.
- Leitura fica de fora: não há efeito a duplicar, e recusar duas leituras iguais em
  paralelo custaria mais do que deixar rodar duas vezes.

**O custo que sobrou.** Uma repetição legítima da mesma chamada sem turno, enquanto a
primeira ainda roda, agora é recusada. É o mesmo preço que este item reservava, cobrado
numa janela de segundos em vez de para sempre.

**A chave nova.** `erros.chamadaEmVoo` nos dois catálogos, porque
`erros.chamadaDuplicada` diz «já existe um cartão de aprovação esperando» — mentira aqui,
onde não há cartão nenhum.

**Provas.** Sete testes novos (três em `permissions/mod.rs`, quatro em `mcp/execucao.rs`);
a suíte foi de 1521 para **1528**, 0 falhas, 35 ignoradas. Cinco braços de mutação, cada
um revertido e conferido byte a byte por `sha256sum -c`:

| braço | mutação | vermelhos |
| --- | --- | --- |
| A | `reservar_em_voo` sempre verdadeira | 2 |
| B | `Drop` sem efeito | 4 |
| C | exclusão de leitura removida | 1 |
| D | exclusão de turno removida | 2 |
| E | bloco inteiro removido da porta | 1 |

O braço E é o que prova que o teste está ligado à correção e não a algo incidental: cai
exatamente na asserção `chamadas_em_voo() == 1`, com a mensagem nomeando a causa. O braço D
é o que prova que o recorte vale — tirar a exclusão de turno quebra
`o_lote_com_turno_nao_passa_pela_guarda_em_voo`, o teste que existe para dizer que o lote
paralelo sobrevive.

Gates: `cargo check --all-targets` saída 0 sem aviso (9,81 s); `cargo test --lib`
1528/0/35 (10,75 s); `npm run build` ✓ 827 ms com o chunk de entrada em 121487 B (teto
160000 B).

**Rodada viva.** `scratch/cdp-em-voo.mjs` contra o app real na porta 9222, depois de
`cargo run` limpo: janela renderizada (448 nós em `#root`, `readyState: complete`), modo
lido como `default` e trocado para `full-access` **só em memória**, devolvido no fim; 6
pastas já concedidas, nenhuma tocada; `executar_comando` declarado `mutating` pelo próprio
censo. Duas entregas juntas da mesma chamada (`ping -n 6 127.0.0.1`, ~5 s, nada em disco):
a primeira executou, a segunda foi recusada **com a frase do idioma** — comparada contra o
texto lido de `locales/*.json` pela própria sonda, não digitado à mão — e a folha passou
de 0 linhas na janela de 5 minutos para `permitida +1` e `duplicada +1`. Uma terceira
chamada, com a corrida encerrada, executou: a chave voltou. O app foi encerrado e a porta
9222 não voltou a escutar (só `TIME_WAIT` das próprias conexões da sonda).

**Alegado, não medido.** A rodada viva reproduz a corrida com duas entregas disparadas pela
página; ela **não** reproduz a reentrega espontânea do WebView2, que foi medida outra vez
(`scratch/cdp-posta-contagem.mjs`) e no caminho do cartão. Se o transporte volver a
reentregar no ramo `Allow`, a reserva pega — mesma chave, mesmo ponto de tomada — mas isso
não foi observado acontecer sozinho nesta passagem.

---

## Chaves de i18n para o maintainer

**Nenhuma chave nova é obrigatória.** Todas as recusas reutilizam chaves
existentes com paridade pt-BR/en-US já conferida.

Opcional (redação, não bloqueia o gate): as duas reusadas têm texto calibrado
para outro contexto —
- `erros.raizProtegida` diz "não pode ser apagada por dentro"; agora também
  cobre o `mover`. Se o maintainer quiser texto próprio:
  chave `erros.raizProtegidaMover`,
  pt-BR: `"{caminho} é uma pasta concedida e não pode ser renomeada por dentro"`,
  en-US: `"{caminho} is a granted folder and can't be renamed from within"`.
- ~~`erros.bancoColunaInexistente` diz "a tabela não tem a coluna {coluna}";
  agora também nomeia chave `$` recusada em valor.~~ **Medido em 2026-12-18:
  isso não acontece.** A recusa do `$` grafa `erros.bancoCampoInvalido`
  (`mongo.rs:216`), cujo texto já é "o campo {coluna} não é um identificador
  válido neste banco" — calibrado para o caso desde o princípio. A chave
  sugerida tem **0 ocorrências** no fonte e nos dois catálogos; criá-la enterraria
  duas linhas mortas em `locales/` para resolver um problema que o fonte não tem.
  Sugestão retirada.
Sem essas chaves o comportamento já é correto e a recusa é real; ficam como
sugestão de clareza, não como dependência.

## Follow-ups deixados

1. **`motor/mod.rs` `filtro_de`** — **medido e encerrado em 2026-12-18 sem
   mudar o `filtro_de`.** A recomendação era uma recusa genérica de chave `$`
   ali, "defesa em profundidade para todos os motores". Ler os cinco motores
   mostrou o porquê de ela não dever existir:
   - o valor do filtro nunca entra no texto da statement em motor nenhum —
     Postgres `$n` (`postgres.rs:437-439`), MySQL `?` (`mysql.rs:172-173`,
     `:185-186`), TDS `@Pn` (`mssql.rs:189-191`, `:203-205`), Oracle `:n`
     (`oracle.rs:391-397`, `marca_com_valor:331`), SQLite `?`
     (`sqlite.rs:204-205`, `:215-216`);
   - o Mongo, o único onde `$` tem gramática, recusa chave `$` em QUALQUER
     profundidade em `json_para_bson` (`mongo.rs:212-221`, o `bail` em `:216`),
     testado em `mongo.rs:1033-1036` e `:1045`;
   - os nomes de coluna não são citados e escapados: são **conferidos no schema
     real** que o próprio banco grafou (`postgres.rs:118-124`, `sqlite.rs:172-178`,
     `oracle.rs:320-326`), então identificador malformado — inclusive com byte
     nulo — morre antes de virar texto.
   Recusar `$` no `filtro_de` não fecharia porta nenhuma e custaria capacidade
   real: filtrar uma coluna JSON cujo conteúdo literal começa com `$` (DBRefs
   `{"$ref": …}`) deixaria de funcionar, e duas assertivas que já existem teriam
   de ser invertidas — `mongo.rs:1047` e `:1049` provem que o transportador
   transporta e o motor decide; a terceira do mesmo teste (`:1061`) usa objeto
   sem `$` e sobreviveria.
   **No lugar da recusa, a invariant ficou presa por teste**: cinco testes de
   mesmo nome, `o_valor_do_filtro_e_parametro_e_nunca_texto_da_sql`, um por motor,
   que mandam `{"$ne": null}` como valor e `x' OR 1=1 --` no `LIKE` e exigem que
   os dois payloads apareçam em `params` e nenhum no WHERE. Prova de mutação:
   dez mutações (interolar o valor no texto dos cinco `igual` + dos cinco `like`)
   ficaram vermelhas uma a uma, cada uma só no motor que se mexeu, e o fonte foi
   restaurado byte-idêntico (sha256) em todas. Números do gate desta medição:
   `cargo test --lib` 1544/0/35, `cargo check --all-targets` zero warnings,
   `npm run build` ok.
2. **Redação das chaves reusadas** — resolvido em 2026-12-18, metade ao contrário
   do que esta seção dizia. (a) A do banco não existia: a recusa do `$` grafa
   `erros.bancoCampoInvalido`, não `bancoColunaInexistente`, e o texto dela já é
   o certo; a chave sugerida `bancoOperadorProibido` foi retirada, não criada.
   (b) A do arquivo era verdadeira e foi corrigida: `erros.raizProtegida` diz
   "não pode ser **apagada** por dentro" e estava servindo também ao `mover` e ao
   `renomear`, que nunca pediram apagamento. Entrou `erros.raizProtegidaMover`
   ("… não pode ser renomeada nem movida por dentro") nos dois catálogos, usada em
   `local/arquivos.rs:714` e `ide/arvore.rs:337`, com as duas recusas de apagar
   intactas em `local/arquivos.rs:760` e `ide/arvore.rs:387`. Os testes agora
   cobram o verbo: `mover_a_propria_raiz_concedida_e_recusado` e
   `a_raiz_do_projeto_nao_sai_nem_muda_de_nome_pela_arvore` falham se a mensagem
   antiga voltar (mutações R1 e R2, vermelhas), e o catálogo desbalanceado cai
   nos três testes do `idiomas` (mutação R3).
3. **TLS de mssql/postgres**: fica como recomendação do PLANO (flag opt-in por
   conexão + UI); nada mudado nesta frente.
4. `listar` continua exibindo entradas symlink como itens (metadata do link,
   sem seguir, sem ler conteúdo) — não há leitura de conteúdo fora da concessão
   por ele; não tocado para não refatorar código fora do defeito.

## Estado

Quatro defeitos corrigidos nos quatro arquivos da frente, cada um com teste
escrito antes da correção. Gate central (`cargo test --lib` + `npm run build`)
NÃO foi rodado por esta frente, como manda a regra 7 do PLANO — nada aqui é
dado como verde sem o log do maintainer.

As duas seções acima são de outra rodada (cartão de aprovação) e têm gate
próprio, medido nesta árvore: `cargo test --lib` inteiro em 2026-12-17 com
`1511 passed; 0 failed; 35 ignored`, `npx tsc --noEmit` sem saída, `cargo check
--lib` sem aviso, e as réguas vivas do aplicativo real narradas em cada seção.
`npm run build` foi corrido no 2026-12-17 depois das três pontas de frente
(`types.ts`, `display.ts`, `AcoesDialog.tsx`): `✓ built in 940ms`, com o teto da
própria guarda respeitado (`chunk de entrada 121258 B <= teto 160000 B`) e os
dois catálogos saindo em chunk — `pt-BR-BNvhbIRZ.js` 112.30 kB e
`en-US-EyKzeyI2.js` 109.02 kB, prova de que a palavra nova do veredicto entra no
pacote sem quebrar o JSON de nenhum idioma.

A régua da recarga foi re-medida no 2026-12-17 contra o aplicativo levantado
**depois** da guarda — `npm run tauri dev` com a janela CDP, cujo perfil dev
recompila o núcleo antes de abrir a janela — e não só no teste de unidade:
`node scratch/cdp-recarga-dup.mjs --aprova` e a
variante `--reload-js --aprova`, que recarrega do próprio `location.reload()`
sem passar pelo CDP, fecharam ambas com `EXECUÇÕES: 1 para 1 cartões` — a
mesma linha de argumento abriu um cartão em cada corrida. Na folha, a cópia
recusada apareceu como `{"seq":620,…,"veredicto":"duplicada","ok":false,
"dur":0}` e `{"seq":622,…}`, cada uma ao lado da `aprovada, ok:true` do cartão
que esperava. As duas réguas da máscara continuaram verdes nesta construção
(`Chave •`, `volta do comando: $ cmd /C echo pronto-resumo … código 0`,
`.approval-resumo: "chave=• · comando=cmd /C echo recarga-resumo"`), o que
confirma que a guarda nova não mexeu no que a rodada anterior consertou.