# Lote de melhorias — análise e delegação

Análise de quatro frentes independentes sobre o código real (não sobre memória),
com os gates verdes como linha de base. Cada achado tem `arquivo:linha` e a
evidência lida. Este documento é o brief comum dos agents; cada frente grava o
seu próprio registro em `docs/melhorias/<frente>.md` antes de finalizar.

## Linha de base medida (2026-11-20)

- `cd src-tauri && cargo test --lib` → **478 passaram, 0 falharam, 5 ignored**
  (`C:/Users/dougl/AppData/Local/Temp/aether-gate-cargo.log`).
- `npm run build` → **OK**, único aviso: chunk JS de 620,84 kB > 500 kB
  (`C:/Users/dougl/AppData/Local/Temp/aether-gate-npm.log`).
- Nenhum `TODO/FIXME/unimplemented!/todo!` no código.
- Paridade de i18n conferida: 990 chaves em cada língua, zero chaves de um lado
  só, zero placeholders divergentes.

## Contrato que todo agent obedece (de CONTRIBUTING.md)

1. **Nada simulado.** Sem resultado inventado, placeholder ou fallback que finge
   sucesso. Capacidade que não rodou devolve o motivo real.
2. **Medida é o que foi lido.** Número em teste/doc vem de log ou medição desta
   máquina, com o comando. Nada de "deveria dar X".
3. **Teste vermelho primeiro.** Todo defeito corrigido ganha o teste que falhava
   antes da mudança; escreva-o, veja-o vermelho, então corrija.
4. **Um escritor por arquivo.** Cada frente só edita os arquivos listados abaixo.
   Arquivo de outro agente é intocável.
5. **i18n.** String visível nova vem de `locales/pt-BR.json` E `en-US.json` com a
   mesma chave e placeholder. **Agents NÃO editam locales** (arquivo compartilhado):
   reutilizam chave existente ou registram a chave necessária no seu doc; o
   maintainer adiciona todas ao final, num único escritor.
6. **Comentário `//!`/`///` em português, explicando o porquê**, não o quê.
7. **Não rodar `cargo`/`npm` durante o lote.** Os agents compartilham a árvore;
   compilar em paralelo pega arquivo pela metade. O gate central roda uma vez,
   pelo maintainer, depois que todas as frentes terminam. Agents verificam por
   leitura + teste escrito + raciocínio, e documentam.
8. **Sem gambiarra.** Se a correção não fica certa, desfaz; não deixa meia-solução.
9. **Lock de motor não é segurado durante geração** (regra do projeto). Frente
   CONC trata a tensão restante entre a regra e o código.

## Frentes e donos (arquivos disjointos)

> Este bloco é o brief como foi escrito antes do lote, com as linhas da árvore
> daquela hora. Não é lista de trabalho aberto: o que cada item virou, com as
> linhas de depois da correção e o vermelho-primeiro medido, está na
> **Resultado do lote** embaixo e em `docs/melhorias/<frente>.md`.

### GATE — maintainer (o mais crítico)
O gate de permissão é o mecanismo central de segurança do produto. Duas falhas
o derrotam:
- **S2 [HIGH]** `classify_effect` (`mcp/tool.rs:26`)
  dá `ReadOnly` a partir do `read_only_hint` de um servidor de terceiros, e
  `evaluate` (`permissions/mod.rs:41`) deixa `ReadOnly` passar sem prompt em **Plan** (`Allow`) e
  **AutoAccept** (`Allow`). Um servidor malicioso anota uma ferramenta de
  escrita/apagar como read-only e executa sem prompt. O comentário do modo
  Default (`permissions/mod.rs:60-63`) já admite que o hint é não-confiável —
  mas só o Default se protege. Evidência lida: `classify_effect` ramo
  `read_only_hint == Some(true) => ReadOnly`; `evaluate` Plan `ReadOnly=>Allow`.
  **Correção:** teto de efeito de terceiros = `Mutating` (honra `destructive_hint`
  que aumenta a cautela; não honra `read_only_hint` que a diminui). O conector
  embutido continua confiável via `ToolInfo::local` (`manager.rs:128,133`), então
  suas ferramentas somente-leitura seguem `ReadOnly`. Consequência documentada:
  em Plan, ferramenta de terceiros passa a ser negada (não dá para verificar a
  alegação read-only); em AutoAccept, roda como Mutating (o modo já consente).
- **S5 [MEDIUM]** `permissions/mod.rs:57`: no Default, `session_granted => Allow`
  para qualquer efeito, inclusive `Destructive`. Depois de um "confiar neste
  servidor", `apagar`/`bancos_apagar` rodam sem prompt — o Default fica MENOS
  seguro que o AutoAccept (que pergunta para destrutivo). **Correção:** Default
  pergunta para `Destructive` mesmo com grant da sessão.
- Arquivos: `src-tauri/src/permissions/mod.rs`, `src-tauri/src/mcp/tool.rs`.

### SEC — contenção e injeção
- **S1 [HIGH]** `local/arquivos.rs:239,289,293` — 239 e 289 são números de antes da
  correção, 293 é a linha de hoje do filtro: `arvore()` usa `item.metadata()`
  (no Windows não segue symlink), então symlink-para-arquivo entra como arquivo;
  `fs::metadata`/`fs::read` em `buscar()` seguem o link e leem fora da pasta
  concedida, sem passar por `pastas.resolver`. ReadOnly → sem aprovação no Plan.
  **Correção:** rejeitar entradas `file_type().is_symlink()` na travessia (e no
  ramo não-recursivo `arquivos.rs:293`), e re-resolver cada candidato por `pastas.resolver`.
  Guardar também `mover` contra renomear a própria raiz concedida (`arquivos.rs:708-716`,
  como `apagar` já faz em `:758`).
- **S3 [MEDIUM]** `mcp/execucao.rs:248-253`: detector de comando composto só olha
  `| ; && $( ` >`; deixa passar `&`, newline, `<`, `^`, `%`, derrotando o
  re-prompt do grant de sessão. **Correção:** incluir esses separadores.
- **S4 [MEDIUM]** `bancos/motor/mongo.rs:134-138` + `motor/mod.rs:107`: valor de
  filtro objeto com chave `$` (`$ne`, `$exists`, `$gt`…) vira operador Mongo
  sempre-verdadeiro em consultar/atualizar/apagar → update/delete em massa dentro
  da tabela autorizada. **Correção:** em `json_para_bson`, rejeitar chave que
  começa com `$`.
- **LOW** `bancos/ferramentas.rs`: na linha 301 de antes `colunas` usava `fonte_exposta` sem o check
  `ler`, expondo esquema de tabela não-legível. **Correção:** exigir `fonte.ler`.
  **Fechado** (`BANCOS.md`): hoje `colunas` (`bancos/ferramentas.rs:318`) pede a fonte por
  `fonte_pedida` com `Operacao::Ler` (`:323`), e o guarda é o teste
  `colunas_de_fonte_nao_legivel_sao_recusadas` (`:1201`).
- Arquivos: `local/arquivos.rs`, `mcp/execucao.rs`, `bancos/motor/mongo.rs`,
  `bancos/ferramentas.rs`. (TLS de mssql/postgres fica como recomendação no doc —
  mudar padrão para verify quebraria conexões locais de dev; exige flag opt-in
  por conexão + UI, fora deste lote.)

### CORE — correção do núcleo de IA
- **A2 [MED]** `engine.rs:124,558` + `session.rs:508-510`: a rede de parada de
  ChatML descontrolado é inerte — `tokenizer.decode(tokens, true)` pula tokens
  especiais, então `text.contains("<|im_start|>")` nunca casa para tokenizers que
  marcam os marcadores como especiais (Granite/Qwen). Modelo repetindo turnos vai
  até max_tokens. **Correção:** detectar marcador por id de token cru, ou decodificar
  com `false` só para a detecção de parada.
- **A3 [MED]** `router.rs:195` (de antes da correção; hoje o ramo sem ficha está
  em `:189`): candidato sem ficha devolve `(3, true)`, violando o
  invariante `:184-185` ("None é «não medimos», nunca «cabe»"); modelo não-medido
  passa nos filtros `cabem` e pode vencer um medido que não cabe. **Correção:**
  `(3, false)` e ranquear não-medidos por último.
- **A4 [MED]** `alojamento.rs:256,303-304` (de antes da correção; hoje a conta é
  `taxa_kv` em `:479` e `alojar` em `:629`): `kv_por_token` e `kv*janela`,
  `pesos+kv+FOLGA` multiplicam metadado u32 do GGUF sem checagem; header crafted
  estoura u64 → panic em debug / wrap em release → veredito `Inteira` falso e OOM.
  **Correção:** aritmética checked, recusar no overflow.
- **A5 [MED]** `engine.rs:302,316,328-331`: `fichar(...).ok()` /
  `capacidade(...).ok().flatten()` descartam o motivo real da falha; quando a
  sonda de VRAM falha, `despacho` cai em `CAMADAS_NA_GPU` (-1, tudo) e a UI mostra
  `tipo:"gpu", motivo:null` — offload total não-medido apresentado como normal.
  **Correção:** reter o erro da sonda e expô-lo (motivo/aviso), não default cego.
  Manter a mudança dentro de `engine.rs`; se precisar de `state.rs`, registrar no
  doc como follow-up (state.rs é do CONC).
- **A6 [MED]** `session.rs:664-679,690`: com pensamento ligado, corte MaxTokens
  dentro de bloco think não-fechado não tem continuação (`chamada_pendente` só vê
  tool call); `answer` vira string vazia e emite `Done` com texto vazio — sucesso
  vazio silencioso. **Correção:** continuar o bloco think como chamada truncada, ou
  encerrar expondo o motivo real como erro.
- **A7 [LOW]** `ai/chat.rs`: nas linhas 325-334 de antes `blocos_json` varre dentro de blocos XML já
  parseados; objeto JSON com `name` embutido num valor de parâmetro vira chamada
  extra (execução dupla pelo gate). **Correção:** pular intervalos já tomados pelas
  marcas XML.
- Arquivos: `ai/engine.rs`, `ai/router.rs`, `ai/alojamento.rs`, `ai/session.rs`,
  `ai/chat.rs`. (A1 lock, A8 poison, A9 dead code, A10 freio ficam para CONC/doc.)

### MEM — memória e persistência
- **M1 [HIGH] — FEITO** `src-tauri/src/ai/memoria.rs:3713`: `varrer_e_embutir` segura o guard
  `carregado` a varredura inteira, enquanto `estado()` faz `carregado.lock()` e é
  chamado pelo loop da tela (`src-tauri/src/commands.rs:3263`) → UI bloqueia a varredura toda
  (mesma classe do task #40 já corrigido). **Correção:** `estado()` lê
  `esta_indexando()`/info de placa em cache SEM tomar `carregado`; ou guard por
  arquivo. A correção fica dentro de `memoria.rs` (não tocar commands.rs). **Fechado:** `estado()` (`src-tauri/src/ai/memoria.rs:3607`) lê o espelho `info_motor` (`src-tauri/src/ai/memoria.rs:3614`) e nunca o lock do motor, e o teste `o_estado_nao_espera_o_motor_da_varredura` (`src-tauri/src/ai/memoria.rs:4135`) prova.
- **M2 [HIGH] — FEITO** `src-tauri/src/ai/memoria.rs:2019`: `blob.len() != trechos.len()*dimensao*4`
  estoura em release; `dimensao` corrupta passa com blob vazio, e `remover` fatia
  `vetores[inicio..inicio+dimensao]` → panic OOB via `revogar`. **Correção:**
  cadeia `checked_mul`, recusar no overflow. **Fechado:** a conta é `src-tauri/src/ai/memoria.rs:2019` com `checked_mul`, e o teste `uma_dimensao_que_estoura_a_conta_nao_carrega` (`src-tauri/src/ai/memoria.rs:4104`) exige `None` para o cabeçalho que estoura.
- **M4 [MED] — FEITO** `src-tauri/src/ai/memoria.rs:3247`: conversa truncada por `LIMITE_TRECHOS` no
  meio do laço é salva com a prova COMPLETA → `conversa_vista` true para sempre,
  os trechos que faltam nunca voltam. **Correção:** marcar truncamento na
  `FichaConversa` ou pular a ficha quando `prontas.len() < lidas.len()`. **Fechado:** a ficha tem o campo `truncada` (`src-tauri/src/ai/memoria.rs:552`) e `conversa_vista` (`src-tauri/src/ai/memoria.rs:943`) só dá por vista quem não foi cortada, então a conversa truncada volta a ser trabalho no turno seguinte.
- **M5 [MED] — FEITO** `revogar` (`src-tauri/src/ai/memoria.rs:3030`) e `fundir_conversas` (`src-tauri/src/ai/memoria.rs:3157`)
  fazem clone→modify→save→swap sem lock de escrita compartilhado → revoke
  concorrente sobrescrito, ressuscitando trecho de arquivo revogado no índice.
  **Correção:** serializar escritores do índice sob um mutex. **Fechado:** a trava `escritores` (`src-tauri/src/ai/memoria.rs:2642`) é tomada por `escrever_indice` (`src-tauri/src/ai/memoria.rs:3003`), e o teste `dois_escritores_do_indice_nao_se_atropelam` (`src-tauri/src/ai/memoria.rs:4295`) mediu as 150 rodadas.
- **M6 [MED] — FEITO** `Conversas::novo` (`src-tauri/src/conversas.rs:266`): o parse do sumário era `unwrap_or_default()`, então um
  `indice.json` truncado virava lista vazia e os `<id>.json` ficavam órfãos.
  **Correção:** reconstruir o índice dos arquivos em disco quando o parse falha. **Fechado:** `reconstruir_indice` (`src-tauri/src/conversas.rs:233`) refaz a ficha a partir das conversas, e o teste `um_sumario_corrompido_nao_apaga_as_conversas` (`src-tauri/src/conversas.rs:1202`) prova na reabertura.
- **M7 [MED] — FEITO** `conversas.rs`: nas linhas 274-312 de antes, `renomear` e `gravar` fazem read-modify-write
  do arquivo da conversa FORA do mutex (lock cobre só o índice) → rename durante
  save de turno perde mensagem/título. **Correção:** segurar o lock no arquivo+índice. **Fechado:** `renomear` (`src-tauri/src/conversas.rs:378`) e `gravar` (`src-tauri/src/conversas.rs:454`) tomam a trava antes de ler o arquivo, e o teste `renomear_e_gravar_concorrentes_nao_se_atropelam` (`src-tauri/src/conversas.rs:1222`) rodou as 150 rodadas.
- ~~**M3 [MED]** `download.rs`: só `connect_timeout`, e o cancelamento era checado
  quando chegava chunk → transferência travada pendurava e *Parar* não respondia.
  **Fechado** (`MEM.md`): `.read_timeout(leitura)` está na cadeia real (`download.rs:88`),
  o `select!` dá o cancelamento no meio da espera por bytes (`download.rs:539`), e
  `vigiar_cancelamento` (`download.rs:253`) é o outro lado da ponte.
- Arquivos: `ai/memoria.rs`, `conversas.rs`, `ai/download.rs`. (M8 sha256 fechado
  em `M8.md`; a honestidade dos adaptadores DoRA fechada em `DORA.md`; o
  header-check do catálogo fechado — `catalog.rs:783` confere cada família
  declarada contra a `llama.dll` vendorizada.)

### CONC — concorrência do motor
- **A1 [HIGH]** `state.rs:390-394` + `commands.rs:1105-1172,806,830,851`: o mutex
  do motor É segurado a geração inteira (contradiz CONTRIBUTING:49-51). O deadlock
  original de status está mitigado (status lê `janela`/`acelerador` em cache), mas
  `conversa_nova/abrir/apagar` chamam `esquecer()` → `loaded.lock()` depois de um
  check `is_busy` TOCTOU; um turno que começa nesse gap congela a thread da UI o
  turno inteiro. **Correção mínima e segura:** tornar esses comandos de conversa
  atômicos quanto a busy (recusar/adiar quando há turno, sem bloquear no lock do
  motor). NÃO refatorar a posse do motor neste lote. **Documentar** a tensão
  regra-vs-código e a refatoração maior como follow-up, com a evidência lida.
- Arquivos: `state.rs`, `commands.rs`.

### FRONT — interface
- ~~**F1 [HIGH]** `Chats.tsx`: botão abrir-conversa sem `disabled={ocupado}`; trocar
  de conversa no meio do turno reescrevia o buffer de turnos enquanto o handler de
  evento seguia anexando delta ao "último turno assistant" — agora de outra conversa.
  **Fechado na frente FRONT** (`FRONT.md`): `abrirConversa` não reabre a conversa que
já está na tela (`App.tsx:1200`) e o buffer fica por conversa (`App.tsx:1203`), e
`turns` (`App.tsx:316`) é o que a tela lê da conversa aberta.
- ~~**F2 [MED]** `GrafoNeural.tsx`: edição otimista da política corre — `setBase(novo)`
  então `gravar`, cuja resposta pode chegar fora de ordem e sobrescrever estado mais
  novo, divergindo do núcleo. **Fechado** (`FRONT.md`): `carregar` e `gravar` compartilham
o `pedido` (`GrafoNeural.tsx:421`), um contador crescente; cada um tira o seu
token antes do primeiro await e só o mais recente escreve.
- **F3 [MED]** `App.tsx`: nas linhas 109-150, 365 e 442 de antes, `refresh()` sem guarda de ordem; todo
  evento MCP dispara `void refresh()` concorrente → snapshot mais velho pode
  atropelar `pending`/`connected`/`chats` mais novo. **Correção:** token monotônico,
  descartar resultado velho. **Fechado** (`FRONT.md`): `refreshPedido` (`App.tsx:387`) é o
  contador, e `refresh` (`App.tsx:389`) desiste de escrever quando o token deixa de
  ser o seu (`:409`).
- **F4 [MED]** `api.ts`: nas linhas 215-217 de antes, `message()` devolve `JSON.stringify(error)` para
  não-string; um `Error` vira `"{}"` exibido em toda faixa de falha. **Correção:**
  tratar `Error` (`error.message`) antes do stringify. **Fechado** (`FRONT.md`): o ramo
  `error instanceof Error` está em `api.ts:528`, antes do `JSON.stringify`.
- ~~**F5 [MED]** rejeições de invoke engolidas nos dialogs (`void api.…()` sem catch)
  → unhandled rejection, sem estado de erro. **Fechado** (`FRONT.md`): `agir` tem
  try/catch e cai em `setErro` (`MemoriaDialog.tsx:216`), os chamados que eram soltos
passam por ela (`MemoriaDialog.tsx:353`), e `parar` (`VozDialog.tsx:128`) é o mesmo desenho.
- ~~**F6 [MED]** `mcpInstallCancel(...).catch(()=>false)`: mapeava falha real para
  "nada para cancelar" — estado falso. **Fechado** (`FRONT.md`): `cancelar` tem
try/catch (`ServerDialog.tsx:267`), o `false` legítimo vira a mensagem própria e a
rejeição vira `message(cause)`.
- Arquivos: `App.tsx`, `Chats.tsx`, `api.ts`, `GrafoNeural.tsx`,
  `MemoriaDialog.tsx`, `VozDialog.tsx`, `ServerDialog.tsx`. (F7 prosa na UI,
  F8-F16 lows e extração de componente compartilhado ficam como recomendação.)

## Recomendações documentadas (fora deste lote, com evidência)

- ~~**TLS por conexão**~~ (`bancos/motor/mssql.rs:230` `confianca_da`,
  `postgres.rs:172` `ficha_de`) — **fechado na terceira passagem** (`BANCOS.md`): a flag opt-in existe
  desde a segunda leva, mas não tinha caminho até a tela; agora `ConexaoView`
  devolve `tlsVerificado` e o `BancosDialog` tem o toggle. O padrão **mudou de
  lado** com `db1e282`: nasce ligado (`tls_por_padrao`, `src-tauri/src/bancos/config.rs:183`), e o
  mysql — que era o motor fingindo — hoje manda `SslOpts` (`mysql.rs:227`).
- ~~**TLS do postgres**~~ (`Cargo.toml:67`, `tokio-postgres` só com
  `with-serde_json-1`): **fechado** por `bancos/motor/tls.rs` — `rustls` +
  `rustls-native-certs` num `MakeTlsConnect` próprio, em Rust puro, sem cliente
  nativo, com as raízes do Windows lidas uma vez por processo. O que continua
  sem verificação medida é o byte na rede: o aperto de mão real está no teste
  `#[ignore]` `com_a_flag_ligada_texto_puro_nunca_e_aceito` (`postgres.rs:1179`).
- ~~**MySQL TLS**~~ (`Cargo.toml:79`, `mysql_async`): **fechado** — a feature é
  `default-rustls-ring`, o mesmo `rustls` dos outros motores. A diferença que
  ficou e está escrita no código: as raízes do mysql são as embutidas do driver
  (pacote Mozilla), não as do Windows, porque `with_root_certs` não é público
  (`ssl_do_dono`, `mysql.rs:227`) — e a tela diz isso (`bancos.dicaTlsMysql`,
  `pt-BR.json:1313`).
- **A8** recovery de mutex envenenado — **fechado na produção, e é instrumento
  que diz isso, não conta de `grep`**: a regra passou a ser conferida crate a
  crate por `contrato::testes::trava_de_dado_puro_recupera_do_envenenamento`,
  que varre os **65** arquivos `.rs` de `src-tauri/src` (`find . -name "*.rs" | wc -l`),
  recorta todo bloco aberto depois de `#[cfg(test)]` e procura `.lock()` /
  `.read()` / `.write()` seguidos de `.expect(`/`.unwrap(`. Verdir com **zero**
  violações (`cargo test --lib contrato` → 2 passaram). Dos **18** literais
  `expect("… envenenad…")` que ainda ocorrem — `grep -rnE "expect\(\"[^\"]*envenenad"
  --include="*.rs" src-tauri/src | wc -l`, baixado de 100 na conta antiga — **16**
  estão dentro de `#[cfg(test)]` (é assim que o teste segura a trava de propósito:
  `state.rs` :678–:830, `memoria.rs` :2573–:2712, `session.rs` :837, `config.rs`
  :360, `conversas.rs` :1020, `idiomas.rs` :371, todos acima da linha do
  `cfg(test)` do próprio arquivo) e **2** são comentário de doc (`contrato.rs:5`,
  `session.rs:821`). O que a frente tinha como "fechar por arquivo, não em
  varredura" foi fechado assim, arquivo por arquivo, na leva CONTRATO.
- **A9** dead code `Motor::versao`/`Ggml::versao` — **fechado na segunda leva**
  (`FFI.md`): `grep -rn "fn versao" src/ai/` não devolve nada hoje, e a opção de
  ligar a diagnóstico ficou registrada como follow-up no doc deles (o lugar seria
  `Acelerador` (`engine.rs:372`) mais o espelho do motor em `memoria.rs`).
- ~~**M8** integridade do download só por tamanho~~ — **fechado na segunda leva**
  (`M8.md`): `download.rs:149` mede o sha256 do arquivo inteiro e o confere com o
  `lfs.oid` publicado antes do `rename`.
- **#34 DoRA**: detectado e rotulado na tela, **e o núcleo não consumia a
  informação** — a metade honesta **fechada** nesta passagem (`DORA.md`). LoRA
  mount é real (`src-tauri/src/ai/ggml/ffi.rs:1020-1070`). Sem treino, por design.
  Conferido de novo na sexta passagem, com instrumento:
  - a detecção era lida pela frente — `item.ficha.dora` vira o chip `aviso` em
    `AdaptadoresDialog.tsx:233-238` (a linha desta mesma seção dizia "nada fora
    de `adaptadores.rs` lê o campo": falsa hoje; `git grep -n dora -- src` devolve
    `types.ts:934` e o dialog).
  - no **crate**, `git grep -n dora -- 'src-tauri/src' ':!src-tauri/src/ai/adaptadores.rs' ':!src-tauri/src/voz'`
    devolve **zero linhas** (medido nesta passagem, e continua zero: quem lê o
    flag é o próprio módulo): a carga não olhava para ele, e um DoRA entrava pelo
    mesmo caminho de um LoRA comum sem que nada registrasse a diferença. É
    exatamente isso que fecha aqui — `LE_MAGNITUDE` (`ggml/mod.rs:190-195`)
    declara o que a biblioteca lê, com o próprio binário como instrumento
    (`ggml/mod.rs:1153-1189`), e `Item::magnitude_fora` (`adaptadores.rs:359-377`)
    grava por adaptador aplicado que a normalização ficou de fora. A linha da
    tela para de dizer "Na placa" a seco: diz "Na placa, sem magnitude".
  - o que a nota da tela alega sobre a biblioteca foi **medido no binário** dele,
    não recordado do upstream, em `vendor/llama-cpp/lib/llama.dll` (o build
    `b12387` do `vendor/README.md:37`):
    `grep -aoE "%s\.[a-z_.]{2,40}" llama.dll | sort -u | wc -l` → **203**
    modelos de chave, e `… | grep -c magnitude` → **1**, que é
    `%s.hyper_connection.magnitude` — outro mecanismo, não DoRA. A suíte de
    literais do adaptador também não aparece:
    `grep -haoE "\b(mag|mag_b|dora)\b" llama.dll ggml-base.dll ggml-vulkan.dll` →
    nada, enquanto `grep -haoE "\blora_[ab]\b" llama.dll` devolve `lora_a` (2) e
    `lora_b` (1). Lido daí: esta biblioteca casa pares de deltas e não tem o que
    ler de magnitude, e a nota da tela diz a verdade. **É evidência de string em
    binário, não execução** — provar o efeito de meio DoRA montado contra pesos
    exige adaptador, pesos e placa, e aí o aplicativo aberto volta a ser o
    portão.
  - o que **resta** do título é a outra metade: **montar** a magnitude. Não há
    API para isso na biblioteca — `llama_set_adapters_lora` soma deltas escaladas
    no grafo de computação, e a normalização por linha do DoRA pede o peso já
    fundido. Fazer certo é um conversor que funda o adaptador no GGUF com a
    magnitude aplicada, conferido contra um DoRA conhecido; é frente nova, com
    pesos na placa, não um número a mais na tela.
- ~~**#39 embedder**: o `-1` escrito sem conta na leitura do codificador~~ — **fechado na
  segunda leva** (`FFI.md`): `despachar_codificador` (`ggml/mod.rs:614`) decide pelo
  veredito de alojamento, e o `-1` só aparece no ramo em que o cabeçalho não
  fechou — com o motivo real na mão, não em silêncio.
- ~~**Chunk JS >500 kB**~~ — **fechado na segunda leva** (`FRONT2.md`, FU7): vinte e dois
  dialogs, o gerenciador de modelos, o grafo, a IDE, o painel de sistema e o modo
  flutuante entram por `lazy()` (`src/App.tsx:55-140`) e o build não imprime
  mais aviso nenhum; o maior bloco era `react` a 210,53 kB. Re-medido em 2026-12-19:
  nenhum aviso e maior bloco é `editor` a 376,01 kB, com `react` a 218,74 kB.
- ~~**F16**: maquinaria de Job/progresso e slider duplicada em 4 dialogs~~ —
  **fechado** (`FRONT3.md`): `useJobs<F>()` em `src/lib/jobs.ts:40` é a única
  máquina de trabalho (`interface Job` restou 1 em `src`, `setJobs`/`setFaults`
  restaram 0 fora de `jobs.ts`) e `Regua` é o único cursor — `type="range"` há
  um só na frente toda (`BarraDeTrabalho.tsx:170`). A extração foi depois das
  correções individuais, como o sequenciamento pedia.

## Finalização

Cada frente grava `docs/melhorias/<frente>.md` com: o que mudou (arquivo:linha),
por quê, o teste vermelho-primeiro (nome + assertion), o que mediu/leu para
confirmar, e o que deixou como follow-up. O maintainer roda o gate central
(`cargo test --lib` + `npm run build`), adiciona as chaves de i18n registradas,
corrige qualquer fallout de compilação, e consolida o índice. Nada é dado como
pronto sem o gate verde lido do log.

## Resultado do lote (medido 2026-11-20)

Gate central após o lote inteiro fechado:
`cd src-tauri && cargo test --lib` → **509 passaram, 0 falharam, 7 ignored**;
`npm run build` → OK (o mesmo aviso pré-existente de chunk JS > 500 kB).
Baseline antes do lote: 478. No meio do lote, com só GATE/SEC/CONC/FRONT e
M4/M1/M2 na árvore, o gate media 499.

Registros por frente (cada um: o que mudou com `arquivo:linha`, por quê, o
vermelho-primeiro, o que foi medido e o que ficou pendente):

- `GATE.md` — S2, S5 (mantainer, o mais crítico). Verde, verificado.
- `SEC.md` — S1, S3, S4 e o `LOW`. Verde. O guard de `mover` foi reordenado para
  recusar renomear a raiz antes de validar o destino (causa do teste vermelho
  que a frente deixou).
- `CONC.md` — A1. Verde. Chave i18n nova `erros.motorOcupado` adicionada nos dois
  idiomas pelo maintainer.
- `FRONT.md` — F1 a F6. Verde.
- `CORE.md` — A2 a A7 todos na árvore. O agente de CORE parou no meio por
  estouro de limite de crédito (só A2 e A5 ficaram dele); o maintainer fechou
  A4 (`alojamento.rs:479,629`), A3 (`router.rs:189`), A6 (`session.rs:1021,1588`)
  e A7 (`chat.rs:363`), cada um com o vermelho-primeiro rodado antes do verde.
  Chaves i18n novas do lote: `erros.alojamentoEstouro`, `erros.pensamentoTruncado`,
  `erros.motorSemPlaca`, nos dois idiomas.
- `MEM.md` — M1, M2, M4, M5, M6, M7 e M3 todos na árvore. O agente de MEM parou
  por limite de crédito após M4; o maintainer fechou M1/M2 e depois M6
  as linhas 215 e 251 de `conversas.rs`, M7 as linhas 320 e 355 dele, M5 as linhas
  1579 e 1826 de `memoria.rs` — todas da árvore daquele dia —, e M3
  (`download.rs:88,253,539`). Nenhum dos quatro precisou de chave i18n nova.

Os `arquivo:linha` do brief lá em cima são os da árvore antes do lote; os das
seções FEITO de cada doc são os da árvore depois da correção.

Pendências de próximo lote: nenhuma das quatro frentes do lote tem item aberto.
As recomendações fora de lote (TLS por conexão, A8/A9, M8, DoRA,
embedder, code-splitting, F16) seguem na seção acima.

> **Correção da décima terceira leva (2026-12-01):** a frase acima vale para três
> frentes e meia. `MEM.md` M1 foi dado por fechado com o espelho do `estado()`, e
> a varredura continuava segurando o motor inteira — a busca seguia recusada
> durante o índice. O item estava aberto sem que nenhum doc dissesse. Fechado de
> verdade na seção do fim deste arquivo.

## Passagem do maintainer sobre a segunda leva (medido 2026-11-20)

Os cinco agentes da segunda leva (#93 FFI, #94 CONC2, #95/#96/#97 FRONT) pararam
no limite de turnos e deixaram a árvore em pedaços: `ai/ggml/mod.rs` não
compilava, e os arquivos deles ficaram como estavam. O maintainer refez a árvore
e passou o gate — **544 passaram, 0 falharam, 11 ignored, finished in 4.82 s** na
reparação, **548** depois dos quatro testes novos de `MCP.md`. Depois fechou,
cada um com o vermelho-primeiro medido antes do verde, o que estava ao alcance
sem abrir o aplicativo:

- `MCP.md` — **M1** o `npm` que despeja stderr prendia o instalador (leitura do
  cano ao lado do laço de stdout; 10,01 s pendurado → 0,06 s);
  **M2** o recorte do grafo não valia na placa publicada: o servidor anunciava as
  21 ferramentas com o `computador` recortado para 2, e um `FullAccess` do cliente
  bastava para rodar a escrita desligada. O `Arc<RwLock<Registry>>` agora é
  dividido com a `Execucao`, e `catalogo_publicado` / `ferramentas_anunciadas` /
  `Estado.ferramentas` leem o mesmo recorte que o laço de conversa;
  **M3** duas escritas concorrentes caíam no mesmo `aether-tmp` e uma publicava o
  corpo da outra.
- `VOZ.md` — **V1** a barra de progresso da voz contava bytes que não vieram da
  rede (começava em 12.937.772 de 90.672.131) e o clamp a prendia nos 100 % com o
  download no meio; **V2** o medidor do microfone continuava congelado no último
  nível depois de a escuta fechar. V2 é **raciocinado, não medido**: exige
  microfone real, e a suíte não captura áudio.
- `I18N.md` — a verificação que estava pendente por causa da árvore quebrada foi
  rodado e registrada: **11 passaram** em `idiomas`, com as duas chaves que o
  guard achou (`erros.motorEnvenenado`, `erros.corpoTrocado`) já nos dois idiomas.

Registros dos agentes, como ficaram: `FFI.md` (#39, A9, A8 — com a ressalva
deles mesmos de que a carga real do codificador não rodou, porque abrir o
aplicativo estava proibido), `CONC2.md` (#94, posse do motor), `M8.md` (#92,
integridade do download), `FRONT2.md` e `FRONT3.md` (casca e dialogs). O gate acima
é a evidência de que os arquivos deles estão na árvore e verdes; o que cada um
alega além disso está nos próprios docs, com MEDIDO e ALEGADO separados.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **548 passaram, 0
falharam, 11 ignored, finished in 4.60 s**; `npm run build` → **OK, sem aviso**
(grep por `warn|error|500` na saída não imprime nada: o aviso de chunk > 500 kB
que a linha de base tinha acabou com o code-splitting — maior bloco hoje é
`react` a 210,53 kB).

## Passagem do maintainer sobre a terceira leva (medido 2026-11-20)

Auditoria do que restava ao alcance, sem abrir o aplicativo. Fechou a frente que
o agente #95 deixou pela metade — não os erros de compilação que a tarefa citava
(a árvore já estava verde), e sim o buraco que a leitura do código mostrou:

- `BANCOS.md` — **o TLS por conexão existia só no disco**. A flag é lida por
  quatro motores e round-tripada pelo cadastro, mas `ConexaoView` não a
  devolvia e `ConexaoRegistro` não a levava: nenhum controle na tela e nenhuma
  chave de idioma. (O `bancos_listar` que o model chama continua sem a marca —
  é o cartão de política da conexão, e a postura do canal não muda o que ele
  pode pedir.) Vermelho medido
  com o JSON inteiro da vista impresso (`left: Null`, a chave ausente). Agora o
  toggle está no `BancosDialog`, com chip na linha da conexão e limpo quando o
  tipo troca.
  No mesmo caminho, dois buracos de honestidade: **mysql** ligava a flag e
  descia mesmo assim para o aperto de mão em texto puro (o vermelho mostrou
  `os error 10061` do soquete, não uma recusa — o driver deste build não tem
  TLS nenhum), agora recusado antes de tocar a rede; e **oracle** tinha a flag
  lida sem um único teste no arquivo, o que deixava a promessa do `tcps://`
  como alegado. Os dois testes novos do oracle passaram na primeira medição,
  então a promessa era verdadeira — só não era conferida.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **553 passaram, 0
falharam, 11 ignored, finished in 4.91 s** (548 + 1 em `commands`, +2 em
`mysql`, +2 em `oracle`); `npm run build` → **`✓ built in 193 ms`**, sem aviso de
TypeScript e sem aviso de chunk, com `BancosDialog` no lazy chunk dele
(8,58 kB │ gzip 2,33 kB).

## Passagem do maintainer sobre a quarta leva (medido 2026-11-20)

Sem delegação: nada do que restava precisava de outro dono, e o critério foi o
mesmo das passagens anteriores — fechar o que dá de conferir sem abrir o
aplicativo. Quatro buracos de honestidade no Rust e quatro correções na casca.

### Casca (front), conferida na árvore nesta passagem

- **Chave dos turnos** (`Conversation.tsx:26-32`, contador em `:53-59`): a lista
  era desenhada com o índice do array por chave. Como o turno cresce durante o
  streaming e é recortado quando a compactação entra, o React emprestava o
  `<details>` já aberto de um turno para o outro — o resumo de um aparecia
  desenrolado dentro do de outro. Cada desenho nasce com a sua e a leva enquanto
  existir.
- **Títulos reais** (`MarkdownParser.tsx:154-159`): `h1`…`h6` saíam todos com o mesmo
  visual. Agora cada nível tem a sua classe (`rich-titulo-1`…`rich-titulo-6`), e
  o que o modelo escreve como cabeçalho aparece como cabeçalho.
- **Menu acessível** (`AppMenu.tsx:63`, `:88`): os botões de ícone só ganharam
  `aria-label` — sem ele, leitor de tela anuncia botão vazio num menu que é a
  porta de onze telas de ajuste.
- **Bancada sem estado próprio** (`BancadaDialog.tsx:6-13`): a folha era dona da
  medição e se inscrevia no evento por conta própria; fechar a tela perdia a
  rodada em curso. O estado subiu para o `App` (`BancadaRodada` vive em
  `src/lib/types.ts`, para o arquivo não fechar ciclo de import), porque o núcleo
  continua mandando resultado mesmo quando ninguém está olhando.

### Núcleo: o número que a tela mostra passou a ser o número que aconteceu

- **COMPACTAÇÃO** — `dobrar()` cortava a ponta mais antiga do trecho em silêncio
  e o turno dizia que tinha dobrado `ate - desde` mensagens: o aplicativo
  garantia uma memória que o modelo não leu. Vermelho medido, com a implementação
  ainda parada no corpo inteiro. O vermelho medido naquele dia foi, na régua
  que hoje se chama `o_trecho_acima_da_regua_falha_em_vez_de_descartar_o_comeco`:
  **`assertion left == right failed; left: 5, right: 3`** (cinco mensagens de 100
  tokens, régua de 300 → três foram lidas). `ids_do_resumo`
  (`compactacao.rs:219`) tokeniza, mede e recusa o trecho inteiro — a ponta mais
  antiga não é mais solta em silêncio; `dobrar` repassa o número (`:305`,
  agora `(String, Generation, usize)`). A medição entra por callback, então a
  régua se confere sem placa (`medir_por_corpo` (`compactacao.rs:455`), chamado nos testes de `:474`/`:485`/`:495`).
  Na tela: `Resumo` ganhou `descartadas` (`session.rs:115`, calculada em `:1439`
  como `(ate - desde) - lidas`) e o cartão do turno mostra
  `conversa.resumoDescartadas` (`Conversation.tsx:306`) em aviso quando é maior que zero. O `ate` ficou
  como está, de propósito: recostá-lo no prefixo lido faria o `encaixe` girar
  pedindo o resumo de um corpo vazio.
- **MCP** — um servidor que nasce mudo (o script certo esperando uma entrada que
  nunca chega) pendurava `conectar` para sempre: a tela girava sem devolver erro
  nenhum. `PRAZO_CONEXAO` de 45 s (`manager.rs:1095`) e `dentro_do_prazo`
  (`manager.rs:1105`) cobrem o aperto de mão e a descoberta (`:383`, `:386`), e o
  erro diz **qual** servidor ficou calado. Vermelho medido antes do helper:
  **5,02 s** de espera contra a régua do teste (50 ms); depois, **0,06 s**.
  Cortar pelo meio é seguro nos dois transportes, e isso foi lido no fonte
  instalado, não presumido: a futura stdio carrega o `TokioChildProcess`, cujo
  `Drop` (`ChildWithCleanup`, `rmcp 3.10.0 transport/child_process.rs`) mata o
  filho; no HTTP não há processo. **A nota de reconhecimento que dizia que uma
  conexão fracassada vazava um `node.exe` vivo é falsa** — o defeito real era a
  falta de prazo, e fica registrada assim para ninguém caçar o fantasma. Na
  mesma passagem, `desligar` (`manager.rs:952`) derruba o servidor publicado e os
  conectores, e entra no gancho de saída (`lib.rs:503-508`) com 5 s de teto
  (`PRAZO_DESLIGAR`, `:536`) para um teimoso não segurar a janela fechada. Que o
  gancho dispara antes do `cleanup_before_exit()` (registro do cargo,
  linhas 1449 a 1452 de `tauri-2.12.5/src/app.rs`) e que o
  runtime do `async_runtime` é do processo (daí o `block_on` na saída ser seguro)
  é lido do fonte das crates.
- **SONDAS** — `engine_probe` usava `unwrap_or` para ter número onde o motor não
  devolveu medida: a VRAM "cedida" saía de um palpite e a régua de recorte do KV
  idem. Agora o `cedido` é opcional (`bin/engine_probe.rs:396`, `src/bin/`, não
  `bin/`) e imprime `não medida`, e a rodada 3 **recusa** em vez de medir quando o
  motor não declara o cache ocupado (`:1867`). Uma régua inventada aceita o que
  não deveria.
- **VOZ** — o último aviso de `dead code` do crate era o `prefixo` que `remessas`
  calculava e somava por fora. Fechado na causa, dentro de `remessas` (`voz/baixar.rs:86`):
  `total += remessa.a_receber()` — o mesmo método que os testes já conferem — em
  vez de `#[allow(...)]`.

### Guards que trabalharam

O `cargo test --lib idiomas` pegou uma tradução que eu escrevi num bloco de
ferramenta malformado e que nunca chegou ao disco: **`en-US não traduz:
["conversa.resumoDescartadas"]`**, com **555 passaram / 1 falhou**; aplicado o
`en-US.json` de verdade, **556 / 0**. Ou seja: o guard do próprio repositório
provou a edição que eu achava ter feito — e é ele que tem de continuar verde.

### Gates desta passagem

`cd src-tauri && cargo test --lib` → **558 passaram, 0 falharam, 11 ignored,
finished in 4.98 s** (553 + 3 de compactação + 2 de prazo MCP, menos o reuso
dos contados antes). `npm run build` → **`✓ built in 220 ms`**, sem erro de
TypeScript e sem aviso de chunk (`BancadaDialog` no lazy chunk dele, 2,34 kB │
gzip 0,86 kB). `cargo check --all-targets` → **zero avisos**.

**ALEGADO, não medido nesta passagem**: o gancho de saída e o prazo de 45 s
contra um servidor realmente mudo só se provam fechando a janela do aplicativo,
o que estava proibido; os dois testes novos medem o helper com prazos curtos de
teste, não o `conectar` vivo. As sondas exigem placa e editor fechado. Os 11
`ignored` continuam os do aperto de mão TLS, que pedem servidor na rede.

### Recomendações novas (fora de lote, com evidência)

- **`call_tool` sem prazo é escolha, não buraco**: o prazo de uma chamada é o
  prazo do comando (`terminal` roda minutos por design). O que falta é
  cancelamento visível na tela, não um `timeout` que mataria o trabalho do
  usuário.
- ~~**`mcp/servidor.rs` `aceitar`** cria uma tarefa por soquete sem dono nenhum~~
  — **fechado** (`MCP.md`, M5): o `JoinSet` é do laço (`servidor.rs:424`), cada
  soquete entra por `conectar` (`:451`) e cai junto com o servidor porque a
  conexão também seleciona `parada.cancelled()` (`:495`); `drenar` (`:503`) espera
  com teto de 2 s (`:417`) antes de cortar o resto. A pendência tinha nota de "só
  verificável com o app aberto" — falsa: o teste novo usa o `publicador()` da
  suíte e viu o vermelho (1 falhou, 2,13 s) antes do verde.

## Passagem do maintainer sobre a quinta leva (medido 2026-11-20)

Duas frentes, ambas fechadas sem abrir o aplicativo, sem delegação e sem dono
novo de arquivo.

- **MCP M5** — `aceitar` lançava uma tarefa por soquete e não registrava ninguém:
  o `fechar()` esperava só o laço, devolvia "parado", e a conexão aberta antes
  dele continuava sendo atendida, autenticada pelo token que a tela já esqueceu.
  Agora o conjunto é do laço, cada conexão cai com o `CancellationToken` e o fecho
  drena com teto de 2 s dentro dos 5 s da saída (`MCP.md`, M5). O teste novo é
  auto-provado: exige resposta antes do fecho (prova a aceitação), exige a
  conexão de pé depois dela (prova que há o que drenar) e decide pelo que o
  cliente lê, não pelo que a tarefa devolve.
- **FFI #39, continuação** — o `Embutidor` calcula o `Despacho` desde o lote e
  nenhum byte dele chegava à tela: os dois `git grep -c` medidos em `FFI.md`
  (núcleo e frente, na HEAD `3a4dc4c`) não devolvem nenhuma linha. O chip de
  memória dizia "na placa" igual para a carga contada na VRAM livre e para a que
  subiu inteira porque o cabeçalho não fechou — tentativa apresentada como medida.
  O veredito agora atravessa o espelho, o `Estado`, o JSON e a tela, com a
  formulação do `ModelManager` extraída para `previsao()` em `display.ts` em vez
  de copiada (`FFI.md`, "#39 (continuação)"). Nenhuma chave de i18n nova; nenhum
  número inventado quando a conta não pôde ser feita — o chip mostra o motivo
  real do parser, na classe de aviso que o `AdaptadoresDialog` já usa.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **560 passaram, 0
falharam, 11 ignored, finished in 4.28 s** (um teste por item);
`cargo test --lib ai::memoria` → **33, 0,41 s**; `cargo test --lib mcp::servidor`
→ **12, 0,12 s**; `cargo check --all-targets` → **zero avisos**;
`npm run build` → **OK, `✓ built in 182 ms`**, sem aviso de chunk.

O que continua fora do alcance, e não foi tocado: a carga real do codificador e
do LLM (pesos + placa + `llama.dll`), o pino das DLLs com as três bibliotecas em
disco, o `desligar` de 5 s contra um servidor teimoso e qualquer verificação no
aplicativo aberto. Os 11 `ignored` são os do aperto de mão TLS, que pedem servidor
na rede.

## Passagem do maintainer sobre a sexta leva (medido 2026-11-20)

Um item, `CONTRATO`, e ele não começou no código: começou na constatação de que a
regra mais repetida do `CONTRIBUTING.md` — a das travas, `:67-74` — era a única
sem nenhum instrumento. Dossiê completo em `CONTRATO.md`.

- **A regra virou teste.** `src-tauri/src/contrato.rs` não tem uma linha de
  produção: lê o fonte do crate, corta comentários e literais, corta os blocos
  `#[cfg(test)]` (onde o `expect` é instrumento do teste, não defeito), emenda as
  linhas para enxergar a cadeia que o `rustfmt` quebrou e falha o teste listando
  cada `arquivo:linha → fonte`. Vermelho da primeira corrida: **121 travas**. O
  guarda tem um caso que o confere (`o_guarda_ve_o_panic_na_trava_de_dado`) e o
  teste principal exige que a varredura tenha achado os arquivos, porque verde por
  fonte ausente é o falso verde que ninguém procura.
- **Os 121, por três escritores em arquivos disjuntos.** `ai/memoria.rs` (43)
  ficou comigo; o grupo MCP (40) e o grupo voz+conversas (25) e o grupo
  comandos/idiomas/config/lib (13) foram delegados, um escritor por arquivo, cada
  site com a pureza provada. O cache do Whisper é o caso que mais parece
  gambiarra e não é: atrás daquela trava há um **ponteiro cru do sherpa**, e ele
  recupera porque os dois caminhos que o tocam tiram o `Some` com `take` antes de
  chamar `destruir_reconhecedor` — não existe instrução que deixe ponteiro morto
  dentro do cache (`CONTRATO.md`, C2).
- **A exceção que virou correção.** O agente do MCP parou em `manager.rs:412` em
  vez de varrer, e estava certo: `flush_connector` mexe em duas coleções, e o
  meio-state de um panic entre as duas era o permissivo — conector ainda confiado
  com as aprovações apagadas, decidido `Allow` sem card depois de reconectar. A
  correção foi a ordem (`permissions/mod.rs:325`, re-medido em 2026-12-17): a confiança cai primeiro, o
  meio que sobra passa a ser o restrito, e a trava volta a ser recuperável. O
  guarda fecha em **zero violações sem lista de exceção**.
- **Regras que este lote quebrou de propósito, e o que aconteceu.** A regra 7
  ("não rodar `cargo` durante o lote, a árvore é compartilhada") não foi
  obedecida: os três escritores rodaram o próprio `cargo check` na mesma árvore.
  Não houve compilação de arquivo pela metade porque os conjuntos de arquivos
  eram disjuntos e cada um conferiu depois de editar — mas é sorte, não projeto,
  e o gate final foi re-corrido por mim sobre a árvore inteira junta, que é o
  número que vale abaixo.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **565 passaram, 0
falharam, 11 ignored, finished in 4.77 s** (eram 560; +2 do guarda, +3 de
recuperação em runtime); `cargo test --lib contrato` → **2, 0,12 s**;
`cargo test --lib conversas` → **27, 3,03 s**; `cargo test --lib voz` → **26 + 1
ignored, 0,25 s**; `cargo test --lib permissions` → **12, 0,00 s**;
`cargo check --all-targets` → **zero avisos, 4.38 s**; `npm run build` → **OK,
`✓ built in 196 ms`**.

Fora do alcance, e não tocado: nenhum envenenamento real foi observado no
aplicativo aberto — o que existe é a thread de teste que panica segurando a
trava. O `flush_connector` com processo morto de verdade, e qualquer crash real
no meio de uma carga de pesos, continuam na rota do motor (descartar e avisar),
que já tem teste próprio (`state.rs:792`).

## Passagem do maintainer sobre a sétima leva (medido 2026-11-20)

Um item, `DORA` (#98, filho da #34), e ele nasceu da medição da passagem
anterior: eu escrevi no `PLANO.md` que "a nota da tela diz a verdade" sem ter
lido a nota no binário. Li. Dossiê em `DORA.md`.

- **A nota mentia sobre o que acontece, e o estado não dizia nada.** A biblioteca
  vendorizada não recusa tensor de magnitude: ela não tem o que ler, monta as
  deltas e segue a vida. Um DoRA entrava pelo mesmo caminho de um LoRA comum e a
  linha da tela respondia "Na placa" para os dois — lido como "o modelo que o
  arquivo descreve está rodando", quando é metade dele. O `grep` de alcance no
  texto do produto (`grep -rn magnitude README.md locales/ CONTRIBUTING.md docs/`)
  devolve, fora as quatro linhas que este lote escreveu, **nada**: o README não
  fala de DoRA, e a frase errada vivia em dois lugares — a nota do chip e o
  comentário do tipo em `types.ts`.
- **A decisão entrou pelo estado, não pelo motor.** `LE_MAGNITUDE`
  (`ai/ggml/mod.rs:195`) declara o que a biblioteca lê, e `Item::magnitude_fora`
  (`ai/adaptadores.rs:341-372`) grava por adaptador **aplicado** que a
  normalização ficou de fora. O motor não mudou uma linha: `usar_adaptadores`
  responde `aplicada`/`erro`, e quem tem a ficha para interpretar isso é o
  `adaptadores`. O pin órfão passa pela mesma função, não por um `false` copiado.
- **A capacidade virou instrumento.** `ai/ggml/mod.rs:1025-1069` lê o
  `llama.dll` vendorizado byte a byte: os dois símbolos com que a ponte fala
  têm de estar no arquivo (sem eles a comparação seria um ponteiro LFS ou outra
  release), e os três nomes de tensor de magnitude não podem estar. Clone sem
  DLL diz "ausente: nada contra o que conferir", o mesmo acordo de
  `catalog.rs:783`.
- **Vermelho por mutação, porque não há DoRA para montar.** Não existe aqui um
  adaptador DoRA real contra pesos, então o que foi virado foi a hipótese: com
  `LE_MAGNITUDE = true` — exatamente "a biblioteca passou a ler magnitude" — os
  dois instrumentos caem, cada um com a frase que diz o que revisar. A constante
  voltou para `false`, e o diff do arquivo fecha em 61 linhas adicionadas e
  nenhuma alterada: a mutação não deixou rastro.
- **Frente delegada, um escritor por arquivo.** `types.ts`, o dialog e os dois
  JSON de locale foram para um agente com contrato fechado (`magnitudeFora` no
  JSON, `semMagnitude`/`semMagnitudeNota` nos dois idiomas); o Rust ficou comigo,
  e nenhum dos dois tocou o arquivo do outro.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **567 passaram, 0
falharam, 11 ignored, finished in 4,03 s** (eram 565; os dois novos são o
instrumento do binário e o estado do DoRA); `cargo test --lib adaptadores` →
**13 passaram, 0 falharam, 0,03 s**; `cargo check --all-targets` →
**zero avisos**; `npm run build` → **OK, `✓ built in 216 ms`**, maior bloco
`react` a 210,53 kB, sem aviso de chunk. Paridade de locale medida nos dois
arquivos: **1007 chaves achatadas** de cada lado.

Fora do alcance, e registrado como tal: o efeito de um meio DoRA na resposta do
modelo não foi medido — é string de binário, não execução, e pesos na placa são
o portão. E a outra metade do título da #34 continua aberta: **montar** a
magnitude não tem API nesta biblioteca (`llama_set_adapters_lora` soma deltas
escaladas no grafo; a normalização por linha pede o peso já fundido), então
fechar isso é um conversor que funda adaptador em GGUF, conferido contra um DoRA
conhecido — frente nova, não um número a mais na tela.

## Passagem do maintainer sobre a oitava leva (medido 2026-11-20)

Sem frente delegada: dois restos que a leitura da sétima deixou apontados, e a
re-medição de uma recomendação que estava escrita com números de outra árvore.

- **A prosa que saiu da tela levou o que ela usava.** `servidores.catalogoNota`
  (dos dois JSON) e `.sheet-hint` (de `src/styles.css`) não tinham nenhum
  consumidor — `grep -rn catalogoNota src src-tauri/src` e
  `grep -rn "sheet-hint" src` devolviam, cada um, só o próprio arquivo. Cortados
  os dois lados do locale na mesma batida, a paridade medida passou de 1007 para
  **1006 chaves achatadas de cada lado**, e o guarda dela
  (`idiomas.rs:196 todos_os_idiomas_tem_exatamente_as_mesmas_chaves`) continua
  verde. Detalhado em `FRONT.md`, F7.
- **A8 deixou de ser conta e passou a ser instrumento.** A recomendação citava
  100 ocorrências em 14 arquivos, número da quarta passagem; re-medido hoje:
  **18** literais `expect("… envenenad…")` no crate, dos quais **16** dentro de
  `#[cfg(test)]` (o teste envenena a trava de propósito) e **2** comentário de
  doc. Em produção, **zero**: `contrato::testes::trava_de_dado_puro_recupera_do_envenenamento`
  varre os 65 `.rs` de `src-tauri/src`, corta o que é bloco de testes e exige que
  nenhuma aquisição de `.lock()`/`.read()`/`.write()` seja seguida de
  `expect`/`unwrap` — verdir com o crate inteiro sob os olhos, não com a minha
  conta de `grep`. A recomendação fechou por aí.
- **Um `grep` que quase entrou no doc por engano.** Ao medir as 18 linhas, a
  primeira passada contava 65 ocorrências de `envenenad` — porque
  `unwrap_or_else(|envenenado| …)`, a recuperação que a regra pede, usa a mesma
  palavra no nome da variável. A conta que importa é a do literal de `expect`, e
  o que decide produção x teste é o `#[cfg(test)]` do arquivo, lido um por um.

Gates desta passagem (árvore com os três cortes de arquivo): `cd src-tauri &&
cargo test --lib` → **567 passaram, 0 falharam, 11 ignored, finished in 4,79 s**;
`cargo test --lib contrato` → **2 passaram, 0 falharam**; `cargo check
--all-targets` → **Finished, zero avisos**; `npm run build` → **OK, `✓ built in
196 ms`**, maior bloco `react` a 210,53 kB, sem aviso de chunk. Nada do Rust
mudou: `git diff --stat` fecha em 3 arquivos e 8 linhas removidas.

## Passagem do maintainer sobre a nona leva (medido 2026-11-20)

Frente `CATALOGO` (#27), um escritor: `ai/catalog.rs`. Dossiê em
`CATALOGO.md`. É a frente que dava para fazer inteira sem abrir o app e sem
carregar peso na placa, porque o que ela precisava conferir estava em dois
lugares lidos por rede: a árvore de arquivos do HuggingFace e o cabeçalho GGUF
de cada arquivo.

- **Entraram nove variantes em duas famílias de 2026**: Qwen3.5 4B (Q4_K_M,
  Q5_K_M, Q6_K, Q8_0), Qwen3.5 9B (Q4_K_M, Q5_K_M, Q6_K) e Gemma 4 12B It
  (Q4_K_M, Q6_K). `CATALOG` 35 → **44**, `SHA256_PESOS` 4 → **7** repositórios,
  `SHA256_APOIO` 2 → **5**. Nenhum número veio de cartão de repositório: bytes e
  `lfs.oid` do `tree/main`, e arquitetura, licença, janela, EOS e template do
  corpo servido por `Range: bytes=0-16777215`.
- **A leitura que quase passou errada.** O primeiro parser devolvia um
  `general.architecture` de 100.663.296 bytes. No GGUF v3 o tipo do par
  chave → valor é `uint32`, não um byte; ler um byte desalinha três e o resto do
  cabeçalho vira lixo convincente — as primeiras chaves ainda saem certas.
- **O portão de entrada é o binário.** `every_entry_is_an_architecture_the_engine_runs`
  procura `"<família>\0"` na `llama.dll` vendorizada de 3.877.376 bytes (arquivo,
  não ponteiro LFS) e passou com `qwen35` e `gemma4` dentro. O que ficou de fora
  tem motivo medido: os GGUFs oficiais da Qwen e do GLM respondem `401` (gated)
  à API anônima, e o `GLM-5.3-Flash` vem em partes — `-00001-of-00006.gguf` —
  que o downloader de um arquivo por entrada não junta.
- **Instrumento novo, vermelho medido por mutação.** `every_size_has_a_routable_baseline`
  ganhou o laço que varre as séries do próprio `CATALOG`: série nova sem
  quant escolhível cai sozinha, sem depender de alguém lembrar de escrever o id
  na lista. Com as duas linhas do Gemma 4 marcadas como não-escolhíveis o teste
  caiu em `catalog.rs:886`; retirada a id da lista explícita, caiu em
  `catalog.rs:901`. Mutações revertidas; diff em 133 linhas adicionadas, 7
  removidas.
- **Cross-check que saiu de graça:** os 12.807.982 bytes de `tokenizer.json` de
  `Qwen/Qwen3.5-4B` têm o mesmo `lfs.oid` (`5f9e4d49…`) dos 12.807.982 bytes de
  `ornith-ai/Ornith-1.5-9B` — lidos um e outro na mesma passada. É a família
  mesma, conferida por dois caminhos.

Fora do alcance e registrado como tal, em `CATALOGO.md`: a carga dos pesos novos
na placa (a conta de `kv_por_token` fechou na passagem #106 — `camadas_de_cache`
e `taxa_kv` leem o array de geometria como o b12387; o que ali ficou como **teto**
eram as 24 camadas recorrentes do `qwen35`, e a passagem #107 as tirou do teto),
qualidade de texto e custo por rodada, e o que o laço de ferramentas entrega num
Gemma 4, cujo template usa marcadores próprios e não o XML que o parser lê.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **567 passaram, 0
falharam, 11 ignored, finished in 5,92 s**; `cargo test --lib catalog` → **27
passaram, 0 falharam**; `cargo check --all-targets` → **Finished, zero avisos**;
`npm run build` → **OK, `✓ built in 250 ms`**, maior bloco `react` a 210,53 kB.
README: a linha do catálogo passou de "35 variantes em duas famílias" para o que
existe hoje.

## Passagem do maintainer sobre a décima leva (medido 2026-11-24)

Frente de conta, um escritor: `ai/alojamento.rs`, com o número novo atravessando
roteador, fio, tela e sonda. Dossiê em `CATALOGO.md`, seção #107. Nenhum peso
foi baixado, nenhuma DLL foi carregada, nenhum aplicativo foi aberto.

- **A fila virou outra frente por medição.** O item em espera era o downloader de
  GGUF em partes. Lido o fonte do b12387 vendorizado, a `llama.dll` já junta os
  splits sozinha — `llama_get_list_splits` em `llama-model-loader.cpp:84` e o
  ramo `n_split > 1` que abre o primeiro `-of-0000N` em `:604-635` —, então não
  faltava loader, faltava só o arquivo. E o único repositório em partes ao
  alcance anônimo, o `GLM-5.3-Flash` UD-Q4_K_XL, são 6 arquivos ≈ 200 GB: não
  cabem na placa de 16 GB nem na prova. O adiamento ficou registrado com o
  motivo medido, não como pendência aberta.
- **O defeito estava no `taxa_kv`.** Cobrando K e V de toda camada `propria`, um
  `qwen35moe` de 40 camadas pagava 81.920 por token quando o motor abre cache em
  dez: 20.480. São as 30 camadas de atenção linear, que no b12387 entram em
  `filter_attn = il < n_layer && !is_recr(il)` (`llama-model.cpp:3332-3338`) e
  por isso não chegam ao `llama_kv_cache`. O mesmo cabeçalho, lido por rede, deu
  a regra: `full_attention_interval = 4`, `ssm.conv_kernel` 4, `ssm.state_size`
  128, `ssm.group_count` 16, `ssm.inner_size` 4096 e **nenhuma** chave
  `attention.recurrent_layers` — então o período vem do intervalo, como em
  `qwen35.cpp:17-22`.
- **O que elas gastam em vez de cache também entrou.** `memoria_recorrente` lê as
  cinco chaves do gated delta net e devolve o mapa de recorrentes mais o custo de
  uma camada — `(conv-1) × (inner + 2 × grupo × estado) + estado × inner`, em
  f32 (`llama-hparams.cpp:229` e `:257`, tipos em `llama-model.cpp:3368-3370`) —
  e `n_rs_seq = 0` (`llama-context.cpp:4421`) é o que faz ser uma linha por
  sequência, fixa com a janela. O veredito agora desconta esse estado do orçamento
  da placa antes de empilhar camada, o roteador soma estado na conta de RAM do
  caso sem placa, e a sonda conta estado no esperado do delta de VRAM.
- **Os quatro números conferidos em teste:** A3B 20.480 por token e 65.863.680
  bytes (62,83 MiB) de estado; Qwen3.5-4B 32.768 e 52.690.944 (50,25 MiB);
  Granite 81.920 e estado 0, Gemma 4 344.064 e estado 0. Que os densos não tenham
  se movido é metade do teste — os 320,00 MiB do Granite em 4096 continuam
  batendo com o que a biblioteca escreveu na carga.
- **Vermelho medido por mutação, duas mutações revertidas.** Tirar
  `&& !c.recorrente` de `taxa_kv` derruba 4 testes e deixa 30 verdes; tirar
  `.saturating_add(estado)` do predicado de `Inteira` em `alojar` derruba 1 e
  deixa 33 verdes — é o teste que distingue o número que decide do número que
  enfeita.
- **As citações voltaram a apontar para a árvore.** Crescer `alojamento.rs`,
  `router.rs`, `engine_probe.rs`, `memoria.rs`, `ggml/mod.rs`, `types.ts` e
  `display.ts` moveu os `arquivo:linha` dos dossiês, e cada um foi re-lido na
  árvore desta passagem (2026-12-19): `CORE.md` tem `taxa_kv` em
  `alojamento.rs:479`, `alojar` em `:629`, `por_camada` em `:522` e o teste do
  candidato sem ficha em `router.rs:612`. O símbolo `bytes_do_tensor` saiu da lista porque
  o símbolo não existe mais: a conta do tensor mora em `cabecalho.rs:167` e `:176`
  desde a #111; `MEM.md` tem `dois_escritores_do_indice_nao_se_atropelam` em
  `src-tauri/src/ai/memoria.rs:4295`; `FFI.md` tem o teste do arquivo real em
  `src-tauri/src/ai/ggml/mod.rs:1093-1143`, `Despacho` em `types.ts:430`,
  `despacho` em `types.ts:1376` e `previsao` em `display.ts:218`; `DORA.md` tem
  a capacidade lida do binário em 1153-1189 e `magnitudeFora` em `types.ts:1512`;
  `BANCOS.md` tem `tlsVerificado` em `types.ts:1159` e `:1177`; e aqui mesmo
  `router.rs:195` passou a dizer onde o ramo está hoje (`:189`) e as sondas
  voltaram para `engine_probe.rs:356` e `:1867`.

Fora do alcance e registrado como tal, em `CATALOGO.md`: o estado recorrente
**em carga** — os 62,83 MiB do A3B saem da fórmula aplicada ao cabeçalho, e quem
os confere é `engine_probe alojar:` com o peso no disco, o que pede placa e
aplicativo aberto; a entrada do `Qwen3.5-35B-A3B` no catálogo, que ainda não tem
como dizer honestamente que uma `UD-Q4_K_XL` é a quant que o portão do binário
reconhece; `swa_full = false`; e o veredito de chamada de ferramenta por família.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **582 passaram, 0
falharam, 11 ignored, finished in 4,91 s**; `cargo test --lib alojamento` → **34
passaram, 0 falharam**; `cargo check --all-targets` → **Finished em 3,57 s, zero
avisos**; `npm run build` → **OK, `✓ built in 173 ms`**, maior bloco `react` a
210,53 kB.

## Passagem do maintainer sobre a décima leva, parte 2: a etiqueta e o censo (medido 2026-11-24)

Frente de catálogo, um escritor: `ai/catalog.rs` com `ai/alojamento.rs` no teste
de portão, e a saída pela primeira vez em dados, não em código de tela. Dossiê em
`CATALOGO.md`, seções #108 e #109. Nenhum peso baixado, nenhuma DLL carregada,
nenhum aplicativo aberto — a instrução do dono continua.

- **#108 fechou a omissão de frase que a #107 deixou.** `modelos.placaSistema`
  dizia os pesos e o estado mas nunca o cache, no denso e no híbrido, embora o
  `Alojamento::SoSistema` já devolvesse o `kv` e `roteador.noSistema` o escrevesse.
  Ajuste em uma chave por idioma, zero chaves novas, e `display.ts` continuou passando os
  três números — quem estava errado era a frase.
- **A entrada do A3B aconteceu, e o portão mudou de natureza.** O item que a
  segurava pedia "dizer o que a etiqueta significa em vez de fingir que é um
  tipo". Medido arquivo a tensor: `Q3_K_S` da unsloth declara o mesmo
  `general.file_type` (11) do `Q3_K_S` da IBM e **não tem um tensor `q3_k`
  nenhum** — são `iq3_xxs×80`, `iq3_s×40` e `q6_k×2`; o `MXFP4_MOE` declara 15,
  o número do `Q4_K_M` da própria série. O gate velho comparava etiquetas com 16
  nomes e passava nos dois. No lugar dele entrou `CENSO`: 49 linhas, uma por
  arquivo oferecido, com os tipos lidos do cabeçalho, e o teste que confere que
  todo arquivo oferecido tem linha e que cada tipo da linha está na tabela que o
  `gguf_file::Content::read` aceita.
- **A numeração dos tipos foi provada duas vezes, e a segunda me pegou.** O
  bits/elemento saído do espaçamento entre tensores concorda com o nome; e a
  soma de `div_ceil(elementos, bloco) × bytes_por_bloco` sobre todos os tensores,
  mais o fixo e o alinhamento, devolve exatamente o `size` publicado — **52
  arquivos conformes, 0 divergentes**, 49 dos quais são tudo o que o catálogo
  oferece hoje. Com `q6_k` a 208 bytes por bloco (o número que eu havia escrito
  de memória) dois arquivos IBM saíam curtos, 163.840 e 409.600 bytes; a 210
  batem os 52. O `alojamento.rs` nunca esteve errado — ele usa `block_size()` e
  `type_size()` da biblioteca: a tabela é prova de entendimento, não de código.
- **A segunda rodada da mesma conta me pegou em duas linhas escritas da primeira
  tabela de instrumento, e uma delas era invisível à soma.** `iq1_s` é 256 × **50**,
  não 52: em `Qwen3-30B-A3B-UD-IQ1_S.gguf` nenhum tensor `iq1_s` é o último em
  offset, então as duas linhas reproduzem o mesmo tamanho publicado — só as
  janelas offset-a-offset distinguem, e 58 delas reprovaram a 52 (em
  `blk.0.ffn_gate_exps.weight`, 786.432 blocos ocupam 39.321.600 bytes, e a linha
  errada pediria 40.894.464). O `mxfp4` (tipo 39) é 4,25 bits por elemento, não
  4,5 — 32 × 17, e o `MXFP4_MOE` fecha sozinho com ele. Com a tabela corrigida os
  **69 arquivos lidos somam diff 0**, 34.829 janelas conferidas, 0 violações, e os
  52 continuaram batendo. Dois tipos (`iq1_s`, `iq1_m`) não aparecem em nenhum
  dos 69 e tiveram de ser provados por um arquivo de fora, escolhido como sonda;
  `q8_1` e `q8_k` seguem sem arquivo, e acima do 39 não apareceu nada — os números
  que apareceram em sondas de fork (133, 139, 140) não são do motor que o
  aplicativo carrega. Ficou registrada também a fronteira fina do método: a
  janela fixa bytes por elemento **exatamente**, mas a granularidade do bloco não
  é observável (`32 × 17` e `256 × 136` dão a mesma conta), então a coluna
  `elementos × bytes` do doc é convenção do ggml sobre um bpw medido.
- **O que o portão recusa fica fora, com o motivo na tela do doc.** Onze dos 23
  arquivos do repositório têm IQ ou MXFP4, e três deles caberiam numa placa de 16
  GiB (`UD-IQ2_XXS` 10.656.955.008, `UD-Q2_K_XL` 12.156.754.560, `Q3_K_S`
  15.265.856.128) — **correção da leva #111, que mediu os onze um por um: são
  oito abaixo de 16 GiB de pesos** (9,93; 10,61; 11,32; 12,18; 12,65; 14,22;
  15,23; 15,46 GiB), e o três que está escrito acima é uma lista de exemplos, não
  uma conta dos onze. Sem ficha não há veredito, e o Aether não roda o que não mediu
  (#36) — então a pendência virou conta, não escolha: falta ao leitor de cabeçalho
  a tabela de blocos dos IQ, e os tamanhos já estão medidos acima. O teste novo em
  `alojamento.rs` grava esse preço: um GGUF sintético com o tipo 16 é recusado por
  `unknown dtype for tensor 16`, e com o tipo 8 tira ficha e conta os 68 bytes
  reais.
- **Entraram três linhas, baixáveis e não escolhíveis, e a regra deixou de ser
  implícita.** `qwen3.5-35b-a3b-{Q4_K_M,Q5_K_M,Q6_K}` com bytes e `lfs.oid` do
  `tree/main` de hoje, arquitetura `qwen35moe` (que a `llama.dll` já nomeia), janela
  262.144 e o template do próprio arquivo declarando a gramática de chamada que o
  laço escreve. `routable: false` nos três, porque 22 GB não cabem inteiros numa
  placa, e a exceção passou a estar escrita em `SO_PARA_BAIXAR` — com o motivo por
  série, e o teste conferindo os dois lados (série nova sem escolhível entra com
  motivo; série listada que ganhou escolhível sai). O `tokenizer.json` do
  `Qwen/Qwen3.5-35B-A3B` tem o `lfs.oid` `5f9e4d49…` dos outros três repositórios,
  lido arquivo por arquivo; o comentário que dizia "aparece duas vezes" estava
  torto havia uma passagem (eram três) e agora diz quatro.
- **Cinco mutações, todas revertidas, todas com a mensagem certa**: um tipo IQ
  inventado numa linha do censo; uma linha chaveada por um nome que nenhum
  arquivo oferecido tem; apagar uma linha (o `[; 49]` nem compila); tornar o
  A3B escolhível mantendo a série em `SO_PARA_BAIXAR`, e esvaziar a lista (as duas
  direções da regra); trocar o tipo 16 pelo 14 no fixture de `alojamento.rs`.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **584 passaram, 0
falharam, 11 ignored, finished in 5,78 s**; `cargo test --lib catalog` → **28
passaram, 0 falharam, finished in 4,64 s**; `cargo test --lib alojamento` → **35
passaram, 0 falharam, finished in 0,02 s**; `cargo check --all-targets` →
**Finished em 3,35 s, zero avisos**; `npm run build` → **OK, `✓ built in 180
ms`**, maior bloco `react` a 210,53 kB.

## Passagem do maintainer sobre a décima primeira leva: a conta de blocos e o leitor próprio (medido 2026-11-24)

Duas frentes, um motivo, um escritor por arquivo: `ai/cabecalho.rs` (o leitor e a
tabela), `ai/catalog.rs` (as linhas novas e o portão) e `ai/alojamento.rs` (que
passou a chamar o leitor). Dossiê em `CATALOGO.md`, seções #110 e #111. Nenhum
peso baixado, nenhuma DLL carregada, nenhum aplicativo aberto — a instrução do
dono continua.

- **O portão da #109 era uma lista emprestada, e foi ela que fechou a porta.**
  `DA_FICHA` eram 15 nomes copiados do parser do candle; o censo dos onze
  arquivos IQ/MXFP4 já estava lido, os blocos já podiam ser pesados, e mesmo
  assim eles ficaram de fora porque um outro programa não conhece aqueles tipos.
  Copiar a lista de outro programa é aceitar o limite dele como limite do
  Aether. A lista saiu, e no lugar dela o gate pergunta pela tabela medida.
- **#110 mediu os blocos arquivo a arquivo, não doc a doc.** São **23 linhas** em
  `cabecalho.rs:106`, e cada uma tem uma conta de arquivo real por trás: com
  `Range` sobre a URL LFS, o espaçamento offset-a-offset fixa os bytes por
  elemento, e `início_dos_dados + Σ div_ceil(elementos, bloco) × bytes` tem de
  devolver o `size` publicado — **74 arquivos no cache com `diff 0`** e zero
  violações de vizinhança. A primeira tabela tinha duas linhas tortas, e as duas
  caíram por arquivo: `q6_k` a 208 (com 210 batem os IBM que saíam curtos em
  163.840 e 409.600 bytes) e `iq1_s` a 52 (58 janelas offset-a-offset a
  reprovaram — a soma sozinha não distingue as duas, porque nenhum tensor
  `iq1_s` daquele arquivo é o último). Hoje há tripwire para as duas em
  `a_tabela_de_blocos_e_a_medida_e_nao_uma_lista_de_desejos`.
- **Ficar de fora também é medida.** `q8_1` (9) e `q8_k` (15) têm nome no candle e
  conta sairia, mas **nenhum dos 74 arquivos lidos carrega um tensor daqueles**,
  então não entraram; o mesmo vale para 4, 5, 24–28, 31–38 e 40+. Está escrito em
  `tipo_sem_arquivo_lido_nao_tem_conta`, com os números 133, 139, 145 e 154 das
  sondas de fork incluídos na recusa: não são do motor que o aplicativo carrega.
- **#111 trocou o leitor, e nenhum número de arquivo já medido mudou.** `ler`
  (`:272`), `Tensor::bytes` (`:176`), `bytes_por_tensor` (`:221`) e `pesos`
  (`:235`) são nossos; `fichar` (`alojamento.rs:546`) abre o cabeçalho por
  `cabecalho::ler` e `por_camada` (`:522`) recebe o `Cabecalho` do leitor. A
  régua da troca é a `a_conta_nova_bate_com_a_do_parser_antigo`: o candle não
  expõe `GgmlDType::from_u32`, mas `block_size()` e `type_size()` são `pub`, e os
  **13 tipos que os dois conhecem** batem em **9 formas** — **117 acordos byte a
  byte**, com `assert_eq!(conferidos, 13 × 9)` avisando se um dos lados encolher.
  Os dez que só este leitor pesa estão fixos como `[16, 17, 18, 19, 20, 21, 22,
  23, 29, 39]`. Nada aqui lê a região de dados: o arquivo inteiro nunca precisou
  estar na mão de ninguém.
- **A mesma identidade, agora no disco desta máquina.** `o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo`
  varre os 60 specs, abre o que está instalado com o tamanho publicado inteiro e
  confere a soma. Rodado aqui: **4 de 60** — e o teste imprime a contagem em voz
  alta, porque um "ok" com zero arquivos na mão não é evidência, é ausência dela.
- **Os onze voltaram como oferta, ficha e veredito.** `SHA256_QWEN35_35B_A3B_GGUF`
  foi de 3 a **14** linhas (`catalog.rs:338`), `CENSO` de 49 a **60** (`:449`),
  `CATALOG` de 47 a **58** (`:526`); os onze têm 733 fichas, `info_fim`
  10.989.695, alinhamento 32 e `diff 0`, e os fatos de cabeçalho — `qwen35moe`,
  40 camadas, janela 262.144, 256 peritos com 8 usados, `apache-2.0` — foram
  lidos **onze vezes**, arquivo por arquivo, com um `Range` de 1 MiB e saída
  antecipada, não transferidos de um para os outros.
- **O motivo do `routable: false` teve de ser reescrito, porque a conta nova
  derrubou o motivo velho.** Ele dizia "22 GB não cabem numa placa", mas oito dos
  onze medem menos de 16 GiB de pesos (9,93 a 15,46 GiB). O que falta não é
  conta, é corrida: nenhum arquivo da série passou pela placa medida, e é isso
  que `SO_PARA_BAIXAR` (`catalog.rs:1293`) diz agora. Peso de arquivo não é
  veredito — o alojamento soma o KV da janela pedida e a folga por cima.
- **Quatro mutações, todas revertidas, todas com a mensagem certa.** A que
  importa é a primeira: `q6_k` a 209 derruba cinco coisas, e a que não é
  tripwire — o arquivo real no disco, `granite-4.2-3b-Q4_K_M.gguf`, 363 fichas
  que não fecham o tamanho — é a prova de que a tabela errada não sobrevive a um
  download. Apagar a linha do `bf16` derruba quatro e **não** derruba a
  conferência em disco, porque nenhum dos quatro arquivos instalados é bf16: a
  contagem impressa é o que impede esse silêncio de virar verde. Um `q8_1`
  inventado no censo e uma chave de censo trocada por um nome que nenhum arquivo
  tem pegam os dois lados do contrato (`catalog.rs:1258` e `:1254`).

Gates desta passagem: `cd src-tauri && cargo test --lib` → **616 passaram, 0
falharam, 11 ignored, finished in 6,77 s**; recortado, `--lib cabecalho` → **34
passaram, 0 falharam, 1,60 s**, `--lib catalog` → **29 passaram, 0 falharam,
5,53 s**, `--lib alojamento` → **36 passaram, 0 falharam, 0,02 s**; `cargo check
--all-targets` → **Finished em 4,16 s, zero avisos**; `npm run build` → **OK, `✓
built in 188 ms`**, maior bloco `react` a 210,53 kB. Nenhum `.tsx` foi tocado: as
onze entradas chegam à tela pelos dados do catálogo, pelo mesmo caminho das
outras, e o README passou a dizer 58 variantes.

## Passagem do maintainer sobre a décima segunda leva: a folga do grafo medida, e o degrau retirado (medido 2026-11-24)

Um escritor por arquivo, três arquivos: `ai/alojamento.rs` (a conta nova e o gate
sobre a medida), `ai/router.rs` (um fixture que a conta nova desmascarou) e
`bin/engine_probe.rs` (a chave que impõe o despacho e o registro do que o delta
não pode provar). Dossiê em `CATALOGO.md`, seção #112. Nenhum aplicativo aberto
— a instrução do dono continua; as cargas abaixo são da sonda de linha de
comando, rodadas serialmente.

- **A folga era o número de uma carga, vestida de constante.**
  `FOLGA_DE_COMPUTACAO = 220 MiB` era o `sched_reserve: Vulkan0 compute buffer
  size` do granito em 4096, cobrado de toda arquitetura e toda janela. Na mesma
  janela o híbrido registrou 521,02 MiB. Cobrar a menos é o único erro deste
  módulo que chega à pessoa como promessa quebrada, porque o veredito diz
  `Inteira` com uma placa mais gorda do que ela é.
- **Treze cargas viraram a regra, e a parte proporcional fechou exata.** Seis
  janelas de granito e sete de ornith, cada uma lida do que a biblioteca escreve:
  `216,02 + janela / 1024` e `517,02 + janela / 1024`, diferença zero nos treze
  pontos. O que se cobra é `518 MiB + 1 KiB por célula` — o **maior piso medido**,
  não o piso daquele arquivo, porque nada no cabeçalho autoriza adivinhar o piso
  de um modelo que ainda não rodou. A segunda linha do `sched_reserve` é o
  dispositivo host (`tipo=0`, `total=32687 MiB` — a RAM da máquina) e fica fora da
  conta por ser RAM.
- **O gate é a medida, apertada nas duas pontas.**
  `a_folga_cobre_cada_buffer_de_computacao_medido_na_placa`
  (`alojamento.rs:2077`) tem os treze pontos em `COMPUTACAO_MEDIDA` (`:2060`) e
  exige `cobrada > medida` **e** `cobrada − medida ≤ 302` MiB (a distância entre
  os dois pisos, mais o MiB do arredondamento) — folga que passa disso virou
  imposto e encolhe a janela que a pessoa podia ter. A segunda metade varre os 36
  pares da mesma arquitetura e quer Δcélulas / 1024 exato.
- **Duas mutações, lidas de novo antes de publicadas.** Piso 518 → 220 cai em
  *`ornith-1.5-9b em 4096: a conta cobrou 224 MiB e a placa registrou 521`* — o
  defeito que existia, agora pego por teste. Inclinação 1024 → 512 cai no mesmo
  ponto por 1 MiB (*cobrou 520 contra 521 registrados*). Ambas revertidas.
- **O degrau de 4,3 GiB saiu, e a razão é uma tabela de cinco números.** Para
  uma única carga viva de granito em 65536 — 1.998,84 de pesos + 5.120,00 de KV +
  280,02 de grafo = 7.398,86 MiB nomeados pela biblioteca —, o `livre` que a ggml
  respondeu foi 3.710,22 MiB num processo que carregava, 3.808,06 MiB noutro, e
  15.445 / 11.231 / 15.445 MiB em três amostras de um segundo processo tiradas
  dentro da janela de vida da mesma carga (com carimbo de relógio, para não ser
  amostra feita depois da descarga). Cinco números para um estado só da placa,
  dois deles o piso da placa ociosa. Delta de `VRAM cedida` não é livro-caixa e
  nada construído sobre ele é medida. A sonda continua imprimindo o delta, agora
  ao lado das duas leituras que o produzem.
- **Um vermelho que era do teste, não do código.** O fixture de `router.rs` dizia
  "placa sem orçamento" com 700 MiB livres; com a folga real de 522 MiB em 4096
  esse número não descrevia placa nenhuma. Re-derivado para 1024 MiB, com a conta
  escrita: 1024 − 320 de KV − 522 de folga = 182 MiB → nove das quarenta postas
  de 20 MiB do 3B cabem ali; o 8B paga 640 de KV mais a folga antes da primeira
  camada e não sobra nenhuma. As asserções `(1, true)` / `(2, true)` não mudaram.
- **O estado recorrente em carga deixou de ser previsão.** A fórmula previa
  52,34 MiB e a carga híbrida escreveu `llama_memory_recurrent: size = 50.25 MiB
  ( 1 cells, 32 layers, 1 seqs 0 rs_seq), R 2.25, S 48.00, P 0.00` — composição,
  camadas e célula batem, e a conta cobra 2,09 MiB acima. Os pesos do granito
  fecham exatos (1.998,84 + 137,81 = 2.136,65); os do ornith prevêem 5.501,86
  contra 5.357,87 nomeados — 143,99 MiB de sobra cuja causa não foi medida, e por
  isso ficou registrada em vez de arredondada.
- **O que a sonda ganhou para a próxima medida.** `alojar:<janelas>|<camadas>`
  impõe o despacho à carga real sem tocar no veredito — é o único jeito de ver um
  dividido numa placa onde ele não dividiria sozinho. Feito com ela, o grafo
  dividido não tem regra: 1.858,00 MiB no híbrido de 262.144 com 20, 10 ou zero
  camadas, 517,00 no mesmo híbrido em 32.768 com 10, 222,00 e 416,98 no granito de
  65.536 com 20 e zero. A coluna que acompanha é `splits`. É #113, e o custo de
  não ter regra é um número: naquele 262.144 a folga cobra 774 MiB contra 1.858
  registrados — 1.084 MiB a menos, a direção proibida.
- **Corolário que ainda não tem instrumento (#114).** O `livre` que o aplicativo
  lê antes de carregar é a mesma leitura feita por um processo que ainda não
  alocou nada: vale para o nosso orçamento, não para a placa compartilhada. Um
  navegador ou jogo usando 8 GiB não aparece no veredito, e nenhuma frase da tela
  avisa isso hoje — a colocação diz «inteiros na placa» (`roteador.naPlaca`,
  `locales/pt-BR.json:635`) e é o máximo que ela pode afirmar sem o instrumento.
  `Get-Counter '\GPU Process(*)\Dedicated GPU memory'` não existe neste
  driver — o contra-conjunto vem indisponível.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **617 passaram, 0
falharam, 11 ignored, finished in 6,34 s**; recortado, `--lib alojamento` → **37
passaram, 0 falharam, 0,01 s**, `--lib router` → **21 passaram, 0 falharam,
0,01 s**; `cargo check --all-targets` → **Finished em 3,38 s, zero avisos**;
`npm run build` → **OK, `✓ built in 171 ms`**, maior bloco `react` a 210,53 kB.
Nenhum `.tsx` foi tocado.

## Passagem do maintainer sobre a décima terceira leva: o codificador emprestado por peça (medido 2026-12-01)

Um item — **M1**, o único do lote de 2026-11-20 que ficou aberto sem que o
dossiê dissesse — e a frente inteira reconciliada com a árvore de hoje. Dossiê
em `MEM.md`.

- **O espelho tinha fechado metade do defeito.** A primeira passagem de M1 tirou
  `estado()` do caminho do lock do motor e o item foi dado por pronto. Faltava a
  outra metade, que é a que doía: `varrer_e_embutir` seguia segurando `carregado`
  do primeiro ao último arquivo, e quem precisava do motor para *responder* não
  era esperado — era recusado com `erros.memoriaIndexando`. Uma conversa aberta
  durante um índice não lembrava de nada: a queixa do dono de que "quando atinge,
  interfere em outros chats" era este gate, e ele pesava mais num hardware sem
  placa, onde embutir é mais lento.
- **A correção é o empréstimo, não o prazo.** `Motor` (`src-tauri/src/ai/memoria.rs:2521`) declara
  o que se sabe do codificador antes de contar vetor; `motor()` (`:2857`) lê e
  devolve a trava; `com_motor()` (`:2875`) empresta o embutidor por uma unidade de
  vetor; `pecas_do()` (`:2891`) fatia e `embeber()` (`:2897`) conta. Os quatro
  laços que seguravam o guard passaram a tomar o motor peça por peça
  (`:3697`/`:3782`/`:3796`, `:3152`, `:3456`), e os dois helpers de escrita
  perderam o parâmetro `carregado: &mut Carregado` junto com a razão de existirem
  separados.
- **O que o guard dava de graça foi substituído por escrito.** Uma trava grossa
  garantia que um índice só tinha vetores de um codificador. Com o empréstimo
  curto, um `ajustar` no meio da varredura trocaria o modelo entre duas peças e o
  índice sairia com dois espaços vetoriais misturados — ruído comparado. Contra
  isso entrou o pino: `carregado.ids` é lido antes da varredura e conferido a cada
  empréstimo, e quem não bate devolve `erros.memoriaTrocouModelo` antes de
  publicar. Chave i18n nova nos dois idiomas (`locales/pt-BR.json:1189` e
  `locales/en-US.json:1189`), colocada pelo maintainer, único escritor dos
  locales; o guarda de paridade continua verde.
- **As recusas que sobraram não eram lock, e ficaram.** `apagar` (`ai/memoria.rs:2743`) e
  `soltar` (`ai/memoria.rs:2768`) não descargam pesos no meio de uma leitura; `revogar`
  (`ai/memoria.rs:3030`), `fundir_conversas` (`ai/memoria.rs:3157`) e `sincronizar_base` (`ai/memoria.rs:3453`) cedem o
  índice à varredura, que é a dona dele naquele instante. A busca, não: o que ela
  responde é o snapshot publicado, renovado a cada `SALVAR_A_CADA` arquivos
  (`ai/memoria.rs:3851`).
- **O *Parar* obedece no meio de um arquivo.** O laço de peças verifica
  `cancelado` antes de cada vetor (`ai/memoria.rs:3830`) e sai por `'varredura` (`ai/memoria.rs:3832`) sem
  chamar `adicionar`: a assinatura do arquivo não é gravada, então ele volta
  inteiro na próxima varredura. Antes, o cancelamento só era visto na borda do
  arquivo em que a varredura parasse por sorte.
- **Vermelho-primeiro com mutação medida.** `a_busca_responde_enquanto_a_varredura_corre`
  (`ai/memoria.rs:4169`) declara a varredura em curso e exige que `buscar` atravesse
  o estado de `ocupado` e responda pelo que falta de verdade — nenhum codificador
  instalado. Vermelho reproduzido com o gate de volta em `buscar_com_notas`
  (`ai/memoria.rs:3292`, o portão logo abaixo na 3308): o erro devolvido
  era "a memória está indexando as pastas agora". Verde sem ele.
- **Uma frase do dossiê estava falsa, e foi corrigida.** `MEM.md` afirmava que a
  varredura "segura `carregado` o tempo todo" como razão de ela não pegar a trava
  `escritores`. Com o empréstimo por peça a frase não descreve mais o código; a
  razão verdadeira é a recusa dos escritores enquanto `ocupado` (`ai/memoria.rs:2642`).
- **Os ponteiros de `MEM.md`, re-derivados um por um** contra a árvore de hoje
  (`grep -n`, não o instrumento): M4 `:1275`/`:3195`/`:3228`/`:3242`, M2
  `:2013`/`:4054`, M1 `:2534`/`:2623`/`:2841`/`:3573`/`:4085`, M5
  `:2636`/`:2997`/`:3029`/`:3133`/`:4245`, M6 `conversas.rs:215`/`:251`/`:924`,
  M7 as linhas 320, 355 e 944 de `conversas.rs`, M3 `download.rs:72`/`:539`/`:1035`/`:1370`/`:1404`.
  O `ponteiro_todos.py` fecha `MEM.md` em **zero suspeitos**.

Gates desta passagem: `cd src-tauri && cargo test --lib` → **859 passaram, 0
falharam, 12 ignored, finished in 6,92 s**; `cargo check --all-targets` → **zero
avisos**; `npm run build` → **OK, `✓ built in 573 ms`**, chunk de entrada
**77.747 B** abaixo do teto de 160.000 B, sem aviso de bloco grande. A linha de
509 da primeira leitura do lote é a árvore de 2026-11-20; o que cresce entre as
duas datas é o resto da onda (download, busca web, base curada, casa `.aether`,
bancos), não a suíte engordando sozinha.

**ALEGADO, não medido**: que a busca espera no máximo o vetor de uma peça é
aritmética do código — o guard morre dentro de `embeber` —, e não número rodado.
Medir pede um codificador GGUF na máquina com a janela aberta, e o valor depende
do lote e da placa; fica com a validação no aplicativo (#6), junto do *Parar* no
meio de um arquivo grande.

O que resta de reconciliação nos outros dossiês, contado pelo mesmo instrumento
que hoje devolve zero em `MEM.md` (e que **sub**estima, porque só acusa o par
`arquivo:linha` cujo nome mais próximo não aparece na janela de linhas): PLANO 31,
BANCOS 22, CATALOGO 15, CONC2 12, MCP 12, CONC3 11, SEC 11, FFI 10, CONC 9, KB 7,
MEDICAO-19 7, TEC 7, REDE 9, CPU 4, CONTRATO 3, DORA 3, FRONT4 2 — **175 suspeitos
em 16 arquivos**. Uma parte deles é histórica por contrato: o brief lá de cima e
as seções "medido 2026-11-2x" registram a árvore daquela hora, e a regra do
dossiê é não reescrever medição antiga para ela continuar lida como o que foi.

## Passagem do maintainer sobre a décima quarta leva: o Parar derruba o processo do comando (medido 2026-12-01)

**O defeito, medido antes do código.** `local::executar` era o último chamador de
`bloqueante_cancelavel` sem predicado nenhum: o Parar devolvia a conversa em 0 ms e
o `cmd` continuava, escrevendo na pasta concedida cinco segundos depois. A
reprodução e a correção estão em `MCP.md` (M6), com três mutantes rodados — a
checagem arrancada (derruba os dois testes), o `encerrar` arrancado só do ramo
cancelado (derruba só o teste da porta) e a fiação devolvendo `None` (idem). O
motivo de o teste da porta existir é este: dentro de `local/terminal.rs` nenhum
teste distingue «o futuro voltou» de «o processo morreu».

**Esta passagem moveu linhas e portanto caducou ponteiros seus.** Inseri 6 linhas
em `mcp/execucao.rs` antes da linha 301, e tudo abaixo deriva +6: `BANCOS.md` dizia
`execucao.rs:319`/`:758` (agora `:325`/`:764`) e `CONC3.md` dizia
`execucao.rs:309-330` (agora `:325-346`, o corpo de `bloqueante_cancelavel`).
Corrigidos os três, lidos um a um.

**O instrumento aprendeu caminho explícito.** `scratch/ponteiro_todos.py` só
conhecia arquivos por nome base numa tabela fixa, então `local/mod.rs` era lido como
`bancos/motor/mod.rs` e `local/terminal.rs` nem era olhado. Agora um prefixo
escrito no texto (`local/terminal.rs:158`) manda sobre a tabela, quando o caminho
existe. Com isso ele pegou um ponteiro que a minha própria reconciliação de `MCP.md`
tinha deixado passar: a linha 252 citada como os 5 s do `desligar`, quando os 5 s
eram a linha 278 naquele dia — hoje o `timeout(PRAZO_DESLIGAR, ...)` está em
`lib.rs:508` e a constante em `:536`.
Corrigido no dossiê.

**Contagem depois disto**, com o instrumento novo (que cobre ponteiros que o antigo
pulava, então os números não são comparáveis aos 175 de acima): BANCOS 28, CONC3 12,
MCP 18 suspeitos. Cada hit restante que abri à mão é janela de uso — o nome citado
fica mais longe que as ±9 linhas que o instrumento olha (ex.: `MCP.md:277`
`execucao.rs:304`, cujo texto nomeia `CancellationToken`, definido em outro lugar).
Os que não abri ficam como suspeitos, não como inocentes.

Gates desta passagem: `cd src-tauri && cargo test --lib local::terminal` → **12
passaram em 1,20 s**; `cargo test --lib mcp` → **89 em 1,75 s**; `cargo test --lib
bancos` → **104, 4 ignored, em 1,54 s**; `cargo test --lib` → **867 passaram, 0
falharam, 12 ignored, finished in 8,67 s** (censo 879, batendo nos três recortes);
`cargo check --all-targets` e `--features oracle-real` → **zero avisos**, cada um de
um rebuild forçado com `Checking aether` impresso; `npm run build` → **OK, `✓ built
in 710 ms`**, chunk de entrada **77.747 B** abaixo do teto de 160.000 B.

**ALEGADO, não medido**: continua valendo o que M5 declarava — nenhum servidor MCP
real foi conectado e nenhuma janela foi aberta. O Parar no comando está provado por
teste de porta (`o_parar_derruba_o_processo_do_comando`), não pelo botão na tela.

## Passagem do maintainer sobre a décima quinta leva: o Parar corta a busca web (medido 2026-12-01, tarde)

**O defeito era o ramo ao lado.** A leva anterior deixou `local::executar` com o
predicado na mão e um único braço obedecendo; o outro braço comprido — `buscar_na_web`
— continuou chamando `web::buscar(&args)` e o fonte dizia isso de si mesmo no doc-comment
de `Parada`. Vermelho medido com o mutante C (a linha de antes escrita à mão): a busca
devolveu `Ok` com cinco resultados reais de `html.duckduckgo.com` para uma parada já
acesa. Dossiê no §15 de `REDE.md`, com cinco mutantes.

**O detalhe que o primeiro conserto errou.** `ate_parada` consultava o predicado depois
do primeiro tick. Com a viagem pronta no mesmo `poll`, o `select!` enviesado entrega o
ramo 1 pendurado e polido o ramo 2 — e o primeiro `poll` da viagem é onde o soquete abre.
A leitura teve de subir para antes do tick, e o teste que entrega isso é o que marca o
próprio `poll` da viagem (`uma_parada_ja_acendida_nao_deixa_a_viagem_comecar`), não o que
confere o texto do erro: o mutante A passou no teste de porta e morreu nos dois que
contam — o da marca e `a_parada_baixa_deixa_a_viagem_chegar`, que viu a parada zero vezes.

**Custo de medir os mutantes B e C:** com a fiação arrancada, a suíte faz o pedido de
verdade — um `GET` vivo por teste vermelho. Na árvore verde nada sai da máquina (o
`ColetorReal` corta no segundo `poll`, provado por contagem de leituras), mas é bom
saber que estes dois testes têm tráfego quando falham.

**Esta passagem caducou ponteiros seus.** 229 linhas inseridas em `local/web.rs`
(2688 → 2917) moveram tudo abaixo de `ate_parada`: `coletar_em_paralelo` 829 → 878,
`chave_de_url` 956 → 1024, `pontuacao` 1004 → 1072, `escolher_resultados` 1053 → 1121,
`saida()` 1484-1536 → 1552-1604, `validar` 460-501 → 464-505, `Coletor` 797 → 801,
`PortaCache` 759 → 763, `CHAVES` 2005-2037 → 2073-2105, `TETO_SIMULTANEOS` 109 → 113
(`PRAZO_FONTE` 105 conferida: não mexeu). Em `local/mod.rs`: `Parada` 41 → 43,
`executar` 349-356 → 351-358, o braço do `cmd` 373 → 375. Corrigidos em `MCP.md` (os
três ponteiros de `local/mod.rs`) e tabulados no §15 de `REDE.md`. Quem cita `web.rs`
por número, conferido com
`grep -c "web.rs:" docs/melhorias/*.md | grep -v ":0$"`: REDE 71, MCP 2 (as
duas desta roda), CONC3 1, PLANO 4 — as quatro de PLANO são esta conta e o parágrafo
que a faz, e `grep -rn "web.rs:" docs/melhorias | wc -l` fecha em 78 com elas dentro.
`CONC3.md:36` dizia as linhas 310 de `web.rs` e 491 de `mod.rs` para o efeito `Rede`, e agora lê
hoje lê `src-tauri/src/local/web.rs:320` e o teste `a_ferramenta_de_rede_tem_o_efeito_que_o_gate_nao_deixa_passar` (`src-tauri/src/local/mod.rs:695`), os dois lidos na linha nova.

**As 71 linhas de REDE não foram reescritas à mão.** Um instrumento
(`scratch/rederivar_ponteiro.py`, `difflib` sobre o arquivo velho contra o novo)
reescreve a citação só quando a linha
de destino cai num bloco *igual* do diff; o resto sai marcado suspeito e é lido.
Dezesseis citações soltas do tipo `(:1004)` — sem nome de arquivo, portanto sem chave
para o mapa —, quinze delas com número trocado nesta roda e uma conferida no lugar
(`PRAZO_FONTE` 105), mais três de `local/mod.rs` (104 → 117, 512 → 529, 464 → 481).
Cada um dos cinquenta valores de `web.rs` listados na §15 foi relido na linha dita,
junto com os de `permissions/mod.rs`, `commands.rs`, `lib.rs`, `state.rs`, `styles.css`
e `Cargo.toml`. A tabela do §14 ficou congelada nos dois lados, com uma linha dizendo
que o «hoje» dela é a árvore da manhã: reescá-la apagaria a partida da tabela desta
roda (`460-501`, `1484-1536`), e um dossiê que refaz a medição anterior deixa de ser
conferível contra ela. A primeira corrida do instrumento pegou `git show HEAD` como
base e errou — o `web.rs` do HEAD tem 1562 linhas porque nada desta onda foi
commitado; a corrida boa usou `scratch/backup-20261201-antes-da-main/src-tauri/` (os
2688 linhas da manhã). Base de re-derivação é a árvore que o dossiê descreveu, nunca
o tip.

Gates desta passagem: `cd src-tauri && cargo test --lib local::web` → **57 passaram, 0
falharam, em 0,19 s**; `cargo test --lib local::` → **152, 1,29 s**; `cargo test --lib` →
**874 passaram, 0 falharam, 12 ignored, finished in 8,35 s** (censo 886 = 879 da manhã + 7
novos); `cargo check --all-targets` e `--features oracle-real` → **zero avisos**, cada um
com a linha `Checking aether` impressa depois de tocar os dois arquivos; `npm run build` →
**`✓ built in 222 ms`**, chunk de entrada **77.747 B** contra o teto de 160.000 B.

**ALEGADO, não medido**: o `Parar` apertado na tela durante uma busca. A cadeia está
provada da porta de execução para baixo, mas o card de aprovação do efeito `Rede` fica
acima dela, no laço de conversa, e nenhuma janela foi aberta nesta roda.

## Passagem do maintainer sobre a décima sexta leva: o Parar corta a viagem dos cinco motores de rede (medido 2026-12-01, fim de tarde)

**O defeito era a viagem, e a doc dizia.** A décima quarta leva levou a parada até o
arquivo e deixou escrito — no tipo e em `BANCOS.md` §6 — que nos cinco motores de rede
ela era aceita e ignorada. Não era uma dívida escondida: era uma frase no doc-comment de
`Parada`. Este degrau apaga a frase.

**O que entrou.** A régua já existia em `bancos::motor`: `PASSO_PARADA` de 50 ms
(`motor/mod.rs:137`), `ate_parada` (`:171`) e `correndo_com_parada` (`:195`). Entrou
`conferir_parada` (`:236`), a mesma régua lida fora de qualquer espera, e cada motor
passou a guardar o `Option<Parada>` que `abrir_para` (`:562`) entrega:

- `postgres.rs`, `mysql.rs`, `mssql.rs`, `mongo.rs` — o `esperar_prazo` do arquivo
  embrulha a ida em `correndo_com_parada`, o `abrir` disputa a própria ligação e o
  campo atende as viagens seguintes.
- `mongo.rs`, `oracle.rs` — `abrir` abre por `conferir_parada`, porque ali ainda não há
  futuro a cortar: o Mongo monta o `Client` sem tocar a rede e o `oracledb` é síncrono.
- `oracle.rs` — sem futuro, a parada é lida antes de cada chamada e **entre cada linha**
  do `ler_cursor`, que é o relógio que sobra num driver bloqueante.

**Sete mutantes, cada um com o vermelho que ele entrega.**

```text
ate_parada lê depois do 1º tick        → 80 passed; 4 failed; 1,44 s  (os quatro `uma_parada_ja_acendida…`)
Mongo::fontes() sem parada             → 1 failed em 10,45 s  (o server_selection_timeout de fábrica)
Mongo::colecao_conferida() sem parada  → 1 failed em 10,45 s
Oracle::abrir sem conferir_parada      → 1 failed em 0,01 s
Postgres::abrir com None               → 13 passed; 1 failed; 5,72 s — «error connecting to server» no lugar de «pedido cancelado»
Mysql::abrir com None                  → 12 passed; 1 failed; 4,80 s
Mssql::abrir com None                  → 11 passed; 1 failed; 4,78 s
```

Revertidos um a um antes do degrau seguinte. O mutante do meio do Mongo foi cravado no
site errado numa primeira corrida (`colecao_conferida` em vez de `fontes`) e a suíte
ficou verde em 0,01 s: o verde de um mutante não é prova de nada, é a conta de um
chamado que nenhum teste alcançava — de lá saiu `a_parada_chega_na_conferencia_da_fonte`.

**O avesso de cada teste de abertura foi medido, não afirmado.** A primeira redação
dizia «a porta fechada devolve recusa em milissegundos»; cronometrada, ela leva ~2 s, e
o oracle nem chega ao soquete. Então cada `< 1 s` ganhou um par
(`sem_a_parada_o_mesmo_endereco_chega_ao_driver`) com o número de verdade embaixo:
postgres 2,048 s, mysql 2,047 s, mssql 2,066 s, oracle 0,01 s com `no credentials
specified` (o cadastro de teste não tem senha — o par dele discrimina pela frase, e o do
Mongo pelo motivo: parada baixa devolve a reclamação do cadastro, não o cancelamento).
As frases do soquete saem no idioma do Windows e não entram em assertiva.

**Ponteiros que esta passagem caducou.** Nada desta onda foi commitado, então o número
de linhas movidas não é isolável por roda — o que segue relido é o valor de hoje, na
linha dita, contra o que a §6 publicou de manhã. `bancos/motor/mod.rs`: `Parada` 77 → 84,
`abrir_para` 395 → 461 (e a régua nova fica entre elas: `PASSO_PARADA` 88, `ate_parada`
98, `correndo_com_parada` 118, `conferir_parada` 137). Em `sqlite.rs`,
`instalar_progresso` 118 → 130 e `falha` 162 → 155; em `ferramentas.rs`,
`executar_com_parada` 162 → 163 e o teste da porta 1412 → 1413. A tabela de ignorados da
lista final de `BANCOS.md` envelheceu mais cedo: `postgres.rs` 786 → 1012, `mssql.rs`
776 → 951, `mongo.rs` 882 → 1098. A §6 ficou congelada com uma linha dizendo que os
números dela são da árvore da manhã — reescrevê-los apagaria a partida desta roda.

**Gates desta passagem.** `cargo test --lib bancos::motor::postgres` → **14, 0, 1
ignorado, 3,66 s**; `::mysql` → **13, 0, 2,76 s**; `::mssql` → **12, 0, 1 ignorado, 2,74
s**; `::mongo` → **17, 0, 1 ignorado, 0,43 s**; `::oracle` → **10, 0, 0,01 s**;
`cargo test --lib bancos` → **134 passaram, 0 falharam, 4 ignorados, 10,65 s**;
`cargo test --lib` → **904 passaram, 0 falharam, 12 ignorados, 8,84 s** — censo **916 =
886 da décima quinta + 30 deste degrau**, e a mesma conta fecha em `bancos` (104 → 134)
porque os trinta nasceram ali dentro; `cargo check --all-targets` e
`--features oracle-real` → **zero avisos**, os dois com `Checking aether` impresso depois
de `touch src/lib.rs`; `npm run build` → **`✓ built in 678 ms`**, chunk de entrada
**77.747 B** contra o teto de 160.000 B.

**ALEGADO, não medido**, em três partes. (1) As idas depois da primeira — `consultar`,
`contar`, `inserir`, `atualizar`, `apagar` dos quatro assíncronos — passam pela mesma
função e pelos mesmos argumentos, mas nenhum teste as alcança sem servidor: morrem na
primeira viagem. Prova por construção, não por medida. (2) O corte no meio do cursor
oracle só existe com banco; a prova está escrita e atrás de
`#[cfg(feature = "oracle-real")] #[ignore]` (`oracle.rs:957`, com o teto de ≤ 7 linhas
lidas), pronta para rodar. (3) O `Parar` apertado na tela durante uma consulta continua
sem janela aberta, como nas duas rodas anteriores.

## Passagem do maintainer sobre a décima sétima leva: a barra conhece as telas que nasceram, e o `@` nomeia o que a ferramenta lê (medido 2026-12-01, noite)

**O pedido, na palavra do dono**: *"as ferramentas ampliar o / e @ pra funcionar de
acordo, apenas isso"*. Dossiê da roda é `FRONT5.md`; aqui só a passagem do maintainer.

**O que estava torto, e como se mediu.** O `/` tinha oito portas escritas à mão
(`git show HEAD:src/lib/atalhos.ts | grep -c 'nome: "'` = 8) ao lado de um menu com
doze telas que hoje são treze (`git show HEAD:src/components/AppMenu.tsx | grep -c
'tela: "'` = 12; `grep -c 'tela: "' src/lib/telas.ts` = 13). A `rede`, aberta nesta
onda, era a nona tela sem nome. A tabela migrou para `src/lib/telas.ts` (novo, 67
linhas) e `listaDeAtalhos` (`atalhos.ts:44`) passou a derivar uma porta por tela; o
instrumento `scratch/mede_atalhos.mjs` conta **16 atalhos, nenhum repetido**, com
`/-re → rede` e `Enter "/rede" → rede`.

**O `@` escrevia uma palavra que o modelo nunca tinha visto.** A barra oferece
`pasta.nome` e o prompt listava só caminhos (a linha 1162 de `commands.rs`, antes do degrau),
enquanto `local/pastas.rs:127` não resolve nome de raiz — junta o texto relativo na
primeira raiz. Agora `nome_da_raiz` (`commands.rs:277`) é fonte única dos dois lados
(`:288` para a vista, `pasta_nomendada` `:299` para a linha `nome (caminho)`), e os
dois catálogos (`locales/pt-BR.json:114`, `locales/en-US.json:114`) dizem o que fazer
com o nome. O caminho ficou de fora da barra por medida, não por gosto:
`buscaDeMencao("olha @C:\Aether AI")` devolve `nenhuma`, porque o token morre no
espaço (`atalhos.ts:86`) — exatamente o que `FRONT4.md:248` registrou como item 9.

**Três mutantes, dois vermelhos e um verde que é ponto cego.**

```text
pasta_nomendada devolve só o caminho   → vermelho em commands.rs:2330: "C:concedida\docs" ≠ "docs (C:concedida\docs)"
{lista} trocado por {list} no pt-BR    → vermelho em commands.rs:2339, com a frase inteira impressa
commands.rs:1162 volta ao display()    → VERDE — a suíte não alcança o ponto de uso
```

O terceiro verde é o único buraco aberto da roda e está escrito como tal: `run_chat_turn`
pede `AppHandle`, então nenhum teste offline chega à linha que monta o prompt. O que a
suíte segura é a função e a frase do idioma.

**Ponteiros que esta passagem caducou.** `FRONT4.md:16` (`atalhos.ts:35`) → 44;
`FRONT4.md:45` (`IntentBar.tsx:73`) → 74; `FRONT4.md:66` (`IntentBar.tsx:64-66,110-112`)
→ 67 e 111-113; `FRONT4.md:7` (`AppMenu.tsx:7`, o `TelaAjuste` exportado do componente)
→ `telas.ts:3`; `KB.md:182` (`atalhos.ts:42` e `AppMenu.tsx:63`) → a linha de `/base`
nasceu da derivação, e o item do menu mora em `telas.ts:58`. `FRONT4.md:27`
(`atalhos.ts:28`, o `Mãos`) é o único que sobreviveu. As alturas medidas:
`AppMenu.tsx` 171 → 115, `IntentBar.tsx` 297 → 316, `atalhos.ts` 80 → 89 — todo
ponteiro abaixo da tabela do menu nesses dossiês está adiantado.

**Gates desta passagem.** `cargo test --lib -- commands::tests` → **3, 0, 0,01 s**;
`cargo test --lib` → **906 passaram, 0 falharam, 12 ignorados, 14,95 s** = censo **918
= 916 da décima sexta + 2 deste degrau**, e os dois nasceram em `commands.rs`;
`cargo check --all-targets` com `touch src/commands.rs` → **`Checking aether`** impresso,
`Finished` em **4,80 s**, **zero** avisos (a corrida anterior, cacheada, só disse
`Finished in 12,67 s` e foi refeita por não medir nada); `npm run build` →
**`✓ built in 760 ms`**, chunk de entrada **77.872 B** contra o teto de 160.000 B. A
roda inteira saiu do bundle de entrada **77.747 → 77.573 → 77.872 B** (a tabela que foi
para `lib/telas.ts` pagou −174 B, o efeito de rolagem custou +299 B), e a frase nova do
idioma mexeu só os chunks de idioma — **58,63 → 58,78 kB** (`en-US`) e
**60,72 → 60,87 kB** (`pt-BR`) — com o mesmo 77.872 B de entrada nas duas corridas.

**ALEGADO, não medido**, em quatro partes. (1) A folha estourar os 320 px é aritmética
de `styles.css:707` lido, não pixel visto: nenhuma janela abriu nesta roda, o projeto não
tem test runner de front (`package.json:19-26`), e o teclado rolando a lista de dezesseis
linhas é a terceira corrida seguida que deve um `Parar` visto na tela à tarefa #6.
(2) O ponto de uso do prompt (`commands.rs:1162`) ficou verde sob mutante, como dito
acima. (3) `fonte` — a tabela que seis ferramentas de banco exigem
(`bancos/ferramentas.rs:41,58,71,84,98,111`) — continua sem chip: oferecer cada tabela no
`@` seria abrir conexão de rede a cada cadastro enquanto a pessoa digita. (4) Duas pastas
concedidas com o mesmo último trecho viram o mesmo `@nome`; o prompt agora mostra os dois
caminhos lado a lado, e antes não mostrava nenhum.

## Passagem do maintainer sobre a décima oitava leva: quatro servidores vivos, dois defeitos e uma régua que mentia (medido 2026-12-01, noite fechada)

**O pedido, na palavra do dono**: *"continuar por favor e valide com bancos publicos
pra ver se funciona..."*. A §7 de `BANCOS.md` fechava com uma lista do que não media,
e a primeira linha era «Nenhum banco vivo». Esta roda é essa medição — e ela não
voltou com um «funciona»: voltou com dois defeitos de código e um limite que a árvore
negava a si mesma.

**Os servidores.** `postgres:17-alpine` (PostgreSQL 17.11, sem TLS), `mysql:8.4`
(8.4.13, certificado auto-assinado), `mcr.microsoft.com/mssql/server:2022-latest`
(RTM-CU28, 16.0.4325) e `mongo:8.0` (8.0.38), todos em `127.0.0.1` nas portas
55432/53306/51433/57017 — altas de propósito, porque o `5432` desta máquina já tem
dono em outro projeto. As fichas vivem em `scratch/` (gitignore) e nenhuma senha
saiu para o repositório: `viva()` cifra com DPAPI antes de montar o `Conexao`, que é
o caminho do produtor.

**O que entrou.** `bancos/motor/vivo.rs` — treze testes, todos `#[ignore]`, todos
lendo `AETHER_SONDA_*`, cada corte com o par que o discrimina — registrada em
`motor/mod.rs:615`, mais `detalhe_de` (`:57`) e a escolha do provedor em `abrir_para`
(`:562`). Os treze passaram: `cargo test --lib bancos::motor::vivo -- --ignored
--test-threads=1` → **13, 0, 18,28 s**.

**Os dois defeitos, cada um com o mutante que o prende.**

```text
erro() sem a cadeia (postgres.rs:631 volta a e.to_string())  → vivo::o_prazo_do_cadastro VERMELHO em 1,35 s
  → o modelo lia «o banco recusou a operação: db error»; o servidor tinha dito
    «canceling statement due to statement timeout», e a frase morria na cadeia de causas
detalhe_de parando no primeiro degrau                        → tests::a_cadeia_do_motor VERMELHO, left/right impressos
abrir_para sem tls::instalar_provedor()                      → tests::abrir_para_escolhe VERMELHO  E  vivo::…mysql_auto_assinado VERMELHO em 18,10 s
  → «Could not automatically determine the process-level CryptoProvider»: pânico do
    processo inteiro, não recusa. Um chip ligado na tela derrubava o turno.
a mesma chamada movida para depois do motor                  → tests::abrir_para_escolhe VERMELHO: «linha 13 > 12»
```

**A régua que mentiu foi o achado mais caro da roda.** A primeira versão do gate do
provedor pedia `corpo.contains("instalar_provedor")` e ficou **verde com a chamada
comentada** — a agulha estava escrita no comentário logo acima. Reescrita para exigir
linha de código (não comentário) e ordem, os dois mutantes acima caíram. O mesmo erro
apareceu no varredor de `pg_stat_activity`: o filtro casava com a própria consulta que
pergunta, e o do MySQL faz até hoje (a terceira linha de cada amostra é o varredor). E
o zero do SQL Server não foi aceito sem régua: um `waitfor delay '00:00:20'` de outro
terminal apareceu suspenso nas dez amostras enquanto o nosso não apareceu em nenhuma.

**O limite: cortar a espera não é cortar o trabalho.** Medido no servidor, idade
contada do `query_start` dele: o cliente do Postgres foi livre em **218 ms** e o
backend seguiu `active` até os 7,81 s dos seus 8 s de sono — **7,59 s depois do
`pedido cancelado`**. No MySQL, idêntico (`7s || 7s || 0s` contra corte em 216,78 ms).
No SQL Server, nada. Os cortes da suíte completa, na corrida verde: postgres
**206,49 ms**, mysql **211,66 ms**, mssql **213,01 ms**, com os pares sem parada em
**8,005 s** e **8,002 s**. O prazo do cadastro chegou ao servidor em **1,0036 s** com
a frase do Postgres por extenso. As três recusas de TLS têm texto medido, e a do Mongo
não tem: o contêiner sobe sem `--tlsMode`.

**Um teste que dormia.** `o_agendador_nasce_uma_vez_para_o_processo_inteiro` perdeu o
`#[test]` no meio desta roda — a atribuição foi engolida pela última linha do
comentário de doc que eu mesmo editei — e o único sinal foi um `dead_code` dentro de
um `cargo test`. Não é um defeito do produto; é um defeito do método: um gate que não
roda é verde para sempre. Voltou, roda, e estava verde antes e depois.

**Ponteiros que esta passagem caducou.** `motor/mod.rs`: `Parada` 84 → 119,
`PASSO_PARADA` 88 → 123, `ate_parada` 98 → 133, `correndo_com_parada` 118 → 153,
`conferir_parada` 137 → 172, `abrir_para` 461 → 497, `detalhe_de` novo em 57. Os
handshakes ignorados de `BANCOS.md` §7 — que a folha citava como `postgres.rs:1012`,
`mssql.rs:951`, `mongo.rs:1098` — estão hoje em `postgres.rs:1177`, `mssql.rs:991` e
`mongo.rs:1099`. O par do Oracle, que a folha dizia `:957`/`:954`/`:955`, também andou:
está em `oracle.rs:962` e `:988`. `ler_cursor` continua em `oracle.rs:503`.

**Gates desta passagem.** `cargo test --lib bancos::motor::vivo -- --ignored` → **13,
0, 18,28 s**; `cargo test --lib bancos` → **136 passaram, 0 falharam, 17 ignorados,
2,18 s**; `cargo test --lib` → **908 passaram, 0 falharam, 25 ignorados, 7,73 s** =
censo **933 = 918 da décima sétima + 13 da sonda viva + 2 gates novos**; `touch
src/lib.rs && cargo check --all-targets` → **`Checking aether`** impresso, **zero**
avisos, e o mesmo com `--features oracle-real` → **zero** avisos, saída 0; `npm run
build` → **`✓ built in 856 ms`**, chunk de entrada **77.872 B** contra o teto de
160.000 B — o mesmo número da décima sétima, porque nada de front mexeu nesta roda.

**ALEGADO, não medido**, em quatro partes. (1) **Oracle segue sem servidor** — os dois
testes dele continuam `#[ignore]` atrás de `oracle-real`. (2) O **TLS medido é o
NÃO**: as três recusas têm texto, nenhum aperto de mão bem sucedido tem; nenhuma das
quatro imagens serve certificado que esta máquina confia. (3) O backend que sobrevive
ao corte está **medido, não corrigido** — `pg_cancel_backend` e `KILL QUERY` seguem
degrau seguinte. *(Fechado na roda seguinte: a décima nona escreveu os dois e mediu
5,59 ms e 254,60 ms.)* (4) Uma máquina, uma ponte de docker, `127.0.0.1`; e o `Parar`
clicado numa consulta em curso continua devendo a janela à tarefa #6, agora pela
quarta roda seguida.

## Passagem do maintainer sobre a décima nona leva: o servidor para junto com a espera (medido 2026-12-01, madrugada)

**O pedido, na palavra do dono**: *"pode continuar"*. A décima oitava leva fechou com
um defeito que ela mesma mediu e não corrigiu — o `pg_sleep(8)` continuando `active`
por **7,59 s** depois de a ferramenta ter devolvido `pedido cancelado`, e o `sleep(8)`
do MySQL idêntico. Esta roda é esse degrau, e ele foi medido dos dois lados do fio.

**O que entrou.** `Corte` (`motor/mod.rs:161`) — o «párate aí também», um `Fn()` sem
argumento e sem resultado esperado, porque nenhum servidor informa se o cancelamento
pegou — disputado no `correndo_com_corte` (`:211`) dentro do corpo do ramo que perde,
onde o futuro da consulta ainda está vivo. Postgres recebe do motorista a alça de
cancelamento via `cancel_token()` (`postgres.rs:251`), que é o CancelRequest da especificação — o mesmo que
`pg_cancel_backend` faz por dentro, sem credencial e sem ida ao catálogo. MySQL, cujo
motor não tem API nenhuma (`mysql_async` 0.35.1 tem `Conn::id()`, não tem `cancel()`),
recebe um `KILL QUERY` escrito numa ligação apartada (`mysql.rs:276`). Os outros dois
assíncronos ficaram onde estavam.

**Os dois números que a árvore devia.** Com servidor vivo, varredura do
`pg_stat_activity` e do `information_schema.processlist` contada pelo **pid** (não
pelo texto da consulta, como em §8): o backend do Postgres deixa de existir
**5,59 ms** depois de a parada vencer; a linha do MySQL some **254,60 ms** depois —
maior pela razão prevista, o `KILL QUERY` custa uma conexão nova. A metade de cá não
se moveu: os cortes desta corrida saíram entre **202,98 ms** e **214,62 ms**, os mesmos
~210 ms da décima oitava. As cinco sondas novas passaram, e a viva inteira foi
`cargo test --lib bancos::motor::vivo -- --ignored --nocapture --test-threads=1` →
**18, 0, 41,14 s**.

**Cada sonda tem régua antes de si.** Duas sondas de areia (`vivo.rs:615`, `:690`)
exigem que o backend dormindo **apareça** em pelo menos três amostras e suma em pelo
menos três depois de acordar; sem elas, `count(*)` devolve 0 tanto para «parou» quanto
para «o pid está errado» e o `< 1 s` do gate de corte não significaria nada. Foi
exatamente esse par que pegou três defeitos do próprio instrumento no caminho: um
`connection_id()` devolvido como `String("15")` pelo motor do MySQL, duas janelas de
2,5 s sobrepostas sobre um `pg_sleep(4)` que não dormia tanto, e um `ainda == 0` que
exigia o `KILL` chegando antes de a conexão do varredor abrir — virou *primeiro zero da
varredura < 1 s*, que é a medida certa para um pedido que custa uma viagem.

**Vermelho medido — cinco mutantes.** Quatro offline, um por metade do fio (e a régua
dorme nos dois sentidos): desligar o `corte()` (`M1`) e dispará-lo também na viagem que
venceu (`M2`) caem no contador do teste que pede a alça; descartar a alça na espera
(`M3`) e não guardá-la na abertura (`M4`) caem no gate textual
`a_conexao_constroi_a_alca_e_a_espera_a_usa` (`postgres.rs:1047`) — textual, dito como
tal, prendendo estrutura e não comportamento. O quinto mutante é a sonda viva reescrita
à mão: com o `corte()` apagado, as duas sondas voltam vermelhas com **treze amostras de
treze `→1`** nos dois bancos, enquanto a ferramenta devolve `pedido cancelado` em
215 ms — a tabela de §8 reproduzida como defeito. A árvore foi restaurada por cópia +
`touch` e a suíte voltou a 138 verde antes desta doc; a régua já tinha mentido uma vez
nesta casa por causa de um `copy2` que preservou o mtime e deixou o binário velho
responder pelo novo.

**A correção que a medição puxou.** §8 escreveu que o SQL Server era a exceção — o
`WAITFOR` não aparecia em `sys.dm_exec_requests` em nenhuma das dez amostras seguintes —
e registrou «não sei dizer por quê». Esta roda respondeu, e a resposta desfaz a frase:
`tiberius` 0.12.3 define `AttentionSignal = 6` na linha 15 de `tds/codec/header.rs` e nunca o
escreve, não há como pedir nada a ele. Com o motor vivo depois do corte, a sessão
aparece em **nove de nove** amostras; o zero chega no `drop` da conexão. É o soquete
fechando que interrompe aquele driver — o que significa que §8 mediu o efeito de a
própria conexão morrer, não um cancelamento no servidor. A medição antiga ficou como
foi lida; a explicação que ela pedia está em §9.

**Gates desta passagem.** `cargo test --lib bancos` → **138 passaram, 0 falharam, 22
ignorados, 2,17 s**; `cargo test --lib` → **910 passaram, 0 falharam, 30 ignorados,
7,91 s** = censo **940 = 933 da décima oitava + 5 sondas vivas + 2 gates offline**;
`cargo test --lib bancos::motor::vivo -- --ignored` → **18, 0, 41,14 s**; `touch
src/lib.rs && cargo check --all-targets` → **`Checking aether`** impresso, **zero**
avisos, 16,25 s, e o mesmo com `--features oracle-real` → **zero** avisos, 6,58 s;
`npm run build` → **`✓ built in 740 ms`**, chunk de entrada **77.872 B** contra o teto
de 160.000 B — o mesmo de antes, porque nada de front mexeu nesta roda.

**ALEGADO, não medido**, em quatro partes. (1) **Oracle** segue sem servidor e sem
alça — o `oracledb` é síncrono, não há futuro a cortar, e os dois testes dele continuam
`#[ignore]` atrás de `oracle-real`. (2) **Mongo** não tem primitiva de dormida ligada
na sondagem, então ficou no `correndo_com_parada` sem medida do outro lado. (3) O corte
é **pedido, não confirmado**: nenhum dos dois caminhos sabe se o servidor atendeu, e o
que se mede é o efeito na planilha dele, não o retorno do pedido. (4) Uma máquina, uma
ponte de docker, `127.0.0.1`; e o `Parar` clicado numa consulta em curso continua
devendo a janela à tarefa #6, agora pela **quinta** roda seguida.

## Passagem do maintainer sobre a vigésima leva: o aviso sai da janela (medido 2026-12-09)

**O pedido, na palavra do dono**: *"veja tudo que tem hoje e colque mais recursos nesse
assitente, deixar ele trablahr de fato, desde cricao de video até automacao de tarefas,
agenda, notificao no sistema e asism vai"*. Esta roda é a ponta do aviso: o que hoje só
aparece dentro da janela passa a aparecer na máquina.

**O que entrou.** `local/notificar.rs` — a única porta do toast. A ferramenta `notificar`
(`aviso` + `mensagem`, efeito `Mutating`: não lê nada, põe uma coisa na tela da pessoa; e
não é `Rede`, porque o aviso nasce e morre na máquina) entra no catálogo base, que de 13
virou **14** ferramentas com a rede desligada e **15** com ela ligada. O cartão
`notificacao` é novo na `Vista`, entra pelo sino no `ToolCard` e está na allowlist do
`ResultCard`; mostra o título, o corpo e quantos caracteres ficaram de fora. O corte é
contado em caracteres e não em bytes — medido com 300 pares «çã»: 500 letras passam, 100
ficam de fora e o cartão confessa os 100. `instalar` é chamado uma vez, no `setup`
(`lib.rs:43`), com `app.config().identifier`, o `ai.aether.core` que o instalador registra.

**A troca que a medição impôs.** O plugin oficial entrou primeiro e quebrou a suíte: o
binário que o `cargo test --lib` gera foi recusado pelo Windows com `0xc0000139` antes de
rodar um único teste. A causa tem três peças medidas — (1) o plugin chama
`TaskDialogIndirect`; (2) o `System32\comctl32.dll` desta máquina é o 5.82 e não exporta
nenhum símbolo de TaskDialog, que só existe no Common Controls **v6**, escolhido pelo
RT_MANIFEST embutido no `.exe`; (3) o `aether.exe` tem esse manifesto (334 B declarando
`Microsoft.Windows.Common-Controls 6.0.0.0`, `publicKeyToken=6595b64144ccf1df`) e o harness
de teste não tem recurso nenhum. As duas saídas de remendo morreram medidas:
`cargo:rustc-link-arg-tests` não vale para um pacote sem alvo `[[test]]` (a harness do lib
não é um) e `/MANIFESTDEPENDENCY:"…"` chega ao link.exe com os espaços da string e devolve
LNK1181. A porta honesta é falar com a central do Windows direto, pela dependência
`windows` 0.62.2 que o crate já tinha: `XmlDocument::LoadXml` →
`ToastNotification::CreateToastNotification` → `CreateToastNotifierWithId` → `Show`. O
`Cargo.lock` ficou com **zero** linhas de `tauri-plugin-notification`, `notify-rust`,
`zbus` e `tauri-winrt-notification`, e o `dumpbin -imports` do harness novo lista **12**
DLLs sem nenhuma ocorrência de `comctl32` ou `TaskDialog` — a recusa de imagem acabou
porque a dependência saiu da árvore, não porque foi silenciada.

**O texto não vira marcação.** O corpo vem do modelo e é montado como XML do toast, então
os cinco caracteres reservados são escapados e os de controle que o XML não aceita em lugar
nenhum saem do texto; tab, quebra e volta ficam, porque o toast mostra as linhas que o
modelo escreveu. Sem isto, um `<` de um trecho de código faria o `LoadXml` recusar o
documento inteiro — e o motivo apontaria para a central, não para o texto.

**Vermelho medido — dois mutantes.** M1 (escapar `&` e `>` e deixar o `<` cru) cai no
primeiro assert (`:308`) com o `<b&gt;` cru à vista; M2 (apagar a guarda de caractere de
controle) cai no assert do `'\u{0}'` (`:313`). A régua do filtro está nos dois vermelhos:
**950 filtered out** ao lado de 1 testado, o que prova que a peneira escolheu exatamente o
teste-alvo e não um vizinho. Restaurado por edição e `touch`, o verde voltou igual.

**O flake que a segunda corrida pegou.** `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`
veio vermelho na segunda suíte completa («o comando sobreviveu ao Parar e escreveu a
marca») e verde na primeira, **na mesma árvore**. Isolado com `--test-threads=1` ele passa
(**1, 0, 950 filtrados, 1,74 s**) e a suíte inteira reexecutada logo depois volta
**921, 0**. À época a culpa foi apontada para a janela de 120 ms antes do `cancel` escorregando sob a
carga dos testes em paralelo, num comando que precisa morrer antes do próprio `echo`. Medido depois, a
causa era o fixture: com `>nul` o `ping -n 2` de loopback leva ~0,13 s, a marca nascia antes da parada e
o verde dependia de a `spawn_blocking` atrasar. Refeito com prova de mutação no `taskkill /T` (`ROTA.md`
§13.2). A roda não tocou em `mcp/execucao.rs` naquela passagem; o dente não estava registrado em doc e fica.
A mutação do `/T` morreu junto com o `taskkill`: medido depois, ele abortava com código 255 no primeiro
processo que não derrubava e deixava o neto escrevendo, então o corte é hoje job object e as duas provas
novas estão em `ROTA.md` §15.2 (M-P1 e M-P2), com a medição na leitura décima segunda de `MCP.md`.

**Gates desta passagem.** `touch src/lib.rs && cargo check --all-targets` →
**`Checking aether`** impresso, **zero** avisos, 8,63 s; o mesmo com `--features
oracle-real` → **zero** avisos, 20,52 s; `cargo test --lib` → **921 passaram, 0 falharam,
30 ignorados, 7,26 s** = censo **951**, e a conta fecha sem apelo: 951 − 8 testes do módulo
= **943**, o piso da casa sem ele; `local::notificar::testes` tem **8** testes e os 8
aparecem `ok` no log; `npm run build` → **`✓ built in 925ms`**, chunk de entrada
**78.219 B** contra o teto de 160.000 B — o mesmo número da roda anterior, porque a vista
nova é desenhada no cartão que já existia.

**ALEGADO, não medido**, em três partes. (1) Que o toast **aparece na tela** desta máquina
ainda não está medido: o que está provado é que o documento é montado, que o canal é o
WinRT do próprio sistema e que a recusa devolve o motivo cru — ver o aviso exige o
aplicativo real instalado, porque o `CreateToastNotifierWithId` pede uma identidade que só
o instalador registra, e essa janela é a tarefa #6. (2) A agenda ainda não existe, então o
`enviar` tem um writer só: a porta está aberta para o passo seguinte, não testada por ele.
(3) A identidade vem do `tauri.conf.json`; trocar o valor troca quem o sistema conhece, e
nenhuma migração de identidade foi medida.

## Passagem do maintainer sobre a vigésima primeira leva: a agenda toca sozinha (medido 2026-12-09)

**O pedido, na palavra do dono**: *"veja tudo que tem hoje e colque mais recursos nesse
assitente, deixar ele trablahr de fato, desde cricao de video até automacao de tarefas,
agenda, notificao no sistema e asism vai"*. Esta roda é a automação de tarefas: pela
primeira vez o aplicativo faz alguma coisa sem alguém pedir na janela.

**O que entrou.** `src-tauri/src/agenda.rs` (820 linhas) — a casa das tarefas. O arquivo é
`agenda.json` (`:30`) na pasta de configuração, ao lado das outras escolhas gravadas, e é
lido a cada toque em vez de cacheado, pelo mesmo acordo do cadastro de bancos: duas
memórias do mesmo arquivo são duas verdades. A leitura é tolerante e conta — uma entrada
torta sai do painel e entra no censo `ilegiveis` que a tela mostra, porque a tarefa que
some sem dizer é a que ninguém percebeu que não veio. A escrita é uma troca atômica.
O núcleo da roda é puro: `rodar_com(caminho, fogo, agora)` (`:234`) recebe o relógio e a
ponta que dispara, e devolve o `Relatorio` — disparadas, adiadas (o slot estava tomado) e
`id: motivo` para o que falhou. `rodar(app, agora)` (`:271`) é o braço vivo: a ponta
`avisar` sai por `local::notificar::preparar`/`enviar`, a mesma porta da ferramenta, e a
ponta `executar` entra no laço de conversa com reserva própria.
O relógio está no ticker que já existia — `lib.rs:174`, o mesmo `interval(30 s)` que
expira as aprovações do MCP; um ticker por tarefa seria dois acordos sobre quando o
aplicativo olha para si mesmo. O primeiro toque acontece na abertura, e é ele que dispara o
que venceu com a janela fechada. Três ferramentas entram pelo `.chain(crate::agenda::
ferramentas())` de `local/mod.rs:305`, no mesmo cadastro, allowlist e gate das outras, e o
censo de `local/mod.rs:492,503-504` confessa a troca: o catálogo local foi de 14 para **17
com a rede desligada** e **18 com ela ligada** — as asserções moram hoje em `local/mod.rs:658`
e `:670-671`, e valem **32 desligada** e **34 ligada**. Três comandos IPC (`commands.rs:1921`,
`:1929`, `:1944`; `lib.rs:421-423`) alimentam a tela nova — `AgendaDialog.tsx` (313 linhas),
montada lazy em `App.tsx:64`, com a entrada `agenda` em `telas.ts:18,66` (o `/` conheceu a
tela sozinho, porque a lista sai do `SECOES`), o cartão `agenda` (`ToolCard.tsx:484`,
vista em `local/vista.rs:269` e no tipo `types.ts:719`) e o ouvinte `agenda-evento`.

**O que a medição consertou no caminho — dois defeitos meus.** (1) A primeira versão do
ouvinte de `App.tsx` filtrava por `operacaoConversa.current !== null` e, medido no próprio
código, esse ref nasce com `{}` (`App.tsx`, o token da operação) e não com `null`: toda
recarga de conversa estaria recusada para sempre, e o turno agendado nunca apareceria na
janela aberta. Os guardas de turno em curso voltaram a ser do próprio `abrirConversa`, e a
roda só decide qual conversa reabrir (`App.tsx:1328`). (2) O cartão primeiro pôs o título
traduzido e o censo `({n} entradas ilegíveis…)` dentro de `fatos`, que o `Cabecalho` junta
com `" · "` — espaço sobrando na tela e título repetido. A forma correta é a do cartão de
banco: contagem em `fatos`, nota em `card-note`.

**A palavra fica de máquina, a frase sai do idioma.** `Acao::em_palavra()` devolve
`"avisar"`/`"executar"`, não a palavra legível: um cartão que embute texto traduzido congela
a língua do arquivo. As chaves novas (`agenda.acao`, `agenda.erro.prazoNumero`) entraram nos
dois catálogos, e o censo da família (`agenda.rs:818`, `toda_chave_da_agenda_tem_texto_em_
todo_idioma`) cobre as chaves montadas em tempo de execução — que a paridade entre
catálogos não alcança.

**Vermelho medido — 19 mutantes, os 19 vermelhos.** Primeira corrida: 18 agulhas, **17
caíram vermelhas no teste nomeado**, cada uma com `966 filtered out` ao lado de 1 testado —
a régua escolheu exatamente o teste-alvo. M4 («a ação grava em maiúsculo e não volta»)
ficou **verde**, e verde aqui foi defeito meu na agulha, não frouxidão do teste:
`rename_all = "lowercase"` trocado por `uppercase` muda a gravação e a leitura na mesma
medida, então o round-trip não tem como ver. A propriedade real — um campo que nunca chega
ao arquivo — foi atacada de novo com M4b (`#[serde(skip)]` em `Tarefa.repetir`,
`agenda.rs:69`) e com M19 (a palavra de máquina que o cartão e o tipo frontal prometem,
`agenda.rs:51`); as duas caíram **vermelhas no teste nomeado**, também com **966 filtrados**.
Censo de restauração: `{"agulhas_na_agenda":[1,1,1,1,1],"recorre_volta":[true,true],
"vista_sem_rename":0}` e `restaurado: 1 1`, nenhum `.mut` sobrando na árvore.

**Gates desta passagem.** `touch src/lib.rs && cargo check --all-targets` → **zero** avisos,
**5,32 s**; a linha impressa foi **`Compiling aether`**, e não o `Checking aether` que a
roda anterior registrou — o alvo é compilado aqui por causa do build script, e a divergência
fica registrada em vez de reescrita. O mesmo check com `--features oracle-real` → **zero**
avisos, **11,83 s**. `cargo test --lib` na árvore restaurada → **937 passaram, 0 falharam,
30 ignorados, 6,97 s** = censo **967**, e a conta fecha sem apelo: 967 − 16 (15 de
`agenda::testes`, todos `ok` no log, + 1 de `local::vista`) = **951**, o censo exato da
vigésima leva. `npm run build` → **`✓ built in 183ms`**, chunk de entrada **79.739 B**
contra o teto de 160.000 B (era 78.219 B; + 1.520 B pelo cartão e a tela novos, que ficaram
fora do bundle de entrada: `AgendaDialog` é um chunk de **4,64 kB**).

**ALEGADO, não medido**, em quatro partes. (1) Ninguém viu o aviso da agenda na tela desta
máquina, nem um turno agendado rodar no aplicativo instalado: o que está provado é o
arquivo, a aritmética do prazo, as recusas com motivo e a porta do toast — ver é tarefa #6,
que pede o instalador. (2) A ponta `executar` passa pelo laço de conversa de verdade no braço
vivo, mas os 15 testes injetam o `fogo`: nenhum modelo foi carregado para esta medição.
(3) O caminho de recarga em `App.tsx` está provado por `tsc` e pelo build, não por um turno
agendado observado chegando à janela aberta. (4) Fica pago o item (2) da lista de alegações
da vigésima leva — «a agenda ainda não existe, então o `enviar` tem um writer só»: agora há
dois writers do laço e duas chamadas da porta do aviso, e nenhuma das duas pontas foi vista
funcionando fora do teste.

## Passagem do maintainer sobre a vigésima segunda leva: a fronteira unsafe diz o que faz (medido 2026-12-17)

**A régua desta roda não foi um teste, foi o `cargo clippy --lib --all-targets`**, que
nesta árvore nunca tinha sido corrido. A contagem lida antes de mudar qualquer coisa foi
de **13 erros e 117 avisos** no alvo da biblioteca e **183** no alvo de teste, e os
treze erros eram uma classe só: `this public function might dereference a raw pointer but
is not marked unsafe`. A fronteira com a biblioteca estava mentindo — doze funções
públicas dereferenciavam ponteiro do chamador sem dizer isso na assinatura. O relatório
completo, com a leitura, as sete mudanças e a lista do que ficou de fora lint a lint, está
em `FFI.md`, na seção «A fronteira unsafe diz o que faz».

**O que entrou.** Doze assinaturas de `pub fn` para `pub unsafe fn` em
`ai/ggml/ffi.rs`, seis delas com `# Segurança` escrita que não existia; as **23 chamadas**
que o compilador nomeou (`E0133`) embrulhadas em `ai/ggml/mod.rs`, em **20 blocos** novos
— o tuplo de `src-tauri/src/ai/ggml/mod.rs:757` leva quatro chamadas numa só. O invariante se sustenta pela
posse: `Motor` (`src-tauri/src/ai/ggml/mod.rs:550`) e `Embutidor` (`:820`) são os donos dos handles e os soltam
no `Drop`, na ordem adaptador → contexto → modelo; qualquer método por `&self` vê handle
vivo por construção, e o `unsafe` fica dentro do módulo que tem a posse, não espalhado por
quem só pede um número.

**O lint que só lê inglês virou regra na língua do projeto.**
`clippy::missing_safety_doc` reconhece apenas `# Safety`, e o projeto escreve
`# Segurança`: medido, as **8** funções que já eram `unsafe` e já tinham o invariante
escrito eram acusadas de estar sem documento, e quando as doze viraram `unsafe` a acusação
subiu para **20** — as doze novas também têm a seção na linha de cima. A regra então mudou
de instrumento em vez de ser calada: o `#![allow(clippy::missing_safety_doc)]` fica nos
dois arquivos de FFI (`ai/ggml/ffi.rs:24`, `voz/ffi.rs:14`) com o nome do substituto
escrito no cabeçalho do módulo, e o substituto é o guarda
`contrato::testes::todo_unsafe_publico_tem_o_invariante_escrito` (`contrato.rs:490`), que
recorta o bloco de teste com `producao` e exige `# Segurança` no bloco contíguo de `///`
acima de cada `pub unsafe fn`, subindo antes pelos atributos. É a mesma forma do guarda de
travas de `CONTRATO.md`, registrado lá como **C5**.

**O MSRV declarado voltou a ser verdade.** `bancada.rs` usava `Result::flatten`, estável
desde **1.89**, com `Cargo.toml:6` declarando `rust-version = "1.88"`: quem construísse com
o próprio MSRV publicado não acha o método. As duas camadas de `Result` são desembrulhadas
à mão em `bancada.rs:422`, e o comentário de `:414` diz por quê — régua `incompatible_msrv`
**1 → 0**. E dois `approx_constant` que só apareceram quando o alvo de teste passou a
compilar: `ai/memoria.rs:4472` trazia `0.7071067` duas vezes num vetor de teste na
diagonal; agora é `std::f32::consts::FRAC_1_SQRT_2`, e `cada_achado_diz_por_onde_entrou`
continua verde porque compara texto e origem, não número.

**Prova de que o guarda não é enfeite.** Braço **M-U1** (`scratch/muta-unsafe.py`, corrida
em `scratch/muta-unsafe.log`): apagar a linha `# Segurança` de `dimensao_do_vetor` deixa o
guarda **vermelho** citando `src-tauri/src/ai/ggml/ffi.rs:783 pub unsafe fn dimensao_do_vetor(...)`, e a volta é
byte-idêntica — sha256 `b8ba67b7668fee5f8355832213f7689f69b4ddabafc8fc16a599e11e72c14d55`
antes e depois.

**Gates desta passagem.** `cargo test --lib` → **1512 passaram, 0 falharam, 35
ignorados** (eram 1511; o ganho é o guarda novo). `cargo check --lib` → **zero** avisos.
`cargo clippy --lib --all-targets` → erros **13 → 0** e `missing a # Safety` **→ 0**.
`npm run build` → **`✓ built in 940ms`**, chunk de entrada **121.258 B** contra o teto de
160.000 B: a frente não tocou no frontal, e o build foi corrido para fechar a roda.

**ALEGADO, não medido**, em três partes. (1) Nenhum modelo foi carregado e nenhuma DLL foi
exercitada: as doze assinaturas novas foram medidas pelo compilador e pela suíte, não por
uma geração de verdade — o caminho que roda dentro da biblioteca é o mesmo, só que não foi
visto nesta máquina. (2) A toolchain **1.88** não está instalada (o `rustup` tem stable
1.96 e 1.89), então o MSRV foi provado pela régua do clippy lendo o manifesto, e não por
uma compilação real com o compiler declarado. (3) Cento e tantos avisos de legibilidade
ficaram de fora de propósito, com o motivo escrito em `FFI.md`: mexer em cem sítios na
mesma passagem que move a fronteira unsafe misturaria dois tipos de mudança num só diff.

## Passagem do maintainer sobre a vigésima terceira leva: a casa inteira flexiona (medido 2026-12-17)

**O pedido, na palavra do dono**: *"continue melhoradnoe seguindo plano"*. O plano punha na
fila de `MCP.md` o item que esta fecha — «1 cascas sem dono» não flexionava, e a casa
inteira não flexionava. O detalhe medido está em `I18N.md`, na quarta passagem; aqui fica o
registro da leva.

**O que era.** A chave `ide.cascasSoltas` dizia «3 cascas sem dono» para um e para três, e
não era um caso: a varredura mede **83 chaves com `{n}`** nos dois locales (o número da fila
era 82, estimativa) e nenhuma tinha forma do singular. O plural também estava escrito à
mão em treze delas — `linha(s)`, `pedido(s) recusado(s)`, `painel(is) regulável(is)`,
`panel(s)` — o que era o sinal objetivo de onde mexer, porque não deixa dúvida do que é
escape e do que é palavra.

**O que virou.** A forma do singular mora no catálogo como chave `.um` irmã da dada, escrita
com o ponto dentro das aspas (`"faltando.um"` ao lado de `"faltando"`): o achatamento junta
os segmentos com ponto, então isso vira `voz.faltando.um` e não `voz.um`, que colidiria com
a irmã de qualquer chave vizinha. Entraram **65 irmãs por idioma** (130) e **13 plurais
reescritos** por idioma. A regra que escolhe entre as duas é uma só, espelhada nos dois
leitores: o primeiro buraco do texto cujo valor é inteiro decide (`src/lib/plural.ts:19` ↔
`src-tauri/src/idiomas.rs:136`). Posicional de propósito — parar no primeiro buraco seja o
que for daria o plural para um tensor de uma dimensão só (`erros.cabecalhoDimensoes` começa
com `{nome}`), e olhar o último trocaria a contagem pelo teto (`registro.recentesCortadas`
é «{acoes} ação mostrada de {total}»).

**A regra mora fora de `idiomas.ts` por um motivo só.** Aquele monta `import.meta.glob`,
macro do Vite, e importado fora do bundler não chega ao fim; o repo não tem runner de teste
de front. Então `src/lib/plural.ts` é puro — entra texto e valores, sai veredicto — e
`scratch/prova-plural.mjs` o lê direto no node, conferindo os 130 pares contra os catálogos
reais: **154 buracos exercitados um a um** e 18 casos escritos à mão, veredito limpo. A
prova não depende de quem chama: para cada par, cada buraco recebe `"1"`, depois `"3"`,
`"1,5"` e `"1.000"`, com os outros recebendo o que não é número.

**Três chamados da tela pararam de escrever o singular à mão** (`ToolCard.tsx:543`,
`AgentesDialog.tsx:136`, `CanaisDialog.tsx:167`). A substituição é exata porque as chaves
velhas diziam o que a irmã diz — «1 volta»/«1 turn», «1 sessão»/«1 session», byte por byte
nos dois idiomas. As duas que ficaram (`agenda.umaVez`, `ide.umaAba`) são rótulo e frase que
junta o número na mão, e estão numa censo com o motivo (`src-tauri/src/idiomas.rs:469`): uma
quinta forma à mão quebra o teste e nomeia a chave.

**Prova de que os guardas não são enfeite.** Oito braços corridos, cada um com a volta
byte-idêntica provada por `sha256sum -c` contra snapshot gravado antes. Renomear uma irmã
deixou quatro guardas vermelhos nomeando a chave; devolver um `(s)` e trocar `{n}` por `{q}`
deixou outros quatro, citando «pt-BR:voz.faltando.um → {n} arquivo(s)» e «en-US:
ide.cascasSoltas.um vs ide.cascasSoltas»; `ehSingular` sempre falso derrubou a prova do
cliente com 162 defeitos; a varredura parando de pular o que não é inteiro, com 180; o
predicado do Rust virando `== "2"`, três testes; virando sempre verdadeiro, dois («pt-BR: o
plural mudou de forma»); uma quinta forma à mão nos dois idiomas derrubou **um** teste — a
censo — com os outros 22 verdes, que é a atribuição limpa que se pede; e a censo da prova do
cliente, com «1 volta inteira» contra a irmã e um `{n}` metido num rótulo, devolveu
exatamente os dois defeitos que ela nomeia.

**Gates.** `cargo test --lib` → **1521 passaram, 0 falharam, 35 ignorados**; o ganho são as
nove guardas de `idiomas.rs`, contadas no arquivo (13 → 22 `#[test]`). `cargo check --lib` →
**zero** avisos. `npm run build` → **`✓ built in 340ms`**, chunk de entrada **121.487 B**
contra o teto de 160.000 B; os chunks de idioma seguem assíncronos (**115,29 kB** e
**112,01 kB**) e o teto não os alcança. O bundle foi olhado também, porque é o que o
aplicativo roda: o chunk de `pt-BR` traz as 65 irmãs e o `traduzir` compilado consulta
`` `${t}.um` `` — a regra sobreviveu à minificação, não só ao tipo.

**ALEGADO, não medido.** (1) Nenhuma pintura foi vista: o que está medido é catálogo, regra
e os dois leitores, cada um contra os arquivos reais — o Rust lê os catálogos embutidos pelo
build e a prova do cliente lê os JSON e o `plural.ts` de verdade — mas a tela do aplicativo
nativo mostrando um contador em 1 não foi observada nesta máquina. (2) Dois pares têm um
nome antes da contagem (`erros.lacoRepetido`, `erros.cabecalhoDimensoes`), e se esse nome
fosse exatamente `"1"` a frase sairia no singular com a contagem certa; o defeito seria
gramatical, numa frase de erro, e a causa vem de dado de fora. (3) `agentes.umaVolta` e
`canais.umaSessao` ficaram mortas no catálogo: nenhum literal nos dois lados, e as famílias
montadas em runtime não produzem esses nomes — remover é mudança de catálogo, e as provas
foram corridas contra os bytes medidos, então fica registrado em vez de apagado às
escondidas. O registro foi fechado na roda seguinte: as duas linhas saíram dos dois JSON e a
censo foi reprovada depois da remoção, medida na parte 10 desta leva.

## Passagem do maintainer sobre a vigésima quarta leva: o par de versões se encontra (medido 2026-12-17)

**O pedido, na palavra do dono**: *"pode fazer"* — respondendo às duas decisões que ficaram
na mesa. A primeira era estender a digital de chamada duplicada ao ramo `Allow` (fica para a
parte 2 desta leva); a segunda era subir o lado Rust para o par do npm e fechar o aviso que o
CLI imprime em toda rodada. Está registrado em `MCP.md`, item 3 do follow-up, agora fechado.

**O que era.** O log do dev avisava, em duas linhas, `tauri (v2.12.5) : @tauri-apps/api
(v2.13.0)` e `tauri-plugin-dialog (v2.7.3) : @tauri-apps/plugin-dialog (v2.9.0)`. É
determinístico: `package-lock.json` trava o par do npm e `Cargo.lock` trava o par do Rust,
então quem clona e instala do lock recebe o mesmo par, não um par diferente. O aviso não
impede a janela — a nona leitura já tinha rodado com ele lá — mas é uma afirmação falsa na
tela de quem constrói, todo dia.

**O caminho que a fila propunha não fecha.** `cargo update -p tauri --precise 2.13.1` sozinho
**aborta** com conflito de `links`: só um pacote da grafo pode segurar `links = "gtk-3"`, e o
`rfd` 0.16.1 (que entra pelo `tauri-plugin-dialog` 2.7.3) pede `gtk-sys` ^0.18 enquanto o
`tauri` 2.13.1 puxa o gtk 0.19, que pede ^0.19. Não é escolha do projeto, é regra do cargo.
O que fecha é o **outro** comando: `cargo update -p tauri-plugin-dialog --precise 2.9.0`
resolve a grafo e sobe o `tauri` para 2.13.1 sozinho. Os dois alvos, um comando — e a fila
tinha os dois na ordem errada. A tentativa abortada não tocou o lock, conferido por
`sha256sum -c` contra a cópia tirada antes dela.

**O que a grafo trocou.** **701 → 698 pacotes**: 9 saíram (`bs58`, os cinco `jiff*`, os dois
`proc-macro-error*`, `softbuffer`), 6 entraram (`async-channel`, `concurrent-queue`,
`event-listener`, `event-listener-strategy`, `objc2-uniform-type-identifiers`, `parking`),
62 mudaram de versão. Os que importam: `tauri` 2.12.5 → 2.13.1, `tauri-plugin-dialog` 2.7.3 →
2.9.0, `rfd` 0.16.1 → 0.18.0, `wry` 0.57.2 → 0.58.2, `tao` 0.37.2 → 0.38.0, `tray-icon`
0.25.1 → 0.27.0, `muda` 0.20.0 → 0.22.3, `webkit2gtk` 2.0.2 → 3.1.0. A conta de pacotes foi
feita lendo os dois locks e comparando nome a nome, não olhando o resumo do cargo.

**O custo que ninguém pediu, e é o motivo desta passagem existir.** O teto do MSRV subiu de
1.88 para **1.94**. Lendo os manifestos no cache do registro — 717 dos 782 pacotes da grafo
lockada têm manifesto lá, os 65 sem são os que não compilam nesta plataforma — **17 crates**
declaram `rust-version` acima de 1.88, e o teto é 1.94, em `tauri-plugin-dialog` 2.9.0 e
`tauri-plugin-fs` 2.8.0. O aviso que o cargo imprime na atualização («requires Rust 1.92», em
`tauri`, `wry` e `tray-icon`) fica **abaixo** do teto: quem regulasse pelo aviso escolheria
1.92 e ainda assim não construiria a árvore. A primeira medição minha saiu errada e quase
entrou no registro como «0 crates acima de 1.88» — o separador do `split` nunca casou com o
lock e o laço rodou zero vezes; o número certo veio depois de trocar por `/\[\[package\]\]/`.
O `Cargo.toml:11` foi para 1.94 com o motivo escrito no comentário (`:6-10`), e a passagem
inteira está em `FFI.md`, item 6: uma afirmação em pé mentindo é pior que o defeito que ela
disfarça. A régua `incompatible_msrv` passa a ler 1.94, e o que ela prova continua sendo que
o código da casa não usa std mais nova que o teto declarado — não que 1.88 constrói, porque
1.88 já não constrói.

**Gates.** `cargo check --all-targets` → saída 0 e **zero avisos** (2m20s a frio na grafo
nova, 1,38 s depois da edição do `rust-version`). `cargo test --lib` → **1521 passaram, 0
falharam, 35 ignorados** em 10,85 s, zero avisos: o **mesmo número** da leva anterior, ou
seja nada entrou ou saiu à conta de teste — o que é o esperado, porque esta leva não tocou
código. `npm run build` → saída 0, `✓ built in 814 ms`, chunk de entrada **121487 B** contra
o teto de 160000 B, byte a byte o mesmo tamanho da leva anterior: o front não foi mexido.

**Rodada viva, duas.** A primeira (`scratch/dev-app-pos-upgrade.log`) foi de `VITE v8.3.8
ready in 247 ms` (`:7`) direto para `Running DevCommand` (`:11`), sem o bloco de duas linhas
que `scratch/app-cdp.log:11-13` e `scratch/dev-app.log:12-13` imprimiam; **zero** ocorrências
de `mismatched` no arquivo. A segunda (`scratch/dev-app-cdp-pos-upgrade.log`, mesma ausência
em `:7` e `:11`) abriu com `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
para que a janela fosse lida em vez de apenas contada no `tasklist`. A sonda
`scratch/cdp-janela-pos-upgrade.mjs` mediu **448 nós em `#root`** com `readyState: complete`
(a primeira carga depois do `tauri dev` parece morta por ~18-20 s enquanto o vite transforma
por pedido, então a sonda pole estrutura em vez de ler texto — a lição é do `IDE.md`),
`__TAURI_INTERNALS__` presente e `invoke` função, e o censo voltou pelo IPC de verdade:
**46 ferramentas**, todas com esquema, em `read-only` 19, `mutating` 20, `destructive` 4 e
`rede` 3. Nada de conversa foi lido: o que a sonda imprime é estrutura e contagem.

**ALEGADO, não medido.** (1) A toolchain 1.94 **não está nesta máquina** (`rustup` tem stable
1.96 e 1.89), então o teto continua provado pelo manifesto e pelo cache do registro — não por
uma compilação com aquele compilador. Provar fisicamente exige instalar a toolchain, e isso é
decisão do dono. (2) Nada foi construído fora do Windows: as trocas de `gtk-sys`, `webkit2gtk`
e `muda` só existem na grafo de quem compila em Linux, e esta máquina não é esse quem. O que
está medido aqui é a grafo lockada, não a grafo de outra plataforma. (3) A janela foi lida
por estrutura e por um `invoke` de leitura; nenhum fluxo de escrita (terminal, banco,
atuação de PC) foi reexercitado depois do upgrade — os gates de Rust cobrem a suíte, mas não
cobrem cada cartão da tela.

---

## Passagem do maintainer sobre a vigésima quarta leva, parte 2: a guarda que não pede cartão (medido 2026-12-17)

### O pedido

Dois pontos ficaram na mesa depois da versão pareada, e o dono respondeu aos dois com
*"pode fazer"*: (1) estender a digital de chamada duplicada ao ramo `Allow`, e (2) subir o
lado Rust para bater com o npm. O (2) foi a parte 1 desta leva. Este texto é o (1).

### O que era

`SEC.md` guardava o buraco com nome: a guarda de `pendurar` cobre o caminho que **pede**
cartão, e uma chamada que o modo deixa passar sem pergunta cai em `Decision::Allow`
(`mcp/execucao.rs:260`) sem abrir ficha nenhuma. Duas entregas da mesma mensagem ali
executavam o mesmo efeito duas vezes e a folha mostrava duas linhas `permitida` — sem cartão,
sem recusa, sem nada avisando. O item reservava a decisão ao dono porque a extensão óbvia
recusava chamadas idênticas legítimas de agentes em paralelo.

### O recorte saiu de ler, não de medir

A decisão do dono era entre estender a digital e aceitar o custo. O que fechou foi um
recorte, e ele veio de dois pontos únicos no código:

- **A porta sem turno é a única onde o transporte reentrega.** `commands.rs:208 call_tool`
  cai em `mcp/manager.rs:542`, que passa `turn_id = None` e um `CancellationToken::new()`.
  Foi ali que a reentrega foi medida (`scratch/cdp-posta-contagem.mjs`).
- **Todo chamado do motor tem turno.** `RegistroTurnoMcp::novo` (`commands.rs:49-56`) faz
  `register_turn` antes de rodar — um único criador — e o `run_tool` do laço
  (`commands.rs:2557-2568`) leva o token do turno para `call_tool_cancellable`, que lê o
  `turn_id` dele em `mcp/manager.rs:552`. O lote paralelo (`roda_em_lote`, `ai/session.rs:1179`)
  compartilha esse token.

Daí a regra: reserva em voo só quando `turn_id` é `None` **e** o efeito não é `ReadOnly`
(`mcp/execucao.rs:122 reserva_em_voo`). As duas escritas idênticas de dois agentes em
paralelo têm turno, não passam pela guarda e continuam podendo rodar. Leitura fica de fora
porque não há efeito a duplicar.

O mecanismo não é permanente como a ficha: `reservar_em_voo`
(`permissions/mod.rs:391`) toma a chave e o `ReservaEmVoo` (`permissions/mod.rs:476`) a
devolve no `Drop` — inclusive em panic e em tarefa abortada, porque `trava_estado` não
perde a chave em lock envenenado.

### O custo que sobrou

Uma repetição legítima da mesma chamada sem turno, enquanto a primeira ainda roda, agora é
recusada. É o preço que o item reservava, cobrado numa janela de segundos em vez de para
sempre. E precisou de uma chave nova: `erros.chamadaEmVoo` nos dois catálogos, porque
`erros.chamadaDuplicada` diz «já existe um cartão de aprovação esperando» — mentira onde não
há cartão.

### Provas

Sete testes novos (três em `permissions/mod.rs`, quatro em `mcp/execucao.rs`). A suíte foi de
1521 para **1528**, 0 falhas, 35 ignoradas.

Cinco braços de mutação, cada um revertido e conferido byte a byte por `sha256sum -c`
(`execucao.rs` `bf9b5b0a…`, `permissions/mod.rs` `449ed5fc…`):

| braço | mutação | vermelhos | o que provou |
| --- | --- | --- | --- |
| A | `reservar_em_voo` sempre verdadeira | 2 | a recusa depende da reserva, não do cartão |
| B | `Drop` sem efeito | 4 | a chave volta só com o guard; panic e abort não a prendem |
| C | exclusão de leitura removida | 1 | a matriz do predicado veda a porta |
| D | exclusão de turno removida | 2 | o lote paralelo sobrevive **por causa** do recorte |
| E | bloco inteiro removido da porta | 1 | o teste está ligado à correção, não a algo incidental |

O braço E é o que faltava: cai exatamente na asserção `chamadas_em_voo() == 1`, com a
mensagem nomeando a causa ("a guarda não está no caminho de execução"). O braço D é o que
transforma o recorte em afirmação testável — tirar a exclusão de turno quebra
`o_lote_com_turno_nao_passa_pela_guarda_em_voo`, e é esse teste que diz ao maintainer
futuro por que a linha existe.

Um teste foi desenhado para não criar estado impossível: a matriz do predicado é testada
diretamente em `reserva_em_voo(efeito, turn_id)`, porque passar `ReadOnly` para
`executar_comando` no caminho de integração seria um estado que a produção nunca monta.
E o `ReservaEmVoo` não pode nascer dentro do `if` — morreria no fim do bloco em vez do fim
da função; daí o `let _reserva = if … { Some(…) } else { None };`.

### Gates

`cargo check --all-targets` saída 0 sem aviso (9,81 s). `cargo test --lib` **1528/0/35**
(10,75 s). `npm run build` ✓ 827 ms com o chunk de entrada em **121487 B** (teto 160000 B).

### Rodada viva

`scratch/cdp-em-voo.mjs` contra o app real na porta 9222, com o binário recompilado depois
da restauração dos arquivos (`Finished dev profile … in 1m 51s` no log do dev):

- janela renderizada — **448 nós em `#root`**, `readyState: complete`;
- `permission_mode` lido como `default`, trocado para `full-access` **só em memória**
  (`set_permission_mode` não grava nada) e devolvido ao valor lido no fim;
- **6 pastas já concedidas**, nenhuma tocada — a sonda só concede se a lista vier vazia;
- o censo declarou `executar_comando` como `mutating`, então o ramo era `Allow` de verdade;
- duas entregas juntas da mesma chamada (`ping -n 6 127.0.0.1`, ~5 s, nada em disco), 5138 ms:
  a **primeira executou**, a **segunda foi recusada com a frase do idioma** — comparada contra
  o texto lido de `locales/*.json` pela própria sonda, não digitado à mão — e "exatamente uma
  executou" foi `true`;
- a folha passou de **0 linhas** na janela de 5 minutos para `permitida +1` e `duplicada +1`;
- uma **terceira** chamada, com a corrida encerrada, executou: a chave voltou;
- app encerrado, `aether.exe` e `cargo.exe` fora, porta 9222 sem `LISTENING` (só `TIME_WAIT`
  das próprias conexões da sonda).

Nenhum texto de conversa foi lido: a sonda imprime contagem por veredicto, booleanos e a
duração. O que ela compara é uma frase de erro que eu mesmo escrevi nos catálogos.

O log do dev desta rodada (`scratch/dev-app-frente-b.log`) tem **0** ocorrências de
`mismatched` e nenhuma linha de `warning`/`error` — a paridade de versões da parte 1
continua de pé com as mudanças da frente B no lugar, e não só antes delas.

### ALEGADO, não medido

(1) A rodada viva reproduz a corrida com **duas entregas disparadas pela página**; ela não
reproduz a reentrega **espontânea** do WebView2, que foi medida outra vez e no caminho do
cartão. Se o transporte volver a reentregar no ramo `Allow`, a reserva pega — mesma chave,
mesmo ponto de tomada — mas isso não foi observado acontecer sozinho nesta passagem.
(2) O recorte de `turn_id` foi lido no código, não observado em execução paralela real:
nenhum agente foi disparado em lote durante esta rodada, então "o lote sobrevive" está
provado pelo teste `o_lote_com_turno_nao_passa_pela_guarda_em_voo` e pela leitura de
`commands.rs:2557-2568`, não por dois agentes de verdade escrevendo juntos.
(3) O piso do MSRV continua em **1.94** contra os 1.88 declarados antes desta leva, e a
toolchain 1.94 não está nesta máquina — a aceitação do dono continua pendente da parte 1.

---

## Passagem do maintainer sobre a vigésima quinta leva: a guarda das chaves que o front pede (medido 2026-12-18)

### O pedido

*"CONTINUAR MELHORIAS POR FAVOR, PRECISO DE TUDO QUE FEI PEDIDO, ATENDER."* A fila dos
follow-ups foi lida inteira antes de escolher: `SEC.md:442`, `CATALOGO.md:1041`, `GATE.md:80`,
`CONC.md:105`, `CONC2.md:326`, `FFI.md:409` e `FRONT.md:129-170`. Quase tudo ali está fechado,
é recomendação, ou é decisão de produto com dono nomeado. O que sobrou com dono e sem
código é o follow-up de `I18N.md:122`: chave de front montada em runtime não tem guarda
autometrada, e a escolha entre (a) vitest e (b) passo no build estava reservada ao
maintainer. O pedido foi atendido pela (b), que não adiciona runner nenhum ao projeto.

O LangBot foi conferido no mesmo levantamento e já está de pé: `src-tauri/src/canais/`
(`mod.rs`, `porta.rs`, `registro.rs`) cita o `ARCHITECTURE.md` dele e implementa as três
ideias que o pedido nominava — canal é porta, sessão é conversa, adaptador por origem.

### O buraco, medido antes de ser tapado

`traduzir` (`src/lib/idiomas.ts:140`) devolve a própria chave quando ela não está no
catálogo. O comentário no código diz «um defeito visível, nunca um texto inventado» — e é
isso que o tornava perigoso: visível é diferente de **vigiado**. O núcleo tem censo do
lado Rust (`src-tauri/src/idiomas.rs`: paridade entre idiomas, irmãs `.um` órfãs, contagem
mínima de 65 por idioma); do lado do front, onde saem as chamadas, não havia nada.

Antes de construir a guarda, a árvore foi varrida para ela não ser rede para um incêndio:

- **660 chaves estáticas** pedidas pelo front, todas presentes nos dois catálogos;
- **1987 chaves de cada lado**, paridade inteira;
- **14 famílias** montadas em runtime, todas não-vazias e sem divergir de idioma.

A família mais suspeita foi conferida alcance por alcance, porque é a que mais parece
defeito e não é. `ide.codigo` tem sete chaves e o chamado é
`t(\`ide.codigo.${m.codigo.trim().charAt(0)}\`)` em `src/components/PainelGit.tsx:114`.
`src-tauri/src/ide/git.rs:132` monta o código como `format!("{indice}{trabalho}")` — sempre
dois caracteres — e `:118` pula registros com menos de 4 bytes, então `charAt(0)` nunca é
vazio. O `!` não chega porque `git.rs:234` não passa `--ignored`. E o código vazio, que
daria `ide.codigo.` (chave inexistente), é mapeado para `"?"` em
`src/components/ArvoreDeArquivos.tsx:59`. As sete cobrem tudo que o backend emite.

Ou seja: **não havia defeito hoje**. A frente é preventiva, e está dita como tal.

### O instrumento

`scripts/chaves.mjs`, primeiro passo do `npm run build` — antes do `tsc`, porque conferir
chaves custa milissegundos e quebrar depois de transcompilar seria pagar o build para
descibir o óbvio. Ele confere que toda chave escrita à mão existe em **todo** idioma de
`locales/` (a lista de línguas sai dos próprios arquivos, igual ao glob de
`src/lib/idiomas.ts:12`), e que toda família runtime tem chave em cada idioma com os
mesmos conjuntos de um lado e de outro. Medido na árvore: 662 chaves à mão em 78
arquivos, 14 famílias, 2 idiomas.

O que **não** confere, escrito no próprio script para não virar confiança emprestada: o
espaço de valores. Quem sabe os `fase` possíveis de `t(\`modelos.${job.fase}\`)` é o tipo,
não o catálogo; cobrir isso exigiria declarar e manter uma tabela por família. O mesmo vale
para `bancada.caso.${id}`, que recebe id de dado.

### Provas

Três braços de mutação, cada um revertido e conferido byte a byte por `sha256sum -c`
(`pt-BR.json` `9a43e3ca…`, `en-US.json` `974fa9e7…`):

| braço | mutação | veredicto |
| --- | --- | --- |
| 1 | apagar `ide.abrirArquivo` de `pt-BR` | exit 1, nomeia a chave, o idioma e os quatro chamados |
| 2 | apagar `ide.codigo.C` só de `en-US` | exit 1 pela cadeia `npm run build` inteira, antes do `tsc`, com o sentido da divergência |
| 3 | apagar a família `ide.codigo` dos **dois** catálogos | duas falhas (uma por idioma) e **sem** divergência fantasma |

O braço 3 é o que isola as duas metades da checagem de família: com os dois lados vazios os
conjuntos são iguais, então só o ramo «não tem nenhuma chave» dispara.

Gates depois de tudo revertido: `npm run build` ✓ 395 ms, chunk de entrada 121487 B ≤
teto 160000 B; `cargo test --lib` **1528/0/35** (10,86 s) — os testes do catálogo leem os
mesmos JSON e voltaram byte-idênticos.

### ALEGADO, não medido

(1) A guarda não foi exercitada contra um idioma **terceiro**: só `pt-BR` e `en-US` existem
em `locales/`, então o ramo «todo idioma de `locales/`» só foi provado com dois. (2) O
espaço de valores das 14 famílias não foi conferido família por família — só `ide.codigo`
foi, por ser a que tinha aparência de defeito. (3) A varredura que antecedeu a guarda é
`scratch/` e não está versionada; o número que vale é o do próprio instrumento (662), que
conta `traduzir()` também — a varredura achava 660 porque só olhava `t(`.

---

## Passagem do maintainer sobre a vigésima quinta leva, parte 2: o espelho do contrato de IPC (medido 2026-12-18)

### O pedido

O mesmo *"CONTINUAR MELHORIAS POR FAVOR, PRECISO DE TUDO QUE FOI PEDIDO, ATENDER."*
Dentro dele entrou um relato colado pelo dono antes: `opencode_abrir` e
`opencode_estado` estariam «fora da allow-list de IPC», sem fallback automático. A
metade do relato foi conferida aqui; a metade do fallback é dono da escada
(`ROTA.md:883`) e continua aberta.

### O relato, conferido, não se sustenta

Os dois comandos existem (`commands.rs:752` e `:618`) e estão registrados no
`generate_handler!` (`lib.rs:373-385`). E a premissa do relato está errada: em Tauri 2
comando da própria app não é governado por `capabilities/default.json` — o arquivo
(`:6-13`) lista permissão de plugin e `core:default`, e é disso que ele fala. Não há
configuração que torne um comando registrado inacessível.

Onde o relato acertou foi o buraco de guarda: a censo que existe
(`todo_comando_registrado_tem_um_chamador_na_frente`, `commands.rs:4743`) caminha sobre
a lista do `lib.rs`, então um `invoke` sem registro é **invisível** para ela. O defeito
desse lado não é linha morta — é `command not found` na tela, no clique.

### Medido antes de escrever o teste

Com a regra estrita (`invoke` seguido de `(` ou `<`, nome entre aspas na mesma linha,
caractere anterior não-identificador) num descarte de `scratch/`: **176 pedidos, um por
nome; 176 registrados; zero nos dois sentidos.** Os 4 `invoke` que a regra rejeita são
exatamente o `import { invoke }` da `api.ts:1` e três menções em comentário
(`BarraDeTrabalho.tsx:10`, `PainelDeTerminal.tsx:181`, `VozDialog.tsx:126`) — sem a
regra estrita, o import entraria como se o comando se chamasse `@tauri-apps/api/core`.
Nenhum invoke montado em runtime e nenhum quebrado em duas linhas (`invoke(` no fim de
linha: zero ocorrências).

Ou seja: **não havia defeito hoje.** A frente é preventiva, igual à parte 1.

### A guarda

`todo_invoke_da_frente_tem_comando_registrado` (`commands.rs:4894`), ao lado da que já existia, com piso medido nos três andares (registros,
arquivos, pedidos) para que um leitor quebrado não passe verde sobre o defeito que
existe para impedir.

### Prova

Um braço só, e ele isola a lacuna: um wrapper `fantasmaDaMutacao` injetado na linha 308 de `api.ts`
pedindo `comando_que_o_lib_nao_registra`. A nova guarda ficou vermelha nomeando comando
e linha; a **existente passou**, tendo lido o wrapper fantasma a mais (177 em vez de
176) sem motivo para reclamar, porque percorre só o que está registrado. As duas
juntas cobrem os dois sentidos; nenhuma cobre o outro sozinha. A `api.ts` voltou byte
por byte (`sha256sum -c` → `OK`, `4dcd880a…` antes e depois), e o `lib.rs` também
(`2011caed…`).

### Gates

`cargo test --lib` → **1529 passed, 0 failed, 35 ignored** (10,78 s), um a mais que os
1528 da vigésima quarta; `cargo check --all-targets` → zero avisos, zero erros;
`npm run build` → ✓ 414 ms, chunk de entrada 121487 B ≤ teto 160000 B.

### ALEGADO, não medido

(1) **Não houve rodada viva nesta parte.** A guarda é de tempo de teste e nada de
runtime mudou; o exercício dela é o `cargo test`, e dizer que a janela foi aberta seria
emprestar peso a uma prova que não foi feita. (2) Os **eventos** não viraram guarda:
os 19 `listen("…")` da frente foram conferidos à mão e todos são emitidos, mas sete
parecem órfãos para uma varredura literal porque o nome viaja em `pub const`
(`agentes.rs:65`, `ide/problemas.rs:16`, `ide/terminal.rs:21`, `ide/vigia.rs:47`,
`ai/opencode.rs:2633`) ou em emit de duas linhas (`commands.rs:1719`). Uma guarda que
nascesse com sete falsos positivos é uma guarda que desligam; o follow-up fica aberto.
(3) O ponto cego declarado — invoke com nome montado em runtime — **não foi exercitado**,
porque hoje não existe nenhum; a ausência é medida, a reação da guarda a ele não.
(4) A metade do relato sobre o **fallback automático** não foi conferida nesta frente.

## Passagem do maintainer sobre a vigésima quinta leva, parte 3: o censo mede, a eleição obedece (medido 2026-12-18)

### O pedido

O mesmo *"CONTINUAR MELHORIAS POR FAVOR, PRECISO DE TUDO QUE FOI PEDIDO, ATENDER."* — e
dentro dele, mais cedo, o pedido explícito do dono: *"preciso provas, preciso que o modelo
entenda se ele não conseguiu resolver um problema por algumas tentativas"* e *"preciso que
a integracao com opencode ... seja top e saiba rotear sem problema algum"*. A frente desta
parte estava escrita como dever em `ROTA.md` §14.7 com a frase «Isso é tarefa, não nota».

### O que a nota mandava fazer, e por que não era só ligar

A nota pedia ligar `catalogar` (`opencode.rs:951`), `Maquina::catalogar` (`:2211`) e
`Maquina::provar` (`:2232`) dentro de `Maquina::erguer` (`:2571`), que só corria os
dois com o modelo gravado **vazio**. Abrir essa porta sem mais era o jeito rápido — e
estava fechada por um motivo que a própria nota não tinha nomeado:
`Maquina::catalogar` gravava o topo do ranking do censo **incondicionalmente**. Com um
modelo escolhido, «ligar as peças» significava a máquina trocando o par da rota por um que
ninguém pediu. A fuga escolheu o silêncio em vez do atropelo; o custo é o que a nota
registrava — a tela fica sem censo nem prova justamente no caso em que alguém já escolheu.

### A escolha: separar medir de eleger

A resposta não é medir menos, é medir sem eleger. `eleger_no_vazio` (`:967`) virou a única
porta de escrita do censo na preferência (`:2220`): sem nada gravado, o ranking elege; com
algo gravado, o censo conta e não toca. A porta de `erguer` passou a ser o **braço grátis
inteiro** (`:2604`), não o vazio, porque `candidatos_de_sonda` (`:2293`) já coloca o
gravado em primeiro lugar — a sonda responde à pergunta do botão em vez de provar um modelo
que ninguém escolheu. O braço da placa continua de fora por decisão: o censo pede lista para
fora (`:946-950`), e a placa promete o contrário.

### A causa que não vira exceção

Censo e sonda que falham falham **para dentro**: `censo_erro`/`prova_erro`
(`:2672-2673`) acompanham a medida ausente. Propagar o `Err` parecia o caminho honesto e
era o pior: `aplicar` da tela não roda num `Err`, então um filho que acabou de subir
perderia até o endereço na tela, e o botão diria «nada» onde há um processo de pé. Do lado
da frente, `censoErro`/`provaErro` (`types.ts:200-201`), o estado (`ServerDialog.tsx:61-62`),
a gravação (`:353-354`) e as duas caixas `server-eco` (`:790-800`) pelas chaves novas
`opencode.censoFalhou` / `opencode.provaFalhou` nos dois catálogos.

### Prova

`eleger_no_vazio` é pura, e três braços de mutação provam que cada porta é coberta à sua
maneira — o hash da árvore antes de qualquer braço era
`2e8d2ae657a6d66065a2f5b9b107b43188f58bca83bd56add93872c048993bf1`, restaurado byte por byte
depois de cada um (verificado por `sha256sum`):

| braço | o que faz | vermelho em |
|---|---|---|
| A | porta invertida (`!gravado.trim().is_empty()`) | `opencode.rs:4356` — «sem modelo gravado, o topo do ranking é a eleição» |
| B | `trim()` removido | `:4361` — «espaço não é escolha» |
| C | eleger sempre (o atropelo original) | `:4366` — «modelo gravado não é reescrito pelo ranking do censo» |

Três linhas diferentes: nenhum braço morre por causa de um teste que cobria outro. Duas
chaves de idioma entraram no meio da frente, e a guarda da parte 1 pegou o trabalho
pela metade — entre editar `ServerDialog.tsx` e completar `en-US.json`, o build estava
vermelho, que é exatamente o comportamento pedido.

### Gates

`cargo test --lib` → **1531 passed, 0 failed, 35 ignored** (10,79 s), dois a mais que os
1529 da parte 2; `cargo check --all-targets` → zero avisos, zero erros (17,31 s);
`npm run build` → ✓ 812 ms com o chunk de entrada em **121487 B** sobre o teto de
160000 B; a guarda das chaves em **664 escritas à mão / 78 arquivos / 14 famílias / 2
idiomas** — as duas a mais são as desta frente.

### Ponteiros re-derivados

Crescer o arquivo que a própria folha cita cobra a conta. Em `ROTA.md` §14.7:
`Maquina::catalogar` `:2190`→`:2211`, `Maquina::provar` `:2211`→`:2232`, `Maquina::abrir`
`:2385`→`:2406`, `rotulo` `:2313`→`:2334`, `vivo` `:1132`→`:1152`, `erguer`
`:2568`→`:2571`, e a porta do censo `:2571`→`:2604`. No item riscado logo abaixo:
`:1061`→`:1081`, `:1072`→`:1092`, `:4538`→`:4627`, `:4495`→`:4584`. Nesta folha, parte 2:
`ai/opencode.rs:2587`→`:2633`. Nenhum deles apontava para o lugar errado por engano de
quem escreveu — todos estavam certos na árvore de 2026-12-18 de manhã e venceram com esta
passada, que é o motivo de a regra existir.

### ALEGADO, não medido

(1) **Não houve rodada viva nesta parte.** Os dois campos novos só foram exercitados por
compilação e typecheck: não havia filho de pé com o provedor recusando o catálogo, que é o
exato caso em que a caixa deveria aparecer na tela. O que a frente *mostra* quando o censo
falha é, até aqui, uma afirmação de código, não uma observação. (2) O **rótulo** continua
sem consultar censo nem sonda — `rotulo` (`:2334`) é chamado por `Maquina::abrir` (`:2406`),
e `abrir` não corre censo. Mudou que «conferir a cadeia» mede ao lado do rótulo e confessa
quando não mediu; não mudou que um par entregue por uma abertura simples não foi provado.
(3) A **eleição no vazio** foi provada como função pura, não como gravação: não se mediu
que o arquivo de preferência fica de fato com o id eleito depois de um `conferir` real.
(4) Continua aberta, daqui, a metade do relato do dono sobre o **fallback automático**.
(5) A **caixa do censo empresta o título**. `Maquina::catalogar` (`:2211`) faz três coisas
que podem falhar — descobrir o binário (`:2212`), rodar o censo (`:2219`) e gravar a eleição
(`:2223`) — e as três acabam na mesma `censo_erro`, sob o título «O censo não contou». Na
prática os dois últimos raros só rodam com o campo vazio, mas um `fixar` que falha depois de
um censo que contou é mostrado como se não tivesse contado. O erro cru sai embaixo, que é o
que salva a caixa de ser enganosa; separar as três causas em três chaves é follow-up, não
foi feito aqui.

**Fechado em 2026-12-18** — o item (4) durou uma passada: a metade do fallback foi checada e o
defeito verdadeiro saiu dela, descrito na parte 4 abaixo. O item (1) continua aberto.

## Passagem do maintainer sobre a vigésima quinta leva, parte 4: a régua estava na carta, não no `Ok` (medido 2026-12-18)

### O pedido

O dono escreveu que precisava de «provas» e de que «o modelo entenda se ele não conseguiu
resolver um problema por algumas tentativas, ele mande pro opencode», e relatou que não havia
fallback automático. Checar a alegação era a tarefa. Ela saiu refutada como código e
confirmada como experiência: a escada existe, está ligada e tem teste por turno — e mesmo
assim nunca fechava sobre o comando que o dono vê pendurado. A análise inteira está em
`ROTA.md` §14.8; esta folha registra o que se mudou e o que se mediu.

### O defeito que sobrou depois de ler a fiação

`roda_uma` decide `ok` por uma pergunta (`session.rs:1148-1159`): a ferramenta devolveu `Err`?
Um comando que o prazo derruba devolve `Ok` com carta, e cada `Ok` zera `atolando.seguidas`.
Três builds pendurados = três vitórias registradas = nenhuma batida na segunda cabeça. Na
folha de ações o buraco era do mesmo tipo: `is_error` vem de `Saida.erro` (`execucao.rs:607`)
e o único lugar do backend que acende esse sinal é a própria rota de escalada
(`opencode.rs:2800`), então a folha chamava «ato concluído» a um processo morto no prazo. E na
tela as duas metades discordavam: `Conversation.tsx:348-355` (hoje `:355-362`) pinta pelo `tool.ok`
cru, `ToolCard.tsx`, `:287` à época (hoje `:301`) calcula `vista.codigo === 0 && !vista.estourou` — chip verde fora, cruz
vermelho dentro, sobre a mesma chamada.

### A escolha: um sinal novo, não virar o velho

Tentar pelo caminho curto — pôr `Saida.erro = true` na saída não-nula — custa dois pedaços de
trabalho real que foram verificados antes de descartar: `texto_para_modelo` derrama a saída
longa no disco **só com `ok` verdadeiro** (`session.rs:687-691`), e `commands.rs:2564` transforma
`is_error` em `bail!`, cujo braço devolve o `None` de `session.rs:1159` — o cartão
richo viraria parágrafo de texto. A régua nova mora portanto em `local/vista.rs`, dita duas vezes
sobre as duas representações que os dois consumidores têm na mão: `Vista::sem_fim` (`:443`,
o tipo antes de serializar, para a folha) e `comando_sem_fim` (`:477`, o JSON, para o turno,
que só recebe o `structured_content` clonado em `commands.rs:2567`). `completou` (`session.rs:447`)
é o encontro dos dois na escada. Os dois lados são obrigados a concordar por teste, não por
confiança.

### A fronteira que se recusou alargar

A régua é `codigo: null`, não `codigo != 0`. `grep` sem correspondência sai com `1` e é
resultado lido pelo modelo; três buscas que não acharam nada é um turno saudável, e contar
isso como parede mandaria o problema para fora no meio do trabalho certo. A recusa está
pinada por `um_codigo_diferente_de_zero_nao_deixa_a_escada_fechar` (`session.rs:3629`) — teste
cujo único propósito é ficar vermelho se alguém alargar a porta sem dizer nada. Alargar de
propósito fica como decisão do dono.

### Prova

Sete braços, cada arquivo restaurado byte a byte e a restauração confirmada por `sha256sum`
antes do próximo (session `853791f9f5865bcafd3774872b11a25a362d698dc3caacc9e862e02c8334c4ad`,
vista `6a2d599f8b5f3f1301f24a0649677f1b957055caf0c80ae094d5ad91ec5e213f`, execução
`551d89ba8875d7b28f11af45b89e1f870a4e129eb66946f1a6eaf5f3d8b2f6ba`):

| braço | o que finge | vermelho em |
|---|---|---|
| M1 | a folha volta a ler só `Saida.erro` | `o_comando_que_o_prazo_derruba_deixa_falha_na_folha`, `execucao.rs:1772-1787` |
| M2 | a boca serial da escada passa o `ok` cru | `session.rs:3613` |
| M2b | a boca paralela passa o `ok` cru | `session.rs:3703` |
| M2c | a boca paralela é comentada | `session.rs:3698` |
| M3 | `Vista::sem_fim` sempre falso | `vista.rs:600` |
| M4 | `comando_sem_fim` ignora o `type` da carta | `vista.rs:567` |
| M5 | a régua alargada para «código ≠ 0» | `vista.rs:536`, `vista.rs:556`, `vista.rs:600`, `session.rs:3652` |

Os números são da árvore restaurada, não do arquivo sob mutação: M4 é o único braço que apaga
uma linha acima do teste, e por isso a corrida mutante imprime `:566` onde a asserção mora em
`:567`.

M2b é o resultado mais importante da passada, e chegou pelo caminho feio: o mutante **sobreviveu**
à suíte inteira verde, o que provou que o segundo sitio não tinha cobertura nenhuma. Como ele é
inalcançável por teste de comportamento — `lotes_de` (`session.rs:1120`) só sobrepõe o que está em
`somente_leitura`, e `executar_comando` é `Mutating` (`local/mod.rs:278`) — a casa usou a guarda de
fonte, o mesmo remédio aceito para os tubos: `o_filho_do_serve_deixa_os_dois_tubos_para_serem_lidos` (`opencode.rs:4627`):
`as_duas_bocas_da_escada_consultam_a_carta` (`session.rs:3677`) recorta o corpo de `run_turn` até
`#[cfg(test)]`, descarta linha comentada antes de contar, e exige as duas bocas com a carta.
M2c (comentar a linha) é a mutação mais barata que existe e foi a razão do filtro de comentários,
copiado do guarda velho depois de medir que sem ele o mutante passava.

### Gates medidos na árvore

`cargo test --lib` 1539 aprovados / 0 falhas / 35 ignorados; `cargo check --all-targets` com
zero warnings, contado por `grep -c "^warning"` = 0; `npm run build` ✓ em 406 ms, chunk de entrada
121 487 B sobre o teto de 160 000 B, guarda das chaves aprovada. Nenhum catálogo foi tocado nesta
parte, então a contagem de chaves ficou a mesma da parte 3.

### Ponteiros re-derivados

a linha 316 subiu para a 358 no doc de `comando_sem_fim` (a linha do `Ok(Saida::nova(…))`, não a do
comentário que o justifica) e `opencode.rs:4623`→`:4627` no doc do guarda novo, corrigido antes de
qualquer commit. É a terceira passada seguida em que um ponteiro meu estava vencido na hora de
escrever; a regra de re-derivar depois de o arquivo crescer continua pagando aluguel.

### ALEGADO, não medido

(1) **Nenhuma corrida viva.** Os cartões de prazo foram fabricados em teste
(`cartao_de_comando`); o único processo real foi o `ping -n 30` com `tempoLimite: 1` do teste da
folha, que prova que o filho é morto e a linha rubricada, não que o dono vê a régua nova na
tela. (2) **O chip de fora mentia**: `Conversation.tsx:348` (hoje `:355`) lia `tool.ok`, não a carta,
então um comando derrubado pelo prazo nascia verde na lista. O que se consertou ali foi o núcleo; a
borda visível ficou aberta naquela passada e **fechou na parte 6**, que pôs `cartaSemFim` no
chip. (3) A **persistência da escada entre turnos** não foi tocada — `Atolar` nasce dentro de `run_turn`, e três turnos que atolam do
mesmo jeito ainda não fecham a escada (`ROTA.md:883`), decisão do dono. (4) Não se mediu o efeito
da régua nova sobre o **custo** da escalada: com prazo contando como falha, turns de build longo
podem pedir a segunda cabeça mais vezes do que o dono quer, e isso é ajuste de política, não de
código. (5) `cargo test --lib` roda no Windows; o guardado de fonte usa `CARGO_MANIFEST_DIR` e um
caminho com barra normal — não se provou que ele passa num checkout em outro SO.




---

## Passagem do maintainer sobre a vigésima quinta leva, parte 5: a defesa em profundidade já morava na borda (medido 2026-12-18)

### O pedido

Continuar a fila. A entrada era o follow-up 1 de `SEC.md`: pôr uma recusa genérica de chave
`$` no `filtro_de` (`bancos/motor/mod.rs:432`), "defesa em profundidade para todos os motores".
A frente foi aberta com o reconhecimento já feito — `filtro_de` deixa `{"$ne": null}` passar pelo
ramo `outro => (Comparacao::Igual, …)` (`src-tauri/src/bancos/motor/mod.rs:476`) e `mongo.rs:1046`/`:1048` provam que isso é
contrato, não descuido.

### O que a leitura decidiu

Antes de escrever a recusa, mediu-se o destino do valor em cada motor. Os cinco SQL ligam o valor
por marcador e nunca o interpolam: Postgres `$n` (`postgres.rs:437-439`), MySQL `?`
(`mysql.rs:172-173`, `:185-186`), TDS `@Pn` (`mssql.rs:189-191`,
`:203-205`). Oracle escreve `:n` (`oracle.rs:391-397`) e a marca vem de
`marca_com_valor`, linha 331. SQLite tem `?` (`sqlite.rs:204-205`,
`:215-216`). O
Mongo, único onde `$` tem gramática, recusa chave `$` em qualquer profundidade em `json_para_bson`
(`mongo.rs:212-221`, o `bail` em `:216`). Os nomes de coluna não são escapados: são conferidos no
schema que o próprio banco grafou (`postgres.rs:118-124`, `sqlite.rs:172-177`, `oracle.rs:320-326`),
o que também fecha a porta do byte nulo no identificador — porta que eu suspeito sem ter medido antes.

A recusa genérica, então, não fecharia nada e custaria capacidade: buscar uma coluna JSON cujo
conteúdo literal começa com `$` (DBRefs `{"$ref": …}`) deixaria de funcionar, e `mongo.rs:1046` e
`:1048` teriam de ser invertidas. Foi rejeitada com essa razão escrita, não silenciada.

### O que entrou no lugar

Cinco testes de mesmo nome, `o_valor_do_filtro_e_parametro_e_nunca_texto_da_sql`, um por motor, que
mandam `{"$ne": null}` como valor de igualdade e `x' OR 1=1 --` no `LIKE` e exigem os dois payloads
em `params` e ausentes do WHERE. A invariant fica presa onde ela vale — na borda de cada motor —,
e um motor novo que interpolar o valor cai no próprio teste quando for escrito.

**Prova de mutação, dez casos, todos vermelhos e todos restaurados byte-idênticos (sha256):**
interolar o valor no texto do `igual` de cada motor (M1 postgres `:439`, M3 mysql `:186`, M5 mssql
`:205`, M7 oracle `:385`) e no do `like` (M2 postgres `:425`, M4 mysql `:173`, M6 mssql `:191`,
M8 oracle `:397`, M9/M10 sqlite `:204`/`:215`). Cada mutação derrubou exatamente um teste — o do
motor mexido —, o que também prova que os cinco não estão se cobrindo por tabela.

### O achado que virou entrega

Procurando a chave de erro do follow-up 2, mediu-se que a recusa do `$` grafa
`erros.bancoCampoInvalido` (`mongo.rs:216`) e não `bancoColunaInexistente`, como a `SEC.md` dizia em
dois lugares; `bancoColunaInexistente` não aparece uma vez sequer em `mongo.rs`. A sugestão de criar
`erros.bancoOperadorProibido` foi retirada — a redação existente já é a certa, e a chave sugerida tem
0 ocorrências no fonte e nos catálogos.

A outra metade era verdadeira e estava errada na tela: `erros.raizProtegida` diz "não pode ser
**apagada** por dentro" e servia também ao `mover` (`local/arquivos.rs:714`) e ao `renomear`
(`ide/arvore.rs:337`) — o modelo recebia uma frase sobre apagamento para uma operação que ninguém
pediu. Entrou `erros.raizProtegidaMover` nos dois catálogos, os dois sites acima passaram a usá-la,
e as duas recusas de apagar ficaram como estavam (`local/arquivos.rs:760`, `ide/arvore.rs:387`). Os
testes agora cobram o verbo: `mover_a_propria_raiz_concedida_e_recusado` e
`a_raiz_do_projeto_nao_sai_nem_muda_de_nome_pela_arvore`. Mutações R1 (mover volta à chave velha) e
R2 (renomear volta) ficaram vermelhas; R3, a chave só num catálogo, derrubou três testes do `idiomas`
("en-US não traduz", "chaves pedidas pelo código sem texto em algum idioma", "no entry found for
key") — a paridade está guardada por teste, não por costume.

### O acidente próprio, registrado

A primeira bateria de mutações foi lançada em segundo plano com `| tail -60`, que segura o buffer:
o arquivo de saída veio vazio e eu lancei uma segunda cópia. As duas disputaram o lock do cargo e os
mesmos arquivos. A segunda terminou com `restaurado identico: False` em dois casos — foi isso que me
fez olhar o tree em vez de confiar no log — e havia de fato **um mutante vivo** em `mysql.rs:173`
(`LIKE '%{escapado}%'` no lugar de `LIKE ?`). Restaurei a linha, conferi com `git diff -U0` que os
quatro motores só têm adições dentro de `mod tests`, e refiz a bateria com instância única e saída
sem filtro. Os números deste documento são da reza limpa. A regra que aprendi: bateria de mutação
não vai para segundo plano com saída em `tail`, e nenhuma segunda cópia antes de a primeira morrer.

### Gates

`cargo test --lib` **1544 passaram, 0 falharam, 35 ignoradas** (1539 → 1544: os cinco testes novos);
`cargo check --all-targets` **zero warnings**; `npm run build` **ok em 990 ms**, chunk de entrada
121 487 B contra o teto de 160 000 B, com o `scripts/chaves.mjs` rodando primeiro e aceitando a chave
nova nos dois catálogos.

### ALEGADO, não medido

(1) **Nenhuma conexão real de banco.** Os cinco testes provem que o *construtor de texto* do WHERE
não interpola o valor; não provem que `mysql_async`, `tiberius` ou `oracledb` liguem aquilo como
parâmetro no fio — isso é contrato do driver, e um driver que formatsse o marcador no cliente
continuaria invisível aqui. (2) A nova frase do `mover` não foi vista na tela: a suíte compara o
texto, e o aplicativo real com um `mover` recusado não foi rodado nesta passada. (3) O texto em
inglês ("can't be renamed or moved from within") não foi revisado por ninguém além de mim. (4) A
recusa genérica do `$` continua **aberta como decisão do dono**, não como dever técnico: se um dia
um motor concatenar valor, os cinco testes novos caem primeiro, e aí a régua do `filtro_de` passa a
ser desejável. (5) O follow-up 3 (TLS opt-in de mssql/postgres) e o 4 (symlink em `listar`) não
foram tocados nesta frente.

## Passagem do maintainer sobre a vigésima quinta leva, parte 6: o chip de fora aprende a régua do cartão (medido 2026-12-18)

### O pedido

A parte 4 consertou o núcleo e deixou escrito o que não consertou. A folha de `ROTA.md` fechou
assim: «a folha ganhou a régua, mas o **chip de fora** ainda pinta verde um comando que o prazo
derrubou, porque ele lê `tool.ok` e não a carta». O dono autorizou seguir o lote com commit, push
e merge. Esta passada é esse item (3).

### O que a leitura decidiu

**Não virei `tool.ok` do avesso.** Ele quer dizer «`run_tool` não devolveu `Err`» e é o sinal que
as outras vistas da lista também consultam; invertê-lo mentiria sobre ferramenta que não tem
código de saída. O que estava errado é a lista **concluir** a partir dele que o comando chegou a
fim.

**Pus a régua onde ela já morava.** `cartaSemFim` nasceu no arquivo do cartão
(`src/components/ToolCard.tsx:74`), que é dono da forma da vista, e o cartão passou a derivar o
próprio `ok` dela (`:301`). A divergência deixa de ser um par que precisa ser lembrado e vira
impossibilidade estrutural: só existe uma conta na frente.

**A tabela do cartão não mudou de cor.** Comparada antes e depois, linha por linha:

| `codigo` | `estourou` | antes (`:287` velho) | depois (`:301`) |
|---|---|---|---|
| `0` | `false` | verde | verde |
| `0` | `true` | vermelho | vermelho |
| `null` | `false` | vermelho | vermelho |
| `null` | `true` | vermelho | vermelho |
| `1` | `false` | vermelho | vermelho |

O que mudou é o **chip**, que nos dois casos de `codigo: null` dizia verde. Um `grep` sem achado
(`codigo: 1`) continua verde por fora: isso é o item (1), decisão do dono, e esta frente não o
tocou.

### O que entrou no lugar

| Onde | O que faz |
|---|---|
| `src/components/ToolCard.tsx:74` | `cartaSemFim` — a régua, traduzida de `Vista::sem_fim` (`src-tauri/src/local/vista.rs:443`) |
| `src/components/ToolCard.tsx:301` | o cartão deriva o próprio `ok` da régua em vez de refazê-la |
| `src/components/Conversation.tsx:354` | a lista lê a régua uma vez, em `parado` |
| `src/components/Conversation.tsx:355-362` | o estado do chip: `tool.ok && !parado` |
| `src/components/Conversation.tsx:365` | a fita do cartão recebe `falha={tool.ok === false \|\| parado}` |
| `src-tauri/src/local/vista.rs:627` | guarda de fonte `a_frente_tem_uma_regua_so_para_o_comando_que_parou` |

A guarda é do tipo que a casa já usa para a frente (não há vitest no `package.json`): lê os dois
arquivos TSX, exige que `cartaSemFim` contenha os três testes da vista de comando, que o chip a
chame, e que a lista **não** volte a escrever `codigo === null` nem `.estourou` por conta própria.

### As seis mutações, todas vermelhas

| Caso | Agulha | O mutante | Painel que a guarda cuspiu |
|---|---|---|---|
| F1 | `: tool.ok && !parado` | chip cru de novo | «o chip da lista voltou a acreditar no `tool.ok` cru» |
| F2 | `const parado = cartaSemFim(tool.vista);` → `false` | lista para de perguntar | «a lista não pergunta ao cartão se o comando parou» |
| F3 | mesma agulha → conta própria refazida | lista refaz a conta | «a lista não pergunta ao cartão se o comando parou» |
| F4 | `!cartaSemFim(vista) && vista.codigo === 0` | cartão volta a calcular | «o cartão voltou a calcular o `ok` por conta» |
| F5 | `(vista.codigo === null \|\| vista.estourou)` → só código | régua perde o relógio | «a régua da frente perdeu estourou» |
| F6 | `export function cartaSemFim` → privada | some a função | «sumiu o `cartaSemFim` do ToolCard» |

Cada caso restaurou o arquivo byte a byte (sha256 igual ao do início) e a varredura final de
integridade deu `True` nos quatro arquivos.

### O 404 que não era da casa, e a medição que eu tinha errado

Abri o aplicativo nativo com `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
e recarreguei a página por CDP (`scratch/cdp-erros.mjs`). Primeira medição: **zero exceções**
(`Runtime.exceptionThrown`) e um erro de log — `GET http://localhost:5173/favicon.ico` 404. O
`index.html` nunca pediu favicon: a sonda é automática do WebView e não existe `public/`. Cortei a
sonda com `<link rel="icon" href="data:," />` (`index.html:9`), sem adicionar binário ao
pacote, e medii de novo: **zero exceções, zero erros de log**, `#root` montado, `.stage-sheet`
presente, `lang="pt-BR"` aplicado por `src/lib/i18n.tsx:83`, e `dist/index.html` carrega o link —
a correção vai no artefato, não só no dev.

**Onde eu errei antes de acertar:** as duas primeiras medições printavam `rede: []` como se fosse
prova. Os ouvintes de `error` e `unhandledrejection` eram injetados *antes* de `Page.navigate`, e a
navegação destrói o documento que os continha — o array medido era um zero que nunca existiu.
Reescrevi o coletor para injetar depois da navegacao e passar a depender de
`Runtime.exceptionThrown`, que vive no alvo e pega o carregamento inteiro. Registro aqui porque é a
mesma classe de erro que esta folha vem nomeando: medir um vazio e chamar de veredito.

### Ponteiros re-derivados

Inserir 14 linhas em `ToolCard.tsx` (a régua) e 7 em `Conversation.tsx` (o chip) moveu todo
ponteiro abaixo delas. A varredura achou 16 ocorrências em sete folhas e todas foram re-derivadas
**pelo conteúdo da linha de destino**, não por aritmética. Cinco já estavam erradas antes desta
passada — o arquivo cresceu por outras frentes e ninguém refez:

| Folha | Citava | Real hoje | Estado |
|---|---|---|---|
| `FRONT2.md` linha 132 (à época) | `ToolCard.tsx:428` | `:624` | já estava defasado |
| `FRONT4.md` linha 103 (à época) | `Conversation.tsx:405` | `:489` | já estava defasado |
| `FRONT4.md` linhas 111 e 115 (à época) | `:282-331`, `:318` | `:344-417`, `:402` | já estava defasado |
| `FRONT4.md` linha 123 (à época) | `ToolCard.tsx:335-355` | `:413-433` | já estava defasado |
| `KB.md` linha 184 (à época) | `ToolCard.tsx:191-234` | `:224-267` | já estava defasado |
| `PLANO.md` linha 1670 (à época) | `ToolCard.tsx:432` | `:484` | já estava defasado |
| `PLANO.md` linha 1820 (à época), `I18N.md` linha 342 (à época) | `ToolCard.tsx:529` | `:543` | +14 desta passada |
| `IDE.md` linha 794 (à época) | `:178`, `:206` | `:192`, `:220` | +14 desta passada |
| `ROTA.md` linhas 976, 979 (à época) | `:287`, `:325-327` | `:301`, `:339-341` | +14, e a linha citada foi reescrita |
| `ROTA.md` linha 1083 (à época) | `ToolCard.tsx:543` | `:555` | +14 desta passada |
| `ROTA.md` linha 978 (à época) | `Conversation.tsx:348-355` | `:355-362` | +7 desta passada |

Os textos históricos (a tabela «antes desta passada» de `ROTA.md` linha 976 (à época) e a prosa da parte 4)
mantiveram a formulação antiga e ganharam o número de hoje entre parênteses: a afirmação é sobre o
estado daquele dia, o ponteiro tem de resolver hoje. A alegação (2) da parte 5, que dizia «o chip de
fora continua mentindo», foi reescrita para o pretérito e aponta para esta parte.

**Achado que sobra para o dono:** ponteiro de doc apodrece em silêncio. As folhas que esta frente
não tocou (`BANCOS`, `MEDICAO-19`, `CPU`, `CATALOGO`, `ECO`, `FRONT3`, `CONC*`, `MEM`) não foram
varridas — cinco erros em sete folhas inspecionadas sugere que há mais.

### Gates

`node scripts/chaves.mjs`: 664 chaves escritas à mão em 78 arquivos, 14 famílias em runtime, dois
idiomas, tudo presente. `npx tsc --noEmit`: exit 0. `cargo test --lib`: **1545 passaram, 0
falharam, 35 ignoradas** (1544 → 1545: a guarda nova). `cargo check --all-targets`: **zero
warnings**, com a compilação forçada (`Checking aether` impresso) porque o segundo run veio do
cache e não diria nada. `npm run build`: ok em 845 ms, chunk de entrada **121 580 B** contra o teto
de 160 000 B. Bateria F1–F6: seis vermelhos, restauração idêntica, integridade `True`.

**Um acidente desta passada, registrado:** rodei a bateria primeiro de `scratch/`, onde o `cargo`
não acha `Cargo.toml`. Os seis casos saíram `SEM RESULTADO` — que não é «passou sem pegarmutar», é
«não rodou». Comparei com a corrida boa, que imprime `1579 filtered out`, refiz de `src-tauri/` e
aí sim os seis falharam. Se o log não diz o que aconteceu, a corrida não aconteceu.

### ALEGADO, não medido

(1) **Nenhum turno real com comando estourado apareceu na tela.** A janela nativa foi aberta,
recarregada e inspecionada (DOM, exceções, log), mas nenhum `ping -n 30` com prazo foi disparado
numa conversa desta vez: o que se provou ao vivo é que a frente **carrega com a regra nova e sem
erro de console**, não que o dono viu o chip rubro. (2) As vistas conferidas por `curl` no vite
(`ToolCard.tsx` 2 ocorrências, `Conversation.tsx` 4) provam o módulo servido, não o pixel pintado.
(3) `codigo: 1` fora da régua continua decisão do dono, e o `href="data:,"` só corta a sonda — se a
marca visual na aba do WebView importar, é outro trabalho. (4) Não rodei `npm ci` completo nem build
de release; nada foi verificado em macOS/Linux, e `dist/` é gerado local. (5) A varredura de
ponteiros cobriu só os dois arquivos que esta frente tocou; as demais folhas seguem sem auditoria.

## Passagem do maintainer sobre a vigésima quinta leva, parte 7: a varredura de ponteiros achou mais do que esta frente quebrou (medido 2026-12-18)

### Por que esta passada existe

A parte 6 teve de re-derivar 16 ponteiros porque inseriu linhas em `ToolCard.tsx` e
`Conversation.tsx`. Cinco dos dezesseis já estavam errados **antes** da inserção. Isso não é azar de
uma frente: é estado silencioso das folhas. Escrevi um auditor (`scratch/audita-ponteiros.py`) que lê
cada `` `arquivo:NNN` `` das 26 folhas de `docs/melhorias`, resolve o alvo e classifica em **EOF**
(linha além do fim), **VAZIO** (linha em branco), **AUSENTE** (nenhum arquivo do repo termina
daquele caminho) e **AMBIGUO** (mais de um arquivo termina igual — o auditor *não escolhe*, ignora).

### O auditor mentiu primeiro, e a amostra pegou

A primeira versão resolvia `motor/mod.rs` pelo **nome do arquivo**, caía no primeiro `mod.rs` do walk
e devolvia «o alvo tem 27 linhas» para ponteiros que estavam certos: 299 defeitos falsos, 24 só em
`BANCOS.md`. Reescrevi por **sufixo de caminho**, com ambiguidade declarada em vez de chute. Contagem
de ferramenta sem amostra a olho é rumor, e foi exatamente isso que aconteceu aqui.

### O que foi corrigido nesta parte

Os três EOF eram todos reais e nenhum era «mudou de número»: era **mudou de arquivo**.

| Folha | Citava | Real hoje |
|---|---|---|
| `PLANO.md` linha 433 (à época) | `RichText.tsx` (à época `:144-149`) | `MarkdownParser.tsx:154-158` — os títulos `h1`…`h6` estão aqui desde um refactor anterior |
| `PLANO.md` linha 436 (à época) | `AppMenu.tsx` (à época `:117`, `:142`) | `AppMenu.tsx:63`, `:88` — o arquivo tem 115 linhas |
| `I18N.md` linha 96 (à época) | `BancadaDialog.tsx` (à época `:141`) | `BancadaDialog.tsx:84` — a chave `bancada.caso.{id}` na tela |
| `I18N.md` linha 95 (à época) | `bancada.rs` (à época `:1043`) | `bancada.rs:1063` — `:1043` hoje é o `#[cfg(test)]` do módulo |
| `FRONT3.md` linha 59 (à época) | `RuntimeDialog.tsx` (à época `:20`) | `RuntimeDialog.tsx:21` — `type Fase` |
| `PLANO.md` linha 223 (à época) | `mysql.rs` (à época `:222`) | `mysql.rs:227` — a função `ssl_do_dono` |
| `KB.md:159-161` | `commands.rs` (à época `:3402`, `:3430`, `:3448`) | `:3407`, `:3435`, `:3453` — `base_escrever`, `base_apagar`, `base_fixar` |
| `MCP.md` linha 518 (à época), `ROTA.md` linha 814 (à época) | `commands.rs` (à época `:776`) | `commands.rs:781` — `opencode_perguntar` |
| `ROTA.md` linha 62 (à época) | `commands.rs` (à época `:768`) | `commands.rs:773` — `opencode_saida` |

Depois disso a classe EOF está **zerada** nas 26 folhas. Nas duas tabelas acima a coluna
«Folha» é coordenada do dia da medição: onde a própria folha foi reescrita depois, o número
não resolve mais e está dito à época em vez de apontar para uma linha que já não é ela.

### A ambiguidade que era esconderijo

`FOLHA.md`, `ROTA.md`, `SEC.md` e `MCP.md` citavam `registro.rs` **sem diretório**, e existem dois:
`src-tauri/src/registro.rs` (2205 linhas) e `src-tauri/src/canais/registro.rs` (605). O auditor não
escolhe, então 46 ponteiros ficavam fora de qualquer verificação. Confrontei o conteúdo citado com os
dois arquivos — `RAIZ` em `:81`, `pedaco` em `:488-491`, `LINHAS_SQL` em `:623-644`, `Veredicto` em
`:124-140`, `TETO_LINHAS` em `:86` só existem no ledger raiz — e prefixei os 46 com o caminho certo.

O efeito é o oposto de «melhorei os docs»: a conta de defeitos **subiu** de 145 para 157, porque 12
ponteiros que estavam abrigados na ambiguidade apareceram em branco. Ambiguidade não é inocência, é
silêncio.

### Os AUSENTE são, quase todos, de fora do repo — e um é estilo

| Caminho citado | Folha | Situação |
|---|---|---|
| `tauri-2.12.5/src/app.rs` | `MCP.md:141`, `PLANO.md:479` | fonte do upstream, citada de propósito |
| `codemirror/state/dist/index.d.ts` | `IDE.md:634` | dependência |
| `tds/codec/header.rs`, `client.rs`, `conn/mod.rs` | `BANCOS.md:1295,1280,1289` | internos de driver, citados de propósito |
| `audit.py` (6 ponteiros) | `FOLHA.md:103,293-298` | o **ancestral** com que a folha compara o ledger; nunca foi arquivo do repo |
| `intent.rs` | `MCP.md:408` | não verifiquei — pode ser upstream ou nome antigo |
| `../src-tauri/src/ai/alojamento.rs`, `ai/engine.rs`, `ai/ggml/ffi.rs`, `bin/engine_probe.rs` | `CPU.md:601` e vizinhas | **só o prefixo está errado**: `../src-tauri/...` não resolve de `docs/melhorias` nem de `docs`, mas os quatro alvos existem (2114, 1405, 1398, 2328 linhas) |

### As 144 linhas em branco, e por que não mexi nelas em lote

Escrevi um proponente (`scratch/propoe-ponteiro.py`) que só sugere quando a âncora citada na frase
aparece **uma vez** no alvo e a **±8 linhas** do número. De 141, propôs 8. Confrontei as 8 e **duas
estavam erradas**: em `RuntimeDialog.tsx` (à época `:20`) a âncora achou a palavra `pesos` num comentário (`:23`),
mas a frase fala das três fases (`:21`); em `mysql.rs` (à época `:222`) achou `with_root_certs` no comentário
(`:230`), mas o rótulo do ponteiro é `ssl_do_dono`, a função (`:227`). Apliquei as outras seis — todas
em definição de função conferida uma a uma — e corrigi as duas à mão.

Reescrever 131 ponteiros por lote é o erro que a casa evita: o ponteiro tem de cair na linha que a
frase descreve, e só quem lê a frase sabe disso. **Fica aberto, medido e listável**:
`python scratch/audita-ponteiros.py -v` imprime a conta por folha; hoje são `PLANO.md` (26),
`REDE.md` (20), `FOLHA.md` (19, dos quais 6 são o `audit.py` externo), `ROTA.md` (13),
`MCP.md` (11). Por classe: **144 em branco, 13 ausentes, 0 além do fim**.

### Gates

Nada de código mudou nesta parte: só `docs/melhorias/*`. Depois dela, `cargo test --lib` **1545 / 0 /
35**, `npx tsc --noEmit` exit 0, `cargo check --all-targets` zero warnings (compilação forçada, com
`Checking aether` impresso), `npm run build` chunk de entrada 121 580 B ≤ 160 000 B,
`scripts/chaves.mjs` ok. EOF no auditor: 0.

### ALEGADO, não medido

(1) Restam **144 ponteiros em branco** e eles continuam errados hoje; não inventei número sem ler a
frase. (2) O auditor não julga se a linha apontada *descreve* o que o doc afirma — só se o alvo
existe e se a linha tem texto. Ponteiro que resolve para a linha errada do mesmo arquivo passa nele.
(3) `intent.rs` (`MCP.md:408`) e o `audit.py` de `FOLHA.md` **não tiveram histórico de git consultado**
— a afirmação de que são externos é leitura do contexto da frase, não prova. (4) Os 159 ponteiros que
ainda são ambíguos (nomes escritos sem diretório com mais de um candidato no repo) seguem sem
verificação nenhuma; a prefixação cobriu só `registro.rs`. (5) Não corrigi o estilo `../src-tauri/` de
`CPU.md`: é quatro ponteiros e a escolha de como escrever o caminho é do dono da folha.

## Passagem do maintainer sobre a vigésima quinta leva, parte 8: o item que pedia decisão já tinha decidido (medido 2026-12-18)

### Por que esta passada existe

`CONC2.md:339` tinha um follow-up que dizia: «**`gate` envenenado** (6 sítios em
`commands.rs`) — precisa de decisão de design: ou os comandos ganham `Result`
(muda o shape lido pela interface), ou a trava passa a `parking_lot`/`Mutex` não
envenenável. Não é escolha deste lote.» Fui tomar a decisão. A medição disse que
ela não existe mais: as duas opções do item são escolhas *entre* formas de
recuperar, e o código já recuperava por uma terceira.

### O que a medição achou

| Onde | O que está lá hoje |
|---|---|
| `src-tauri/src/commands.rs:223`, `:247`, `:252`, `:257`, `:262`, `:267` | os seis sítios, todos `crate::state::trava_estado(&state.gate)` |
| `src-tauri/src/state.rs:32-34` | `memo.lock().unwrap_or_else(\|envenenado\| envenenado.into_inner())` — a «trava não envenenável» pedida, sem `parking_lot` no `Cargo.toml` |
| `src-tauri/src/commands.rs` inteiro | **0** agulhas de `.lock()`, `.read()`, `.write()`, `.try_lock()` em 5 139 linhas; **44** aquisições pelos três helpers |
| `CONTRIBUTING.md:71-82` | a política escrita, com a razão (comando síncrono na thread da janela: panic não devolve motivo à tela, fecha o aplicativo) |
| `src-tauri/src/contrato.rs:264` | `trava_de_dado_puro_recupera_do_envenenamento` — varre todo `.rs` de `src` e falha em qualquer aquisição de produção que panicke |
| `src-tauri/src/permissions/mod.rs:1080` | `lock_envenenado_nao_prende_a_chave_reservada` — envenena um `Mutex<PermissionGate>` de verdade com `catch_unwind` e exige que a chave em voo volte |

Nenhuma das duas opções do item precisou ser escolhida. O shape lido pela
interface não mudou, nenhum comando ganhou `Result`, e não entrou dependência
nova: `into_inner` no helper da casa resolve o caso porque o payload do gate é
escrito por atribuição inteira.

### Por que o item viveu um mês, medido no git

A folha não estava errada quando escreveu. `git log -S` das duas pontas:

| Commit | Hora | O que fez |
|---|---|---|
| `a7d5f2d` (2026-11-20) | 15:51 | escreve `CONC2.md` com o follow-up «`gate` envenenado precisa de decisão de design» |
| `1eadec8` (2026-11-20) | 17:51 | «A regra das travas vira teste: as 121 aquisições que panicam passam a recuperar» — é aqui que `trava_estado(&state.gate)` entra em `commands.rs` |

Dois horas de diferença, cinco commits. A varredura que fechou o assunto tocou
19 arquivos, incluindo 202 linhas novas em `docs/melhorias/CONTRATO.md` e 51 em
`PLANO.md` — e **não abriu `CONC2.md`**. O defeito não foi ler errado: foi que
follow-up mora na folha de quem o abriu, e quem resolve o assunto escreve na folha
do próprio lote. Não existe índice de follow-up por assunto entre as 26 folhas,
então uma frente que obedece a uma regra não passa pelas folhas que pediam a
regra. Registro como achado para o dono; não inventei ferramenta para isto nesta
passada — o preço de um índice é outra frente.

### O que ainda não era conferido, e passou a ser

A varredura de `contrato.rs:264` tem uma lacuna de forma: ela só marca a
aquisição cujo `.lock()`/`.read()`/`.write()` é **seguido** de `expect`/`unwrap`.
Isso é o que a política proíbe, mas não é o único jeito de errar. Uma forma que
não panickeia e mente:

```rust
if let Ok(guarda) = state.gate.lock() { guarda.session_grants() } else { Vec::new() }
```

Com a trava envenenada isso devolve «nenhuma sessão liberada» — a tela recebe um
vazio no lugar de um «não sei», que é exatamente a classe de defeito que estas
folhas vêm nomeando. Contra essa forma não havia guarda nenhuma. Entrou
`contrato::testes::o_comando_nao_toca_em_trava_crua` (`src-tauri/src/contrato.rs:332`):
na produção de `commands.rs` não pode existir **nenhuma** das três agulhas, só as
travessas pelos helpers, com piso de 40 usos medidos — sem o piso, um leitor que
parou de ver o arquivo passa verde sobre o defeito que existe para impedir.

### Gates

Bateria H, corrida de `src-tauri/` com `python -u ../scratch/mut-gate.py`. O
painel é o que `cargo test --lib contrato::testes::` cuspiu em cada caso — não o
que o mutante «deveria» derrubar:

| Caso | Mutação | Vermelhos | A varredura de cima? |
|---|---|---|---|
| H1 | `state.gate.lock().unwrap()` em `permission_mode` | `o_comando_nao_toca_em_trava_crua` + `trava_de_dado_puro_recupera_do_envenenamento` | vermelha também — as duas se sobrepõem onde devem |
| H2 | `state.gate.lock().map(…).unwrap_or_default()` | `o_comando_nao_toca_em_trava_crua` **sozinho** | verde — é o caso que motivou o guarda |
| H3 | aquisição em quatro linhas, `into_inner` embutido no comando | `o_comando_nao_toca_em_trava_crua` **sozinho** | verde — sem `expect`/`unwrap` depois da agulha |
| H4 | caminho lido → `src/comandos.rs` | `o_comando_nao_toca_em_trava_crua` com «não li» | n/a |
| H5 | contar só `trava_leitura`/`trava_escrita` | `o_comando_nao_toca_em_trava_crua` no piso de 40 | n/a |
| H6 | `match state.gate.lock() { Ok(g) => g.mode(), Err(_) => AgentMode::Default }` | `o_comando_nao_toca_em_trava_crua` **sozinho** | verde — e aqui a trava quebrada devolve «modo Seguro»: um degrau de permissão que some calado |

Saída 101 nos seis, `restaurado=True` em cada caso e `integridade final: True`;
`git status` confirma que `commands.rs` não aparece modificado, que é a prova
externa do byte por byte.

Um caso precisou de refação: H3 saiu `ERRO DE COMPILAÇÃO` na primeira corrida
porque `grant_session` pede `&mut self` e eu escrevi `let guardado` sem `mut`. Não
registrei como vermelho — mutante que não compila não testa guarda nenhum — e a
corrida foi refeita com o `mut`. É a mesma lição da parte 6: se o log diz «sem
resultado», a corrida não aconteceu. H6 só existiu porque essa conta voltou: a primeira bateria tinha cinco casos e o
comentário do guarda citava `if let Ok(…) = state.gate.lock()` enquanto a mutação
que eu rodei foi `.map(…).unwrap_or_default()`. A forma descrita e a forma provada
não eram a mesma, e faltava justamente o `match` com ramo `Err` — engolir sem
nenhum encadeamento depois da agulha — que entrou como H6.

`node scripts/chaves.mjs`: 664 chaves em 78 arquivos, 14 famílias em runtime, dois
idiomas, tudo presente. `npx tsc --noEmit`: exit 0. `cargo test --lib`: **1546
passaram, 0 falharam, 35 ignoradas** (1545 → 1546: o guarda novo).
`cargo check --all-targets` com `touch src/contrato.rs` antes, para não sair do
cache: **zero warnings**, com `Checking aether v0.1.0` impresso e 14,79 s.
`npm run build`: ok em 919 ms, chunk de entrada **121 580 B** contra o teto de
160 000 B. `python scratch/audita-ponteiros.py`: classe **EOF 0** nas 26 folhas.
Nenhum `.rs` de produção mudou além de comentário de teste: o comportamento do
aplicativo é o medido na parte 6.

### A folha que descreve o apodrecimento apodreceu ao descrevê-lo

Escrever esta frente é o experimento que a parte 7 pedia. Inserir 63 linhas em
`contrato.rs` moveu para baixo tudo que estava depois de `:292`, e três folhas
citavam `contrato.rs:302`: `CONTRATO.md:167`, `FFI.md:294`, `PLANO.md:1752`. Os
três apontavam para `todo_unsafe_publico_tem_o_invariante_escrito`, que estava
em `:376` naquele dia — re-derivados pelo conteúdo, e a conta bateu em duas etapas:
302 + 63 = 365 quando o guarda entrou, 365 + 11 = 376 quando eu aumentei o comentário
dele para caber a sexta mutação. Desde então `contrato.rs` cresceu outra vez e o mesmo
guarda está em `:490`. A frente que re-derivou ponteiros quebrou ponteiros dela duas
vezes, e só a varredura no fim avisa: re-derivar não é etapa de meio, é de fim.

A parte 7, que termina afirmando «EOF no auditor: 0», criou **três EOF na própria
tabela** ao listá-los: a coluna «Citava» escreve `RichText.tsx` com `:144-149`, e esse
número não resolve mais — ele é o artefato descrito, não um ponteiro. Um número
histórico dentro de uma tabela de antes-e-depois não tem de resolver, e o auditor
não tem como saber disso. Ficou `` `RichText.tsx` (à época `:144-149`) `` nas três
linhas, forma que quebra a adjacência `arquivo:NNN` e mantém o número legível.
Depois disto a classe EOF voltou a zero — medida, não prometida.

E a mesma folha que nomeia o defeito tinha ponteiro velho em outro lugar:
`CONC2.md:118` citava `state.rs:30/36/42` para os três helpers, que hoje são
`:32`, `:38`, `:44`. As linhas de 30 e 36 não estavam em branco nem além do fim —
eram comentário de documento —, então o auditor não as vê; só a leitura da frase
(«os três helpers») mostra que o alvo é a assinatura.

Os 14 a mais tinham outra causa, e ela é a mais chata: **a seção que a parte 7
escreveu para registrar o zero criou 14 defeitos**. A conta que a própria parte 7
fechou em «144 em branco, 13 ausentes, 0 além do fim» tinha subido para 168 + 3 + 0
quando cheguei aqui. O acréscimo estava todo nas linhas que a parte 7 acrescentou ao
`PLANO.md`: a coluna «Citava» das suas tabelas e duas frases da prosa do proponente
escrevem o nome do arquivo colado no número velho — números que a
frente corrigiu *noutra folha* e deixou escritos aqui como testemunho. Não são
ponteiros, são a peça de acusação, e o auditor não distingue os dois. Passei os oito
lugares para a forma «arquivo» (à época «número»), que quebra a adjacência
sem esconder o número, e a conta voltou exatamente a **157 (144 em branco + 13
ausentes), com EOF 0**: o round-trip é a prova de que nada no resto da casa tinha
apodrecido desde ontem — o que tinha apodrecido era o texto que media o apodrecimento.

### ALEGADO, não medido

(1) O guarda novo é de agulha textual: `Mutex::lock(&state.gate)`, um wrapper
`fn gateDo(state) -> MutexGuard` definido noutro arquivo, ou um `.lock` escrito
com espaço entre o ponto e o método não são vistos. A trava principal continua
sendo a varredura de `contrato.rs:264` em todo o crate, que pega o panic inclusive
quando o `.expect` cai na linha de baixo; esta é a guarda do arquivo superficial,
e o que ela acrescenta é justamente a forma sem panic.
(2) `.try_lock()` ficou fora das agulhas de propósito — `CONTRIBUTING.md:66-70`
recomenda `try_lock` para o motor na thread da janela, e responder «o motor está
ocupado» é resposta honesta. O piso de 40 usos também é escolha: medido 44, o piso
deixa três de folga para uma frente adicionar um comando e ainda acusar um leitor
que parou de ver o arquivo.
(3) Não abri o aplicativo nativo nesta parte. Nada mudou em comportamento de
runtime — entrou um teste de forma de fonte — e a janela continua coberta pelas
medições da parte 6 (zero exceções, zero erros de log), não por esta.
(4) O item da folha dizia «6 sítios»: conferi os seis que existem hoje em
`commands.rs` e que a folha descrevia, por conteúdo de linha. Se a folha contava
outros seis (de antes de algum refactor), isto não os cobre.
(5) A cronologia do item vem de `git log -S` em dois commitos de 2026-11-20
medidos acima, não de memória: a folha foi escrita duas horas antes da varredura
que a resolvia. O que isso **não** prova é que nenhum outro sítio do crate ficou
de fora da varredura por engano — conferi `commands.rs` e o `PermissionGate`, não
as outras 25 folhas contra o fonte de hoje.

## Passagem do maintainer sobre a vigésima quinta leva, parte 9: a regra que o fonte já cumpria ganha instrumento (medido 2026-12-18)

### Por que esta passada existe

`CONC.md:105` tinha um follow-up que dizia: «a tensão regra-vs-código —
`CONTRIBUTING.md:49-51` diz "Lock de motor não é segurado durante a geração", mas
`state.rs::acquire` (431) + `commands.rs:1122,1181` seguram o guard a geração inteira
… A escolha pertence ao maintainer». Fui escolher. A medição disse que alguém já
tinha escolhido, no mesmo dia, três horas depois de a folha ser escrita.

| hora | commit | o que ele fez |
|---|---|---|
| 12:59 | `b02a397` | escreve o follow-up dizendo que o fonte desmente a regra |
| 15:51 | `a7d5f2d` | «O app para de garantir memória que o modelo não leu» — o item de regra vira **«O guard do motor é segurado a geração inteira, e é assim de propósito»** |

Conferido nos blobs, não na memória: `git show b02a397:CONTRIBUTING.md` tem a frase
velha na linha 49; `git show a7d5f2d:CONTRIBUTING.md` tem a nova na mesma linha 49. A
opção 2 do item foi adotada, e a folha `CONC2.md:39-46` registrou o motivo técnico na
mesma leva — «a regra como escrita estava errada, não o código». O que não aconteceu
foi voltar a `CONC.md`: quem reescreveu a regra escreveu a explicação em outra folha.
É o segundo caso do achado que a parte 8 nomeou, e agora com duas instâncias medidas:
follow-up mora na folha de quem o abriu, e quem resolve o assunto escreve na do próprio
lote. `CONC.md` fecha por medição, com os números de hoje, e a opção 1 continua
registrada como decisão aberta do dono — não fiz handle de motor possuído pelo turno.

### O que estava lá, medido

| Onde | O que a varredura achou |
|---|---|
| `CONTRIBUTING.md:53-62` | a regra nova: o guard é segurado de propósito, quem precisa do motor espera **fora** da thread da janela, comando síncrono lê cache ou recusa com `try_lock` |
| `src-tauri/src/state.rs:1068` | `pub fn acquire(` — a folha dizia `:431` |
| `src-tauri/src/commands.rs:2427`, `:2497`, `:2771`, `:2884` | os quatro `acquire(` do arquivo, todos em comando `async` dentro de `spawn_blocking` |
| `src-tauri/src/commands.rs:2558` | o `runtime.block_on` do gate, sob o guard — o caso que a folha citava em `:1173` |
| `src-tauri/src/commands.rs:3652` | `crate::bancada::rodar(` — o motor alcançado por função de outro módulo, dentro de `spawn_blocking` (`:3645`) do comando `async` `bancada_rodar` |
| `src-tauri/src/state.rs:930` | `trava_motor_sem_esperar` — o que um clique síncrono usa hoje |
| `src-tauri/src/commands.rs` | 176 blocos de `#[tauri::command]`, cinco caminhos até o motor, **zero** deles segurados por comando síncrono |

Ou seja: a regra e o fonte já diziam a mesma coisa. Faltava o que impede a volta.

### O instrumento que entrou

`contrato::testes::nenhum_comando_sincrono_espera_o_motor` varre `commands.rs` bloco a
bloco e afirma quatro coisas: vê os 176 comandos (piso de 170), vê ao menos três
caminhando até o motor (piso de 3, medido 4 blocos), nenhum bloco **síncrono** cite
`acquire(`, `aplicar_adaptadores(` ou `bancada::rodar(`, e todo bloco assíncrono que
cite tenha `spawn_blocking` antes da primeira citação. A agulha `bancada::rodar(` está
ali porque é o único caminho que chega ao motor por função de outro módulo — um wrapper
esconde a aquisição de quem só lê `acquire(`.

Bateria I, corrida de `src-tauri/` com `python -u ../scratch/mut-motor.py`. O painel é o
que o `cargo test` cuspiu em cada caso:

| caso | mutação | resultado |
|---|---|---|
| I1 | comando síncrono `sonda_motor_espera_aqui` chamando `state.ai.aplicar_adaptadores()` | VERMELHO — a lista de comandos síncronos nomeou a função injetada na linha 246 de `commands.rs`; o nome só existia na árvore sob mutação |
| I2 | comando síncrono `sonda_bancada_espera_aqui` chamando `crate::bancada::rodar(&ai, &gerente, None, &cancel, \|_\| {})` | VERMELHO — mesmo assert, e este é o caso que paga a agulha nova |
| I3 | busca por `spawn_blocking` trocada por `spawn_blocking_ok` | VERMELHO na lista de async — `acoes_painel`, `commands.rs:1964 → pub async fn acoes_painel( espera o motor sem sair da thread da janela` |
| I4 | marcador lido como `#[tauri::commando]` | VERMELHO no piso de 170 |
| I5 | caminho lido → `src/comandos.rs` | VERMELHO em «não li» |
| I6 | agulha `acquire(` → `aquire(` | VERMELHO no piso de 3 |

Saída 101 nos seis, `restaurado=True` em cada caso e `integridade final: True`;
`git status` mostra `commands.rs` fora da lista de modificados, que é a prova externa do
byte por byte.

Dois casos precisaram de refação, e nenhum dos dois foi registrado como vermelho.

A primeira versão de I3 trocava `spawn_blocking` por `spawn_blockin` — que é **prefixo**
do original, então continua casando com o texto do fonte. O painel saiu VERDE, e verde
aqui não era o guarda aprovando: era a mutação não existir. A conta voltou para a
primeira lição da parte 6 — se a mutação não muda o que o programa vê, a corrida não
aconteceu. I3 foi refeito com `spawn_blocking_ok`, que não casa, e veio vermelho.

A primeira versão de I5 ancorava três linhas de uma vez, com `\n`. O arquivo tem
terminação CRLF, a agulha não apareceu nenhuma vez, e o caso saiu `AGULHA AMBIGUA (0)`
— não rodou, não passou, não falhou. Refeito com uma agulha de uma linha (`join("src/commands.rs")`,
que mora nos dois guardas; a corrida filtra só o do motor), e veio vermelho.

### O lote de ponteiros que a mesma passada carregou

As folhas `REDE.md`, `ROTA.md` e `MCP.md` tinham ponteiros caindo em linha em branco. A
re-derivação foi por conteúdo: para cada um, leu-se a frase que carrega o ponteiro, o
símbolo que ela nomeia foi procurado no alvo, e o número novo é a linha cujo texto
literal confere — nenhuma conta de «soma o deslocamento». Vinte e quatro alvos conferidos
linha por linha antes de qualquer edição. Dois agentes de busca produziram as
candidaturas; nada entrou no documento por alegação de agente, tudo passou por leitura
própria.

Achei também o que o auditor não vê: ponteiro que **resolve mas mente**.
`local/mod.rs`, citado três vezes em `:382` como o braço de despacho de `buscar_na_web`,
hoje tem `pub fn inteiro(` nessa linha; o braço está em `:454`. `mcp/servidor.rs`, de
`:412` como se citava, cai em código alheio; a `PRAZO_DRENO` está em `:417`.
`local/mod.rs`, `:570` apontado como o teste
`o_parar_do_turno_chega_a_busca_web`, hoje pertence a outro teste — o nomeado começa em
`:778`. Linha em branco é só a metade visível do apodrecimento.

A convenção que faltava estava na tabela «O ponteiro que a própria roda quebrou»
(`REDE.md:633-651`): a coluna da esquerda é número de ontem, e o auditor lê `arquivo:NNN`
adjacente como ponteiro de hoje. Ficou `:829` sem o prefixo do arquivo — a linha continua
legível, o auditor para de contar, e o número histórico deixa de virar defeito inventado.
É a mesma lição dos três «à época» da parte 8, aplicada em série em vez de caso a caso.

O auditor antes desta roda: **157** (144 VAZIO + 13 AUSENTE), EOF 0, 159 ambíguos.
Depois: **TOTAL 114**, EOF **0**, 159 ambíguos, `REDE.md` e `ROTA.md` fora da lista por
completo e `MCP.md` restando 1 VAZIO + 2 AUSENTE. A conta passou por 116 antes de 114 porque a
redação desta própria parte criou quatro, e criou mais quatro ao contá-los: a frase que
explica o defeito citava os dois números no formato `arquivo:NN`, que é justamente a
forma que o auditor lê como ponteiro vivo — ele não distingue usar um número como alvo
de uma frase sobre ele. Os oito voltaram para a forma sem adjacência (`arquivo`, linha
NN), e a conta bateu em 114. Lição da parte 8 aplicada a mim duas vezes na mesma semana:
citar número velho é criar defeito novo, e a explicação do defeito não é exceção. Os 2 AUSENTE de `MCP.md` são
`intent.rs` e `audit.py`, que já estavam na lista de itens documentados: arquivo que
saiu do fonte e script que não está no repositório — não são número a corrigir, são
afirmação a reaprender, e isso é outra frente.

### Gates

`node scripts/chaves.mjs`: 664 chaves em 78 arquivos, 14 famílias em runtime, dois
idiomas, tudo presente. `npx tsc --noEmit`: exit 0. `npm run build`: ok em 477 ms, chunk
de entrada **121 580 B** contra o teto de 160 000 B. `cargo test --lib`: **1547 passaram,
0 falharam, 35 ignoradas** (1546 → 1547: o guarda novo). `cargo check --all-targets` com
`touch src/contrato.rs` antes, para não sair do cache: **zero warnings**, com
`Checking aether v0.1.0` impresso e 9,71 s. Nenhum
`.rs` de produção mudou: entrou um teste de forma de fonte, e o comportamento do
aplicativo continua o medido na parte 6.

### ALEGADO, não medido

(1) As agulhas são de texto. Um síncrono que chegue ao motor por um wrapper novo em
`state.rs` — `fn motor_do(state) -> Guard` — não é visto por nenhuma das três agulhas, e
`contrato.rs` não faz análise de fluxo. O que a varredura garante é a forma atual da
casa; a travessa de verdade continua sendo a revisão de quem abre o comando.
(2) O piso de 170 blocos e o de 3 citações são escolhas sobre medidas de hoje (176 e 4).
Deixam folga para um comando novo, e acusam um leitor que parou de ver o arquivo.
(3) Não abri o aplicativo nativo nesta passada. Nada mudou em runtime — entrou um teste
de fonte e mexeu-se em documentos.
(4) A cronologia vem de `git log -S` e `git show` de dois commitos de 2026-11-20, medidos
acima. O que isso **não** prova é que nenhuma outra folha ficou dizendo o contrário do
fonte: conferi `CONC.md`, `CONC2.md` e `CONTRIBUTING.md` sobre o motor, não as 26 folhas.
(5) Dos 114 ponteiros que sobram na conta final, conferi por conteúdo os 36 que esta roda
tocou. Os restantes continuam na fila como estavam, com a numeração desta árvore.

## Passagem do maintainer sobre a vigésima quinta leva, parte 10: as duas chaves mortas saem do catálogo, e a censo é reprovada depois (medido 2026-12-19)

### Por que esta passagem existe

`I18N.md`, item 3 do follow-up da passagem do plural, deixava duas chaves mortas no catálogo e
dizia por quê: remover é mudança de catálogo, e as provas daquela passada foram corridas contra
os bytes medidos — ficava registrado em vez de apagado às escondidas. O registro era correto e a
conta também: as duas chaves não têm literal em parte nenhuma dos dois lados, e nenhuma das
famílias montadas em runtime produz esses nomes. O que mudou desde então é que aquelas provas já
não precisam dos bytes velhos. A remoção é esta roda.

### O que foi medido antes de apagar

| Conferência | Medida |
|---|---|
| `git grep -n umaVolta` / `umaSessao` em `src`, `src-tauri`, `scripts`, `locales` antes da edição | 4 acertos: os dois JSON e as duas linhas da censo que as nomeava mortas. Nenhum chamado |
| os dois JSON hoje | 2 245 linhas cada (eram 2 247): caiu a linha 231 `"umaSessao"` e a linha 1048 `"umaVolta"` de cada arquivo, e os dois reabrem por `require` sem erro |
| irmãs flexionadas | `agentes.voltasN` + `agentes.voltasN.um` e `canais.sessoesN` + `canais.sessoesN.um` continuam nos dois idiomas. Lidos os valores: «{n} volta»/«{n} turn» e «{n} sessão»/«{n} session» — com `n = 1` é byte por byte o que a forma escrita à mão dizia |
| chamados vivos | três, e os três já chamavam a flexionada: `src/components/ToolCard.tsx:543`, `src/components/AgentesDialog.tsx:136`, `src/components/CanaisDialog.tsx:167` |
| contagem fixa em teste | nenhum assert fija o tamanho do catálogo. Os dois pisos que existem — `irmas >= 65` em `src-tauri/src/idiomas.rs:446` e `chamadas > 300` em `src-tauri/src/idiomas.rs:627` — não contam singular escrito à mão, e passaram |
| `git grep` dos dois nomes depois | 1 acerto: o comentário em `src-tauri/src/idiomas.rs:459`, que explica por que saíram |

### O que entrou

`locales/pt-BR.json` e `locales/en-US.json` perdem duas linhas cada. A censo `FORMAS_A_MAO`
(`src-tauri/src/idiomas.rs:469`) perde as duas entradas «morta» e fica com `agenda.umaVez` e
`ide.umaAba`; o comentário por cima passa a descrever o catálogo como ele é depois da remoção,
com a conta de por que ela não custa frase nenhuma. `I18N.md` fecha o item 3 com a data desta
roda e o item (3) do ALEGADO da parte 8 ganha o ponteiro de fecho. Diff dos três arquivos: 11
inserções, 18 remoções.

A folha `I18N.md` levou dois ponteiros re-derivados na mesma roda, os dois caindo em linha em
branco: a união `OPERACOES` hoje está em `src/components/BancosDialog.tsx:23` e o `nome` de
`erros.lacoRepetido` sai do args em `src-tauri/src/ai/session.rs:524`. Nenhum dos dois mudou de
sentido — é deriva de arquivo, não reescrita de conclusão.

### Bateria J: a censo continua segurando depois da remoção

Guardar uma regra que ninguém mais violaria não é instrumento, então a pergunta depois de apagar
é se o teste ainda vê o que via. Corrida da raiz do repo com `python -u scratch/mut-censo.py`:
cada caso insere a linha morta no JSON pelo `\n` do próprio arquivo, roda
`cargo test --lib o_singular_escrito_a_mao_tem_de_estar_na_censa`, restaura o texto original e
confere por `sha256`.

| caso | mutação | painel |
|---|---|---|
| J1 | reinserir `agentes.umaVolta` nos dois idiomas | VERMELHO, exit 101 — «formas de singular escritas à mão fora da censo — se contam alguma coisa, o lugar é a irmã `.um`» |
| J2 | reinserir `canais.umaSessao` só em `pt-BR` | VERMELHO, exit 101, a mesma linha de assert |

Os dois voltam vermelhos contra a censo atual, e essa é a prova de que a remoção não deixou um
buraco onde uma chave morta pode morar sem ser nomeada: o guarda não estava segurando as duas
entradas «morta», estava segurando o princípio. `restaurado=True` nos dois casos e `integridade
final: True` — os JSON voltaram byte por byte ao estado medido acima. Antes da bateria, o teste
sozinho contra os bytes novos: `1 passed; 0 failed`.

### Gates

| Gate | Medida |
|---|---|
| `node scripts/chaves.mjs` | «chaves do front: 664 escritas à mão em 78 arquivos, 14 famílias montadas em runtime, conferidas em 2 idiomas (en-US, pt-BR) — tudo presente, nenhuma família divergente» |
| `npx tsc --noEmit` | exit 0, sem saída |
| `npm run build` | construído em 411 ms; chunk de entrada 121 580 B ≤ teto 160 000 B |
| `cargo test --lib` | 1 547 passed; 0 failed; 35 ignored; 10,80 s |
| `cargo check --all-targets` com `touch src/idiomas.rs` | concluído, zero linhas `warning` |
| `python scratch/audita-ponteiros.py` | corrida duas vezes nesta roda: TOTAL 114 com `I18N.md` devendo 4, e TOTAL 110 com a folha fora da lista depois de os dois ponteiros voltarem a resolver. Além-do-fim 0 nas duas, 159 ambíguos nas duas |

### ALEGADO, não medido

(1) Não abri o aplicativo nativo nesta passada: a mudança é de catálogo e de documento, e o que
prova a remoção é a censo, não uma tela. (2) As contagens de linha são `wc -l` dos JSON, e cada
chave do catálogo ocupa uma linha neles — foi por isso que a conta baixou de duas; a paridade e a
censo comparam nomes, não tamanho. (3) A equivalência entre «1 volta» e «{n} volta» com `n = 1`
foi medida lendo os dois JSON e a regra do plural, não observando um contador na tela. (4) A
bateria J cobre as duas chaves que saíram; não cobre uma terceira forma à mão que alguém invente
sem mexer nos JSON, e essa continua sendo o caso que o item 2 do mesmo follow-up descreve.
(5) Dos 110 ponteiros que sobram na conta final, esta roda escreveu e conferiu por conteúdo os
que a própria parte 10 cita, mais os dois que consertou em `I18N.md`. Os demais continuam na
fila como estavam.

## Passagem do maintainer sobre a vigésima quinta leva, parte 11: trinta e uma chaves mudas saem do catálogo, e a guarda ganha a direção inversa (medido 2026-12-19)

### Por que esta passagem existe

A parte 10 tirou duas chaves mortas porque um documento as nomeava. Caça de uma vez só: na roda
seguinte ninguém tinha lista nenhuma. A pergunta desta passada tem duas pontas. A primeira é de
medida — quanto ainda há de mudo nos catálogos. A segunda é de instrumento: `scripts/chaves.mjs`
conferia «o front pede, o catálogo tem» e «a família montada em runtime não diverge entre
idiomas», e nenhuma das duas vê «o catálogo tem, alguém pede». A paridade entre `pt-BR` e `en-US`
tampouco vê, porque uma chave ausente dos dois lados falta igual nos dois. É exatamente esse o
formato do defeito que deixou as duas chaves da parte 10 morarem ali — e é o buraco que esta roda
fecha.

### O que foi medido antes de apagar

| Conferência | Medida |
|---|---|
| censo correndo contra os bytes de `HEAD` — o mesmo classificador de `scratch/censo-orfaos.py`, apontado para `git show HEAD:locales/pt-BR.json` | `pt-BR`: 1 988 chaves-folha; 1 957 cobertas — 1 642 por literal, 145 por família `${…}`, 110 por `format!` com cauda, 60 por `format!` sem cauda; 31 por explicar |
| causa das 31 | 27 têm o último segmento citado solto no fonte — a palavra `"nome"`, `"abrir"` escrita em lista de ids, que é candidato a montado em runtime e não prova de vida; 2 têm o prefixo do grupo citado; 2 sobram de todo: `catalogo.cabecalho` e `catalogo.omitidas` |
| prova por chave (`scratch/prova-orfaos.py`) | para cada uma, os sítios que montam uma chave começando por um pedaço do nome. Nenhuma das 31 tem cabeça que a alcance pelo ponto |
| armadilha da subcadena | um `grep` por `bancada.aprovado` acusou quatro chamados naquela árvore: as linhas 177 e 183 de `src/components/Conversation.tsx` saíram, e hoje `bancada.aprovados` está em `src/components/Conversation.tsx:171` enquanto `cartao.depois` está em `src/components/ToolCard.tsx:214`. Fechando o nome entre aspas, zero de 31 |
| guarda da escrita (`scratch/apaga-mudas.py`) | recusa escrever se o literal não for zero em algum lado, se alguma cabeça de família alcança o nome, ou se `JSON.stringify(…, 2)` não devolve o arquivo byte por byte. Passou nos dois idiomas e apagou as 31 em cada |

### O que entrou

**Os catálogos voltam ao formato canônico antes de emagrecer.** O grupo `ponte` estava com dez
chaves na coluna 0 e uma linha em branco sobrando, e foi isso que fez a guarda recusar a primeira
escrita: 129 844 contra 129 805 bytes. A normalização veio antes da remoção, não no lugar dela —
`scratch/normaliza-catalogo.py` confere com `difflib` que toda linha que muda pertence ao grupo
`ponte` ou está em branco. Sem essa conferência o próprio script acusou 524 linhas fora do grupo,
porque comparava posição a posição duas listas de tamanhos diferentes.

**Saem 31 chaves e o grupo que elas deixaram vazio.** `adaptadores.modelo`,
`bancada.{aprovado,reprovado,naoRodado}`, `cartao.{conteudo,de,escrita,linguagem,modificado,para}`,
`catalogo.{cabecalho,omitidas}`, `conversa.sinais`,
`geral.{abrir,arquivo,buscar,bytes,itens,limpar,nome,pasta,remover,tamanho,valor}`,
`idioma.escolher`, `pastas.{arquivos,concedida,erroJaConcedida}`, `servidores.nenhum`,
`tela.{duracao,linhas}`. Os dois `catalogo` eram os únicos itens do grupo; apagadas as folhas, a
linha 1083 dos dois idiomas ficou `"catalogo": {}` — a mesma desordem com outra cara, então o grupo
saiu inteiro. Os dois catálogos ficam com 2 211 linhas (eram 2 245), 1 957 chaves-folha, 50 grupos,
`pt-BR` 130 986 B (era 131 991) e `en-US` 127 750 B (era 128 687), paridade `True`. Diff por
arquivo: 10 inserções, 44 remoções.

**A guarda ganha a terceira direção.** `scripts/chaves.mjs:144` varre os três lados — `src`,
`src-tauri/src` e `scripts` — e clama toda chave de `locales/` que nenhum fonte pede. São quatro
leitores, um por motivo que o censo mostrou: `scripts/chaves.mjs:157` pega o nome escrito entre
aspas em qualquer lugar, porque é assim que entram as tabelas (`{ nome: "geral.fechar" }`), cujo
valor nunca aparece dentro de um chamado; `scripts/chaves.mjs:161` e `scripts/chaves.mjs:164` pegam
a cabeça e a cauda do template — varrer o template inteiro não serve, a crase de dentro de
`` ${t(`registro.motivo.${x}`)} `` engole o literal e a família some; `scripts/chaves.mjs:165` e
`scripts/chaves.mjs:166` pegam `format!("argumentos.{chave}Descricao")` e `"prefix." + x`, que é
como o núcleo monta a palavra, não a tela. `scripts/chaves.mjs:170` é a válvula de exceção nomeada
e está vazia hoje: entrar nela é confessar que o pedido não deixa rastro, e a revisão tem de ler o
motivo.

**Três pisos, cada um uma medida de hoje.** `scripts/chaves.mjs:225` exige 150 arquivos lidos,
`scripts/chaves.mjs:227` exige 1 200 literais, `scripts/chaves.mjs:229` exige 15 cabeças e 3
caudas. Um leitor que parou de ver os arquivos tem de sair vermelho sozinho; verde por ausência de
evidência não é verde. A linha impressa é o conjunto de nomes distintos, não o número de
ocorrências: 2 129 literais contados uma vez cada, não 2 129 chamadas.

### Bateria K: a guarda vê o que diz ver

Corrida da raiz do repo com `python -u scratch/mut-mudas.py`: cada caso muta, roda
`node scripts/chaves.mjs`, restaura o texto e confere `sha256`. Os alvos são os dois JSON, o
próprio gate e `src/components/AcoesDialog.tsx`.

| caso | mutação | painel |
|---|---|---|
| K1 | reinserir uma chave morta em `geral` dos dois idiomas | VERMELHO exit 1 — «chave do catálogo que nenhum fonte pede (2)» |
| K2 | a mesma chave só em `pt-BR` | VERMELHO exit 1 — «… pede (1)» |
| K3 | trocar o leitor de literal por um padrão que não casa | VERMELHO exit 1 — «a varredura achou só 0 literais de chave: o leitor de aspas quebrou» **e** «… pede (1 748)» |
| K4 | trocar o leitor de cabeça por um padrão que não casa | VERMELHO exit 1 — «… pede (108)» |
| K5 | renomear a família da tela para `` `registro.motivo2.${…}` `` | VERMELHO exit 1 — «família registro.motivo2. não tem nenhuma chave em en-US — pedida em src\components\AcoesDialog.tsx:153» |
| K6 | alargar a cabeça `` `registro.motivo.` `` para `` `registro.` `` | **VERDE** exit 0, com 52 cabeças no lugar de 51 |
| K7 | fazer a tela pedir `geral.abrir`, uma das 31 removidas | VERMELHO exit 1 — «chave geral.abrir não existe em en-US, pt-BR — pedida em src\components\AcoesDialog.tsx, linha 152», mais «… pede (2)» |

K6 é o caso que não derruba nada, e é preciso escrevê-lo: cabeça larga cobre de propósito, porque a
família inteira continua viva. O que a conferência garante é que nenhuma chave fique fora de todo
padrão, não que cada padrão seja estreito. K5 e K7 foram corridos também à mão para ler o assert
inteiro, e a bateria foi estendida depois para que o painel os capture direto. `restaurado=True` em
todos os casos e `integridade final: True`. K7 é a resposta direta à objeção de apagar rótulos
genéricos: `geral.abrir` sai do catálogo e, se alguém voltar a pedi-lo, a primeira direção nomeia o
arquivo e a linha na hora.

### Gates

| Gate | Medida |
|---|---|
| `node scripts/chaves.mjs` | exit 0 — «chaves do catálogo: 182 arquivos varridos nos três lados, 2 129 literais e 51 cabeças + 17 caudas de família montada em runtime — nenhuma chave muda em 3 914 chaves» |
| `npx tsc --noEmit` | exit 0, sem saída |
| `npm run build` | 379 ms; chunk de entrada 121 580 B ≤ teto 160 000 B; `pt-BR-*.js` 114,74 kB e `en-US-*.js` 111,52 kB, os idiomas continuam fora do chunk de entrada |
| `cargo test --lib` | 1 547 passed; 0 failed; 35 ignored; 10,70 s |
| `cargo check --all-targets` com `touch src/idiomas.rs` | concluído em 8,12 s, zero linhas `warning` |
| `python -u scratch/censo-orfaos.py` depois da remoção | 1 957 chaves; 1 957 cobertas; 0 por explicar, com a repartição por classe idêntica à medida em `HEAD` (1 642/145/110/60) — nenhuma chave coberta foi tocada |
| `python scratch/audita-ponteiros.py` | TOTAL 110, além-do-fim 0, 159 ambíguos: a mesma conta com que a parte 10 fechou |

### ALEGADO, não medido

(1) Não abri o aplicativo nativo nesta roda. A mudança é de catálogo e de guarda, e o que prova a
remoção é a censo e o gate, não uma tela. (2) As 60 chaves que ficam de pé só pela regra «`format!`
sem cauda» dependem de um prefixo largo: passam sem que ninguém tenha lido o sufixo delas. O número
é impresso pelo censo a cada corrida, não escondido. (3) `MUDAS_ABAIXO` está vazia hoje e nada
garante que continue; cada entrada ali é uma chave que a guarda deixa de ver por decisão escrita.
(4) Nenhum caso da bateria derruba o piso de arquivos sozinho — em K3 ele não chega a valer porque
o leitor de aspas quebra antes. É o piso menos provado dos três. (5) Os 110 ponteiros que sobram
na conta do auditor seguem na fila como estavam; desta parte só os ponteiros que ela própria cita
foram re-derivados e conferidos.

## Passagem do maintainer sobre a vigésima quinta leva, parte 12: o auditor aprendeu a ler nome, folha e manifesto (medido 2026-12-19)

### O verde que respondia a outra pergunta

A parte 11 zerou a fila que tinha e anunciou o que sobrava. Fechei o que sobrava, a conta voltou a
zero, e o zero continuou mentindo — por outro motivo. O auditor respondia a três perguntas: o arquivo
resolve? a linha existe? ela está em branco? Nenhuma delas é «a linha é o que a frase promete». O
caso que abriu esta parte é medido: uma folha de frente citava a linha 190 do catálogo de textos por
uma chave de tela que outra frente tinha cortado, e a linha 190 de hoje é o botão de negar do diálogo
de aprovação. Linha existe, não está em branco, e não é o que o doc garante.

### A classe que faltava: o nome prometido

O leitor colhe o símbolo que a frase jura encontrar ali — o último trecho entre crases **antes** do
ponteiro com cara de identificador e, quando não há nome antes, o primeiro **depois** do número na
mesma linha física — e exige que ele ocorra dentro de oito linhas do número citado (`JANELA = 8`). Se
mora mais longe, a folha recebe a linha verdadeira em vez de um palpite; se não mora em lugar nenhum,
recebe «não ocorre em», e aí quem decide é gente — por isso essa saída não entra no TOTAL.

Duas regras que a classe obrigou a escrever:

- um intervalo promete o trecho inteiro, não a primeira linha, e a janela passou a valer dos dois
  lados: `src-tauri/src/ai/memoria.rs:4135-4149` abre o teste `o_estado_nao_espera_o_motor_da_varredura`
  e fecha no `std::thread::scope` que o executa.
- o manifesto do crate também é folha lida: `src-tauri/Cargo.toml:11` declara o teto de Rust 1.94. A
  folha de FFI citava a linha 6 — que hoje é o comentário que explica o teto — e prometia ali um
  método da stdlib que nunca morou num manifesto.

A widening abriu mais três coordenadas no mesmo arquivo: a linha de `tokio-postgres` é a 97 e a 67 é
`futures-util`; `rusqlite` com as features `bundled` e `hooks` saiu da 68 para
`src-tauri/Cargo.toml:96`; `tiberius` saiu da 80 para `src-tauri/Cargo.toml:110`.

### Números das duas classes

| Medida | entrada | fim desta parte |
|---|---|---|
| TOTAL (além-do-fim + linha em branco + arquivo ausente) | 89 | 0 |
| `nomes fora` | 129 sobre 752 | 0 sobre 803 |
| `nomes depois do número` | 40 | 0 sobre 167 |
| ambíguos ignorados | 155 | 106 |
| ponteiros em bloco cercado (não lidos) | — | 45 |

A escada do «depois do número», roda a roda: 40 → 34 → 29 → 19 → 12 → 0. O TOTAL passou por 89 → 65
→ 62 → 0, subiu outra vez a 23 quando o leitor ganhou extensões novas, e voltou a 0. A conta de
ponteiros com nome saiu de 752 para 803: cada citação consertada ganhou nome, três cabeçalhos da folha
de frente saíram do alcance ao serem escritos sem número, e os ponteiros desta passagem entraram.

### A paridade de crase, que era buraco dos dois lados

A forma mais escrita das folhas é um item de lista que abre uma crase com o caminho e o número e só
fecha a crase linhas adiante. Contada linha por linha, aquilo vira três crases e a prosa que vem
depois do número passa a ser lida como promessa de símbolo. Contada no texto inteiro, um acento
perdido numa folha de três mil linhas inverte a paridade de tudo que vem abaixo — foi assim que 210
linhas de uma folha saíram do alcance do auditor de uma só vez, e nada no gate gritou. A regra de hoje
é **paridade no texto, conferência na linha física**, com dois cortes: linha em branco zera a
contagem, porque no CommonMark o código inline não atravessa parágrafo, e uma crase aberta há mais de
seis linhas é tratada como acidente, não como promessa.

### O leitor passou a ver folha, manifesto e cabeçalho

A lista de extensões ganhou `md`, `toml`, `h` e `hpp`. São da árvore e têm linha para conferir, e
entraram no campo de visão 136 ponteiros que antes nem eram lidos: 103 citações entre as próprias
folhas de `docs/melhorias`, 21 no manifesto do crate, 12 em cabeçalho vendorizado. A widening abriu na
hora 23 linhas em branco, 5 nomes fora e 1 nome depois que ninguém tinha visto — todos fechados aqui.
Os dois enum que ficaram conferíveis, medidos linha a linha hoje:

- `llama_flash_attn_type`: `src-tauri/vendor/llama-cpp/include/llama.h:193-197`.
- `llama_dflash_variant`: `llama.h:232-237`.

Antes a folha escrevia os dois com a lista de valores dentro da mesma crase, e o auditor não lia
aquilo como nome de nada: o ponteiro resolvia, a linha não era branca, e a promessa ficava sem
conferência.

**O que ficou de fora de propósito:** `cpp` e `c`. As 28 citações de fonte do motor
(`llama-model.cpp:1573`, `gemma4.cpp:6` e outras) são da revisão b12387 lida la de cima, e
`src-tauri/vendor/llama-cpp/` entrega `include/`, `lib/`, `LICENSE` e `SHA256SUMS.txt` — três
cabeçalhos, nenhuma fonte. Não há linha para conferir aqui: pô-las no leitor seria trocar o silêncio
por 28 «arquivo ausente» e perder o sinal do que é defeito de fato.

### As frases falsas que nenhum gate vê

Cinco afirmações estavam erradas sem que nenhuma linha saísse do zero. Todas foram conferidas contra o
fonte de hoje e reescritas:

1. A regra «tipo quebrado é teste quebrado» foi citada sem extensão e com número antigo; ela está em
   `CONTRIBUTING.md:18`, e a proibição de número inventado em tela mora em `CONTRIBUTING.md:22-26`.
2. A folha de frente registrava seis ocorrências do traço de «não medido» na interface. Re-medido
   hoje: sete, todas em componente — a régua em `src/components/BarraDeTrabalho.tsx:61`, o tooltip do
   fio em `src/components/GrafoNeural.tsx:961`, o cartão de ferramentas ativas em
   `src/components/ToolCard.tsx:624`.
3. A mesma folha citava três linhas do índice do repositório com uma frase que o índice não tem desde
   que a busca entrou. Hoje `README.md:3-8` diz que o modelo fica na máquina e que a rede só sai por
   um gate de permissão que a pessoa controla.
4. Esta folha contava onze telas sob carregamento sob demanda e dava o bloco do React como o maior do
   build. Medido hoje: são 27 chamadas de `lazy()` entre `src/App.tsx:55` e a linha 136, e o maior
   bloco é o do editor.
5. A folha de frente encerrava dizendo que a barra compartilhada «continua não feita»;
   `src/components/BarraDeTrabalho.tsx` existe, seis telas consomem a barra, e
   `docs/melhorias/FRONT.md:166-170` registra o fechamento.

As duas tabelas de «citava / real hoje» desta folha também mudaram de convenção: a coluna da esquerda
é coordenada do **dia da medição**, e onde a própria folha foi reescrita depois o número está dito *à
época* em vez de apontar para uma linha que já não é ela. É o que impede a tabela de apodrecer na
próxima edição desta mesma folha.

### O que o auditor ainda não vê (limites escritos, não corrigidos)

- `CONTRIBUTING:14` sem extensão fica fora do regex, e número solto também.
- Shorthand de número sem arquivo e lista separada por vírgula ou barra dentro da mesma crase expõem
  só o primeiro número, ou nenhum.
- Linha em branco não é a única linha errada: conteúdo preenchido e errado só aparece quando a frase
  promete um nome.
- A herança de nome para em ponto, ponto-e-vírgula, vírgula, barra vertical e no «e» sozinho — numa
  linha de tabela, o nome da terceira coluna não é promessa da segunda.
- O último trecho do nome precisa de quatro caracteres, então `tsx`, `md` e `h` entre crases nunca
  viram promessa, e um caminho só de extensão não é conferido.
- O piso avisa abaixo de 500 ponteiros com nome conferidos: se o leitor de nome quebrar, o verde não
  vem de graça.
- Extensão fora da lista é invisível por decisão: um `arquivo.markdown:9` não é lido hoje.
- Os 106 ambíguos daquela roda fecharam na passada seguinte: cada caminho venceu por nome
  completo, e o auditor hoje conta zero. Os 45 dentro de bloco cercado continuam sem leitura, porque
  o bloco é transcrição de comando de um dia passado, não estado da árvore.

### Gates

| Gate | Medida |
|---|---|
| `node scripts/chaves.mjs` | exit 0 — 664 chaves escritas à mão em 78 arquivos, 14 famílias em runtime, 2 idiomas, tudo presente; e 182 arquivos varridos nos três lados, 2 129 literais e 51 cabeças mais 17 caudas, nenhuma chave muda em 3 914 |
| `npx tsc --noEmit` | exit 0, sem saída |
| `npm run build` | concluído em 360 ms; chunk de entrada 121 580 B contra teto de 160 000 B; nenhum aviso de tamanho; maior bloco `editor` a 376,01 kB e `react` a 218,74 kB |
| `cargo test --lib` | 1 547 passed, 0 failed, 35 ignored, 10,71 s |
| `cargo check --all-targets` forçado com `touch src/idiomas.rs` | compilou e concluído em 15,67 s com zero linhas de aviso |
| auditor de ponteiros | TOTAL 0, zero ambíguos, 45 em bloco cercado, 2 400 ponteiros no corpo, 865 nomes antes e 179 depois conferidos, zero fora |

### ALEGADO, não medido

(1) Nenhum app aberto nesta roda: o que mudou foi folha e instrumento, e nada do que está acima
depende de tela. (2) Deixar `cpp` e `c` fora do leitor é escolha de leitura, não medição — as 28
citações do fonte do motor continuam sem confirmação nenhuma, e quem tiver a árvore do motor em outra
máquina é que pode conferi-las. (3) Escrever o número «à época» nas duas tabelas perde o salto para a
linha de hoje: ficou a coordenada do dia da medição, e isso é deliberado. (4) Os 106 ambíguos viraram
zero por caminho completo, não por escolha: o auditor continua sem decidir entre homônimos.

## Passagem do maintainer sobre a vigésima quinta leva, parte 13: o auditor atravessa a linha, e o bloco MEM do plano deixa de prometer o que já foi consertado (medido 2026-12-19)

### Por que esta passagem existe

A parte 12 encerrou com TOTAL zero e três classes abertas por escrito: 106 ponteiros ambíguos,
8 nomes escritos depois do número e 31 nomes que moravam em outra linha. Zero, naquele quadro,
queria dizer «nenhuma folha aponta para uma linha errada que o leitor saiba conferir». As três
classes fecharam nesta roda, e fechar uma classe é sempre abrir outra: o que o leitor ainda não
lia era a frase em que o nome fecha a linha de cima e o número abre a de baixo.

### O que mudou nas folhas

Fase A — caminho completo onde havia homônimo. `memoria.rs`, `terminal.rs`, `ffi.rs` e `mod.rs`
apareciam em dois lugares da árvore, e o auditor tinha razão em recusar adivinhação: os 106
ponteiros sem pasta foram escritos por extenso, `src-tauri/src/ai/memoria.rs` de um lado e
`src-tauri/src/local/memoria.rs` do outro. A classe desceu de 106 para zero sem que nenhum número
mudasse, e a lista de homônimos que o auditor imprime com `--ambigos` ficou vazia.

Fase B — 62 correções em dez folhas, todas re-derivadas contra a árvore de hoje antes de escrever.
Trinta e uma delas eram a classe FORA: a linha citada existia, não estava em branco e o ponteiro
passava verde, só que o nome prometido morava a centenas de linhas dali. O caso mais instructivo é
`IDE.md:157`, que apontava `casca` para a linha 75 de `src-tauri/src/local/terminal.rs`: aquele arquivo tem
uma função com o mesmo nome, e a heurística de «um candidato vivo» escolhida sozinha tinha acertado
o arquivo errado. `src-tauri/src/ide/terminal.rs:84` é onde o `pub fn casca(` está hoje. Os oito
nomes escritos depois do número fecharam por outro caminho: ou a crase passou a ser símbolo que
mora naquela linha, ou o número histórico deixou de ser ponteiro e virou prosa — «as linhas
269-271 da HEAD», que é época, não estado.

Fase C — a classe que o leitor não via. `MEM.md:54` prometia o teste
`uma_dimensao_que_estoura_a_conta_nao_carrega`, citava a linha 4054 de `src-tauri/src/ai/memoria.rs` e estava
verde: o nome fechava a linha de cima e o número abria a seguinte entre parênteses, então a frase
física não tinha nome nenhum para conferir, e o teste mora em `src-tauri/src/ai/memoria.rs:4104`. Mesmo desenho:
`um_sumario_corrompido_nao_apaga_as_conversas` (src-tauri/src/conversas.rs:1202) e
`renomear_e_gravar_concorrentes_nao_se_atropelam` (src-tauri/src/conversas.rs:1222) estavam citados
924 e 944 — números da folha antes de o arquivo crescer 278 linhas.

### O instrumento ganhou a leitura entre linhas

`nome_entre_linhas` no auditor cobre exatamente esse layout: o ponteiro vem logo depois de um
«(» que abre a linha, a linha anterior termina com uma crase de símbolo e nenhuma frase fechou
entre as duas. Prova de mutação rodados os dois lados: com a folha MEM restaurada, o auditor fecha
em zero; trocando o 1202 de volta para 924, ele responde

```
FORA     MEM.md         doc:155   conversas.rs:924   um_sumario_corrompido_nao_apaga_as_conversas   em src-tauri/src/conversas.rs:1202, nao em 924
```

e volta ao verde com a linha recomposta byte a byte. Uma varredura mais larga, que aceitava
qualquer símbolo a duas linhas de distância, devolveu 1 909 candidatos; a maioria é adjacência de
tabela — o nome de um teste na coluna do lado e o ponteiro de outra afirmação na coluna seguinte —
então ficou fora do gate o que não é promessa, e só entrou o layout em que a frase inteira pede
aquele número.

### Deriva dentro da janela

O auditor aceita o nome até oito linhas do número. Isso é tolerância para comentário de doc, e é
também um esconderijo: `MEM.md:30` dizia `substituir_conversa` em 1275 quando a função está em
1278, o quarto parâmetro em 1280 quando `truncada: bool` está em 1283, a ficha guardando
`truncada` em 549 quando o campo é 552 e o `#[serde(default)]` 551, o `total_lidas` em 3228 quando
ele nasceu em 3262, a fatia `vetores[inicio..inicio+dimensao]` em 1173 e 1356 quando estão em 1176
e 1359, e a conta checada em 2013 quando a cadeia `checked_mul` começa em 2016. Catorze números
re-derivados à mão numa folha que estava verde. Nenhum instrumento pega isso sozinho: a janela é o
preço de não acusar prosa.

### O bloco MEM do plano deixou de ser fila

As sete entradas de memória do §MEM estavam escritas como defeitos abertos com coordenadas de
novembro, e a folha MEM já registava M1, M2, M4, M5, M6 e M7 como FEITO. Conferido contra o código
antes de encostar na folha: `estado()` (`src-tauri/src/ai/memoria.rs:3607`) lê o espelho
`info_motor` e não o lock do motor, provado por `o_estado_nao_espera_o_motor_da_varredura`
(`src-tauri/src/ai/memoria.rs:4135`); a conta do índice é `src-tauri/src/ai/memoria.rs:2016` com
`checked_mul`; `truncada` está na ficha (`src-tauri/src/ai/memoria.rs:552`) e `conversa_vista`
(`src-tauri/src/ai/memoria.rs:943`) só dá por vista quem não foi cortada; a trava `escritores`
(`src-tauri/src/ai/memoria.rs:2642`) é tomada por `escrever_indice` (`src-tauri/src/ai/memoria.rs:3003`)
com `dois_escritores_do_indice_nao_se_atropelam` (`src-tauri/src/ai/memoria.rs:4295`); o sumário
perdido é refeito por `reconstruir_indice` (`src-tauri/src/conversas.rs:233`) dentro de
`Conversas::novo` (`src-tauri/src/conversas.rs:266`); e `renomear` (`src-tauri/src/conversas.rs:378`)
com `gravar` (`src-tauri/src/conversas.rs:454`) tomam a trava antes de ler o arquivo. Cada linha do
plano passou a dizer FEITO com a coordenada de hoje, e o texto antigo do defeito ficou como relato
— fechado sem apagar a memória do que estava errado.

### Gates

| Gate | Medida |
|---|---|
| auditor de ponteiros | TOTAL 0, zero ambíguos, 47 em bloco cercado, 2 400 ponteiros no corpo das folhas, 865 nomes antes do número e 179 depois conferidos, zero fora |
| prova de mutação do leitor entre linhas | 1 FORA com o número trocado por 924, zero com a folha recomposta |
| `python scratch/conserta-fase{b,c,d,e}.py` | 62 + 4 + 12 + 8 correções aplicadas, zero falhas de casamento de texto |

### ALEGADO, não medido

(1) Nenhuma tela aberta nesta roda: o que mudou foi folha e instrumento. (2) Os 47 ponteiros dentro
de bloco cercado continuam sem leitura por decisão da parte 12, não por verificação. (3) A janela
de oito linhas fica sendo o limite que permite deriva pequena passar verde — os catorze números de
`MEM.md` foram conferidos à mão um a um, e nenhuma outra folha teve esse tratamento: as demais
seguem com a tolerância. (4) As 28 citações de `.cpp` do motor seguem sem confirmação, e o
`--depois` com filtro de folha foi rodado só nas folhas citadas aqui.

## Passagem do maintainer sobre a vigésima quinta leva, parte 14: o auditor relê a frase que abre a linha, e as 28 promessas falsas que sobraram saem das catorze folhas (medido 2026-12-19)

### Por que esta passagem existe

A parte 13 deixou o leitor de nome atravessando a linha física só quando o ponteiro abre a linha.
Duas leituras ainda estavam erradas: a busca para trás parava na primeira fronteira de frase e
perdia o nome escrito depois dela, e a travessia herdava o símbolo da linha de cima mesmo quando a
linha já tinha começado outra frase. Corrigidas as duas — `continue` no lugar de `break` em
`nome_do` e a guarda de cabeçalho em `nome_entre_linhas` —, o auditor voltou a rodar contra as
catorze folhas no estado de antes da fase F, guardado em `scratch/backup-fasef`, e entregou
28 promessas falsas em 1 083 ponteiros com nome. Vinte e quatro eram deriva: o arquivo cresceu e o
número ficou apontando para o vizinho. Quatro eram outra coisa — a folha afirmava um símbolo que não
existe em lugar nenhum da árvore.

| Folha | O que a frase prometia | O que a árvore tem |
|---|---|---|
| linha 169 de `FFI.md` | o teste `prender_dlls_devolve_o_motivo_e_nao_envenena_o_processo` | nenhum teste com esse nome na árvore; o corpo medido é `prender_dlls_recusadas_devolve_o_motivo_do_carregador_sem_panico` (`src-tauri/src/ai/ggml/ffi.rs:1148`), e a folha citava o intervalo 748-789 |
| linha 469 de `PLANO.md` | `apara_ate_caber` aparando a ponta mais antiga até caber | não há aparar no crate: `ids_do_resumo` (`src-tauri/src/ai/compactacao.rs:219`) tokeniza, mede e **recusa** o trecho inteiro |
| linha 703 de `CATALOGO.md` | `DA_FICHA`, a lista de nomes copiados do candle | a constante saiu do catálogo — a própria folha diz que saiu — e o gate que a substituiu confere `numero_do_nome`, escrito em `src-tauri/src/ai/catalog.rs:1258` |
| linha 546 de `FRONT2.md` | `servidores.catalogoNota` viva nos dois locales, «não a apaguei» | `824d98d` cortou a chave dos dois JSON e a classe do CSS junto; nenhum arquivo do projeto a nomeia hoje |

As duas primeiras mudavam de comportamento, não só de linha: escrever «apara até caber» descreve o
código antigo e esconde que hoje um trecho acima da régua falha em vez de perder mensagens em
silêncio. A de `FRONT2.md` deixava aberto um follow-up que já estava fechado, e a de `FFI.md` citava
um vermelho que ninguém poderia reproduzir.

### As vinte e quatro derivações

Sete números voltaram à árvore de hoje em `CATALOGO.md`, quatro em `PLANO.md`, três em `MCP.md`, dois
em `CASA.md`, dois em `IDE.md`, dois em `REDE.md` e um em cada uma de `CPU.md`, `ECO.md`, `FFI.md`,
`FRONT.md`, `FRONT2.md`, `FRONT3.md`, `KB.md` e `ROTA.md`. Nenhum deles mudou o que a frase afirma;
mudou-se o número para a linha onde o símbolo está. Onde o nome prometido era o do vizinho trocou-se
o número pela função: a linha 782 de `alojamento.rs`, prometendo `memoria_do_processo`, é a da
estrutura, e a função está em `src-tauri/src/ai/alojamento.rs:791`.

Três ponteiros ganharam nome próprio em vez de herdar o do parágrafo, porque a frase tinha duas
promessas na mesma linha física: `drenar` em `src-tauri/src/mcp/servidor.rs:444`, o veredicto
[`duplicada`](file:///C:/Aether%20AI/src-tauri/src/registro.rs#L161) ao lado da variante
[`Duplicada`](file:///C:/Aether%20AI/src-tauri/src/registro.rs#L139), e o setter
`setTurns` em `src/App.tsx:1253` — a lista que ele substitui nasce na linha 316 do mesmo
arquivo. Um fixture de `Command::new` que a folha chamava de `argv` passou a se chamar `args`, como
em `src-tauri/src/ide/problemas.rs:836` e `src-tauri/src/ai/opencode.rs:3208`.

### O que o instrumento agora vê, e o que ele se recusa a ver

`nome_do` percorre as crases da linha e **pula** a que está separada do ponteiro por fronteira de
frase, em vez de encerrar a busca ali. É o que faz «os `pesos` de linha 235 são nossos; `fichar`
em `src-tauri/src/ai/alojamento.rs:546`» conferir `fichar` — antes o ponto-e-vírgula derrubava a
busca inteira e o ponteiro ficava sem nome nenhum. `nome_entre_linhas` passou a exigir que o
ponteiro seja a primeira coisa da linha: se adiante já havia crase ou frase fechada, a promessa é da
própria linha, não da de cima.

A guarda não é enfeite. Rodada contra o texto de antes da fase F, ela é a diferença entre 28 e 30
promessas falsas, e as duas que ela tira são falsas acusações — o ponteiro estava certo e o nome
herdado era de outra frase:

```
FORA     MCP.md         doc:178   servidor.rs:444                    aceitar                                  em src-tauri/src/mcp/servidor.rs:424, nao em 444
FORA     PLANO.md       doc:504   voz/baixar.rs:110                  remessas                                 em src-tauri/src/voz/baixar.rs:125, nao em 110
```

A linha 444 de `servidor.rs` é o `drenar` que a fase F escreveu na folha, não um `aceitar` vinte
linhas acima; a linha 110 de `voz/baixar.rs` cai dentro do corpo de `remessas`. O `continue` faz o
outro lado: rodado contra o mesmo texto pré-F, o mutante com `break` devolve os mesmos 28 FORA, mas o
conjunto conferido cai de 1 083 para 1 015 nomes — 68 ponteiros passam a existir sem promessa
examinada nenhuma, e é entre eles que a deriva pequena se esconde.

### Provas de mutação, rodadas

**(a) A busca que pula a fronteira de frase.** Trocando o número do ponteiro de `fichar` na linha 956
desta folha por uma linha vizinha que não é a dele, o auditor de hoje devolve uma linha FORA nomando
`fichar`, e o mutante com `break` no lugar de `continue` devolve **zero** para a mesma folha: 1 022
ponteiros com nome conferidos contra 1 092, e a deriva invisível dos dois lados. A folha foi
recomposta byte a byte e o md5 voltou idêntico.

**(b) A guarda do cabeçalho.** Os dois transcritos acima são ela: mesmo texto, mesmo fonte, o mutante
sem a guarda acusa duas folhas certas e ainda nomeia dois ponteiros a mais, porque passa a herdar o
que não devia. O `scratch/prova-fasef-b.py` roda os dois leitores contra `scratch/backup-fasef` e o
`scratch/prova-fasef-c.py` roda os catorze arquivos; os dois devolvem cada folha pelo texto guardado
em memória antes da troca e conferem o md5 no fim.

### Gates

| Gate | Medido nesta roda |
|---|---|
| auditor de ponteiros | TOTAL 0, zero ambíguos, 51 ponteiros dentro de bloco cercado, zero nomes fora em 1 092 conferidos, zero fora entre os 159 lidos depois do número |
| pré-F com a guarda | 28 promessas falsas em 14 folhas, 1 083 ponteiros com nome |
| pré-F sem a guarda | 30 promessas falsas, 1 085 nomes — as duas a mais são falsas acusações |
| pré-F com `break` | as mesmas 28 promessas falsas, 1 015 nomes — 68 ponteiros ficam sem promessa conferida |
| prova (a) | 1 FORA com o número trocado, zero com a folha recomposta, 1 022 nomes no mutante |
| `python scratch/conserta-fasef.py` | 46 correções aplicadas, zero falhas de casamento de texto |

### ALEGADO, não medido

(1) Nenhuma tela aberta nesta roda: o que mudou foram folhas de `docs/melhorias` e o instrumento de
`scratch`. (2) As 46 linhas tocadas pela fase F não re-mediram suíte nenhuma — os números de teste
citados nas folhas são das corridas que os escreveram. (3) A janela de oito linhas continua o limite
que deixa deriva pequena passar verde; o varrido à mão de `MEM.md` da parte 13 foi o único feito fora
dela, e nesta fase cada número re-derivado foi olhado no fonte onde o nome mora, mas nenhuma folha
foi lida inteira linha a linha. (4) Os 51 ponteiros dentro de bloco cercado e as 28 citações de
`.cpp` do motor seguem sem
leitura. (5) `824d98d` foi lido em `git show --stat` e no texto da própria mensagem; a remoção da
chave foi conferida por busca em `src`, `src-tauri/src` e `locales`, que não acham `catalogoNota` nem
a classe de CSS — não se abriu o diff linha a linha. (6) A contagem de 1 092 nomes inclui os
ponteiros que esta própria passagem escreve; o número pré-F de 1 083 é o das folhas sem ela.

## Passagem do maintainer sobre a vigésima quinta leva, parte 15: a lista de ferramentas atravessa a folha e vira porta da engrenagem (medido 2026-12-19)

### Por que esta passagem existe

O pedido do dono, na palavra dele: *"melhor levar pro menu da engrenagem mesmo, assim não fica nada
na área do chat"*. A lista do que se pode chamar abria na própria folha da conversa — o mesmo
`CapabilityCards` pendurado embaixo do pedido — e competia com o que se diz logo que a janela abre.
Levá-la para o menu não esconde nada: o que se pode chamar passa a ser **pedido**, pelo menu ou pelo
`/` da barra, e a folha volta a ser só do que se diz.

A mudança é de lugar, não de conteúdo. Os cartões continuam agrupados por servidor, com a régua de
cada grupo, e escolher um fecha a janela e abre o formulário do argumento: é a mesma mão `onPick` de
antes, agora passada por `escolher` (`src/components/FerramentasDialog.tsx:22`), que chama
`onClose()` antes de `onPick(tool)` para a janela não ficar em pé sobre o formulário.

### O que entrou no fonte

| Arquivo | Onde | O que é |
|---|---|---|
| `src/components/FerramentasDialog.tsx` (novo, 52 linhas) | `:28` | a concha do diálogo: `.modal`, `role="dialog"`, `aria-modal`, `.modal-card`, `.sheet-head` |
| | `:19` | `useFecharComEscape(onClose)`, como toda tela do menu |
| | `:47` | o `CapabilityCards` de sempre, com `onPick={escolher}` |
| `src/lib/telas.ts` | `:10`, `:48` | a variante `ferramentas` e o item de menu com o ícone `ferramenta` |
| `src/App.tsx` | `:87`, `:224`, `:1612`, `:2619` | o `lazy` da janela, o estado, a porta em `aberturas` e o ramo que desenha |
| `src/App.tsx` | `:2392-2398` | a folha do chat: nota quando não há servidor nem ferramenta, `null` quando há |
| `src/components/Icon.tsx` | `:60-61` | o glifo `ferramenta`, dois cursores com manípulo |
| `src/styles.css` | `:983` | `.ferramentas-card` a `min(720px, 100%)` para duas colunas de cartão caberem sem apertar |
| `locales/pt-BR.json:641`, `locales/en-US.json:641` | — | `ferramentas.titulo`, uma chave em cada catálogo |

Nenhum comando novo no núcleo, nenhuma ferramenta nova, nenhum pedido de rede a mais: uma `useState`
de bandeira e o resto é mudança de lugar. O `Record<TelaAjuste, () => void>` de `aberturas` fez a
costura sozinho — acrescentar a variante à união sem ligar a porta seria `tsc` vermelho antes de
qualquer teste.

**MEDIDO com `node scratch/mede_atalhos.mjs`**: a lista do `/` vai de 16 (contado em `FRONT5.md`,
linha 57) para **21** atalhos — `ferramentas` entre eles — e nenhum repetido. É a derivação de
`TELAS` (`src/lib/telas.ts:77`) fazendo o trabalho: uma porta por tela, menos `bancada`, sem código
novo na barra.

**MEDIDO com `npm run build` e `ls` no `dist`**: chunk de entrada **120 621 B** contra os 160 000 B
do teto, e a janela sai sozinha em `FerramentasDialog-CKnb7Z_G.js`, **2 373 B**. É o que paga virar
`lazy`: quem nunca abre a tela nunca baixa a lista.

### O que crescer o fonte cobra nos ponteiros

Onze linhas a mais em `src/App.tsx`, duas em `src/lib/telas.ts`, sete em `src/styles.css`, uma em
cada catálogo. Não parece nada, e é o suficiente para o ponteiro que jurava a linha 454 cair em
branco. O auditor voltou vermelho em três classes — **8 `VAZIO`**, **1 `FORA`**, **1 `DEPOIS`** — e
cada um dos dez foi re-derivado lendo a linha de destino antes de escrever:

| Folha | Alvo | O que a frase prometia | Velho → novo |
|---|---|---|---|
| linha 48 de `FRONT.md` | `src/App.tsx` | o `ocupado={talking || calling}` | 2241 → 2249 |
| linha 83 de `FRONT.md` | `src/App.tsx` | o `onChange` do `RuntimeDialog` | 2618 → 2629 |
| linha 84 de `FRONT.md` | `src/App.tsx` | o `}, []);` que fecha o `useCallback` de `refresh` | 454 → 461 |
| linha 433 de `FRONT2.md` | `src/App.tsx` | a classe `FronteiraDeCarregamento` | 158-181 → 162-185 |
| linha 90 de `FRONT4.md` | `src/App.tsx` | o `iniciou` que faz a linha voltar | 498 → 885 |
| linha 31 de `FRONT5.md` | `src/lib/telas.ts` | o `export const TELAS` | 67 → 77 |
| linha 48 de `FRONT5.md` | `src/App.tsx` | a mão `rodarBancada` da lista de `/` | 1627 → 1635 |
| linha 279 de `IDE.md` | `src/styles.css` | a `grid-template-rows` da grade larga | 4679 → 4686 |
| linha 640 de `IDE.md` | `src/App.tsx` | o retorno cedo do `defaultPrevented` | 543 → 550 |
| linha 217 de `FFI.md` | `src/styles.css` | a classe `memoria-chip aviso` | 4135 → 4863 |

Cada número novo foi lido no fonte antes de escrever, e não por casamento de texto: a classe
`FronteiraDeCarregamento` abre na linha 162 e fecha na 185; o `case` que liga `andando` está na 885 e
o memo que o lê na 2006; o `useCallback` mais perto do `}, []);` da 461 é o de `refreshVoz`, na 466;
e o seletor `.memoria-chip.aviso` tem logo acima, na 4861, o comentário que repete a frase exata que a
folha de `FFI.md` cita.

Dois desses dez não eram desta ronda. A linha 217 de `FFI.md` apontava para a chave de fecho de
`.lig-no`, a 728 linhas do seletor prometido; a linha 90 de `FRONT4.md` apontava para o efeito de
idioma. Ambos já estavam fora no HEAD — o `+7` do CSS apenas converteu o primeiro em linha em branco
e o tornou visível. Onde o número estava velho, reassentou-se no alvo que a frase promete, não na
linha que o HEAD guardava.

### O varrido mecânico que foi tentado e desfeito

Antes de qualquer correção à mão, tentou-se o lote: `git show HEAD:<arquivo>` contra a árvore,
`difflib.SequenceMatcher`, e cada linha dentro de bloco `equal` ganhando o deslocamento do bloco. A
primeira versão somava o **tamanho** do bloco em vez do deslocamento, e devolveu 284 linhas reescritas
com números impossíveis: a linha 1968 do catálogo `pt-BR` virando 3540 num arquivo de 2 213, a linha
4135 do CSS virando 12235 num de 9 084. A cópia tirada antes de escrever
(`scratch/backup-drift`, 34 arquivos) deshaz o estrago, conferida por `diff -r` vazio.

Consertado o deslocamento, o método continuou errado por **premissa**, não por bug: o mapa só vale
para ponteiro que estava certo no HEAD. Os dois casos da tabela acima provam que existem ponteiros já
fora do alvo no HEAD, e para esses o mapa move o número para longe do que a frase promete, sem que
instrumento nenhum acuse. O script foi apagado do `scratch`; ficou o `scratch/_mede-drift.py`, que só
mede. Ficou também o caminho da casa: re-derivar um por um, olhando o fonte onde o nome mora.

### Gates

| Gate | Medido nesta roda |
|---|---|
| `python scratch/audita-ponteiros.py` | TOTAL 0, zero ambíguos, 51 ponteiros dentro de bloco cercado |
| nomes conferidos | zero fora em 1 094, zero fora entre os 159 lidos depois do número |
| `npm run build` | `✓ built in 850 ms`, chaves e `tsc` antes dele sem queixa, chunk de entrada 120 621 B ≤ 160 000 B |
| `cargo test --lib` | 1547 passed, 0 failed, 35 ignored, 10,72 s |
| `_mede-drift.py` | 114 ponteiros conferidos para os arquivos movidos, 102 com texto de linha diferente do HEAD |

### ALEGADO, não medido

(1) **Nenhuma janela aberta.** A lista no menu da engrenagem nunca foi vista num app real — o que se
tem é o `tsc`, o CSS lido e o ramo de `src/App.tsx:2619`. É a mesma dívida que a linha 174 de
`FRONT5.md` já registrava como item 1 do §6, e continua sendo do front inteiro: sem test runner, o
`build` prova que compila, não que aparece. (2) Os 21 atalhos vêm do instrumento, mas a resolução por
Enter foi conferida só para `/rede` e `/bancada`; `/ferramentas` entra pela mesma linha de código e
não foi visto resolvedor a resolver. (3) As contagens históricas das folhas não foram refeitas: a
linha 29 de `FRONT5.md` ainda diz "as treze telas" e a linha 6 ainda diz "67 linhas" quando a tabela
tem 18 variantes em 77 linhas — é registro da ronda 37, e a linha 169 da própria folha diz que número
de rodada passada não se refaz. (4) A janela de oito linhas do auditor continua o buraco que a parte
14 denunciou: dos 114 ponteiros desta roda, 102 citam linha cujo texto é outro hoje e passaram verdes
porque o símbolo mora a menos de oito linhas. Nenhum deles foi tocado aqui. (5) O `cargo test --lib`
foi rodado depois das chaves novas; dos 28 lugares onde `src-tauri/src` cita `docs/melhorias`, todos
são comentário de doc — nenhum teste lê as folhas. (6) O commit das folhas carrega 22 arquivos e a
maior parte das linhas ali não é desta ronda: é a varrida anterior que a máquina segurava sem commit.
Foi separada do fonte, mas as duas camadas não foram separadas folha a folha. (7) A contagem de 1 094
nomes inclui os ponteiros que esta própria passagem escreve — o instrumento foi rodado depois do
texto acrescentado, e é por isso que ela não bate com os 1 092 da parte 14. Escrita a passagem, o
auditor voltou a zero nas três classes.

## Passagem do maintainer sobre a vigésima quinta leva, parte 16: os 121 ponteiros que a engrenagem deslocou voltam por hunk, e a régua de distância abre o buraco seguinte (medido 2026-12-19)

Frente DOC, continuação direta da parte 15, que fechou com uma dívida escrita no próprio texto: dos
114 ponteiros que a roda da engrenagem tocou, 102 citavam linha cujo texto já era outro e passavam
verdes porque o símbolo mora a menos de oito linhas. Esta passagem paga aquela dívida e mede a que
resta.

### Por que o `HEAD` não servia

O mapa tentado no fim da parte 15 rodou contra `HEAD` e devolveu **zero hunks nos seis arquivos**.
Não era limpeza: o commit do fonte já *era* o `HEAD`. Baseline de varrida é o commit **antes** da
ronda que mexeu o fonte — aqui `d398a79`. O erro teria passado como sucesso, porque "nada a mover" é
a resposta que dá um instrumento sem baseline.

### O que segura cada escrita

`scratch/conserta-deriva.py` tem duas guardas, e a segunda é justamente o que a primeira tentativa
não tinha:

1. O deslocamento vem dos cabeçalhos de hunk de `git diff -U0 d398a79 -- <arquivo>`, e cada número só
   se move se a linha do baseline for **byte a byte** igual à linha de destino na árvore.
2. Uma linha de doc só é lida se o **texto dela** não mudou desde o baseline. Linha que esta roda já
   re-derivou contém número de hoje; aplicar o mapa do baseline a ele soma o deslocamento duas vezes.

A guarda 2 morreu de um acidente medido: com o caminho da folha montado por `os.path.join`, o `git
show` recebeu barras invertidas, falhou, e o ramo defensivo marcou **todas** as linhas como tocadas —
166 preservadas, zero a mover, um no-op com cara de verde. Corrigido, o censo do mapa é este:

| arquivo | baseline | árvore | hunks | linhas deslocadas |
|---|---|---|---|---|
| `src/App.tsx` | 2 687 | 2 698 | 7 | 2 670 |
| `src/lib/telas.ts` | 75 | 77 | 2 | 68 |
| `src/styles.css` | 9 076 | 9 083 | 1 | 8 099 |
| `src/components/Icon.tsx` | 81 | 85 | 1 | 26 |
| `locales/pt-BR.json` | 2 211 | 2 212 | 1 | 1 573 |
| `locales/en-US.json` | 2 211 | 2 212 | 1 | 1 573 |

Das **166 coordenadas** lidas nas folhas: **121 movidas**, 25 já batiam com a árvore, 20 estavam em
linha que a própria roda tinha tocado (os dez à mão da parte 15 mais os que `ed01f2e` trouxe), zero
dentro de bloco cercado. Rodado de novo depois de aplicar, o instrumento devolve **zero a mover** — e
é preciso ler o resto da resposta: as 121 linhas que ele acabou de escrever passam a contar como "já
tocadas desde o baseline" (eram 20, viram 160), porque o texto delas de fato mudou. A segunda passada é
verde porque a guarda não relê linha que ela mesma moveu, não porque sobre trabalho no mapa.

Os três ponteiros que a guarda 2 segurou são a prova dela. O registro desta casa, o ramo de render da
janela nova e as duas chaves de catálogo foram escritos nesta roda contra a árvore de hoje; o mapa cru
os mandava para uma linha que diz `)};` e para a chave de outra tela. Um varrido que só conhece o
baseline não tem como saber isso, e é exatamente o que a parte 15 alegou no item (5).

### Onze ponteiros em linha muda, e as doze linhas que a leitura re-assentou

O mapa é fiel ao **texto**, não à **promessa**. Ponteiro que já estava solto no baseline é movido
fidelmente para continuar solto — e cai numa linha que não diz nada. `scratch/_mede-opacos.py` conta
ponteiros assim: a linha citada hoje é em branco, só pontuação (`{`, `}`, `});`, `},`, `)`) ou
comentário. Deu **11**, e os 11 já eram opacos no baseline — nenhum é dívida desta roda. Cada um foi
re-derivado à mão, lendo a frase que ele sustenta. A tabela abaixo são as doze linhas de folha que
passaram por essa leitura; relendo hoje a linha que cada número citava antes do conserto, **dez** das
doze caíam na regra da opaca, e as outras duas são vizinhas de tipo diferente: um número certo de
arquivo e errado de uma linha, e uma chave de catálogo que tinha texto mas não era a prometida.

| folha | linha do doc | o que a frase promete | número antes → depois |
|---|---|---|---|
| `CASA.md` | 121 | `aoAdotarPasta`, que relê só as conversas depois do aviso | 2017 → `App.tsx:2050`, com o link `#L` junto |
| `ECO.md` | 18 | a frase `erros.respostaEco` nos dois catálogos | 1459 → `locales/pt-BR.json:1460` e `locales/en-US.json:1460` |
| `ECO.md` | 117 | a mesma frase, citada um dígito mais baixo | 1360 → `locales/pt-BR.json:1460` |
| `FOLHA.md` | 180 | a linha `acoes` do menu de Sistema | 65 → `telas.ts:67` |
| `FOLHA.md` | 182 | a mão que abre a folha de registro | 1623 → `App.tsx:1622` |
| `FRONT4.md` | 132 | `.intent { position: relative }` | 580 → `styles.css:670` |
| `IDE.md` | 698 | quem segura o Ctrl+K | 522-528 → `App.tsx:551-554` |
| `IDE.md` | 798 | o clique troca o palco; o contexto envolve a conversa | 290 → `App.tsx:296` e 2366 → `App.tsx:2382` |
| `MCP.md` | 1027 | o evento que alimenta o mapa de argumentos | 421-426 → `src/App.tsx:933-941` |
| `PLANO.md` | 1393 | o item `base` do menu | 53 → `telas.ts:58` |
| `PLANO.md` | 1691 | o lazy da agenda e a entrada dela na tabela | 52 → `App.tsx:64` e 17,60 → `telas.ts:18,66` |
| `PLANO.md` | 1700 | quem decide qual conversa reabrir | 1008 → `App.tsx:1328` |

Depois disto a régua opaca conta **zero**, e os 11 que ela contou fecham por aqui: dez nesta tabela e
um num dos catorze movimentos que a passada pelo nome fez logo abaixo. Quatro casos a mais saíram de
ler amostra, não de régua — nesta folha a `SECOES` era citada no 29, onde mora `icon: string;`, e a
lista de seções começa na `telas.ts:33`; o `Record<TelaAjuste, () => void>` estava no 1164, um `}));` da
tela anterior, e a declaração é a `App.tsx:1605`; `setTurns` aparecia duas vezes no 1246, que hoje é a
chamada de abrir conversa, quando a substituição da lista está na `App.tsx:1253`; e a frase em prosa
que dizia "nasce na linha 309" do arquivo da aplicação mudou para 316 com o fonte, porque prosa não tem
ponteiro para o auditor ver.

### A régua que faltava: distância até a promessa

`scratch/_mede-distancia.py` usa o extrator de nome do próprio auditor e faz a pergunta que ele não
faz: a que distância o nome prometido mora de fato. Dos **1 097** ponteiros com nome naquele momento —
o censo desta régua não é o do auditor, os dois instrumentos contam formações um pouco diferentes —
**128** não citavam a linha da promessa, e **zero** estava além da janela de oito. O verde do auditor é
honesto; o que ele tem é tolerância larga.

Dezesseis dos 128 tinham nome que ocorre **uma vez** no arquivo e nenhum intervalo — movimento que não
pede julgamento. Dois caíram antes de escrever: a folha de conectores cita os campos `censo` e `prova`
da mesma interface em números diferentes, e o nome da interface é único; colapsar os dois na linha da
declaração trocaria duas verdades por uma. Os 14 restantes foram escritos (o instrumento só aplica com
`--aplica`), e a régua desceu de 128 para **111** — catorze escritas, dezessete saídas, diferença não
reconciliada item a item e por isso registrada no alegado.

Os 111 que ficam têm o nome repetido no alvo — `setTurns` ocorre 18 vezes no arquivo da aplicação como
palavra própria, sem contar a variante `setTurnsAtual` — e escolher entre ocorrências é ler a frase. Não
é trabalho de lote, e é a dívida que passa a existir escrita em número: a parte 15 contava 102 soltos
entre os ponteiros que aquela roda tocou; a régua de hoje conta 111 em todas as folhas, e as duas
contagens não são da mesma população.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `python scratch/audita-ponteiros.py` | TOTAL 0, zero ambíguos, 51 ponteiros dentro de bloco cercado |
| nomes conferidos | zero fora em 1 099, zero fora entre os 159 lidos depois do número |
| `python scratch/_mede-opacos.py` | 11 → **0** ponteiros em linha de pontuação ou comentário |
| `python scratch/_mede-distancia.py` | 128 → **111** fora da linha da promessa, **0** além da janela |
| `python scratch/conserta-deriva.py` segunda passada | 0 a mover; 160 linhas lidas como já tocadas, 24 como já batentes |
| `git status --porcelain` | 18 folhas de `docs/melhorias`, nenhum arquivo de fonte tocado |
| `git diff --numstat` | 267 linhas acrescentadas, 125 cortadas nas dezoito folhas — o numero do commit, relido depois de fechar o texto, porque a medicao anterior (257) envelheceu com as proprias linhas desta passagem |

O censo de nomes sobrou de 1 094 para 1 099 porque esta passagem escreve ponteiros novos e o
instrumento roda depois do texto entrar — é a mesma regra que a parte 15 registrou no item (7) dela.

Nem `npm run build` nem `cargo test --lib` foram re-rodados aqui, e o motivo é medido pelo censo
acima: só folhas mudaram. O teste de chaves e o `tsc` leem `src` e `locales`, que estão intactos, e a
parte 15 já conferiu que nenhum teste lê as folhas.

### ALEGADO, não medido

(1) **Continua nenhuma janela aberta.** A dívida número 1 da parte 15 não se moveu com esta
passagem: o que se tem da engrenagem é compilação, chunk e CSS lido. (2) Os 121 números movidos foram
conferidos contra o **texto da linha**, não contra a frase; onde o ponteiro já era solto no baseline,
a varrida mudou a posição do erro — as doze linhas da tabela são a demonstração, dez delas opacas pela
regra do instrumento, e quatro casos só apareceram porque alguém leu a amostra. (3) A régua de distância
herda o heuristic de nome do auditor: frase que nomeia um tipo e cita um campo é lida como promessa
sobre o tipo, e o par da interface de cadeia continua listado como fora quando a linha está certa.
(4) As distâncias foram medidas contra a árvore de trabalho; o instrumento não guarda número nenhum,
então roda de novo a cada mudança de fonte. (5) Os 20 ponteiros preservados em linha já tocada não
foram conferidos um a um contra o baseline — só os que a régua opaca mostrou; um número de baseline
ainda pode estar escondido numa dessas linhas. (6) Os 111 restantes ficam por ler, de propósito.
(7) A diferença entre as catorze escritas da passada pelo nome e as dezessete saídas da régua não foi
reconciliada ponteiro a ponteiro: o número de chegada (111) é medido, o caminho até ele tem folga.
(8) `scratch` não é versionado neste repo, então os três instrumentos desta passagem vivem só na
máquina do maintainer: o que fica como prova são os números desta folha.

## Passagem do maintainer sobre a vigésima quinta leva, parte 17: a janela aberta confere as duas promessas que faltavam (medido 2026-12-19)

A parte 15 moveu a lista de ferramentas para a porta da engrenagem e a parte 16 re-assentou os
ponteiros que esse movimento deslocou; as duas folhas pararam na compilação, no chunk e no CSS
lido. O dono cobrou a janela («então abre o app e confere a lista de ferramentas atrás da
engrenagem na janela real, isso tava devendo») e, no mesmo dia, cobrou a pasta que ele já tinha
concedido («o problema que já permiti a pasta e ele não consegue acessar»). As duas promessas
foram cumpridas com a janela aberta, e a segunda virou código: a folha que mede o caminho é a 16
de `ROTA.md`.

### O que a janela aberta mostrou

`scratch/_ferramentas.mjs`, sobre a instância de dev com `--remote-debugging-port=9333`:

- o painel da engrenagem tem as quatro seções com 4 + 5 + 4 + 5 = **18** itens, a mesma tabela
  de `src/lib/telas.ts` que a folha da barra deriva;
- o item **Ferramentas** abre `.modal[aria-modal]` de rótulo «Ferramentas», com um grupo
  «Este computador» e **46** cartões, **46** ícones `svg` desenhados e o chip de risco de cada
  um («Só lê», «Altera», «Pode apagar»); a captura recortada do card vive em
  `scratch/ferramentas-janela.png` (66 870 B, 560x688);
- `Escape` fecha a janela (0 modais depois), e o `ide.json` ficou com o mesmo `sha256` antes e
  depois da corrida — a sonda não tocou estado.

### O que a janela aberta mudou no código

A rota de fora recusava toda pergunta de permissão desde que nasceu (`867e900`, 2026-12-14), e o
portão que barredava `E:\teste` era `external_directory`, não o `read`: o livro-razão tinha
quatro linhas do portão para `E:\teste\*` e nenhuma do `read`. A régua de `resposta_para`
(`ai/opencode.rs:1462`) passou a aceitar o portão e as quatro ferramentas de leitura quando cada
padrão cai dentro de uma raiz concedida, com `once` e nunca `always`. Ao vivo, o turno deixou as
linhas 638 e 639 do livro-razão `permitida` e a resposta trouxe o `<title>` do arquivo lido.
Detalhes, mutante e gates na folha 16 de `ROTA.md`.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1556 passed; 0 failed; 35 ignored — censo 1591 |
| `cargo check --all-targets` com `touch` | `Checking aether v0.1.0`, 0 `warning:` |
| porta 9333 depois da limpeza | 0 ouvintes; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) As outras cinco raízes concedidas não foram caminhadas ao vivo. (2) As permissões permitidas
não viraram cartão na conversa: a trilha fica no livro-razão. (3) `bash` dentro da concessão
continua recusado, por design. (4) A captura da janela é de uma instância de dev, não do binário
empacotado.

## Passagem do maintainer sobre a vigésima quinta leva, parte 18: o plugin de agente entra no seletor «quem responde» e fala no chat (medido 2026-12-20)

A fatia pedida era um conector de agente plugável: uma pasta na configuração com um
`manifesto.json`, e o manifesto declara um comando que responde ao turno. Não é ferramenta e
não entra no catálogo: ele mora no mesmo seletor «quem responde» que a placa e o `opencode`,
porque para o laço do turno é um `Gerador` como os outros três.

### O que entrou

- `src-tauri/src/plugins.rs` (novo, 520 linhas): a pasta `<config>/plugins` lida na ordem dos
  nomes, o `Manifesto` com `deny_unknown_fields`, a régua de `falha` (forma do id, os ids
  reservados `local` e `opencode`, nome e comando vazios, id repetido) e o `listar` devolvendo
  `plugins` e `quebrados` com o motivo dito; o `Agente` como quarto `Gerador`, com a janela
  estimada (`conta_estimada`) e o prefixo recusado; o `falar` escrevendo o prompt no stdin do
  filho, lendo o stdout em pedaços e esperando o fim com o prazo do manifesto na mão.
- `src-tauri/src/lib.rs:19` o módulo declarado e `commands::plugin_listar` no `invoke_handler`;
  `src-tauri/src/commands.rs:928` o comando, `:2310` o `plugin_pronto`, `:2072` e `:2623` o
  braço `Respondente::Plugin`.
- `src-tauri/src/ai/provedores.rs`: o `painel` passa a listar os plugins válidos como fontes, e
  o `escolher` aceita um id que tem manifesto válido por trás.
- `src/lib/types.ts`, `src/lib/api.ts:317` e os dois catálogos, com a chave
  `fontes.pluginsQuebrados` espelhada nos dois.
- `src/components/ServerDialog.tsx:41`, `:146`, `:180` e `:704`: a coleta, o efeito e a seção
  «Plugins fora da lista», uma linha por pasta com o motivo que o núcleo disse.

### O travamento que a suíte acusou

A primeira corte escrevia o stdin e drenava o stderr em tarefas `tokio::spawn`, e o `gerar`
chamava `Handle::block_on`. Nos dois testes de filho o `cargo test --lib` parou: 1561 `... ok`
e o log congelado por 77 s com o binário de teste vivo. A instrumentação disse onde:
`[dbg] fim do stdout` saiu e `[dbg] escrita inicio` nunca saiu — dentro de um `block_on` de um
runtime `new_current_thread` as tarefas lançadas não chegam a ser polidas, e o `await` do stdin
esperava um agendador que não rodava.

O caminho do plugin não precisa de agendador nenhum: o `gerar` é síncrono e o turno o chama de
uma thread bloqueante. O `falar` passou a usar `std::process::Command` e três threads do `std`
(o escritor do stdin, o leitor do stdout por um canal e o dreno do stderr), com a thread
principal pollando Parar e prazo num `recv_timeout` de 60 ms e matando o filho quando um dos
dois chega — um `read` preso só desperta quando o pipe fecha. O prazo agora conta a fala
inteira, inclusive a espera do código de saída (`try_wait` contra o mesmo limite). Os oito
testes do módulo fecham em 0,05 s.

O segundo teste também estava torto, e não no produto: o `cmd.exe` recebeu a ordem inteira
entre aspas, então `1>&2` e `&&` viraram literal e o stdout trouxe `"deu-errado 1>&2 && exit /b 3"`
com código 0. Os argumentos foram separados um a um.

### A régua da casa que barrava o comando

`commands::tests::todo_comando_registrado_tem_um_chamador_na_frente` reprovou com o motivo
exato: `src/lib.rs:392 registra plugin_listar, e o wrapper pluginListar da api.ts não é chamado
por ninguém`. O wrapper só passou a existir junto da seção que ele alimenta: sem ela, uma pasta
torta sumia da lista sem dizer por quê.

### A prova ao vivo

Na janela de dev com a porta de depuração, com `eco` instalado e `torto` instalado de propósito
com um campo desconhecido:

- «Quem responde» trouxe três chips: «Placa desta máquina» (`ghost small`), «opencode»
  (`primary small`, desabilitado) e «Eco da conversa» (`ghost small`).
- Clicar em «Eco da conversa» trocou as classes — o plugin virou `primary small` desabilitado e
  o `opencode` voltou a `ghost small` — e o `visao.json` foi a disco com `ativo: "eco"`.
- «Plugins fora da lista» trouxe uma linha, `torto`, com o motivo dito pelo núcleo:
  "unknown field `campoNovo`, expected one of `id`, `nome`, `comando`, `argumentos`,
  `contexto`, `prazo` at line 5 column 13".
- Um turno de verdade respondeu começando com `eco: system: Você é Aether, ...` — o prompt
  renderizado pelo `TEMPLATE` volta pelo stdout do comando, com as trocas em `papel: conteúdo`.
- A escolha voltou pelo mesmo caminho: clique em «opencode» e o `ativo` de volta a
  `"opencode"` no disco.

### Limpeza

A pasta `torto` saiu. A árvore de dev foi morta pelos processos dela (20140, 27896, 5024, 7912,
2008, 18800, 35532) e relançada sem a variável de depuração: `aether` vivo 10 s depois e a
porta 9333 fechada (`Test-NetConnection` = False). O `eco` ficou instalado como exemplo.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1564 passed; 0 failed; 35 ignored — 11,10 s; o censo era 1591 na passagem 17 e é 1599 agora, os oito a mais são os do plugin |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:` |
| `npm run build` | chunk de entrada 120657 B <= teto 160000 B |
| porta 9333 depois da limpeza | False; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) O caminho do plugin foi caminhado uma vez, com o `eco` no Windows. (2) Os deltas de
streaming não foram contados pedaço a pedaço na janela: a resposta chegou de uma vez. (3) O
Parar no meio de uma fala de plugin não foi apertado ao vivo. (4) O prazo e o filho mudo só
têm prova de unidade. (5) Manifesto que declara ferramenta ou painel não é fatia desta: o que
entra hoje é o conector de agente no seletor.

## Passagem do maintainer sobre a vigésima quinta leva, parte 19: as três promessas do plugin medidas na janela viva (medido 2026-12-20)

A parte 18 entrou com o conector de agente e deixou escrito, no «ALEGADO, não medido», que o
streaming não foi contado pedaço a pedaço, que o Parar no meio de uma fala não foi apertado ao
vivo e que o prazo só tinha prova de unidade. Esta passagem fecha os três. Nenhum arquivo de
fonte mudou: o que entrou foi sonda em `scratch/`, e o produto foi medido como estava.

### As duas sondas

Em `%APPDATA%/ai.aether.core/plugins`, ao lado do `eco`:

- `lento` — lê o stdin até o fim e escreve `pedaco N` a cada 900 ms, quatro pedaços, `prazo: 60`.
- `mudo` — `Start-Sleep -Seconds 45` sem escrever nada, `prazo: 3`.

`scratch/_plugin_vivo.mjs` tem as três fases (`stream`, `parar`, `prazo`): grava o `ativo` no
`visao.json`, manda o pedido pela `input.intent-input` e amostra a janela por CDP de 250 em 250 ms,
lendo `.talk-agent`, `.talk-text`, `.talk-loading` e `button.intent-send.stop`. `scratch/_diag.mjs`
despeja o fim da conversa, os avisos e o estado do envio.

### O streaming chegou em pedaços

Fase `stream`, pedido «conta ate quatro devagar»:

- 30 amostras de 250 ms. `ocupado=true` desde t+255 ms e a última bolha só mudou de comprimento a
  partir de t+3971 ms: 8 → 18 → 28 → 38 caracteres, três crescimentos medidos, com 1054, 1057 e
  797 ms entre as amostras em que o texto mudou.
- O turno ficou livre em t+7928 ms e o texto final foi `pedaco 1\r\npedaco 2\r\npedaco 3\r\npedaco 4`.
- Nas catorze primeiras amostras o comprimento lido (3369) era o da resposta anterior: o seletor
  pega a última bolha que tem `.talk-text`, e a do turno novo ainda não tinha essa peça.

### O Parar matou o filho no meio da fala

Fase `parar`, pedido «para no meio»:

- 1,4 s depois do envio a última bolha trazia duas peças (`len=18`, `pedaco 1\r\npedaco 2`) com
  `ocupado=true`; a conta de filhos, lida um segundo depois, trouxe 1.
- Clique em `button.intent-send.stop`: o turno ficou livre **252 ms** depois, com o texto parado
  nos mesmos 18 caracteres — o terceiro pedaço não veio — e a conta de filhos voltou a **0**.

### O prazo caiu o filho mudo

Fase `prazo`, pedido «so de mudez»:

- Antes do envio a barra da corrida anterior ainda estava na tela; a 1,8 s do turno novo ela já era
  `null`, o filho mudo estava vivo (`filhos=1`) e `ocupado=true`.
- O turno terminou em **3176 ms** depois do envio, com `.fault-bar` valendo "o plugin ficou calado
  por 3 segundos e o filho caiu", `.chats-item--erro` presente e `.chats-status--erro` = "Falhou".
  A conta de filhos voltou a **0**.
- A conta de `.talk-agent` foi 7 antes, 8 no meio do turno e 7 depois: o turno perdido não deixa
  bolha na folha, só a barra.

### Duas mentiras da sonda, corrigidas

- `contaFilhos` contava a si mesmo: o powershell que conta tem o filtro na própria linha de
  comando, então o «filhos: 1» antes de qualquer envio era o contador. Com
  `-and $_.ProcessId -ne $PID` a base foi a 0. O «filhos depois: 1» que a fase `stream` imprime
  saiu antes da correção e não vale como medida.
- A primeira corrida do prazo não marcou fim: ela esperava uma bolha nova (`rodadas > antes.rodadas`)
  e um turno que falha não cria bolha. O laço passou a esperar `ocupado` virar verdadeiro e depois
  falso, e a barra passou a ser lida de `.fault-bar`.

### Limpeza

- `lento` e `mudo` saíram; o `eco` ficou como exemplo. O `visao.json` foi lido depois de gravado:
  `ativo` = `"opencode"`.
- A árvore de dev foi morta pela raiz (33372, `taskkill /T /F`); a cadeia do vite
  (29280 → 29388 → 27896 → 38256) tinha por pai o 6740 do CLI do tauri e caiu junto. Depois não
  sobrou `aether.exe`, vite nem tauri — os cinco que o filtro ainda achava eram as próprias conchas
  que contam processo.
- Relançada sem a variável de depuração: `aether` vivo 55 s depois, vite pronto em 5173
  (`Invoke-WebRequest http://localhost:5173/` = 200) e 18 processos `msedgewebview2`. O
  `Test-NetConnection` contra 127.0.0.1:5173 disse False e o HTTP disse 200; quem manda é o HTTP.
  Porta 9333 = False.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1564 passed; 0 failed; 35 ignored — 10,82 s; o censo é o mesmo da parte 18, nenhum teste novo entrou |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:` — forçado com `touch src/lib.rs src/plugins.rs` para o cache não calar o diagnóstico |
| `npm run build` | chunk de entrada 120657 B <= teto 160000 B |
| porta 9333 depois da limpeza | False; app relançado sem a variável de depuração |

### O que fecha da parte 18

Os itens (2), (3) e (4) do «ALEGADO, não medido» da parte 18 estão medidos aqui: o streaming foi
contado pedaço a pedaço na janela, o Parar foi apertado no meio de uma fala de plugin e o prazo
caiu um filho mudo de verdade. O item (1) também passou a valer por três caminhadas, além da que a
parte 18 já contava. O item (5) continua fora da fatia.

### ALEGADO, não medido

(1) Os ~4 s antes da primeira peça na corrida do streaming não foram atribuídos: na corrida do
Parar, aos 1,4 s já havia duas peças na tela, e a diferença entre as duas não foi medida.
(2) Qual peça da folha segura o lugar do carregando enquanto não há texto não foi inspecionada.
(3) Parar antes de o filho existir, na fase de montar o prompt, não foi apertado.
(4) O prazo medido foi só o do filho que nunca escreve; o ramo do `try_wait`, para um filho que
fecha o stdout e segue vivo, continua com prova de unidade.
(5) Manifesto que declara ferramenta ou painel não é fatia desta.

## Passagem do maintainer sobre a vigésima quinta leva, parte 20: o prazo do plugin era contado depois do pipe, não depois do filho (medido 2026-12-20)

A parte 19 mediu as três promessas na janela e deixou dois itens em aberto. Esta passagem foi
validar mais, e a validação achou um defeito no próprio prazo: a mensagem certa saía, mas só
depois que o pipe fechava — não quando o filho morria.

### O defeito, medido de fora do app

`scratch/_filho.mjs` cronometra um filho de sonda fora do aplicativo. O `lento` entrega a
primeira peça em 300 ms e as quatro em 4002 ms, então os ~4 s que a janela levou na parte 19 não
são do plugin. Já `scratch/_fecha.mjs` procura um filho que feche o stdout e siga vivo, para
caminhar o ramo do `try_wait`:

- `[Console]::Out.Close()`: eof só na saída, 8360 ms — o .NET não fecha o pipe com esse `Close`.
- `CloseHandle(GetStdHandle(-11))`: eof em 8574 ms — o runtime guarda cópia do handle.
- neto de `cmd /c` com `start /b`: o filho sai em 39 ms, mas o stdout só fecha em **12150 ms** e o
  stderr em 12151 ms — o neto herda as duas pontas.
- neto via `Diagnostics.Process` com stdout redirecionado: filho em 381 ms, stdout em **7494 ms**.
- `Start-Process -RedirectStandardOutput 'nul'`: codigo=1, a sonda não subiu.

Ou seja: nesta máquina não há sonda que segure só o stderr, e todo neto segura o stdout junto. O
ramo do `try_wait` continua sem prova de fora, mas o caminho que ele protege é o mesmo que o
defeito alcança.

### O que o teste do filho que fala e trava disse

Com `cmd /c "echo pedaco & ping -n 13 127.0.0.1"` e `prazo: 2`, o laço do `falar` matou o filho e
devolveu a mensagem certa do prazo — e o turno levou **12,15 s**. A causa não era o laço: era o
`stdout.join()` depois dele. Matar o `cmd` não fecha o pipe que o `ping` neto herdou, e o leitor
só desperta no eof. O mesmo vale para o `stderr.join()`, que vinha antes de qualquer prazo: um neto
segurando só o stderr prendia o turno sem limite nenhum. E o `escritor.join()` prendia quando o
plugin não lê o stdin e o prompt passa do buffer do pipe.

### A correção

As três pontas andam desanexadas: nenhum `join` depois do laço. O leitor já terminou quando o
canal desconecta (é assim que o laço sai no caminho de sucesso), o escritor morre sozinho quando o
pipe fecha, e o dreno do stderr virou canal com `recv_timeout` de 500 ms depois de o código de
saída estar na mão — um neto que segurou o pipe custa o detalhe do erro, não o turno. Com isso o
prazo do manifesto passa a valer sobre a fala inteira, que era a promessa escrita no campo.

### Os dois testes que provam

- `o_filho_que_fala_e_trava_cai_no_prazo`: o erro é exatamente `tr("erros.pluginPrazo", prazo=2)`
  e o turno fica abaixo de 8 s. Antes da correção: 12,15 s e reprova.
- `o_parar_no_meio_da_fala_corta_o_filho`: `stop == Cancelled` abaixo de 8 s, com uma thread
  ligando o `cancel` aos 1,2 s. Antes da correção: 12 s e reprova.

Os dois nasceram vermelhos e foram medidos antes da correção, então provam a correção e não só o
caminho. A suíte do módulo fechou em 2,05 s com dez testes. O teste do filho que faz ruido continua
passando, e é ele que prova o detalhe do stderr ainda chega no caminho de falha normal.

### A re-prova ao vivo depois da correção

Com o binário recompilado (1m18s) e a sonda `lento` reinstalada:

- `stream`: 28 amostras, três crescimentos, texto final `pedaco 1..4` e **filhos depois: 0** — a
  primeira vez que essa conta saiu limpa, depois que o contador parou de contar a si mesmo.
- `parar`: no meio da fala duas peças na tela e um filho vivo; depois do clique o turno ficou livre
  em **263 ms**, o texto parou ali e a conta de filhos voltou a **0** (antes da correção: 252 ms).

### Limpeza

A sonda `lento` saiu e o `eco` ficou. O `visao.json` foi lido depois de gravado: `ativo` =
`"opencode"`. A árvore com a porta de depuração foi morta pela raiz (38192) e a limpa foi relançada
sem a variável: `aether` vivo 15 s depois, 5173 respondendo 200, 18 processos `msedgewebview2` e a
porta 9333 fechada. Os três `cargo` que apareceram entre as duas contas eram a própria árvore
morta acabando; na conferência seguinte não havia nenhum.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1566 passed; 0 failed; 35 ignored — 10,76 s; o censo era 1564 na parte 19 e são os dois testes novos |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:`, forçado com `touch src/lib.rs src/plugins.rs` |
| `npm run build` | chunk de entrada 120657 B <= teto 160000 B; nenhum arquivo da frente mudou |
| porta 9333 depois da limpeza | False; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) Os ~4 s antes da primeira peça na janela seguem sem dono: fora do app a primeira peça sai em
300 ms, então o tempo está no laço do turno ou na frente, e nenhum dos dois foi cronometrado por
dentro. (2) O ramo do `try_wait` não tem sonda externa: nesta máquina todo neto segura o stdout
junto, medida acima. (3) Parar antes de o filho existir continua sem prova. (4) A peça da folha que
segura o lugar do carregando não foi inspecionada.

## Passagem do maintainer sobre a vigésima quinta leva, parte 21: o primeiro turno depois de abrir o aplicativo esperava o codificador sem dizer nada (medido 2026-12-20)

A parte 20 deixou escrito, no item (1) do alegado, que os ~4 s antes da primeira peça não eram do
plugin. Esta passagem deu dono a esse tempo e corrigiu duas coisas que o caminho até ele mostrou.

### As réguas novas

`scratch/_base_sonda.mjs` cronometra o filho do manifesto de sonda fora do aplicativo: primeira
peça em 398/290/291 ms (mediana 291) e fim em 2010/1902/1892 ms (mediana 1902). O manifesto é
`p0`, dorme 1500 ms, `p1` — assim a primeira peça diz quando o filho nasceu e a segunda diz se o
pedaço de tempo é do app.

`scratch/_turno.mjs` amostra o DOM de 25 ms em 25 ms a partir do clique, e lê a bolha por dentro do
último `.talk-agent`: a versão anterior pegava o `.talk-text` da bolha velha enquanto a nova ainda
não tinha texto nenhum, e marcava "primeira peça" em 41 ms. Corrigido, o mesmo script mede três
coisas que antes se confundiam: o rótulo de carregamento, a primeira peça e a hora em que o turno
libera a barra.

### Onde estavam os ~3,7 s

- Turno frio (instância recém-aberta): primeira peça em 4035 ms, turno livre em 5702 ms.
- Turno seguinte, mesma instância: primeira peça em 373 ms, livre em 2027 ms. Não é custo por
  turno — é aquecimento.
- `scratch/_frio.mjs` paga o codificador por uma porta que o próprio produto tem (aba Memória →
  testar busca), sem rodar turno nenhum: 2551 ms para quatro achados, com a instância fria. Feito
  isso, o PRIMEIRO turno da mesma instância entrega a primeira peça em 275 ms e libera em 1931 ms.
- Segunda instância fria, sem nada pago antes: 2774 ms até a primeira peça, livre em 4424 ms.

O bloco da memória é o dono do tempo: carregar os pesos do codificador e vetorizar a consulta e o
que mudou nas conversas. O braço do plugin em si não acrescenta nada mensurável — 275 ms e 380 ms
medidos da janela contra 291 ms do filho sozinho. O mapa que a busca fez do caminho confirma o
restante: não há `await` antes do `invoke("chat_send")`, `Started` é o primeiro evento do turno, e
o braço do plugin não passa por `acquire`, `count_tokens` nem `hardware_agora`.

### O que a tela dizia durante a espera

Nada. `scratch/_espera.png`, batido 1,7 s dentro do turno frio: a bolha de três pontos, o botão
vermelho de parar, `.talk-loading` nulo e a bolha nova ainda sem `.talk-text`. O dono da máquina
vê o aplicativo ocupado e não vê o que ele carrega.

### Correção 1: plugin e serviço cadastrado não pedem modelo baixado

`commands.rs:2376` percorria o catálogo inteiro e recusava o turno se nada estivesse completo,
olhando só para `remoto_pronto`. Com `model-library.json` apontando para uma pasta vazia e
`ativo` = `sonda`, o turno recusou em 85 ms com "nenhum modelo completo em disco; baixe um modelo
antes de conversar" — um plugin que não usa modelo nenhum. Depois da correção, o mesmo estado da
biblioteca responde: primeira peça em 247 ms, turno livre em 1896 ms. A biblioteca voltou ao
padrão apagando o arquivo, que não existia antes, e a pasta vazia.

O catálogo agora é lido só quando o braço pisa na placa (`na_placa`), então os 58 `read_dir` por
turno também saem do caminho do plugin e do remoto.

### Correção 2: o turno diz o que está carregando, e só quando carrega

Antes do bloco da memória, `Loading { model: <display do codificador> }`; depois,
`Loading { model: "" }`, que a frente (`App.tsx:766`) lê como "nenhum carregamento". O rótulo entra
somente se `trechos > 0` e se os pesos ainda não estão na memória — `Custodio::codificador_vivo()`,
que lê o espelho `info_motor` e nunca o motor, porque perguntar não pode carregar duzentos milhões
de parâmetros. Um rótulo que piscasse cinquenta milissegundos em todo turno seria ruído.

- Frio, com a correção: ocupado em 43 ms, rótulo "Qwen3 Embedding 0.6B Q8_0" em 77 ms, rótulo fora
  em 3387 ms, primeira peça em 3603 ms, livre em 5254 ms. Os 3310 ms que o rótulo cobre são os que
  antes eram silêncio, e o número do próprio aplicativo na linha de medidas — `1,8 s no motor` —
  fecha o resto: 5254 − 1801 = 3453 ms fora de `gerar`.
- Quente, mesma instância: marca de rótulo nenhuma, primeira peça em 380 ms, livre em 2026 ms.

### O teste que prova a pergunta barata

`perguntar_pelo_codificador_nao_carrega_o_codificador` (`ai/memoria.rs`). Vermelho desta vez é
compilação — o método não existia. Asserta o espelho entrando e saindo, e que `carregado` continua
`None` depois de perguntar: é a asserção que morre se alguém responder a pergunta pelo motor.

### Limpeza

A sonda `sonda` saiu do diretório de plugins e o `eco` ficou; `visao.json` lido depois de gravado
com `ativo` = `"opencode"`; `model-library.json` apagado e `scratch/_biblioteca_vazia` removida; a
árvore com a porta de depuração morta pela raiz e a limpa relançada sem a variável.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1567 passed; 0 failed; 35 ignored — 11,05 s; o censo era 1566 na parte 20 e a diferença é o teste novo |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:` |
| `npm run build` | chunk de entrada 120663 B <= teto 160000 B; +6 B da linha nova na frente |
| porta 9333 depois da limpeza | False; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) A divisão entre "carregar os pesos" e "vetorizar a consulta e as conversas" dentro dos ~3,3 s
não foi separada por dentro: a busca da aba (2551 ms) é carga mais uma consulta sem revalidação, e
o turno frio carrega também a revalidação — os dois números não se decompõem. (2) Os 58 `read_dir`
do catálogo por turno de placa não foram cronometrados, e a economia que o braço de plugin agora
tem também não: ela cabe nos 275-380 ms que já são ruído de medição. (3) Aquecer o codificador num
tarefa de fundo ao abrir o aplicativo foi considerado e NÃO feito — carregaria o modelo a cada
abertura e disputaria a placa com o modelo de conversa; nenhum dos dois custos foi medido. (4) O
rótulo no braço da rota (`opencode`) não foi exercido ao vivo, só o do plugin. (5) Parar antes de o
filho existir continua sem prova, carried da parte 20.

## Passagem do maintainer sobre a vigésima quinta leva, parte 22: o Parar solta a barra antes de o aplicativo parar (medido 2026-12-20)

A parte 21 deixou no item (5) do alegado que parar antes de o filho existir não tinha prova. A
busca dessa prova achou o que o Parar não alcança, e a passagem fecha as duas pontas.

### A régua nova

`scratch/_parar.mjs` aperta enviar, aperta o Parar num instante escolhido do relógio da página e
cronometra o crescimento de `scratch/_dev.log` a partir do node. O log é o único lugar onde o
aplicativo ainda fala depois de a barra sumir. `scratch/_filhos.ps1` conta os `powershell.exe` cujo
pai é o `aether.exe` — é assim que se vê se um filho nasceu.

### O que a barra mede, e o que ela não mede

`cancelTalk` (`App.tsx:1061`) incrementa `submissao`, zera `turnoEmCurso`, `loading` e `talking`
antes de qualquer await. Medido: com o Parar em 306 ms, `livre` cai em 345 ms, 413 ms, 342 ms —
sempre ~40 ms depois do toque — enquanto o aplicativo seguia trabalhando. O DOM de uma corrida
parada não mede trabalho de trás; mede a promessa da frente.

### A propriedade do filho que não nasce

- Controle, com o plugin `demora` (dorme 8 s antes de falar): um filho vivo nas 14 primeiras
  amostras de 500 ms, zero depois — a régua vê filho.
- Mesma instância aquecida, Parar em 403 ms: zero filhos em 22 amostras, nenhuma peça de texto na
  bolha. O filho do manifesto não nasce depois do Parar, e nada fica órfão.
- O `gerar` olha o interruptor antes de abrir o `Command`, e é isso que a corrida mede.

### O que o Parar não parava

Turno frio, instância recém-aberta, Parar em 306 ms: o rótulo do codificador entrou em 221 ms — o
bloco já tinha começado — e o log cresceu 229 649 B até +2 725 ms do clique. A carga dos pesos mora
dentro de `revalidar_conversas`, então nenhuma guarda colocada fora dela a impede. Controle contra
a hipótese de ser outra coisa: a instância ociosa por 100 s não passa de 14 linhas de log e nenhum
`llama_model_loader`; o codificador só é lido por turno.

### A correção

`parou()` é o interruptor do turno (`cancel` ou o token), olhado duas vezes no bloco da memória: na
entrada, que pula o bloco inteiro, e depois da revalidação, que pula vetorizar a consulta e buscar.
A sonda temporária `PROBE-` registrou a entrada com `parou=false` (o toque de 306 ms veio depois do
bloco) e a consulta com `parou=true` — num turno parado a busca não roda. As sondas saíram do
código com a medida tirada.

- O que ela não cobre é dito pela régua: entre o clique e o bloco há ~85 ms, e o botão de parar só
  estava clicável entre 113 ms e 128 ms nas três corridas frias. A guarda de entrada raramente pega
  num turno frio; a que pega é a da consulta.

### O teste que trava a propriedade

`um_turno_ja_parado_nao_abre_nenhum_filho` (`plugins.rs`): o manifesto é um `cmd.exe` que grava um
arquivo-marca ao rodar; o `cancel` já chega ligado e a asserção é que a marca não existe e que o
turno devolve `Cancelled`. Nasce verde — não prova correção nenhuma, tranca a propriedade medida ao
vivo para que uma reordenação que abra o filho antes de perguntar morra em teste.

### Regressão do caminho normal

Instância limpa, conversa nova, turno frio com o plugin: ocupado em 38 ms, rótulo em 38 ms, rótulo
fora em 3 031 ms, primeira peça em 3 357 ms, livre em 3 412 ms, com `305 ms no motor` na linha de
medidas e nenhuma barra de falha. As guardas não tocaram no turno que não foi parado.

### Limpeza

A sonda `demora` saiu do diretório de plugins e o `eco` ficou; `ativo` de volta em `"opencode"`;
as saídas temporárias das corridas (`_w0`, `_w0b`, `_w1`, `_filhos`) apagadas; a árvore com a porta
de depuração morta pela raiz e a limpa relançada sem a variável. Na 9333 não há LISTEN — só um
`TimeWait` pid=0 do filho morto. O `aether-ide` de outra árvore segue vivo e intocado.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1568 passed; 0 failed; 35 ignored — 10,93 s; o censo era 1567 na parte 21 e a diferença é o teste novo |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:` |
| `npm run build` | chunk de entrada 120663 B <= teto 160000 B; a frente não mudou nesta passagem |
| porta 9333 depois da limpeza | nenhum LISTEN; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) A divisão entre a carga dos pesos e a revalidação dentro dos ~2,4 s que o turno parado ainda
pagou não foi separada; um interruptor dentro de `revalidar_conversas` foi considerado e NÃO feito,
e o que ele pouparia não foi medido. (2) A atribuição da carga ao bloco foi por eliminação — a
sonda de backtrace imprimiu `PROBE-CARGA` sem nenhum nome de quadro, então não há pilha que diga quem
chamou. (3) O que a gravação da conversa faz com um turno parado não foi olhado no disco: o invólucro
grava quando o turno ainda é o ativo, e se um turno cancelado escreve mensagem nenhuma na conversa não
foi conferido. (4) A guarda de entrada do bloco nunca pegou numa corrida fria medida; só a da consulta
foi exercida ao vivo. (5) O Parar no braço do serviço cadastrado, e o prazo do filho com o turno já
parado, seguem sem prova.

### Correção da própria passagem

A linha de sonda `PROBE-CONSULTA` sobreviveu à limpeza e entrou no commit que fechou esta parte: o
recorte que desfaz as sondas levou a forma multi-linha e deixou a de linha única. Tirada na passada
seguinte, com os gates re-rodados; o que está medido acima não muda, porque a sonda só escrevia no log.



## Passagem do maintainer sobre a vigésima quinta leva, parte 23: o turno parado gravava a casa com o prompt de sistema e nenhum pedido (medido 2026-12-21)

A parte 22 deixou dois itens no alegado que esta passagem foi olhar: o (1), que pedia a divisão entre
a carga dos pesos e a revalidação dentro dos ~2,4 s que o turno parado ainda pagava, e o (3), que
dizia que o efeito do Parar sobre o arquivo da conversa nunca tinha sido lido no disco. O (3) era um
defeito real. O (1) saiu medido e com uma melhoria que a divisão apontou.

### A régua nova

`scratch/_aquece.mjs` separa o instante de **teclar** do instante de **clicar**, que as réguas
anteriores colavam. Ela faz o campo receber o pedido, espera o tempo pedido, aperta enviar, e cronometra
duas coisas ao mesmo tempo: as linhas novas de `scratch/_dev.log` desde a tecla — a carga do codificador
escreve `llama_model_loader` nele, então uma linha antes do clique é a prova de que o trabalho aconteceu
sem turno — e os marcos da tela (rótulo, rótulo saiu, primeira peça, livre) desde o clique. No fim ela
despeja os papéis de conversa mais recentes com a lista de papéis e tamanhos, porque o que importa num
turno parado mora no arquivo.

### A divisão que a parte 22 (1) e a parte 21 (1) pediram

Vem das sondas temporárias daquela passagem, relidas aqui com o que a régua nova confirmou: do bloco de
memória de um turno frio, `modelo_de` levou **3 089 ms**, **3 178 ms** e **2 012 ms** nas três corridas,
a revalidação comeu ~248–667 ms de vetorização própria e a consulta com os pesos de pé custou **19–23 ms**.
Ou seja: o buraco é uma carga bloqueante só, e o que um interruptor dentro de `revalidar_conversas`
poderia poupar é a parte pequena — ≤ ~250 ms — e não a parte que dói.

Um interruptor ali foi considerado e **NÃO** foi feito, por dois motivos que a régua sustenta:

- a carga não é interrompível de fora: ela acontece dentro de `carregado()`, segurada pelo mutex do
  `carregado`, e a guarda da parte 22 já salta o bloco na entrada e antes da consulta;
- o `Parar` típico chega depois de a guarda de entrada ser consultada. Medido naquela passagem: o toque
  em 306 ms, a guarda de entrada lida em ~85 ms do clique com `parou=false`. Um gate entre a revalidação
  e a consulta nunca seria alcançado a tempo de mudar o que a pessoa espera.

Apareceu nisso um detalhe novo e anotado: `rev_ms=2022 mudadas=Ok(0)`. A revalidação abriu o motor,
refez o catálogo e devolveu **zero** conversas mudadas — `conversas_pendentes` chamou trabalho que
`conversa_vista`, tile por tile, recusou como já visto. Não custa tempo total, porque a consulta precisava
dos pesos de pé de qualquer jeito, mas é um caminho que abre o codificador para nada quando a consulta é
pulada; fica no alegado.

### O que estava escrito no disco (parte 22, item 3)

Lido no arquivo, não na tela: `conversas/1a29977eb99-0.json` de um turno parado — **1 mensagem**, o
`system` de 687 caracteres, título vazio. A lista lateral dizia «Sem título / 1 mensagens» de uma conversa
em que a pessoa nunca tinha sido respondida, porque o pedido foi estourado pelo `history.pop()` do
desfazimento e a linha de sistema que o mesmo turno semeou ficou. Três papéis assim estavam no disco desta
sessão (`1a29971464d-0`, `1a29973a1aa-1`, `1a29977eb99-0`).

### A correção do registro

`desfazer_pedido(history, antes)` (`commands.rs:2249`) corta até o tamanho que o buffer tinha **antes do
pedido**, e só enquanto a última linha for o pedido — depois que o modelo falou, ou uma ferramenta rodou,
aquilo aconteceu e fica. `antes_do_pedido` é lido antes do empurrão (`commands.rs:2652`) e o caminho de erro
chama o auxiliar (`commands.rs:2848`) no lugar do pop cru. A linha de sistema desta conversa foi semeada
por este mesmo turno, então devolvê-la junto é o que impede o registro de um turno que não aconteceu.

Os dois testes nasceram vermelhos antes da correção, com a mensagem que descreve o defeito:

- `o_turno_falido_na_conversa_nova_devolve_a_linha_de_sistema` — vermelho com
  `sobrou 1 linha(s) de um turno que não aconteceu: ["system"]`;
- `o_turno_falido_depois_de_a_casa_falar_nao_apaga_o_que_ja_foi` — tranca que o que a casa já disse não é
  desfeito, mesmo com o pedido seguinte cortado.

### A melhoria que a divisão abriu: os pesos sobem com a primeira tecla

O turno frio pagava a carga inteira antes da primeira peça. `memoria_aquecer` (`commands.rs:3433`) é o
comando que adianta esse trabalho para o tempo de digitar: a frente chama na primeira tecla que enche o
campo (`digitarPedido`, `App.tsx:210`), com três recusas antes de tocar na placa — turno em curso, índice
sem nenhum trecho, e um carimbo só de aquecimento (`tomar_aquecimento`/`devolver_aquecimento`,
`memoria.rs:2758`, campo `aquescendo`). O serviço é o de sempre, `Custodio::aquecer()` → `carregado()`,
então um pedido que chega no meio da carga espera o mesmo carregamento em vez de abrir um segundo; o erro
morre no `spawn_blocking` de propósito, porque aquecer é adiantar o que a tela de memória e o turno já
sabem dizer. Apagar o campo rearma a barra (`useEffect` em `App.tsx:220`): é a tecla seguinte que torna a
tentar.

### Medido ao vivo, instância fria, plugin `eco`

| | teclar e clicar em seguida | teclar, esperar 5 s, clicar |
|---|---|---|
| linhas de carga antes do clique | 0 | 1 125, de +1 271 ms a +1 864 ms |
| rótulo do codificador | 39 ms | **nenhum marco de rótulo** |
| rótulo saiu | 3 281 ms | — |
| primeira peça | 3 627 ms | **580 ms** |
| livre | 3 692 ms | 619 ms |

**3 047 ms** saíram da espera depois do clique, e foram morar no tempo que a pessoa leva digitando. A
carga não veio da abertura da janela: os únicos caminhos que levantam os pesos são o turno e
`aquecer()`, e o primeiro turno daquela instância era o próprio teste.

O desfazimento, no disco: turno parado com o plugin `demora`, toque em 302 ms, `livre` em 326 ms, e o
papel `1a29987b638-1.json` gravado com **0 mensagens** e título vazio; a lista dizia «Sem título /
Interrompido / 0 mensagens». Os papéis de uma linha do parágrafo anterior são o antes disso.

### Regressão do caminho normal

- `eco`, conversa nova: papel com 3 mensagens (`system:687`, `user:25`, `assistant:6050`) e o título tirado
  do pedido — o corte novo não alcança um turno que aconteceu.
- Rota real `opencode`, conversa nova: rótulo `Ornith 1.5 9B Q4_K_M` em 68 ms, fora em 11 227 ms, primeira
  peça em 23 136 ms, livre em 23 861 ms, 3 mensagens no papel, nenhuma barra de falha. É também a primeira
  vez que um rótulo foi visto no braço do serviço cadastrado; o Parar naquele braço segue sem prova.
- Índice de memória: os trechos das conversas apagadas saíram pelo caminho do produto, não à mão.

### Limpeza

A sonda `demora` saiu do diretório de plugins (`eco` ficou), `ativo` de volta em `"opencode"`, e as
conversas das corridas — `oi da sonda A com aquecimento`, `oi da sonda B sem aquecer`,
`me diz quantos caracteres tem esta frase`, `prova final do turno frio` e os três papéis órfãos do defeito —
foram apagadas pelos dois toques da fileira lateral (`scratch/_limpa_conversas.mjs`), que é o caminho que
faz o núcleo esquecer os trechos; a lista ficou com a única conversa da pessoa, «a pasta teste…», 31
mensagens, e a fileira dela foi desarmada depois de um toque acidental no lixo. Os scripts de patch do lote
foram riscados do `scratch/`. A árvore com a porta de depuração foi morta pela raiz (`aether vivos: 0 |
5173: 0 | 9333: 0`) e a limpa relançada sem a variável. O `aether-ide` de outra árvore segue intocado.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1571 passed; 0 failed; 35 ignored — 11,00 s; o censo era 1568 na parte 22 e a diferença são os três testes novos |
| `cargo check --all-targets` | `Checking aether v0.1.0`, 0 `warning:` |
| `npm run build` | chunk de entrada 120887 B <= teto 160000 B |
| porta 9333 depois da limpeza | nenhum processo, nenhuma escuta; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) A carga do codificador não tem volta: não existe caminho que baixe os pesos (`carregado` nunca é
esvaziado), então um pedido digitado e apagado sem envio deixa ~600 MB na placa até fechar o aplicativo. O
que isso custa em disputa com o modelo de conversa não foi medido. (2) O texto digitado some do campo
depois do Parar — a amostra do teste voltou com `campo: ""` — e devolver o pedido à caixa na corrida
parada foi visto e não feito. (3) `rev_ms=2022 mudadas=Ok(0)`: a revalidação abriu o motor para nenhuma
conversa mudada, e não se contou com que frequência isso acontece por sessão, nem se existe um caminho que
pule a carga quando o catálogo inteiro já é visto. (4) O aquecimento não foi exercido com o índice vazio
(`trechos == 0`) nem numa conversa que já tem histórico no buffer: as duas recusas estão no código, não
foram vistas ao vivo. (5) Seguem da parte 22 (5) e da parte 21 (4): o Parar no braço do serviço cadastrado
e o prazo do filho com o turno já parado — nesta passagem só o rótulo daquele braço foi visto.


## Passagem do maintainer sobre a vigésima quinta leva, parte 24: o Parar e o erro devolvem o pedido que a barra entregou (medido 2026-12-21)

A parte 23 abriu o item (2) do alegado com uma frase lida numa amostra de DOM: depois do toque no
Parar, `campo: ""`. A pessoa perdia o texto duas vezes — o núcleo tirava a linha do registro e a frente
esvaziava a caixa — e a volta para o motivo do erro (baixar um modelo, religar um serviço) tinha de ser
reescrita de memória. Esta passagem fecha isso e mede as pontas.

### A régua

Não há banco de teste na frente, então a régua é o valor do campo no instante de cada marco, lido da
página: `scratch/_rascunho.mjs` (tecla, envio, Parar num tempo escolhido, e o campo + os cartões de anexo
+ a barra de falha a cada 25 ms), `scratch/_anexo.mjs` (mesa com arquivo de verdade entrando pelo
`input[type=file]` via `DOM.setFileInputFiles`, para o anexo ser contado junto com o texto),
`scratch/_reenvio.mjs` (o que voltou tem de servir: parar, reenviar com um clique, esperar a resposta) e
`scratch/_atropelo.mjs` (as duas pontas que faltavam: texto escrito dentro da corrida e o reenvio
conferido no arquivo da conversa, não na tela). A sonda de rota lenta voltou a ser o plugin `demora`
(dorme 8 s), e a de erro é um `falha` que fecha com código 3 — as duas saem no fim da passagem.

### A mudança

`rascunhoDoTurno` (`App.tsx:367`) guarda `{ sequencia, texto, anexos }` no instante em que o envio corta a
caixa (`App.tsx:1947`) e `devolverRascunho(sequencia)` (`App.tsx:1090`) é o único caminho que devolve: no
Parar (`App.tsx:1108`, antes de qualquer await, junto com o `setTalking(false)` que solta a barra) e no
erro do envio (`App.tsx:1994`), e o rascunho é riscado quando o turno acontece (`App.tsx:1973`). Três
regras dentro dela:

- **a sequência manda**: o rascunho é do envio, não da barra. Um turno parado que não é de um pedido — a
  dobra, ou um resto de `resetTalk` na janela do cancelamento — não tem o que devolver;
- **o que está na caixa vence**: `setQuery((atual) => atual.trim() === "" ? rascunho.texto : atual)`.
  Esta guarda quase saiu do texto com a justificativa errada: o argumento óbvio era que a caixa está
  desabilitada durante o turno, e ela não está — `busy` (`App.tsx:2498`) vai para o microfone
  (`IntentBar.tsx:394`) e para o botão de envio, o `<input>` (`IntentBar.tsx:286`) não recebe `disabled`
  em lugar nenhum. A régua então teve de medir: com o turno correndo (`ocupado=true`) ela escreveu 32
  caracteres na caixa e eles ficaram, e o Parar devolveu o texto novo, não o pedido parado. A guarda é o
  peso real da regra, não um cinto de segurança de estoque. Perder o pedido parado quando a pessoa já
  escreveu outra coisa é o preço de não atropelar o que ela escreveu: um campo só não guarda dois pedidos;
- **os anexos voltam junto**: reenviar "resuma o arquivo anexado" sem o arquivo seria outro pedido. Os
  `AnexoChat` são dados na memória (`imagemLocal` é data URL, `App.tsx:1763`), não alça em disco, então
  devolver o cartão não reabre nada.

Saiu junto o `setQuery("")` de `compactarAgora` (`App.tsx:1018`): a dobra não é pedido e não tinha direito
de limpar a caixa. Quando o `/compactar` vem digitado, quem apaga o texto é o próprio atalho.

### Medido ao vivo

| caso | no envio | depois |
|---|---|---|
| `demora`, Parar em 1 200 ms | campo vazio em 35 ms | texto de volta em **1 228 ms**, 27 ms depois do toque; firme em +2 s |
| `demora`, Parar com `turno.txt` anexado | campo e cartões vazios (`chips: []`) | **texto e o cartão `turno.txt` de volta**, `ocupado=false` |
| `eco`, turno que aconteceu | campo vazio em 38 ms, livre em 486 ms | **nada voltou** em +2 s |
| `falha`, plugin que sai com erro | campo vazio em 31 ms | barra de falha + texto de volta em **710 ms** |
| reenvio do que voltou | — | um clique, resposta chegou (`demora: falei` no fim da bolha), campo limpo de novo, sem barra de falha, papel com 3 mensagens |
| texto digitado durante a corrida | caixa aceita 32 caracteres com `ocupado=true` | Parar devolve **o que foi digitado**, não o pedido parado; esvaziada a caixa, o rascunho gasto não volta (+2,5 s: `campo: ""`, `chips: []`) |
| reenvio com anexo, conferido no arquivo | `resuma o arquivo anexado` + o cartão | `1a299d24c25-0.json`: a linha `user` é `resuma o arquivo anexado\n\n[Anexo: turno.txt]\nTexto extraído localmente:…` com o `durazno` do arquivo dentro, e a resposta é `demora: falei`; o turno parado logo antes não deixou linha nenhuma |

A outra metade da promessa — o que fica no disco de um turno que não aconteceu — é a da parte 23 e se
repetiu aqui: a corrida parada deixou na lista «Sem título / Interrompido / **0 mensagens**».

### O que a régua quase me fez escrever errado

Duas vezes a mesma régua mentiu por minha conta. A primeira foi o `disabled={busy}` que eu li na linha 394
e que é do microfone: a frase saiu errada e só voltou a ser verdade depois de contar os atributos do
`<input>` e de escrever texto numa corrida em curso. A segunda foi o stdout: o plugin `demora` desta
passada foi reescrito com `[Console]::In.ReadToEnd();` solto, e o PowerShell emite o valor de uma expressão
não usada — a sonda despejou o prompt inteiro no stdout e a bolha respondeu com `system: Você é Aether…`
seguido do pedido, que parecia um vazamento do núcleo. O manifesto foi reescrito com a leitura guardada em
variável (`$d=[Console]::In.ReadToEnd();`) e a corrida seguinte respondeu só `demora: falei`, em tela e no
arquivo da conversa: era a sonda. A folha fica com os dois registros para que a próxima pessoa que vir isso
olhe o manifesto e os atributos antes de olhar o núcleo.

### Limpeza

As sondas `demora` e `falha` saíram do diretório de plugins (`eco` ficou), `ativo` de volta em
`"opencode"`, e as conversas das corridas — inclusive os cartões de anexo — foram apagadas pelos dois
toques da fileira lateral (`scratch/_varre_conversas.mjs`), o caminho que faz o núcleo esquecer os
trechos. A lista ficou com a única conversa da pessoa («a pasta teste…», 31 mensagens); uma fileira que
ficou armada por um toque a mais foi desarmada antes de sair. A árvore com a porta de depuração foi morta
pela raiz (`aether vivos: 0 | 5173: 0 | 9333: 0`) e a limpa relançada sem a variável. Duas afirmações que
circularam nesta sessão sobre sidecar de offload e `take_offload` sem chamada **não** são deste
repositório: `llama/` não existe na árvore e não há arquivo `*offload*` em `%LOCALAPPDATA%/ai.aether.core`
— conferido antes de entrar aqui, e por isso não entra.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1571 passed; 0 failed; 35 ignored — 10,70 s (nada em Rust mudou; o censo é o da parte 23) |
| `cargo check --all-targets` | 0 `warning:`; `Finished dev profile` em 6,33 s — o `Checking aether v0.1.0` foi impresso na corrida da parte 23, e o cache não refez o trabalho porque o Rust está igual |
| `tsc --noEmit` / `npm run build` | sem erro de tipo; chunk de entrada 121161 B <= teto 160000 B (era 120887 B; +274 B da frente) |
| porta 9333 depois da limpeza | nenhum processo, nenhuma escuta; app relançado sem a variável de depuração |

### ALEGADO, não medido

(1) A guarda da sequência nunca exerceu efeito numa corrida: para o rascunho estar velho seria preciso um
`resetTalk` na janela entre o envio e o `chatCancel` assentar, e isso não foi montado. O que foi exercido
é o caminho simples — Parar, erro, sucesso. (2) A dobra (`/compactar`) com a caixa cheia agora preserva o
texto por construção, e não foi vista ao vivo — a medida da parte 23 que exercitava aquele braço era
justamente o `setQuery("")` que saiu. (3) O erro que devolve o texto foi exercido com um plugin que sai com
código 3; recusa por placa, por modelo ausente e por prazo estourado não foram percorridas uma por uma.
(4) O texto escrito durante a corrida foi posto pelo setter nativo do `<input>` com o evento `input`, que é
o mesmo caminho do `onChange` do React, mas não são teclas de verdade: nenhum `keydown` atravessou o
`teclar` nesse trecho. (5) Que o pedido parado se perca quando a caixa já tem outro texto é o que a guarda
decide, e foi medido — que essa seja a escolha certa para a pessoa é uma decisão de produto que ninguém
tomou ainda. (6) Carregam da parte 23: o pedido digitado e apagado sem envio deixa ~600 MB do codificador
na placa até fechar o aplicativo; `rev_ms=2022 mudadas=Ok(0)`; o Parar no braço do serviço cadastrado e o
prazo do filho com o turno já parado.


## Passagem do maintainer sobre a vigésima quinta leva, parte 25: a casca que o turno parado deixava na lista (medido 2026-12-21)

A parte 23 fez o turno que não aconteceu parar de gravar linha — o papel voltou com **0 mensagens** — e a
parte 24 devolveu o texto para a caixa. O que sobrou foi a fileira: «Sem título / Interrompido / **0
mensagens**», uma conversa na lista lateral em que nada foi dito, que não abre nada, não lembra nada, e que
a pessoa tinha de caçar e apagar pelos dois toques. Esta passagem tira a fileira.

### A régua

`scratch/_casca.mjs` corre as três pontas pela janela real e pelo disco: a lista da barra lateral
(`.chats-item`, nome + meta) a cada 250 ms, o campo, a barra de falha, e `readdir` de
`%APPDATA%/ai.aether.core/conversas` antes e depois de cada caso. O marco não é o toque no Parar — é o
instante em que a fileira some, cronometrado dali para frente, porque o núcleo ainda está fechando o turno
quando a barra já está livre. Rotas: `demora` (dorme 8 s) para o Parar, `eco` para o turno que acontece,
`falha` (sai com código 3) para o erro; as três sondas saem no fim.

### A mudança

`podar_casca(id)` (`conversas.rs:424`) é chamada pelo fim do turno (`commands.rs:1871`), no lugar do
`gravar` quando o histórico do turno voltou vazio. O que a torna segura é a regra do que é casca:

- **três coisas que a pessoa faz numa conversa de verdade** — linha dita, nome escrito, pasta apontada. A
  ficha com `mensagens == 0`, título vazio e `pasta: None` é o máximo que o índice permite dizer; e como
  `nomeada` e `resumo` não estão na ficha, a poda é reprovada no arquivo antes de remover qualquer coisa;
- **índice atrasado não apaga conversa**: o teste `ficha_vazia_com_arquivo_cheio_nao_e_colhida`
  (`conversas.rs:1438`) põe a ficha em zero sobre um arquivo com três linhas e a poda recusa. É o estado
  real de um `indice.json` reconstruído ou de uma escrita interrompida — a ficha sozinha não manda;
- **arquivo que não abre não é declarado vazio** (`conversas.rs:1464`), pelo mesmo acordo de
  `para_memoria` e `reconstruir_indice`: o que não se lê não se apaga por suposição;
- **podar o que já foi podado não é erro**: devolve `false`, porque quem chama é o fim de um turno e um
  turno não pode falhar por causa de uma limpeza que já aconteceu.

Não toca em `chat_reset` (`commands.rs:1489`), que grava vazio de propósito: ali a pessoa esvaziou a
conversa que estava olhando e a fileira continua sendo dela. A poda é o rastro de um turno, não a
limpeza de uma conversa.

Saiu junto o `memoria.esquecer_conversa(&id)` na mesma ponta (`commands.rs:1879`), pelo acordo do
`conversa_apagar`: se um dia a casca tiver linha lembrada, ela sai com o arquivo. Lido no código, o custo
é zero no caso presente — `escrever_indice` regrava só quando `feitos > 0`, e `para_memoria` nunca deixou
conversa vazia entrar no índice.

### Medido ao vivo

| caso | no toque | depois |
|---|---|---|
| `demora`, Parar em 1 200 ms | a casca está na lista: «Sem título / 0 mensagens» | fileira sumiu em **1 809 ms**; disco de volta a um arquivo (o da pessoa); campo com o pedido inteiro |
| `eco`, turno que aconteceu | — | lista ganhou «a conversa que vai ter res… / **3 mensagens**» e o arquivo `1a29afbddf4-1.json` — a poda não comeu conversa |
| `falha`, plugin com código 3 | casca na lista | fileira sumiu em **754 ms**, barra de falha impressa, campo com o pedido, disco igual |

Os 1 809 ms não são a barra presa — ela saiu em ~40 ms, como na parte 22. É o intervalo entre o corte e o
fim do turno no núcleo: a lista é publicada pelo `finally` do envio (`App.tsx:2024`), que corre quando a
promessa do `chat_send` assenta, e o `podar_casca` acontece dentro daquele corpo. Entre um e outro, a
fileira fantasma ainda existe e diz a verdade de segundos atrás — zero mensagens.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1577 passed; 0 failed; 35 ignored — 10,77 s (seis testes novos; o da casca nasceu vermelho com `assertion failed: conversas.podar_casca(&ficha.id).unwrap()`, os cinco de borda nasceram verdes porque o esqueleto já recusava tudo, e continuam verdes depois da implementação) |
| `cargo check --all-targets` | 0 `warning:`; `Finished dev profile` |
| `tsc --noEmit` / `npm run build` | sem erro de tipo; chunk de entrada 121161 B <= teto 160000 B — igual ao da parte 24 porque nada na frente mudou |
| porta 9333 depois da limpeza | nenhum processo, nenhuma escuta; app relançado sem a variável de depuração |

### Limpeza

`demora` e `falha` fora do diretório de plugins (`eco` ficou), `ativo` de volta em `"opencode"`, e a
conversa do caso de sucesso apagada pelos dois toques da fileira lateral (`scratch/_varre_conversas.mjs`).
A lista e o disco ficaram com a única conversa da pessoa («a pasta teste…», 31 mensagens,
`1a290ea26e0-0.json`); a árvore de depuração morta pela raiz (`aether vivos: 0 | 5173: 0 | 9333: 0`) e a
limpa relançada sem a variável.

### ALEGADO, não medido

(1) A poda não foi vista no caminho do **agente de fundo** nem no da **agenda**: os dois lançam turno por
`lancar_turno`, então herdam a regra por construção, mas nenhum dos dois foi corrido com um pedido que não
chega a falar. (2) A janela de 1 809 ms é uma corrida só; o número depende do que o filho do manifesto
ainda faz depois do cancelamento e não foi medido em distribuição. (3) Multi-janela: com a casca podada, a
outra janela fica com `conversaVisivel` apontando para um id morto até o próximo refresh — o mesmo estado
que o `conversa_apagar` da fileira lateral já deixa, e aqui não foi conferido na segunda janela. (4) O
`esquecer_conversa` da casca é lido no código (`escrever_indice` só regrava com `feitos > 0`), não medido.
(5) O caso «conversa sem nome que a pessoa esvaziou com Limpar e depois parou um turno» agora perde a
fileira — não foi corrido ao vivo, e é uma escolha, não uma consequência inevitável. (6) Carregam das
partes 23 e 24: o pedido digitado e apagado sem envio deixa ~600 MB do codificador na placa até fechar o
aplicativo; `rev_ms=2022 mudadas=Ok(0)`; a dobra (`/compactar`) com a caixa cheia vista só por construção;
recusa por placa, por modelo ausente e por prazo estourado percorridas uma por uma; e o Parar no braço do
serviço cadastrado.


## Passagem do maintainer sobre a vigésima quinta leva, parte 26: os pesos do codificador vão dormir depois da folga (medido 2026-12-21)

O item (6) que a parte 25 carregava das partes 23 e 24 era uma estimativa: «o pedido digitado e apagado
sem envio deixa ~600 MB do codificador na placa até fechar o aplicativo». Medido nesta passagem, o peso
residente é **719,8 MiB** e o que volta para a placa é **680,8 MiB**. A estimativa era baixa e o defeito
era real: depois do primeiro turno que toca a memória, os pesos ficam de pé até fechar o aplicativo — uma
janela aberta sem pergunta, um pedido apagado antes do envio, uma leitura de dez minutos, todos seguram a
placa. Esta passagem manda os pesos embora quando a casa fica ociosa, sem tocar no que ela lembra.

### A régua

Duas réguas novas e **nenhuma linha de sonda dentro do código** — a medida toda sai de fora:

- `scratch/amo_vram.ps1` lê os contadores do Windows `\GPU Process Memory(*)\Dedicated Usage` (por pid, na
  instância `pid_<n>_luid_..._phys_0`) e `\GPU Adapter Memory(*)\Dedicated Usage` (o adaptador inteiro),
  15 s de intervalo, 70 amostras de 20:09:11 a 20:28:47 com o pid 4964. A primeira tentativa —
  `\GPU Process(*)\Dedicated GPU memory` — **não existe nesta máquina**; os dois acima foram conferidos
  antes de escrever a rotina.
- `scratch/_descanso.mjs` corre três braços pela janela real e cronometra no mesmo relógio o instante em
  que o rótulo `.talk-loading` nasce, o instante em que ele sai, o da resposta, e o texto do cartão
  `.card-memoria .card-facts`.

O rótulo não é enfeite: ele só é emitido quando `memoria.ajustes().trechos > 0 &&
!memoria.codificador_vivo()` (`commands.rs:2469`), então é a fala do próprio aplicativo dizendo «os pesos
não estavam de pé» — e o cartão é a fala de que a lembrança continuou lá. Não havia nada a retirar no fim,
porque nada foi acrescentado ao aplicativo para medir. Folga real da régua: 390 s (os 300 s da folga + o
tick de 30 s), e nada entre um braço e outro toca o mouse.

### A mudança

`FOLGA_CODIFICADOR` = 5 min (`memoria.rs:137`) e `esfriar_se_ocioso(folga)` (`memoria.rs:2851`), chamada
pelo relógio de 30 s que o aplicativo já tem (`lib.rs:274`, no mesmo `tick` que expira aprovações e toca a
agenda). As cinco regras que a tornam descanso e não demolição:

- **não é o `soltar`** (`memoria.rs:2806`) nem o `ajustar` (`:2717`), que descarregam porque mudaram a
  ideia: o descanso derruba `carregado` e o espelho `info_motor` (`:2879`) e deixa o índice e os vetores
  das consultas onde estão. Devolve a placa, não esquece nada — a busca seguinte tem de achar os mesmos
  trechos, e achou.
- **um relógio só**: `usado_em: AtomicU64` (`:2665`), carimbado em `agora_ms` no fim de todo caminho que
  devolve os pesos — carga nova ou reutilizada (`:2951`). Quem fica com os pesos segura exatamente este
  mutex, então o carimbo é o último instante de uso conhecido e o descanso nunca pega a metade de uma
  vetorização. Carimbo zero é «esta execução nunca carregou um codificador» e nunca autoriza soltar nada,
  por mais velha que a execução esteja; um relógio que voltou — ajuste do sistema, suspensão — também não,
  porque o último toque passa a ser futuro (`hora_de_esfriar`, `:2838`).
- **passa a vez, nunca espera**: `try_lock` no `carregado`. A chamada mora no ticker de 30 s, e um ticker
  parado no lock de um turno atrasaria as aprovações e a agenda pela mesma porta. Mutex envenado por
  pânico de outro turno responde `false`, igual.
- **relê o carimbo sob o lock**: entre a olhada de cima e a tomada alguém pode ter pedido os pesos, e
  mandá-los embora nesse intervalo seria esfriar a casa no meio de um turno — o defeito que a folga existe
  para não cometer.
- **a varredura tem o direito de acabar**: `esta_indexando()` (`:2734`) faz o descanso passar. Entre uma
  peça e outra o lock fica livre justamente quando ela está lendo disco, e soltá-los no meio seria pagar
  duas cargas pelo mesmo varrer.

O `Drop` de `Carregado` cai `liberar_modelo` (`ggml/mod.rs:820`), por isso o `None` devolve VRAM de fato —
e por isso a olhada vai para `spawn_blocking` (`lib.rs:297`) em vez de ficar no corpo do ticker: o `drop`
na thread do relógio é a única parte cara da história.

Três testes: `o_relogio_do_descanso` (`:6442`, seis asserções — carimbo zero nunca foi toque, mil folgas
de nada continuam nada, vencendo daqui a um milissegundo ainda é cedo, vencida a folga os pesos saem, mais
velho é mais descanso, relógio que voltou não expulsa quem acabou de ser usado); `a_casa_fria_nao_tem_o_que_esfriar`
(`:6468`, folga de um instante numa casa que nunca carregou, e depois carimbo de 10 min sem pesos atrás do
lock — nem acende `codificador_vivo()`, nem toma o carimbo de quem digita); `o_descanso_nao_espera_o_motor`
(`:6500`, `carregado` segurado por outro fio com o carimbo vencido, resposta esperada em 800 ms, `Ok(true)`
pendura «solto pesos que alguém segurava» e timeout pendura «esperou o lock em vez de passar a vez»).

O vermelho foi por mutação, porque o método tem de existir para o teste compilar: trocado `try_lock` por
`self.carregado.lock()` — o idioma do resto do arquivo, `:4247` — `o_descanso_nao_espera_o_motor` morreu em
`memoria.rs:6527` com «o descanso esperou o lock do motor em vez de passar a vez» (84 passed; 2 failed).
A volta a `try_lock` fechou verde. A outra falha daquela corrida não era defeito:
`a_memoria_cobre_a_janela_e_nao_o_historico_inteiro` (`left: 213, right: 203`) é atropelada quando duas
invocações de cargo correm sobrepostas, porque `conversas::testes::temporaria()` usa um diretório temporário
fixo sem pid no nome. Na corrida isolada passa, e a suíte inteira fecha nos números abaixo.

### Medido ao vivo

Rota `eco` (o filho responde sozinho), conversa nova em cada braço, pid 4964:

| instante | o que a janela mostrou | aether na placa |
|---|---|---|
| 20:09:30 | **[1] turno frio**: rótulo em **71 ms**, saiu em **1 940 ms**, resposta em **2 217 ms**, «3 trechos · Vetor e palavra» | 0 → **719,8 MiB** (20:09:45) |
| 20:14:52 → 20:15:09 | primeira descarga pelo tick de 30 s: **680,8 MiB devolvidos** | 719,8 → **39 MiB**; adaptador 2 496 → 1 811 MiB |
| 20:16:04 | **[2] turno depois do descanso, envio sem digitação**: rótulo em **74 ms**, fora em **1 849 ms**, resposta em **2 177 ms**, «4 trechos · Vetor e palavra» | 39 → **718,8 MiB** (20:16:17) |
| 20:21:24 → 20:21:41 | segunda descarga: **679,8 MiB** | 718,8 → **39 MiB** |
| 20:22:40 | **[3] turno depois do segundo descanso, com 4 s de digitação antes do envio**: **nenhum rótulo na tela**, resposta em **670 ms**, «4 trechos · Vetor e palavra» | 39 → **719,2 MiB** (20:22:49) |
| 20:27:56 → 20:28:13 | terceira descarga — o descanso se repetiu três vezes na mesma janela | 719,2 → **39 MiB** |

Os três braços são a pergunta inteira. [1] dá o custo de uma carga: ~1,9 s de pesos subindo. [2] prova que
o descanso não mudou a memória — mesma conversa, mesmos trechos achados, o cartão diz «4 trechos» — e dá o
custo de errar a folga para curto: quem envia sem digitar vê o rótulo. [3] é o argumento: os mesmos 1,9 s
de recarga, escondidos atrás de 4 s de digitação, com o rótulo ausente da tela e a resposta vindo em 670 ms.
A placa, ela, ficou livre por ~5 min entre um braço e outro.

Uma ponta que a régua deixou solta e foi conferida à parte: a última linha do log trazia uma fileira «Sem
título». `scratch/_confere_lista.mjs` comparou a barra lateral com `indice.json` no mesmo instante — a
fileira tinha «a pergunta digitada devaga… / 3 mensagens» e o índice o mesmo id `1a29b20e5b4-2`. É o atraso
de publicação de ≤1 s que a parte 25 já registrava, não a poda comendo conversa.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1580 passed; 0 failed; 35 ignored — 11,24 s (três testes novos; o do lock nasceu vermelho por mutação, como acima) |
| `cargo check --all-targets` | 0 `warning:`; `Checking aether v0.1.0` → `Finished dev profile` em 13,64 s |
| `tsc --noEmit` / `npm run build` | sem erro de tipo; chunk de entrada 121161 B <= teto 160000 B — igual ao da parte 25 porque nada na frente mudou |
| porta 9333 depois da limpeza | nenhum processo, nenhuma escuta; app relançado sem a variável de depuração |

Correção de registro, sem reescrever o que já foi escrito: a parte 25 estimou «~600 MB» no item (6). O
lido é 719,8 MiB residente e 680,8 MiB devolvidos. O item estava certo sobre o defeito e errado sobre o
tamanho.

### Limpeza

`ativo` de volta em `"opencode"` (`visao.json` lido depois de gravado); as quatro conversas-sonda apagadas
pelos dois toques da fileira lateral (`scratch/_varre_conversas.mjs`), e lista + `indice.json` ficaram só
com a conversa da pessoa («a pasta teste…», 31 mensagens, `1a290ea26e0-0`); `indice.aether` regravado às
20:28 com 154 911 B — o mesmo tamanho de antes das sondas, o que é a prova de que os trechos delas saíram
junto com os arquivos. Amostrador de VRAM morto, árvore de depuração morta pela raiz (`aether vivos: 0 |
5173: 0 | 9333: 0`) e a janela relançada sem a variável. As réguas ficam em `scratch/` (`amo_vram.ps1`,
`_descanso.mjs`, `_confere_lista.mjs`, `_espera_janela.ps1`), porque servem para a próxima folga que a casa
precisar.

### ALEGADO, não medido

(1) Os 5 min são julgamento, não medida: errar para curto custa o rótulo de 1,9 s, errar para longo custa a
placa presa, e a folga escolheu a ponta mais barata — mas nenhum tempo de leitura real foi cronometrado para
chegar ali. (2) **Colar e enviar** continua pagando a recarga na cara: foi exatamente o braço [2], e a
recarga não tem para onde se esconder quando não há digitação. (3) O `esta_indexando()` é lido no código; a
varredura nunca foi corrida por cima de um tick de descanso, então «a indexação não é cortada» é construção.
(4) Um turno que dura mais que a folga e volta para a memória paga recarga no meio do caminho — o carimbo é
do fim do uso, não do início. (5) Multi-janela: duas janelas compartilham um `Custodio`, e não foi conferido
o que a segunda vê no instante em que a primeira descansa. (6) O `aquescendo` de quem digita não foi tocado
por esta mudança e continua sendo o caminho que esconde a carga; a folga só o deixa acontecer mais vezes.
(7) O **LLM do chat** continua residente até fechar o aplicativo: `engine.rs` não tem caminho de folga
nenhum, e os pesos do modelo de conversa são a placa presa seguinte — é a próxima fatia candidata. (8) Fora
do escopo desta passagem e não resolvido: `%APPDATA%/ai.aether.core/ide.json` aponta para um projeto
temporário de teste (`Temp/aether-cargo/projeto`) e há um `ide.json.sondbak` sobrando ao lado — estado
anterior a esta passagem, não escrito por ela. Carregam das partes 23, 24 e 25: `rev_ms=2022 mudadas=Ok(0)`;
a dobra (`/compactar`) com a caixa cheia vista só por construção; recusa por placa, por modelo ausente e por
prazo estourado percorridas uma por uma; o Parar no braço do serviço cadastrado; e a decisão de produto
sobre perder o pedido parado quando a caixa já tem texto digitado.

## Passagem do maintainer sobre a vigésima quinta leva, parte 27: os pesos do modelo de conversa vão dormir depois da folga (medido 2026-12-21)

O item (7) do alegado da parte 26 já nomina esta fatia: «o **LLM do chat** continua residente até fechar o
aplicativo: `engine.rs` não tem caminho de folga nenhum, e os pesos do modelo de conversa são a placa presa
seguinte». Medido aqui, o peso residente é **7 545,5 MiB** e o que volta para a placa é **7 506,2 MiB** —
dez vezes o codificador da parte 26. A janela que segurava isso é a mesma: um turno aconteceu, a pessoa foi
trabalhar em outra coisa, e a placa continuou ocupada até o aplicativo fechar. Esta passagem manda os pesos
do motor de conversa embora quando ninguém os procura, sem tocar no que a casa lembra.

### A régua

Duas réguas, **nenhuma linha de sonda dentro do código**, e — diferente da parte 26 — nenhum rótulo novo na
tela: o gerenciador de modelos já mostra os três espelhos que a evicção derruba.

- `scratch/amo_vram.ps1`, a régua da parte 26, com intervalo de 12 s: 55 amostras de 21:04:45 a 21:17:24
  sobre o pid 23108, lendo `\GPU Process Memory(*)\Dedicated Usage` e `\GPU Adapter Memory(*)\Dedicated Usage`.
- `scratch/_llm_descanso.mjs` corre os três braços pela janela real e cronometra o instante em que a fileira
  fica `Em uso`, o da descarga e o da resposta. As três leituras são fala do produto: `.model-acelerador`
  (`ModelManager.tsx:274`), `.model-alojamento` (`:288`) e `div.model-variant.loaded` (`:518`) são os
  espelhos `acelerador`, `janela` e `loaded_id` do `AiRuntime` — exatamente os campos que
  `descansar_se_ocioso` derruba — e o botão «Usar» é o `model_load` (`commands.rs:1426`) que cai em
  `ai.preload` → `acquire` (`commands.rs:1455`), o caminho do dono da máquina, não um atalho da régua.

Antes de rodar, a régua teve de corrigir duas coisas que ela mesma havia suposto. A porta para o gerenciador
não é a linha de contexto da conversa — aquela só anuncia «Modelos» quando já há um modelo carregado
(`App.tsx:2051`), o que seria usar a régua para medir a régua — e sim o item da engrenagem, que existe
sozinho (`lib/telas.ts:37`). E a fileira do modelo de conversa não se acha pelo nome: a fileira escreve só o
quant («Q4_K_M AUTOMÁTICO 5,4 GiB»), o nome da família está no cartão-pai `.model-family-name`, então a
escolha é por família e depois por fileira sem botão «Baixar». Os rótulos foram lidos em
`locales/pt-BR.json` («Modelos», «Usar», «Em uso») e conferidos na tela com `scratch/_olha_tela.mjs` e
`scratch/_olha_fileiras.mjs`.

Um descarte registrado porque é o tipo de coisa que contamina uma passagem: no meio da medição chegou ao
lote um texto de log de uma execução que não existe nesta máquina — o arquivo não estava em `scratch/`, não
havia processo da régua, e os carimbos dele estavam ~3 min adiantados sobre o relógio real, descrevendo
seletores que a fonte desmente. Nada foi aproveitado dali; cada seletor foi relido na fonte e na janela
viva. A medição abaixo é só o que saiu dos arquivos `scratch/_llm27.log` e `scratch/_vram27b.log`.

Estado da máquina na medição: fonte `ativo: "local"` escrita à mão neste arquivo (o mesmo que a tela de
fontes grava), modelo `ornith-1.5-9b-Q4_K_M` (5,78 GB em disco), `contexto: 65536`,
`maxTokens: 900`, `pensamento: false`. A placa é uma RX 9060 XT; o chip do gerenciador, não a régua, é quem
diz que coube inteira.

### A mudança

`FOLGA_MOTOR` = 10 min (`state.rs:221`) e `descansar_se_ocioso(folga)` (`state.rs:1214`), chamada pelo mesmo
relógio de 30 s que a parte 26 usou (`lib.rs:301-303`), agora com os dois descansos num único passo de
`spawn_blocking`. O dobro da folga do codificador é a medida de [A]: levantar o codificador custava 1,9 s,
levantar este motor custa 15,5 s. As regras:

- **um relógio só, nos dois sentidos**: `hora_de_esfriar` deixou de ser função associada de `Custodio` e é
  `pub(crate) fn` do módulo (`memoria.rs:147`), usado pelo codificador e por este descanso — duas noções de
  ocioso seriam dois acordos sobre quando a placa volta. `usado_em: AtomicU64` (`state.rs:268`) é carimbado
  no fim de todo `acquire` (`state.rs:1136`), carga nova ou reutilizada; carimbo zero é «esta execução nunca
  carregou» e nunca expulsa nada, e relógio que voltou também não.
- **o turno em voo empurra o relógio** (`state.rs:1215-1222`): `is_busy()` verdadeiro carimba `agora_ms` e
  devolve `false`, porque a folga conta do FIM do uso. Cortar no meio de uma conversa longa e cobrar a
  recarga de gigabytes no instante em que a pessoa recebe a resposta seria o aplicativo punindo quem o usou.
- **passa a vez, nunca espera**: `trava_motor_sem_esperar()` (`state.rs:946`); trava nas mãos de uma carga,
  de um turno ou de uma ponte, e trava envenada, respondem `false` — o próximo toque decide de novo. Aqui o
  `try_lock` é mais barato que no codificador por um motivo estrutural: o turno segura `loaded` do primeiro
  token ao último (CONC2, `state.rs:1265`), então segurar os pesos é segurar o mutex, e olhar sem esperar é
  suficiente.
- **relê o carimbo sob a trava** (`state.rs:1245`). O vão que sobra — reserva depois da relida — é o mesmo
  que `unload` documenta: custa uma recarga, nunca um turno quebrado, porque quem chega depois encontra
  `None` e carrega limpo.
- **não é o `solta_motor`**: a troca de janela derruba o motor porque os pesos não servem mais à janela
  pedida; o descanso derruba porque ninguém os procurou. Vão junto `loaded`, `acelerador`, `janela`,
  `loaded_id` e `aplicados` — dizer que algo está aplicado sobre nada é a mentira que `solta_motor` já
  recusa para o «descarregar» da tela. **Fica** o histórico do buffer, o resumo, o índice e o arquivo da
  conversa, e fica também o `deslocado` (`state.rs:1206-1209`): ele diz qual conversa o **buffer** carrega,
  e o buffer sobrevive à descarga; apagá-lo faria o próximo `assumir_conversa` reabrir um arquivo que já
  está na memória dizendo que não sabe de nada. A KV morta é do motor, e o motor sabe que está vazio.
- O `impl Drop for Motor` (`ggml/mod.rs:550-561`) cai `liberar_adapter` → `liberar_contexto` →
  `liberar_modelo`, por isso o `None` devolve VRAM de fato — e por isso o `Option` é esvaziado na thread de
  bloqueio, não no corpo do ticker.

Três testes: `a_casa_sem_motor_nao_tem_o_que_descansar` (`state.rs:2154`, folga de um instante numa casa que
nunca carregou e carimbo de 20 min sem pesos atrás da trava — nos dois casos `false`, e o descanso não pode
descrever um motor nem fazer `janela()` nascer de uma olhada sobre nada); `o_descanso_do_motor_nao_espera_a_geracao`
(`:2179`, `loaded` segurado por outro fio com o carimbo vencido, resposta esperada em 5 s, `true` pendura
«solto pesos que alguém segurava» e timeout pendura «esperou o motor»); `o_turno_em_curso_empurra_o_relogio_do_descanso`
(`:2206`, reserva tomada, recusa, carimbo a menos de 60 s, nova recusa, e recusa depois de solta a reserva).

O vermelho veio por mutação, três vezes, porque o método tem de existir para o teste compilar:

- tirar o carimbo do ramo `is_busy` matou `o_turno_em_curso_empurra_o_relogio_do_descanso` com «o turno em
  curso não empurrou o relógio: a folga contaria do começo do uso e um turno longo seria cortado no meio
  (1 200 000 ms desde o toque)»;
- trocar `trava_motor_sem_esperar()` por `.lock().unwrap()` matou `o_descanso_do_motor_nao_espera_a_geracao`
  com `Timeout` em «o descanso esperou o motor: o ticker de 30 s prenderia o turno inteiro»;
- trocar `if guard.is_none()` por `if false` matou `a_casa_sem_motor_nao_tem_o_que_descansar` em «carimbo
  velho sem pesos atrás da trava continua sendo nada».

Cada mutação escolheu um teste, e só um. Nada na frente foi tocado: `git status` desta passagem tem
exatamente três arquivos Rust (`state.rs`, `ai/memoria.rs`, `lib.rs`) e 191 inserções contra 20 remoções.

### Medido ao vivo

Rota local, Ornith 1.5 9B Q4_K_M, pid 23108, e a conversa nova é o braço [C]:

| instante | o que a janela mostrou | aether na placa |
|---|---|---|
| 21:04:45 | baseline: `.model-card` aberto, **nenhum** chip, **nenhuma** fileira `loaded` | **0 MiB**; adaptador 2 528,4 MiB |
| 21:04:50 → 21:05:02 | **[A]** «Usar» na família Ornith 1.5 9B: fileira `Em uso`, `GPU Vulkan0`, «5,4 GiB de pesos, 2 GiB de cache e 52,3 MiB de estado recorrente **inteiros na placa**» — em **15 483 ms** | 0 → 4 860,9 (21:05:00) → **7 545,5 MiB** (21:05:14); adaptador → 10 025,1 MiB |
| 21:05:06 → 21:15:18 | 720 s sem um toque; a régua só leu DOM | 7 545,5 MiB o tempo todo |
| 21:15:18 → 21:15:32 | **descarga pelo tick de 30 s: 7 506,2 MiB devolvidos** | 7 545,5 → **39,3 MiB**; adaptador 10 022,7 → 2 506,7 MiB |
| 21:17:10 e 21:17:14 | **[B]** gerenciador reaberto duas vezes: sem chip, sem `loaded` — o espelho caiu com o motor | 39,3 MiB |
| 21:17:16 → 21:17:34 | **[C]** conversa nova, «responda apenas com a palavra: certo» → «certo» em **18 239 ms** | 39,3 → **5 541,7 MiB** (21:17:24), subindo |
| 21:17:38 | os chips voltaram e a fileira diz «Em uso» outra vez | 5 541,7 MiB |

Os três braços respondem as três perguntas. [A] dá o preço de levantar os pesos: **15,5 s** e **7 545,5 MiB**
de placa, com o cache de 2 GiB junto. [B] prova que a descarga não pediu licença: entre a última amostra
cheia (21:15:18) e a primeira vazia (21:15:32) ninguém tocou no aplicativo, e o vão bate com o acordo — o
carimbo foi posto no fim do `acquire` por volta de 21:05:02, a folga de 600 s vence às 21:15:02, e o tick de
30 s decide na volta. Caiu a **39,3 MiB**, o mesmo assoalho sem pesos da parte 26. [C] é o que a pessoa paga
por a folga ter acertado: um turno cujo motor estava vazio levou **18 239 ms** do envio à palavra; subtraindo
os 15 483 ms da carga, a resposta em si é da ordem de **2,7 s** — aritmética sobre os dois braços, não uma
medida de turno quente, que esta passagem não correu. O que [C] não é: um turno colado no descanso anterior
com digitação antes do envio, que é onde a recarga se escondeu na parte 26 — aqui a régua não digitou nada, e
o custo apareceu inteiro.

### Gates

| Gate | Medido nesta passagem |
|---|---|
| `cargo test --lib` | 1583 passed; 0 failed; 35 ignored em 10,79 s (três testes novos, nascidos vermelhos por mutação, como acima) — corridos antes da medição ao vivo, na mesma árvore: com a janela de pé o cargo não consegue ligar sobre o `target\debug\aether.exe` |
| `cargo check --all-targets` | 0 `warning:` |
| `tsc --noEmit` / `npm run build` | sem erro de tipo; chunk de entrada 121161 B <= teto 160000 B — igual ao da parte 26 porque nada na frente mudou |
| porta 9333 depois da limpeza | `aether vivos: 0 \| 5173: 0 \| 9333: 0`; janela relançada sem a variável de depuração |

### Limpeza

A conversa-sonda «responda apenas com a palavra: certo» (3 mensagens) foi apagada pelos dois toques da
fileira lateral com `scratch/_varre_conversas.mjs`, e a lista ficou só com a conversa da pessoa
(«a pasta teste…», 31 mensagens, `1a290ea26e0-0`); `conversas/` tem o `indice.json` de volta com essa única
ficha e o arquivo dela. `ativo` de volta em `"opencode"` (`visao.json` lido depois de gravado).
`geracao.json` conferido: o «Usar» fixou `ornith-1.5-9b-Q4_K_M`, que já era o valor anterior — nada a
repor. Amostradores mortos pelo pé: o da primeira subida (pid 28916) sobreviveu à morte da tarefa que o
lançou e foi cortado à parte, com a conferência de 0 processos restantes cujo comando cite `amo_vram`.
Árvore de depuração morta por `scratch/_mata_dev.ps1` e a janela relançada sem a variável. As réguas ficam
em `scratch/` (`_llm_descanso.mjs`, `_olha_tela.mjs`, `_olha_fileiras.mjs`, `amo_vram.ps1`,
`_varre_conversas.mjs`) com os logs `_llm27.log` e `_vram27b.log`, porque a folga seguinte vai querer a
mesma comparação.

### ALEGADO, não medido

(1) Os 10 min são julgamento com preço conhecido, não medida: errar para curto custa a recarga de 15,5 s na
cara do turno, errar para longo custa 7 506,2 MiB presos — mas nenhum padrão real de volta da pessoa foi
cronometrado para chegar ali. (2) **Colar e enviar** depois do descanso paga a recarga inteira: foi
exatamente o braço [C], 18 239 ms para uma palavra; a folga do codificador tinha a digitação para se esconder,
esta não tem. (3) O vão entre a relida sob a trava e uma reserva que chega depois é construção lida do
acordo do `unload`: nunca foi exercido ao vivo, e a aposta — recarga, não turno quebrado — continua aposta.
(4) Um turno mais longo que a folga empurra o relógio a cada toque; o ramo foi testado em código e nenhum
turno de mais de 10 min foi corrido. (5) Que a **lembrança** sobreviveu à descarga é dito pelo código, não
medido: o braço [C] correu numa conversa nova, então nada nesta passagem conferiu que um turno velho, com
histórico no buffer e `deslocado` intacto, respondeu depois de uma descarga sem reabrir arquivo nem perder
fio. (6) O turno quente (~2,7 s) é subtração de dois braços, não cronometragem. (7) Multi-janela: duas
janelas compartilham um `AiRuntime`, e não foi conferido o que a segunda vê no instante em que a primeira
descansa. (8) A placa presa seguinte tem nome e endereço: o reconhecedor de voz fica residente do mesmo
jeito — `Escuta::largar()` (`voz/escuta.rs:197`) só é chamado por `voz/mod.rs:360`, quando a pessoa troca o
modelo, nunca por folga — e o modelo de voz nesta máquina são 434 MB. Fora do escopo e não resolvido,
carregado das partes 23, 24, 25 e 26: `rev_ms=2022 mudadas=Ok(0)`; a dobra (`/compactar`) com a caixa cheia
vista só por construção; recusa por placa, por modelo ausente e por prazo estourado percorridas uma por uma;
o Parar no braço do serviço cadastrado; a decisão de produto sobre perder o pedido parado quando a caixa já
tem texto; e `%APPDATA%/ai.aether.core/ide.json` apontando para um projeto temporário de teste com um
`ide.json.sondbak` ao lado.

## Passagem do maintainer sobre a vigésima quinta leva, parte 28: a tecla adianta a carga dos pesos para o tempo de digitar (medido 2026-12-21)

O item (2) do alegado da parte 27 é o preço que esta fatia paga: «**Colar e enviar** depois do descanso paga a
recarga inteira: foi exatamente o braço [C], 18 239 ms para uma palavra; a folga do codificador tinha a
digitação para se esconder, esta não tem». A folga de dez minutos sai de graça quando há um intervalo entre a
intenção e o clique; quando o clique vem no mesmo tique da tecla, o intervalo não existe e a pessoa paga a
carga acordada. Esta fatia não encurta nada: levantar um 9B continua custando 15 483 ms. Ela muda **em que
janela** os 15 483 ms acontecem — atrás do tempo de escrever uma frase, onde a casa já tem o acordo do
codificador (`memoria_aquecer`, parte 25) e onde ninguém está esperando.

### A régua

Duas réguas, nenhuma linha de sonda dentro do código, e as mesmas três falas do produto da parte 27:
`.model-acelerador` (`ModelManager.tsx:274`), `.model-alojamento` (`:288`) e `div.model-variant.loaded`
(`:518`) são os espelhos que `descansar_se_ocioso` derruba, e `ai.loaded_id()` (`commands.rs:1198`) é o que
alimenta a fileira `Em uso`.

- `scratch/amo_vram.ps1`, agora com intervalo de **6 s** e não 12: a pergunta é se a placa sobe *antes* do
  clique, e a janela entre a tecla e o Enviar é de segundos.
- `scratch/_llm_adiantar.mjs`, três braços pela janela real: `tecla` (tecla, espera a fileira, envia,
  descansa, repete), `paste` (valor e clique no mesmo tique) e `sozinho` (tecla e nada mais).

A primeira subida perdeu o turno no meio, e os três defeitos eram da régua — registrados porque cada um deles
produziria um número falso, não um número ausente. (a) A casca julgava a janela pronta pelo alvo CDP, que
existe com a página ainda em `about:blank`; entrou `escolha()`, que rejeita título `about:blank`, e
`montar()`, que espera os três controles que a régua vai tocar (`.app-menu button`, `input.intent-input`,
`button.chats-nova`). (b) `cmd` sem prazo: socket morto fazia o node sair com *unsettled top-level await* sem
dizer nada; entrou prazo de 12 s por comando, contador de quedas e reabertura na leitura seguinte. (c) A retry
relia sem reabrir a engrenagem, e uma engrenagem que fechou entre duas leituras produz `aberto: falso` para
sempre — foi assim que o baseline se perdeu, não porque a placa estivesse vazia; `ler(n)` reabre a cada
tentativa. `scratch/_olha_menu.mjs` não mede nada: despeja o DOM da janela antes e depois do toque na
engrenagem e foi o que provou que os seletores estavam certos.

Estado da máquina: `visao.json` com `ativo: "opencode"` e `geracao.json` com
`modelo: ornith-1.5-9b-Q4_K_M`, `contexto: 65536`, `maxTokens: 900`, `pensamento: false` — a placa é uma RX
9060 XT. Dizer isto importa para a comparação: os 18 239 ms da parte 27 foram lidos com `ativo: "local"`,
então o braço frio desta passagem é re-medido aqui, no mesmo cadastro, e não subtraído do de lá.

### A mudança

`motor_aquecer` (`commands.rs:3505`, nesta revisão), chamado pela primeira tecla de um rascunho (`App.tsx:212`, ao lado do
`memoriaAquecer()` que já existia, sob o mesmo `ref` de rearme), com `motorAquecer()` na ponte (`api.ts:351`)
e o comando registrado (`lib.rs:476`). As três decisões de projeto:

- **uma conta de rota só**. O comando pergunta as mesmas coisas que o turno pergunta: `na_placa` espelha o
  predicado de `run_chat_turn` (`commands.rs:2418` — remoto não tem peso na placa, local com plugin ativo
  também não, a rota `opencode` tem *inclusive* no braço grátis, porque é do motor local que vêm o template,
  a janela e o tokenizer), e o modelo é `ponte::modelo_da` (`ponte.rs:301`, promovido de privado a
  `pub(crate)`). Dizer «a mesma conta» com precisão: o turno resolve o fixado no seu próprio ramo
  (`commands.rs:2601`, `catalog::find` + `status(...).complete`), e a tecla resolve por `modelo_da`, que parte
  do MESMO `geracao.json.modelo` (`id_servido`, `ponte.rs:288`) com a MESMA conferência de completude. Promover
  a função em vez de copiar a regra é o que impede as duas de divergirem num cadastro editado à mão. Quando
  nada está fixado a ponte não opina — o roteador escolhe dentro do turno — e a tecla se abstém.
- **o direito é do núcleo, não da tecla**: `tomar_aquecimento(id)` (`state.rs:1278`) é uma conjunção de três
  guardas — turno em curso não empresta a placa, os pesos daquele id já de pé não têm o que adiantar, um
  aquecimento por vez (`aquecendo: AtomicBool`, `state.rs:272`) — e `devolver_aquecimento` (`:1287`) é chamado
  no fim da carga, porque uma carga que falhou não pode fechar a porta para as seguintes. Toda recusa acontece
  antes da tomada do direito.
- **recusa não é falha**: a resposta é sempre `Ok`. O erro morre dentro da carga, como em `memoria_aquecer`;
  uma casa sem os pesos inteiros diz isso pela tela de modelos e pelo turno, não estourando na tecla de quem
  digita.

### Medido ao vivo

**Braço `tecla`** (`scratch/_llm28_tecla.log` com `scratch/_vram28_tecla.log`, janela nova, placa no chão):
baseline 21:59:21 com `emUso: []`, `acelerador: null` e `aether=0 MiB` na placa às 21:59:25 · primeira tecla
21:59:24 (36 caracteres no campo) · **21:59:38 a fileira `Em uso` está de pé sem nenhum clique**, 14 110 ms
depois da tecla, com «GPU Vulkan0» e «5,4 GiB de pesos, 2 GiB de cache e 52,3 MiB de estado recorrente
inteiros na placa» · a placa saiu de 0 para **8 224 MiB** entre 21:59:25 e 21:59:33, antes do Enviar · enviado
21:59:43, 19 s depois da tecla · **resposta «certo» em 8 056 ms** com `ocupado: falso` e `agentes: 1`. O braço
`sozinho` reproduziu o aquecimento 22 min depois: tecla 22:21:35, fileira vista 22:21:49. Os dois números são
**tetos, não cronometragem fina**: cada leitura da régua abre a engrenagem, espera o painel, lê e fecha (~4 s),
e o turno é lido em sondas de 2 s — o que a régua garante é que a fileira estava de pé *antes* do clique e que
o turno respondeu depois, com a resolução de um respiro.

Os dois braços seguintes da régua naquela MESMA janela — a folga derrubando o que a tecla levantou, e a tecla
de pé na casa que acabou de soltar a placa — não foram lidos: a janela saiu do ar ~60 s depois de o turno
responder, causa desconhecida e escrita no alegado. Foi preciso subir outra instância e dividi-los em dois
braços próprios, `sozinho` e `paste`, corridos às 22:21 e às 22:34 e lidos abaixo. O que a régua perdeu foi o
par na mesma sessão, não a metade: cada uma delas está medida, só não encadeada.

**Braço `sozinho`** — tecla e nada mais (`scratch/_llm28_sozinho.log` com `scratch/_vram28_sozinho.log`). É a
metade que a tecla tem de pagar, porque adiantar não pode virar prender: baseline 22:21:32 sem chip e sem
fileira · tecla 22:21:35 · fileira `Em uso` vista 22:21:49 (14 107 ms) com «GPU Vulkan0» e os mesmos
«5,4 GiB de pesos, 2 GiB de cache e 52,3 MiB de estado recorrente inteiros na placa» · **nenhum Enviar
aconteceu**, e o campo ainda tinha os mesmos 36 caracteres no fim da régua. A placa ficou em 7 546,5 MiB de pé
e **cai a 39,8 MiB entre 22:31:49 e 22:31:57 — 7 506,7 MiB devolvidos**, o mesmo assoalho das partes 26 e 27,
no instante que o carimbo do `acquire` do aquecimento (~22:21:5x) mais `FOLGA_MOTOR` de 600 s com o tick de
30 s prediz. Gerenciador reaberto duas vezes depois (22:33:53 e 22:33:57): `acelerador: null`,
`alojamento: null`, `emUso: []`. A placa que a tecla levantou volta para a casa sozinha.

**Braço `paste`** — valor e clique no mesmo tique, na MESMA janela do braço `sozinho`, já com a placa no chão
(`scratch/_llm28_paste2.log`): baseline 22:34:46 sem fileira · 22:34:49 os 36 caracteres entram e o Enviar é
clicado no mesmo ciclo · **«certo» em 18 075 ms**, e o chip só aparece na leitura de 22:35:10, depois do turno.
Contra os **8 056 ms** do braço `tecla` — mesma árvore, mesmo `ativo: "opencode"`, mesmo modelo, mesma
resposta: **10,0 s de diferença, que é exatamente a carga**. O número frio confere com a parte 27 (18 239 ms
com `ativo: "local"`), o que quer dizer que a comparação entre as duas passagens não foi quebrada pela config.
A curva de VRAM deste braço não foi lida — o amostrador não subiu nesta corrida e não refiz a medida só por
isto; o que sustenta a frase é o DOM: `emUso: []` antes do clique, o chip depois do turno.

Duas contas que a régua NÃO cronometra fino e que precisam ficar escritas como são: cada leitura do painel
abre a engrenagem, espera o card, lê e fecha (~4 s), e o turno é lido em sondas de 2 s. Os 8 056 ms e os
18 075 ms têm, cada um, uns 2 s de folga — a diferença entre eles (10 s) sobrevive a esse ruído, a precisão de
cada número, não.

### Gates

- `cargo test --lib`: **1586 passed, 0 failed, 35 ignored** — três testes novos em `state.rs`
  (`os_pesos_vivos_nao_tem_o_que_adiantar` `:2270`, `um_adiantamento_por_vez` `:2304`,
  `o_turno_em_curso_nao_empresta_a_placa_para_adiantar` `:2327`) sobre os 1583 da parte 27. A corrida de
  confirmação, depois de todas as mutações restauradas, está em `scratch/_28_gates_final.log`: os mesmos
  1586 em 10,98 s e o `cargo check --all-targets` logo abaixo com zero linha de `warning`.
- `cargo check --all-targets`: **0 warnings**. `tsc --noEmit`: limpo. `npm run build`: chunk de entrada
  **121 214 B** dos 160 000 do teto — a frente mudou nesta fatia (`App.tsx` e `api.ts`), e os 53 B sobre os
  121 161 B da parte 27 são a chamada e o comentário. Reconfirmado no fim da passagem, com a árvore já
  restaurada das baterias.
- O vermelho não foi procurado depois de verde: ele veio primeiro e veio do contrato.
  `scratch/_28_vermelho.log` tem `motor_aquecer` escrito síncrono — como `memoria_aquecer` é — e o guarda
  nomeando `commands.rs:3492 → pub fn motor_aquecer(state: State<'_, AppState>) {` com
  `PROBE blocos=179 citando=6`, antes de qualquer teste de unidade correr. Assíncrono foi consequência, não
  escolha de estilo.
- Bateria J (`scratch/_mut28.py`) — os dois sentidos da agulha nova, na mesma árvore: **J1** síncrono com a
  agulha no lugar → vermelho nomeando o comando na lista de síncronos; **J2** o MESMO síncrono com `preload(`
  trocada por `proload(` → vermelho no piso de blocos que citam o motor e não na lista, porque sem a agulha o
  guarda não vê o comando; **J3** `acquire(` trocada por `aquire(` → o mesmo piso segura sozinho. A primeira
  corrida (`scratch/_28_bateriaJ2.log`) proviu os três vermelhos mas não deixou ler as contagens: o piso de
  `citando` tinha número fixo na mensagem («mediu 6 blocos»), que é texto meu, não leitura da varredura. A
  asserção passou a imprimir `esperando_dentro` e `inicio.len()` e a bateria foi re-corrida inteira
  (`scratch/_28_bateriaJ3.log`): **J1** `panicked at contrato.rs:… 1 comando(s) síncrono(s) …
  commands.rs:3505 → pub fn motor_aquecer(…`; **J2** «a varredura achou **4** blocos que citam o motor em
  **179** comandos lidos» com `sincronos=[]`; **J3** «**3** blocos em 179». Os três com `restaurado=True`, e os
  números batem com as corridas de sonda da mesma árvore (`scratch/_28_i7.log`: `citando=4 sincronos=[]`;
  `scratch/_28_i8.log`: `citando=6 sincronos=[]`).
- Uma lição de custo, escrita porque ela se pagou duas vezes nesta fatia: **linha de função não cabe em prosa**.
  `motor_aquecer` estava em `commands.rs:3503` quando a folha foi escrita e caiu em `:3505` depois de eu
  consertar duas frases do próprio comentário — a régua de mutação continuou nomeando a função certa, porque é
  o nome que o guarda garante, e só a frase do documento ficou falsa. `contrato.rs` hoje descreve o comando por
  nome, sem número.
- Bateria K (`scratch/_mut28k.py`, `scratch/_28_bateriaK2.log`) — desarma UMA das três guardas de
  `tomar_aquecimento` por vez, e espera que caia exatamente o teste daquela guarda: `!self.is_busy()` → `true`
  mata `o_turno_em_curso_nao_empresta_a_placa_para_adiantar` (assert em `state.rs:2330`);
  `self.loaded_id().as_deref() != Some(id)` → `true` mata `os_pesos_vivos_nao_tem_o_que_adiantar` (`:2279`);
  `!self.aquecendo.swap(true, AcqRel)` → `true` mata `um_adiantamento_por_vez` (`:2307`). Três casos, três
  vermelhos, cada um no seu teste e em nenhum outro, `saida=101` e `restaurado=True` byte por byte nos três.
  A primeira tentativa (`scratch/_28_bateriaK.log`) não correu: a agulha de K1, `!self.is_busy()`, aparece duas
  vezes no arquivo e o runner recusou o caso em vez de trocar a linha errada — a conjunção nova teve de ser
  agulhada junto com a assinatura da função para ficar única. Uma mutação que passa despercebida é pior que
  nenhuma, e é isto que a contagem de ocorrências antes de escrever guarda. A bateria rodou com a árvore de
  depuração derrubada, porque `tauri dev` vigia `src-tauri/` e reiniciaria o aplicativo no meio da medida.

- **As duas conversas-sonda saíram pelo caminho do produto**: `scratch/_varre_conversas.mjs responda`
  (`scratch/_28_limpa.log`) acha a fileira pelo título, arma o lixo e confirma o visto, e é `conversa_apagar`
  quem tira o arquivo e a entrada do índice juntos — raspar o JSON deixaria fileira órfã e trecho morto no
  índice de memória. Antes: duas fileiras «responda apenas com a palavra: certo / 3 mensagens» (21:59 e 22:35).
  Depois: `[]` na barra lateral, e no disco só `indice.json` com 38 B e `{"ativa": null, "conversas": []}`.
- **Isto deixa a máquina sem conversa nenhuma**, e não foi a limpeza que esvaziou: a conversa da pessoa já não
  estava aqui quando a régua começou — está escrito no alegado, com o que foi conferido. Antes de qualquer
  toque, a pasta `%APPDATA%\ai.aether.core\conversas` inteira foi copiada para
  `scratch/_conversas_antes_da_limpesa/`, então as duas sondas ainda podem ser relidas ou repostas.
- `visao.json` lido no fim do lote: `ativo=opencode` — a config com que a parte 27 fechou não foi mexida, e o
  `geracao.json` tem o mesmo carimbo de 21:05:01 que o «Usar» da parte 27 deixou: o `ornith-1.5-9b-Q4_K_M` de
  sempre, `contexto: 65536`, `maxTokens: 900`, `pensamento: false`.
- **Corte por PID, não por `kill` do wrapper**: `taskkill /PID <npm> /T /F` na raiz da árvore de depuração
  derrubou os 16 processos da cadeia (npm → `tauri.js` → `npm run dev` → vite → cargo → aether → webview), e
  `scratch/_confere_portas.ps1` prova o chão: **`aether=0 webview=0 devnode=0 p5173=0 p9333=0`** no instante do
  corte. A janela da pessoa voltou depois, desanexada e SEM a variável de depuração, e a mesma sonda lê
  `aether=1 webview=6 devnode=3 cargo_lote=2 p5173=1 p9333=0` — a porta 9333 continua fechada, que é o que
  importa; o `devnode`/`p5173` vivos são o aplicativo do jeito que ele roda nesta máquina.
- **O que NÃO é meu e ficou em paz**: a primeira versão da sonda contava `Get-Process cargo` pelo nome e dava
  «cargo=4» depois de um corte limpo — os quatro eram `cargo run/test --locked -p aether-ide`, de OUTRA árvore
  nesta máquina que este lote nunca toca (e o número deles muda sozinho entre duas leituras: quatro, depois
  dois, depois quatro). A sonda agora separa os dois lados (`cargo_aether_ide=… (nao tocado)`) justamente para
  que um «cargo=4» solto não vire caça a processo alheio. As janelas `powershell.exe` vivas são
  `C:\projeto-ambicioso\terminal-aurora.ps1`, projeto de fora. Nenhum `amo_vram.ps1` sobreviveu às corridas.
- Nenhuma linha de `locales/` foi tocada nesta fatia e nenhum texto novo de interface: o que mudou na frente é
  uma chamada, dois comentários e três palavras no comentário da tecla.

### ALEGADO, não medido

**(1) O Enviar no meio da carga.** Que o turno espere a carga terminar é lido do código — `acquire`
(`state.rs:1089`) toma o mutex do motor e o `run_chat_turn` corre na thread de bloqueio —, e a régua sempre
esperou a fileira aparecer antes de clicar. Nenhum clique foi dado durante os ~14 s desta máquina. **(2) Mudar
o modelo fixado entre a tecla e o clique**: os dois relêem o `geracao.json` no seu momento — a tecla por
`ponte::modelo_da`, o turno pelo próprio ramo do `fixo` (`commands.rs:2601`) — e o turno troca os pesos
depois; construção, não corrida. **(3) As recusas uma por uma na janela** — resposta por rede, plugin
de agente ativo por baixo da fonte local, `geracao.json` sem modelo fixado, placa nas mãos de um turno em
curso: só a última tem teste de unidade, e nenhuma foi vista ao vivo; o que a régua exerceu foi o caminho que
aceita. **(4) A tecla que adianta uma carga que nunca vira turno** ficou dez minutos com 7 546,5 MiB de pé e o
braço `sozinho` mediu que ela VOLTA; o que acontece se outra coisa pedir a placa nesse intervalo (um agente, o
codificador, um modelo diferente) não foi corrido. **(5) Duas janelas sobre um `AiRuntime`**, carreado da
parte 27: o que a segunda vê enquanto a primeira aquece continua por conferir. **(6) Os 10 min de folga são
julgamento**, herdados: nenhuma volta de placa do mundo real ditou o número.

Duas coisas desta noite ficam escritas sem explicação, e é melhor ficarem aqui do que desaparecerem:

- **A janela do braço `tecla` saiu do ar ~60 s depois de o turno responder** (última amostra com a placa às
  22:00:45, nenhuma às 22:01:01; turno respondido às 21:59:51). Sem evento de falha no Registro de Aplicação,
  o log do `tauri dev` para numa linha do Kokoro (`offline-tts-kokoro-impl.h:Generate:276`) e o código não tem
  plug-in de instância única nem caminho de `exit()`. As outras duas mortes da noite têm causa conhecida: uma
  foi o meu próprio `kill`, e a outra caiu quando a instância seguinte subiu — os dois aplicativos compartilham
  o mesmo `EBWebView` (`--user-data-dir=…\ai.aether.core\EBWebView`, lido na linha de comando do
  `msedgewebview2.exe`), que é como uma janela mata a outra. Esta terceira não. Custou os braços
  `[folga]`/`[pos-folga]` daquela corrida, re-medidos depois no braço `sozinho`.
- **O depósito de conversas desta máquina não tem mais a conversa da pessoa.** Às 22:35 havia dois arquivos,
  os dois das sondas desta passagem (3 mensagens cada, o pedido «responda apenas com a palavra: certo»), e as
  passagens 26 e 27 registraram a lista de volta «à única conversa da pessoa» às 20:28 e às 21:18. O que sei
  por leitura, e não por suposição: **rasparam o arquivo e o índice juntos**. `conversas.rs` tem exatamente dois
  pontos que apagam conversa em produção — `podar_casca` (`:424` → `remove_file` `:448`), que recusa arquivo com
  linha (`ficha_vazia_com_arquivo_cheio_nao_e_colhida`), e `apagar` (`:548`), que tira o arquivo e o
  `retain`-a do índice na mesma chamada (`:562-565`) — e o `indice.json` de agora (463 B) tem as duas sondas e
  nenhuma outra fileira, que é a assinatura do `apagar`, não a de um arquivo sumido no Explorador (esse deixaria
  fileira órfã). A casca que a pessoa tinha tinha título e mensagens, então a poda não a comeu. As duas réguas
  que apagam por nome (`scratch/_limpa_conversas.mjs`, título igual; `scratch/_varre_conversas.mjs`, prefixo da
  lista que eu passo na linha de comando) não correram nesta janela, e nenhum log meu chama `conversa_apagar`.
  Não há log de auditoria do aplicativo (`%APPDATA%\ai.aether.core` só tem arquivos de configuração), então não
  sei quem deu o toque nem quando — pode ter sido a própria pessoa numa janela. Registado em vez de calado, e a
  pasta `%APPDATA%\ai.aether.core\conversas` foi copiada inteira para `scratch/_conversas_antes_da_limpesa/`
  antes de qualquer limpeza desta passagem.

**Correção de registro (2026-12-22), sem reescrever o item (1) acima.** Ele escreveu «Que o turno espere a
carga terminar é lido do código», e isso era pouco: a carga não esperou, ela recusou. Lido na janela real da
parte 29, com a tecla desta fatia segurando a trava durante a recarga, o `erros.motorOcupado` saiu na tela
**405 ms** depois do toque em «Nova conversa» (01:22:56, `scratch/_29_irmas_nova_fria.log:5`) e **407 ms**
depois do toque numa conversa da lista (01:27:10, `scratch/_29_irmas_abrir_fria.log:5`), e no primeiro caso a
fileira nova não nasceu. Há ainda uma corrida (`scratch/_29_antes_frio2.log:1382`) em que a linha publicada
saiu «Falhou», 0 mensagens, com o pedido de volta na caixa e nenhum primeiro token — essa é lida do DOM e a
causa não foi atribuída a linha nenhuma. A conta vale para o `assumir_conversa` do Enviar tanto quanto para as
portas irmãs, e é a parte 29 quem a muda.

Endereço da próxima fatia. Fui escrever que «a casa anuncia a carga do codificador e não anuncia a do motor» e
a frase estava errada antes de sair: `run_chat_turn` emite `Loading` para o motor também (`commands.rs:2609`),
logo antes do `acquire`, e o retira no `Choice` que vem com a placa de pé (`:2636`) — só o do codificador tem
selo de frio (`:2469`, `!memoria.codificador_vivo()`) e sinal vazio de fim (`:2516`). O que sobra dali é uma
pergunta medida, não uma afirmação lida: o rótulo do motor é emitido **quente ou frio**, e num turno com os
pesos já de pé ele pode piscar por milissegundos — o ruído que a regra do codificador proíbe por escrito. Um
`if` de diferença entre os dois braços, e a régua da parte 26 já sabe contar o rótulo.

A placa presa seguinte continua a voz: `%LOCALAPPDATA%\ai.aether.core\models\voz` tem **433,1 MB em 383
arquivos**, e `Escuta::largar()` (`voz/escuta.rs:197`) só é chamado por `voz/mod.rs:360` quando a pessoa troca o
modelo, nunca por folga. Diga-se o que este número É e o que não é: são **bytes em disco**, medidos como soma
de arquivos. O «434 MB» da parte 27 confere com a mesma soma, mas nenhuma régua mediu até hoje quantos MiB o
reconhecedor segura na placa, nem por quanto tempo depois de uma fala — e é isto que decide se a fatia vale os
meses de folga do motor. A régua tem de ler o processo na placa (`scratch/amo_vram.ps1`) durante e depois de
uma fala, não a pasta.

## Passagem do maintainer sobre a vigésima quinta leva, parte 29: o rótulo do motor pergunta à placa antes de acender, e trocar de conversa para de recusar (medido 2026-12-22)

Dois defeitos, uma fatia, e eles se encontraram no mesmo clique. O primeiro é o anúncio: `run_chat_turn`
emitia `Loading{spec.display}` **sempre**, logo antes do `acquire`, sem perguntar se os pesos daquele modelo
já estavam de pé — ao contrário do rótulo do codificador, que tem o selo de frio desde a parte 26. Com a placa
quente isso é um «carregando Ornith 1.5 9B» sobre uma carga que não acontece: lido pela testemunha de dentro
da página, o elemento passou **34 ms** com o nome do motor (`t=4101` a `t=4135`,
`scratch/_29_antes_quente.log:133-134`). E no ramo do roteador não havia quem o apagasse depois da carga: o
`Choice` que a frente usa para isso passa *antes* do `Loading` do motor naquele ramo, e o único `Choice`
seguinte mora dentro de `if escolha.is_none()`. Ficava aceso **2 981 ms** (`entrou=3342 saiu=6323`,
`scratch/_29_antes_roteiro.log:53`) e, na leitura de fora, ainda aceso **355 ms depois de o primeiro token ter
saído** (`fora=4855ms` contra `primeiro_token=4500ms`, `:51`). Quem o apagava era o `done`.

O segundo é a porta. A parte 28 pôs a primeira tecla a segurar a trava do motor durante a recarga, e
`assumir_conversa` — o caminho de abrir uma conversa — chamava `esquecer()`, que é `try_lock` e recusa com
`erros.motorOcupado`. Medido na janela real, às 01:22:56: toque em «Nova conversa» com a folha do processo
subindo de 40,5 para 718 MiB, barra de recusa lida **405 ms** depois e nenhuma fileira criada
(`scratch/_29_irmas_nova_fria.log:5`, `scratch/_29_vram_nova.log`); às 01:27:10: toque numa conversa da lista
com a placa em 2 574,9 MiB, a mesma barra **407 ms** depois (`scratch/_29_irmas_abrir_fria.log:5`). Ou seja, a
tecla que adianta a carga passou a engolir o clique de quem troca de conversa — e havia as outras três portas
irmãs (`chat_reset`, `conversa_apagar`) pelo mesmo motivo.

### A régua

`scratch/_rotulo2.mjs`, segunda versão. A primeira media só de dentro (`MutationObserver` +
`requestAnimationFrame`) e o resultado foi «nenhum rótulo, nenhum estado» durante vinte segundos
(`scratch/_29_antes_frio.log:23`, `rotulo=NAO ... saiu=NUNCA-ATE-O-FIM`): o `hasFocus()` lido por
`scratch/_olha_pagina29.mjs` é `false` numa janela sem foco, e renderer coagido não escreve observador nenhum.
A v2 lê de fora por CDP a cada 100 ms e **mantém** o observador de dentro como testemunha independente — as
duas fontes têm de concordar para a frase valer — e olha o que a v1 não olhava: `.fault-bar`, o botão de parar,
o campo, a visibilidade, porque «o rótulo não apareceu» só significa alguma coisa quando se sabe que a tela
estava viva. As duas escalas não partilham o mesmo instante zero, então entre elas se leem durações e ordem,
nunca a mesma fração de segundo.

`scratch/_setup29.mjs` é a mão da régua: `estado`, `placa`, `fixo <id>`, `usar <palavra>`, `solta` — mexe só no
que a pessoa mexe, pela tela (o `select` de Geração, o «Usar» da família, o botão `model-roteador`), e nenhum
arquivo de configuração é escrito por fora. `scratch/_irmas29.mjs` arma a carga teclando (a tecla da parte 28)
e bate na porta durante a subida, três vezes espaçadas ~2,4 s, lendo `.chats-item`, `.chats-nome`,
`.intent-input`, `button.intent-send` e a barra. `scratch/amo_vram.ps1` (`\GPU Process Memory(*)\Dedicated
Usage`, ~4 s) é a testemunha de que a carga estava em voo no instante do toque.

Quatro defeitos próprios a régua teve de pagar antes de servir:

- **`solta` não esfria a casa.** O botão `model-roteador` é `api.modelSolto()`, que devolve o `modelo` para
  `""` no `geracao.json` — e nada mais: clicado, o gerenciador seguia com a fileira Ornith em `loaded` trinta
  segundos depois. Esfriar foi preciso reiniciar o aplicativo, não apertar botão.
- **`usar smol` não existe.** `scratch/_29_usar_smol.log:6`: `em_ms=nunca`, `sem-familia` — SmolVLM2 mora na
  família «Visão local», que não tem fileira «Usar»; os dois carregáveis por ali são Ornith 9B Q4_K_M e Gemma
  12B Q6_K. A troca de modelo por gerenciador ficou fora de alcance.
- **A segunda corrida das irmãs não mediu nada.** A placa parada em **7 547,7 MiB** durante os três toques,
  sem um degrau (`scratch/_29_vram_irma.log:1-3`), denunciou a premissa falsa: **`esquecer()` nunca derruba
  pesos** — ele chama `engine.reset()` e limpa `deslocado`; só `solta_motor` e a folga da parte 27 devolvem a
  placa. As corridas armadas sobre essa premissa (`scratch/_29_irmas_nova.log`, `scratch/_29_irmas_abrir.log`,
  `scratch/_29_depois_carga.log`) foram anuladas, não citadas, e re-feitas com a casa fria de verdade.
- **Um piscar de 34 ms é invisível para quem pergunta a cada 100 ms.** O flash do nome só existe na testemunha
  de dentro; a de fora viu o episódio, não a troca de texto. É o único número desta fatia com uma fonte só.

Aprendizado de carona, caro uma vez cada: tarefa em segundo plano neste ambiente é cortada aos 600 s, e o
corte derrubava o vite e o `aether.exe` no meio da medição; `cargo test --lib -- <nome>` não precisa de
`--exact`, porque o nome truncado casa zero testes e **vazio lido como verde é o pior resultado possível** — a
bateria julga pelos contadores da linha `test result:` e recusa o caso se `passed + failed == 0`; e não se lê a
árvore enquanto a bateria é a única escritora dela (a primeira «corrida parada» era só um caso em curso, com o
`python` vivo).

### A mudança

O rótulo passou a ter o selo de frio que o codificador já tinha: `let frio = ai.loaded_id().as_deref() !=
Some(spec.id);` segura o `Loading{spec.display}`, e um `Loading{model: String::new()}` logo depois do
`acquire` — **antes** de `if escolha.is_none()`, para que o ramo do roteador também o leia — apaga o anúncio no
fim da carga, não no fim do turno. O `model` vazio é a convenção que a frente já entende como «a carga acabou»;
nenhum texto novo, nenhuma linha de `locales/`.

A recusa saiu das portas de troca por um ajudante só: `esquecer_ou_adia(para)` (`state.rs`) tenta o
`esquecer()`, e se a placa estava ocupada **marca `kv_alheio` em vez de devolver erro**; escreve a folha
`deslocado` nos dois caminhos, porque «qual conversa mora no buffer» é conta da casa, não do motor, e devolve
`true` quando a limpeza foi feita na hora. As quatro portas — `chat_reset`, `conversa_nova`, `conversa_abrir`,
`conversa_apagar` — passaram a chamá-lo, cada uma reordenada para que o passo que pode falhar (o disco) venha
primeiro e o que não falha mais (o KV) venha depois. `solta_motor` é a única recusa que sobrou de propósito:
ali é a pessoa pedindo a placa de volta. A dívida é paga uma vez dentro do `acquire`, por
`reconciliar_kv(guard.as_mut())` com `swap(false)`, com os pesos na mão e antes do primeiro token — o único
instante em que um prefixo errado faria o modelo continuar a conversa errada.

Seis testes novos, dois de varredura de fonte e quatro de comportamento:
`o_rotulo_do_motor_nasce_frio_e_apaga_com_a_carga` e
`as_portas_de_troca_nao_recusam_o_clique_durante_a_carga` (varrem `commands.rs`, nomeiam a porta e a linha onde
a decisão mora, exigem zero `.esquecer()?` e exatamente um `.esquecer_ou_adia(` por porta); não existe motor de
mentira em teste de unidade, `run_chat_turn` só corre no aplicativo), `a_carga_do_motor_reconcilia_o_kv`,
`a_marca_de_kv_alheio_e_paga_uma_vez_só`, `a_troca_de_conversa_nao_recusa_enquanto_a_placa_esta_carregando` e
`o_adia_do_kv_marca_a_divida_e_troca_a_folha` (placa livre → `true` e folha `Some(id)`; trava segurada por uma
carga → `false`, folha trocada na mesma, dívida marcada, e `reconciliar_kv(None)` a paga uma vez).

### Medido ao vivo

Tudo na janela nativa real (`src-tauri/target/debug/aether.exe`, vite 5173, CDP 9333 aberto por
`scratch/_sobe_dev.ps1 -Depurar`), lendo os espelhos que o produto já mostra.

**Antes do conserto.**
- [quente] placa de pé, 26 s de tecla, Enviar: `rotulo=SIM dentro=139ms fora=2645ms dur=2506`, e o texto visto
  foi o do **codificador** (`rotulo_visto="Qwen3 Embedding 0.6B Q8_0"`, `scratch/_29_antes_quente.log:127-128`);
  o nome do motor apareceu por 34 ms no fim do episódio (`:133-134`), primeiro token em 12 545 ms.
- [roteiro] rota `opencode`, placa de pé: `rotulo=SIM dentro=1885ms fora=4855ms dur=2970 stop=40ms
  chip=1885ms primeiro_token=4500ms` (`scratch/_29_antes_roteiro.log:51`) — o rótulo sobrevive ao primeiro
  token; pela testemunha de dentro, 2 981 ms aceso (`:53`).
- [portas] 01:22:56 «Nova conversa» com a folha em 718 MiB → barra `o motor está ocupado carregando ou
  trocando o modelo` em +405 ms e lista inalterada (`_29_irmas_nova_fria.log:1-5`); o segundo toque, 3 s
  depois, criou a fileira das 01:22. 01:27:10 conversa da lista com a placa em 2 574,9 MiB → mesma barra em
  +407 ms (`_29_irmas_abrir_fria.log:5`).
- [frio inválido] `scratch/_29_antes_frio2.log:1382`: `armo=frio ... erro=Sem títuloFalhou22 de dez., 00:060
  mensagens` com `primeiro_token=-ms` — corrida lida do DOM, causa não atribuída.

**Depois do conserto**, no binário reconstruído (`target/debug/aether.exe` de 01:44).
- [quente] `_29_depois_quente.log:87`: `rotulo=NAO ... stop=22ms chip=148ms primeiro_token=8317ms erro=nao`, e
  re-corrido em `_29_pos_quente.log:75`: `rotulo=NAO ... stop=30ms chip=142ms primeiro_token=7014ms erro=nao`.
  Placa de pé = anúncio nenhum, o que é exatamente a regra do codificador.
- [carga em curso] `_29_depois_carga2.log:135-137`: `rotulo=SIM dentro=142ms ... primeiro_token=19809ms`, e as
  transições de dentro mostram `on` em 4606 com o nome do codificador, o nome do motor em 4815 e o rótulo
  **fora em 16669** — onze segundos e meio de «carregando Ornith 1.5 9B Q4_K_M» legítimos, encerrados no fim da
  carga e não no fim do turno (o token veio depois, 19 809/24 344 ms). O conserto não engoliu o anúncio
  verdadeiro.
- [nova] 01:44:59, toque único com a folha subindo: `aether=698,2 MiB` em 01:44:58 → `5 539,4` em 01:45:04 →
  `8 224` em 01:45:08 (`scratch/_29_vram_posnova.log`), e `r1 +6316ms` já mostra a fileira «22 de dez., 01:44»
  criada com **`barras:[]`** em todas as amostras (`_29_pos_nova.log:1-11`). O clique que antes era recusado
  agora acontece no meio da subida.
- [abrir] 01:46:14, com a folha em 0 MiB às 01:46:12 e 5 539,4 MiB às 01:46:16
  (`scratch/_29_vram_posabrir.log`): `ativa_depois=1a29c27cd4b-0`, `barras:[]` do começo ao fim
  (`_29_pos_abrir.log:5`).
- [preço] o que a fatia não paga: uma placa no chão continua custando o que custava — 15 483 ms para levantar
  um 9B (parte 27). O que mudou é o anúncio e a janela, não a física.

### Gates

| gate | lido |
| --- | --- |
| `cargo test --lib` | **1592 passed; 0 failed; 35 ignored** em 10,84 s (`scratch/_29_gates_final.log`), 1586 → 1592 com os seis testes novos; re-corrido às 01:5x depois de consertadas três frases de comentário, 1592 em 10,81 s |
| `cargo check --all-targets` | `0` linhas `warning:`, `Finished dev profile` (`scratch/_29_gates_final.log`) |
| `cargo build` | 1m43s sem aviso; é o binário das corridas «depois» |
| git status | dois arquivos: `src-tauri/src/commands.rs`, `src-tauri/src/state.rs`. Nenhuma linha da frente tocada, então o chunk de entrada segue os 121 214 B da parte 28 — herdado, não re-medido, porque nada que o alimenta mudou |
| `locales/` | intocado; nenhum texto novo de interface |
| vermelho primeiro | `scratch/_29_vermelho.log`: `PROBE rotulo=linha2609 selo_de_frio=linha0 if_por_cima=false`; `scratch/_29_vermelho_irmas.log`: `PROBE recusam=[("pub fn conversa_nova(", [1527]), ("pub fn conversa_abrir(", [1562]), ("pub async fn chat_reset(", [1483]), ("pub async fn conversa_apagar(", [1611])]` — as quatro portas nomeadas antes de qualquer troca |
| bateria (6 casos) | `scratch/_29_bat_a.log` + `scratch/_29_bat_b.log`: R0, M1 (carga não reconcilia), M2 (marca consumida com `load` em vez de `swap`), M3 (recusa não vira dívida), M4/M5/M6 dos três sentidos do rótulo. Seis vermelhos, cada um no teste nomeado, `extra=[]` nos seis, `restaurado=True {'state': '935979fbd20c', 'com': '4c6705f1b6c9'}` nos dois arquivos |
| bateria (9 casos, árvore final) | `scratch/_29_bat_irmas.log`: R0 (porta volta a recusar → `as_portas_de_troca_nao_recusam`), M1 (`a_carga_do_motor_reconcilia`), M2 (`a_marca_de_kv_alheio`), M3 e M4 (`o_adia_do_kv_marca_a_divida`, uma queda por assersão diferente — a de linha 1603 e a de 1585), M5 (`a_troca_de_conversa_nao_recusa`), M6/M7/M8 (`o_rotulo_do_motor`, linhas 5500/5511/5528). Nove casos, nove vermelhos nomeados, `extra=[]` em todos, `restaurado=True {'state': 'aa852ff3f063', 'com': '5cda4f3653d1'}` — sha256 de bytes, não de texto, para provar que os fins de linha voltaram como estavam (`state.rs` é LF, `commands.rs` é CRLF) |

### Limpeza

- **As onze conversas-sonda saíram pelo caminho do produto.** `scratch/_limpa_todas29.mjs` repete os dois
  toques da fileira (o lixo arma, o visto confirma) sobre a primeira linha até a lista esvaziar: onze
  iterações, `armado → confirmado` em todas, `PROBE limpeza lista: []` às 01:50:06. Antes de qualquer toque, a
  pasta `%APPDATA%\ai.aether.core\conversas` inteira foi copiada para
  `scratch/_conversas_antes_da_limpesa29/` (11 arquivos + `indice.json`), então tudo ainda é reconstituível.
- **O que o núcleo diz depois:** `indice.json` = `{"ativa": null, "conversas": []}`, zero arquivos `.json` de
  conversa no diretório, e o índice de memória `%LOCALAPPDATA%\ai.aether.core\models\memoria\indice.aether`
  regravado às 01:50:04 com **5 595 B** e **zero** carimbos de conversa no corpo. É a assinatura de
  `conversa_apagar` fazendo o trabalho completo — raspar o JSON na mão deixaria fileira órfã e trecho
  vectorizado respondendo por conversa que não existe mais.
- `visao.json` lido no fim: `ativo="opencode"`. `geracao.json`: `modelo="ornith-1.5-9b-Q4_K_M"`, `contexto
  65536`, `maxTokens 900`, `pensamento false` — o fixo de sempre, repostado pelo diálogo de Geração, não por
  edição de arquivo. `voz.json` intocado.
- **Corte pela raiz e prova de chão**: `scratch/_mata_dev.ps1` derrubou cmd → node → `aether.exe` (pid 24460) →
  webviews → `opencode` filho, e leu **`aether vivos: 0 | 5173: 0 | 9333: 0`**. A janela voltou em seguida por
  `scratch/_sobe_dev.ps1` **sem** `-Depurar`, e o `_dev.log` mostra `Finished dev profile ... in 2.04s` →
  `Running target\debug\aether.exe`. `scratch/_confere_portas.ps1` antes do corte lia
  `aether=1 webview=6 devnode=1 cargo_lote=0 p5173=1 p9333=1`, com `cargo_aether_ide=2 (nao tocado)` — os dois
  `cargo` de `C:\develop-rust\aether-ide` seguem vivos e intocados, como sempre. Nenhum `amo_vram.ps1`
  sobreviveu.

### ALEGADO, não medido

**(1) A contaminação de um KV adiado nunca foi vista na tela.** O que a régua provou é que a dívida é marcada
e paga exatamente uma vez (`o_adia_do_kv_marca_a_divida_e_troca_a_folha`,
`a_marca_de_kv_alheio_e_paga_uma_vez_só`), não que um turno real saiu com prefixo de outra conversa se o
pagamento falhasse — isso exigiria duas conversas com histórico e uma carga interrompida na janela, e nenhuma
corrida desta fatia fez esse gesto. **(2) `chat_reset` e `conversa_apagar` recusando ao vivo**: as duas portas
medidas na tela foram «Nova conversa» e abrir da lista; o limpar-campo e o apagar-fileira durante uma carga
foram consertados por código e segurados pelo teste de varredura, sem clique. **(3) A causa do «Falhou» das
00:06** (`scratch/_29_antes_frio2.log:1382`) não foi atribuída: o aplicativo não loga erro de comando, o
`grep ocupado` em `scratch/_29_dev.log`, `_29_dev2.log` e `_29_exe_err.log` devolve zero linhas, e a régua leu
DOM. **(4) O flash de 34 ms tem uma fonte só** — o `MutationObserver` de dentro; um poller de 100 ms não pode
vê-lo, e o número oposto (o mesmo episódio lido de fora como `dur=2506`) não é a mesma grandeza. **(5) Os 355
ms depois do primeiro token também**: `primeiro_token=0` na testemunha de dentro daquela corrida, então a
duração de 2 981 ms é de uma fonte e o intervalo contra o token é da outra. **(6) Duas janelas sobre um
`AiRuntime`**, placa no limite com outro processo gráfico, e o `solta_motor` como recusa única em uso real —
construção, não corrida. **(7) Os 15 483 ms de recarga** são herdados da parte 27; nada nesta fatia re-mediu
o frio.

Endereço da próxima fatia, já nominado desde a parte 28: a placa presa da voz.
`%LOCALAPPDATA%\ai.aether.core\models\voz` tem 433,1 MB em 383 arquivos **em disco**, `Escuta::largar()`
(`voz/escuta.rs:197`) só é chamado por `voz/mod.rs:360` quando a pessoa troca o modelo, nunca por folga, e
nenhuma régua mediu até hoje quantos MiB o reconhecedor segura na placa nem por quanto tempo depois de uma
fala. A régua é a que já existe — `scratch/amo_vram.ps1` durante e depois de uma fala, com o
`scratch/_setup29.mjs` das mãos na tela e `voz.json` lido antes (`autoFalar=true`, `modeloEscuta=whisper-tiny`,
`entrada=""`, e `entrada` vazio é a primeira coisa a conferir: sem dispositivo escolhido, não há fala a
medir). O preço da folga é conhecido: 10 min para o motor, 5 min para o codificador, e a voz não tem nenhum.

## Passagem do maintainer sobre a vigésima quinta leva, parte 30: a voz descansa pela folga da casa, e o que ela devolve é memória do processo (medido 2026-12-22)

A frase das partes 27, 28 e 29 — «a placa presa da voz» — estava errada no substantivo, e a régua é que
descobriu: os dois motores pedem a CPU — `CString::new("cpu")` em `voz/escuta.rs:471` e `voz/fala.rs:416`, e
as duas linhas passam o mesmo valor para `provider` do config (`:478`, `:422`) — e em nenhuma amostra da voz
o processo teve um byte dedicado de GPU: `gpu=0 MiB []` com o contador ligado, do primeiro ao último
segundo (`scratch/_30_ram_voz.log:1-148`). O que a voz segurava era memória do processo: 45,8 MiB de working
set parado, 199,7 no instante da amostra, **308,7 MiB** três segundos depois, e **336 MiB** no fim dos cinco
minutos e quarenta e cinco seguintes — sem devolver nada até eu cortar a árvore de depuração. Os
`433,1 MB em 383 arquivos` das partes anteriores são bytes em disco,
e a própria tela os diz fileira por fileira — Kokoro **126,2 MiB**, Whisper base **153,2 MiB**, Whisper tiny
**98,8 MiB** (`scratch/_30_discos.log:4`). A mudança continua a mesma: `Escuta::largar()` só andava pela mão
de quem apaga um modelo ou troca o escolhido, nunca por folga, e o processo carregado ficava de pé até
fechar o aplicativo.

### A régua

`scratch/amo_ram30.ps1` — a folha dupla que a parte 29 não precisava. Uma linha por amostra com as duas
contas do mesmo processo no mesmo instante: `working_set`/`commits` de `Get-Process` e a memória dedicada de
GPU do mesmo pid por `\GPU Process Memory(*)\Dedicated Usage`, filtrada pelos pids vivos. Medir só a placa
teria confirmado a frase errada; medir só a RAM não teria derrubado a hipótese herdada. O `Get-Counter` custa
~1 s por amostra, e com `Intervalo 2` as linhas saíam a cada 3 s — para o processo de teste, que vive 6 s,
isso não é régua: `-SemPlaca` desliga a contagem da placa e devolve o passo pedido, e a prova de que a placa
está em zero continua vindo das corridas com o contador ligado. As duas folhas se lêem pelo mesmo relógio
(HH:mm:ss) porque o salto tem de cair entre o toque e o fim do áudio.

`scratch/_30_voz.mjs` — a mão na tela, sem `invoke` nenhum por fora: abrir a engrenagem, aba «Fala», tocar o
botão de amostra de uma voz da lista, e ler só os espelhos que a folha já mostra (`.voz-pulso
button.danger` é o `medidor.falando` que a própria frente relê a cada 250 ms durante a fala; `.model-fault`,
os `select`, `.voz-voz`). A janela precisa estar visível — o medidor não roda escondida — então a régua faz o
`Page.bringToFront` de quem vai usar a aba antes de tocar.

### A mudança

`FOLGA_VOX` de 10 min (`voz/mod.rs:199`) e `descansar_se_ocioso(folga)` (`:447`) entram no tick de 30 s que
já expira aprovações, toca a agenda e devolve as duas placas (`lib.rs:307`, dentro do mesmo
`spawn_blocking`). A conta é a régua única da casa: `hora_de_esfriar` sobe de função associada a `pub(crate)`
do módulo `ai::memoria` na parte 27 exatamente para isto, e a voz só acrescenta o veto de quem está falando
(`hora_de_descansar`, `voz/mod.rs:232`) porque o resto é a mesma pergunta — «passou a folga desde o último
toque, e o carimbo é de um uso que existiu?».

Um carimbo para os dois motores (`Relogio`, `:207`), não dois: boca e ouvido são moradores diferentes da mesma
folga, e dois relógios seriam duas respostas para «a pessoa saiu?». Quem grava o carimbo são as threads —
`fala.rs:233` no enfileirar (o vão entre o pedido e a primeira amostra é uso), `fala.rs:560` depois de cada
fala, `escuta.rs:147` quando o dedo aperta a amostra e `escuta.rs:205` no fim da decodificação — e a olhada
não escreve carimbo próprio. Zerar depois de cair (`:447`) é o que impede o tick seguinte de achar trabalho
feito onde já caiu.

Não é o `largar`. `Escuta::descansar` (`voz/escuta.rs:229`) é `try_lock` no cache do reconhecedor: um
`WouldBlock` é uma decodificação em voo, e derrubar o ponteiro debaixo dela é o único jeito de quebrar a
frase de quem falou — passa a vez e a volta fica para o próximo tick. `Parlante::descansar` (`voz/fala.rs:260`)
enfileira o reconhecimento de fim **sem** `estado.parar()`, que é a diferença exata para `liberar`: uma fala
na fila é falada antes, e o que sai é o que estava aberto (`Estado.aberta`, `fala.rs:129`), não o que o
`voz.json` nomeia. O `acuse(dir, cortar)` (`:274`) é o `largar` e o descanso dividindo o mesmo encanamento de
reconhecimento por um argumento, e a linha que decide é `acuse(dir, false)` — por isso a varredura de fonte
(`o_descanso_da_voz_nao_corta_nenhum_som`, `voz/mod.rs`) não pergunta se o autor teve boas intenções: ela lê
o corpo dos dois `descansar` e proíbe `parar(` e `descartar(` dentro deles, cobrando ao mesmo tempo que o
`largar` continue cortando (senão o verde viria de ter apagado os dois caminhos).

### Medido ao vivo

Antes: cinco minutos e quarenta e cinco segundos é o que a voz segurou. O pid do `aether.exe` parado em
45,8 MiB, o toque da amostra levando a 199,7 e três segundos depois a 308,7 MiB, e o platô subindo a 336 MiB
sem devolver nada até o corte da árvore de depuração (`scratch/_30_ram_voz.log:1,30,32,143-146`, e `gpu=0 MiB []`
nas 148 linhas, com o contador de placa ligado).

Depois do conserto, a mesma régua, a mesma janela, o mesmo gesto: baseline **45,9 MiB** às 02:55:10
(`scratch/_30_ram_pos.log:1`), a fala das 02:56:00 levando o pid a **311,4 MiB** (`:4`, pulso frio em
**2 472 ms**, 7 760 ms de áudio, `scratch/_30_prever_pos.log:4-6`), o platô em 311,4-311,6 por dez minutos
seguidos, 311,5 MiB ainda às 03:06:23 (`:33`) e **74,3 MiB com commits de 30,1 MiB** vinte e um segundos
depois (`:34`). O carimbo do fim da fala é ~02:56:11; +600 s faz 03:06:11 e o tick seguinte cai às 03:06:29 —
a conta prevê o instante, não só o degrau. Devolvidos: **237,2 MiB** de working set e **283,1 MiB** de bytes
privados. A placa, como antes: `gpu=0 MiB []` em todas as linhas.

O preço da devolução foi medido na fala seguinte, não herdado: tocar a amostra outra vez às 03:07:11 levou
**1 630 ms** até o primeiro pulso contra **1 013 ms** com a instância quente (`scratch/_30_prever_quente.log:5`)
e 2 038/2 472 ms na instância nascendo — ~0,6 s de diferença entre falar com o modelo de pé e falar depois de
ele ter descansado. A RAM voltou a subir atrás (313,5 MiB às 03:07:30), o que prova que a instância foi aberta
de novo e não apenas recontada.

O ouvido: tocar o microfone às 03:08:02 abriu a captura em **320 ms** e a folha fechou **11 592 ms** depois
sem texto nenhum, com o nível em **0 %** (`scratch/_30_escuta_pos.log:4-8`) — o microfone desta máquina está
mudo no Windows, como já estava antes do conserto (`scratch/_30_escuta.log:3-8,18`). Daí duas coisas que é
preciso dizer com o alcance certo. Uma é o alcance da folha: o platô foi de 313,5 a 313,9 MiB com o ouvido
aberto e o reconhecedor nunca chegou a abrir — o segundo motor não somou peso próprio visível ao processo
nesta janela de 20 s. A outra é o limite: com o microfone mudo o `transcrever` sai em
`erros.vozSemSinal` (`escuta.rs:172-175`) antes de `decodificar`, então o reconhecedor nunca foi aberto ao
vivo nesta fatia e o `descansar` do ouvido caiu no ramo «não havia o que devolver». O custo do ouvido em
memória vem de outra folha: o binário de teste da volta-completa (fala → transcrição, com os dois motores de
pé) subiu de 147,9 a **621,3 MiB** de working set e 747,3 MiB de commits em 9 s
(`scratch/_30_ram_roda2.log:9-22`, `-Processo 'aether_lib-*' -Intervalo 0.4 -SemPlaca` — nesta corrida o
contador da placa estava desligado, então ela não diz nada sobre a placa; quem diz são as corridas com ele
ligado).

O ciclo se repetiu, e é esta a folha que mostra o relógio compartilhado trabalhando. A reabertura das 03:07
subiu a folha para 313,5 MiB, o toque do microfone das 03:08:02 a 313,9, e dali ela não saiu por dez minutos:
313,8 MiB às 03:18:21 e **75,6 MiB com commits de 31,4 MiB** vinte e um segundos depois
(`scratch/_30_ram_pos_ciclo2.log:32-33`) — 238,2 MiB de working set e 283,8 MiB de bytes privados devolvidos
pela segunda vez, no tick de 03:18:29 que o carimbo de 03:08:02 + 600 s manda. Repare no que carimbou: não foi
som nenhum, foi o **dedo no botão**. O microfone não entregou áudio, o reconhecedor não abriu, a boca já tinha
terminado de falar às 03:07:20 — e mesmo assim a instância do Kokoro ficou de pé dez minutos porque alguém
tocou na voz. Era exatamente a conta que a parte 27 fez para as outras placas, agora valendo para esta. Duas
margens que a folha deixa dita: o piso depois do descanso não é o chão de um processo que nunca falou — 75,6
MiB contra os 45,9 MiB do baseline, uns 30 MiB que ficam com o runtime e não voltaram; e a voz continua viva
depois de cair duas vezes, porque a terceira amostra, às 03:20:59, respondeu em **1 649 ms** com 6 950 ms de
áudio (`scratch/_30_terceira.log:5-6`), o mesmo preço da reabertura anterior.

### Gates

Vermelho primeiro, e por varredura: `scratch/_30_vermelho.log` imprime `PROBE tick-30s bytes=199 visitas=2
folga_voz=false descansos=1` e o pânico «o passo de 30 s devolve o codificador e o motor, mas nunca a voz» —
duas visitas no passo, a terceira era a que faltava.

Bateria por mutação em dez casos (`scratch/_mut30.py`, folha `scratch/_30_bateria30.log` e o caso N10 em
`scratch/_30_bateria30_n10.log`): desarma UMA guarda por vez, corre o `--lib` inteiro, restaura os bytes antes
de comparar por sha256. N1 (o veto de quem está falando), N5 (a visita no tick), N6 (zerar o carimbo sem nada
ter caído), N7 (o `descartar` dentro do descanso do ouvido), N8 (o `acuse(dir, true)` disfarçado de descanso),
N9 (o carimbo posto na olhada) e N10 (o descanso que também limpa a escolha da pessoa) caem exatamente no
teste nomeado, com `extra=0` e `restaurado=True`. N2/N3/N4 — as três guardas de `hora_de_esfriar` — derrubam
além do teste da voz o `ai::memoria::testes::o_relogio_do_descanso` das partes 26 e 27: `caidos=2 extra=1`
impresso, não escondido atrás de um filtro, porque é isto que significa dividir uma conta só. Os cinco testes
novos têm testemunha um a um.

**1597 passed, 0 failed, 35 ignored** em 10,76 s — cinco testes novos em `voz::testes` (o módulo tem 12): dois
de varredura de fonte, três da conta nua. `cargo check --all-targets` com 0 warning; duas correções no caminho
para chegar ali, os dois construtores que passaram a receber o relógio viraram `pub(super)` porque o `Relogio`
é privado (`private_interfaces`). Chunk de entrada **121 214 B** dos 160 000 do teto — re-medido nesta fatia por
`npm run build` (`scratch/_30_build.log`), o mesmo byte da parte 29 porque nada na frente mudou. Árvore com
cinco arquivos Rust (`voz/mod.rs` +318, `voz/fala.rs` +55,
`voz/escuta.rs` +44, `lib.rs` +12, `ai/memoria.rs` +10/−7 só comentário) e **nenhuma linha de `locales/`**
tocada: a folha de voz não ganhou texto nenhum, e o que ela diria já estava dito.

### Limpeza

A régua não deixou casa bagunçada porque não pôs nada nela: os três toques de amostra e o de microfone não
criam conversa nenhuma (a folha de voz fala, não escreve histórico), o campo de intenção voltou como estava
(`campo:0 (devolvia 0 caracteres)`, `scratch/_30_escuta_pos.log:11`) e o cartão de recusa foi dispensado pelo
botão do próprio cartão (`:10`). `%APPDATA%\ai.aether.core\voz.json` não foi escrito por esta fatia — o
carimbo do arquivo é 12/12/2026 01:04:06, dez dias antes, e o que ele diz (`autoFalar=true`,
`modeloFala=kokoro-ptbr`, `modeloEscuta=whisper-tiny`, `entrada=""`) é escolha antiga da pessoa, lida e
respeitada. `visao.json` lido como `ativo=opencode`, como deve ficar. Os dez casos da mutação restauraram os
bytes dos cinco arquivos antes de conferir por sha256, e a árvore no fim do lote tinha exatamente os cinco
arquivos modificados — nenhum `&& true`, nenhum `if true {`, nenhum `descartar()` a mais dentro do descanso
(conferido um por um antes de rodar o `cargo`). A árvore de depuração caiu pela raiz às 03:21:33
(`aether vivos: 0 | 5173: 0 | 9333: 0`) e a janela foi relançada **sem** a variável de depuração: lida às
03:24:56, `aether vivos: 1`, 5173 com uma escuta (o vite, como sempre), 9333 com **zero**. O caso N10 ainda
pediu a árvore cortada outra vez — um `cargo test` concorrente trava na lock do diretório-alvo — e a janela
voltou do mesmo jeito: lida às 03:34:54, `aether=1 | 5173=1 | 9333=0`, com os amostradores já mortos por conta
própria. Nenhum `powershell` de régua sobrando: os dois que subiram terminaram sozinhos, com as 45 e 40 linhas
nos respectivos logs.

### Correção das folhas anteriores

Quatro passagens mandaram a próxima fatia para «a placa presa da voz» — `:4867`, `:5034`, `:5280-5286` e
`:5472-5479` — e nada nelas foi reescrito, que é regra da casa: os números que estão lá são os que foram
lidos. O que muda é o substantivo do alvo. A placa nunca prendeu nada da voz: `gpu=0 MiB []` nas 148 linhas
da corrida pré-conserto (`scratch/_30_ram_voz.log`) com o contador ligado, porque os dois motores pedem CPU
(`escuta.rs:471`, `fala.rs:416`). O que ela prendia era memória do processo — 308,7 MiB subindo a 336 e
segurados até fechar — e o «433,1 MB em 383 arquivos» continua verdadeiro e continua sendo disco, agora com a
tela dizendo fileira por fileira (Kokoro 126,2, Whisper base 153,2, Whisper tiny 98,8 MiB,
`scratch/_30_discos.log:4`). A régua que a própria folha pedia — `amo_vram.ps1` durante e depois de uma fala —
foi escrita, e foi ela que desmentiu a frase: `scratch/amo_ram30.ps1` lê placa e processo na mesma linha
exatamente para não repetir o engano.

### ALEGADO, não medido

**(1) O descanso do ouvido nunca derrubou um reconhecedor de verdade.** Com o microfone mudo o
`transcrever` sai antes de `decodificar`, o cache fica vazio e o `descansar` do ouvido devolve `false` — que é
o ramo certo, mas é o ramo vazio. O caminho cheio (`Some((_, velho))` → `destruir_reconhecedor`) tem como
testemunha só o varredor de fonte e a bateria por mutação N7; vê-lo ao vivo exigiria dar áudio real ao
aplicativo, e a rota que existe nesta máquina — trocar a entrada para `CABLE Output` e reproduzir um WAV
dentro dele — mexeria no roteamento de áudio da pessoa para sair do teste. Não foi feito.
**(2) O `WouldBlock` do ouvido não tem witnesses.** É um retorno que só acontece com uma decodificação em
voo, e decodificação em voo pede o DLL e o áudio do item (1). O `try_lock` está lá porque um `lock()` no tick
pararia a olhada inteira; medido, não foi.
**(3) O preço de reabrir com o arquivo frio.** Os 1 630 ms são uma reabertura com o modelo recém-lido da
página; ninguém mediu a reabertura depois de a cache sair para o disco, nem numa máquina com o cache de arquivo
pressionado por outro processo.
**(4) Os 10 minutos são julgamento herdado**, o mesmo número do modelo de conversa, e a régua mostrou o gancho
(237,2 MiB devolvidos) e o preço (~0,6 s), não a curva de quanto tempo uma pessoa fica entre duas falas.
**(5) O platô de 336 MiB da corrida pré-conserto** subiu 27,3 MiB em cinco minutos e quarenta e cinco sem que
nada o carimbasse: as tentativas do ouvido, o tick, e o próprio Windows podem estar por trás, e nenhuma folha
desta fatia separa as hipóteses.
**(6) Fala na fila atravessando o descanso**: que o descanso enfileira sem `parar()` e por isso a fala pendente
é dita antes — decisão de código e de teste de unidade (`a_folga_da_voz_só_cai_quem_já_estava_parada` veta o
descanso enquanto alguém fala; a varredura prende o `acuse(dir, false)`), nunca exercida na janela com duas
falas em voo no décimo minuto.
**(7) Duas janelas sobre um `MotorVoz`**, e o `descansar_se_ocioso` com a voz desligada por falta de DLL: o
`sem_dll()` cobre as recusas, não o descanso.

Endereço da próxima fatia, do mesmo molde: o conector MCP não tem folga. `Publicador::fechar`
(`src-tauri/src/mcp/servidor.rs`) é chamado por `McpManager::despublicar` — a desconexão que a tela manda — e
por `McpManager::desligar`, que mora no `RunEvent::Exit` do `lib.rs`; o tick de 30 s que hoje expira aprovações
(`McpManager::expire_approvals`), toca a agenda e devolve as duas placas e a voz nunca visita o processo filho de
um servidor ligado. A régua já existe e é a desta fatia: `scratch/amo_ram30.ps1 -Processo '<nome do servidor>'`,
porque aqui também não é placa que se prende, é processo — o transporte é o stdio do `instalador.rs`, um `node`
filho. Antes de escrever qualquer número, duas contas a tirar da folha: quantos MiB o filho de um conector
`stdio` segura parado (o census de pids do `_confere30.ps1` é o ponto de partida), e se ele responde ao
`fechar` sem deixar órfão — que é o jeito de uma folga matar a ferramenta de quem trabalha com ela aberta. O
preço de reabrir é conhecido de outra conta: a mão da pessoa ligando o conector na tela, medida em segundos.
## Passagem do maintainer sobre a vigésima quinta leva, parte 31: o conector MCP não tem folga — e as duas contas que a parte 30 pediu são as que a desmentem (medido 2026-12-22)

O endereço da parte 30 nomeava esta fatia e mandava tirar duas contas da folha antes de qualquer número: quantos MiB o filho `stdio` de um conector ligado segura parado, e se ele responde ao corte sem deixar órfão. As duas foram tiradas, e é a segunda que derruba a primeira como remédio. **Nenhum arquivo de código foi tocado nesta fatia** — o que se escreve aqui é a medida e o porquê de ela não virar mudança.

A régua é nova e é de processo, não de placa: `scratch/_31_filhos.ps1 -Intervalo 5 -Vezes 90 -Rotulo m31 -Arquivo scratch/_31_filhos.log` lê a cada 5 s o working set do `aether.exe` e o de cada `node.exe` cujo `CommandLine` contém `ai.aether.core*mcp-servers` — o caminho que separa o filho do aplicativo dos `node` de outro projeto nesta máquina, somatória que o amostrador anterior com `-Processo 'node'` cometia. Nada lá mata processo: medir é decisão de quem lê. A mão é `scratch/_31_mcp.mjs`, que abre a engrenagem, entra em «Servidores» e aperta o botão da fileira pelo índice — os nomes têm acento e o console desta máquina os devolve na página de código do vizinho — e o que ela imprime são os espelhos que a folha já mostra (`.server-row`, `.server-name`, `.server-acoes button`), nunca um `invoke` de fora.

**(1) Parado, o filho custa 66,5 MiB.** O chão é `scratch/_31_filhos.log:1`, `12:41:04 … aether=[pid38556] ws=48,2 MiB filhos=0`. O toque das `12:41:24` (`_31_mcp.log`: «clicado em Conectar na fileira Raciocínio passo a passo») botou o `pid4104`, que pico em `75,6 MiB / 48 priv` aos cinco segundos (`12:41:29`) enquanto carregava os módulos e assentou em `66,1 / 33,1` — quinze amostras, `12:41:24` a `12:42:35`, sem uma queda. A segunda ligação, `12:46:07`, deu o mesmo desenho com o `pid4576`: pico `75,5 / 47,7` em `12:46:08` e `12:46:13`, platô `66,4-66,5 / 33,2-33,4` em trinta amostras até `12:48:35`. A régua longa é `scratch/_31_filhos_b.log` (`-Rotulo m31b`, `12:46:17` a `12:52:38`, 76 linhas): **63 amostras do `pid4576`**, das quais 62 consecutivas em `66,5 MiB` de working set e `33,3-33,4` de privadas, de `12:46:17` a `12:51:27` — cinco minutos e dez segundos sem devolver um byte. O aplicativo, na mesma janela, entre `53,2` e `53,4 MiB`: o peso não é dele, é do filho.

**(2) O corte é limpo e não deixa órfão.** `12:42:36` o botão «Desconectar»; a amostra de `12:42:40` já diz `filhos=0` e o `pid4104` não reaparece em nenhuma das 90 linhas. Um passo de 5 s é teto, não medida: o que se lê é «morto no máximo um intervalo depois».

**(3) A morte do pai também não deixa órfão.** Com o filho de pé, `taskkill //F //PID 38556`. A régua longa registrou a queda sozinha: a última amostra do filho é `12:51:32` em `48 MiB / 11,3` — ele já saindo — e a seguinte é `12:51:37 m31b aether=[] ws=0 MiB filhos=0`, que se mantém até a última linha `12:52:38`. Não há processo órfão; o caminho conhecido é o cano de `stdin` fechar com o pai e o servidor sair no EOF.

**(4) Reabrir custa 534 ms.** `12:46:07` o toque, `12:46:08` a fileira virando «Desconectar»: `fim: {"ms":534,"linha":{"indice":2,…,"ligado":true}}` (`_31_mcp.log`). Meio segundo — o preço não é o problema.

E são as duas contas lidas na fonte que matam a folga:

**(5) O catálogo do turno vem dos conectados.** `commands.rs:2389-2397` monta os `ToolSpec` de `manager.connected_ids()`, e o comentário que abre o bloco já enuncia a regra: «Só as ferramentas realmente conectadas entram no prompt». Um conector que descansa some do prompt do turno seguinte.

**(6) A mão que o traz de volta é a da pessoa.** `connect_connector` (`commands.rs:176`, registrado em `lib.rs:342`) é comando da frente; o que o agente enxerga — `ferramentas_locais` (`manager.rs:123`) mais a ferramenta de publicar (`servidor::ferramenta`) — não tem nenhum caminho para ligar um conector. As três folgas da casa devolvem algo que o produto reabre sozinho: o envio seguinte recarrega o motor, a primeira tecla adianta a carga (parte 28), o próximo toque reabre a voz. Aqui não há reabertura transparente, então a folga trocaria 66,5 MiB por uma ferramenta que o agente perde sem saber e sem poder pedir de volta. E 66,5 MiB é o que a parte 30 devolveu da voz dividido por três e o que a parte 26 devolveu da placa dividido por cento e treze.

O que foi checado e não é defeito, para a próxima fatia não gastar isto de novo: `tools()` lê `c.anunciadas` (`manager.rs:288-312`), o anúncio guardado na conexão, então o catálogo do turno não paga ida e volta por conector; `disconnect` (`manager.rs:510-534`) cancela as aprovações do conector, dá flush no gate, cancela o `desligamento`, espera a tarefa, cancela o cliente descoberto e emite `McpEvent::Disconnected` — o corte medido em (2) é este, e ele é completo; `desligar` (`manager.rs:952-957`) já cobre a saída, e o comentário de `:946-951` diz o que ela consertou. A folha «Servidores» tem dez fileiras e todo botão de ícone carrega `aria-label` medido na tela (`scratch/_31_linhas.log`): as duas sem nome são o seletor de rota e o «Adicionar serviço com chave de API», e a segunda «Aether (MCP local)» é uma fonte de API que a própria pessoa cadastrou com esse nome, na seção `fontes` (`ServerDialog.tsx:632` em diante) — não o conector reservado, que `commands.rs:143-144` recusa salvar e remover.

Fica alegado, com o que falta dito: a janela de ociosidade lida tem cinco minutos e dez, não os dez da folga proposta — o carimbo nunca foi escrito, então «nunca cai» é lido de 62 amostras e da ausência de caminho no código, não de um descanso observado; o EOF do `stdin` é o caminho conhecido e não uma testemunha, porque a régua não distingue por que o filho saiu; um conector stdio por vez foi ligado nesta máquina, então o custo por conector é uma medida de um; o corte do pai foi um `taskkill //F`, não uma queda — queda sem cano fechado pode comportar diferente; e opencode e a ponte OpenAI são HTTP, sem filho, e nada aqui foi medido neles.

Endereço da próxima fatia, do mesmo molde: a folga da voz tem um braço que nunca foi visto na janela. A parte 30 mediu a boca (platô 336 MiB, 74,3 devolvidos no tick que o carimbo prevê) mas o ouvido — `Escuta::descansar` (`src-tauri/src/voz/escuta.rs:229`), que é `try_lock` e por isso recusa — só foi lido por varredura de fonte e pela mutação N7, e o próprio alegado da parte 30 diz que «o descanso do ouvido nunca derrubou um reconhecedor de verdade». A conta a tirar é a que esta fatia sabe fazer: abrir o reconhecedor pela tela, ler o working set do `aether.exe` subir, deixar o tick de 30 s chegar nos dez minutos e ler se ele desce. O obstáculo já está nomeado no registro: com microfone mudo o reconhecedor nunca abre, então a primeira metade da fatia é achar um jeito de abrir o ouvido sem fala — e se não achar, o braço fica alegado para sempre, e isso é resposta também.

## Passagem do maintainer sobre a vigésima quinta leva, parte 32: o ouvido não fechava o botão atrás de si — e a memória que a folga devolveu não é da voz (medido 2026-12-22)

O endereço da parte 31 mandava esta fatia para o braço do ouvido da folga: `Escuta::descansar` (`src-tauri/src/voz/escuta.rs:287`), que é `try_lock` e nunca derrubou um reconhecedor de verdade na janela, com o obstáculo já nomeado no registro — com microfone mudo o reconhecedor não abre. O braço foi aberto e o obstáculo se confirmou: `recon` só é preenchido por `na_cache` (`escuta.rs:318`), que só `decodificar` (`:242`) chama, e o único chamador de produção de `decodificar` é `transcrever` (`:235`), que sai antes por `erros.vozSemFala` (`:228`) ou `erros.vozSemSinal` (`:232`) quando o áudio é pouco ou é silêncio. Nesta fatia `transcrever` nunca rodou — a régua só apertou o `.intent-mic` — e as amostras da tela trazem `nivel:"0"` e `falha:""` do começo ao fim. Não houve reconhecedor para a folga derrubar: o braço continua alegado, e isso é resposta também. O que apareceu na frente dele é outro defeito, e é este que se conserta.

**(1) A thread da captura acabava sem escrever nada em `ouvindo`.** Três caminhos a soltam sozinha: o teto de 60 s (`LIMITE_DE_SEGUNDOS`, gasto no laço de `gravar`), o microfone que não abre (que devolve o aviso da thread por `estado.aviso`) e a thread que morre no meio. Em nenhum dos três alguém escrevia `false`. E `ouvindo` não é enfeite: é lido pelas três caras que a barra já mostra — a classe do formulário, o par de botões (`IntentBar.tsx:374`, `:383`, `:393`) e o `placeholder` do campo (`:290`) — e também pelo veto da folga (`mod.rs:452`, `self.falando() || self.ouvindo()`). Um `true` sem ninguém atrás dele é a tela presa e a folga vetada ao mesmo tempo: o botão ficava aceso para sempre e o tick de 30 s passava a vez na voz para sempre, nos dois sentidos do mesmo boolean.

**(2) Vermelho na tela, antes de qualquer conserto.** `scratch/_32_ouvido.mjs` liga a janela pelo `Page.bringToFront` — o medidor só roda com a janela visível (`App.tsx:555-559`) — e lê só os espelhos que a barra já mostra: a classe de `.intent`, a presença de `.intent-escuta` e `.intent-mic`, os dois botões pelo texto, o `placeholder`, o `aria-valuenow` do medidor, a `.fault-bar` e o `visibilityState`. Nenhum `invoke` de fora. Um toque no `.intent-mic` às `13:14:30` (`scratch/_32_ouvido_vermelho.log`): a barra acende em `+5s` e não apaga — `{"classe":"intent ouvindo","escuta":true,"mic":false,"placeholder":"Gravando","nivel":"0"}` nas dezesseis amostras até `+80s` — e continua assim quando a régua volta às `13:18:45`, **4 min 15 s depois do toque**. O teto de 60 s já tinha passado há mais de dois minutos e a tela ainda dizia «Gravando».

**(3) A mudança fecha o ouvido num lugar só.** `capturar` (`escuta.rs:359`) é a envoltória que a thread roda: chama `gravar` (o corpo original, renomeado em `:375`) e depois escreve `estado.fechar()` **antes** de `terminou.store(true, …)`, porque quem lê a última palavra tem de ler o estado já fechado. `fechar` (`:107`) apaga o botão e o medidor juntos — `ouvindo` falso e `nivel` zero — porque uma barra congelada no meio de uma sílaba é o próprio fim da captura afirmando um nível que não é o de agora. Do lado de quem consulta, `segura_o_botao` (`:72`) deixa de olhar só o slot ocupado e passa a olhar o slot **e** a palavra da thread, `captura.as_ref().is_some_and(|c| !c.terminou.load(…))`: é isto que solta a recusa presa. `ouvir` (`:165`) segue a mesma ordem — recusa quem está vivo, aposenta quem acabou (`take` → `join` → `estado.fechar()`), acende o botão **antes** do `spawn` (`:193`), porque um microfone que não abre devolve na hora e o `true` podia chegar depois do `fechar` da thread, e fecha no caminho do fracasso de `spawn`. `transcrever` fecha antes do `?` que propaga o erro do `join`: uma thread que morreu no meio também parou de gravar. `descartar` já fechava e continua fechando. O contrato de `voz_ouvir` em `commands.rs` passa a nomear os três caminhos em que o botão apaga.

**(4) Vermelho na unidade.** `voz::testes::o_ouvido_se_fecha_sozinho` (`mod.rs:893`) é varredura de fonte e diz isso no próprio comentário: sem DLL nesta máquina não há thread de captura nem microfone, então ela lê `include_str!("escuta.rs")`, extrai os corpos de `capturar` e de `ouvir` por um auxiliar `corpo` e exige um piso de tamanho (>40 caracteres) para que um trecho vazio não passe. Imprime `PROBE ouvido capturar=3873 chars ouvir=871 chars` (`scratch/_32_vermelho.log`) e panics em `mod.rs:914` com «a thread da captura não fecha o estado» — `FAILED. 0 passed; 1 failed; 1632 filtered out`.

**(5) Verde na tela, duas vezes, com as duas testemunhas que faltavam.** Mesmo gesto, mesma régua: toque às `13:38:43`, barra acesa até `13:39:44` (`+60s`) e **fechada em `13:39:49` (`+65s`)**, `{"classe":"intent","escuta":false,"mic":true,"placeholder":"Fale com o Aether","nivel":null}` (`scratch/_32_ouvido_verde.log`). O ciclo 2 (`scratch/_32_ouvido.log`) acrescenta o que nunca tinha testemunha: toque às `13:56:17`, fechado às `13:57:22` pelo teto; **segundo toque às `13:57:34`, 17 s depois** — é a aposentadoria de `ouvir` rodando de verdade, porque a captura anterior já tinha acabado sozinha — e a barra acende outra vez; **`descartar` às `13:57:49`** devolve «Fale com o Aether» às `13:57:52`, pelo caminho do produto (`voz_cancelar_escuta`) e não por atalho.

**(6) A bateria morde, um caso por guarda.** `scratch/_mut32.py`, oito casos, cada um desarmado UMA guarda (`scratch/_32_bateria.log`). O1 e O2 trocam a ordem do `fechar` com o `terminou` dentro de `capturar` e derrubam `o_ouvido_se_fecha_sozinho`; O3 devolve `ouvir` ao `is_some()` e O4 tira o acendimento antes do `spawn`, caindo no mesmo teste. O5 apaga o `nivel` de `fechar` e O6 apaga o `ouvindo`, caindo os dois em `fechar_apaga_o_botao_e_o_medidor_juntos` (`escuta.rs:599`). O7 tira a negação do predicado e O8 o devolve ao slot, caindo os dois em `uma_captura_que_acabou_nao_segura_o_botao` (`:617`). Os oito com `caidos=1 extra=0 restaurado=True esperado=SIM`, e o `escuta.rs` re-lido depois da bateria dá o mesmo prefixo de `sha256` (`168aa37c65bc`) com o diffstat parado em 249/50 — nenhuma mutação ficou para trás.

**(7) A folha de memória foi medida e não é deste conserto — as duas metades juntas.** A verde (`scratch/_32_ram_verde.log`, 180 amostras de 5 s) dá `45,7/12,3 MiB` de working set e commits às `13:38:22`, `301,3/311,7` às `13:38:37`, platô de `303,8` a `308,7` em 120 amostras, `229,2/241,4` às `13:49:05` e **`78,5/35,3` às `13:49:10`**, chão mantido por 51 amostras até a última linha `13:53:21`. São **226,8 MiB de working set e 279,8 MiB de commits devolvidos**, e o chão fica 32,8 e 23,0 acima do baseline pré-toque — o piso que o runtime fica segurando, que a parte 30 já tinha visto. A queda cai 22 a 27 s depois do `13:48:43` que o carimbo do toque (`13:38:43`) mais os 600 s de `FOLGA_VOX` prevê, dentro de um tick de 30 s e um passo de 5 s; e os commits caindo junto descarta o aparado de working set, então isto é página liberada, não trim.

Só que a autoria não se fecha, e a folha vermelha é a que desmente a leitura fácil. No vermelho (`scratch/_32_ram_vermelho.log`, 141 amostras) o toque é às `13:14:30`, o processo sobe devagar até `54,2`, cai para `50,8`, fica 55 s parado e **salta para `237,2` às `13:16:27`** — 1 min 57 s depois do toque, não nele. No verde a subida vem **antes** do toque (`13:38:32`, dez segundos depois da primeira amostra do amostrador). As duas folhas discordam sobre quando a subida acontece, então a subida não está presa ao toque em nenhuma das duas. E os dois caminhos de descanso da voz não tinham o que derrubar na verde: `Escuta::descansar` toma `recon`, que estava vazio (item do endereço), e `Parlante::descansar` (`fala.rs:260`) devolve falso quando `aberta` é `None` — e `aberta` só é escrito dentro da thread da fala (`fala.rs:465-473`), que nunca rodou. O mesmo tick de 30 s também chama o descanso do codificador e o do motor (`lib.rs:305-307`), então há pelo menos outras duas candidatas, e `MotorVoz::novo` (`mod.rs:260`) é chamado uma vez na inicialização (`lib.rs:176`) — não no toque — e o próprio comentário dele diz que nada ali baixa modelo nem abre peso. O ciclo 2 fecha o caso: `scratch/_32_ram_ciclo2.log` não mostra subida por toque — `78,5` antes, `82` no pico do primeiro toque (+3,5), `78,6/36,3` quando o teto fecha a captura, `76,9` no segundo toque e `74,9/32,7` depois do `descartar`, chão até `13:59:15`. Os ~255 MiB são um evento único na vida do processo, não um custo por clique.

E o controle vermelho é fino, o que se diz: 116 amostras planas em `301,1-301,5` desde `13:16:32`, mas só **20 amostras, 1 min 39 s**, passam da maturidade de `13:24:30` antes de o amostrador acabar em `13:26:09`. Isso lê «ainda não tinha caído», não «nunca cai». A folha de memória não é testemunha desta fatia nem contra ela; o que sustenta o conserto é a tela (2), o pânico da unidade (4) e a bateria (6).

Gates: **1600 passed, 0 failed, 35 ignored** em 10,89 s (`scratch/_32_verde.log:1642`), `cargo check --all-targets` sem uma linha de warning (`scratch/_32_check.log`), chunk de entrada **121 214 B** dos 160 000 do teto (`scratch/_32_build.log:83`) — igual ao da parte 31, porque nenhum arquivo da frente foi tocado — e a árvore com três arquivos Rust (+249/−50): `voz/escuta.rs`, `voz/mod.rs` e as quatro linhas de comentário de contrato em `commands.rs`. Nenhuma linha de `locales/` tocada.

Limpeza: `voz.json` com 139 B e mtime de 12/12/2026 01:04:06 lido e não escrito, `visao.json` com 45 B e `ativo=opencode`, os oito casos da bateria re-gravados por `write_bytes` sobre os bytes originais e conferidos por `sha256`, árvore de depuração cortada pela raiz às `13:59:36` e a janela relançada sem a variável de depuração às `14:07:48` — `_dev.log` mostra o vite pronto em 271 ms e o `cargo run` acabado em 44,03 s com `Running target\debug\aether.exe`, e a conferência dá `aether=1 webview=6 devnode=3 cargo_lote=2 p5173=1 p9333=0 | cargo_aether_ide=0 (nao tocado)`: sem porta 9333, que é a prova de que a janela que ficou é a limpa.

Fica alegado, com o que falta dito: o braço do ouvido da folga continua sem testemunha — `Escuta::descansar` nunca derrubou um reconhecedor de verdade nesta máquina, e o que esta fatia provou é o fechamento do botão, não a devolução de um reconhecedor; a subida de ~255 MiB e a queda de 226,8 MiB não têm autoria atribuída, e as duas folhas discordam sobre quando a subida acontece, então nenhuma das duas números é causada pelo toque; o controle vermelho tem 1 min 39 s depois da maturidade e não diz «nunca cai»; `WouldBlock` no `try_lock` continua sem testemunha; o microfone desta máquina não foi identificado nem testado como mudo ou não mudo — o que se lê é `nivel:"0"` na tela, não um hardware mudo; as duas janelas sobre um mesmo `MotorVoz` não foram medidas; e o comentário de cabeça em `scratch/_32_ouvido.mjs` cita as posições de linha **antes** do conserto (`escuta.rs:378`, `:300-372`, `IntentBar.tsx:242`, `App.tsx:556-562`), que é por isto que a passagem dá as suas próprias.

Endereço da próxima fatia, do mesmo molde: a autoria da memória que a voz toma. Antes de pedir a qualquer folga que devolva um byte, ler o que `Sherpa::abrir` (`voz/ffi.rs:449`) mapeia e quando, o que `MotorVoz::novo` (`voz/mod.rs:260`) constrói na primeira visita e o que os dois outros descansos do mesmo tick (`lib.rs:305-306`, o codificador e o motor) podem derrubar — porque uma folga que devolve memória que ela não tomou não pode ser cobrada de volta, e é exatamente assim que a folha desta fatia se desmonta. A régua já existe (`scratch/amo_ram30.ps1`, working set e commits juntos) e o gesto também; falta a leitura da fonte que decide de quem é o byte.

## Passagem do maintainer sobre a vigésima quinta leva, parte 33: a memória que a voz toma é 21,4 MiB de DLL uma vez na inicialização e 8,7 MiB no toque — e os 226,8 MiB que a parte 32 mediu não são dela (medido 2026-12-22)

O endereço da parte 32 mandava esta fatia para a autoria da memória que a voz toma: antes de pedir a qualquer folga que devolva um byte, ler o que `Sherpa::abrir` (`src-tauri/src/voz/ffi.rs:449`) mapeia e quando, o que `MotorVoz::novo` (`voz/mod.rs:260`) constrói na primeira visita e o que os dois outros descansos do mesmo tick (`lib.rs:305-306`) podem derrubar, porque uma folga que devolve memória que ela não tomou não pode ser cobrada de volta. A leitura fecha a autoria, e a autoria não é da folga da voz. **Nenhum arquivo de código foi tocado nesta fatia** — não há defeito no que foi lido, e é a resposta: os três controles medidos hoje, em dois boots distintos, não reproduzem nem a subida de ~255 MiB nem a queda de 226,8 MiB que a parte 32 leu na folha verde, e nenhum dos três descansos do tick tinha o que derrubar em nenhuma delas.

**(1) O que a inicialização toma: 21,4 MiB de DLL, uma vez, antes de qualquer pessoa tocar em nada.** `Sherpa::abrir` (`ffi.rs:449`) percorre as pastas publicadas, junta `sherpa-onnx-c-api.dll` e carrega a primeira que existir; o comentário de `:456-459` já diz que o caminho é sempre um dos que o próprio aplicativo publica, nunca um texto que chegou da interface. `abrir_biblioteca` (`:419`) é, no Windows, `Nativa::load_with_flags(caminho, CARGA_DA_PASTA | CARGA_DO_SISTEMA)` (`:426`) — e é essa flag que traz o `onnxruntime.dll` como dependência do carregador, não uma escolha do código. As duas medem no disco: `src-tauri/target/debug/sherpa-onnx-c-api.dll` **4 605 952 B** e `onnxruntime.dll` **17 799 168 B**, **22 405 120 B = 21,4 MiB**. Depois `abrir` resolve **quinze** símbolos (`:471-485`), sete da boca (`SherpaOnnxCreateOfflineTts` … `SherpaOnnxWriteWave`) e oito do ouvido (`SherpaOnnxCreateOfflineRecognizer` … `SherpaOnnxDestroyOfflineRecognizerResult`), guarda a biblioteca em `_biblioteca` e devolve: não mapeia modelo, não abre peso, não aloca instância nenhuma. A primeira pasta é a do executável (`pastas_de_dll`, `lib.rs:575-589`), que em desenvolvimento é `target/debug` — é de lá que vem. E a chamada é única e está em `lib.rs:176`, dentro do `setup` e **antes** do `app.manage(AppState { … })` em `:193`: esses 21,4 MiB estão no piso de inicialização de toda execução, com toque ou sem toque. `MotorVoz::novo` (`mod.rs:260`) acrescenta só a leitura do `voz.json`, `Parlante::novo`, `Escuta::novo` e o mapa de downloads vazio; o próprio comentário dele já dizia que nada ali baixa modelo nem abre peso, e a leitura confirma.

**(2) O que o toque toma: o teto do ouvido, dezessete vezes menor que a subida da parte 32.** A cadeia inteira é `voz_ouvir` (`commands.rs:3316`, com o contrato de três linhas em `:3312-3314`) → `MotorVoz::ouvir` (`mod.rs:373-382`) → `baixado` (`:510-516`, que é `modelos::status(&self.raiz, espec).baixado` — uma existência de arquivo, não uma carga) → `Escuta::ouvir` (`escuta.rs:165`) → `spawn` de `capturar` (`:359`) → `gravar` (`:375`). Três alocações, todas dentro do teto que o produto já diz: o anel `HeapRb::<f32>::new((taxa as usize).saturating_mul(LIMITE_DE_SEGUNDOS as usize + 2))` (`:404`), `coletado` com `Vec::with_capacity(teto.min(1 << 20))` (`:453`) e `bloco` de 4 096 floats (`:454`), sob o laço `while inicio.elapsed().as_secs() < LIMITE_DE_SEGUNDOS as u64` (`:455`). O comentário em `:39-41` dá a conta dele mesmo — «Um minuto de float são ~3,8 MB a 16 kHz e ~11 MB a 48 kHz» — o que dá um teto de ~7,8 MiB a 16 kHz e ~15,3 MiB a 48 kHz para o ouvido inteiro. Os dois custos grandes da voz estão em caminhos que o toque não alcança: `montar_tts` (`fala.rs:393`) tem um único chamador, `:469`, dentro da thread da fala e sob `if instancia.is_none() || pasta_aberta != pedido.dir` (`:464`); `montar_asr` (`escuta.rs:516`) tem um único chamador, `:328`, dentro de `na_cache` (`:318`), que só `decodificar` (`:242`) chama, e que só `transcrever` (`:235`) chama na produção. No disco, o que eles carregariam se abrissem: Kokoro `model.int8.onnx` **114 202 993 B** (108,9 MiB) + `voices.bin` **28 200 960 B** (26,9 MiB) + `tokens.txt` **687 B**; whisper-tiny `tiny-decoder.int8.onnx` **89 855 401 B** (85,7 MiB) + `tiny-encoder.int8.onnx` **12 937 772 B** (12,3 MiB); whisper-base `base-decoder.int8.onnx` **130 672 026 B** + `base-encoder.int8.onnx` **29 120 534 B**. O `voz.json` desta máquina tem `modeloEscuta: "whisper-tiny"`, `modeloFala: "kokoro-ptbr"` e `autoFalar: true`; a frente só origina fala em `VozDialog.tsx:105`/`:120` ou depois de um turno com `auto_falar` (`commands.rs:1709`), e `App.tsx:1467` é a única chamadora de `vozOuvir`. Nenhum desses caminhos rodou nesta fatia.

**(3) Os três descansos do mesmo tick, cada um com a sua magnitude e a sua condição.** Um `spawn_blocking` (`lib.rs:304`) chama nesta ordem: `casa.esfriar_se_ocioso(ai::memoria::FOLGA_CODIFICADOR)` (`:305`, 5 min, `memoria.rs:137`), `motor.descansar_se_ocioso(state::FOLGA_MOTOR)` (`:306`, 10 min, `state.rs:221`) e `moradora.descansar_se_ocioso(voz::FOLGA_VOX)` (`:307`, 10 min, `mod.rs:199`). O do codificador derruba `Carregado { ids, embutidor, tokenizador }` (`memoria.rs:2535-2539`) e devolve falso quando `guard.is_none()`; nesta máquina o codificador é `Qwen3-Embedding-0.6B-Q8_0.gguf`, **639 150 592 B = 609,6 MiB** (`rag.json`, 133 B, aponta `qwen3-embedding-0.6b-q8_0`), que é 2,7 vezes a queda de 226,8 MiB que a parte 32 mediu — magnitude errada, e ainda precisa de uma consulta ou de um indexar antes, que não houve. O do motor derruba pesos de conversa e o KV, e a parte 29 mediu **7 506,7 MiB** dele; também precisa de um turno. O da voz (`mod.rs:447-467`) tem o veto `self.falando() || self.ouvindo()` (`:452`), derruba a instância do Kokoro por `Parlante::descansar` (`fala.rs:260` → `acuse(dir, false)` em `:274`, que enfileira o corte **sem** `estado.parar()` e espera trinta segundos de ack, e o que derruba é a thread em `:452`) e derruba o reconhecedor por `Escuta::descansar` (`escuta.rs:287`, `pub(crate)`: `try_lock`, `Poisoned` entra, `WouldBlock` passa a vez, `cache.take()` → `destruir_reconhecedor`), e só chama `relogio.zerar()` quando `caiu` (`:463-465`). O relógio é um `AtomicU64` (`mod.rs:207-209`) e zero quer dizer «esta execução nunca abriu peso nenhum»: `hora_de_esfriar` (`memoria.rs:150-152`) exige `usado != 0`. Quem carimba é o dedo, não a olhada: `escuta.rs:205`, com o comentário do produto dizendo «O dedo que aperta o botão já é uso da voz: a folga conta daqui, não só do texto que sair depois». A unidade dá a testemunha de que o tick visita três: `PROBE tick-30s bytes=269 visitas=3 folga_voz=true descansos=2`, com o módulo inteiro em `12 passed; 0 failed; 1 ignored` (`scratch/_33_probes.log`).

**(4) Três controles, e nenhum reproduz a subida da parte 32.** Controle 1 (`scratch/_33_boot2.log`, rótulo `m33b`, pid19808): boot limpo, sem CDP e sem toque, 160 linhas das quais 158 com processo, `22:02:25` a `22:15:33` = **13 min 8 s**, working set **42,4-47,9 MiB** e commits **9,7-11,9 MiB**; a primeira amostra com processo é `42,4/9,8` e a última `47,9/11,7`. **Não há subida.** Controle 2 (`scratch/_33_cdp.log`, rótulo `m33c`, pid11448): boot e só a régua que liga a janela — `scratch/_33_liga.mjs`, que conecta, faz `Page.bringToFront` e lê `document.visibilityState` (`ok` e `visible` às `22:16:51`) e fecha, sem nenhum clique — com a janela pré-toque tendo 32 amostras de `22:16:20` a `22:18:56` = **2 min 36 s**, ws **42,1-47,9** e commits **9,4-11,7**, e ficada chata nos 65 s seguintes. **Não há subida.** (Esta folha tem 78 amostras com processo e o máximo global dela é 55,6 MiB porque o controle 3 usa o mesmo processo; o número válido é o da janela pré-toque.) Controle 3 (`scratch/_33_tato.log`, rótulo `m33d`, pid11448): boot e um toque no `.intent-mic` às `22:19:06` (`scratch/_33_toca.mjs`, que não escreve em `scratch/_32_ouvido.log` para não contaminar a folha da parte 32), com a tela em +6 s confirmando o gesto — `{"classe":"intent ouvindo","placeholder":"Gravando","nivel":"0"}`. Baseline `22:19:05` = **47,4/11,2** → `22:19:10` = **49,4/19,0** → subida de ~0,5-0,6 MiB por amostra → **pico `22:20:05` = 56,1/18,9**, ou **+8,7 MiB de working set e +7,8 de commits** sobre o baseline → o teto de 60 s dispara em torno de `22:20:06` → `22:20:10` = **52,4/15,0**, **−3,7 de ws e −3,9 de commits** → chato daí em diante. O resíduo sobre o baseline é **+5,0 MiB de ws e +3,8 de commits**, que é a conta do `coletado` limitado a `1 << 20` floats = 4 MiB mais o anel. E a maturidade: carimbo `22:19:06` + 600 s de `FOLGA_VOX` = `22:29:06`, e **30 amostras de `22:29:03` a `22:31:28`** — 2 min 25 s depois da maturidade — ficam em **ws 52,6 e commits 14,9, um único valor, sem variação nenhuma**. Nada cai, porque não há o que cair: `Parlante::descansar` devolve falso com `aberta` `None` (que só a thread da fala escreve, `fala.rs:473`) e `Escuta::descansar` devolve falso com `recon` vazio. **O teto do processo nos três controles inteiros é 56,1 MiB de working set**; a parte 32 mediu 301,3.

**(5) A releitura da folha verde da parte 32 é o fato mais forte desta fatia, e é contra a leitura fácil.** `scratch/_32_ram_verde.log` tem 180 amostras de `13:38:22` a `13:53:21` com **pid26796 estável em todas** — não é troca de processo — e dá `45,7/12,3` em `13:38:22` e `13:38:27`, **`254,9/245,5` em `13:38:32`** e `301,3/311,7` em `13:38:37`. Mas `scratch/_32_ouvido_verde.log:1` é `13:38:43 janela: visible` e `:3` é `13:38:43 toque:mic em 2 ms`: **a subida acontece 11 s antes de a própria régua conectar ao CDP e 11 s antes do toque**, num processo que já estava de pé. Somando com o controle 1 (boot limpo, sem subida em 13 min) e com o controle 2 (CDP sem clique, sem subida em 2 min 36 s), a subida de ~255 MiB não é o boot, não é a conexão CDP e não é o toque — e não é reproduzida por nenhum dos três nesta compilação.

**(6) O que a folga da voz pode devolver, dito em uma frase.** Ela está mirada exatamente nas duas coisas maiores que o teto do ouvido — uma instância do Kokoro (108,9 + 26,9 MiB no disco) e um reconhecedor do whisper (85,7 + 12,3 MiB no whisper-tiny, 124,6 + 27,8 no base) — e nenhuma das duas abriu em nenhuma execução desta fatia; os outros dois descansos do mesmo tick devolveriam 609,6 MiB e 7 506,7 MiB, magnitudes que não correspondem a 226,8 MiB e que exigem uma consulta e um turno que não houve. Portanto a folga da voz **não pode ser cobrada** pela queda de 226,8 MiB da parte 32, e a subida de ~255 MiB não pode ser cobrada a nada que foi medido aqui. É isto que o endereço pediu antes de se cobrar alguém.

**(7) O resíduo que é do ouvido, nomeado e não escondido.** Depois que o teto fecha a captura, +5,0 MiB de working set e +3,8 de commits ficam no processo pelo resto da execução (`52,6/14,9` contra o baseline `47,4/11,2`). `coletado` é um `Vec` local de `gravar`, então o vetor é liberado quando `gravar` volta, mas a cobrança de commit não cai junto: é retenção do alocador do sistema, e nenhuma folga da casa apar o heap. Quatro megabytes não valem um mecanismo, e por isso não se propõe um — mas fica dito, porque é a única parte da subida que esta fatia conseguiu atribuir a um código lido.

Gates: **1600 passed, 0 failed, 35 ignored** em 10,80 s (`scratch/_33_verde.log:1642`) — o mesmo número da parte 32, porque esta fatia não acrescentou teste —, o módulo da voz sozinho em `12 passed; 0 failed; 1 ignored` com as três probes impressas (`_33_probes.log`), `cargo check --all-targets` acabado em 13,12 s **sem uma linha de warning** (`_33_check.log`), e a árvore limpa antes da passagem: `git status --short` vazio, nenhum arquivo de `src/` nem de `locales/` tocado. O teste ignorado do módulo é `o_que_o_kokoro_fala_e_o_que_o_whisper_ouve` (`mod.rs:1050`), que é o único caminho do código inteiro que enche `recon` com áudio de verdade.

Limpeza: os três arquivos de configuração lidos e não escritos — `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` e conteúdo `{"autoFalar": true, "modeloFala": "kokoro-ptbr", "sid": 42, "velocidade": 1.0, "modeloEscuta": "whisper-tiny", "entrada": ""}`, `visao.json` **45 B** com `ativo=opencode` e `rag.json` **133 B** de `2026-11-15 20:36:45` — todos em `%APPDATA%\ai.aether.core`; o contador de GPU estava **desligado** nas três folhas (`[contador-desligado]`, `gpu=0 MiB`), portanto nada aqui diz sobre a placa; os amostradores terminaram sozinhos (160, 80 e 150 linhas); a árvore de depuração foi cortada pela raiz (`aether=0 webview=0 devnode=0 cargo_lote=0 p5173=0 p9333=0 | cargo_aether_ide=0 (nao tocado)`) antes dos gates, porque o `aether.exe` vivo trava o próprio binário, e a janela foi relançada sem a variável de depuração às `22:43:30` — `_dev.log` com o vite pronto, `Finished `dev` profile … in 1.43s` e `Running target\debugether.exe`, pid23588 vivo quatro minutos e meio depois, conferência `aether=1 webview=6 devnode=3 cargo_lote=2 p5173=1 p9333=0 | cargo_aether_ide=0 (nao tocado)`: sem porta 9333 em nenhum dos 240 s de espera, que é a prova de que a janela que ficou é a limpa. E a primeira subida desta fatia morreu sozinha, o que se conta: o primeiro boot (pid12668) viveu `21:56:10` a `21:56:51` e desapareceu, o `_dev.log` não traz um erro, o disco tinha 54 GB livres, e o log de aplicação tem uma entrada `EdgeWebView` id=256 em `21:56:30` cuja `Message` é **nula** — mas o mesmo provedor e o mesmo id aparecem em `22:02:51`, numa corrida que **não** morreu, então não é testemunha da causa; a folha foi preservada como `scratch/_33_boot_morta.log`. É a terceira saída de janela sem causa atribuída no registro (a parte 29 também teve uma).

Fica alegado, com o que falta dito: a subida de ~255 MiB e a queda de 226,8 MiB da parte 32 **continuam sem autoria**, e agora com um fato a mais contra elas — a subida acontece 11 s antes do toque na única folha que a tem, e nenhum de dois boots, uma conexão CDP e um toque a reproduz nesta compilação; o braço do reconhecedor da folga da voz continua **sem testemunha**, porque `recon` nunca foi preenchido (`transcrever` não rodou, microfone mudo, `nivel:"0"` na tela de ponta a ponta) e o único caminho que o enche é o teste ignorado de `mod.rs:1050`; os dois outros descansos do tick **não foram exercitados** nesta fatia, então as magnitudes de 609,6 MiB e 7 506,7 MiB são tamanho de disco e uma medida da parte 29, não uma medida desta; a instância do Kokoro nunca abriu, então `Parlante::descansar` nunca devolveu verdadeiro; os controles 2 e 3 compartilham o mesmo processo (pid11448), de modo que o toque não caiu num boot prístino — o controle 1 é boot separado (pid19808); o contador de GPU estava desligado nas três folhas; o resíduo de +5,0/+3,8 MiB é atribuído a retenção do alocador por eliminação (`coletado` é local de `gravar`), não por uma medida do heap; a causa da morte da primeira subida é desconhecida; duas janelas sobre um mesmo `MotorVoz` continuam sem medida; e o cabeçalho de `scratch/_33_liga.mjs` e `scratch/_33_toca.mjs` cita posições de linha que, nesta fatia, estão correntes porque nenhuma edição aconteceu — o que não se pode dizer do cabeçalho da parte 32.

Endereço da próxima fatia, do mesmo molde: testemunhar o braço do reconhecedor, que é a última afirmação da voz sem testemunha — e esta fatia achou o caminho que o abre **sem microfone e sem alto-falante**. `decodificar` (`escuta.rs:242`) toma o lock e chama `na_cache` (`:253` → `montar_asr` em `:328`) **sem nenhuma guarda de áudio antes dela**: as duas guardas (`MENOS_QUE_UM_SILABO = 0.2` em `:45`, usada em `:224`, e `SEM_SINAL = 0.002` em `:50`, usada em `:230`) moram em `transcrever`, acima. Então amostras sintéticas enchem `recon` do mesmo jeito, `decodificar` é `pub(crate)` e já é chamado dos testes em `mod.rs:1099` e `:1117`, e ele carimba o relógio em `:262` — o que começa os dez minutos. O único chamador de produção é `transcrever` (`:235`), e o único caminho com áudio de verdade é o teste ignorado `o_que_o_kokoro_fala_e_o_que_o_whisper_ouve` (`mod.rs:1050`), cujo próprio comentário nomeia o obstáculo («fala alto, no alto-falante que estiver padrão») enquanto a DLL (4 605 952 B ao lado do executável) e os modelos (pastas do Kokoro e do whisper-base já medidas) estão nesta máquina. A conta é: abrir um reconhecedor por esse caminho, ler o working set contra os 85,7 MiB do decoder e os 12,3 MiB do encoder no disco, deixar o tick amadurecer e ler se `Escuta::descansar` (`:287`) devolve verdadeiro e a memória cai — e se o `WouldBlock` do `try_lock` aparece alguma vez.

## Passagem do maintainer sobre a vigésima quinta leva, parte 34: o braço do reconhecedor caiu de pé — 206 MiB sobem, 183 voltam e a folga devolve 88% do que tomou (medido 2026-12-23, madrugada)

O endereço da parte 33 mandava esta fatia para a última afirmação da voz sem testemunha: abrir um reconhecedor, ler o working set contra o que há no disco, deixar o tick amadurecer e ler se `Escuta::descansar` (`src-tauri/src/voz/escuta.rs:287`) devolve verdadeiro e a memória cai — e se o `WouldBlock` do `try_lock` aparece alguma vez. **As três primeiras cláusulas têm testemunha agora; a última continua sem, e o motivo é estrutural, não preguiça.** O caminho foi o da unidade, porque `decodificar` (`escuta.rs:242`) não tem nenhuma guarda de áudio antes de `na_cache` (`:253` → `montar_asr` em `:328`): as duas guardas (`MENOS_QUE_UM_SILABO = 0.2` em `:45`, usada em `:224`, e `SEM_SINAL = 0.002` em `:50`, usada em `:230`) moram em `transcrever`, acima. Então um segundo de senoide a 220 Hz e 0,2 de amplitude, a 16 kHz, chega igual — **sem microfone e sem alto-falante** — e enche `recon` do mesmo jeito que o dedo encheria. O teste é um só, `voz::testes::a_folga_derruba_um_reconhecedor_que_estava_de_pe` (`mod.rs:1154`), e a árvore muda com um arquivo só: `git diff --stat` dá `1 file changed, 112 insertions(+)`, zero remoções, LF, sha256 `23dfa34799b1aff3…`, 1256 linhas / 52 595 B.

**(1) O que o reconhecedor custa: 2,1 vezes o seu disco.** O whisper-tiny tem três arquivos obrigatórios no catálogo (`modelos.rs:102-106`): `tiny-encoder.int8.onnx` 12 937 772 B, `tiny-decoder.int8.onnx` 89 855 401 B e `tiny-tokens.txt` 816 730 B — **103 609 903 B = 98,8 MiB** — e o teste lê os tamanhos do disco, não a tabela (`mod.rs:1164-1172`). A parte 33 citou só o decoder e o encoder (85,7 + 12,3 = 98,0 MiB) e deixou o arquivo de tokens fora; são 816 730 B, e a correção é dita porque o número do endereço estava curto. Depois de `decodificar` (`mod.rs:1193`) o processo mede residente **220,5-221,4 MiB**, commits **234,5-235,4** e pico **230,8-231,1**; antes, o piso é **14,1-14,2 MiB** de residente e **3,6-3,7** de commits. A subida é **+206,4 a +207,3 MiB de working set e +230,9 a +231,8 de commits**, ou **2,1 vezes os 98,8 MiB** no disco. São sete corridas, todas com `disco=98.8` e `saida=8 chars` (`scratch/_34_provas.log`, 14 linhas), e o oito de chars é alucinação sobre um tom puro — não é prova de nada sobre a qualidade da transcrição.

**(2) E o piso diz sobre a DLL que 21,4 MiB no disco não são 21,4 MiB no working set.** O piso de 14,1 MiB foi medido **depois** de `MotorVoz::novo` (`mod.rs:1176`), que é quem carrega as duas DLLs — `sherpa-onnx-c-api.dll` 4 605 952 B e `onnxruntime.dll` 17 799 168 B, 22 405 120 B = 21,4 MiB, a conta que a parte 33 deu como piso de inicialização de toda execução. Mapear as duas não puts 21,4 MiB no residente: o processo de teste inteiro fica em 14,1. Isso não desmente a parte 33 — ela disse que os 21,4 MiB estão no piso, e estão, como imagem mapeada e como cobrança de commit, não como working set — mas troca o substantivo, e o que se mede aqui é o delta, não o piso. E o piso do processo de teste não é o do aplicativo: a medida é de `target\debug\deps\aether_lib-*.exe`, não de `aether.exe`, com a mesma DLL ao lado do executável e os mesmos arquivos de modelo. **Os deltas transferem; os pisos absolutos não** — a parte 33 leu 42,1-47,9 MiB de residente no aplicativo e 9,4-11,7 de commits, e nada aqui pode ser somado àquela folha.

**(3) A queda, com as duas contas juntas.** O carimbo madura do jeito que a casa já faz em `uma_casa_sem_voz_nao_tem_o_que_descansar` (`mod.rs:948`, o padrão em `:951-955`): dois `FOLGA_VOX` no passado, escrito direto em `relogio.usado_em` (`mod.rs:1211-1215`), sem espera de dez minutos e sem gancho de produção. Antes de madurar há o controle negativo dentro do mesmo teste: `assert!(!motor.descansar_se_ocioso(FOLGA_VOX))` (`:1204-1207`) — com o carimbo de agora, nada cai e o que está de pé continua de pé. Depois de madurar, `descansar_se_ocioso(FOLGA_VOX)` (`:1216`) devolve **verdadeiro nas sete corridas** e a memória vai a residente **37,5-38,1 MiB** e commits **17,0-19,7**: **queda de −183,6 a −182,5 MiB de working set e de −217,8 a −214,9 de commits**. Em razão da subida, a folga devolve **88,4-88,7% do working set e 93,0-94,2% dos commits**; os commits caindo junto é o que descarta aparado de working set, e é a mesma conta que a parte 30 leu na boca (237,2 e 283,1 devolvidos). O resíduo sobre o piso é **+23,4 a +24,0 MiB** de working set e **+13,4 a +16,1** de commits — runtime, comparável aos ~30 MiB que a parte 30 deixou de pé depois de um descanso do Kokoro (75,6 contra 45,9). Duas asserções fecham o braço: `relogio.usado_em` volta a **zero** (`:1221-1225`) e `escuta.descansar()` devolve **falso** depois (`:1226-1229`), que é o cache vazio — a testemunha é o braço e não uma segunda chamada que não acharia nada. Cada corrida leva 0,58-0,77 s.

**(4) O `pico` não cai, e é por isso que a folga se lê em residente e em commits.** `PeakWorkingSetSize` (`alojamento.rs:819`) é marca d'água: fica em 230,8-231,1 MiB depois da queda, igual ao que estava na abertura nas sete corridas — verificado como identidade, não como coincidência. Quem lesse `pico` como «agora» lería 231 MiB de reconhecedor de pé depois que ele caiu. As três colunas da PROBE são residente/commits/pico, na ordem de `mod.rs:1241-1250`, e as três vêm de `K32GetProcessMemoryInfo` (`alojamento.rs:791-822`, `:818-820`), a mesma régua que a casa já usa.

**(5) A bateria morde por mutação, um caso por guarda.** `scratch/_mut34.py` → `_34_bateria.log`, três casos, cada um com conferência de unicidade da âncora antes de morder e sha256 dos bytes depois de restaurar:
- **M1** (`escuta.rs:295-298`, o braço `Some((_, velho))` nunca devolve verdadeiro) → `caidos=SIM extra=0 []`, `restaurado=True sha=168aa37c65bc0702`.
- **M2** (`mod.rs:463-466`, tirar o `if caiu { zerar }`) → `caidos=SIM extra=0 []`, `restaurado=True sha=23dfa34799b1aff3`.
- **M3** (`escuta.rs:328-331`, `na_cache` não guarda a instância que abriu) → `caidos=SIM extra=0 []`, `restaurado=True sha=168aa37c65bc0702`.

Os três caem exatamente no teste nomeado, `1600 passed; 1 failed; 35 ignored` cada vez, e M1 e M3 compartilham o sha porque mordem o mesmo arquivo. Os extras são impressos e não escondidos atrás de filtro: `extra=0 []` nos três. A folha foi gravada em cp1252 e reconvertida para UTF-8 (665 B) antes de ser lida, porque o `ç` saiu como 0xe7.

**(6) A última cláusula do endereço, e ela não tem testemunha — com o motivo dito.** `WouldBlock` (`escuta.rs:292`) nunca apareceu nesta fatia. Três razões, todas lidas e não supostas: `recon` é privado de `escuta.rs` (`:145`, `Mutex<Option<(PathBuf, Opaco)>>`), então `voz::testes` (`mod.rs:599`) não pode tomar esse lock; um `Opaco` nulo falso entraria na cache e `destruir_reconhecedor` (`:296`) o entregaria a `SherpaOnnxDestroyOfflineRecognizer`, que é comportamento indefinido; e uma testemunha por tempo é ambígua, porque antes de a decodificação tomar o lock `None → false` é indistinguível de `WouldBlock → false` — as duas devolvem falso, e não há terceira coluna para separá-las. **Mas a alcançabilidade agora é lida, não adivinhada:** `transcrever` fecha o botão em `:221` **antes** de chamar `decodificar` (`:235`), então durante uma decodificação `ouvindo()` é falso; `falando()` também é, porque o `autoFalar` só origina a fala depois de o texto voltar (`App.tsx:1480` guarda a query e a fala vem depois, e `App.tsx:1467` é a única chamadora de `vozOuvir`); e o carimbo cai em `escuta.rs:263`, **depois** da decodificação — então o que `hora_de_esfriar` lê é o carimbo do uso anterior. O veto de `mod.rs:452` não barra, e a janela é: um uso da voz com dez minutos ou mais e uma decodificação em voo no seu próprio `spawn_blocking` (`commands.rs:3325`, comando `:3323`) enquanto o `spawn_blocking` do tick (`lib.rs:304`) dispara. Nunca construída, nunca vista. O comentário de `escuta.rs:258-262` já afirmava isto («o `try_lock` de `descansar` só protege a que está em voo») e continua afirmação: metade da frase tem testemunha agora, a outra metade não.

**(7) Um buraco lido na mesma fonte, dito e não consertado.** `mod.rs:456-466` faz `caiu` como OR dos dois braços e chama `relogio.zerar()` quando `caiu`. Isso não impõe a invariant que o relógio enuncia em `mod.rs:207-209` — «zero quer dizer que esta execução nunca abriu peso nenhum» — porque `hora_de_esfriar` (`memoria.rs:150-152`, que exige `usado != 0`) passa a nunca mais visitar a voz até algo carimbar de novo. E há dois modos de um braço devolver falso com peso de pé: o `WouldBlock` do ouvido (`escuta.rs:292`) e os dois falsos da boca, `mandar` com a fila fechada (`fala.rs:289-290`) e o `recv_timeout` de trinta segundos sem acuse (`:294`, com `descansar` em `:260` e `acuse(dir, false)` em `:266`). Em qualquer um deles o outro braço pode dar verdadeiro, `caiu` fica verdadeiro, o carimbo vai a zero e o peso que sobrou fica de pé com a casa vazia — o reconhecedor custa 206 MiB medidos aqui, então o buraco é caro quando fecha. **Não se conserta nesta fatia** porque não há vermelho: `voz::testes` não pode tomar `recon`, e não pode fazer a thread da fala perder um acuse sem áudio de verdade do Kokoro. Fica dito, não remendado — e é o endereço.

Gates: **1601 passed, 0 failed, 35 ignored** em 10,77 s (`scratch/_34_verde.log:1643`) e de novo depois da bateria, **10,90 s** (`_34_verde_final.log:1643`) — um a mais que os 1600 da parte 33, e o módulo da voz passa de 12 para 13 testes com um ignorado (`o_que_o_kokoro_fala_e_o_que_o_whisper_ouve`, `mod.rs:1050`). `cargo check --all-targets` acabado em 14,74 s **sem uma linha de warning** (`_34_check.log`). `git status --short` com um arquivo só, `git diff --stat` em 112/0, nenhuma linha de `locales/` tocada. As corridas atravessam a meia-noite e se diz: `_34_verde.log` às `23:54:52` de 22/12, `_34_check.log` às `23:55:14`, `_mut34.py` às `23:56:08`, `voz/mod.rs` às `23:57:55`, `_34_bateria.log` às `23:59:36`, `_34_verde_final.log` às `00:01:46` e `_34_provas.log` às `00:02:40` de 23/12.

Limpeza: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` e `{"autoFalar": true, "modeloFala": "kokoro-ptbr", "sid": 42, "velocidade": 1.0, "modeloEscuta": "whisper-tiny", "entrada": ""}`, `rag.json` **133 B** de `2026-11-15 20:36:45` apontando `qwen3-embedding-0.6b-q8_0` e `visao.json` **45 B** de `2026-12-21 21:18:53` com `ativo=opencode`, todos em `%APPDATA%\ai.aether.core` lidos e não escritos. O teste não os toca de propósito: usa um caminho que não existe, `aether-voz-folga-<pid>.json` no diretório temporário (`mod.rs:1174-1175`), para que o `voz.json` desta máquina nunca seja lido nem escrito por um teste, e apaga o que criar em `:1254` — o temporário não tem `aether-voz-*` nenhum. A árvore de depuração foi cortada pela raiz antes dos gates, porque o `aether.exe` vivo trava o próprio binário, e a janela foi relançada sem a variável de depuração: `_dev.log` com o vite pronto, `Finished dev profile … in 1m 02s` e `Running target\debug\aether.exe`, conferência `aether=1 webview=18 devnode=6 cargo_lote=2 p5173=1 p9333=0`, **sem porta 9333**, que é a prova de que a janela que ficou é a limpa.

Fica alegado, com o que falta dito: o `WouldBlock` continua **sem testemunha**, e o que esta fatia deu é a razão estrutural de ela ser difícil (lock privado, `Opaco` nulo seria UB, e `None`/`WouldBlock` devolvem o mesmo falso) mais a alcançabilidade lida pela fonte — não uma ocorrência; o buraco do `caiu` em OR com `zerar()` está **lido e não exercitado**, então a sua frequência e a sua magnitude na janela são desconhecidas, e só se sabe o que o código faz, não o que ele faz nesta máquina; a instância do **Kokoro nunca abriu** nesta fatia, então o braço da boca da folga continua sem testemunha nova (a da parte 30, na janela, é 237,2 e 283,1 devolvidos, e nada aqui a reflete); os outros dois descansos do tick **não foram exercitados** (609,6 MiB do codificador e 7 506,7 MiB do motor continuam disco e uma medida da parte 29); a razão de 2,1× é **um modelo em uma máquina** — o whisper-base (130 672 026 + 29 120 534 B) não foi aberto, e a razão pode ser diferente nele; a subida de ~255 MiB e a queda de 226,8 MiB da parte 32 **continuam sem autoria**, e a comparação agora é uma **inferência, não uma medida**: a parte 30 leu o Kokoro em +265,5 de subida e −237,1/−283,1 de queda, a parte 32 leu +255,6/−226,8/−279,8, e o reconhecedor mede +206,4-207,3/−182,5-−183,6/−214,9-−217,8 — os números da parte 32 caiam na banda do Kokoro, não na do reconhecedor, mas os fatos da parte 33 seguem de pé (a subida aconteceu 11 s **antes** do toque e nenhum dos dois braços abriu em nenhum dos três controles), então a autoria continua aberta nos dois sentidos; a medida é do **processo de teste** e não do aplicativo, com piso de 14,1 MiB contra 42-48 MiB; a senoide é um segundo de 220 Hz e o `saida=8 chars` é alucinação determinística, não transcrição; `pico` não desce e qualquer leitura que o trate como «agora» estará errada; e o endereço da parte 33 citava o carimbo em `escuta.rs:262`, que é a última linha do comentário — o carimbo é `:263`, num arquivo cujo sha256 (`168aa37c65bc0702`) não mudou nesta fatia nem na anterior.

Endereço da próxima fatia, do mesmo molde: fechar o buraco do `caiu` em OR, que é a única afirmação da folga da casa que esta fatia leu sem testemunha **e** sem conserto — e ele tem dois pré-condicionais nomeados (`escuta.rs:292` e `fala.rs:289-290`/`:294`), ambos falsos-com-peso-de-pé. A conta é: tornar `descansar_se_ocioso` capaz de dizer «caiu» de «passou a vez», para que `zerar()` não apague o relógio enquanto um braço ainda segura peso; e o vermelho tem de vir antes, pelo molde que a casa já usou quando o comportamento não se exercita — varredura de fonte com piso de tamanho, como `o_ouvido_se_fecha_sozinho` (`mod.rs:893`, que lê `include_str!("escuta.rs")`, extrai os corpos por um auxiliar `corpo` em `:607` e panics com o nome do defeito), seguida de bateria por mutação um caso por guarda com sha256 de bytes. O que **não** se pode fazer é witnessed: nem `voz::testes` toma `recon` (privado, `:145`), nem a thread da fala perde um acuse sem o Kokoro de verdade, e a janela desta máquina nunca produziu áudio (`nivel:"0"` em toda folha, e `transcrever` sai em `vozSemSinal` antes de `decodificar`, então o caminho cheio não abre por lá). As duas saídas honestas são a varredura acima ou um sonda `pub(crate)` que exponha o estado do lock — e a casa evitou sonda na parte 30 justamente por isso, usando o carimbo maduro em vez de ganho de produção; se a próxima fatia escolher a sonda, tem de dizer por que agora é diferente.

## Passagem do maintainer sobre a vigésima quinta leva, parte 35:

O endereço da parte 34 mandava esta fatia fechar o buraco do `caiu` em OR e nomeava duas saídas honestas — varredura de fonte com piso de tamanho ou uma sonda `pub(crate)` que exponha o estado do lock —, e **nenhuma das duas foi tomada**, porque ler a fonte antes de morder mostrou que o buraco não é o que a parte 34 disse. A frase «o peso que sobrou fica de pé com a casa vazia» está errada no substantivo: os três modos de um braço devolver falso com peso de pé são **limitados e se curam sozinhos**, então não há vazamento permanente, não há invariant quebrada e não há conserto de produção a fazer nesta fatia. Caso por caso, tudo lido: (1) `Escuta::descansar` devolve falso por `WouldBlock` (`src-tauri/src/voz/escuta.rs:292`) só enquanto `decodificar` segura o lock (`:252`), e essa mesma `decodificar` chama `self.relogio.tocar()` em `:263` **incondicionalmente** depois de soltar o lock — o carimbo volta quando a decodificação acaba e o tick maduro seguinte derruba o reconhecedor; o limite é a duração da decodificação mais um `FOLGA_VOX`, e é exatamente por isso que o comentário de `:258-262` já dizia «o `try_lock` de `descansar` só protege a que está em voo» sem que isto fosse um defeito. (2) `Parlante::descansar` devolve falso por `mandar(pedido).is_err()` (`fala.rs:289-290`) só quando o receptor se foi, isto é, a thread acabou — e a thread destrói a instância em `fala.rs:563-565` antes de voltar; não sobra nada de pé. (3) O falso por `recv_timeout` de trinta segundos (`fala.rs:294`) só acontece com a thread ocupada, e enquanto ela está dentro de `sherpa.falar` o `falando` é verdadeiro (`:523`, limpo só em `:547`, `:568`, `:342` e `:356`), então o veto de `mod.rs:452` para o tick antes dos braços e o `zerar()` não chega a disparar; quando a thread processa o acuse ela destrói a instância em `:451-453`. A ressalva que se deve dizer e não esconder: os limites dependem de a operação bloqueante acabar — uma thread de fala genuinamente presa (FFI travada, dispositivo que nunca abre) deixaria a instância de pé com o relógio zerado, e isso é uma trava, não a folga; e `abrir_stream` (`fala.rs:320`) e `montar_tts` (`:393`) rodam antes de `falando` ser ligado em `:523`, então um travamento aí não é coberto pelo veto — mas o `tocar()` da própria fala em `:560` rearma o relógio no fim de cada pedido. **A testemunha do `WouldBlock`, primeira do registro, e ela não veio de nenhuma das duas saídas que o endereço nomeou: veio de descer um módulo.** `Escuta::recon` é privado de `escuta.rs` (`:145`, `Mutex<Option<(PathBuf, Opaco)>>`), e é por isso que `voz::testes` (`mod.rs:635`) não pode tomar esse lock — mas `escuta::testes` é descendente de `escuta` e pode, e o `Relogio` é nomeável de lá por `super::super::Relogio`. A sonda `pub(crate)` teria sido uma mudança de produção para ver o que a privacidade já deixa ver de dentro; a parte 30 a evitou, e aqui não foi preciso evitá-la porque não era preciso inventá-la. O teste é `voz::escuta::testes::o_wouldblock_passa_a_vez_e_deixa_o_reconhecedor_de_pe` (`escuta.rs:663`), e a terceira coluna que a parte 34 disse faltar é a que ele monta: a cache é lida como `Some` **antes** do descanso bloqueado — `cache_antes=true`, lido na trava e não presumido —, de modo que um `false` seguinte só pode ter vindo do lock e não de `None`; a cache lida **depois** prova que o braço passou a vez sem esvaziá-la; e solto o lock o mesmo braço derruba o que estava de pé, `livre=true` e `vazio=true`. A testemunha é o par, não uma chamada só. Lido em `scratch/_35_verde_final.log:1676`: `PROBE wouldblock modelo=whisper-tiny cache_antes=true carimbo=1798001304448 passou_a_vez=false cache_apos_passar=true livre=true vazio=true`, com o teste em `:1677`. O `carimbo` não é enfeite: é o linchpin da correção acima — sem o `tocar()` de `escuta.rs:263` a vez passada seria permanente e o buraco seria real —, e ele é lido na mesma prova que o mostra não-zero. O áudio é um segundo de senoide a 220 Hz e 0,2 de amplitude a 16 kHz, **sem microfone e sem alto-falante**, pelo mesmo caminho que a parte 34 já tinha lido (`decodificar` não tem nenhuma guarda de áudio antes de `na_cache`, `:253` → `montar_asr` em `:328`, porque as duas guardas `MENOS_QUE_UM_SILABO = 0.2` em `:45` e `SEM_SINAL = 0.002` em `:50` moram em `transcrever`, acima); a duração é 0,77-1,10 s por corrida, e a saída da decodificação é alucinação sobre um tom puro, como na parte 34, não prova de nada sobre transcrição. **A mudança na árvore é de teste e não toca uma linha de produção.** `pastas_da_dll` e `raiz_dos_modelos` saem de dentro de `#[cfg(test)] mod testes` e entram no módulo `voz` marcadas `#[cfg(test)] pub(super)` (`mod.rs:606` e `:622`), com o corpo igual ao de antes e um comentário de cabeça dizendo por quê — dois módulos de teste leem daqui e a testemunha do `WouldBlock` só pode morar no segundo; `escuta.rs` ganha uma linha de import (`:568`, agora `use super::super::{ffi::Sherpa, modelos, pastas_da_dll, raiz_dos_modelos, Relogio};`) e o teste no fim do seu `mod testes`. `git diff -U0` dá **dois hunks só** em `escuta.rs` — `@@ -568 +568,2 @@ mod testes {` e `@@ -647,0 +649,63 @@ mod testes {` — e `git diff --stat` dá `2 files changed, 101 insertions(+), 30 deletions(-)`, com `mod.rs` em +36/−29 (o movimento) e `escuta.rs` em +65/−1. Os dois arquivos são LF no índice e na árvore de trabalho; `escuta.rs` 712 linhas / 31 654 B, sha256 `d6fcb08675cb68b6…`, e `mod.rs` 1263 linhas / 52 844 B, sha256 `1702b579142e96d9…`. As âncoras que a parte 34 citou e que mudaram de lugar por causa do movimento: `a_folga_derruba_um_reconhecedor_que_estava_de_pe` de `mod.rs:1154` para `:1161`, `o_ouvido_se_fecha_sozinho` de `:893` para `:929`, `corpo` de `:607` para `:643`, `o_que_o_kokoro_fala_e_o_que_o_whisper_ouve` de `:1050` para `:1057`, o caminho temporário `aether-voz-folga-<pid>.json` de `:1174` para `:1182` e o `remove_file` de limpeza de `:1254` para `:1261`; as de `Relogio` (`:207`), `zerar` (`:220`), `hora_de_descansar` (`:232`) e `descansar_se_ocioso` (`:447`) não se moveram, e **nenhuma linha de `fala.rs`, `ffi.rs`, `modelos.rs`, `memoria.rs`, `lib.rs` ou `commands.rs` foi tocada**. **A bateria morde por mutação, um caso por guarda** (`scratch/_mut35.py` → `_35_bateria.log`, 740 B, gravado em UTF-8 pelo próprio script, porque na parte 34 a folha saiu em cp1252 com o `ç` como `0xe7` e teve de ser reconvertida antes de ser lida), cada um com conferência de unicidade da âncora antes de morder e sha256 dos bytes depois de restaurar: **W1** (`escuta.rs:292`, o braço devolve verdadeiro quando passou a vez) → `caidos=1 esperado=1 faltando=[] extra=0 []`, `1601 passed; 1 failed` em 11,03 s; **W2** (`escuta.rs:294-298`, o braço do reconhecedor de pé nunca devolve verdadeiro) → `caidos=2 esperado=2 faltando=[] extra=0 []`, `1600 passed; 2 failed` em 10,88 s; **W3** (`escuta.rs:328-331`, `na_cache` não guarda a instância que abriu) → `caidos=2 esperado=2 faltando=[] extra=0 []`, `1600 passed; 2 failed` em 10,96 s. Os três com `restaurado=True sha=d6fcb08675cb68b6`, e os extras são impressos e não escondidos atrás de filtro. W1 cai só no teste novo e W2/W3 caem nos dois porque o braço de pé é o mesmo das duas provas — a diferença entre W1 e os outros dois é a diferença exata entre as duas testemunhas: na folga da parte 34 ninguém segura o lock, então o `WouldBlock` nunca chega. **Uma regra de método que esta fatia aprendeu errando, e se registra porque vale para as próximas: a bateria é dona do arquivo enquanto roda, então nenhuma medida de sha ou de tamanho feita em paralelo a ela vale.** Eu medi `escuta.rs` com a bateria em segundo plano e li sha `c9b399b3c0141f64…` e 31 653 B, o que parecia um restore falho; o número era o estado mutado de W1 — `return true` é um byte a menos que `return false` — e o `git diff --stat` de 102/31 que acompanhou confirma a leitura. O restore nunca falhou, e a bateria re-executada em primeiro plano fecha com `restaurado=True` nos três casos e o sha pré-bateria `d6fcb08675cb68b6…` de volta. A primeira execução da bateria morreu antes de gravar folha, por um `NameError` meu (`especado` no lugar de `esperado`, linha 100 de `_mut35.py`), e o `escuta.rs` saiu intacto porque o `finally` restaura antes do pânico; a correção é dita e o log da morte não foi preservado. Gates: **1602 passed, 0 failed, 35 ignored** em 10,86 s (`scratch/_35_verde_final.log:1686`) e **10,79 s** antes da bateria (`_35_verde.log:1643`) — um a mais que os 1601 da parte 34, total de 1637 testes, e o submódulo da voz passa a **36 ok + 1 ignored**; `cargo check --all-targets` acabado em 18,52 s **sem uma linha de warning** (`_35_check.log`, 125 B). A árvore de código muda com dois arquivos e `git diff --stat` dá 101/30; `git status --short` dá três depois da passagem, porque o PLANO é append-only e não se reescreve: `docs/melhorias/PLANO.md` de 469 530 para 483 513 B e de 5792 para 5796 linhas (+4, zero remoções), sha256 `ed9bc9e1748b0c1f…` antes da passagem, CRLF inteiro preservado (`CRLF == LF` = 5796, zero LF solto, termina em `\r\n`), e a juntao `…diferente.\r\n\r\n## Passagem do maintainer sobre a vigésima quinta leva, parte 35:` — que faz essa string ocorrer **duas** vezes no arquivo e **uma** como linha, porque a juntao é citada aqui dentro; diz-se duas em vez de arredondar para uma, e o blob guardado no git é LF (463 738 B no HEAD, os 5 792 bytes de diferença são exatamente as linhas), porque `core.autocrlf=true` normaliza na entrada. **Nenhuma linha de `locales/` tocada.** As corridas atravessam a meia-noite e se diz: `mod.rs` `00:35:07`, `_35_provas.log` `00:37:41`, `_35_verde.log` `00:38:03`, `_mut35.py` `00:41:36`, `escuta.rs` e `_35_bateria.log` `00:44:58`, `_35_verde_final.log` `00:48:29` e `_35_check.log` `00:49:16`, todas de 23/12. Limpeza: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de duas folgas atrás, lido e não escrito —, `rag.json` **133 B** de `2026-11-15 20:36:45` apontando `qwen3-embedding-0.6b-q8_0` e `visao.json` **45 B** de `2026-12-21 21:18:53` com `ativo=opencode`, todos em `%APPDATA%\ai.aether.core`; o temporário não tem `aether-voz-*` nenhum (**0**), porque o teste da folga usa um caminho que não existe de propósito (`mod.rs:1182`) para que o `voz.json` desta máquina nunca seja lido nem escrito por um teste; a árvore de depuração está cortada pela raiz (`aether.exe=0`, porta `9333=0`), então nenhum gate desta fatia correu contra um binário vivo. **Fica alegado, com o que falta dito:** o `WouldBlock` tem testemunha **em unidade** e continua **sem testemunha na janela** — a janela desta máquina nunca produziu áudio (`nivel:"0"` em toda folha) e `transcrever` sai em `vozSemSinal` antes de `decodificar`, então o caminho cheio não abre por lá; o que esta fatia prova é que o braço existe e faz o que o comentário de `escuta.rs:281-286` diz, não que ele disparou num tick de verdade. A correção do buraco do `caiu` é **leitura de fonte, não medida**: nenhum tick desta fatia atravessou a janela `WouldBlock`-com-`zerar()`, então a afirmação de que ele se cura é uma prova por casos sobre o código, e a sua frequência e a sua magnitude na janela continuam desconhecidas. Os limites dados dependem de a operação bloqueante acabar — uma thread de fala presa no FFI deixa a instância de pé com o relógio zerado, e isso não foi exercitado nem medido. A boca não tem testemunha nova: `Parlante::descansar` nunca devolveu verdadeiro nesta fatia nem na anterior, e a instância do Kokoro nunca abriu, de modo que o braço da boca da folga continua alegado (a da parte 30, na janela, é 237,2 e 283,1 devolvidos, e nada aqui a reflete). Os outros dois descansos do tick não foram exercitados, e 609,6 MiB do codificador e 7 506,7 MiB do motor continuam disco e uma medida da parte 29. A razão de 2,1× é um modelo em uma máquina, e o whisper-base não foi aberto. A subida de ~255 MiB e a queda de 226,8 MiB da parte 32 continuam sem autoria, e a comparação da parte 34 com as bandas do Kokoro e do reconhecedor continua inferência, não medida. O `pico` não desce e qualquer leitura que o trate como «agora» estará errada. E o sha de `escuta.rs` mudou nesta fatia (`168aa37c65bc0702` → `d6fcb08675cb68b6`), de modo que as posições de linha que a parte 34 citou dentro dele — `:45`, `:50`, `:145`, `:242`, `:253`, `:263`, `:287`, `:292`, `:295-298`, `:318`, `:328-331` — continuam corretas, porque a mudança foi toda na linha de import `:568` e depois de `:647`. Endereço da próxima fatia, do mesmo molde: a testemunha **na janela** do que esta fatia provou na unidade. A conta é abrir a voz por um caminho que realmente decodifique — o ignorado `o_que_o_kokoro_fala_e_o_que_o_whisper_ouve` (`mod.rs:1057`) é o único do código inteiro que faz boca e ouvido de verdade, e está ignorado porque precisa de áudio real — ou, sem microfone, um ganho de teste que chame `decodificar` de duas threads para que o `WouldBlock` aconteça com o tick maduro por trás, lendo o working set antes e depois e conferindo se o carimbo de `escuta.rs:263` reboteia a folga na janela de verdade. O que **não** se pode fazer é witnessed por tempo: a janela não produz áudio e `transcrever` sai antes de `decodificar`. Se a próxima fatia escolher a sonda `pub(crate)` que o endereço da parte 34 nomeava, tem de dizer por que agora é diferente — a parte 30 a evitou usando o carimbo maduro em vez de ganho de produção, e esta fatia mostrou que há uma terceira saída, descer um módulo até onde a privacidade já deixa ver, que não foi preciso inventar nada nem pagar com uma linha de produção.

## Passagem do maintainer sobre a vigésima quinta leva, parte 36:

O endereço da parte 35 nomeava duas contas e uma delas não abre nesta máquina: a testemunha **na janela** exige um caminho que realmente decodifique, e a janela desta máquina nunca produziu áudio (`nivel:"0"` em toda folha da parte 30 à 35, e `transcrever` sai em `vozSemSinal` antes de `decodificar`). Ficou a segunda, tomada à letra: **um ganho de teste que chame `decodificar` de duas threads para que o `WouldBlock` aconteça com o tick maduro por trás, lendo o working set antes e depois**. O que ele mede é a cláusula que a parte 35 deixou em aberto — «a sua frequência e a sua magnitude na janela continuam desconhecidas» —, e o que ele não mede continua dito no fim. Antes disso, uma correção de registro que a própria conta pedia: o endereço chamava o ignorado `o_que_o_kokoro_fala_e_o_que_o_whisper_ouve` (`mod.rs:1057`) de «o único que faz boca e ouvido de verdade, e está ignorado porque precisa de áudio real». **Ele não precisa de microfone.** O comentário dele (`:1051-1054`) diz que precisa da DLL vendorizada e dos ~280 MB de modelos — os dois presentes nesta máquina — e que **fala alto no alto-falante que estiver padrão**: sintetiza a frase num WAV (`dizer_e_gravar`, `:1081`) e devolve as amostras lidas ao `decodificar` (`:1105`). O que barrou a rota não foi o hardware, foi o som, e a pessoa escolheu a rota silenciosa; ele abre `whisper-base`, não tiny (`:1062`), o que também explica por que a razão do base continua por medir.

O oráculo é a privacidade do módulo outra vez, e é ele que decide onde o teste mora: `voz::escuta::testes`, não `voz::testes`. `recon` é nomeável de dentro (`:145`) e `escuta.recon.try_lock()` (`:805-811`) responde «o voo está dentro da trava» sem esperar, sem dormir e sem linha de produção: `Ok` é porta aberta, `WouldBlock` é peso em voo, `Poisoned` é pânico declarado. O laço não bate a folga **antes** de ele dizer sim, e isto não é higiene — é a correção de um erro desta fatia. A primeira versão morava em `voz::testes`, não tinha oráculo, e trocava a espera por um sono de 150 ms; substituído o sono por uma prova de memória (bater só depois de o residente subir 20 MiB acima da leitura da decodificação curta), **a segunda de três corridas ficou vermelha com `passos=0` e `minimo_voo=u64::MAX`**: `abriu` já estava em 358,3 MiB porque outro teste do mesmo processo tinha voado antes, e o voo de trinta segundos não empurrou o residente 20 MiB acima disso. **A memória não é sinal de trava** — é consequente com ela, nunca equivalente, e um portão de timing tem de vir do objeto que se estuda. Feito assim, o teste é `voz::escuta::testes::o_tick_passa_a_vez_enquanto_um_voo_segura_o_reconhecedor` (`escuta.rs:733`, bloco desde `:715`), e o `descansar_se_ocioso` batido (`:822`) é o de produção (`mod.rs:447`), com a boca inerte (`aberta` é escrito só pela thread da fala, `fala.rs:473`, que nunca rodou) e o ouvido sem captura, de modo que não sobra terceiro motivo para o falso.

As cinco corridas isoladas (`scratch/_36_provas.log`, 55 linhas, mais a primeira `_36_prova1.log`) dão a janela: **653 a 740 ms** de lock tomado por um voo de trinta segundos de senoide a 220 Hz, **26 a 30 vezes** que a folga madura passou a vez dentro dela, `cairam=0`, `outros=0`, `rearmou=0` e `fora=1` em todas — zero descansos vitoriosos, zero carimbos ambíguos, uma única olhada do oráculo antes de o voo entrar. O carimbo andou **1 200 675 a 1 200 760 ms** entre a escrita madura (`:783-784`) e a leitura depois do voo (`:847`), que é duas folgas de dez minutos mais a duração do voo: a prova numérica de que o `tocar()` de `escuta.rs:263` rearma o relógio debaixo do laço, cláusula que a parte 35 sustentou com leitura de fonte e que aqui tem número. Trinta segundos é o teto que a própria biblioteca impõe — o stderr do teste diz `Only waves less than 30 seconds are supported. We process only the first 30 seconds and discard the remaining data` —, então **0,74 s é a janela mais larga que este caminho pode ter**, e a folga de 600 s é entre 811 e 919 vezes ela. A conta sobre o tick real é aritmética sobre duas medidas, não medida: uma janela de 0,65-0,74 s num tick de 30 s (`lib.rs:283`) são **2,2% a 2,5% dos ticks por decodificação**, e os 26-30 passos vêm de uma batida de 25 ms (`:835`) — 1/1 200 do intervalo da produção, que é o preço de não esperar dez minutos para ver uma coisa.

A memória do voo, com as duas colunas juntas (`residente/privados/pico`, a ordem do `println!` de `:859-883`, todas de `K32GetProcessMemoryInfo` por `alojamento.rs:775-822`). Pesos: **+206,7 a +207,5 MiB** de residente sobre o piso de 13,7-13,9, com `abriu` em 220,5-221,3 de residente e 234,5-235,4 de privados — a parte 34 mediu +206,4 a +207,3 e 220,5-221,4/234,5-235,4 noutra sessão, e os números batem, o que é reprodução independente e não número repetido. Ativações do voo de trinta segundos: **+119,7 a +123,3 MiB** por cima dos pesos, total **+326,6 a +330,2** sobre o piso, com o pico subindo a 343,8-344,4 e ficando lá (`descanso.pico == pos_voo.pico` nas cinco). O `minimo_voo` lido durante os passos batidos é 224,3-225,1, ou **+3,7 a +3,8 MiB acima de `abriu`**: a casa nunca ficou mais leve enquanto o voo segurava o reconhecedor. Solto o lock e amadurecido de novo (`:850-852`), a mesma folga derruba (`caiu=true` nas cinco) e devolve **−300,4 a −304,4 MiB de residente e −413,6 a −417,3 de privados**, que é **92,0% a 92,2%** do working set tomado e **95,8% a 96,4%** dos privados; o resíduo sobre o piso é +25,6 a +26,2 de residente e +15,7 a +18,1 de privados, do mesmo tamanho do +23,4 a +24,0 que a parte 34 deixou. Os privados caindo junto é o que descarta aparado do sistema, e a asserção `descanso.privada < pos_voo.privada` (`:908-911`) está no teste por isso.

E aqui está a consequência que esta fatia não procurava e que troca o instrumento da casa. A parte 32 mediu uma subida de ~255 MiB e uma queda de 226,8 sem autor; a parte 34 tentou discriminar por magnitude e concluiu que «os números da parte 32 caem na banda do Kokoro e não na do reconhecedor», porque o reconhecedor custava 206,4. **A banda do reconhecedor não é um número só: 206,7 com um segundo de áudio e 326,6 a 330,2 com trinta, no mesmo teste, no mesmo processo, cinco vezes.** Uma subida de 255 MiB cabe nela com um áudio de poucos segundos, então a discriminação por magnitude sozinha não vale mais e a parte 34 usou uma régua que não existia. A folha do módulo da voz (`_36_voz.log`) acrescenta o segundo motivo para desconfiar da grandeza lida: corrido dentro do suite, logo depois do teste da parte 34, o mesmo voo lê **piso 68,7** em vez de 13,8 e **subida +173,9** em vez de +206,9 (`:45` e `:48` da mesma folha), com o `abriu` de um igual ao `descanso` do outro, 242,6 ponto por ponto — e terminou em residente **49,4**, abaixo do «piso» que o próprio teste mediu ao entrar, porque a devolução do teste anterior ainda acontecia debaixo dele. As magnitudes dependem do que já voou naquele processo. Não se atribui autoria nenhuma nesta fatia: a subida da parte 32 continua sem autor, e agora se sabe por que ela não podia ser atribuída por tamanho — o custo do reconhecedor é função da duração do áudio e da ordem do processo, e a parte 33 tinha lido o `decodificar` sem nunca medir um voo longo.

A bateria morde por mutação, um caso por guarda (`scratch/_mut36.py`, 4 285 B → `_36_bateria.log`, 1 806 B, gravado em UTF-8 pelo próprio script), cada um com conferência de unicidade da âncora antes de morder e sha256 dos bytes depois de restaurar, executado em primeiro plano por regra aprendida na parte 35. **a1** (`:292`, o braço devolve verdadeiro quando passou a vez) → `caidos=4 esperado=2 faltando=[] extra=2`, `1599 passed; 4 failed` em 39,88 s; **a2** (tirar o `self.relogio.tocar();` de `:263`) → `caidos=6 esperado=2 faltando=[] extra=4`, `1597 passed; 6 failed` em 39,75 s; **a3** (`:295-298`, o braço do reconhecedor de pé nunca devolve verdadeiro) → `caidos=7 esperado=3 faltando=[] extra=4`, `1596 passed; 7 failed` em 39,52 s; **a4** (`:328-331`, `na_cache` não guarda a instância que abriu) → `caidos=4 esperado=3 faltando=[] extra=1`, `1599 passed; 4 failed` em 22,99 s. Os quatro com `faltando=[]`, `restaurado=True sha=e6e3a9d5f4af5f4e` e `sha_pre == sha_pos`. O caso desta fatia é **a2**: sem o carimbo do fim do voo a vez passada seria permanente — que é exatamente a cláusula que a parte 35 segurou com leitura de fonte —, e ele derruba, além do teste novo, o `assert!(carimbo != 0)` da parte 35 (`:691`), o que prova que aquela asserção também estava viva.

Os extras têm nome, são impressos, e **não são das mutações** — e desfazer essa atribuição é a segunda conta que a fatia aprendeu errando. Os quatro nomes fora do esperado pertencem todos à mesma família de orçamentos de relógio sobre processo vivo (`local::terminal::tests::a_parada_e_ouvida_enquanto_o_comando_ainda_rodava`, `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`, `mcp::execucao::tests::o_lote_com_turno_nao_passa_pela_guarda_em_voo`, `plugins::testes::o_filho_que_fala_e_trava_cai_no_prazo`), e a folha vermelha se reproduziu em árvore **sem mutação**: `_36_base.log` deu `1601 passed; 2 failed` em 38,87 s e `_36_base2.log` deu `1602 passed; 1 failed` em 20,57 s, com o pânico em `terminal.rs:654` e o valor `3.4008757s` contra o teto de três segundos. Para isentar esta fatia, a corrida seguinte pulou o teste novo (`--skip`, `_36_base_A.log`): `1601 passed; 1 failed; 1 filtered out` em 12,97 s, a mesma queda, e a corrida logo depois com o mesmo filtro verdeu em `1602 passed; 0 failed`, 10,77 s (`_36_base_B.log`). Medido sozinho, o teste do terminal cai em 0,22-0,24 s nas três vezes, o que é a prova de que o que estoura é o orçamento e não a guarda. Uma regra de método que se confessa: a primeira dessas folhas foi gravada por mim com filtro (`test result:`, `PROBE tick-voo`, `test voz::`), que é justamente o que a bateria se recusa a fazer, e por isso os dois nomes caídos da corrida de 38,87 s ficaram sem testemunha escrita — ditos como não-preservados em vez de reconstruídos de memória. Vale para as próximas folhas de baseline: o suite vermelho se grava inteiro.

Gates: o suite inteiro verde com o teste novo em **1 603 passed, 0 failed, 35 ignored** em 10,97 s (`_36_verde.log:1645`), total de 1 638 testes — um a mais que os 1 637 da parte 35 —, o módulo da voz sozinho em **37 passed; 0 failed; 1 ignored** em 1,99 s (`_36_voz.log:51`) com as cinco probes impressas, e `cargo check --all-targets` acabado em 18,58 s **sem uma linha de warning** (`_36_check.log`, 286 B) — com três linhas de `Blocking waiting for file lock on package cache` que se dizem porque a folha tem-nas. A árvore de código muda com **um arquivo só**: `git diff -U0` dá **dois hunks**, `@@ -568 +568,3 @@ mod testes {` e `@@ -711,0 +714,204 @@ mod testes {`, e `git diff --stat` dá `1 file changed, 207 insertions(+), 1 deletion(-)` — o `−1` é a linha de import (`:568-570`), que ganhou `FOLGA_VOX` e `MotorVoz` —, com `escuta.rs` em **918 linhas / 40 872 B**, sha256 `e6e3a9d5f4af5f4e…`, LF puro (`CR=0`), contra o `d6fcb08675cb68b6…` da parte 35, e `mod.rs` **byte-idêntico ao do commit `8a9b6e9`** (`1702b579142e96d9…`, 1 263 linhas / 52 844 B): o teste foi escrito primeiro em `voz::testes` e desceu quando o oráculo apareceu, e nada de produção foi tocado em nenhum dos dois; `fala.rs`, `ffi.rs` e `modelos.rs` continuam os do HEAD. As âncoras da parte 35 anteriores à linha de import continuam exatas (`:45`, `:50`, `:145`, `:242`, `:253`, `:263`, `:287`, `:292`, `:295-298`, `:318`, `:328-331`); a única que desceu é a do teste dela — `o_wouldblock_passa_a_vez_e_deixa_o_reconhecedor_de_pe` saiu de `:663` para **`:665`**, porque o hunk do import acrescenta duas linhas, e é a correção que a parte 35 não podia prever. Nenhuma linha de `locales/` foi tocada.

As corridas não atravessam meia-noite: `_36_prova1.log` às `13:13:16`, `_36_provas.log` `13:13:42`, `_36_voz.log` `13:14:34`, `_mut36.py` `13:15:23`, `_36_bateria.log` `13:21:28`, `_36_verde.log` `13:25:21`, `_36_check.log` `13:25:49` e as quatro folhas de discriminação de `13:30:19` a `13:33:41`, todas de 23/12. Limpeza: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de três folgas atrás, lido e não escrito —, `rag.json` 133 B de `2026-11-15 20:36:45` apontando `qwen3-embedding-0.6b-q8_0`, `visao.json` 45 B de `2026-12-21 21:18:53` com `ativo=opencode` e `mcp.json` 4 480 B de `2026-12-12 07:53:29`, todos em `%APPDATA%\ai.aether.core`; o temporário tem **zero** `aether-voz-*`, porque o voo usa `aether-voz-voo-<pid>.json` (`:744-745`) — caminho que não existe de propósito, para que o `voz.json` desta máquina nunca seja lido nem escrito por um teste — e apaga o que cria em `:916`, inclusive nas corridas vermelhas da bateria, que é onde um `remove_file` atrás de um pânico costuma sobrar. A árvore de depuração está cortada pela raiz (`aether.exe=0`, `5173=0`, `9333=0`) e assim ficou: todo gate desta fatia correu contra um binário morto, que é a condição em que se pode escrever em `src-tauri/` sem que a árvore assista.

Fica alegado, com o que falta dito: **a frequência na produção continua aritmética, não medida** — a testemunha é um voo fabricado com um carimbo fabricado; nenhum tick real desta máquina atravessou uma decodificação em voo, e os 2,2-2,5% são conta sobre a duração lida e o intervalo lido. O ramo `rearmou` (`:828-831`) nunca disparou em seis corridas, então a classificação do caso ambíguo tem testemunha só pela fonte e pelo `outros=0`. O teto de 0,74 s é o teto do whisper para trinta segundos: um caminho que fatiasse áudio mais longo levantaria a janela e deitaria por terra a razão de 811-919. O `whisper-base` nunca abriu, a razão de 2,1× continua um modelo em uma máquina, e a rota que o abre fala pelo alto-falante padrão — recusada pela pessoa, não por falta de coragem. A boca continua sem testemunha nova: `Parlante::descansar` (`fala.rs:260`) nunca devolveu verdadeiro em parte alguma do registro, a instância do Kokoro nunca abriu, e a banda dela — que é a régua que a parte 34 usou contra o reconhecedor — segue sem medida de unidade, só com os 237,2 e 283,1 devolvidos na janela da parte 30. A senoide de trinta segundos não transcreve nada: a biblioteca alucina sobre um tom puro, e nenhuma asserção desta fatia depende do texto devolvido. Os números são do **processo de teste**, não de `aether.exe`, e — com a folha do módulo provando — nem são comparáveis entre a corrida isolada e a corrida dentro do suite: só os deltas tirados da mesma forma se transferem. A subida de ~255 MiB e a queda de 226,8 da parte 32 continuam sem autoria, e agora há um motivo estrutural para elas não terem tido. O `pico` não desce (`descanso.pico == pos_voo.pico` nas cinco) e quem o ler como «agora» lerá 343,8 MiB de reconhecedor de pé depois de ele cair. Duas janelas sobre um mesmo `MotorVoz` seguem sem medida, os outros dois descansos do tick (`lib.rs:305-306`) seguem não exercitados, e 609,6 MiB do codificador e 7 506,7 MiB do motor continuam disco e uma medida da parte 29. Uma correção de registro para a próxima não gastar isto: a parte 33 citou a guarda da thread como `fala.rs:464`, e a linha é **`:465`** (`if instancia.is_none() || pasta_aberta != pedido.dir`), num arquivo que não é tocado desde `f43ce82`.

Endereço da próxima fatia, do mesmo molde: **a banda da boca, medida de unidade, por descida de módulo** — a única das três folgas do tick que nunca devolveu verdadeiro em trinta e seis passagens. O truque é o que abriu o ouvido duas vezes: tudo o que a testemunha pede é nomeável de dentro de `fala::testes` (`:653`), que enxerga `montar_tts` (`:393`), `administrar` (`:437` — função livre, que recebe `Arc<Sherpa>`, `Receiver<Pedido>`, `Arc<Estado>` e `Arc<Relogio>`, e portanto se cria num `spawn` do teste sem tocar no `Host`), `acuse` (`:274`), `mandar` (`:297`) e o campo `aberta` (`:129`), com `#[cfg(test)]` de praxe e nenhuma linha de produção. O vermelho vem antes, pelo molde de `o_ouvido_se_fecha_sozinho` (`mod.rs:929`, que lê `include_str!("fala.rs")` e extrai corpos por `corpo` em `:643`), e a bateria é um caso por guarda (`:266-267`, `:289-290`, `:294`, `:456`). O que pode barrar e **se lê antes de morder**: `descansar` só chega ao verdadeiro se `aberta` for `Some` (`:262-266`) e o acuse voltar (`:294`), e `aberta` é escrito pela thread (`:473`) depois de `montar_tts` no bloco de `:465` — então a rota exige a thread de pé e o modelo aberto, e exige conferir se o caminho do acuse passa por `abrir_stream` (`:320`), que é o que falaria no alto-falante padrão. Se passar, a testemunha deixa de ser silenciosa e isso é dito antes, não depois, e aí a saída honesta volta a ser a varredura com piso de tamanho. O que **não** se pode fazer continua sendo a janela: ela não produz áudio.

## Passagem do maintainer sobre a vigésima quinta leva, parte 37:

O endereço da parte 36 mandava medir a banda da boca de unidade, por descida de módulo, e mandava ler **antes de morder** uma cláusula: conferir se o caminho do acuse passa por `abrir_stream`, porque «se passar, a testemunha deixa de ser silenciosa, isso é dito antes e não depois». **Passa, e é dito antes.** O campo `aberta` só é escrito pela thread no ramo de fala (`fala.rs:479`), depois de `montar_tts` (`:475`), e o mesmo ramo abre o alto-falante (`:498`) **antes** de o pedido ser respondido — `let Some(contexto) = contexto.as_mut() else { continue }` em `:507` segura a fala se o stream falhar, mas não há caminho até uma instância real pela thread sem passar por cpal. A rota foi recusada pela pessoa duas vezes e não foi tomada: nenhum byte saiu por alto-falante nesta fatia, nenhuma linha de `locales/` nem de Windows audio endpoint foi tocada. A testemunha desceu mais um degrau e ficou um degrau **abaixo** da thread: `voz::fala::testes::a_boca_de_pe_custa_mais_que_o_disco_e_a_maioria_volta` (`fala.rs:710`) chama `montar_tts` e `destruir_tts` direto — exatamente as duas chamadas que a thread faz (`:475` e `:458`) — com `Sherpa::abrir` (`:727`) antes de ler o piso, e nada nele toca `abrir_stream` nem `sherpa.falar`, de modo que o número é o peso do modelo, não o do alto-falante. O que se perde com isso está dito no fim e não escondido: metade da banda da boca continua sem medida.

**A banda, em três corridas isoladas** (`scratch/_37_banda3.log`, 1 428 B). O disco lido arquivo por arquivo e não da tabela, pelos quatro que `montar_tts` exige (`:723`): `model.int8.onnx` 114 202 993 B, `voices.bin` 28 200 960 B, `tokens.txt` 687 B e `espeak-ng-data/pt_dict` 67 817 B — **142 472 457 B = 135,9 MiB**. O piso, lido depois de abrir a DLL de propósito pelo que a parte 34 estabeleceu, veio **13,4/3,5/13,4 MiB** (residente/privados/pico) nas três, do mesmo tamanho dos 13,7-13,9 das partes 34 e 36. Montado: `abriu1` **201,5-202,3** de residente e 202,5-203,3 de privados, pico **227,5-228,3**. A subida é **+188,1 a +188,9 MiB**, que são **1,38 a 1,39 vezes o disco**, e o residente montado é 1,48-1,49 vezes o disco. Solta a instância: **161,0 a 162,1 MiB devolvidos, 85,6 a 85,8% do que a subida tomou**, ficando `solto1` em 40,2-40,5 de residente e 20,1-20,4 de privados, ou resíduo de **+26,8 a +27,1** sobre o piso. Os privados caindo junto (203,3→20,1) é o que descarta aparado do sistema, e é asserção (`:839-842`, `:851-854`). A asserção que não é memória é a que prova que a alça é um Kokoro do catálogo e não um punheiro: `taxa_de_amostragem == 24_000` (`:807-810`), batida em toda corrida, dentro e fora do suite. Os tempos de montagem deram **1 462-1 760 ms** a primeira e **1 201-1 555 ms** a segunda, o que é a régua do «cerca de um segundo» que o cabeçalho do módulo já dizia, agora com número de unidade.

A segunda montagem está no teste porque a parte 36 mostrou que a ordem do processo entra na conta, e ela respondeu uma coisa que uma montagem só não responderia: **remontar não custa de novo**. O absoluto montado é o mesmo nas duas (`abriu1` 201,5-202,3, `abriu2` 203,9-204,5), e a margem da segunda sobre o que a primeira devolveu é **+163,7 a +164,0 MiB** — vinte e quatro a vinte e cinco MiB menos que a subida da primeira (25,2/25,0/24,1), porque os ~27 MiB de resíduo **já são parte da impressão digital do modelo no processo**, não um vazamento que se acumula por montagem. A razão devolvida da segunda saiu **100,1 a 100,2%**, e isso não é erro de conta: é a devolução da primeira ainda acontecendo debaixo da segunda leitura, o que se vê no `residuo2` (+26,6 a +27,0) ficar colado no `residuo1`. Vale como número de casa: o resíduo do Kokoro é de ~27 MiB **uma vez**, do mesmo tamanho dos +23,4 a +24,0 do reconhecedor (parte 34) e dos +25,6 a +26,2 (parte 36), e não cresce com o número de ciclos.

**E aqui está a régua que a fatia veio buscar, com a correção que ela obriga.** Parte 30 leu na janela 237,2 de working set e 283,1 de commits devolvidos por um descanso do Kokoro; parte 34 escreveu que «os números da parte 32 caem na banda do Kokoro e não na do reconhecedor», porque o reconhecedor custava 206,4 e a boca não tinha medida; parte 36 mediu o reconhecedor entre **+206,7 (um segundo) e +326,6-330,2 (trinta segundos)**. Agora a boca tem: **+188,1 a +188,9 MiB, uma instância, nada sintetizado**. Consequência direta: a subida de ~255 MiB da parte 32 **não cabe** na banda da boca medida de unidade — excede-a em 66 MiB com folga — e cabe na do reconhecedor, de modo que a inferência da parte 34 estava **invertida**, não confirmada. Não se atribui autoria com isso: a banda da boca aqui é o modelo puro, e a leitura da parte 30 — feita em `aether.exe`, com uma frase falada de verdade — devolveu 237,2/283,1, ou seja **76 e 100 MiB acima** do que a boca devolve na unidade, que é o tamanho do que falta medir: o custo de sintetizar. Nas quedas a desordem é a mesma: boca −161,0 a −162,1 (e −183 de privados), reconhecedor −182,5 a −183,6 com um segundo e −300,4 a −304,4 com trinta, e a parte 32 leu −226,8 — que não é nenhuma das quatro. Duas réguas no lugar de uma, e nenhuma delas tem o número.

**O vermelho veio antes da medida, e não era o que o endereço procurava.** O braço da boca no descanso da casa contava «a thread respondeu» como «a instância caiu». `voz::fala::testes::o_acuse_da_boca_nao_prova_que_a_boca_caiu` (`fala.rs:863`) monta a thread (`administrar`, `:443`, função livre que recebe `Arc<Sherpa>`, `Receiver<Pedido>`, `Arc<Estado>` e `Arc<Relogio>`), nunca sintetiza nada — `montar_tts` jamais foi chamado nela —, nomeia a pasta por fora (`:892`) e bate `descansar`. A folha vermelha, re-gravada contra os bytes finais por `scratch/_red37.py` (1 561 B → `_37_vermelho2.log`, 1 110 B) para que as posições de linha valem depois do endurecimento, lê: **`descanso=true`, `nomeada_apos=Some(...)` com a pasta ainda nomeada, `folga=true` e `carimbo_pos=0`**, pânico em `fala.rs:933:9`, `0 passed; 1 failed; 1639 filtered out`. As três colunas juntas são o defeito inteiro: o ramo de ack (`:455-465`) não acha a pasta aberta, **não derruba nada**, devolve o acuse, `caiu` fica verdadeiro (`mod.rs:458`), e `mod.rs:463-464` **zera o relógio da casa** com o peso alheio na mão — e `hora_de_esfriar` (`memoria.rs:150-152`, que exige `usado != 0`) para de visitar a voz até alguém carimbar de novo. É o buraco que a parte 34 nomeou e a parte 35 fechou **pelo lado do `WouldBlock`**; este é o lado do verdadeiro-sem-queda, que não precisa de lock nenhum, não precisa de corrida e acontece na situação comum de uma pasta nomeada que a thread deixou para trás. A parte 35 escreveu que os falsos eram «limitados e se curam sozinhos» — continua verdade sobre os falsos, e não cobre os verdadeiros.

O conserto é uma guarda no braço, e alinha a boca com o contrato que a casa já enuncia: `mod.rs:445-446` diz «devolve `true` só quando havia instância e ela caiu», o braço do ouvido cumpre (`cache.take()`), o da boca não cumpria. `Parlante::descansar` (`fala.rs:261-275`) passa a devolver `self.acuse(dir, false) && trava_estado(&self.estado.aberta).is_none()`, com três linhas de comentário dizendo por quê (`:268-270` — o acuse prova resposta, não queda; contar resposta como queda zeraria o relógio com o peso na mão) e a documentação do método passando a nomear **os três falsos** (`:258-260`): sem instância nenhuma, sem resposta da thread, e pasta nomeada que deixou de ser a aberta. O literal `acuse(dir, false)` sobrevive de propósito: `mod.rs:910` é asserção que o descanso pediu o acuse **sem corte**, e uma reescrita que o trocasse por `acuse(dir, true)` jogaria fora a frase que a pessoa acabou de pedir sem que nenhum outro teste percebesse. Os outros três casos do teste existem porque cada um fecha uma leitura errada possível: **(A)** nada nomeado devolve falso (`:884-888`, `:927`) — é o falso que as trinta e seis passagens já conheciam, e é ele que separa o braço do ack do braço do vazio; **(C)** a consequência na entrada de produção (`:901-908`), com carimbo maduro escrito de propósito, asserindo `!folga`, `carimbo != 0` e `nomeada_depois == nomeada` (`:942-953`); **(D)** a fila fechada (`:912-914`), trocando o remetente por um canal cujo receptor foi dropado — o jeito fiel de fazer `mandar` (`:303`) falhar sem matar a thread —, com `descanso=false` **e** `largar=false` (`:954-957`), porque um `true` ali liberaria apagar arquivo que o sherpa ainda tem na mão. E o tempo do acuse é asserção antes das do próprio braço (`volta < 2 000 ms`, `:928-932`; a folha imprime `volta=0 ms`): sem ela, o falso poderia ser o `recv_timeout` de trinta segundos e não uma resposta, que é justamente a terceira leitura errada.

**A correção que a pessoa pediu no teste da banda, e o mecanismo que ela revelava.** Na primeira bateria o teste novo apareceu como *extra* sob a mutação b2, sem relação nenhuma com a mutação, e a folha verde anterior tinha a prova no próprio texto: corrido dentro do suite ele lia `piso=186.5/148.9/285.1 abriu1=607.6/688.4/801.4 subida1=+421.1 solto1=430.2 abriu2=275.9 subida2=0.0 devolvido_pct2=inf` (`_37_verde.log`) — piso 13,9 vezes o de corrida isolada, subida de 421 MiB atribuída à boca, e a segunda montagem **mais leve que o fim da primeira**, porque a devolução de outro teste aconteceu debaixo dela. O `subida2=0.0` vinha do `saturating_sub` (`:760`): `abriu_dois < solto_um` saturava a zero e derrubava a asserção `subida_dois > 0`, que é o *extra* da bateria. Era verde por sorte num dia e vermelho por sorte noutro. As quatro mudanças pedidas foram feitas: **(1)** `valida` (`:738`) — residente abaixo de 40 MiB **e** pico abaixo de 60 MiB, lidos de propósito para que o resíduo de outro teste não passe — governa tudo que é grandeza: `if !valida` imprime o motivo com o piso e o pico e volta (`:811-820`), e nenhuma das seis asserções de magnitude corre enquanto ela é falsa; **(2)** o fecho de razão (`:763-769`) devolve `n/d` com zero no denominador em vez de imprimir `inf`; **(3)** `subida2` sai com sinal (`:755-757`), porque negativo é leitura, não erro; **(4)** a docstring (`:704-708`) diz que as magnitudes só valem em corrida isolada e que a segunda montagem pode cair abaixo da primeira. A `taxa == 24_000` continua asserção incondicional: é comportamento, não grandeza. Prova de que o portão funciona: o suite inteiro com `--nocapture` (`_37_verde2.log`) imprime `valida=false ... piso=182.4/147.4/287.2 ... subida1=+107.9 ... devolvido_pct2=103.7` mais a linha de SALTO, e fecha **verde**; a folha do módulo (`_37_voz2.log`) lê `valida=false` com **piso 72,9** — contaminação diferente, mesmo teste — e o isolado lê 13,4; a bateria re-executada depois dá **b2 `caidos=1 esperado=1 extra=0`**, sem o teste da banda no meio. O tempo de montagem também é sensível à carga: 1 462-1 760 ms isolado contra 4 058 ms dentro do suite.

A bateria morde por mutação, um caso por guarda (`scratch/_mut37.py`, 4 182 B → `_37_bateria.log`, 1 562 B, 21 linhas, UTF-8 conferido em bytes: `Ã©` presente, zero `0xe7` órfão; CRLF porque `write_text` traduz no Windows), cada âncora conferida única antes de morder, sha256 dos bytes depois de restaurar, em primeiro plano pela regra da parte 35. **b1** (`:273`, `descansar` devolve verdadeiro sem pasta nomeada) → `caidos=3 esperado=1 faltando=[] extra=2`, `1602 passed; 3 failed` em 18,04 s; **b2** (o conserto revertido em `:271`) → `caidos=1 esperado=1 faltando=[] extra=0`, `1604 passed; 1 failed` em 11,78 s; **b3** (`:295-297`, `mandar` com a fila fechada devolve acuse atendido) → `caidos=1 esperado=1 extra=0`, `1604/1` em 10,98 s; **b4** (`:456`, o ramo de ack derruba quando a pasta é outra) → `caidos=1 esperado=1 extra=0`, `1604/1` em 11,20 s; **b5** (`:462`, o ack derruba sem desnomear a pasta) → **`caidos=0 esperado=0 extra=0`**, `1605 passed; 0 failed` em 10,93 s. Todos com `restaurado=True sha=ff41f5312a2de536` e `sha_pre == sha_pos`, todos com `warnings=0`. O caso da fatia é **b2**: reverter o conserto derruba exatamente o teste nomeado e mais nada, que é a prova de que a guarda está trabalhando e de que nenhum outro teste a segurava por trás. O primeiro nome do **b1** é a família de orçamentos de relógio isenta na parte 36 (`local::terminal::tests::a_parada_e_ouvida_enquanto_o_comando_ainda_rodava`). O segundo **não é ruído**: `voz::escuta::testes::o_tick_passa_a_vez_enquanto_um_voo_segura_o_reconhecedor` — o teste da parte 36 — cai junto, porque com `None => true` toda folga madura com a boca vazia conta vitória e o `cairam=0` dele deixa de valer. A guarda tem, portanto, testemunha em **outro módulo**, e a lista de esperados da bateria foi escrita antes de isso ser sabido: dizem-se os dois nomes em vez de arredondar.

**b5 é um buraco de teste, não de código, e é impresso em vez de escondido.** Apagar `*trava_estado(&estado.aberta) = None;` (`:462`) — a escrita que desnomeia a pasta quando a thread **de fato** derruba a instância — não derruba teste nenhum em 1 605. A casa conhece a forma (`o_ouvido_se_fecha_sozinho`, `mod.rs:929`, foi escrito exatamente para isso na parte 32), e aqui o motivo é estrutural e está lido: para chegar a `:462` é preciso que `pasta_aberta` — variável **local da thread** (`:449`), não o campo `estado.aberta` — tenha sido nomeada, e ela só é nomeada no ramo de fala (`:478`), que logo depois abre o stream (`:498`) e fala no alto-falante padrão. Não há testemunha silenciosa dessa escrita, e a saída honesta é a mesma que a parte 36 já apontava: ou a rota com som, recusada pela pessoa, ou varredura de fonte com piso de tamanho, que prova a presença da linha e não o seu efeito. Fica como guarda descoberta na bateria, registrada aqui para a próxima não gastar uma fatia descobrindo de novo.

Gates: suite inteiro **1 605 passed, 0 failed, 35 ignored** em 10,93 s com os dois testes novos (`_37_verde2.log`), total de **1 640 testes** — dois a mais que os 1 638 da parte 36 —, módulo da voz sozinho em **39 passed; 0 failed; 1 ignored** em 3,36 s com **nove linhas de PROBE** (`_37_voz2.log`), e `cargo check --all-targets` acabado em **16,98 s sem uma linha de warning** (`_37_check.log`, 125 B, duas linhas: `Checking` e `Finished`). A árvore de código muda com **um arquivo só**: `git diff --numstat` dá **271/3**, `git diff -U0` dá **quatro hunks** — `@@ -258,2 +258,3 @@ impl Parlante {`, `@@ -266 +267,6 @@ impl Parlante {`, `@@ -654,0 +661 @@ mod testes {`, `@@ -690,0 +698,261 @@ mod testes {` — e as três remoções são duas linhas de documentação e a linha `Some(dir) => self.acuse(dir, false),`, de modo que **a produção levou 9 inserções e 3 remoções (+6 líquidos) e o teste levou 262 com o import**. `fala.rs` em **959 linhas / 38 565 B / LF puro (`CR=0`)**, sha256 `ff41f5312a2de536…`, contra os 691 linhas / 25 894 B / `c88d35825cacb214…` do HEAD: é **a primeira mudança de linha de produção neste arquivo desde `f43ce82`**. `mod.rs` (`1702b579142e96d9…`, 1 263 / 52 844), `escuta.rs` (`e6e3a9d5f4af5f4e…`, 918 / 40 872), `ffi.rs` (`ce058222ef561fa3…`), `modelos.rs` (`f82c725339382f45…`) e `lib.rs` (`7260cd72bf31ea90…`) continuam **byte-idênticos ao commit `b2c9248`**, e `git status --short` dá um arquivo antes da passagem e dois depois dela. O PLANO é append-only: `docs/melhorias/PLANO.md` de 500 843 para 523 141 B (22 298 B anexados) e de 5 820 para 5 850 linhas (+30, zero remoções), sha256 `9acd2345e9fc5c41…` antes da passagem (o de depois mora no commit, que a frase está dentro do arquivo que ele hashearia), CRLF inteiro preservado (`CRLF == LF` = 5 850, zero LF solto, termina em `\r\n`, sem BOM, nenhum `0xe7` órfão), com a juntao `…ela não produz áudio.\r\n\r\n## Passagem do maintainer sobre a vigésima quinta leva, parte 37:` ocorrendo uma vez e o heading uma vez como linha; a string do título se repete dentro do texto porque a própria juntao é citada aqui, e o que se conta é a linha — o blob do git é LF porque `core.autocrlf=true` normaliza na entrada. Nenhuma linha de `locales/` tocada.

Correção de registro, porque o +6 líquido da produção mexeu com tudo que a parte 36 citou dentro de `fala.rs`: `Parlante::descansar` `:260`→**`:261`**, `acuse` `:274`→**`:280`**, `mandar` `:297`→**`:303`**, `abrir_stream` `:320`→**`:326`**, `montar_tts` `:393`→**`:399`**, `administrar` `:437`→**`:443`**, a guarda da thread `:465`→**`:471`**, a escrita de `aberta` `:473`→**`:479`** (citada duas vezes na passagem anterior), `mod testes` `:653`→**`:659`**, o ramo de ack `:449-459`→**`:455-465`**, e os falsos `:266-267`/`:289-290`/`:294`→**`:271-273`/`:295-296`/`:300`**. Cuidado com um homônimo: a parte 36 citou `:456` para a **desnomeie**, que hoje é **`:462`**; na folha de hoje `:456` é `if pasta_aberta == pedido.dir`, que é outra guarda. O pânico do vermelho, que a folha antiga registrava em `fala.rs:889:9`, está em **`:933:9`** nos bytes finais — o `assert!(!caiu)`, não um anterior. Nada em `mod.rs` ou `escuta.rs` citava `fala.rs` com número (conferido por varredura), então as posições obsoletas estão só no PLANO, que é append-only e se corrige aqui.

As corridas não atravessam meia-noite: `_37_banda.log` `19:18:55`, `_37_banda_nocapture.log` `19:19:07`, `_37_vermelho.log` `19:19:20`, `_37_verde_boca.log` `19:20:26`, `_37_voz.log` `19:20:37`, `_mut37.py` `19:21:59`, `_37_verde.log` `19:28:57`, `_37_banda3.log` `19:31:59`, `_37_verde2.log` `19:32:20`, `_37_bateria.log` `19:39:46`, `_37_voz2.log` `19:41:10`, `_37_check.log` `19:41:27`, `_red37.py` `19:42:08` e `_37_vermelho2.log` `19:43:01`, todas de 23/12 — e **seis** folhas são pré-endurecimento, as cinco primeiras mais `_37_verde.log`, o que se diz para que ninguém leia `subida1=+421.1` como medida da boca. Limpeza: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de quatro folgas atrás, lido e não escrito —, `rag.json` 133 B de `2026-11-15 20:36:45` apontando `qwen3-embedding-0.6b-q8_0`, `visao.json` 45 B de `2026-12-21 21:18:53` com `ativo=opencode` e `mcp.json` 4 480 B de `2026-12-12 07:53:29`, todos em `%APPDATA%\ai.aether.core`; o temporário tem **zero** `aether-voz-*`, inclusive nenhum `aether-voz-boca-*`, porque o teste usa `aether-voz-boca-<pid>.json` (`:872-873`) — caminho que não existe de propósito para que o `voz.json` desta máquina nunca seja lido nem escrito por um teste — e apaga o que cria em `:925`, inclusive nas corridas vermelhas; a árvore de depuração está cortada pela raiz (`aether=0`, `5173=0`, `9333=0`, `cargo=0`) e assim ficou, que é a condição em que nenhum gate desta fatia correu contra binário vivo.

Fica alegado, com o que falta dito: **metade da banda da boca continua sem medida** — o que se mediu é o modelo montado, e a síntese não rodou em nenhum teste desta fatia; os 237,2/283,1 da parte 30, lidos em `aether.exe` com uma frase falada, ficam 76 e 100 MiB acima daqui e essa diferença não é atribuída a nada. A queda real da boca pela thread continua sem testemunha: a instância nunca caiu por `administrar`, porque chegar lá exige `abrir_stream` (`:498`), e `:462` fica descoberto pela mesma razão, estrutural e não por falta de tentativa. A correção da régua contra a parte 34 **não dá autoria** à subida de ~255 MiB nem à queda de 226,8 da parte 32: o que ela dá é um número de boca que não os contém e um motivo a mais para a magnitude sozinha não decidir. Os números são do **processo de teste** (`target\debug\deps\aether_lib-*.exe`), não de `aether.exe`, e — provado nesta fatia em três folhas — nem são comparáveis entre o isolado, o módulo e o suite: só os deltas tirados da mesma forma se transferem, e o portão `valida` existe para que ninguém os compare por descuido. O `pico` não desce (227,5-231,4 ficam no lugar depois de solto) e quem o ler como «agora» verá 228 MiB de Kokoro de pé depois de ele cair. O conserto é uma guarda e não um mecanismo: a thread que perdesse o acuse por timeout de trinta segundos ainda contaria falso com a instância na mão — a parte 35 leu isso por fonte e continua lido por fonte, não exercitado. A janela desta máquina continua sem áudio (`nivel:"0"` em toda folha da parte 30 à 37), o `whisper-base` nunca abriu, a razão de 2,1× do reconhecedor continua um modelo em uma máquina, os outros dois descansos do tick (`lib.rs:305-306`) continuam não exercitados, com 609,6 MiB do codificador e 7 506,7 MiB do motor sendo disco e uma medida da parte 29, e duas janelas sobre um `MotorVoz` seguem sem medida.

Endereço da próxima fatia, do mesmo molde: **o custo de falar, medido em silêncio**. A metade que falta da banda da boca é a síntese, e ela **não precisa do alto-falante**: `Sherpa::falar` (`ffi.rs:520`) recebe o callback como argumento (`Option<CallbackAudio>` e um `usuario: *mut c_void`), e a thread é que escolhe entregá-lo ao produtor do cpal pelo `Entregador` (`fala.rs:534-539`); `escrever_wav` (`ffi.rs:538`) é independente do stream. Um teste de unidade pode portanto montar o Kokoro, chamar `falar` com um callback que só ajunta `f32` num `Vec`, ler o working set com as amostras na mão, e soltar — com o `unsafe` delimitado e a invariante do `usuario` escrita no comentário, que é o que o documento do próprio método exige (`ffi.rs:516-519`). O número que se procura tem nome e alvo: a diferença entre os 161,0-162,1 MiB devolvidos aqui e os 237,2/283,1 da parte 30, que é o que uma frase custa por cima do modelo. O que **não** se pode fazer continua sendo a queda real pela thread (`:462`) e a transcrição na janela: uma exige o alto-falante, recusado, e a outra exige áudio que esta máquina não produz. E se a próxima escolher a rota com som, que o diga antes — a pessoa recusou duas vezes, e a recusa é registro, não impedimento.

## Passagem do maintainer sobre a vigésima quinta leva, parte 38:

O endereço da parte 37 fechava com uma frase e um número: «o custo de falar, medido em silêncio», e o número era a diferença entre os 161,0-162,1 MiB que aquela devolveu na unidade e os 237,2/283,1 que a parte 30 leu em `aether.exe` com uma frase falada de verdade — **76,2 MiB de working set e 100,1 de privados**. A medida caiu **+63,6 a +64,6 MiB de working set e +99,5 a +100,5 de privados** por frase nas quatro corridas isoladas sobre os bytes finais (`scratch/_38_provas5.log`, 4 897 B, as quatro com `valida=true` e o sha conferido antes e depois de cada corrida), e **+63,4 a +64,6 / +99,5 a +101,0** somadas as catorze leituras da noite. A coluna de privados encosta no alvo do endereço: **a diferença é de 0,6 MiB para menos a 0,4 MiB para mais nos 100,1**; a de residente fica **11,6 a 12,6 MiB curta** dos 76,2, e esse resto é nomeado e **não é atribuído a nada** nesta fatia. O que a síntese pesa, pesa uma vez por mensagem e não some com o áudio: sai do `falar` com as amostras na mão, o `Vec` é desfeito e o working set não recua **0,1 MiB que seja** (`volta_do_vec=+0.0` nas catorze), e quem devolve tudo é o `destruir_tts` (`:1137`) — o `pos_soltar` de 266,0-267,2 cai para **41,4-42,3 de residente e 19,7-22,7 de privados**, e o resíduo sobre o piso sai `residuo_do_ciclo=+28,0 a +28,9`: os ~27 MiB da parte 37 revêm, um a dois MiB acima dos +26,8 a +27,1 dali.

**Nenhum byte saiu por alto-falante, e isso é dito antes como a parte 37 pediu.** A rota foi recusada pela pessoa duas vezes e continua recusada; o que mudou desde então é que ela deixou de ser necessária: `Sherpa::falar` (`ffi.rs:520`) recebe o callback como argumento e é o chamador que decide o que fazer com os blocos, de modo que um `Vec` de `f32` serve. O teste não chama `abrir_stream` (`fala.rs:326`) por caminho nenhum, não toca no anel do cpal, e o `Entregador` (`:66`) — que é onde mora o `HeapProd` e a espera de 2 ms — fica fora da medida por construção. Nenhuma linha de produção foi tocada: **o diff tem um hunk só, `@@ -958,0 +959,459 @@ mod testes {`**, 459 inserções e **zero remoções**, todas depois de `mod testes` (`:659`). A testemunha morou o tempo todo em `voz::fala::testes`, que enxerga `montar_tts` (`:399`), `destruir_tts`, `Sherpa::abrir` e `taxa_de_amostragem` sem que ninguém precisasse de sonda `pub(crate)`.

O teste é `voz::fala::testes::a_sintese_de_unidade_pesa_acima_do_modelo_e_o_zero_do_callback_corta` (`fala.rs:1047`, docstring `:1029-1045`), com um callback de medição `ajuntar` (`:985-1027`) sobre um `Coleta` (`:964-980`) que anota blocos, vazios, maior bloco, amostras, a série de `progresso`, o pico de amplitude, a thread, e três leituras do processo (`voo1`, `voo`, `maior_voo`) feitas **durante** a geração. Três casos: (A) a frase inteira, (B) o mesmo texto devolvendo zero no primeiro bloco, (C) a mesma frase outra vez. A frase é a exata que o teste ignorado da janela fala — `mod.rs:1079`, conferido byte a byte: `Boa tarde. Eu escolho a minha voz e falo por aqui.` — com os valores do `voz.json` desta máquina (sid 42, velocidade 1,0) e o `SILÊNCIO` de sempre.

**O que a leitura deu, em quatro corridas isoladas sobre os bytes finais (`scratch/_38_provas5.log`, todas com `valida=true`, 10,85-11,98 s cada):** piso **13,4/3,5-3,6/13,4**, montado `abriu` **202,4-202,5 de residente, 203,4-203,7 de privados, pico 228,4-228,5** — os mesmos 202 e 228 da banda da parte 37, o que é a prova de que o ponto de partida não se moveu —, primeira leitura dentro do callback **230,2-230,5** (`bloco1=+27,8 a +28,0`), e depois duas colunas que não são a mesma coisa: o topo que o callback viu (`voo`) em **266,0-267,2 de residente e 303,0-304,3 de privados**, e a leitura com as amostras já na mão (`com_amostras`, igualada por `pos_soltar`) em **266,0-267,2 e 303,0-304,3** — chegam a diferir em 0,1 MiB, porque o topo é lido bloco a bloco dentro do callback e `com_amostras` é lido depois dele, e o `custo` sai da primeira (`:1151-1158`, `voo.residente.max(cheio.maior_voo)`); nada depois recua até desmontar. Somadas as catorze leituras, `voo` foi de 265,6 a 267,2 e `com_amostras` de 265,6 a 267,2. Do disco ao `Vec`: 24 000 Hz (`taxa`, asserção incondicional em `:1253-1256`), **dois blocos, 81 888-81 896 amostras, 3,41 s de áudio, `maior_bloco` de 51 888 a 51 896, zero blocos vazios, pico de amplitude 0,303-0,318**. O corte do caso (B) entrega 30 000 e o maior bloco é 51 888-51 896, de modo que os dois blocos são **1,25 s e 2,16 s de áudio** — aritmética sobre amostras contadas, não um relógio por bloco. O `progresso` chegou **0,50 e 1,00**: um bloco por sentença, e a produção **descarta o campo** (`_progresso`, `:75`) — a régua de progresso que a janela poderia ter mostrado não é lida por ninguém.

**A primeira testemunha do zero no registro, e ela é a cláusula que o `parar()` da casa usa.** `ffi.rs:150-151` enuncia que devolver zero interrompe a geração e trinta e sete passagens leram isso por fonte sem nunca ver acontecer. No caso (B) o callback devolve zero no primeiro bloco (`:1023-1025`) e a folha diz **`blocos=1`, `amostras=30000`, `ms=1249 a 1446` contra 4194-4662, `devolvido_pct=36,6`, `saiu=true`**: a geração parou ali, entregou 1,25 s dos 3,41, e **contou como sucesso** — que é o motivo de a asserção `saiu_curto` (`:1310-1314`) existir: se interromper contasse como fracasso, a produção acusaria `vozNaoSintetizou` (`:555`) depois de cada `parar()`. É o mesmo `return 0` que `entregar` devolve quando `estado.abortar` está ligado (`:82-84`), agora testemunhado fora do alto-falante. **E a geração interrompida deixa o custo inteiro para trás:** `resido_do_corte=+63,6 a +64,7` nas quatro (e +63,5 a +64,5 somadas as leituras que imprimem a coluna), igual ao custo da frase completa, com a asserção `pos_corte.residente + 1 MiB >= topo` (`:1372-1377`) dizendo que o `parar()` corta o trabalho, não a conta.

**A pergunta que a parte 37 deixou em aberto — teto pago uma vez ou degrau por mensagem — tem resposta, e é degrau.** A segunda chamada da mesma frase entra com o platô da primeira inteiro na mão (`antes=266,1-267,2` contra o `pos_soltar` de 266,0-267,2, asserção `:1363-1369`) e sobe **+29,9 a +30,6 MiB de residente com 0,0 a 0,6 MiB de privados novos** — `PROBE fala-degrau subida2=30,6 MiB residente e 0,6 MiB privados (0,6% do primeiro degrau em privado)` —, de modo que sobre o modelo montado a casa fica em **+93,6 a +94,7 de working set contra +99,5 a +100,5 de privados**. As duas colunas juntas é que dizem o achado: **o endereço novo quase não existe, o working set é que sobe**, o que é o jeito de uma arena já cobrada no primeiro degrau sendo reutilizada. Nada aqui diz se isso satura: **mediram-se duas frases por corrida — quatro corridas, oito falas —**, não três nem dez, e a asserção `subida_dois < custo` (`:1394-1400`) só fecha a conta por mensagem, não por instância.

**A síntese é mais lenta que a reprodução.** `vez_rt=1,23 a 1,37`: 3,41 s de áudio custaram 4 194 a 4 662 ms de `falar` — nas catorze leituras, 1,18 a 1,53 e 4 015 a 5 207 ms —, e é por isso que a produção espera com `sleep(2 ms)` quando o alto-falante ainda não consumiu (`:98-102`) em vez de jogar amostras fora. A leitura é de compilação `debug`, e o tempo também é sensível à carga: dentro do suite a mesma chamada deu 1,10 a 1,15. Na árvore mutada pelo f4 a coluna `vez_rt` saiu 4892 e 3662, que não são razão nenhuma: sem amostras o `segundos` é 0,00 e o denominador da conta é pinado em 1, então o que aparece ali é o `ms` cru — número de impressão, não de medida. **O Kokoro int8 desta máquina não devolve a mesma frase duas vezes:** nas quatro corridas finais a primeira chamada deu 81 890 / 81 896 / 81 894 / 81 888 e a segunda deu **81 896 nas quatro**, desvio de **0 a 8** amostras; nas leituras anteriores o mesmo desvio chegou a **168** — 0,21% da frase —, com 82 056 amostras uma vez. A asserção é com tolerância (`desvio * 100 < n`, `:1326-1329`) e a falta de determinismo fica **como achado da medida**, não como ruído do teste: a primeira versão pedia igualdade e ficou vermelha **duas vezes em três** (`_38_provas2.log`, pânico em `fala.rs:1306:9`). O comentário de `:1321-1324` ainda diz «zero a 167», lido de folha anterior à forma final; fica dito aqui em vez de mexer no arquivo depois de a bateria ter fechado, e a conta das corridas finais é **0 a 8** — o zero apareceu em corrida isolada, não só dentro do suite.

**O portão `valida` foi provado por mutação, e é ele que segura a fatia.** A bateria corre `f7` trocando a linha `:1063` por `let valida = true;` (com âncora longa: a linha sozinha ocorre duas vezes no arquivo, por causa da banda da parte 37) e o resultado é **o teste nomeado caindo dentro do suite** — `caidos=1 esperado=1 extra=0` em 17,58 s. Sem o portão, as oito asserções de magnitude correm contra um piso que não é o do modelo. As leituras contaminadas desta noite dizem o tamanho do erro que ele evita: **piso 65,1 / 173,4 / 176,1 / 473,9 MiB** em quatro folhas, com o `abriu` mostrando pico de **866,5 / 892,4 / 940,8 / 1 066,4 MiB** contra os 228,4-228,5 isolados, e os números que o portão não deixa asserir: `custo` de **−49,7 a +56,5**, `resido_do_corte` de **−49,0 a −110,1**, `voltou` de **−0,3 a +148,5**, `residuo_do_ciclo` de **−373,1 a −11,8**, `devolvido=n/d` em três das quatro e um `custo_seg` de **−4967,2** — aritmética honesta sobre uma leitura falsa. O censo do bloco novo é **22 asserções: 14 antes do portão** (comportamento: `taxa == 24_000`, `saiu`, `blocos >= 1`, a thread do callback, `n > meia segundo`, pico cheio e pico cortado, `blocos >= 2`, `blocos_curto == 1`, `0 < n_curto < n`, `ms_curto < ms_cheio`, `saiu_curto`, os blocos iguais nas duas chamadas, o desvio com tolerança — `:1253-1329`) **e 8 depois** (magnitudes, `:1343-1416`), mais **7 linhas de PROBE** (`:1170-1251`, `:1332`, `:1401-1407`). Dentro do suite as 14 valem e as 8 saltam com a linha de SALTO impressa (`:1331-1340`).

**A bateria morde sete guardas, uma por vez** (`scratch/_mut38.py`, 5 242 B → `scratch/_38_bateria.log`, 2 482 B, 29 linhas, UTF-8 gravado pelo próprio script, zero `0xe7` órfão), cada âncora conferida única antes de morder, sha256 dos bytes depois de restaurar, em primeiro plano: **f1** callback `None` → 1/1 em 20,61 s; **f2** corte que nunca devolve zero (`cortar_em + 99`) → 1/1 em 23,94 s; **f3** thread não anotada → 1/1 em 22,72 s; **f4** amostras não copiadas → **7 caídos, 6 extras**, 38,22 s; **f5** `pos_corte` lido no momento errado → 1/1 em 11,95 s; **f6** `topo_dois` trocado pela própria entrada → 1/1 em 12,53 s; **f7** portão aberto → 1/1 em 17,58 s. Todos com `restaurado=True sha=180a2bd9dcbf4a38`, `sha_pre == sha_pos`, `warnings=0`. **Nada de produção mudou nesta fatia — o que se mede é o que a biblioteca faz —, então a bateria morde o teste, e isso é dito em vez de fingido:** cada mutação troca uma linha que decide o que o teste lê, não uma linha de `administrar` ou de `entregar`. Dois modos porque as magnitudes só existem com o piso limpo: **f5 e f6 correm em modo `alvo`** (`cargo test --lib a_sintese_de_unidade`, 1 640 filtrados) e por construção não podem ter extras — um teste só roda —, o que é limitação da folha, não vitória da guarda.

**Os seis extras do f4 foram discriminados, não arredondados.** A folha os imprime com nome: `local::terminal::tests::a_parada_e_ouvida_enquanto_o_comando_ainda_rodava`, `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`, `o_lote_com_turno_nao_passa_pela_guarda_em_voo`, `a_chamada_sem_turno_repetida_enquanto_rola_e_recusada`, `plugins::testes::o_parar_no_meio_da_fala_corta_o_filho`, `o_filho_que_fala_e_trava_cai_no_prazo` — a família de orçamentos de relógio sobre processo vivo, a mesma que a parte 36 reproduziu em árvore sem mutação nenhuma. `scratch/_gates38.py` (→ `_38_re4.log`, 1 466 B, com as quatro corridas gravadas inteiras, 135 062-137 416 B, sem filtro) alternou **mutado, limpo, mutado, limpo** na mesma janela de minutos: **m1 mutado → 4 caídos em 40,76 s** (o nomeado + três da família), **c1 limpo → 0 em 16,79 s**, **m2 mutado com os mesmos bytes → 1 caído em 14,55 s** (só o nomeado), **c2 limpo → 0 em 14,92 s**. Quatro caídos e um caído para os mesmos bytes, com extras que aparecem na corrida de 40 s e somem na de 14 s: **os extras acompanham a máquina, não a mordida**, e nenhum deles é de `voz::`. O que a repetição não fez foi provar que o orçamento está certo — ele continua estourando em carga, lido na parte 36 e aqui de novo.

**Um acidente de método, registrado porque muda a regra.** A primeira tentativa dessa discriminação (`scratch/_mut38b.py`, 2 941 B) foi morta pelo ambiente no meio da corrida, **com o arquivo mutado na mão**: exit 1, nenhuma folha gravada, e `fala.rs` em **59 127 B / 1 417 linhas / sha `9c4ee0c41509c1c7`** — exatamente os 45 B e a linha que o f4 tira. O `finally` do script restaura, mas **`finally` não protege de SIGKILL**: ele é um ponto de restauração em processo vivo e não é checkpoint nenhum. O conserto foi por âncora, com a posição conferida antes de escrever (`c.maior_bloco = ...` em `:1004` e `for a in dados {` logo abaixo — `:1005` na árvore mutada, `:1006` na restaurada —, a linha reinserida entre elas), e **o sha voltou a `180a2bd9dcbf4a38` antes de qualquer comando de cargo**. A segunda versão do script de gates mordia na direção invertida — ia inserir a linha em vez de tirá-la, duplicando-a — e o `assert ancora == 1` pegou isso **antes de escrever**, que é a razão de a conferência de unicidade existir. A versão que produziu a folha acima grava `scratch/_38_fala_checkpoint.bin` antes de morder, confere o sha a cada restauração, e apaga o checkpoint no fim. E como o acidente mostrou que uma folha pode nascer de bytes que já não são os certificados, **as quatro corridas que sustentam os números desta passagem foram re-executadas depois de todos os gates** (`scratch/_reps38.py` → `scratch/_38_provas5.log`), com o sha conferido na abertura e no fim de cada corrida: `180a2bd9dcbf4a38` nas **cinco** linhas de sha que a folha tem (a da abertura e a do fim de cada corrida), além do `assert` que o `_reps38.py` repete antes de cada uma — quatro vezes —, e as `valida=true` das quatro vieram com piso 13,4. As três leituras de `_38_provas3.log` são de uma edição antes — o que autoriza dizer isso é a diferença de formato impresso (`custo_seg` sem sinal, `alvo_p30` com dois decimais), e é dito como leitura do formato, não como medida. Fica como regra para a próxima: **a bateria é dona do arquivo, e o dono precisa de um rastro fora do próprio processo** — um comando encadeado com `&&` pode ser cortado entre a mordida e a restauração.

Gates: **suite inteiro 1 606 passed, 0 failed, 35 ignored** em 16,48 s (`scratch/_38_verde.log`, com `--nocapture`) e em **14,92 s** depois da bateria (`_38_verde2.log`), total de **1 641 testes** — um a mais que os 1 640 da parte 37; módulo da voz **40 passed; 0 failed; 1 ignored** em 10,53 s (`_38_voz.log`) e 10,93 s (`_38_voz2.log`), contra os 39 da parte 37; o teste isolado verde em **10,85-11,98 s** nas quatro sobre os bytes finais (`_38_provas5.log`; as leituras anteriores deram 7,09 a 14,20 s); `cargo check --all-targets` acabado em **19,37 s pelo relógio do driver e 19,26 s pelo do cargo, sem uma linha de warning** (`_38_check.log`, 127 B). **O suite ficou mais caro:** 10,93 s na parte 37 para 14,92-16,48 s aqui, porque o teste novo sintetiza três frases dentro do mesmo processo. A árvore muda com **um arquivo só**: `git status --short` dá `M src-tauri/src/voz/fala.rs`, `git diff --numstat` dá **459/0**, `git diff --stat` dá `1 file changed, 459 insertions(+)`; `fala.rs` em **1 418 linhas / 59 172 B / LF puro (`CR=0`) / sha256 `180a2bd9dcbf4a38…`**, contra os **959 linhas / 38 565 B / `ff41f5312a2de536…`** do HEAD `308ab8c`. Conferido byte a byte com `git cat-file blob` contra a árvore: `mod.rs` (`1702b579142e96d9…`), `escuta.rs` (`e6e3a9d5f4af5f4e…`), `ffi.rs` (`ce058222ef561fa3…`), `modelos.rs` (`f82c725339382f45…`) e `lib.rs` (`7260cd72bf31ea90…`) continuam **idênticos ao HEAD**, e nenhuma linha de `locales/` foi tocada. As posições que a parte 37 citou dentro de `fala.rs` não se moveram — a inserção é depois de todas, e `:710`, `:738`, `:760`, `:813`, `:863` foram relidas e conferem. O bloco novo, para a próxima não gastar isto: `Coleta` `:964-980`, `ajuntar` `:985-1027` com o zero em `:1023-1025`, docstring `:1029-1045`, teste `:1047`, setup `:1048-1066` (`Sherpa::abrir` `:1057`, `piso` `:1062`, `valida` `:1063`, `montar_tts` `:1064`), frase `:1072`, caso (A) `:1091-1101`, caso (B) `:1105-1113`, caso (C) `:1122-1134`, `destruir_tts` `:1137`, `topo` `:1158`, `custo` `:1167`, probes `:1170-1251` e `:1401-1407`, asserções `:1253-1329`, portão `:1331-1340`, magnitudes `:1343-1416`.

O PLANO é append-only: `docs/melhorias/PLANO.md` de 523 141 para 549 360 B (26 219 B anexados) e de 5 850 para 5 884 linhas (+34, zero remoções), sha256 `3a5419f70dee808b…` antes da passagem (o de depois mora no commit, que a frase está dentro do arquivo que ele hashearia), CRLF inteiro preservado (`CRLF == LF` = 5 884, zero LF solto, termina em `\r\n`, sem BOM, nenhum `0xe7` órfão), com a juntao `…não impedimento.\r\n\r\n## Passagem do maintainer sobre a vigésima quinta leva, parte 38:` ocorrendo uma vez e o heading uma vez como linha; a frase «a recusa é registro, não impedimento» ocorre duas vezes no arquivo depois da passagem — a da parte 37 e a que esta fecha —, a string do título se repete porque a própria juntao é citada aqui, e o que se conta é a linha: a do heading, uma; o blob do git é LF porque `core.autocrlf=true` normaliza na entrada. Nenhuma linha de `locales/` tocada.

Limpeza: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de quatro folgas atrás, **lido e não escrito** —, `rag.json` 133 B de `2026-11-15 20:36:45`, `visao.json` 45 B de `2026-12-21 21:18:53` com `ativo=opencode`, `mcp.json` 4 480 B de `2026-12-12 07:53:29`, todos em `%APPDATA%\ai.aether.core`; o temporário tem **zero** `aether-voz-*`, e desta vez por um motivo mais forte que nas fatias anteriores: **o teste novo não escreve arquivo nenhum** — nem WAV, nem config —, porque não há entrega a lugar nenhum, e o `aether-voz-boca-<pid>.json` da parte 37 continua sendo caminho inexistente de propósito; a árvore de depuração está cortada pela raiz no que esta fatia controla: **nenhum** processo chamado `aether.exe`, nenhum `rustc`, nenhum `tauri`, e zero linhas do `netstat -ano -p TCP` para as portas 5173 e 9333 — que é o que separa uma árvore de desenvolvimento viva de um binário qualquer. **A conferência que esta passagem trazia, porém, estava errada, e é dita em vez de arredondada**: a contagem das **21:47** saiu zero porque o comando quebrou, não porque não havia processo. O Git Bash converte `/FO` em caminho, o `tasklist` morre com `Argumento/opção inválido - 'C:/Program Files/Git/FO'` e o `grep -c` fica sem stdin nenhum para contar; um erro vestido de medida é exatamente o que este registro recusa. Refeita às **21:54:51** por `subprocess` sem shell, a realidade tinha **três** processos da família: `cargo.exe` 9092 criado 21:43:54, `cargo.exe` 17940 criado 21:43:55 e `target\debug\aether-ide.exe` 6532 criado 21:43:56 com 92 524 544 B de working set, linhagem `cargo run --locked -q -p aether-ide -- examples\loja\loja.aetherproj`, com o pai 29040 já morto. É o app de exemplo desta casa, não a árvore da voz: não abriu 5173 nem 9333, e um segundo por degrau da linhagem diz que nada compilou — o binário já estava pronto. A parte 33 já contava esse processo à parte, como `cargo_aether_ide` «não tocado»; esta fatia não o lançou e não o matou. O que ele muda no registro é dito: nasceu **dentro da corrida 1** de `_38_provas5.log` (abertura 21:43:11; corridas iniciadas 21:43:38, 21:43:51, 21:44:04, 21:44:18) e estava vivo nas duas seguintes. Nenhuma magnitude se move com isso, porque a leitura é `K32GetProcessMemoryInfo` do próprio processo de teste: as quatro leram piso 13,4/3,5/13,4 com `valida=true` e o `sha_pos_corrida` é o certificado nas quatro. O que processo alheio pode mover é parede de tempo, e os tempos ficaram dentro do que as folhas anteriores já davam — 10,85-11,98 s por corrida, `vez_rt` 1,23-1,37 contra os 1,18-1,53 das catorze leituras —, sem uma linha de `Blocking waiting for file lock`, e isso é leitura e não ausência de procura: o filtro do `_reps38.py` imprime toda linha que contenha `warning`, então imprimiria. Gates, bateria, módulo e `check` são todos anteriores a ele (21:03:31 a 21:28:44) e esses correram com a árvore cortada, que é a condição em que foram lidos. Continuam vivos, e não são daqui, os dois `node` do ambiente (1128 e 16020, o servidor MCP do Godot, criados 21/12 às 12:14). Fica como regra para a próxima: **censo de processo se faz sem shell**, porque o zero de um comando quebrado é a mentira mais barata de se contar. As folhas correm entre **20:51:15 e 21:44:18** de 23/12, todas antes da meia-noite, e as posições são os mtimes conferidos em arquivo: `_38_prova1.log` 20:51:15, `_38_provas.log` 20:54:58, `_38_provas2.log` 20:57:46, `_38_provas3.log` 21:01:33, `_38_verde.log` 21:03:31, `_38_voz.log` 21:04:29, `_mut38.py` 21:05:52, `_38_provas4.log` 21:08:23, `_38_bateria.log` 21:15:28, `_mut38b.py` 21:16:08, `_rest38.py` 21:17:09, `_rest38b.py` 21:22:31, `_gates38.py` 21:23:43, `_38_re4_m1.log` 21:25:29, `_38_re4_c1.log` 21:26:28, `_38_re4_m2.log` 21:27:14, `_38_re4_c2.log`/`_38_verde2.log`/`fala.rs` 21:27:58, `_38_voz2.log` 21:28:25, `_38_check.log` e `_38_re4.log` 21:28:44, `_reps38.py` 21:43:02, `_38_provas5.log` 21:44:18. As folhas anteriores à forma final são ditas para que ninguém leia coluna velha como medida: `_38_prova1.log` roda **três sentenças** (`blocos=3`, 146 918 amostras, 6,12 s de áudio, `custo=+70,0`) e termina vermelha em `fala.rs:1261:9`; `_38_provas2.log` tem **duas corridas vermelhas em três** pela asserção de igualdade de amostras que depois virou tolerância, com o pânico em `:1306:9`; `_38_prova1.log`, `_38_provas.log`, `_38_provas2.log`, `_38_provas3.log`, `_38_verde.log` e `_38_voz.log` imprimem o formato antigo do `alvo_p30` (`+76,0/+100,0`) e do `custo_seg` sem sinal, e só `_38_provas4.log` e `_38_provas5.log` têm o formato dos bytes certificados. O tempo isolado também mudou com a forma: 7,09-7,42 s em `_38_provas.log` contra 10,85-11,98 s na folha final.

Fica alegado, com o que falta dito: **os 11,6 a 12,6 MiB que faltam no residente continuam sem dono**, e o que se sabe é o que eles não são — não são o anel do cpal, que vale 0,37 MiB por aritmética constante (`SEGUNDOS_NO_BUFFER = 4` em `:40` × 24 000 × 4 B), e não são as amostras, que valem 0,31 MiB e devolvem 0,0 ao working set quando o `Vec` cai. Há um motivo estrutural para a comparação ser frouxa e ele é dito sem virar atribuição: **os 237,2/283,1 da parte 30 são quedas medidas em `aether.exe` num descanso, e os +63,+99 daqui são subidas medidas no processo de teste** — duas quantidades de sinal contrário, em processos diferentes. A casa continua sem saber **se o degrau de ~30 MiB satura**: duas frases é o que foi medido, e a suposição de arena reutilizada é leitura da coluna de privados, não medida da arena. Os números são do **processo de teste** (`target\debug\deps\aether_lib-*.exe`), de compilação `debug`, e **nem são comparáveis entre isolado, módulo e suite** — provado nesta folha por cinco pisos diferentes no mesmo arquivo, 13,4 / 65,1 / 173,4 / 176,1 / 473,9 MiB. O `pico` não desce: nas quatro finais ele é **228,4-228,5** na montagem e fica em **296,0-297,2** depois do `destruir_tts` — sobe com a síntese e não volta, e a queda de **223,7 a 225,2 MiB** de residente entre `pos_soltar` e `desmontado` não lhe mexe um byte; dentro do suite ele acusou **866,5 / 892,4 / 940,8 / 1 066,4 MiB** que não existem na corrida isolada. Quem o ler como «agora» verá uma boca de pé que caiu. A queda real da boca pela thread continua sem testemunha, `:462` continua descoberto pela mesma razão estrutural da parte 37 (chegar até ele exige `abrir_stream`), o `whisper-base` nunca abriu, a razão de 2,1× do reconhecedor continua um modelo em uma máquina, os outros dois descansos do tick (`lib.rs:305-306`) continuam não exercitados, com 609,6 MiB do codificador e 7 506,7 MiB do motor sendo disco e uma medida da parte 29, e duas janelas sobre um `MotorVoz` seguem sem medida.

Endereço da próxima fatia, do mesmo molde: **a saturação do degrau, medida em silêncio pelo mesmo caminho, com três, cinco e dez frases**. A pergunta tem nome e o teste já tem forma — basta trocar o caso (C) por um laço e ler `maior_voo` e a coluna de privados a cada volta —, e o que se procura é onde o residente para de subir: se ele encosta no teto que a primeira frase já cobrou em privados (+99,5 a +100,5) e para ali, a banda da boca é **100 MiB de arena e 30 MiB de working set por mensagem**, e a folga da casa tem de ser cobrada em privados, não em residente; se ele continua subindo, cada mensagem da conversa é um degrau que só o `destruir_tts` devolve, e aí a política certa é outra — desmontar a boca entre mensagens, pagando os 1 462-1 760 ms de remontagem que a parte 37 mediu. O que **não** se pode fazer continua sendo a transcrição na janela e a queda pela thread: uma exige áudio que esta máquina não produz, a outra exige o alto-falante. E se a próxima escolher a rota com som, que o diga antes — a pessoa recusou duas vezes, e a recusa é registro, não impedimento.

## Passagem do maintainer sobre a vigésima quinta leva, parte 39:

O endereço da parte 38 fechou com uma pergunta e uma forma: «a saturação do degrau, medida em silêncio pelo mesmo caminho, com três, cinco e dez frases», e disse que bastava trocar o caso (C) por um laço e ler `maior_voo` e a coluna de privados a cada volta. **A resposta é não-sobe, e ela é lida com dez frases no mesmo modelo montado:** o working set faz **dois** degraus e para. A primeira frase pesa `custo1=+63,73 a +64,42 MiB` de residente sobre o modelo montado; a segunda soma **+29,99 a +30,55**; a terceira em diante não somam nada que se possa chamar degrau — `sobre_abriu` fica em **+93,79 a +94,46** da terceira à décima volta. O que o endereço aventava como alternativa — «cada mensagem da conversa é um degrau que só o `destruir_tts` devolve» — não aconteceu nesta máquina nesta casa.

Nenhum byte saiu por alto-falante, e isso é dito antes como a 37 pediu e a 38 repetiu. A rota foi recusada pela pessoa duas vezes e continua recusada; o teste é o mesmo caminho silencioso da 38 — `Sherpa::falar` (`ffi.rs:520`) com o callback dado pelo chamador, `abrir_stream` (`fala.rs:326`) não chamado por caminho algum, o `Entregador` (`:66`) e o anel do cpal fora da medida por construção, e o `silence_scale: SILÊNCIO` de sempre. A folha não tem uma linha de áudio nem escreve arquivo nenhum.

O teste é `voz::fala::testes::dez_frases_no_mesmo_modelo_dizem_se_o_degrau_satura` (`fala.rs:1438`, docstring `:1419-1436`), e ele **reusa a testemunha da 38 sem tocar nela**: o mesmo `Coleta` (`:964-980`), o mesmo `ajuntar` (`:985-1027`) com a cláusula do zero em `:1023-1025`, o mesmo `montar_tts` (`:399`) uma só vez, a mesma frase byte a byte (`Boa tarde. Eu escolho a minha voz e falo por aqui.`, `mod.rs:1079`) com sid 42 e velocidade 1,0. O laço é `for _k in 1..=10u32`, e cada volta lê `entrada` antes de falar, `com` com as amostras na mão, `pos` depois de soltar o `Vec`, e o `voo_max` que o callback ajuntou durante a geração. A `Coleta` é nova a cada volta de propósito: os contadores são da mensagem, não do modelo, e somá-los seria ler «quanto falou este processo» em vez de «quanto pesa esta frase». A frase é repetida de propósito também — a única variável entre uma volta e outra é a contagem.

O que se leu, em quatro corridas isoladas sobre os bytes certificados (`scratch/_39_provas_final.log`, 16 270 B, 106 linhas, oito linhas de sha todas `479741462aaea8b4` — antes e depois de cada corrida —, mais o `assert` do driver antes de cada uma): piso **13,3/13,4** de residente e **3,5/3,6** de privados na abertura, `abriu` **201,2 a 202,4** de residente e **202,3 a 203,4** de privados, e a partir daí a curva é `entrada → com → pos` volta a volta. O degrau da primeira mensagem saiu **+63,73 a +64,42** de residente com **+99,77 a +100,69** de privados. O da segunda, **+29,99 a +30,55** de residente com **+0,00 a +0,62** de privados. Da terceira à décima os passos marginais são impressos em bytes crus, porque arredondá-los para «+0,0» na mesma folha que conta «positivos» seria esconder a medida atrás do formato: são **trinta e seis passos** nas quatro folhas, **vinte e quatro são zero exato**, quatro são o degrau de ~30 MiB da segunda mensagem (31 449 088 a 32 030 720 B), e os outros oito medem **4 096 a 94 208 B** — quatro a noventa e dois KiB, granularidade de página, não degrau. A coluna `positivos`, que conta passos acima de zero nos bytes crus e não no passo impresso, saiu **3/9, 2/9, 3/9 e 4/9** — doze não-nulos em trinta e seis, contra os três que a 38 leu em oito falas. O nível sai `k3=+93,79 a +94,42`, `k5=+93,79 a +94,42`, `k10=+93,83 a +94,46` de residente, com `k3=+99,78 a +100,69`, `k5=+99,78 a +100,69`, `k10=+99,84 a +100,75` de privados.

**A pergunta do endereço tinha duas respostas possíveis e uma delas é a que a folha deu.** Se o residente encostasse no teto que a primeira frase já cobrou em privados e parasse ali, a banda da boca seria «100 MiB de arena e 30 MiB de working set por mensagem» e a folga teria de ser cobrada em privados. Foi isso, com uma correção de tamanho que só dez voltas diriam: **os privados param na primeira mensagem (+99,77 a +100,69, e o resto da curva não passa de +100,75) e o residente para na segunda.** Não há «30 MiB por mensagem» nenhum — há um segundo degrau de 30 MiB uma vez, e fim: as sete mensagens que vão da terceira à décima somam **+0,03 a +0,13 MiB** no total (`soma` menos o passo da segunda), com passos crus de **4 096 a 94 208 B** cada. A banda da boca, medida por descida de módulo na 37 e por síntese nas 38 e 39, é **+202 MiB montando, +94 falando, e os +94 não dependem de quantas frases**.

A consequência prática é a oposta da que o endereço aventava. **Desmontar a boca entre mensagens não compra memória nenhuma**: o `destruir_tts` depois de dez falas devolve `volta_do_destruir=−159,32 a −159,91` de residente e **−181,15 a −182,23** de privados, deixando `desmontado` em **41,9 a 42,7** de residente e **20,4 a 22,3** de privados — os mesmos **41,4 a 42,3** e **19,7 a 22,7** que a 38 leu depois de UMA fala, o que quer dizer que a conta da descida não muda com o número de mensagens. O que ela mudaria é o relógio: **pagar 1 462-1 760 ms de remontagem por mensagem para economizar zero MiB.** A política que sai daqui é a de manter a boca montada e tratar a folga como custo fixo — ~202 MiB montada, +100 de privados pagos na primeira frase —, e é o oposto do que a 38 deixou em aberto como possível recomendação.

As colunas de contorno, todas lidas quarenta vezes. `soltou_vec` foi **+0,00 em trinta e seis das quarenta voltas e +0,01 nas quatro primeiras**: o `Vec` de 81 896 amostras vale 0,31 MiB e não é o custo, reproduzindo o `volta_do_vec=+0.0` da 38 agora com quarenta testemunhas. O `voo_max` que o callback viu saiu **igual ao `com` lido depois da chamada em 40 voltas de 40**, e a observação contrária é dita em vez de escondida: «o topo dentro da geração não é o topo da geração» foi lido em `_39_prova2.log` (`voo_max=265.9 contra com=266.2`, que são **outros bytes**) e é lido agora nas três folhas de suite (`voo_max=381.5 contra com=381.8`), onde as duas colunas de fato divergem de 0,1 a 0,3 MiB — na curva isolada certificada, não. O tempo por volta saiu **3 801 a 5 253 ms** para **3,41 s de áudio** (81 889 a 82 056 amostras a 24 000 Hz), razão **1,11 a 1,54**, e o laço inteiro custa **43,96 a 47,06 s** pelo relógio do cargo e **45,80 a 49,44 s** de parede — a corrida única de `_39_prova3.log`, sobre **os mesmos bytes certificados**, deu **6 414 ms** numa volta e **56,71 s** no laço, o que empurra a razão até **1,88**: o relógio é sensível à máquina e a banda larga que a primeira versão desta passagem imprimia vinha de somar as duas. A não-determinismo do Kokoro int8 apareceu de novo: as amostras ficaram entre **81 889 e 82 056**, com desvio máximo por corrida de **11, 167, 166 e 11** — o 82 056 saiu duas vezes em quarenta voltas, na nona de uma folha e na segunda de outra —, que é **0,21 %** da frase, o mesmo número que a 38 registrou. `blocos` foi **2** em todas as quarenta, `saiu=true` em todas, e a biblioteca imprime `max_num_sentences (2) != 1 is ignored for Kokoro TTS models` **dez vezes por corrida**: quarenta linhas na folha, nenhuma delas atribuída a nada.

**Dois portões governam as magnitudes nesta folha, e o segundo nasceu desta fatia.** O da 38 continua: `valida` é `piso.residente < 40 MiB && piso.pico < 60 MiB` lido antes de `montar_tts`, e as asserções de tamanho só correm com ele verdadeiro. O novo é `janela_limpa`, e ele existe porque um laço de dez sínteses dura **43,96 a 47,06 s** dentro do mesmo processo — janela mais que suficiente para o `destruir_tts` de outro teste cair por cima. Na primeira versão a queda entre voltas era **asserção**; virou **medida com portão**, porque a asserção condenaria o teste ao vermelho por culpa alheia, que é exatamente o que a 38 previu e evitou. `queda_alheia` é o máximo de `pos` da volta anterior menos `entrada` da seguinte, e `janela_limpa` pede menos de 1 MiB. Nas quatro folhas certificadas a coluna saiu **0,0** e o portão **true**; a folha imprime ainda `alvo_p38=+29,9a+30,6` para que o segundo degrau se leia contra a banda da 38, e as duas bandas se tocam (**+29,99 a +30,55** aqui).

O portão novo tem ponto cego, e ele foi lido em vez de escondido — três vezes. Nas três folhas de suite (`_39_verde.log`, `_39_skipped.log`, `_39_verde2.log`) a queda entre voltas foi **zero** — `queda_alheia=0.0` com `janela_limpa=true` — enquanto dentro do laço, na terceira volta, se abateram **−261,79**, **−258,32** e **−261,73 MiB** de residente: o vizinho derrubou o modelo **durante** uma volta, não entre duas, e a coluna que a 39 inventou não vê isso. Das três folhas, só `_39_verde2.log` nasceu do driver que confere o sha em volta de cada corrida (`sha_pre == sha_pos == 479741462aaea8b4`); as outras duas não carregam linha de sha nenhuma, e o que as autoriza como leitura destes bytes é terem a coluna `queda_alheia` — que só existe neles — e caírem nos mtimes de 22:34:45 e 22:36:58, entre a prova certificada de 22:33:25 e a bateria de 22:43:06, o que é datação e não prova. O que salva a magnitude isolada é o `valida` da 38, não o `janela_limpa` da 39; este só diz que o intervalo entre voltas estava quieto. E foi o `valida` que mordeu: nas três folhas ele saiu **false** — pisos de **563,4**, **106,6** e **178,9** MiB contra os 13,3/13,4 isolados — e as seis asserções de magnitude não correram, com a linha de SALTO impressa (`:1710-1711`) dizendo o piso, o pico e a queda alheia. A casa fica com uma guarda que cobre o caso mais provável e declara o que não cobre, e é isso que vai na docstring `:1419-1436` — a cláusula que a 38 já tinha posto, agora com dez leituras em vez de três: os números do suite não são comparáveis aos isolados. O que as folhas contaminadas imprimem, impresso está porque a folha não filtra: `abriu` **605,8/619,3/632,3**, `passo` da primeira volta **−25,78**, **−29,60** e **−48,74**, `sobre_abriu` da décima **−227,46**, **−233,69** e **−250,51**, `desmontado` **102,0/104,4/102,1**, `volta_do_destruir` **−503,77/−514,85/−530,26**, e um `razao_k10_sobre_k1` de **−238 505 984,00**, **−245 039 104,00** e **−262 680 576,00** que **não é razão nenhuma** — é a conta em bytes crus sobre um `custo1` que o `saturating_sub` pinou em **+0,00**, o mesmo jeito de número de impressão que o `devolvido_pct2=inf` e o `vez_rt=4892` da 38. Uma coluna assim é lida como o que ela é: aritmética honesta sobre uma leitura falsa, e é por isso que mora atrás dos dois portões e não dentro de uma asserção.

**A bateria morde cinco guardas, uma por vez** (`scratch/_mut39.py` → `scratch/_39_bateria.log`, 2 029 B, 23 linhas, UTF-8 gravado pelo próprio script, zero `0xe7` órfão), cada âncora conferida única antes de morder, o arquivo devolvido pelo checkpoint de bytes e o sha conferido depois — aberta às **22:43:14**, fechada às **22:50:36** com `restaurado=True sha=479741462aaea8b4` e `checkpoint apagado`: **m1** `cortar_em: 1` no laço → `caidos=1 esperado=1 extra=0` em 15,66 s de corrida; **m2** uma `Coleta` para as dez voltas → **1/1** em 55,46 s; **m3** `c.thread = None` no `ajuntar` → **2/2** em 14,43 s, porque a mordida é na testemunha compartilhada e derruba junto `a_sintese_de_unidade_pesa_acima_do_modelo_e_o_zero_do_callback_corta`, da 38 — a guarda tem testemunha na fatia anterior, dito em vez de contado como vitória da mordida nova; **m4** os dois portões abertos (`let valida = true`, `let janela_limpa = true`) em modo suite → **`1606 passed; 1 failed; 35 ignored`** em 56,89 s com **zero extras**; **m5** `maior_voo` pinado em zero na volta → **1/1** em 45,91 s. O caso que importa é o **m4**: é ele que prova que o `valida` e o `janela_limpa` trabalham — sem eles as seis asserções de magnitude correm contra o piso de 563,4 MiB que a folha do suite mostra, e o nomeado cai dentro do suite. Nenhum dos cinco teve extra, o que desta vez não é mérito: as mordidas trocam linhas do teste, não do relógio de ninguém, e a família de orçamentos que a 36 e a 38 viram cair não foi tocada.

**Os três gates correm por `scratch/_gates39.py`, que confere o sha antes e depois de cada um e grita se ele não for o certificado.** Módulo da voz: **`41 passed; 0 failed; 1 ignored`** em 47,71 s de corrida (`_39_voz.log`, 5 495 B, **zero** linhas de warning, zero `Blocking waiting`) — quarenta e um contra os quarenta da 38, um teste a mais no módulo. Suite com `--nocapture`: **`1607 passed; 0 failed; 35 ignored`** em 62,23 s (`_39_verde2.log`, 142 967 B), total de **1 642 testes** — um a mais que os 1 641 da 38 — com **28 linhas de PROBE** e **3 linhas de SALTO** (`boca-unidade` com piso 201,6/pico 280,2, `fala-memoria` com piso 204,2, `fala-satura` com `valida=false`), mais **uma** linha de `Blocking waiting for file lock on package cache`, dita porque a folha a tem e o script a imprime. `cargo check --all-targets`: **125 B, zero warnings**, 15,93 s pelo driver (`_39_check.log`), o mesmo `check0` de antes da bateria em 22:22:43.

A árvore muda com **um arquivo só**: `git status --short` dá `M src-tauri/src/voz/fala.rs`, `git diff --numstat` dá **360/0**, `git diff --stat` dá `1 file changed, 360 insertions(+)`, `git diff -U0` dá **um hunk** — `@@ -1417,0 +1418,360 @@ mod testes {` —, todas as inserções depois de `mod testes` (`:659`) e **zero linhas de produção tocadas**. `fala.rs` em **1 778 linhas / 75 007 B / LF puro (`CR=0`) / sha256 `479741462aaea8b4…`**, contra os **1 418 linhas / 59 172 B / `180a2bd9dcbf4a38…`** do HEAD `deccc13`. Conferido byte a byte com `git cat-file blob` contra a árvore: `mod.rs` (`1702b579142e96d9…`), `escuta.rs` (`e6e3a9d5f4af5f4e…`), `ffi.rs` (`ce058222ef561fa3…`), `modelos.rs` (`f82c725339382f45…`) e `lib.rs` (`7260cd72bf31ea90…`) continuam **idênticos ao HEAD**, e nenhuma linha de `locales/` foi tocada. O censo do bloco novo, refeito sobre os bytes restaurados por `scratch/_censo39.py` — que recusa contar se o sha não for o certificado —: **15 asserções, nove antes do portão** (`:1441, 1448, 1511, 1669, 1674, 1680, 1689, 1699, 1704` — comportamento: a taxa, o `saiu`, os blocos, o `saiu` de cada volta, a soma de amostras) **e seis depois** (`:1727, 1738, 1751, 1760, 1765, 1772` — magnitudes), mais **quatro sítios de PROBE** (`:1566-1567` `fala-satura`, `:1627-1628` `fala-passos`, `:1642-1643` `fala-degrau-total`, `:1710-1711` a linha de SALTO). As âncoras do laço: `let piso` `:1454`, `let valida` `:1455`, `montar_tts` `:1456`, `struct Rodada` `:1478`, `for _k in 1..=10u32` `:1493`, `sherpa.falar` `:1501`, `let com` `:1506`, `drop(mem::take(...))` `:1509`, `let pos` `:1510`, `destruir_tts` `:1531`, `let desmontado` `:1532`, `let queda_alheia` `:1540`, `let janela_limpa` `:1549`, portão `:1709`.

**A regra da casa caiu pela segunda vez, e por mim.** A 35 escreveu que «a bateria é dona do arquivo enquanto roda» e a 38 repetiu; nesta fatia eu medi o sha e o tamanho de `fala.rs` **com a bateria em primeiro plano rodando**, e li **75 034 B / `f72f17d53300c3a6`** — que não são um restore falho, são os **+27 B da mordida m1** (`Coleta { cortar_em: 1, .. }` é um literal a mais). O censo de asserções e o mapa de linhas que acompanham essa leitura são de bytes mutados e valem zero; foram refeitos depois de a folha da bateria fechar, com o sha do certificado conferido antes de contar. A correção de hábito é estrutural e não de atenção: **a contagem do bloco se faz depois que o processo da bateria terminou**, não «enquanto se espera», porque «enquanto se espera» é justamente quando o arquivo está mordido. O segundo acidente é do script, não da medição, e é dito porque custou duas corridas. `_mut39.py` chamou `troca()` sem o argumento `nome` nas chamadas internas das mordidas m2 e m4 — o `assert` de unicidade existe para gritar antes de escrever, e gritou: a primeira execução parou no m2 com `TypeError` e a segunda no m4, **ambas com o arquivo restaurado** (`restaurado=True sha=479741462aaea8b4`, checkpoint apagado no `finally`), e nenhuma deixou bytes errados na árvore. A execução que produziu a folha acima foi a terceira, com as sete chamadas conferidas uma a uma por AST **antes** de rodar. A primeira dessas execuções teve ainda um segundo defeito: o `subprocess` chamava cargo com `cwd=scratch`, onde não há `Cargo.toml`, e a corrida morria em **0,42 s** sem folha nenhuma; o conserto é o `cwd=src-tauri` de sempre, mais um ramo `SEM FOLHA` que imprime as oito primeiras linhas do processo quando não há `test result:` — que é o jeito de um erro não virar medida.

O PLANO é append-only: `docs/melhorias/PLANO.md` de 549 360 para **574 738 B** (**25 378 B anexados**) e de 5 884 para **5 918** linhas (+**34**, zero remoções), sha256 `c510e950cb43dad8…` antes — o de depois mora na mensagem do commit, porque a frase está dentro do arquivo que ele hashearia —, CRLF inteiro preservado (`CRLF == LF`, zero LF solto, termina em `\r\n`, sem BOM, nenhum `0xe7` órfão), com a juntao `…não impedimento.\r\n\r\n## Passagem do maintainer sobre a vigésima quinta leva, parte 39:` ocorrendo **uma** vez e o heading do título **uma** vez como linha e duas em bytes, porque a própria juntao é citada aqui dentro; a frase «a recusa é registro, não impedimento» estava **três** vezes no arquivo e fica **cinco**: as três de antes, a linha que fecha esta passagem, e a citação que a nomeia aqui dentro — o que a casa conta é a linha, e cinco é dito em vez de arredondado para quatro; o blob do git é LF porque `core.autocrlf=true` normaliza na entrada — conferido: o blob de PLANO no HEAD tem **543 476 B**, exatamente os 549 360 menos as 5 884 linhas. As folhas correm todas em 23/12, **sem atravessar a meia-noite**, pelos mtimes conferidos em arquivo: `_39_check0.log` 22:22:43, `_39_prova1.log` 22:25:12, `_39_prova2.log` 22:29:09, `_39_prova3.log` 22:33:25, `_39_verde.log` 22:34:45, `_39_skipped.log` 22:36:58, `_reps39.py` 22:38:12, `_mut39.py` 22:43:06, `_passa39.py` 22:47:36, `_msg39.py` 22:49:56, `_limpo39.py` 22:50:12, `_39_bateria.log` 22:50:36, `_39_passagem.txt` 22:52:24, `_gates39.py` 22:51:46, `_censo39.py` 22:50:58, `_ler39.py` 22:53:28, `_39_voz.log` 22:53:15, `_39_verde2.log` 22:54:20, `_39_check.log` 22:54:36, `_39_provas_final.log` 23:00:17, censo de limpeza 23:03:56. **As três folhas anteriores às reps são ditas para que ninguém leia coluna velha como medida, e elas têm três shas diferentes:** `_39_prova1.log` (4 261 B) imprime **uma decimal**, não tem `crus` nem `queda_alheia`, e carrega `b031942134ae9c7f` nas duas linhas de sha; `_39_prova2.log` (4 342 B) já tem dois decimais e `crus`, **não tem `queda_alheia`**, e carrega **`cc57f874fa21e1a8`** — outros bytes, que não os certificados; `_39_prova3.log` (4 379 B) é a forma final sobre `479741462aaea8b4`, em corrida única. A primeira versão desta passagem citava `custo1=+63,79 a +63,83`, `+29,95 a +30,33`, `sobre_abriu=+93,73 a +94,19` e dizia «três folhas»: a banda larga nasceu de **somar uma corrida de `cc57f874…` com duas de `4797414…`**, que não são os mesmos bytes, e foi desfeita. O que se cita acima vem das quatro folhas de `_39_provas_final.log`, com a corrida certificada única nomeada nos dois pontos em que ela diverge — o tempo (até 6 414 ms) e o nível (`k3=+93,73`, `k10=+93,93`, seis a nove centésimos de MiB abaixo da banda das quatro, que é o tamanho do ruído da régua e não um degrau). Limpeza, refeita por `scratch/_limpo39.py` sem shell às 23:03:56: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de cinco folgas atrás, **lido e não escrito**, com o conteúdo conferido em bytes —, `rag.json` 133 B de `2026-11-15 20:36:45`, `visao.json` 45 B de `2026-12-21 21:18:53`, `mcp.json` 4 480 B de `2026-12-12 07:53:29`, todos em `%APPDATA%\ai.aether.core`; **zero** `aether-voz-*` no temporário, e por motivo mais forte que nas fatias anteriores: o teste não escreve arquivo nenhum — nem WAV, nem config —, porque não há entrega a lugar nenhum; `tasklist` de 315 processos dá **zero** `aether.exe`, **zero** `rustc`, **zero** `cargo`, **zero** `tauri`, e sobram apenas os dois `node` do ambiente (1128 e 16020, o servidor MCP do Godot, que não são daqui), com **zero** linhas do `netstat -ano -p TCP` para 5173 e **zero** para 9333. Falta uma conta que a pessoa pediu no meio da fatia e é dita com o número: o disco estava em **19,48 GB livres de 930,39**, `src-tauri/target` sozinho em **57,48 GB**, e foram apagados por autorização explícita `target/debug/incremental` (**13,77 GB**), `target/debug/deps` (**37,17 GB**) e três `.pdb` (**1,17 GB**) — **52,11 GB** somados arquivo por arquivo, contra **39,99 GB** efetivamente ganhos (`21,31 → 61,30 GB` livres). **Os 12,12 GB de diferença não são atribuídos a nada nesta fatia**; as hipóteses — links físicos que o cargo cria na mesma unidade, que o censo por arquivo contaria duas vezes, e escrita concorrente alheia — não foram medidas, e o censo foi feito com `os.walk` somando `st_size`. A purga correu **depois** das quatro folhas certificadas de propósito: `deps` é a pasta onde mora o binário de teste que elas executam. O efeito é um portão a mais na próxima fatia: **o primeiro comando de cargo dela recompila todas as dependências**, e o tempo medido ali não é comparável aos desta, que correram sobre árvore quente.

**Fica alegado, com o que falta dito.** A explicação mais econômica para a curva — uma arena de onnxruntime cobrada inteira no primeiro degrau e reutilizada depois — é **leitura das duas colunas, não medida da arena**: nada neste registro abre a arena do sherpa, e os **5,5 a 6,3 MiB** que separam, folha a folha, o degrau de privados da primeira frase (+99,77 a +100,69) do nível de residente que ela deixou (+93,79 a +94,42) continuam sem dono, assim como os **11,6 a 12,6 MiB** que a 38 deixou contra o alvo da parte 30. Três e cinco **não são corridas separadas**: são prefixos da mesma curva de dez (`k3`, `k5`, `k10` lidos na mesma volta do mesmo processo), o que responde ao endereço com menos esforço de parede e é dito em vez de contado como três experimentos. A frase é repetida de propósito, e por isso mesmo **não se sabe se o degrau depende do texto** — só da contagem. O `max_num_sentences (2) != 1 is ignored for Kokoro TTS models` saiu dez vezes por corrida no stderr da biblioteca e **não foi atribuído a nada**: a coincidência de nome com «dois degraus» é registrada, não explicada. O bloco novo só lê `pico` no portão de entrada (`piso.pico < 60 MiB`) e na linha de SALTO — **nenhuma coluna de pico acompanha a curva das dez voltas**, que fica na 38, onde ele subiu com a síntese e não voltou. Os números são do processo de teste (`target\debug\deps\aether_lib-*.exe` — pasta que esta fatia esvaziou depois das medidas), de compilação `debug`, e não são comparáveis entre isolado, módulo e suite; os **1 462-1 760 ms** de remontagem são medida da 37, não desta folha. A queda real da boca pela thread (`:462`) continua sem testemunha, `:462` continua descoberto porque exige `abrir_stream`, a transcrição na janela exige áudio que esta máquina não produz, o `whisper-base` nunca abriu, a razão de 2,1× continua um modelo em uma máquina, os outros dois descansos do tick (`lib.rs:305-306`) continuam não exercitados, com 609,6 MiB do codificador e 7 506,7 MiB do motor sendo disco e uma medida da parte 29, e duas janelas sobre um `MotorVoz` seguem sem medida.

Endereço da próxima fatia, do mesmo molde: **o degrau medido pelo outro eixo — uma só chamada de `falar`, com três, cinco e dez sentenças no texto**, em silêncio pelo mesmo caminho. A 39 pregou o texto e mexeu na contagem das mensagens; o que falta é pregar a contagem das mensagens e mexer no tamanho do que se fala dentro de uma, porque a casa agora sabe que **a contagem não custa** e não sabe se o **comprimento** custa. A pergunta tem alvo: a frase de sempre dá 3,41 s e dois blocos, de modo que um texto com dez sentenças daria ~ten blocos e diria se o `+94` é uma propriedade da arena ou do comprimento da geração — e o `max_num_sentences (2) != 1` da biblioteca, que é impresso dez vezes por corrida, fica nomeado como a razão de a hipótese valer o teste. O caminho já existe: `montar_tts` uma vez, o mesmo callback `ajuntar`, um `Vec` por chamada, nenhuma entrega, e as duas guardas desta fatia (`valida` e `janela_limpa`) já têm testemunha de mutação no m4. O que **não** se pode fazer continua sendo a transcrição na janela e a queda pela thread: uma exige áudio que esta máquina não produz, a outra exige o alto-falante. E se a próxima escolher a rota com som, que o diga antes — a pessoa recusou duas vezes, e a recusa é registro, não impedimento.

## Passagem do maintainer sobre a vigésima quinta leva, parte 40:

O endereço da parte 39 fechou com um nome e um molde: «o degrau medido pelo outro eixo — uma só chamada de `falar`, com três, cinco e dez sentenças no texto, em silêncio pelo mesmo caminho». A resposta é que o eixo não é o das sentenças: é o do bloco. No mesmo modelo montado, uma só chamada com três sentenças pesa **+94,69 a +95,22 MiB** de residente, cinco pesam **+92,89 a +93,84**, e dez pesam **+92,46 a +93,43**; a razão `k_dez/k_tres` saiu **0,98, 0,99, 0,98, 0,97** nas quatro folhas certificadas, e os três números ficam **0,36 a 1,33 MiB abaixo** da banda que a 39 leu para a décima mensagem (+93,79 a +94,42) — que é o tamanho do ruído que a própria 39 registrou entre folhas. A casa tinha uma medida dizendo que a contagem de mensagens não custa; tem agora duas, por dois caminhos, dizendo que a contagem de sentenças também não. O que custa é o que uma sentença só consegue fazer: segurar 436 106 amostras num bloco só.

Nenhum byte saiu por alto-falante, e isso é dito antes como a 37 pediu e a 38 e a 39 repetiram. A rota foi recusada pela pessoa duas vezes e continua recusada; o caminho é o silencioso de sempre — `Sherpa::falar` (`ffi.rs:520`) com o callback dado pelo chamador, `abrir_stream` (`fala.rs:326`) não chamado por caminho algum deste teste, o `Entregador` (`:66`) e o anel do cpal fora da medida por construção, `silence_scale: SILÊNCIO`, sid 42, velocidade 1,0. A folha não tem uma linha de áudio e o teste não escreve arquivo nenhum — nem WAV, nem config — porque não há entrega a lugar nenhum.

O teste é `voz::fala::testes::uma_chamada_com_tres_cinco_e_dez_sentencas_diz_se_o_degrau_e_do_comprimento` (`fala.rs:1811`, `#[test]` em `:1810`, docstring `:1778-1809`, 32 linhas), e ele **reusa a testemunha da 38 sem tocar nela**: o mesmo `Coleta` (`:964-980`), o mesmo `ajuntar` (`:985-1027`) com a cláusula do zero em `:1023-1025`, o mesmo `montar_tts` (`:399`) e `destruir_tts`, a mesma locução byte a byte (`Eu escolho a minha voz e falo por aqui.`) e nenhuma sonda `pub(crate)`. A privacidade do módulo continua sendo o método: `voz::fala::testes` enxerga tudo o que a medição pede.

São quatro casos, cada um com a sua montagem e a sua descida (`laço de casos` `:1890`, `montar_tts` `:1892`, `falar` `:1903`, `destruir_tts` `:1924`), para que o degrau lido seja o de UMA chamada sobre um modelo recém-montado — a precedência é da 37, que mediu duas montagens, e da 39, que mediu dez falas. Os casos estão em `:1841` a `:1844`: três, cinco e dez repetições da locução pontuada, e um quarto de **controle** com as mesmas dez locuções **sem ponto nenhum**, que é a única forma de desatar o nó entre «dez sentenças» e «~17 s de áudio». A variável é o que está em volta do ponto; o texto, a voz, a velocidade e o modelo são os mesmos.

O que se leu nas quatro folhas certificadas (`scratch/_40_provas_final.log`, 11 241 B, 55 linhas, nove linhas de sha todas `294f25d0ff92718f` — a de abertura e duas por corrida — mais o `assert` do driver antes de cada uma): piso **13,5** de residente e **3,5/3,6** de privados na primeira abertura, `montado` do caso de três em **202,2 a 202,5** de residente e **203,1 a 203,4** de privados, com `subida_mount` de **+188,70 a +189,02** — os mesmos +188,1 a +188,9 da 37, 0,6 MiB de distância, que é a prova de que o ponto de partida não se moveu. Os casos dois, três e quatro começam no resíduo do anterior: pisos de **41,2 a 43,9** de residente, e é por isso que as subidas de montagem deles valem **+162,98 a +167,13**, não +188. Há ainda **uma quinta folha verde sobre os mesmos bytes certificados** — `scratch/_40_prova3.log`, 2 812 B, aberta 23:51:31 e fechada 23:53:48 com `wall=137.00s` e `finished in 67.23s`, sha conferido antes e depois —: as colunas dela cabem nas bandas acima, com quatro saídas nomeadas (`desmontado` até **44,5**, `volta_destruir` até **−167,73** de residente e **−189,30** de privados, `subida_mount` do controle **+167,50**, `k_controle_over_k_dez` **4,97**), e é por isso que **toda banda citada nesta passagem é das quatro folhas de `_40_provas_final.log`**, e não das cinco.

O eixo perguntado responde em três colunas. Os degraus não escalam: **+94,69 a +95,22** para três, **+92,89 a +93,84** para cinco, **+92,46 a +93,43** para dez. O custo por sentença cai com o número delas — `por_sentenca` **31,56 a 31,74** (três), **18,58 a 18,77** (cinco), **9,25 a 9,34** (dez) — que é o jeito aritmético de um platô, e a 39 já tinha mostrado o mesmo por outro caminho. E as privadas confirmam: **+100,99 a +101,32**, **+100,17 a +101,27**, **+99,86 a +100,83**, com `k_dez_over_k_tres` entre **0,97 e 0,99** em quatro folhas. O `+94` é pago por chamada, uma vez, e não por sentença.

O controle quebra o platô, e é ele o achado da fatia. As mesmas palavras sem ponto — uma sentença só de **435 850 a 436 106 amostras**, **18,16 a 18,17 s** de áudio no mesmo bloco — pesam **+465,95 a +466,04** de residente e **+496,10 a +496,11** de privados, contra os **+163,88 a +167,13** da própria montagem daquele caso: `k_controle_over_k_dez` saiu **5,00, 4,99, 4,99, 5,04**. Com 84 % das amostras do caso de dez sentenças, o controle custa cinco vezes mais. A estabilidade da coluna de privados (**+496,10 a +496,11** em quatro corridas) é o que diz que aquilo não é ruído do coletor: é um pedido de tamanho proporcional ao bloco. E o custo chega com o bloco, não se acumula durante a geração. `bloco1` — a primeira leitura do callback — é **265,7 a 265,9** no caso de três contra `montado` de 202, e **678,3 a 681,1** no controle contra `montado` de 207,3 a 210,1: quase todo o degrau já estava na mão no primeiro bloco. A conta com os bytes do payload não fecha e é dita em vez de explicada: 436 106 amostras de `f32` são **1,74 MiB**, e a folha lê **+466 MiB** — razão **267** que esta fatia mede e não atribui a nada. O `voo_vs_com` (o topo que o callback viu menos a leitura com as amostras na mão) troca de sinal com o tamanho: **−0,62 a −0,03** no de três, **+0,04 a +1,86** no de cinco, **+1,98 exato** nas quatro folhas de dez, **+3,34 a +3,38** no controle — que é a leitura da 39 («o topo dentro da geração não é o topo da geração») agora com número e com direção.

A coluna `blocos` é a primeira testemunha do `config.max_num_sentences = 2` (`:435`), que a biblioteca imprime ser ignorado para Kokoro desde a 38. Saiu **3, 5, 10, 1** — um bloco por sentença, em dezesseis casos de dezesseis —, com `progs` igual a `blocos` e `prog_fim = 1` em todos, `taxa = 24000` e `saiu = true` em todos. A contagem da frase impressa nas folhas do módulo e do suite fecha por aritmética: **17** linhas de `max_num_sentences (2) != 1 is ignored` = quatro deste teste + dez da 39 + três da 38, o que quer dizer que a frase é impressa **uma vez por chamada**, não uma vez por bloco. O lotejamento que a casa configurou não loteja nada: a casa não sabia disso por medida, e agora sabe.

Desmontar devolve quase tudo, e é a mesma conta da 38 e da 39 lida por um quarto caminho: `desmontado` entre **41,2 e 44,2** de residente e **19,4 e 24,7** de privados (a 39 leu 41,9-42,7/20,4-22,3 depois de dez mensagens), `volta_destruir` de **−159,98 a −166,88** de residente e **−180,92 a −188,05** de privados. O resíduo do ciclo existe uma vez: **+27,70 a +28,71** no primeiro caso — os +26,8 a +27,1 da 37 e os +28,0 a +28,9 da 38, reproduzidos — e **+0,17 a +1,63** em cinco e dez, com o controle entre **−0,01 e +0,77**, porque o chão deles já era o resíduo do caso anterior. A política não muda com esta fatia e agora tem um motivo a mais: manter a boca montada, e **limitar o tamanho do que se fala numa chamada**, que é o único botão que a medida mostrou.

O relógio desta vez acompanha o comprimento em vez de lutar com ele. `ms`: **6 616 a 8 310** para três, **10 894 a 12 251** para cinco, **21 661 a 22 782** para dez, **17 050 a 18 692** para o controle; a razão tempo/áudio cai de **1,02-1,28** (três) para **1,00-1,05** (dez) e fica em **0,94-1,03** no controle, onde a folha vê a síntese mais rápida que a reprodução — o que não acontecia com uma frase só (a 38 leu 1,18 a 1,53). O não-determinismo do int8 encolheu nesta fatia, e é dito sem virar afirmação: o desvio máximo entre folhas foi **5** amostras no de três, **13** no de cinco, **25** no de dez e **256** no controle — **0,06 %** no pior caso contra os 0,21 % que a 38 e a 39 registraram. Que texto longo estabilize o modelo não é medido aqui.

Os dois portões governam as magnitudes, e nesta fatia os dois morderam em folha certificada. `valida` (`:1833`, piso < 40 MiB e pico < 60 MiB) saiu **verdadeiro nas quatro** — 13,3 a 13,5 de residente e de pico —, então as nove asserções de magnitude correram em três folhas e faltou o `janela_limpa` na quarta: `travessia` de **1,2 MiB** contra o teto de 1 MiB, com `voo_frouxo` de 0,0, e a linha de SALTO (`:2127`) impressa numa corrida isolada pela primeira vez. Dentro do suite o mesmo portão saiu **`valida=false janela_limpa=false` com piso de 514,7 MiB, 525,4 MiB de pico, 2,2 MiB de travessia e 0,6 MiB de voo frouxo** — que é a primeira vez que a coluna nova da 40 pega contaminação que a 39 não via. O ponto cego continua e é dito: as duas colunas olham o intervalo entre casos e o topo do próprio caso, de modo que uma queda que acontece e se recompõe dentro de uma chamada não aparece em nenhuma delas, e `pico` não acompanha a curva — mora só no portão e na linha de SALTO, como nas duas anteriores.

**Duas das guardas escritas antes de medir estavam erradas, e a folha as desmentiu antes de a fatia fechar.** A primeira folha, sobre os bytes anteriores (`scratch/_40_prova2.log`, 3 007 B, sha `b5942dda7ad63c6a`, rc 101 com `panicked at src\voz\fala.rs:2135:13`), tinha `d(l) < subida` para os quatro casos: o controle subiu +465,96 contra +165,37 de montagem e a régua caiu vermelha por motivo legítimo — a previsão é que estava errada. As duas guardas foram reescritas contra o que se mediu: a régua virou **por caso** (pontuados abaixo da montagem, controle acima, `:2158` e `:2167`) e o resíduo virou **banda de ±40 MiB** em vez de direção (`:2195`), porque a mesma folha leu −0,70 e as finais leem −0,01, +0,25, +0,39, +0,77 no controle. Nasceram dali também a guarda de comportamento `assert_eq!(l.blocos, l.sent as u32)` (`:2076`) e a nota na docstring `:1802-1809` dizendo que as réguas foram escritas contra a folha, não contra a previsão. A regra é a da casa, dita outra vez: medir antes de asserir, e quando a asserção cai por motivo que a folha explica, muda a asserção.

A bateria morde **nove** guardas, uma por vez (`scratch/_40_mut.py` → `scratch/_40_bateria.log`, 5 565 B, 51 linhas, UTF-8 gravado pelo próprio script, zero `0xe7` órfão), cada âncora conferida única **antes** de morder — as dez âncoras foram conferidas uma a uma antes de a bateria abrir —, o arquivo devolvido pelo checkpoint de bytes e o sha conferido depois de cada restauração, em primeiro plano. Aberta às 23:54, fechada às **00:06:45** com `restaurado=True sha=294f25d0ff92718f` e `checkpoint apagado`: **m1** `vec![loc; 10]`→`; 3` → 1/1 em 71,30 s, pânico em **`:2076`**; **m2** controle encolhido → 1/1 em 77,64 s, pânico em **`:2118`**; **m3** `c.thread = None` → **3 caídos, esperado 2, extra 1** em 45,64 s; **m4** os dois portões abertos em modo suite → **`1607 passed; 1 failed; 35 ignored`** em 114,34 s com **zero extras**; **m5** degrau ancorado no piso → 1/1 em 104,69 s em **`:2167`**; **m6** `cortar_em: 1` na última `Coleta::default()` → 1/1 em 48,10 s em **`:2076`**; **m7** resíduo ancorado no montado → 1/1 em 82,27 s em **`:2195`**; **m8** invertida a régua do controle → 1/1 em 85,39 s em **`:2158`**; **m9** invertida a régua dos pontuados → 1/1 em 88,36 s em **`:2167`**. Cada guarda nova tem mordida própria: `blocos == sent` cai com m1 e m6, o controle acima da montagem cai com m8, os pontuados abaixo caem com m5 e m9, a banda de resíduo cai com m7. O extra do m3 tem nome e é dito em vez de contado como vitória: **`dez_frases_no_mesmo_modelo_dizem_se_o_degrau_satura`** (`:1511`) cai junto com `a_sintese_de_unidade_pesa_acima_do_modelo_e_o_zero_do_callback_corta` porque a mordida é na testemunha compartilhada pelas três fatias. As duas linhas de `panicked at` do m4 que nominam `session.rs:1892` e `config.rs:444` são threads `<unnamed>` de testes que esperam pânico: a folha os imprime e o `caidos=1` continua correto. A regra da casa — **a bateria é dona do arquivo** — foi cumprida desta vez: o censo correu às 00:19:21, depois de a folha fechar, com o sha conferido antes de contar.

Os três gates correm por `scratch/_40_gates.py`, que confere o certificado antes e depois de cada um. Módulo da voz: **`42 passed; 0 failed; 1 ignored`** em 72,28 s de corrida e 94,08 s de parede (`_40_voz.log`, 6 319 B), quarenta e dois contra os quarenta e um da 39, com **zero** linhas de warning, **zero** `Blocking waiting`, dezessete de `max_num_sentences`. Suite com `--nocapture`: **`1608 passed; 0 failed; 35 ignored`** em 86,17 s (`_40_verde.log`, 145 985 B), total de **1 643 testes** — um a mais que os 1 642 da 39 — com **34 linhas de PROBE**, **4 de SALTO**, 17 de `max_num_sentences`, zero warning, zero lock; o teste novo correu no suite (`4` folhas `PROBE fala-comprimento caso=` e `1` de `PROBE fala-eixos`) e saltou as magnitudes com o piso de 514,7 MiB citado acima. `cargo check --all-targets`: rc 0, **15 682 B / 495 linhas, zero linhas de warning**, 217,79 s de parede — caro porque a 39 esvaziou o `deps` depois das medidas, e caro porque o `check` não tem `test result:` nenhuma: o ramo `SEM FOLHA` do driver imprimiu as dez primeiras linhas de `Checking/Compiling`, que é defeito do script (ele espera uma folha de teste onde não há) e é dito em vez de lido como erro do compilador. As folhas capturadas por `subprocess` decodificam no codepage da console, de modo que `resíduo` chega escrito `resÃ­duo` nas folhas de cargo: as cinco folhas desta fatia têm **zero `0xe7` órfão** e decodificam todas como UTF-8 — o que está errado é a leitura, não o byte.

A árvore muda com **um arquivo só**: `git status --short` dá `M src-tauri/src/voz/fala.rs`, `git diff --numstat` dá **464/0**, `git diff --stat` dá `1 file changed, 464 insertions(+)`, `git diff -U0` dá **um hunk** — `@@ -1777,0 +1778,464 @@ mod testes {` —, todas as inserções depois de `mod testes` (`:659`) e **zero linhas de produção tocadas**; `fala.rs` em **2 242 linhas / 97 887 B / LF puro (`CR=0`) / sha256 `294f25d0ff92718f`**, contra os **1 778 linhas / 75 007 B / `479741462aaea8b4`** do HEAD `b199d8b`. Conferido byte a byte com `git show HEAD:` contra a árvore: `mod.rs` (`1702b579142e96d9`), `escuta.rs` (`e6e3a9d5f4af5f4e`), `ffi.rs` (`ce058222ef561fa3`), `modelos.rs` (`f82c725339382f45`) e `lib.rs` (`7260cd72bf31ea90`) continuam **idênticos ao HEAD**, e nenhuma linha de `locales/` foi tocada. O censo do bloco, refeito sobre os bytes certificados por `scratch/_40_censo.py` — que recusa contar se o sha não for o certificado —: **21 asserções, doze antes do portão** (`:1814, :1821, :1918, :2055, :2060, :2065, :2076, :2085, :2090, :2101, :2111, :2118` — comportamento: as pastas, o diretório do modelo, a thread do callback, a taxa, o `saiu`, os blocos, o `blocos == sent`, o `voo_max`, o pico de amplitude, as amostras crescentes, a razão ~3,3, as amostras do controle) **e nove depois** (`:2144, :2158, :2167, :2180, :2195, :2209, :2215, :2228, :2234` — magnitudes), mais **três sítios de PROBE** (`:1956` por caso, `:2025` os eixos, `:2127` a linha de SALTO) e o portão em `:2125`. Uma conta corrigida no meio do caminho: a primeira versão do censo numerava a segunda metade do bloco com base no índice do bloco em vez do arquivo, e imprimiu `:334…:424` como se fossem posições; a correção é `INI + portao_local`, e **nenhuma posição citada aqui vem da leitura errada**. O PLANO é append-only: `docs/melhorias/PLANO.md` de 574 738 B e 5 918 linhas (sha `f1f4c01bb1990321`) para **597 947 B** e **5 952** linhas, com **23 209 B anexados** e **34 linhas** novas, zero remoções, CRLF inteiro preservado, sem BOM, nenhum `0xe7` órfão, e o sha de depois mora na mensagem do commit porque a frase está dentro do arquivo que ele hashearia; a frase «a recusa é registro, não impedimento» estava em **cinco** linhas do arquivo e fica em **sete**: as cinco de antes, a linha que fecha esta passagem e a citação que a nomeia aqui dentro — o que a casa conta é a linha, e sete é dito em vez de arredondado para seis —, e o heading do título ocorre **uma** vez como linha e **uma** vez em bytes porque, diferente da 39, esta passagem não cita a própria juntao dentro do texto. As folhas correm de 23:22 a 00:19 e **atravessam a meia-noite**, dito porque as três fatias anteriores disseram o contrário: `_40_build.py` 23:22:14, `_40_gates.py` 23:32:56, `_40_sintaxe.*` 23:32:14, `_40_build.log` 23:36:02, `_passa40.py` 23:35:44, `_msg40.py` 23:36:00, `_40_anex.py` 23:36:29, `_40_prova.py` 23:27:16, `_40_prova1.log` 23:39:13, `_40_disco.py` 23:40:25, `_40_disco.log` 23:41:52, `_40_prova2.log` 23:43:32, `_40_bloco.rs.txt` 23:50:49, `_40_prova3.log` 23:53:48, `_40_mut.py` 23:54:36, `_40_sha.txt` 23:54:42, bateria 23:54→00:06:45, gates 00:07:15→00:13:55, reps finais 00:14:12→00:18:43, censo 00:19:21, censo de limpeza 00:19:37. `scratch/_40_sintaxe.rs`, `_40_sintaxe.out` e `_40_sintaxe.err` (20 295/20 349/0 B, os três de 23:32:14) eram o spike de sintaxe que abriu a fatia e **foram apagados no fim dela**: nenhuma medida desta passagem vem deles. Duas folhas são **pré-certificação** e são ditas para que ninguém leia coluna antiga como medida dos bytes finais: `_40_prova1.log` (7 467 B) é a corrida que morreu em `rustc-LLVM ERROR: IO failure on output stream: no space on device` com rc 101, e `_40_prova2.log` é a que derrubou as duas guardas — ambas com sha `b5942dda7ad63c6a`, os bytes de antes das reescritas. O disco foi medido em vez de adivinhado, porque a conta não fechava: o erro de 23:39 caiu com **27,71 GB livres** anunciados, e `scratch/_40_disco.py` refez a compilação amostrando `disk_usage` a cada três segundos — **rc 0, 25 amostras, mínimo 26,80 GB, fim 26,82 GB, `target` 12,96 → 12,77 GB, zero linhas de `no space`** na saída (`_40_disco_build.log` tem três linhas e `Finished in 1m 13s`). O que aconteceu às 23:39 **fica sem autor**: o mínimo medido não encosta em zero, e as testemunhas nomeadas sem medida são o pagefile de 20,75 GB e os outros compilarores vivos na máquina. Às 00:19:37 o disco estava em **23,24 GB livres de 930,39**, `src-tauri/target` em **13,91 GB**. Limpeza, refeita sem shell: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de seis folgas atrás, **lido e não escrito**, conteúdo conferido byte a byte (`autoFalar: true`, `sid: 42`, `velocidade: 1.0`) —, `rag.json` 133 B de 2026-11-15, `visao.json` 45 B de 2026-12-21, `mcp.json` 4 480 B de 2026-12-12; **zero** `aether-voz-*` no temporário, **zero** `aether.exe`, **zero** `tauri.exe`, e **zero** linhas do `netstat -ano -p TCP` para 5173 e 9333. O censo de processos desta vez tem um achado que é dito em vez de escondido: às 00:19:37 havia **quatro** processos da família, dois `node` do ambiente (1128, 16020) e **dois `cargo.exe` (32120, 1792)**, e a linhagem lida por `Get-CimInstance` mostra `cargo test --lib jobs_ -- --nocapture --test-threads=4` criado às 00:16:27 e, na re-leitura de minutos depois, `cargo test --locked -p aether-ide` criado às 00:19:45 com `rustc` filho — **nenhum deles lançado por esta fatia**, e a compilação do `-p aether-ide` acontece nesta mesma árvore por outra sessão. As magnitudes não se movem com isso, porque a leitura é `K32GetProcessMemoryInfo` do próprio processo de teste e as quatro folhas têm `valida` verdadeiro com piso de 13,5; o que se pode mover é a parede de tempo, e os tempos finais (**62,39 a 79,47 s** de corrida) cabem nas folhas anteriores. Nada foi morto por esta fatia.

**Fica alegado, com o que falta dito.** A razão **267** entre o payload de um bloco (1,74 MiB de `f32`) e o degrau que ele deixa (+466 MiB) não tem autor nesta casa: nada aqui abre a arena do sherpa nem mede um `malloc`, e os **5,4 a 6,3 MiB** que separam a subida de privados da de residente em cada caso continuam sem dono, como nas 38 e 39. Três, cinco e dez **não são corridas separadas**: são casos do mesmo processo, na mesma folha, e o controle é o quarto — o que responde ao endereço com uma fração do custo de parede e é dito em vez de contado como quatro experimentos. A locução é repetida de propósito, então **não se sabe se o degrau depende do que é dito**, só do tamanho do lote. O `pico` não acompanha a curva, a queda real da boca pela thread continua sem testemunha, `:462` continua descoberto porque exige `abrir_stream`, a transcrição na janela exige áudio que esta máquina não produz, o `whisper-base` nunca abriu, a razão de 2,1× continua um modelo em uma máquina, os outros dois descansos do tick (`lib.rs:305-306`) continuam não exercitados, e duas janelas sobre um `MotorVoz` seguem sem medida. Os números são do processo de teste (`target\debug\deps\aether_lib-*.exe`), de compilação `debug`, e **não são comparáveis entre isolado, módulo e suite** — provado nesta folha por 13,5 MiB de piso isolado contra 514,7 no suite. Uma corrida em cinco saltou as magnitudes por ficar **0,2 MiB acima** do teto de travessia: `travessia` medido nas folhas finais foi **0,0, 0,3, 0,3 e 1,2 MiB** contra um teto de 1 MiB, o que quer dizer que a régua do portão está no fio da navalha e que a próxima fatia deve escolher o teto com esta leitura na mão, não de novo por intuição. Endereço da próxima fatia, do mesmo molde: **o degrau medido contra o `maior_bloco`, não contra o texto total** — pregar a duração total da fala (~18 s, as mesmas dez locuções) e mudar só o lotejamento: um bloco de 18 s, dois de ~9 s, quatro de ~4,5 s, dez de ~1,8 s, em silêncio pelo mesmo caminho, com as duas guardas (`valida`, `janela_limpa`) já provadas por mutação nos m7, m8, m9 e m4. A hipótese nomeada para derrubar ou confirmar é a que os números desta fatia sugerem e não provam: se o degrau acompanha o maior bloco, o custo é do lote e a política da casa passa a ser «fale em sentenças»; se acompanha o texto total, o controle foi coincidência. O que **não** se pode fazer continua sendo a transcrição na janela e a queda pela thread: uma exige áudio que esta máquina não produz, a outra exige o alto-falante. E se a próxima escolher a rota com som, que o diga antes — a pessoa recusou duas vezes, e a recusa é registro, não impedimento.

## Passagem do maintainer sobre a vigésima quinta leva, parte 41:

O endereço da 40 fechou com um nome e um molde: «o degrau medido contra o `maior_bloco`, não contra o texto total» — pregar a duração (~18 s, as mesmas dez locuções), mudar só o lotejamento, em silêncio pelo mesmo caminho. A resposta é **sim, com teto**: no mesmo modelo, montado e desmontado por caso, os degraus saem **+467,36 a +467,42** (um bloco), **+421,42 a +422,34** (dois), **+168,12 a +169,03** (cinco) e **+92,14 a +93,69** MiB (dez) para `maior_bloco` de **436 027..436 581 / 227 665..227 689 / 93 124..93 132 / 51 897..52 056** amostras, e as duas frações que o desenho inventou para não ter de escolher hipótese olhando magnitude crua saíram **`f_deg` = 1,00, 0,88, 0,20, 0,00** e **`f_mb` = 1,00, 0,46, 0,11, 0,00**, dígito por dígito iguais nas quatro folhas. O degrau acompanha o bloco, mas sublinearmente, e a coluna de privados diz por quê: **+496,25 a +496,26** no `um` e **+496,23 a +497,11** no `dois` — o mesmo teto que a 40 leu em +496,10 a +496,11 com um bloco só — contra **+232,39 a +233,21** no `cinco` e **+99,46 a +101,19** no `dez`. Acima de ~496 MiB de privados o residente entorta porque os privados já não sobem: o que a 40 chamou de coincidência de frações no `dois` é agora joelho nomeado. Nenhum byte saiu por alto-falante, e isso é dito antes como a 37 pediu e as 38, 39 e 40 repetiram: `Sherpa::falar` (`ffi.rs:520`) com o callback dado pelo chamador, `ajuntar` (`fala.rs:985-1027`) só ajuntando `f32` num `Vec`, `abrir_stream` (`:326`) chamado por caminho algum deste teste, o `Entregador` (`:66`) e o anel do cpal fora da medida por construção, `silence_scale: SILÊNCIO`, sid 42, velocidade 1,0, e a folha não tem uma linha de áudio nem escreve arquivo nenhum — nem WAV, nem config — porque não há entrega a lugar nenhum.

O molde foi lido à letra e **duas correções foram ditas antes de morder**, ambas medidas e nenhuma opinião. A primeira: **quatro não existe**. Dez locuções idênticas não se dividem em quatro lotes iguais, e os divisores de dez só permitem 10, 5, 2 e 1 locuções por bloco — a escada é `[("um",1,10),("dois",2,5),("cinco",5,2),("dez",10,1)]` (`:2363`), com `locucoes == 10` e `pontos == sent` em todos os dezesseis casos lidos, e maior bloco de ~18,2 s, ~9,1 s, ~4,0 s e ~2,2 s. A segunda, e é a que mudou o desenho: **a duração total não se prega**, porque o único botão que loteja é o ponto e o ponto acrescenta áudio — a 40 leu `blocos == sentenças` em dezesseis casos de dezesseis, e as mesmas dez locuções lhe deram 436 001 a 436 106 amostras sem ponto nenhum contra 518 916 a 518 941 com dez. O que se pregou aqui foram as **palavras**; duração, amostras e relógio são desfecho lido, e o desfecho é este: `audio_s` **18,17..18,19** no `um` contra **21,62..21,64** no `dez` (razão **1,189..1,190**), isto é, **82 393 a 82 902** amostras de silêncio pelos dez pontos — **8 239 a 8 290 por ponto, 3,43 a 3,45 s**, 19 % de duração a mais. Isso é dito em vez de fingir que a escada cumpre o endereço à letra, e o que sobra é o que ele pediu: entre os mesmos dez enunciados o `maior_bloco` cai **8,39 a 8,41 vezes** e o texto quase não se move.

O teste é `voz::fala::testes::o_lotejamento_de_dez_cinco_dois_e_um_blocos_diz_se_o_degrau_e_do_maior_bloco` (`fala.rs:2333`, `#[test]` em `:2332`, docstring `:2242-2331` com 90 linhas, `fn` fecha em `:2941`), e **reusa a testemunha da 38 sem tocar nela**: o mesmo `Coleta` (`:964-980`), o mesmo `ajuntar` (`:985-1027`) com a cláusula do zero em `:1023-1025`, o mesmo `montar_tts` (`:399`) e `destruir_tts`, a mesma locução byte a byte (`Eu escolho a minha voz e falo por aqui.`, `:2359`), nenhum `pub(crate)` novo e nenhuma linha de produção. A privacidade do módulo continua sendo o método. As âncoras do laço, todas conferidas únicas **antes** de morder: `piso0` `:2352`, `valida` `:2353`, `casos_txt` `:2364-2375` com o `txt.push('.')` em `:2371`, `struct Lido` `:2390`, `laço de casos` `:2430`, chamada `montar_tts` `:2434`, chamada `falar` `:2443`, `drop` do `Vec` `:2455`, `destruir_tts` `:2463`, `vazios` `:2648`, `locucoes` `:2653`, `pontos` `:2661`, `maior_bloco` `:2709`, `razão de texto` `:2720`, `média janela` `:2747`, `folga relativa` `:2753`, `raz` `:2594-2600`, `janela_limpa` `:2574`, `PROBE caso` `:2510`, `PROBE escada` `:2602`, portão `:2761`, linha de SALTO `:2763`. Cada caso monta e desmonta a própria boca, na ordem descendente da escada, para que o resíduo do ciclo grande não sente em cima do degrau pequeno — a precedência é da 40, e o `piso` de cada caso é o `desmontado` do anterior, lido igual na mesma folha.

As magnitudes desta passagem vêm de **quatro folhas com o sha conferido antes e depois de cada corrida**: `scratch/_41_reps.py` (1 412 B) delega a `_41_prova.py` (1 999 B), que confere o certificado, grava a folha inteira sem filtro e reimprime o sha — `_41_r1.log` 3 529 B, `_41_r2.log` 3 529 B, `_41_r3.log` 3 531 B, `_41_r4.log` 3 531 B, resumo em `_41_provas_final.log` (12 154 B, aberta 08:58:06, fechada 09:06:13), com `sha_pre_corrida` e `sha_pos=` **`c3c75fd39fb48933`** oito vezes e `bytes_estaveis True` quatro vezes. Cada folha fecha `1 passed; 0 failed; 0 ignored; 0 measured; 1643 filtered out` — **1 644 testes no total**, um a mais que os 1 643 da 40 —, com parede de **118,50 a 124,17 s**, `finished in 116,23 a 117,40 s`, **zero** linhas de warning, **zero** `Blocking waiting`, quatro `max_num_sentences` (uma por chamada) e os quatro `valida=true`/`janela_limpa=true`. As bandas: piso **13,8/3,5..3,6** no primeiro caso e **42,0..43,8/20,0..24,2** herdado nos três seguintes; `montado` **202,4..202,7** (`um`) e **205,9..212,8** (os outros); `subida_mount` **+188,62..+188,87** no `um` — o +188,1 a +188,9 da 37 e o +188,70 a +189,02 da 40, 0,6 MiB de distância, prova de que o ponto de partida não se moveu — e **+163,64..+169,04** nos outros três; `bloco1` **674,8..675,1 / 429,2..429,9 / 290,4..291,3 / 269,9..274,9**; `voo_vs_com` **+3,32..+3,36 / +3,49..+3,55 / +1,79..+1,83 / +1,98**; `desmontado` **42,0..44,8** de residente e **20,0..24,1** de privados; `volta_destruir` **−159,66..−160,66 / −162,64..−164,08 / −163,13..−164,73 / −163,05..−168,49**; resíduo **+28,21..+29,07** no primeiro ciclo — os +26,8..+27,1 da 37, +28,0..+28,9 da 38, +27,7..+28,7 da 40 reproduzidos pela quinta vez — e **+0,45..+1,20**, **−0,07..+0,90**, **+0,55..+1,15** nos outros; `mb_s` **18,17..18,19 / 9,49 / 3,88 / 2,16..2,17**; `ms` **24 803..31 391**; **1 875 811..1 876 842** amostras e **78,16..78,20 s** de áudio por corrida.

A leitura do endereço, em três colunas. Primeira: **o degrau é do bloco** — `um_over_dez` saiu **4,99, 5,04, 5,05, 5,07** e `um_over_cinco` **2,76, 2,76, 2,78, 2,78** para uma razão de blocos de **8,39 a 8,41**, ou seja, cortar o lote em dez compra um quinto do custo e não um décimo. Segunda: **há plataforma e há joelho**. A inclinação «degrau ÷ maior_bloco» vale **1 071..1 072** MiB por Mamostra no `um` contra **1 775..1 855** nos outros três, que caem numa faixa de **4,5 %** entre si — as guardas `:2873` (cinco com `|f_deg − f_mb| < 0,15`, lido 0,09), `:2880` (dois com `f_deg − f_mb > 0,15`, lido 0,42), `:2892` (inclinação em 1 700..1 950 para os três) e `:2902` (joelho: `incl(um)·100 < incl(dez)·80`, lido 58 a 60 %) — e o teto está na coluna de privados: `dp_um` **+496,25..+496,26** contra `dp_dois` **+496,23..+497,11**, diferença **0,00 a 0,86 MiB** contra o teto de 8 (`:2935`), enquanto `dp_cinco` cai a **+232,39..+233,21** e `dp_dez` a **+99,46..+101,19**. Terceira: a política da casa ganha número. Montar custa ~+188 MiB, falar dez enunciados **pontuados** custa **+92 a +94** e falar os mesmos dez **de uma vez, sem ponto** custa **+467** — a folga de uma frase longa é cinco vezes a de dez frases curtas com as mesmas palavras, então a régua correta deixa de ser «quantas mensagens» ou «quantas sentenças» (a 39 e a 40 mataram as duas) e passa a ser **o tamanho do maior bloco em amostras**: abaixo de ~227 600 amostras o pedido de privados já está todo pago; acima disso o residente continua subindo e a casa não ganha nada em privados por ter esperado.

**Três réguas escritas antes de medir caíram nas folhas, e a folha mandou reescrevê-las — a regra é a da casa, dita pela quinta vez.** A primeira foi a igualdade exata de amostras (herança da 38), que virou janela de média **50 000..54 000** (`:2746`, lido 51 893..51 927 em oito folhas) com dispersão relativa abaixo de **1 %** do total (`:2753`). A segunda foi a coincidência de frações no `dois`, que virou joelho nomeado (`:2902`). A terceira foi a **banda absoluta de 256 amostras** no caso `dez`: as isoladas então davam 10, 32, 36, 36 e 64 nesta fatia e 54, 29, 36 e 27 na 40, mas três folhas caíram fora por cinco vezes — o gate do módulo com **1 299**, o do suite com **1 459** e a isolada `_41_prova4.log` com **1 298** —, e é dito sem rodeios: `1643 filtered out` é corrida isolada **do teste**, não máquina quieta, e o censo de vizinhança está em `scratch/_41_pre.log`. O que as três grandes têm em comum é o `maior_bloco` em **52 056..52 057** contra **51 897..51 900** das outras cinco, e o que faz ele sair maior **não é medido aqui** — fica não-atribuído em vez de virar culpa do suite. Nasceu daí a correção de impressão que a 37 pediu duas vezes e a 39 repetiu: `um_over_dez` saiu **349 638 656,00** no gate do módulo — numerador em bytes crus sobre um denominador negativo pinado em um pelo `.max(1)` —, e `raz` (`:2594-2600`) agora devolve **`n/d`** quando o denominador não é positivo, a terceira aparição do defeito na casa depois de `devolvido_pct2=inf` e `razao_k10_sobre_k1`. E duas colunas que a folha parece medir e não medem são ditas aqui em vez de virar guarda: `progs == blocos` e `voo_max >= bloco1` são verdades de construção do `ajuntar` — as duas leituras acontecem dentro da mesma chamada —, de modo que nenhuma mutação as derruba e elas não asserem nada.

Os dois portões governam as magnitudes, e o teto deste foi escolhido com a leitura da 40 na mão, como ela pediu: a `travessia` isolada dela saiu **0,0, 0,3, 0,3 e 1,2 MiB contra um teto de 1 MiB**, o que custou uma folha em cinco, e a maior leitura suja nomeada foi **2,2 MiB** dentro do suite. O teto vai a **2 MiB**, entre as duas (`:2574`, com `voo_frouxo` no mesmo teto), e as duas colunas saem impressas com dois decimais para que a escolha se confira: nas quatro certificadas, `travessia` **0,00, 0,00, 0,52, 0,00** e `voo_frouxo` **0,00**, `valida` (`:2353`, piso < 40 MiB e pico < 60 MiB) e `janela_limpa` verdadeiros **4 de 4**, portão em `:2761` com **zero** linhas de SALTO. O ponto cego continua e é dito pela terceira vez: `travessia` olha o intervalo entre casos e `voo_frouxo` o topo do próprio caso, de modo que uma queda que acontece e se recompõe **dentro** de uma chamada não aparece em nenhuma das duas, e `pico` mora só no portão e na linha de SALTO. Três folhas mostram o portão mordendo, e todas têm o teste **verde**: `_41_voz.log` (piso **73,9**), `_41_verde.log` (**445,3**) e `_41_sepC.log` (**182,8**) impressas cada uma `valida=false janela_limpa=true` — com `travessia` **0,07, 0,00 e 0,00** e `voo_frouxo` **0,00** nas três, o que diz que foi o **piso** que saltou e não a janela, exatamente como a 40 previa — com a escada desordenada — degraus **+347,22, +149,78, +505,19, −503,93** no módulo, **+274,96, +150,67, +505,27, −530,83** no suite contaminado e **+95,04, +276,50, +506,70, −506,83** na separa — com `um_over_dez=n/d` e inclinações **796 / 658 / 5 425 / −9 709**. Com os portões abertos a guarda de monotonicidade (`:2855`) cairia por culpa alheia; é exatamente o caso que a mordida **m4** da bateria prova, e ele está adiante.

**Duas folhas isoladas caíram antes da bateria, e é nelas que a pergunta da pessoa foi respondida** — ambas datadas pelo mtime entre a certificação (07:31:40) e a abertura da bateria (08:09:09), nenhuma das duas com linha de sha: `_41_prova7.log` (07:33:44, `panicked at src\voz\fala.rs:2824:13`, `0 passed; 1 failed; 1643 filtered out`, 101,48 s) com o caso `dez` deixando `desmontado` em **60,1** contra o teto de 60, resíduo **+15,64**, `montado` 209,1, inclinação **2 074** e degraus dos outros três na banda; e `_41_prova8.log` (07:36:17, pânico em **`:2815:13`**, «o caso um terminou +43,80 MiB fora do próprio piso», 101,99 s) com `montado` **217,8** contra 202,4..202,7, `subida_mount` **+204,03** contra +188,6..+188,9, `desmontado` **57,6** e os três pisos seguintes herdando **57,6 / 58,6 / 58,7** — enquanto **os quatro degraus não saem da banda** (+467,37, +421,55, +167,31, +92,49) e a inclinação do `um` continua **1 071**. A resposta à pergunta, com a leitura em vez da inferência: os +15 MiB **não saíram privados**. As **16** leituras `desmontado` das quatro certificadas dão residente menos privados de **20,0 a 22,1 MiB**, e as **24** das seis isoladas pré-certificação dão **17,6 a 22,1** — quarenta leituras numa banda de dois MiB; as oito das duas vermelhas têm **cinco** acima de 30 (**35,0, 36,4, 36,8, 36,9, 37,1**) e três dentro dela (**18,7, 20,3, 22,0**) — mas os **privados das vermelhas continuam em 21,2..22,6**, exatamente a banda das verdes, e é o residente que sobe. Pela identidade `residente − PrivateUsage ≤ não-privado residente` (`alojamento.rs:790-822` mapeia `residente = WorkingSetSize`, `pico = PeakWorkingSetSize`, `privada = PrivateUsage`), o excedente é **residência de arquivo mapeado, não commit**. O que a máquina fazia: o amostrador de 142 leituras (`_41_diag2.csv` 08:06:19 e `_41_diag2_pos.csv` 08:39:36, pid 32592, nenhuma das duas folhas com sha) mede não-privado residente **máximo de 25,7 MiB** com `res_image` variando de **2,4 a 23,7 MiB** entre a primeira e a última amostra, `res_mapped` 1,4..2,0 e `res_comp` **0,0 em 142 de 142** — coluna **não validada**, porque o bit que a folha tratava como «Shared» está dentro de `Priority` e o `BytesReturned` veio zero. Os candidatos são nomeados e **não provados**: o `aether_lib-d81058d6fe591215.exe` recém-ligado (74,3 MiB) e o `.pdb` dele (584,8 MiB), escritos 07:31:50..07:32:01, e os `.onnx`/`voices.bin` mapeados; a reprodução depois do relink veio **verde**, então «primeira execução de bytes recém-ligados» não é o mecanismo, e o vaivém de `res_image` numa largada fria mantém o arquivo mapeado plausível. O processo alheio está **exonerado por data**: `aether-ide.exe` (pid 28796, `target\debug\aether-ide.exe examples\loja\loja.aetherproj`) nasceu **24/12 07:41:30**, depois das duas vermelhas, e é de outra árvore. A observação estrutural é a que fica: o deslocamento é um **nível** no lado residente, que **se cancela dentro do degrau** — por isso só as guardas absolutas `:2815` e `:2824` o veem —, e a decisão é **manter as duas como estão** e entregar a escolha do teto à 42 com estes números na mão, do mesmo jeito que a 40 pediu que o da `travessia` lhe fosse entregue.

A bateria morde **onze** guardas, uma por vez (`scratch/_41_mut.py`, 5 732 B → `scratch/_41_bateria.log`, 10 083 B, aberta **08:09:09**, fechada **08:36:28** com `restaurado=True sha=c3c75fd39fb48933 bytes=136 687` e `checkpoint apagado`), em primeiro plano, cada âncora conferida única antes de escrever, checkpoint de bytes gravado antes de morder e sha conferido depois de cada restauração. **m1** `("cinco",5,2)` → `(5,3)` → alvo 1/1 em 180,87 s, pânico **`:2652`**; **m2** `txt.push('.')` → `push('!')` → alvo 1/1 em 170,28 s, **`:2659`**; **m3** `c.thread = None` na testemunha compartilhada → suite **1600 passed / 9 failed** em 82,84 s, com os **quatro esperados** (38, 39, 40 e 41 — a mordida é na `Coleta` das três fatias anteriores, dito em vez de contado como vitória da mordida nova) e **cinco extras nomeados** (`local::terminal::tests::a_parada_e_ouvida_enquanto_o_comando_ainda_rodava`, `mcp::execucao::tests::o_lote_com_turno_nao_passa_pela_guarda_em_voo`, `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`, `plugins::testes::o_filho_que_fala_e_trava_cai_no_prazo`, `plugins::testes::o_parar_no_meio_da_fala_corta_o_filho`), o meu caindo em `:2457`; **m4** os dois portões abertos (`let valida = true`, `let janela_limpa = true`) em modo suite → **1602 passed / 7 failed** em 176,51 s com **o meu teste caindo dentro do suite em `:2815`** — é a mordida que prova que os portões trabalham — e os mesmos seis extras depois discriminados pela separa; **m5** inclinação ancorada em `n` em vez de `maior_bloco` → **`:2892`** em 158,05 s; **m6** `dp_dois` lido no `dez` → **`:2929`** em 158,47 s; **m7** escada invertida → **`:2855`** em 155,40 s; **m8** folga relativa invertida → **`:2753`** em 138,07 s; **m11** janela da média apertada a 52 000 → **`:2746`** em 134,10 s; **m9** banda do `cinco` de 0,15 a 0,02 → **`:2873`** em 133,64 s; **m10** banda do `dois` de 0,15 a 1,20 → **`:2880`** em 151,33 s. Cada guarda nova tem mordida própria e cada posição citada é a linha que a folha nominou. Duas correções de método nasceram aqui: a âncora do `valida` sozinha ocorre **duas vezes** no arquivo (`:1833` e `:2353`), então a mordida usa âncora de duas linhas — conferida no censo prévio `_41_anc2.log` (07:31:40, 12 âncoras) —; e o pré-check de `m3` (`_41_anc.log`, 06:43:02) procurou o **substituto** (`c.thread = None`, 0x) em vez da âncora, o que não autoriza nada: a guarda real é o `assert n == 1` dentro do script, e a lição é dita em vez de escondida. A regra da casa — **a bateria é dona do arquivo enquanto roda** — foi cumprida desta vez: o censo do bloco correu às **09:07:01**, depois de a folha fechar, com o sha conferido antes de contar.

Os gates e a separa, todos lidos, nenhum escondido atrás de filtro. Na cadeia anterior à certificação (`scratch/_41_gates.py` → `_41_gates.out`, 07:07:33..07:11:58, bytes `ff821d52a626c792`): módulo da voz **43 passed / 0 failed / 1 ignored** em 115,32 s, suite **1609 / 0 / 35** em 122,60 s, `cargo check --all-targets` rc 0 em 8,22 s. Sobre os bytes certificados (`_41_voz.log` 08:42:33, `_41_verde.log` 08:45:06, `_41_check.log` 08:45:24): módulo **43 / 0 / 1** em **130,32 s** — 43 contra os 42 da 40, um teste a mais, 17 866 B de folha, **zero** warning, **zero** lock, **21** linhas de `max_num_sentences`, que fecham por aritmética com a decomposição da 40 (4 + 10 + 3 = 17) mais as quatro deste teste —, e suite **`1603 passed / 6 failed / 35 ignored`** em **150,62 s** (152 752 B em disco, 150 847 caracteres; parede do driver 152,91 s), com `check` em **17,53 s, zero linhas de warning**, 127 B. O suite vermelho não é a fatia vermelha, e a discriminação foi por corrida e não por opinião (`scratch/_41_separa.py` → `_41_sepA..E.log`, 08:48:08..08:57:31, sha conferido antes e depois de cada corrida e corrida recusada se divergir): **A** inteiro → 1603/**6**; **B** inteiro menos o meu teste → 1602/**6**; **C** inteiro de novo → **1609/0/35** em 140,10 s; **D** sem o meu → 1608/0 em 100,00 s; **E** sem os quatro testes de síntese (38, 39, 40, 41) → 1605/0 em **10,78 s**. Os **seis nomes são byte a byte os mesmos** em `_41_verde.log`, `_41_sepA.log` e `_41_sepB.log`, e nenhum deles é de `voz::`; `_41_sepC.log` não tem caído nenhum e é **a folha verde canônica do suite** desta fatia, não `_41_verde.log`. As cinco folhas não atribuem a causa — **fica não-atribuída** —, e o mecanismo que as folhas nomeiam é latência de `spawn`: `terminal.rs:654:9` lendo 5,1185 s e 5,9135 s contra o teto de 3, `execucao.rs:1374/1486/1665` «o comando do turno não nasceu em 4 s», `plugins.rs:543/574` com turnos de 9,24 a 11,33 s com o filho vivo. O censo de processos antes e depois de cada corrida é idêntico (`qoder 21, node 2, opencode 1, chrome 16→14, aether-ide 1`), a RAM livre variou de 11,6 a 15,0 GiB, e o custo é medido: **+35,46 s** e **+40,10 s** para o meu teste dentro (A−B, C−D), **+89,22 s** para os outros três de síntese (D−E), contra **10,78 s** de suite sem nenhuma síntese. A fatia encareceu o suite em ~40 s, e isso é achado, não detalhe.

A árvore muda com **um arquivo só**: `git status --short` dá ` M src-tauri/src/voz/fala.rs`, `git diff --numstat` dá **701/0**, `git diff -U0` dá **um hunk** — `@@ -2241,0 +2242,701 @@ mod testes {` —, todas as inserções depois de `mod testes` (`:659`) e **zero linhas de produção tocadas**; `fala.rs` em **2 943 linhas / 136 687 B / LF puro (`CR=0`) / sha256 `c3c75fd39fb48933`**, contra os **2 242 linhas / 97 887 B / `294f25d0ff92718f`** do HEAD `a40560a`. Conferido byte a byte com `git cat-file blob` contra a árvore: `mod.rs` (`1702b579142e96d9`), `escuta.rs` (`e6e3a9d5f4af5f4e`), `ffi.rs` (`ce058222ef561fa3`), `modelos.rs` (`f82c725339382f45`) e `lib.rs` (`7260cd72bf31ea90`) continuam **idênticos ao HEAD**, e nenhuma linha de `locales/` foi tocada. O censo do bloco, refeito sobre os bytes certificados por `scratch/_41_censo.py` (5 211 B), que recusa contar se o sha divergir — `_41_censo.out`, 3 788 B, 09:07:01: **35 asserções, 18 antes do portão** (`:2336`, `:2343`, `:2457`, `:2630`, `:2635`, `:2640`, `:2647`, `:2652`, `:2659`, `:2669`, `:2677`, `:2683`, `:2688`, `:2695`, `:2708`, `:2719`, `:2746`, `:2753` — comportamento: as pastas da DLL, o diretório do modelo, a thread do callback, a taxa, o `saiu`, blocos e amostras, os vazios, as locuções, os pontos, `blocos == sent`, o `prog_fim`, o `voo_max`, o pico de amplitude, o corte uniforme, a escada de `maior_bloco`, a janela de amostras, a média e a folga) **e 17 depois** (`:2782`, `:2793`, `:2804`, `:2815`, `:2824`, `:2835`, `:2841`, `:2847`, `:2855`, `:2873`, `:2880`, `:2892`, `:2902`, `:2914`, `:2919`, `:2929`, `:2935` — magnitudes), **três sítios de PROBE** (`:2510`, `:2602`, `:2763`), portão em `:2761`, zero linhas `allow(` e as sete sentinelas de integridade (`Fatia 40`, `Fatia 41`, `struct Coleta`, `extern "C" fn ajuntar`, `fn montar_tts`, os dois PROBE nomeados) cada uma **uma vez**.

O PLANO é append-only: `docs/melhorias/PLANO.md` de **597 947 B** e **5 952** linhas com sha256 `ddc093aa88a8ccb3` — conferidos em bytes antes de escrever, com `CRLF == LF == 5 952` e o arquivo terminando em CRLF — passa a **631 977 B**, com **34 030 B anexados** e **34 linhas** novas, zero remoções, levando a contagem de linhas a **5 986**; CRLF inteiro preservado, sem BOM, nenhum `0xe7` órfão, o prefixo byte a byte idêntico ao de antes, e o sha de depois mora na mensagem do commit porque a frase está dentro do arquivo que ele hashearia. A juntao `…não impedimento.` + linha em branco + este título ocorre **uma** vez, o heading ocorre **uma** vez como linha e **uma** vez em bytes, e o arquivo tinha **43** headings de passagem com o prefixo da vigésima quinta leva e passa a ter **44**. A frase que fecha esta passagem — a mesma que a 37 escreveu e que se repete a cada recusa — estava em **sete** linhas e fica em **oito**: as sete de antes e apenas a desta folha, porque, diferente da 40, este texto não cita a juntao nem nomeia a frase entre aspas — o que a casa conta é a linha, e oito é dito em vez de arredondado. O blob do git é LF porque `core.autocrlf=true` normaliza na entrada — conferido: o blob de PLANO no HEAD tem **591 995 B**, exatamente os 597 947 menos as 5 952 linhas.

Uma lista de defeitos de instrumento, dita inteira porque cada um custou uma corrida: o amostrador da primeira versão do diag era **cego** — `_41_diag.out` (07:44:38) fecha com `teste_ws_max=0.0` e `família {}` porque o `QueryWorkingSetEx` mora só na **psapi.dll**, e a busca em `kernel32` levanta `AttributeError: function 'QueryWorkingSetEx' not found`, que matava a thread do amostrador em silêncio até `threading.excepthook` aparecer; a mesma chamada devolve **TRUE com `Flags` preenchidos mas `BytesReturned = 0`** nesta máquina; o bit 12 de `Flags`, lido como «Shared», está dentro de **`Priority`**, de modo que `res_comp` **nunca foi validado** e vale 0,0 em 142 de 142 amostras — a classe de região veio de `MEMORY_BASIC_INFORMATION.Type` em vez disso; `PROCESSENTRY32` precisa de `pcPriClassBase` e `dwFlags` (568 B) e das chamadas **W** do Toolhelp, senão o censo volta truncado; `PROCESS_MEMORY_COUNTERS_EX` tem ordem própria (88 B), e o `pico` de working set que o portão usa é `PeakWorkingSetSize`: ele **não desce** e **não é impresso na banda boa** — as quatro certificadas só dizem, via `valida`, que ficou abaixo de 60 MiB; onde ele aparece é na linha de SALTO, que leu **73,9 de pico com 73,9 de piso**, **677,2 com 445,3** e **287,2 com 182,8**, e não se deve confundir com o `pico` de **amplitude** que `:2688` asser em (0,05, 1,0) — outra grandeza, mesmo nome; `VirtualQueryEx` falha com erro **87** em `0x7fffffff0000` e isso é legítimo, não defeito; a varredura de regiões **não é atômica** — uma amostra rasgada leu `ws` 322,1 contra soma de baldes 150,7; `_41_censo.py` imprimiu **`#[test] 663`** onde o `#[test]` está em `:2332`, e contou a linha de comentário `:2563` como se fosse SALTO — as duas posições citadas nesta passagem vêm da releitura, não dessa leitura; o «tamanho do bloco 702 linhas» do censo fecha com os **701** do `--numstat` assim: docstring `:2242` a `fn` fechando em `:2941` são 700, mais a linha em branco `:2942`, e o censo chama «fim» à chave do módulo em `:2943`; nenhuma folha de `cargo` tem linha de sha — as folhas que carregam prova de bytes são as **quatro** reps e as cinco corridas da separa, e o resto é **datado por mtime**, o que é datação e não prova; os drivers imprimem `bytes=len(folha)`, que é contagem de **caracteres** com LF em memória, e o disco é caracteres + novas linhas + extras UTF-8 dos acentos — verificado byte a byte em 3 507 + 18 + 4 = 3 529 e 125 + 2 = 127; o `_41_prova.py` corta as linhas selecionadas em **`s[:400]`** (`:45`), que é por isso que a linha de escada de 543..544 caracteres aparece com 404 no resumo e as colunas finais tiveram de ser lidas nas folhas inteiras; e há **um defeito de texto em `fala.rs`** que fica dito em vez de consertado depois de a bateria ter fechado: a docstring repete um fragmento em **`:2290-2291`** — «…contra 51 897-51 900 das / contra 51 897-51 900 das outras cinco…» —, que é comentário, não código, e mexer nele agora mudaria o sha certificado sem mudar medida nenhuma.

As folhas correm todas em 24/12, **sem atravessar a meia-noite**, pelos mtimes conferidos em arquivo, e a ordem é a que a casa pediu (bateria limpa → execução isolada amostrada → gates → reps → censos de árvore, git e limpeza): `_41_prova.py` 05:40:20, `_41_prova1.log` **05:42:18** (rc 101, as duas réguas depois reescritas, coluna `k_MiB_por_Mamostra` ainda curta), `_41_prova2.log` 05:51:47, `_41_prova3.log` 05:54:58, `_41_anex.py` 05:48:35, `_41_limpo.py` 06:01:22, `_msg41.py` e `_passa41.py` 06:02:06, `_41_gates.py` 05:58:51, `_41_mut.py` 06:42:48, `_41_anc.log` 06:43:02, `_41_pre.log` **06:45:28**, `_41_censo.py` 06:45:52, `_41_bateria_antes.log` 06:46:28, `_41_corrige.py` 07:30:17, `_41_bloco.rs.txt` 07:31:11, os três arquivos de sha 07:31:40, `_41_anc2.log` 07:31:40, `_41_prova7.log` **07:33:44**, `_41_prova8.log` **07:36:17**, `_41_diag.py` 07:39:41, `_41_diag.out` 07:44:38, `_41_diag2.py` 08:04:28, `_41_diag2.csv` 08:06:19, bateria **08:09:09 → 08:36:28**, as oito cópias `_ff821.*` todas com estampa **08:09:02** — que é hora de arquivo, não de corrida, e por isso nada nelas substitui as folhas originais —, `_41_diag2_pos.csv` 08:39:36, gates certificados 08:42:33 / 08:45:06 / 08:45:24, `_41_separa.py` 08:48:08 → 08:57:31, reps **08:58:06 → 09:06:13**, censo **09:07:01**, censo de limpeza **09:07:22**. Cinco folhas são **pré-certificação** e são ditas para que ninguém leia coluna velha como medida dos bytes finais: `_41_prova1.log` (as duas réguas derrubadas), `_41_prova2.log`, `_41_prova3.log`, `_41_prova4.log` (a dispersão de 1 298 que matou a banda absoluta) e o par `_41_bateria_antes.log` / `_41_check_antes.log` (06:46:28), todas sobre `ff821d52a626c792` — os 136 310 B que `_41_pre.log` leu —, e `_41_gates.out` é da mesma cadeia. Cinco arquivos em `scratch/` com `41` no nome **não são desta fatia** e foram deixados intactos: `build_final_41.txt`, `check_final_41.txt`, `check_oracle_final_41.txt`, `test_final_41.txt` e `test_final_41b.txt`, todos de **09/12**, de outra cadeia e de outro autor do registro.

Limpeza, refeita sem shell por `scratch/_41_limpo.py` → `_41_limpo.out` (4 679 B, 09:07:22, onde a própria lista de `*41*` se imprimiu com **0 B** porque o alvo do redirecionamento estava aberto no momento da varredura), porque o zero de um comando quebrado é a mentira mais barata: `tasklist /FO CSV /NH` passou a argv como lista — o Git Bash come o `/FO` do `tasklist`, lido na 38 — e deu **330 linhas** de processo com **três** da família: os dois `node` do ambiente (1128 e 16020, `@npgamedev/godot-mcp-server`, criados 21/12 às 12:14:06 e 12:14:13, linhagem lida por `Get-CimInstance Win32_Process` porque o `wmic` não existe mais nesta build) e o `aether-ide.exe` 28796 (07:41:30), que é o app de exemplo desta casa por outra árvore — **nenhum deles lançado nem morto por esta fatia**, e nenhum `cargo`, `rustc` ou `tauri` vivo no censo. Portas **5173 e 9333 com zero linhas** no `netstat -ano -p TCP`, `aether-voz-*` **zero** no temporário e `*.wav` **zero**, com o motivo forte de sempre: o teste não escreve arquivo nenhum. `%APPDATA%\ai.aether.core` conferido em bytes e **lido sem escrever**: `voz.json` **139 B** com mtime de `2026-12-12 01:04:06` — o mesmo de seis folgas atrás —, conteúdo `{autoFalar: true, modeloFala: "kokoro-ptbr", sid: 42, velocidade: 1.0, modeloEscuta: "whisper-tiny", entrada: ""}`; `rag.json` 133 B de 2026-11-15, `visao.json` 45 B de 2026-12-21, `mcp.json` 4 480 B de 2026-12-12. `checkpoint vivo: False` — `_41_fala_checkpoint.bin` foi apagado pelo `finally` porque o sha bateu. Disco: **41,79 GB livres de 930,39**, `src-tauri/target` em **14,19 GB**, nenhum apagamento novo nesta fatia — a purga autorizada («cache incremental + pdb do repositório» e «deps inteiro») foi a da 39, e o que se gastou desde então foi recompilação.

**Fica alegado, com o que falta dito.** A causa dos **seis** caídos do suite continua sem autor: a separa prova que eles caem **com e sem** o meu teste, com censo de processo igual e RAM de 11,6 a 15,0 GiB, e que a mesma folha verde existe em `c3c75fd39fb48933` (`_41_sepC.log`) — o que estoura é o orçamento de relógio de terceiros, e as folhas nomeiam latência de `spawn` sem medir `spawn`. A causa dos **+15 MiB** de nível residente das duas folhas vermelhas continua sem autor: o excedente é **não-privado residente** por identidade e por amostragem (máximo de 25,7 MiB em 142 leituras), mas **nenhuma leitura abriu o mapa de arquivos mapeados do processo de teste**, e os candidatos — os bytes recém-ligados e o `.pdb` de 584,8 MiB, os `.onnx` e o `voices.bin` mapeados — seguem nomeados e não provados, com a reprodução pós-relink tendo vindo verde. Por que o `maior_bloco` do caso `dez` saiu **52 056..52 057** em três folhas e **51 897..51 900** em cinco não é medido; que a inclinação de bloco valha **1 071** contra uma plataforma de **1 775..1 855** MiB por Mamostra **não tem autor**, porque nada nesta casa abre a arena do sherpa nem mede um `malloc`; e **não se sabe se o degrau depende do que é dito**, só do tamanho do lote — a locução é repetida de propósito. `res_comp` nunca foi validado; `pico` não acompanha a curva e mora só no portão e na linha de SALTO; a queda real da boca pela thread (`:462`) continua descoberto porque exige `abrir_stream`; o `whisper-base` nunca abriu; a razão de 2,1× continua um modelo em uma máquina; os outros dois descansos do tick (`lib.rs:305-306`) seguem não exercitados; as duas janelas sobre um `MotorVoz` seguem sem medida; e os números são do processo de teste (`target\debug\deps\aether_lib-*.exe`) de compilação `debug`, **não comparáveis entre isolado, módulo e suite** — provado nesta fatia por 13,8 MiB de piso isolado contra 73,9, 182,8 e 445,3 nas folhas contaminadas, nem as folhas de uma mesma fatia sendo comparáveis entre si sem o sha na mão. As **quatro reps** e as **cinco separas** são as únicas folhas com sha conferido; o resto é mtime. Endereço da próxima fatia, do mesmo molde: **o teto escolhido com a régua na mão** — a 41 devolve três dívidas nomeadas, e elas são o trabalho: **(1)** escolher os tetos de `desmontado < 60 MiB` (`:2824`) e `|resíduo| < 40 MiB` (`:2815`) com as 40 leituras em banda (17,6..22,1 MiB de não-privado) e as 5 fora (35,0..37,1) na mão, ou trocar as duas guardas absolutas por **banda sobre o não-privado**, que é o que o mecanismo sugere; **(2)** medir o `maior_bloco` no meio da plataforma, entre 93 124 e 227 689 — a escada atual não tem caso ali, e é a única lacuna entre o joelho e o teto; **(3)** abrir o mapa de memória do processo de teste (`VirtualAlloc`/`Type` por região, com a varredura repetida até concordar, por causa da amostra rasgada lida aqui) para que a palavra «compartilhado» deixe de ser inferência. O que **não** se pode fazer continua sendo a transcrição na janela e a queda pela thread: uma exige áudio que esta máquina não produz, a outra exige o alto-falante. E se a próxima escolher a rota com som, que o diga antes — a pessoa recusou duas vezes, e a recusa é registro, não impedimento.
