# BANCOS — o canal conferido chega à tela

Frente: #95 (deixada pela metade pelo agente) e #99 (o buraco que a auditoria
do maintainer achou). Executada pelo maintainer na sessão de 2026-11-20.

## O que estava faltando

A flag `tls_verificado` já existia no cadastro (`src-tauri/src/bancos/config.rs:171`,
com `#[serde(default)]`, round-trip conferido pelos testes de
`bancos/config.rs:580` e `bancos/config.rs:606`) e os motores já obedeciam, cada um à sua maneira — a
tabela é o estado de 2026-11-20; a coluna do meio aponta o código de hoje:

| motor | onde lê a flag | o que faz com ela ligada |
|---|---|---|
| sqlserver | `motor/mssql.rs:230` (`confianca_da`) | passa a conferir o certificado em vez de aceitar qualquer um |
| mongo | `motor/mongo.rs:339` (`tls_da`) | `Tls::Enabled(TlsOptions::default())`, sem exceção de certificado |
| oracle | `motor/oracle.rs:241` (`string_de_conexao`) | prefixo `tcps://` na string Easy Connect |
| postgres | `motor/postgres.rs:172` (`ficha_de`) | à época `SslMode::Require` sobre um build que só tinha `NoTls`: a ligação **falhava** em vez de deslizar para texto puro. O aperto de mão chegou depois — `TlsDoSistema` (`motor/tls.rs:90`), com as raízes do Windows |
| mysql | hoje `motor/mysql.rs:206` (`opcoes_de`) | à época **não havia leitura nenhuma**: a ligação ia adiante em claro. Hoje a marca manda `SslOpts` (`ssl_do_dono`, `mysql.rs:227`) |
| sqlite | — | arquivo local: não há canal a conferir |

O que faltava era a outra metade da promessa: nada, em `src/components/`,
`src/lib/api.ts` ou `locales/`, citava o campo. `ConexaoView`
(`src-tauri/src/commands.rs:984`) — a forma como a tela enxerga o cadastro —
não tinha o campo, então `bancos_listar` devolvia uma conexão sem dizer se o
canal era conferido, e `ConexaoRegistro` (`src/lib/types.ts:1165`) não tinha para
onde levar a marcação do dono. O interruptor existia no disco e não existia na
interface: o motor obedecía a algo que ninguém podia ligar.

E havia o mysql: com a marca ligada, ele faria o que a doc do campo diz que não
faz — «o que não sabe se recusa a fingir».

## Vermelho medido

### 1. A vista não carregava o campo

Teste novo em `src-tauri/src/commands.rs` (`a_vista_carrega_o_canal_que_o_cadastro_marcou`),
escrito antes de mexer em `ConexaoView`. Serializa a vista e indexa o JSON, sem
tocar no tipo — por isso compila contra a árvore antiga e falha de verdade:

```
assertion `left == right` failed: a vista conta à tela o canal que o cadastro guarda:
  [{"id":"id-teste","nome":"teste","tipo":"postgres","host":"10.0.0.8","porta":null,
    "usuario":"rosto","banco":"estoque","arquivo":"C:/dados/estoque.db","temSenha":false,
    "limiteLinhas":200,"sqlLivre":false,"fontes":{}}]
  left: Null
 right: Bool(true)
test result: FAILED. 0 passed; 1 failed; ... 559 filtered out
```

A chave não existia no objeto — a tela não tinha como saber, nem como mostrar.

### 2. O mysql fingia

Teste novo em `src-tauri/src/bancos/motor/mysql.rs`
(`a_marca_de_canal_conferido_nao_vira_texto_puro`), chamando o `abrir` de
verdade com a marca ligada e host `127.0.0.1` — endereço que recusa na hora,
para que uma regressão de ordem falhe rápido em vez de esperar por uma rede:

```
a recusa tem de dizer por quê: não foi possível abrir a conexão com o banco:
Input/output error: Nenhuma conexão pôde ser feita porque a máquina de destino
as recusou ativamente. (os error 10061)
test result: FAILED. 0 passed; 1 failed; ... finished in 2.05s
```

Não é a recusa do canal: é o soquete. O `mysql_async` deste build foi compilado
com `features = ["minimal"]` (`src-tauri/Cargo.toml` linha 79 à época), que não trazia TLS
nenhum, então o `abrir` ignorava a flag e descia para o aperto de mão em texto
puro. O dono marcaria «canal conferido», a ligação pegaria, e nada disso seria
verdade.

O vermelho saiu como falha de asserção, não de compilação: a árvore estava
verde (548) antes de eu acrescentar os dois testes, então a falha é minha, não
herdada.

## O que mudou

**Núcleo**
- `src-tauri/src/commands.rs:1001` — `ConexaoView` ganha `tls_verificado`, com o
  porquê escrito junto; preenchido em `commands.rs:1022` a partir do cadastro.
  `bancos_listar`, `bancos_salvar` e `bancos_remover` passam pela mesma
  `vista_conexoes`, então os três devolvem o estado de uma vez.
- `src-tauri/src/bancos/motor/mysql.rs:629` — `conferir_canal`, chamado na
  primeira linha de `abrir` (`mysql.rs:307`), antes de qualquer rede: com a
  marca ligada, recusava com `erros.bancoSemTls` dizendo o tipo. Sem a marca,
  não negava nada — o ramo do mysql descia direto no `Ok`. **Estado de hoje:** o `conferir_canal` de
  `mysql.rs:629` virou costura que devolve `Ok`, porque o canal cifrado passou a
  existir — a
  chave `erros.bancoSemTls` foi apagada dos dois idiomas com `db1e282`, já que
  nada mais a pede.

**Front** (linhas de hoje; `db1e282` e o corte do prazo de arquivo moveram tudo)
- `src/lib/types.ts:1159` e `:1177` — `tlsVerificado` em `ConexaoBanco` (o que
  volta) e em `ConexaoRegistro` (o que vai). Obrigatório nos dois: `registro()`
  do dialog é checado pelo `tsc`, então não há como esquecer o campo em silêncio.
- `src/components/BancosDialog.tsx:467-491` — o toggle, no lugar de sempre
  (`field` + `field-label` + `toggle`/`toggle on` com `aria-pressed`), e só para
  tipo com servidor: SQLite é arquivo, e oferecer canal conferido para um
  arquivo seria um controle sem consequência.
- `src/components/BancosDialog.tsx:278-283` — a marca aparece na linha da conexão
  quando está ligada, do lado do chip de SQL livre (que fica em `aviso`, porque
  é risco; o TLS é proteção, então é chip comum). O chip está no mesmo
  `conexao.tipo !== "sqlite"` do campo: arquivo não tem canal, e exibir o estado
  seria chip mentindo. O de prazo saiu do gate em 2026-12-01 porque o relógio do
  arquivo passou a existir — é a §5.
- `src/components/BancosDialog.tsx:334-346` — cair em SQLite limpa a marca
  (`:343-344`); entre os outros dois tipos ela fica como está, de propósito
  (`:339-342`): rebaixar o canal para texto puro sem o dono ter pedido não é motivo.
  Sem a primeira, escolher SQLite depois de marcar postgres deixaria salvo um estado
  que a tela não mostra mais.

**Idiomas** — `bancos.campoTls` (hoje `locales/pt-BR.json:1968` e
`locales/en-US.json:1968`) e `erros.bancoSemTls` (`:1059` nos dois à época; a chave já
saí, como conta o fim do parágrafo).
Passam nos testes de paridade (`todos_os_idiomas_tem_exatamente_as_mesmas_chaves`,
`idiomas.rs:196`; `toda_chave_pedida_pelo_codigo_existe_em_todo_idioma`,
`idiomas.rs:510`). A segunda é de sentido único — o código pede, a chave tem de
existir; o contrário não é medido —, então chave que deixa de ser pedida tem de
ser apagada à mão: foi o que `erros.bancoSemTls` recebeu em 2026-12-01, junto de
`bancos.tlsIndisponivel` e do `SEM_TLS` vazio que a renderizava.

## Verde medido

- `cargo test --lib` → **553 passed; 0 failed; 11 ignored; finished in 4.91 s**
  (eram 548 antes da frente: +1 em `commands`, +2 em `mysql`, +2 em `oracle`).
  Os novos, vistos por nome:
  ```
  test bancos::motor::mysql::tests::a_marca_de_canal_conferido_nao_vira_texto_puro ... ok
  test bancos::motor::mysql::tests::sem_a_marca_o_mysql_fala_como_sempre ... ok
  test bancos::motor::oracle::tests::a_marca_troca_so_o_protocolo_da_string ... ok
  test bancos::motor::oracle::tests::a_marca_nao_amassa_a_porta_dita ... ok
  test commands::tests::a_vista_carrega_o_canal_que_o_cadastro_marcou ... ok
  ```
- `npm run build` → `✓ built in 193 ms`, sem aviso de TypeScript e sem aviso de
  chunk; `BancosDialog` continua no próprio lazy chunk (`8.58 kB │ gzip: 2.33 kB`).

**ALEGADO, não medido:** o aperto de mão real com um servidor verdadeiro. Os
três testes de handshake dos motores (`postgres.rs:1179`, `mssql.rs:993`,
`mongo.rs:1101` — re-medidos em 2026-12-19; a folha de 2026-12-17 apontava 1137, 953
e 1101, e a de 2026-12-01, `:786`, `:776` e `:882` na árvore daquele dia) continuam `#[ignore]` — sem servidor não há negociação para
conferir, e um falso diria o contrário do que a rede faz. O que foi medido aqui
é a decisão (o que cada motor pede do driver) e o caminho até a tela, não o
byte na placa de rede.

**Cobertura que a auditoria achou faltando e fechou:** o oracle era o único
motor com a flag lida e nenhum teste — a linha da tabela acima era promessa do
código, não medição. Acrescentei `a_marca_troca_so_o_protocolo_da_string` e
`a_marca_nao_amassa_a_porta_dita` (`src-tauri/src/bancos/motor/oracle.rs`, no
fim do arquivo), que conferem a string dos dois lados (`10.0.0.8:1521/estoque`
× `tcps://10.0.0.8:1521/estoque`) e a porta dita (2484) com a marca ligada.
Verdes medidos, e o `Cargo.lock` confirma o resto da afirmação: a entrada de
`oracledb 26.0.0-beta.6` depende de `rustls` e `webpki-roots` sem feature
nenhuma a ligar.

## Consequência que ficou aberta — e foi fechada depois

O postgres estava na mesa mas não entregava: `tokio-postgres` aqui
(`Cargo.toml:97`) só tem a feature `with-serde_json-1`, o adaptador TLS do driver
era o `NoTls` e a marca ligada **impedia** a conexão em vez de cifrá-la. É
honesto (nada roda em claro achando que roda cifrado), mas não é o que o dono
quer dizer quando liga o interruptor.

Fechado por `src-tauri/src/bancos/motor/tls.rs`, na regra que o texto pedia:
`rustls` + `rustls-native-certs` em Rust puro, sem cliente TLS nativo no meio, e
um `MakeTlsConnect` próprio (`TlsDoSistema`, `tls.rs:90`) entregue no
`connect` de `postgres.rs:273`, onde a ficha recebe o canal. As raízes são as do
Windows, lidas uma vez no processo: `RAIZES` em `tls.rs:30` e
`CERTIFICADOS` em `tls.rs:48`. O provedor criptográfico é instalado antes de
qualquer conexão, `instalar_provedor` em `tls.rs:39`, porque dois provedores é
pânico, não aviso. O erro do canal não é
mais o do banco: com a marca ligada, a cadeia de causas inteira vai junto em
`erros.bancoTls` (`postgres.rs:283`), porque «error performing TLS handshake»
sozinho não diz o que consertar.

O que mede isso, e o que continua alegado: `a_flag_de_tls_escolhe_o_modo_ssl_da_ficha`
(`postgres.rs:723`) lê `Config::get_ssl_mode`, então é a postura do driver, não
uma cópia da decisão; o aperto de mão de verdade está em
`com_a_flag_ligada_texto_puro_nunca_e_aceito` (`postgres.rs:1179`), `#[ignore]`
porque pede servidor. A rede que respondeu por ele foi o Postgres público da
RNAcentral — o caso está escrito em `CONEXAO-BANCO.md:104-130`, e o teste é
`o_caminho_inteiro_contra_o_postgres_publico` (`bancos/config.rs:707`): aquele servidor
responde `N` ao pedido de TLS, e com a marca ligada a frase devolvida foi
«o canal TLS desta conexão não fechou: error performing TLS handshake: server
does not support TLS». O mysql fechou pela mesma porta com a feature certa
(`default-rustls-ring`, `Cargo.toml:109`), com uma diferença escrita em
`ssl_do_dono` (`mysql.rs:223-235`): as raízes são as embutidas do driver, não as do
Windows, porque o `PathOrBuf` de `with_root_certs` não é público.

---

# BANCOS — o caminho de leitura medido (2026-11-26)

Frente #115. Escrita começada por um agente que morreu no limite de turnos e
terminada pelo maintainer, que conferiu cada linha do diff antes de assumir o
que ele dizia. O recorte é o que a modelagem lê: `bancos_listar_fontes`,
`bancos_descrever_fonte`, `bancos_consultar`, `bancos_contar`. As escritas só
aparecem aqui porque passam pela mesma abertura de conexão.

## Os sete defeitos, cada um com a prova que o prende

Os números são os que aparecem nas asserções (`defeito N:`), porque um defeito
solto em prosa se resolve sozinho na memória de quem o consertou.

**1 — Cada chamada montava um runtime Tokio próprio.** `Runtime::new()` dentro de
`abrir` de cada motor assíncrono: a thread, o reactor e o timer eram pagos por
ferramenta, e o `block_on` de cada motor dependia do runtime que a própria
chamada criou. Hoje há um agendador para o processo inteiro
(`motor/mod.rs:272-301`, `OnceLock`, multi-thread, duas threads de trabalho, nome
`aether-bancos`), e os motores guardam `&'static Runtime`. A busca por runtime
próprio no diretório devolve uma linha só — o `Builder` de dentro de
`agendador()` — e as provas são `o_agendador_nasce_uma_vez_para_o_processo_inteiro`
(`motor/mod.rs:884`, com a régua `AGENDADORES_NASCIDOS` de `motor/mod.rs:280`) e
`nenhum_motor_monta_o_proprio_agendador` (`motor/mysql.rs:681`). Dois threads de
propósito: o que mora nelas é tarefa de soquete que espera, e uma consulta por
vez é o que a ferramenta tem em voo.

**2 — A leitura pagava duas ou três idas ao catálogo.** Cada motor hoje tem um
`esquema_de` que devolve a tabela conferida **e** as colunas dela na mesma
viagem — `sqlite.rs:260` (um `sqlite_master × pragma_table_info`), `postgres.rs:314`,
`mysql.rs:378`, `mssql.rs:338`, `oracle.rs:294` — o `esquema_de` de cada um. O que estava provado por
contador, não por opinião: `descrever_as_colunas_e_uma_viagem_s`
(`sqlite.rs:663`, `viagens == 1`), `a_leitura_faz_duas_viagens_e_devolve_as_colunas_da_fonte`
(`sqlite.rs:681`, `viagens == 2` — uma ao catálogo, uma ao dado), `a_contagem_faz_duas_viagens`
(`sqlite.rs:706`), e `a_ferramenta_de_leitura_faz_duas_viagens_no_arquivo`
(`ferramentas.rs:1364`, que chama `executar("bancos_consultar", …)` e conta
declarações no arquivo de verdade). O contador é um `Cell` de thread local — o
`COMANDOS` de `sqlite.rs:39`, que a linha 249 do `preparar` incrementa —, zerado por
`leitura_zerada` e lido por `comandos_contados`, então o número é o que o driver
executa, não o que o autor do teste contou com o dedo. Nos motores de rede a mesma
regra vira
teste de forma: `o_catalogo_de_uma_fonte_e_uma_ida_s` em `mssql.rs:741`,
`mysql.rs:747`, `oracle.rs:858`, `postgres.rs:821`.

**3 — `SELECT *`.** Onde não havia pedido de colunas, a leitura trazia o
asterisco — que pega o que a tabela ganhou depois da conferência e alarga a
pré-visualização sem que ninguém tenha pedido. `colunas_da_leitura`
(`sqlite.rs:288`) monta a lista explícita a partir do esquema conferido, e os
SQLs dos outros motores fazem o mesmo (`mysql.rs:441`, `postgres.rs:503`,
`mssql.rs:428`, `sqlite.rs:363`). A prova é literal: `sqlite.rs:696` exige que o
texto comece com `SELECT "id", "nome", "saldo" FROM "clientes"` e `sqlite.rs:700`
afirma que nenhuma das declarações da leitura contém `SELECT *`. Onde o
asterisco ainda aparece é no caminho do SQL livre do dono (`mysql.rs:582`), que
é o dono escrevendo, não a ferramenta.

**4 — Consulta pendurada segurava a conversa inteira.** O prazo fixo de 15 s
(`PRAZO_DE_LEITURA`) saiu da árvore com `35ff7af`, em 2026-11-30: ele cortava a
consulta legítima — a de um banco público, a de um relatório de verdade — antes
de o servidor responder, e devolvia ao dono um erro no lugar do resultado. No
lugar entrou um número por conexão, `Conexao::prazo_segundos` (`bancos/config.rs:152`):
vazio é sem prazo, e quem desiste é o dono, no Parar do turno; com número, o
cadastro aparta entre 1 s e um dia (`bancos/config.rs:379`), provado por
`o_prazo_da_conexao_e_opcional_e_tem_teto` (`bancos/config.rs:513`). Os relógios
compartilhados vivem em `motor/mod.rs` e são todos `Option`: `prazo_de` (`motor/mod.rs:28`)
lê o cadastro, `prazo_em_ms` (`:34`) é o texto que vai ao servidor,
`prazo_de_espera` (`:77`) é o segundo a mais do cliente, `erro_de_prazo` (`:40`)
publica `erros.tempoEsgotado` com `{{segundos}}` — prazo sem número não diz o
que ajustar. Que nada disso voltou a ser constante é o que mede
`o_prazo_e_o_do_cadastro_e_nunca_um_numero_fixo` (`motor/mod.rs:777`).

Cada motor aplica o que o próprio driver permite, e a diferença está escrita no
código, não disfarçada:

| motor | onde | o relógio |
|---|---|---|
| postgres | `postgres.rs:191` | viaja na ficha como `-c statement_timeout=<ms>` — morre no servidor; a espera do cliente bate UM SEGUNDO DEPOIS (`esperar_prazo`, `postgres.rs:210`), para o erro que chega primeiro ser o do banco, que sabe qual expiração foi |
| oracle | `oracle.rs:279` | `set_call_timeout(prazo_de(ficha))` no motorista — o relógio é do driver, chamado a chamado, porque o thin mode não tem variável de sessão que faça isso |
| mongo | `mongo.rs:351` | só o do cliente, e ele cobre a busca e o despejo do cursor na mesma viagem: o `maxTimeMS` saiu junto com o fixo e não voltou |
| mysql | `mysql.rs:248` | só o prazo do cliente: o driver não expõe prazo de leitura e `MAX_EXECUTION_TIME` é do MySQL, não da MariaDB que este motor atende |
| sqlserver | `mssql.rs:269` | só o prazo do cliente: o `tiberius` 0.12 não tem `set_query_timeout` |
| sqlite | `sqlite.rs:97` | arquivo local, e ele tem relógio próprio desde a §5 abaixo: o `progress_handler` do SQLite (`sqlite.rs:134`) interrompe a varredura no meio e o `OperationInterrupted` que daí vem vira a frase do prazo (`falha`, `sqlite.rs:155`). O que espera por lock continua teto do motor (`ESPERA_BLOQUEIO` de 5 s, `sqlite.rs:24`), não número do dono |

A forma `esperar_prazo(runtime, prazo, futuro)` existe nos quatro motores
assíncronos (`mongo.rs:351`, `mssql.rs:269`, `mysql.rs:248`, `postgres.rs:210`) e
cria o `Sleep` **dentro** do `block_on` — fora de um agendador o
`tokio::time::timeout` paniaria na primeira consulta. As provas, por nome:
`a_espera_obedece_ao_prazo_do_cadastro` (`postgres.rs:843`) tem três metades —
sem número a ida longa volta com o resultado; com 20 ms no cadastro uma ida de
200 ms **continua** voltando, porque quem corta primeiro é o servidor; e um
servidor mudo devolve a frase conferida byte a byte contra
`erros.tempoEsgotado` com o número do cadastro, não o da espera do cliente. As
outras: `uma_ida_longa_volta_com_o_resultado` (`mysql.rs:790`, `mssql.rs:769`),
`sem_prazo_a_ida_longa_volta_e_com_prazo_o_relogio_e_o_do_dono` (`mongo.rs:813`),
`a_ficha_nao_leva_prazo_para_o_servidor` (`postgres.rs:779` — sem número
escrito, nenhum `-c statement_timeout` entra na abertura) e, do outro lado do
fio, `o_prazo_da_conexao_e_o_do_cadastro` (`oracle.rs:965`), que é `#[ignore]`
**e** `#[cfg(feature = "oracle-real")]`: o thin mode abre o TCP antes de
entregar a conexão, e sem Oracle na rede o soquete morre antes de haver prazo em
que ler.

**5 — O corte era invisível.** Ler 200 linhas com um banco de 5 000 e dizer
`truncado: false` mentia sobre o que o modelo viu. O teto agora é
`limite + 1` (`teto_de_leitura`, `motor/mod.rs:70`), a linha a mais é a prova de que
sobrou banco, `colher_ate` (`motor/mod.rs:247`) drena o cursor assíncrono até o teto e
`aparar_no_teto` (`motor/mod.rs:264`) aparando devolve `(linhas, truncado)`. Quem drena
recebe o «próximo» como fecho, não o cursor, para que a medida exista sem
servidor: `o_teto_de_leitura_deixa_uma_linha_de_barriga` (`motor/mod.rs:753`, com o
`saturating_add` nos dois cantos), `a_leitura_pede_uma_linha_de_barriga`
(`mysql.rs:775`, o SQL termina em `LIMIT 21` para limite 20 e `LIMIT 1` para
limite 0), `a_leitura_para_no_teto_e_avisao_quando_sobra_linha` (`sqlite.rs:719`,
cortou-e-avisou e acabou-na-quinta-e-não-avisou), `a_leitura_para_no_teto…` no
mongo por `.limit(teto_de_leitura(limite))` (`mongo.rs:523`).

**6 — Serializar copiava a grelha duas vezes.** `json!({...})` materializava cada
`Vec<Value>` da consulta num `Value` novo para então serializar a cópia — e a
mesma grelha ainda era movida para a vista. Agora há um tipo que serializa por
referência, `ConsultaSerializada<'a>` (`ferramentas.rs:403-409`), usado por
`texto_da_consulta` (`ferramentas.rs:412`). A prova tem duas metades e as duas
importam: `a_saida_da_leitura_nao_copia_a_grelha` (`ferramentas.rs:1334`)
constrói a saída antiga como referência e exige **texto igual byte a byte**
(nada do que o modelo lê mudou de forma) e **≤ 32 alocações** para uma grelha de
200×8. As alocações saem de uma régua `GlobalAlloc` local à linha
(`ferramentas.rs:1282-1327`), ligada só durante a medida — os outros testes correm
em paralelo no mesmo processo e nada neles tem a ver com o que está sendo
medido aqui; a régua delega tudo ao sistema e não toca em memória própria.

**7 — Ler escrevia.** A ferramenta de leitura abria a mesma conexão que a de
escrita. Hoje cada ferramenta pede a operação com que abre —
`motor::abrir_para(&conexao, Operacao::…)` (`motor/mod.rs:562`), chamada com
`Operacao::Ler` em `ferramentas.rs:324`, `:441`, `:461` e com a operação devida
nas escritas (`:492`, `:516`, `:539`, `:570`). No sqlite a alça de leitura liga
`PRAGMA query_only` (`sqlite.rs:106`), e as duas provas não são a mesma:
`a_alca_de_leitura_nao_escreve_no_journal_padrao_nem_no_wal` (`sqlite.rs:620`)
confere os dois modos de journal — no `wal` a escrita recusada é outra e o
`query_only` precisa valer lá também — e
`a_leitura_da_ferramenta_nao_deixa_rastro_no_arquivo` (`ferramentas.rs:1391`)
roda a ferramenta e compara o arquivo antes e depois. A escrita pelo
`bancos_sql` continua onde o dono ligou o SQL livre: a trava é da alça, não do
banco.

## A conferência que continua valendo depois do `esquema_de`

Os três testes que conferem filtro e ordem na mesma viagem existem porque o prazo
e o teto só valem se o identificador continua vindo do esquema e o valor do
parâmetro: `a_fonte_e_a_coluna_volvem_na_caixa_do_banco` (`sqlite.rs:825`),
`o_filtro_vai_na_mesma_viagem_com_o_valor_ligado` (`sqlite.rs:880`),
`o_nulo_do_filtro_e_is_null_na_mesma_viagem` (`sqlite.rs:905`),
`o_nome_que_se_pede_ao_dicionario_e_cru` (`oracle.rs:946`) e
`o_catalogo_e_o_nome_estatico_dizem_a_mesma_coisa` (`ferramentas.rs:697`).
Nenhum deles é novo nesta frente; estão aqui porque a mudança de `esquema_de`
toca o caminho por onde passam.

## O que **não** foi medido

- **Nenhuma consulta contra servidor.** As provas de round-trip com contador
  existem só no sqlite, que é arquivo local aberto pelo teste. Para postgres,
  mysql, sqlserver, mongo e oracle o que foi medido é a **declaração** (o SQL
  montado, a string da ficha, o `LIMIT`/`TOP`, o `statement_timeout` dentro da
  ficha) e a **forma da espera** — nunca uma ida real. Um `TOP (201)` que o
  SQL Server não aceita como escrito apareceria só na rede.
- **Tempo de parede nenhum.** Não há antes/depois em milissegundos nesta frente:
  as magnitudes afirmadas são contagens (viagens, alocações) e a asserção de
  igualdade de texto. Dizer «a leitura ficou X vezes mais rápida» seria
  inventado.
- **O prazo do oracle está `#[ignore]`.** `o_prazo_da_conexao_e_o_do_cadastro` está
  em `oracle.rs:965` — até `35ff7af` o nome dele era o que a lista de recortes
  abaixo registra — e precisa de um Oracle real para ler o `call_timeout` de volta;
  o que está provado é a chamada em `oracle.rs:279`, não o efeito nela.
- **Nenhuma tela.** A janela de leitura é o mesmo `BancosDialog` de antes; nada
  aqui mudou UI, e nada foi aberto.

## Verde medido (frente de leitura)

As três portas correram nesta árvore por último — depois de fechado o último
arquivo desta frente e de um comentário corrigido em `local/web.rs` pela frente
de rede. O `CONTRIBUTING.md` cobra `cargo test --lib` e `npm run build` (itens 2 e
3); o `cargo check --all-targets` sem advertência é o padrão da casa:

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test bancos::motor::tests::o_agendador_nasce_uma_vez_para_o_processo_inteiro ... ok
test bancos::motor::mysql::tests::nenhum_motor_monta_o_proprio_agendador ... ok
test bancos::motor::sqlite::tests::descrever_as_colunas_e_uma_viagem_s ... ok
test bancos::motor::postgres::tests::a_espera_nao_panie_fora_do_agendador ... ok
test bancos::ferramentas::tests::a_saida_da_leitura_nao_copia_a_grelha ... ok
test bancos::ferramentas::tests::a_leitura_da_ferramenta_nao_deixa_rastro_no_arquivo ... ok

test result: ok. 685 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.36s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets
    Checking aether v0.1.0 (C:\Aether AI\src-tauri)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.59s

$ cd "C:/Aether AI" && npm run build
vite v8.3.8 building client environment for production...
✓ 307 modules transformed.
✓ built in 171ms
```

Recortes, contados na mesma saída (não no dedo de quem escreve):

- `bancos::` = **71 casos anunciados → 67 verdes + 4 ignorados**. Os quatro
  ignorados são justamente as pontas que pedem servidor na rede:
  `postgres::com_a_flag_ligada_texto_puro_nunca_e_aceito`,
  `mssql::um_servidor_auto_assinado_e_recusado_com_a_flag_ligada`,
  `mongo::tls_conferido_so_falha_com_servidor_verdadeiro` e
  `oracle::a_conexao_abre_com_o_prazo_do_motor` — o mesmo oracle listado no
  «O que **não** foi medido» acima. sqlite, que é arquivo local, não tem
  ignorado nenhum: as dez asserções dele correm todas.
- por módulo, os anunciados: `bancos::motor::` **45** (41 dentro dos seis
  motores + 4 no módulo comum de agendador e prazo), `bancos::ferramentas::`
  **15**, `bancos::config::` **11** — os três somam os 71. Dos 41 dos seis
  motores, **4** estão ignorados (postgres, mssql, mongo, oracle); os verdes
  saem sqlite **10**, mysql **7**, postgres **6**, mssql **5**, mongo **5**,
  oracle **4**, com `ferramentas::` e `config::` inteiros (15 e 11) correndo.
  sqlite é o único dos seis sem ignorado nenhum: as dez asserções dele correm
  todas, porque arquivo local não aperta mão de TLS.
- `cargo check --all-targets` com **zero** linhas `warning`.

O `685 passed` acima é a suíte inteira, com os dois testes da frente de CPU
(`ai::ggml::ffi::testes::a_caminhada_le_a_sequencia_pelo_tamanho_de_cada_registro`,
`a_contagem_real_fecha_com_a_sequencia_da_api`) já dentro; o número próprio desta
frente não é esse, é o recorte `bancos::` logo acima — que é o que muda se um
destes sete defeitos voltar.

## O valor depois do `Ok`: mongo, oracle e o SQL Server sem apelido (2026-11-27)

A frente acima mexeu em **quantas idas** a leitura fazia. Esta mexe no que a
leitura devolve **depois** que o banco respondeu. Os três defeitos têm a mesma
forma — o banco entregou o valor certo e a conversão nossa trocava-o por nulo,
por um arredondamento, ou por um erro que não dizia como sair dele — e nenhum
dos três motores tinha **um** teste de conversão de valor antes disto.

### 1. Mongo: o caminho pontuado chegava embrulhado e era lido por nome plano

`bancos_consultar` com `colunas: ["Perfil.cidade"]` manda a projeção pontuada ao
servidor, o servidor resolve o caminho e devolve o campo embrulhado no pai
(`{"Perfil":{"cidade":…}}`). O leitor, antes desta mudança, fazia
`documento.get(coluna)` na chave de topo do BSON — `None` para qualquer caminho
pontuado, e `Value::Null` na grelha. O campo que o Mongo devolveu voltava vazio.

- `no_caminho` (`mongo.rs:292`) desce segmento por segmento depois de tentar a
  chave literal: um documento que grafa `"a.b"` como nome vence a descida,
  porque ali é o nome que o documento tem.
- Array no meio do caminho é **ausência** (`mongo.rs:288`), não o primeiro
  elemento dele: escolher um índice seria devolver um documento que a consulta
  não pediu.
- A régua `conferir_campo` (`mongo.rs:46`) só olhava o começo do nome, então
  `Perfil.$where` e `Perfil..cidade` passavam e viravam chave de projeção/filtro
  no servidor. `conferir_caminho_de_campo` (`mongo.rs:79`) confere cada segmento
  — e continua de propósito mais frouxa que `conferir_caminho` (`mongo.rs:57`, a
  da ordem): campo chamado `first name` é legítimo no Mongo, recusá-lo criaria o
  erro que se veio tirar. Os dois lados desta régua são o teste
  `o_caminho_de_campo_aceita_espaco_e_recusa_operador_em_qualquer_segmento`
  (`mongo.rs:780`), com `Perfil.$where` recusado na linha 797 do mesmo arquivo.
- Efeito colateral da leitura: o documento vira JSON **uma vez por linha**
  (`mongo.rs:554`) em vez de uma vez por coluna pedida. Não se afirma tempo
  nenhum aqui; é o número de conversões que mudou.

Prova: `um_caminho_pontuado_busca_o_campo_aninhado` (`mongo.rs:747`) — caminho de
um e dois níveis, chave literal com ponto, pai inteiro, ausência nos dois
sentidos.

### 2. Oracle: um `NUMBER` longo voltava arredondado, escrito como número

`numero_para_json` (agora `oracle.rs:150`) tinha a regra «cabe em `i64`? senão,
cabe em `f64`? senão, texto». Qualquer grandeza até 1e308 cabe num `f64`, então o
desvio para a string era inalcançável e o último dígito do banco era substituído
pelo do binário. **Medido na regra antiga**, com o mesmo `serde_json` da
produção:

```text
"12345678901234567890" → 1.2345678901234567e+19
"99999999999999999999.99" → 1e+20
```

Um CNPJ, um identificador de 20 dígitos ou um saldo de `NUMBER(38,2)` voltavam
como número errado. A régua nova é `digitos_significativos` (`oracle.rs:124`)
contra **quinze** dígitos — o que um binary64 devolve garantido em qualquer
caso —, e os zeros que só posicionam a vírgula não contam nenhuma das duas
pontas. Os dois lados que essa escolha tem de respeitar:

- inteiro longo que cabe em `i64` continua inteiro, não string (`oracle.rs:840`);
- coluna que **já é** binário de ponto flutuante sai double mesmo:
  `BINARY_DOUBLE`/`BINARY_FLOAT` têm `flutuante_para_json` (`oracle.rs:168`, com os
  dois braços na 176 e na 177), porque o banco também não tinha mais que um double
  — passar pela régua de texto transformaria `1,7976…e308` em string por um pudor
  que a coluna não tem.
- grandeza minúscula de um `NUMBER(38,20)` não é o caso dos 20 dígitos: `0.00…123`
  tem três algarismos e continua saindo número (`oracle.rs:809`, `oracle.rs:843`).

Prova: `os_digitos_de_um_texto_sao_os_que_o_double_precisa_reproduzir`
(`oracle.rs:797`) e `um_numero_maior_que_a_precisao_de_um_double_nao_e_arredondado`
(`oracle.rs:817`). As duas portas por onde o texto entra — o valor `NUMBER` de
uma coluna (`oracle.rs:409`) e o `JsonValue::Number` de uma coluna JSON
(`oracle.rs:192`) — passam pela mesma régua.

### 3. SQL Server: a expressão sem apelido continua sem nome, mas o erro agora ensina

O SQL livre do mssql não executa a declaração crua: `sp_describe_first_result_set`
descreve o resultado (`mssql.rs:590`) e a descrição vira o embrulho
`SELECT TOP (n) <fragmentos> FROM (decl) AS [__aether__]` (`mssql.rs:617`) — é o
que dá teto à leitura e converte no servidor os tipos que o tiberius não tipa
sem `chrono`/`rust_decimal`. Uma expressão sem apelido tem `name = NULL` na
descrição (`mssql.rs:602`), e sem nome não há como citar a coluna no SELECT de
fora. Era um beco: `SELECT COUNT(*) FROM vendas` — a primeira forma que o modelo
escreve — respondia «o banco não devolveu o nome de uma coluna do resultado».

Por que isto **não** virou conversão automática, cada alternativa com o motivo de
ter ficado de fora:

- *citar por posição*: T-SQL não tem sintaxe para referir coluna de tabela
  derivada por ordinal, só por nome.
- *executar `SELECT TOP (n) *` e renderizar em Rust*: fechado nesta compilação —
  `Cargo.toml:110` pede `tiberius = "0.12"` sem features, e as features default da
  crate são `tds73`, `winauth`, `native-tls` (lidas em
  `~/.cargo/registry/src/index.crates.io-*/tiberius-0.12.3/Cargo.toml`). Sem
  `chrono` nem `rust_decimal`, um `datetime` ou `decimal` não tem `FromSql` — é
  exatamente por isso que `fragmento` (`mssql.rs:68`) joga o `CAST` para o
  servidor. Abrir esse caminho é mudança de dependência + servidor real.
- *inventar um apelido no texto da declaração*: reescrever o SQL do modelo para
  encaixar no embrulho é adivinhar onde termina cada expressão, e um INSERT mal
  reescrito é estrago em dados.

O que mudou é o contrato do erro, no mesmo padrão de
`erros.bancoCampoInvalido` (`locales/pt-BR.json:1765`, que cita `bancos_colunas`):
`erros.bancoSqlSemNome` agora diz que no SQL Server toda expressão precisa de
apelido e dá o exemplo `SELECT COUNT(*) AS total FROM vendas`
(`locales/pt-BR.json:1744`, `locales/en-US.json:1744`). Uma consulta errada custa
uma correção em vez de terminar a conversa. Prova: `a_coluna_sem_apelido_diz_como_apela`
(`mssql.rs:730`).

A mesma régua entra antes do erro, na descrição que o modelo lê: `bancosSql` passa
a dizer que no SQL Server toda expressão pede `AS`
(`locales/pt-BR.json:785`, `locales/en-US.json:785`), e `bancosConsultar` passa a
dizer que num banco de documentos a coluna aceita caminho pontuado
(`locales/pt-BR.json:765`, `locales/en-US.json:765`) — o caminho que o item 1
desta frente acabou de ensinar o leitor a percorrer.

### Verde medido (o valor)

Nesta árvore, com os três arquivos fechados:

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 856 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.61s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 97 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.18s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib mongo
test result: ok. 9 passed; 0 failed; 1 ignored; 0 measured; 858 filtered out; finished in 0.03s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib oracle
test result: ok. 7 passed; 0 failed; 1 ignored; 0 measured; 860 filtered out; finished in 0.01s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib mssql
test result: ok. 7 passed; 0 failed; 1 ignored; 0 measured; 860 filtered out; finished in 0.04s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets   → 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build   → ✓ built in 196ms, chunk de entrada 77747 B <= teto 160000 B
```

O `npm run build` roda depois de mexer nos dois arquivos de idioma, e a régua de
placeholders dos locales é o que garante que a frase nova do mssql não chegou
manca a uma das línguas.

### O que esta leitura **não** mede

- **Nenhum servidor de novo.** Mongo, oracle e mssql continuam sem round-trip
  real: as provas de mongo são sobre `no_caminho` num JSON montado pelo
  teste, as de oracle sobre as três funções de conversão, e a de mssql sobre a
  frase do erro. O `{"Perfil":{"cidade":…}}` que o servidor devolve é o formato
  documentado do Mongo para uma projeção pontuada — CLAIMED do banco, e o que
  está provado aqui é que o nosso leitor passa a obedecê-lo.
- **O `NUMBER` de 20 dígitos nunca veio de um banco.** O texto de entrada é o
  que `OracleNumber::to_string` devolve; sem Oracle aberto, o que se garante é a
  decisão (número × texto), não a largura do texto que o driver imprime.
- **A frase do mssql é o conserto possível sem servidor, não o conserto.** Num
  SQL Server de verdade as três rotas acima se reabrem; a decisão de abrir
  alguma delas precisa de medição lá, não daqui.
- **Nenhuma tela.** `BancosDialog` não mudou, e nada foi aberto.

---

# BANCOS — a árvore de 2026-12-01 e o que a leitura dela achou

`35ff7af` e `db1e282` desceram para a main local (o histórico anterior,
`f08d0c8`, é ancestral dos dois — `git merge-base --is-ancestor` responde que sim,
então nada daqui se perdeu), e o par mexe **22 arquivos, 1 236 linhas para dentro
e 360 para fora**: prazo por conexão, endereço reduzido a IP ou nome, os três
canais TLS que faltavam e o dialog junto.

## Por que a doc veio antes de qualquer número

O documento descreve a árvore, e a árvore mudou debaixo dele. Contra `db1e282`,
**86 dos 93** ponteiros `arquivo:linha` que este arquivo continha apontavam para
outra coisa hoje — `motor/mod.rs` foi de 572 a 603 linhas com os relógios
compartilhados, `config.rs` ganhou `prazo_segundos`, os cinco motores foram
reescritos na abertura. Cada ponteiro foi reaberto no arquivo e conferido; os
nomes de teste, por `grep`. Um exemplo do que a varredura tirou em vez de
consertar: `a_espera_nao_panie_fora_do_agendador` não existe mais — saiu junto
com o runtime próprio de cada motor, e a prova desse comportamento hoje é outra
(`nenhum_motor_monta_o_proprio_agendador`, `mysql.rs:681`).

## 1 — O relógio do cliente batia junto com o do servidor

`esperar_prazo` (`postgres.rs:210`) usava o prazo cru no `tokio::time::timeout`, e
o mesmo número ia na ficha como `-c statement_timeout` (`postgres.rs:191`). Dois
relógios iguais correm para chegar juntos e quem chega primeiro é o do cliente,
que é o burro: devolve `erros.tempoEsgotado` e apaga a frase do Postgres, que é a
única que diz *qual* expiração bateu. O motor tem o `prazo_de_espera` de
`motor/mod.rs:77` exatamente para isso e só o postgres não o chamava.

Agora a espera do cliente é um segundo acima (`postgres.rs:222`), e a prova tem
três metades em `a_espera_obedece_ao_prazo_do_cadastro` (`postgres.rs:843`): sem
número a ida longa volta com o resultado; com 20 ms no cadastro uma ida de 200 ms
**continua** voltando, porque quem corta é o servidor; e um servidor mudo devolve
a frase conferida byte a byte contra `erros.tempoEsgotado`, com o número do
cadastro (`"0"` para 20 ms), não o da espera. Vermelho medido: com `let espera =
prazo;` no lugar da chamada, a suíte caía na linha 767 daquela árvore —
`o prazo é do servidor: o cliente espera um segundo mais` — e o `cargo check
--all-targets` acusa `unused import: prazo_de_espera`, que é a casa exigindo o
outro lado do mesmo conserto.

## 2 — Arquivo não tem prazo, e a tela dizia que tinha

> **Desfeita pela §5 abaixo no prazo; o TLS continua como ela deixou.** O premise
> desta seção — «nenhum motor escreve relógio numa ligação SQLite» — durou um dia:
> o motor agora escreve, e o número voltou a ser guardado, exibido e obedecido. O
> que ela conta continua sendo o motivo pelo qual a §5 tinha de provar o corte, e
> não só expor o campo. As linhas citadas aqui são as da árvore daquela manhã; as
> de hoje estão na §5.

`Conexao::prazo_segundos` entrou para todos os tipos, mas nenhum motor escreve
relógio numa ligação SQLite: o que espera num arquivo é lock, e esse teto é do
motor (`ESPERA_BLOQUEIO` de 5 s, `sqlite.rs:24`). Guardar o número mesmo assim
fazia a lista exibir `prazo 45 s` ao lado de um arquivo que nada obedece. O
cadastro passou a descartá-lo (`bancos/config.rs:359` naquele dia; hoje o braço
`Tipo::Sqlite` do `upsert` está na 354 — a § «As três reversões» abaixo conta por que ele
voltou atrás), provado por `o_prazo_da_conexao_e_opcional_e_tem_teto`
(`bancos/config.rs:508` à época, o teste na 513 de hoje, com a asserção na 540); vermelho
medido ao comentar a linha:
`left: Some(45) right: None, arquivo não tem prazo para guardar`.

A tela acompanha o que o núcleo guarda: o campo de prazo (`src/components/BancosDialog.tsx:443`)
e os chips de prazo e de TLS na linha (`:270`, `:280`) saíram do `!== "sqlite"` de
só leitura para dentro do mesmo gate que já existia no toggle (`:467`). Não se
mapeou prazo em `busy_timeout` de propósito: 86 400 s de espera por um lock é o
defeito que a §4 desta doc conta que foi fechado — consulta pendurada segurando a
conversa inteira. O que a tela não tem é runner; quem prende essas três linhas é
o `tsc` do `npm run build`, e o que fica alegado é o pixel, porque nenhum app foi
aberto.

## 3 — Duas chaves de idioma que nada pediam

`toda_chave_pedida_pelo_codigo_existe_em_todo_idioma` (`idiomas.rs:510`) é de
sentido único: código pede, chave tem de existir. O contrário não é medido, e uma
chave morta é a frase de um estado que não existe mais. Saíram:

- `erros.bancoSemTls` — nada a pede desde que `conferir_canal` virou costura
  (`mysql.rs:629`) e o canal cifrado do mysql passou a existir;
- `bancos.tlsIndisponivel` — ela dizia «este motor ainda não faz TLS neste
  aplicativo», e o `SEM_TLS` que a renderizava já estava vazio com `db1e282`.
  Foi junto o ramo morto (`BancosDialog.tsx`) que nunca renderizaria.

As duas línguas continuam com as mesmas chaves (`todos_os_idiomas_tem_exatamente_as_mesmas_chaves`,
`idiomas.rs:196`), e o JSON dos dois arquivos reabre sem erro.

## 4 — O comentário do MySQL prometia raízes que o driver não usa

`db1e282` escreveu que a marca ligada manda `SslOpts` «com as raízes do Windows».
O próprio `ssl_do_dono` (`mysql.rs:227-238`) diz o contrário e explica por quê: o
`PathOrBuf` de `with_root_certs` não é público, o que é público é
`disable_built_in_roots`, e com ele em `false` as raízes são o pacote Mozilla
embutido no crate. O comentário foi corrigido para o que o código faz, e a
consequência para o dono está escrita em dois lugares — `bancos.dicaTlsMysql`
(`locales/pt-BR.json:1996`, `locales/en-US.json:1996`) na tela
e `CONEXAO-BANCO.md` na doc: CA da
rede local só entra com a marca desligada.

## 5 — O relógio do arquivo (2026-12-01): o cadastro voltou a guardar o que o motor obedece

A tabela da §1 listsava cinco motores com relógio e um sem nenhum, e a §2 tinha
resolvido o lado visível do buraco — esconder o número. Esta passagem resolve o
lado do motor: o prazo do cadastro agora vale no SQLite, e o número reentra no
cadastro e na tela porque há quem o cumpra.

O motivo de não ser um `tokio::time::timeout` por fora: a chamada do SQLite é
**síncrona**. Enrolar a viagem num `Sleep` de tokio adia a leitura do erro, não
interrompe o passo que está rodando — o banco continuaria varrendo e a conversa
ficaria presa no `block_on` do mesmo jeito. O único caminho que devolve o controle
no meio de uma varredura é o `sqlite3_progress_handler`, que o rusqlite expõe como
`Connection::progress_handler(num_ops, FnMut() -> bool)`; quem devolve `true`
interrompe a declaração com `SQLITE_INTERRUPT`.

**A dependência.** O método nasce atrás da feature `hooks` do crate.
`Cargo.toml:96` é `features = ["bundled", "hooks"]`, e `hooks = []` no manifest do
rusqlite não puxa crate nenhum — é um `cfg` puro, sem versão nova e sem link novo.

**A fiação**, em `src-tauri/src/bancos/motor/sqlite.rs`:

- `:59` — a alça ganhou `prazo` (`:62`), `desde` (`:69`) e `limite: Arc<AtomicU64>`
  (`:72`); a `parada` da §6 entra depois, no mesmo lugar (`:65`). `desde` nasce
  com a conexão; o callback compara microsegundos sem pega em trava nenhuma.
- `:86` — `let prazo = prazo_de(conexao);` lido **antes** de o nome `conexao`
  virar a alça (`:76`): o número é do cadastro, não do arquivo.
- `:118` → `:121` — sem número no cadastro (e, desde a §6, sem parada emprestada) o
  callback não é instalado. Nada de
  pagar uma comparação a cada mil instruções de máquina virtual
  (`PASSOS_DO_PROGRESSO`, `:30`) para honrar um prazo que o dono não pediu.
- `:134` — o corpo do callback: `limite <= micros_passados(desde)` (`:534`).
- `:143` `armar_prazo` — o limite é **por viagem**, não por conexão: entre uma ida
  e outra ele volta a `u64::MAX`, senão a segunda consulta herda um relógio já
  vencido. Os oito métodos do trait ligam o relógio na primeira linha
  (`:320`, `:334`, `:346`, `:397`, `:411`, `:444`, `:474`, `:491`).
- `:155` `falha` — `OperationInterrupted` nesta alça só pode ter vindo deste
  relógio (nada mais chama `interrupt` do SQLite), então a frase devolvida é
  `erros.tempoEsgotado` com o número que o dono escreveu, não a palavra
  "interrupted" do banco. Os quinze pontos de erro da viagem passaram por ela.

**Nenhuma chave de idioma nova.** `erros.tempoEsgotado` já existia nas duas línguas
e carrega `{{segundos}}`; o cadastro só guarda segundos inteiros, então a frase
nunca sai dizendo «0 segundos» para o dono — o zero abaixo é número de teste.

**As três reversões.** `bancos/config.rs:354` — o braço `Tipo::Sqlite` do `upsert` deixou
de escrever `prazo_segundos = None`; a asserção do teste virou o contrário
(`o_prazo_da_conexao_e_opcional_e_tem_teto`, `bancos/config.rs:513`, o `Some(45)` em
`:540`). Na tela, o chip da linha (`src/components/BancosDialog.tsx:271`) e o campo do formulário
(`:444`, com a dica `:450`) saíram do gate `!== "sqlite"`. O chip e o toggle de TLS
(`:279`, `:473`) **continuam** gated: arquivo não tem canal, e ali a §2 tinha razão
— o que ela errou foi o prazo, não o TLS.

**Vermelho medido — dois mutantes, cada um no seu ponto.**

1. `armar_prazo` neutro (o limite fica `u64::MAX`, exatamente o estado de antes):
   a mesma `WITH RECURSIVE … 100000000` percorreu os cem milhões de passos em
   **22,78 s** e a consulta voltou `Ok` — o teste cai no pânico de
   `sqlite.rs:958`, `cem milhões de passos não caberiam em 200 ms; a consulta
   terminou`. Verde, a mesma prova leva 0,24 s no arquivo inteiro.
2. O braço de tradução de `falha` apontando para um código que nunca bate
   (`ErrorCode::NotFound`): o corte acontece, mas a frase é a do banco —
   `left: "o banco recusou a operação: interrupted"` /
   `right: "o comando passou de 0 segundos e foi interrompido"`, em `sqlite.rs:960`.
   Sem este braço o dono lê a palavra do driver, não o número que ele mesmo escreveu.

**Verde medido (a árvore desta passagem, antes da §6).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos::motor::sqlite
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 860 filtered out; finished in 0.24s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 101 passed; 0 failed; 4 ignored; 0 measured; 768 filtered out; finished in 1.52s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 861 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.17s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets                        → 0 linhas "warning"
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets --features oracle-real → 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build → ✓ built in 232ms, chunk de entrada 77747 B <= teto 160000 B
```

Os dois novos, por nome: `o_prazo_do_cadastro_corta_a_consulta_que_nao_acaba`
(`sqlite.rs:940`) e `o_prazo_instalado_nao_interfere_na_leitura_que_cabe`
(`sqlite.rs:977`) — este é o contrapeso: a mesma alça lê, conta e segue viva para a
segunda viagem, porque um relógio que cortasse também a leitura que cabe pareceria
um prazo funcionando.

**O que esta passagem não mede.**

- **O lock não é o prazo.** Com a base travada por outro processo, o que manda
  continua sendo `ESPERA_BLOQUEIO` de 5 s (`:24`): enquanto o SQLite dorme à espera
  do lock nenhuma instrução da máquina virtual corre, e o `progress_handler` é
  chamado por instrução. Um cadastro de 1 s com o arquivo preso devolve o lock, não
  o prazo. Não mexi nisso — prazo de lock e prazo de consulta são dois teto distintos.
- **O `22,78 s` é do build de debug desta máquina.** O que a prova precisa é da
  ordem de grandeza (o corte chega em 200 ms, o banco inteiro leva dezenas de
  segundos), não do número como contrato.
- **Nenhum app aberto.** O chip e o campo reentraram por leitura do código; o pixel
  da linha SQLite com prazo continua por fotografar, junto do resto da §"não mede".

## 6 — O Parar do turno corta a varredura, não só a espera dela (2026-12-01)

O `bloqueante_cancelavel` (`mcp/execucao.rs:563`) faz o que o nome dele diz: corta
a **espera** do turno. O `spawn_blocking` continua, e o teste da casa
(`cancelamento_encerra_a_espera_do_spawn_blocking_sem_matar_o_processo`,
`execucao.rs:1556`) mede e registra isso como limitação — para um processo filho,
que de fato não tem como ser morto por drop de `JoinHandle`. Para uma consulta de
banco a limitação era aceita demais: o Parar virava «a conversa segue, o banco
termina».

**Medido antes de mexer.** A mesma `bancos_sql` de cem milhões de passos, pela
porta da ferramenta, com a parada do chamador ignorada pelo motor:

```text
Saida { texto: "{"colunas":["count(*)"],"linhas":[[100000000]],
        "truncado":false,"duracaoMs":25797}", … erro: false }
```

Vinte e cinco vírgula oito segundos de varredura, depois dos quais a resposta
chegava inteira para um turno que já tinha parado. É o §"tem que parar de fato"
morando aqui.

**O que entrou.** Um predicado emprestado, e não um token: `bancos::motor::Parada`
(`motor/mod.rs:133`) é `Arc<dyn Fn() -> bool + Send + Sync>` — o módulo de bancos
não conhece o turno, o turno não conhece os motores. Entra por
`abrir_para(conexao, operacao, parada)` (`:562`), e o único braço que o usa é o do
arquivo (`:584`). Em `sqlite.rs` a parada é campo da alça (`:65`), o callback é
instalado por prazo **ou** parada (`:130`), ouvida a cada mil instruções junto do
relógio (`:134`), e `falha` (`:155`) pergunta primeiro a ela: quem parou ouve
`erros.pedidoCancelado`, quem esperou demais ouve o prazo com o número do cadastro.
Na porta, `executar` (`ferramentas.rs:154`) é o de sempre — quem não tem turno
(bancada, editor de conexão) chama sem parada — e `executar_com_parada`
(`:163`) é o que o ramo de banco do `ferramenta_cancelavel` chama
(`mcp/execucao.rs:502`), com o `CancellationToken` dobrado em predicado.

**Vermelho medido — um mutante, dois testes caídos.** Tirei a parada do callback
(`instalar_progresso` volta a olhar só o relógio — e a árvore do mutante tem uma
linha a menos ali dentro, por isso o pânico sai em `:980` quando na de hoje ele está
em `:1015`):

```text
test bancos::motor::sqlite::tests::a_parada_do_turno_corta_a_varredura_no_meio ... FAILED
  panicked at src\bancos\motor\sqlite.rs:980: a varredura inteira passou por uma parada que já estava ligada
test bancos::ferramentas::tests::a_ferramenta_devolve_o_pedido_cancelado_quem_chama_para ... FAILED
  a parada de quem chama corta a declaração: Saida { … "duracaoMs":25797 … }
test result: FAILED. 102 passed; 2 failed; 4 ignored
```

Os dois novos no motor medem pontas diferentes: `a_parada_do_turno_corta_a_varredura_no_meio`
(`sqlite.rs:1000`) usa um contador de ticks em vez de sono — o sinal sobe na quarta
chamada do callback, o que prova que ele foi lido **depois** de a varredura começar
e não na entrada —, e `a_parada_baixa_nao_toca_na_viagem` (`:1038`) é o contrapeso:
parada emprestada e baixa não corta nada, a alça lê, conta e segue viva. O terceiro
(`ferramentas.rs:1413`) é o único que atravessa a porta da ferramenta, porque é ali
que o argumento se perde quando alguém volta a chamar `executar`.

**Verde medido (a árvore de hoje).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos::motor::sqlite
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 861 filtered out; finished in 0.24s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 104 passed; 0 failed; 4 ignored; 0 measured; 768 filtered out; finished in 1.53s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 864 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 6.89s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets                        → 0 linhas "warning"
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets --features oracle-real → 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build → ✓ built in 185ms, chunk de entrada 77747 B <= teto 160000 B
```

As duas contagens de aviso saem de um rebuild forçado (os cinco arquivos tocados antes
do `cargo check`, com `Checking aether` impresso antes do `Finished`): check com
cache não é medida de warning, é memória de quem rodou.

**O que a parada ainda não fazia.** Nos cinco motores de rede ela era aceita e
ignorada, e isto estava escrito no tipo (na árvore daquela manhã: `motor/mod.rs:61-77`): o
`block_on` de cada um corria até o próprio fim e não havia `select!` por dentro de
`esperar_prazo` (`postgres.rs:210`, `mysql.rs:248`, `mssql.rs:269`, `mongo.rs:351`).
Não se fingiu o contrário com um `let _ = parada` mudo.

Isso é o que a §7 abaixo fecha. Os ponteiros desta §6 são da árvore de manhã e não
foram renumerados depois: `Parada` caiu para a linha 133 de `motor/mod.rs` e
`abrir_para` para a 562; `instalar_progresso` em `sqlite.rs:130` e `falha` em `:155`,
`executar_com_parada` em `ferramentas.rs:163` e o teste da porta em `:1413`. Um
`file:NNN` é verdadeiro de uma árvore só, e a de manhã é a que estes números
mediram.

## Verde medido (a árvore de 2026-12-01 de manhã)

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 858 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.26s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 99 passed; 0 failed; 4 ignored; 0 measured; 767 filtered out; finished in 1.55s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib postgres
test result: ok. 7 passed; 0 failed; 2 ignored; 0 measured; 861 filtered out; finished in 1.45s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets                       → 0 linhas "warning"
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets --features oracle-real → 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build → ✓ built in 682ms, chunk de entrada 77747 B <= teto 160000 B
```

## O que esta leitura **não** mede

- **Nenhum servidor aberto.** O `statement_timeout` de verdade, o `SslOpts` de
  verdade e o `TlsDoSistema` de verdade só têm prova com rede: os três handshakes
  seguem `#[ignore]` — `postgres.rs:786`, `mssql.rs:776` e `mongo.rs:882` na árvore
  daquele dia; o topo da folha e o §9 abaixo trazem os de hoje.
- **Nenhuma tela.** As três portas do dialog (`src/components/BancosDialog.tsx:279`, `:343`, `:473`) mudaram por
  leitura do código, não por pixel visto; o app não foi aberto.
- **O um segundo a mais nunca foi cronometrado contra um Postgres.** O que se
  mede aqui é a ordem dos relógios e a frase que chega, com `Sleep` de 200 ms e
  30 s num agendador real — o servidor que responde `statement_timeout` é o caso
  do teste ignorado.

## 7 — O Parar corta a viagem dos cinco motores de rede (2026-12-01)

A §6 terminava com uma frase no passado porque a coisa ainda não estava feita: nos
motores de rede a parada era aceita e ignorada, e o `block_on` de cada um corria até
o próprio fim. Este degrau leva o `correndo_com_parada` de `bancos::motor` para
dentro de cada uma das esperas, e o que ele promete é o que a §6 não podia: um
`Parar` derruba a viagem, não só a conversa que a esperava.

**O que entrou.** `ate_parada` (`motor/mod.rs:171`) e `correndo_com_parada` (`:195`)
são a régua: a viagem e o predicado disputam, e a parada **é lida antes do primeiro
`tick()`** — o `interval` do tokio não entrega o tick zero como pronto, e o `select!`
com `biased;` fecha o perdedor sem poluí-lo; como a primeira volição da viagem é
onde o soquete abre, ler depois do primeiro tick deixaria o `Parar` cego justamente
na abertura. A guarda síncrona `conferir_parada` (`:236`) é a mesma para quem não tem
futuro a cortar. Daí para baixo:

- `postgres.rs`, `mysql.rs`, `mssql.rs`, `mongo.rs` — o `esperar_prazo` de cada
  arquivo recebe o `Option<Parada>` e embrulha a ida em `correndo_com_parada`; o
  `abrir` de cada um disputa a própria ligação, e os motores guardam a parada como
  campo para as idas seguintes.
- `mongo.rs` e `oracle.rs` — o `abrir` começa por `conferir_parada`, porque ali não
  há rede a interromper ainda: o Mongo monta o `Client` sem falar com ninguém (o que
  o teste da porta prova em `a_parada_chega_na_viagem_do_motor`), e o `oracledb` é
  síncrono.
- `oracle.rs` — sem futuro, a parada é lida antes de cada chamada de rede e **entre
  cada linha** do cursor (`ler_cursor`), que é o relógio que sobra.

**Vermelho medido — sete mutantes, cada um com o teste que ele derruba.**

```text
$ # ate_parada volta a esperar o primeiro tick antes de ler a parada
test result: FAILED. 80 passed; 4 failed; finished in 1.44s
  → os quatro `uma_parada_ja_acendida_nao_deixa_a_ida_comecar` (postgres, mysql, mssql, mongo)

$ # Mongo::fontes() sem passar a parada ao esperar_prazo
test bancos::motor::mongo::tests::a_parada_chega_na_viagem_do_motor ... FAILED   (10,45 s)
$ # Mongo::colecao_conferida() idem — site diferente, o que o colunas() mais chama
test bancos::motor::mongo::tests::a_parada_chega_na_conferencia_da_fonte ... FAILED   (10,45 s)

$ # Oracle::abrir sem conferir_parada
test bancos::motor::oracle::tests::a_parada_corta_antes_de_abrir_o_canal ... FAILED   (0,01 s)

$ # Postgres::abrir com None no lugar da parada
  left: "não foi possível abrir a conexão com o banco: error connecting to server"
 right: "pedido cancelado"
test result: FAILED. 13 passed; 1 failed; 1 ignored; finished in 5.72s
$ # Mysql::abrir idem  → 12 passed; 1 failed; 0 ignored; finished in 4.80s
$ # Mssql::abrir idem  → 11 passed; 1 failed; 1 ignored; finished in 4.78s
```

Cada mutante foi revertido antes do degrau seguinte.

**O avesso de cada um, medido em vez de afirmado.** O par de cada teste de abertura é
`sem_a_parada_o_mesmo_endereco_chega_ao_driver`: a mesma ficha, parada baixa, e o que
se cronometra é a viagem real até a recusa — sem ele o `< 1 s` do teste irmão seria
verde por acaso de uma porta que respondesse rápido. Em `127.0.0.1:59999`, nesta
máquina:

```text
postgres 2,048 s → não foi possível abrir a conexão com o banco: error connecting to server
mysql    2,047 s → não foi possível abrir a conexão com o banco: Input/output error: … (os error 10061)
mssql    2,066 s → não foi possível abrir a conexão com o banco: Nenhuma conexão pôde ser feita … (os error 10061)
oracle   0,01 s  → o banco recusou a operação: no credentials specified
```

O oracle é o caso diferente, e ele é dito em vez de escondido: o cadastro de teste não
tem senha, então o `oracledb` barra na credencial **antes** do soquete, e o par dele
discrimina pela frase e não pelo relógio. O do Mongo discrimina pelo motivo: com o
`banco` vazio de propósito, a parada baixa devolve a reclamação do cadastro
(`sem_a_parada_a_mesma_ficha_reclama_o_cadastro`) e a acesa devolve o cancelamento — o
que fixa a ordem das duas conferências. As frases do sistema são do Windows em pt-BR e
não entram em assertiva; o que se confere é o invólucro nosso.

**Verde medido (a árvore de agora).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos::motor::postgres -- --test-threads=1
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 901 filtered out; finished in 3.66s
$ cargo test --lib bancos::motor::mysql -- --test-threads=1
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 903 filtered out; finished in 2.76s
$ cargo test --lib bancos::motor::mssql -- --test-threads=1
test result: ok. 12 passed; 0 failed; 1 ignored; 0 measured; 903 filtered out; finished in 2.74s
$ cargo test --lib bancos::motor::mongo -- --test-threads=1
test result: ok. 17 passed; 0 failed; 1 ignored; 0 measured; 898 filtered out; finished in 0.43s
$ cargo test --lib bancos::motor::oracle -- --test-threads=1
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 902 filtered out; finished in 0.01s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 134 passed; 0 failed; 4 ignored; 0 measured; 778 filtered out; finished in 10.65s

$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 904 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 8.84s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets                        → Checking aether, 0 linhas "warning", 14,00 s
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets --features oracle-real → Checking aether, 0 linhas "warning", 8,80 s
$ cd "C:/Aether AI" && npm run build → ✓ built in 678ms, chunk de entrada 77747 B <= teto 160000 B
```

A contagem de `bancos` saiu de 99 (§6, manhã) para 134: o degrau da §6 somou os
testes do arquivo e este soma os cinco motores. O `cargo check` de aviso foi forçado
com `touch src/lib.rs` antes, e os `Checking aether` impressos são a prova de que a
medida não veio de cache.

**O que este degrau não mede.**

- **Nenhum banco vivo, e isto vale para as idas depois da primeira.** O que tem
  prova offline é a régua (`correndo_com_parada`, com futuro que não acaba), a
  abertura de cada motor e duas viagens do Mongo (`fontes`, `colecao_conferida`).
  Os outros chamados ao `esperar_prazo` — `consultar`/`contar`/`inserir`/`atualizar`/
  `apagar` dos quatro assíncronos — passam pela mesma função e pelos mesmos
  argumentos, mas nenhum teste os alcança sem servidor: eles morrem na primeira ida.
  Isso é ALEGADO por construção, não medido.
- **O corte no meio do cursor oracle só existe com banco.** `ler_cursor` confere a
  parada a cada linha; a prova é `a_parada_corta_a_leitura_na_linha_seguinte`
  (`oracle.rs:991`), atrás do `#[ignore]` (`:988`) e do
  `#[cfg(feature = "oracle-real")]` (`:989`), e ela já está escrita com o teto
  (≤ 7 linhas lidas) para ser rodada num Oracle de verdade.
- **Os dois segundos dos três clientes não são um contrato.** São o que o soquete de
  casa devolveu nesta máquina, e o que eles sustentam é a ordem de grandeza contra o
  corte em < 1 s. Um host que silenciasse esticaria a espera do controle, não a do
  teste da parada.
- **Os handshakes cifrados continuam `#[ignore]`**, em outros números daquela
  árvore: 1012, 951 e 1098. Os da lista anterior desta doc (`:786`, `:776`, `:882`)
  são da manhã, e o §9 abaixo fecha os três na árvore de hoje.
- **Nenhuma tela.** O `Parar` clicado com uma consulta de banco em curso continua por
  fotografar; o que se mede aqui é a biblioteca por dentro.

Duas linhas dessa lista foram respondidas depois, e nenhuma delas pelo caminho que
esta seção temia: a §8 mediu contra servidores vivos (i) as idas depois da primeira
viagem — `consultar`, `contar`, `inserir`, `atualizar` e `apagar` dos quatro
motores assíncronos rodaram de verdade — e (ii) o aperto de mão cifrado, embora só
pelo lado da recusa. As outras três continuam em aberto: o cursor do Oracle, o
relógio dos dois segundos como contrato e a tela.

## 8 — A medição com banco vivo: dois defeitos e um limite (2026-12-01)

A §7 terminava com uma lista de coisas que ela não media, e a primeira linha era
«Nenhum banco vivo». Esta seção é essa medição. Quatro servidores de contêiner na
mesma máquina, a suíte offline de sempre, e uma sonda nova — `bancos::motor::vivo`
registrada em `motor/mod.rs:615` — que é a única parte do projeto que fala com um
banco de verdade. O que os servidores responderam derrubou duas afirmações que a
árvore fazia de si mesma e estabeleceu um limite que nenhuma das seções anteriores
podia ver.

**Os servidores.** Imagens oficiais, portas altas de propósito para não tocar em
nada que já more nesta máquina, e nenhuma senha escrita em arquivo do
repositório — as fichas vivem em `scratch/` (gitignore) e a senha de cada cadastro
de teste passa pelo DPAPI antes de entrar no `Conexao`, que é o caminho do
produtor:

```text
postgres:17-alpine                    127.0.0.1:55432   PostgreSQL 17.11   (sem TLS)
mysql:8.4                             127.0.0.1:53306   8.4.13             (certificado auto-assinado)
mcr.microsoft.com/mssql/server:2022   127.0.0.1:51433   SQL Server 2022 RTM-CU28, 16.0.4325
mongo:8.0                             127.0.0.1:57017   8.0.38             (sem --tlsMode)
```

Cada banco recebeu a mesma família de tabelas, lida de volta antes desta doc ser
escrita:

```text
postgres  clientes 500 · tipos 1 · lenta 3.000.000 · audita 0
mysql     clientes 5   · tipos 1 ·                  audita 0
mssql     clientes 3   · tipos 1 ·                  audita 0
mongo     pedidos 3    ·                              audita 1
```

`clientes` tem `id`, `nome`, `cidade`, `saldo`; `tipos` tem uma linha com dez colunas
de dez tipos — `int`, `text`, `bool`, `numeric`, `timestamptz`, `uuid`, `jsonb`,
`bytea`, `date`, `real`; `lenta` (só no Postgres, três milhões de linhas) existe para
o catálogo ter o que listar sem que alguém espere dez segundos por ela. `audita` é a
mesa da escrita: os testes de `inserir`/`atualizar`/`apagar` devolvem a mesa a zero
linhas, que é o estado medido acima; a do Mongo fica com uma linha porque o teste
dela termina depois do `inserir` conferido.

A receita está escrita em `scratch/levantar_sonda.sh` (gitignore) e foi **provada por
reconstrução**: os quatro contêineres foram apagados depois da medição, recriados do
zero pelo script, e a sonda voltou verde inteira — `13 passed; 0 failed; 18,04 s`, com
as mesmas 500 linhas, o `498` de Sinop e o `Number(42) / Bool(true)` de `tipos`. A
reconstrução também pegou um erro da própria receita: `'\\xdeadbeef'::bytea` escrito
por heredoc grave o texto, não os quatro bytes, e a linha de `tipos` voltava como
`\x5c786465616462656566`; é por isso que ela usa `decode('deadbeef','hex')`.

**O que entrou.** Treze testes, todos `#[ignore]`, todos lendo o ambiente
(`AETHER_SONDA_{POSTGRES,MYSQL,MSSQL,MONGO}_{HOST,PORTA,USUARIO,SENHA,BANCO}` —
`campo` em `vivo.rs:50`), cada um com o par que o discrimina. A abertura
(`viva`, `vivo.rs:58`) monta o `Conexao` exatamente como a tela monta, com a senha
cifrada; `confira_corte` (`vivo.rs:204`) é a régua que exige três coisas ao mesmo
tempo — a frase do cancelamento, que a espera não foi menor que metade da viagem
(um corte que acontece antes de a consulta sair não cortou nada) e que ela foi
menor que quatro segundos.

**Os dois defeitos que só um servidor responde.**

1. **A frase do banco era jogada fora.** Com `prazo_segundos = 1` no cadastro e um
   `select pg_sleep(6) as dorme`, a ida caiu em **1,0036 s** — o corte funcionou —
   e o texto que o modelo recebia era `o banco recusou a operação: db error`. O
   Postgres tinha dito `canceling statement due to statement timeout`, e a frase
   estava na cadeia de causas do `tokio_postgres::Error` que o `erro()` de cada
   motor descartava com `e.to_string()`. Entrou `detalhe_de` (`motor/mod.rs:57`),
   que desce a cadeia até o fim, e `postgres.rs` passou a usá-la em `erro`
   (`postgres.rs:668`), `erro_abrir` (`:664`) e no caminho de abertura (`:281`, onde ela já
   estava escrita à mão). O texto do modelo, agora:
   `o banco recusou a operação: db error: error performing statement: ERROR:
   canceling statement due to statement timeout`.
2. **Ligar o TLS de um cadastro MySQL derrubava o processo.** Não era recusa, era
   pânico: `Could not automatically determine the process-level CryptoProvider`.
   O build carrega `ring` **e** `aws-lc-rs`, e com os dois presentes o `rustls`
   não escolhe — ele para. O `tls::instalar_provedor()` existia e era chamado pelo
   caminho do Postgres; o motorista do MySQL nunca passou por ele. A correção é uma
   linha em `abrir_para` (`motor/mod.rs:562`), o único ponto por onde os seis
   motores passam, e não seis chamadas que alguém esqueceria na sétima.

**Vermelho medido — quatro mutantes, cada um com o teste que ele derruba.**

```text
$ # A1: tls::instalar_provedor() comentado dentro de abrir_para
$ cargo test --lib bancos::motor::tests::abrir_para_escolhe
test result: FAILED. 0 passed; 1 failed; 0 measured; 932 filtered out; finished in 0.00s
  → "nenhum motor escolhe o provedor antes de tocar a rede"
$ cargo test --lib bancos::motor::vivo -- --ignored --test-threads=1
test result: FAILED. 12 passed; 1 failed; 0 measured; 920 filtered out; finished in 18.10s
  → com_a_flag_ligada_o_mysql_auto_assinado_e_recusado: «Could not automatically
    determine the process-level CryptoProvider from Rustls crate features.»

$ # A2: a mesma chamada movida para DEPOIS de abrir_no_agendador
test result: FAILED. 0 passed; 1 failed; 932 filtered out; finished in 0.00s
  → "a escolha do provedor vem depois de entrar no motor (linha 13 > 12)"

$ # B: Postgres::erro() de volta a e.to_string()
$ cargo test --lib bancos::motor::vivo::tests::o_prazo_do_cadastro -- --ignored
test result: FAILED. 0 passed; 1 failed; 932 filtered out; finished in 1.35s
  → "quem cortou foi o prazo do servidor, e a frase tem de dizer isso:
     o banco recusou a operação: db error"

$ # C: detalhe_de parando no primeiro degrau
$ cargo test --lib bancos::motor::tests::a_cadeia_do_motor
test result: FAILED. 0 passed; 1 failed; 932 filtered out; finished in 0.00s
  → right: "db error: error performing statement: ERROR: canceling statement due to statement timeout"
```

Cada mutante foi revertido com `cp` do arquivo guardado antes e conferido com
`cmp` — a árvore desta doc é a árvore verde.

**A régua que mentiu, e ela é parte do resultado.** Três vezes o instrumento
esteve errado antes de o código estar:

- A primeira versão de `abrir_para_escolhe_o_provedor_antes_de_entrar_no_motor`
  pedia `corpo.contains("instalar_provedor")`. Sob o mutante A1 — a chamada
  **comentada** — ela devolveu **verde**: a agulha estava escrita no comentário que
  explica a linha comentada. O teste foi reescrito para exigir uma linha que não
  começa por duas barras e que vem antes da linha do motor; é por isso que A1 e A2
  estão na lista acima como vermelhos distintos. Uma régua que fica verde quando o
  defeito volta é pior que nenhuma: ela convence a próxima pessoa de que a tela já
  foi lida.
- O primeiro `psql` de varredura contou a própria consulta — o filtro
  `query like '%as dorme%'` casava com o texto do `select` que pergunta. Saiu de
  cena com `pid <> pg_backend_pid()`. No MySQL o filtro equivalente não foi
  corrigido (`ID <> CONNECTION_ID()`), e a terceira linha de cada amostra
  (`… || 0s`) é o próprio varredor: as duas linhas gêmeas são as nossas.
- O zero do SQL Server não foi aceito sem contraprova: o varredor foi rodado junto
  com um `waitfor delay '00:00:20'` aberto por outro terminal, e ele apareceu
  suspenso em todas as dez amostras (`2.14s régua` … `13.69s régua`) enquanto o
  nosso nunca apareceu.

**Cortar a espera não é cortar o trabalho — em dois dos três.** A pergunta que a §7
não podia fazer: quando a ferramenta devolve `pedido cancelado`, o servidor parou?
Varredura de um segundo em cada lado, com a consulta da parada (`pg_sleep(8)` /
`sleep(8)` / `WAITFOR DELAY '00:00:08'`) identificada pelo próprio texto:

```text
$ # Postgres — pg_stat_activity, idades contadas do query_start do próprio backend
$ cargo test --lib bancos::motor::vivo::tests::o_parar_corta_o_postgres -- --ignored --nocapture
postgres corte em voo: 218.3851ms -> pedido cancelado
postgres sem parada: 8.0042361s
0.13s active
1.39s active || 1.17s active     ← a linha mais velha é a do cliente que já foi
2.68s active || 2.45s active
5.27s active || 5.04s active
7.81s active || 7.58s active
```

A diferença entre as duas idades — 0,22 s na primeira amostra dupla, 0,23 s na
última — é o próprio corte (218 ms), e é assim que a linha mais velha é
identificada sem precisar do pid: o par sem parada começou quando o cliente foi
liberado. O backend dormiu os oito segundos inteiros; **7,59 s depois de
`pedido cancelado` ele ainda estava `active`**. No MySQL o
`information_schema.processlist` deu o mesmo (`7s || 7s || 0s`, com a terceira
linha sendo o resto do varredor) contra o corte em 216,78 ms.

No SQL Server a resposta é a contrária, e ela está medida no mesmo instante: no
poll em que a régua de 20 s aparecia `suspended`, o nosso `waitfor` de 8 s não
estava em `sys.dm_exec_requests` — em nenhuma das dez amostras seguintes
(`mssql corte em voo: 210.9904ms -> pedido cancelado`). Não sei dizer por quê —
se o tiberius manda o attention packet ao fechar o traço ou se a sessão cai junto
—, e a doc diz o que viu, não o que explicou. *(§9 respondeu: nenhuma das duas — o
tiberius não escreve attention, e o que derruba o `WAITFOR` é o soquete fechando.
As nove amostras com a conexão ainda viva leem `1`.)*

**Verde medido (a sonda viva).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos::motor::vivo -- --ignored --test-threads=1
postgres abrir 9.135ms | fontes 15.0217ms (4 tabelas) | colunas [("id","integer"),("nome","text"),("cidade","text"),("saldo","numeric")]
postgres consultar 10.841ms linhas=[[Number(498),String("cliente-498"),String("sinop"),String("3735.00")], …]
postgres tipos colunas=["um","dois","tres","quatro","cinco","seis","sete","oito","nove","dez"] linhas=[[Number(42),String("quatro-cifras"),Bool(true),String("1234.5678"),String("2026-12-01 00:00:00+00"),String("11111111-2222-3333-4444-555555555556"),Object {"a": Number(1)},String("\\xdeadbeef"),String("2026-06-15"),Number(3.25)]]
mysql abrir 7.057ms | 3 tabelas | colunas [("id","int"),("nome","varchar"),("cidade","varchar"),("saldo","decimal")] | contar 5
mssql abrir 16.1625ms | 3 tabelas | colunas [("id","int"),("nome","nvarchar"),("cidade","nvarchar"),("saldo","decimal")]
mongo abrir 743.1µs | colecoes ["audita","pedidos"] | colunas [("_id","objectId"),("item","string"),("qtd","int"),("loja","string")]
postgres corte em voo: 206.4951ms | mysql: 211.6613ms | mssql: 213.0155ms
postgres sem parada: 8.005125s | mysql sem parada: 8.0016688s
postgres prazo 1 s: 1.003642s -> o banco recusou a operação: db error: ERROR: canceling statement due to statement timeout
postgres tls_verificado: o canal TLS desta conexão não fechou: error performing TLS handshake: server does not support TLS
mysql tls_verificado: … Input/output error: invalid peer certificate: UnknownIssuer
mssql tls_verificado: Error forming TLS connection: … certificado raiz que não é confiável … (os error -2146762487)
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 920 filtered out; finished in 18.28s
```

A ordem das colunas, o `498` da primeira linha (`cidade='sinop'` desc — o maior id
múltiplo de três, não o 499 que a semente sugere a quem conta de cabeça) e o
`Number(42) / Bool(true)` da tabela `tipos` são o que estava ALEGADO nas seções
anteriores e agora foi lido do servidor. As frases do Windows em pt-BR não entram
em assertiva; o que se confere é o invólucro nosso (`erros.bancoTls`,
`erros.bancoAbrir`).

**Verde medido (a árvore de agora).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 136 passed; 0 failed; 17 ignored; 0 measured; 780 filtered out; finished in 2.18s
$ cargo test --lib
test result: ok. 908 passed; 0 failed; 25 ignored; 0 measured; 0 filtered out; finished in 7.73s
$ touch src/lib.rs && cargo check --all-targets                        → Checking aether, 0 linhas "warning"
$ touch src/lib.rs && cargo check --all-targets --features oracle-real → Checking aether, 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build → ✓ built in 856ms, chunk de entrada 77872 B <= teto 160000 B
```

A contagem de `bancos` saiu de 134 (§7) para 136: as duas regras novas do
`motor::tests` (a cadeia e o provedor). E um teste que **não rodava**:
`o_agendador_nasce_uma_vez_para_o_processo_inteiro` ficou sem o `#[test]` porque a
atribuição foi engolida pela última linha do comentário de doc, no meio de uma
edição desta rodada — o único sinal foi um `dead_code` num `cargo test`. A
atribuição voltou, o teste roda (`ok`, na suíte de cima), e a régua do agendador
único estava verde antes e depois: o que este degrau achou aqui foi a régua dormindo, não o defeito.

**O que este degrau não mede.**

- **Oracle continua sem servidor.** A sonda não tem Oracle; `o_prazo_da_conexao_e_o_do_cadastro`
  (`oracle.rs:965`) e `a_parada_corta_a_leitura_na_linha_seguinte` (`:991`,
  `#[cfg(feature = "oracle-real")]` em `:989`) seguem ignorados. O que a suíte viva
  prova é postgres, mysql, mssql e mongo.
- **O TLS medido é o NÃO.** Os três testes de canal conferido provam a recusa
  (texto puro recusado, auto-assinado recusado) e não um aperto de mão bem
  sucedido: nenhum dos quatro contêineres serve um certificado que esta máquina
  confia. O `handshake` positivo continua sem medição em motor nenhum.
- **O backend que sobrevive ao corte está medido, não corrigido.** Os 7,59 s do
  Postgres e os ~7,8 s do MySQL continuam lá; pedir o cancelamento ao servidor
  (`pg_cancel_backend`, `KILL QUERY`) é o degrau seguinte e ele não está aqui.
  *(Caducou na roda seguinte: §9 escreveu o degrau e mediu 5,59 ms e 254,60 ms.)*
- **Uma máquina, uma rede.** Tudo passou por `127.0.0.1` numa ponte de docker.
  Latência real, Kerberos do SQL Server em domínio, réplica do Mongo e o `oracle`
  thin não foram tocados.
- **Nenhuma tela.** O `Parar` clicado com uma consulta de banco em curso continua
  por fotografar; a sonda viva exercita a biblioteca, como a §7 fazia.

**Pontos que mudaram de linha.** A §7 apontava as linhas 98 (`ate_parada`), 118
(`correndo_com_parada`) e 137 (`conferir_parada`) de `motor/mod.rs`; nesta árvore são
`:171`, `:195`, `:236` — a doc do `Parada` cresceu com os números vivos. Os três
handshakes ignorados que ela listava como 1012, 951 e 1098 estavam em `:1007`,
`:951`, `:1099` naquela árvore; o par do Oracle (`:957`, `:954`, `:955`) também
andou. O §9 abaixo fecha os números de hoje.

---

## 9 — O corte do lado de lá: o servidor para junto com a espera (2026-12-01)

A §8 terminava com uma linha em «O que este degrau não mede»: *o backend que
sobrevive ao corte está medido, não corrigido*. Esta seção é a correção, e o
número dela. A pergunta que ficou em §8 — «quando a ferramenta devolve `pedido
cancelado`, o servidor parou?» — tinha duas respostas medidas (**não**, no
Postgres, por 7,59 s; **não**, no MySQL, por ~7,8 s) e uma mal interpretada (o
zero do SQL Server). As três foram recontadas aqui.

**O que entrou.** Um segundo empréstimo descendo com a conexão, ao lado da
`Parada`: `Corte` (`motor/mod.rs:161`) — um `Fn()` sem argumento e sem resultado.
Ele é disputado no `correndo_com_corte` (`:211`), que é o `select!` de
`correndo_com_parada` (`:195`) com um passo a mais no ramo que perde; os dois
motores que têm como falar a língua do servidor chamam-no (`postgres.rs:308`,
`mysql.rs:338` e mais quatro idas do MySQL), e os dois que não têm ficaram no
`correndo_com_parada` (`mssql.rs`, `mongo.rs`). Quem constrói a alça é o motor, na
abertura, porque é ele que conhece o protocolo: `corte_de` em `postgres.rs:246` e
`mysql.rs:276`.

**Postgres — o CancelRequest da especificação, não um SQL.** `tokio_postgres`
0.7.18 expõe `Client::cancel_token()` (linha 721 de `client.rs` `tokio-postgres-0.7.18`, no registro do cargo), e a alça que ela devolve
carrega o pid e a chave secreta que o servidor mandou no aperto de mão;
`cancel_query` abre um soquete novo e escreve o pacote. É literalmente o que
`pg_cancel_backend` faz por dentro, com uma vantagem que importou: não precisa de
credencial nem de ida ao catálogo, e não se confunde com a consulta que está
morrendo. A alternativa escrita em SQL (`select pg_cancel_backend(pid)`) precisaria
de uma segunda conexão viva e de um pid lido a mão — o que o `CancelToken` já traz.

**MySQL — o motorista não tem nada.** `mysql_async` 0.35.1 não tem API de
cancelamento; tem o identificador da conexão (`Conn::id()` do crate, lido na abertura), e a alça abre
uma conexão nova só para escrever `KILL QUERY <id>` com cinco segundos de teto. O
`KILL QUERY` derruba o statement e deixa a sessão de pé, que é o que se quer: a
conexão do turno já foi abandonada pelo cliente, mas o servidor para de trabalhar.

**SQL Server — nenhum, e a razão é um número.** `tiberius` 0.12.3 define
`AttentionSignal = 6` na linha 15 de `src/tds/codec/header.rs` de `tiberius-0.12.3`, no registro do cargo e não o escreve em lugar nenhum
do crate: não há como pedir. O que interrompe o `WAITFOR` dele é outra coisa, e ela
está medida abaixo.

**A ordem dentro do `select!` é o funcionamento.** O `corte()` acontece no corpo do
ramo da parada, **antes** do `bail!`, e o corpo do `select!` enviesado roda ainda
dentro do escopo em que o futuro da consulta pendente está vivo — o tokio só fecha
os perdedores quando o escopo do ramo vencedor termina. Isso não é preciosismo de
dicionário: nenhum motorista é obrigado a ter um soquete de pé no instante do
pedido (o do Postgres é aparte por construção, o do MySQL é uma ligação nova), mas
o futuro da consulta ainda está de pé e nada foi fechado por baixo dele.

**O medidor que faltava.** §8 contou idades do `query_start` e identificou a linha
pelo texto da consulta; as sondas novas contam pelo **pid**, o que exige ler o
servidor antes de a viagem começar. Entraram três peças em `vivo.rs`: `escalar`
(`:128`) — o primeiro valor de um SQL livre, lido como número **ou** como string
numérica, porque medido aqui o MySQL devolve `connection_id()` como `String("15")`;
`varrer` (`:154`) — a janela inteira amostrada, devolvendo as amostras, quantas
viu e **em quanto tempo viu o primeiro zero**; e `confira_chegou` (`:183`) — a
régua que exige o zero dentro de um segundo. A janela é de três segundos e o
`sleep` do servidor é de oito, então «ainda `1` na amostra zero» não é defeito — é
o preço de a viagem de cancelamento custar uma conexão no MySQL. O que seria
defeito é o zero nunca chegar, e é exatamente isso que o mutante mostra.

**A régua do varredor veio antes do corte.** Duas sondas de areia
(`o_varredor_ve_o_backend_do_postgres_dormindo`, `vivo.rs:615`;
`o_varredor_ve_a_conexao_do_mysql_dormindo`, `:690`) exigem que o backend dormindo
**apareça** `active` / `Query` em pelo menos três amostras e suma em pelo menos três
depois de acordar, numa janela de 6,13 s sobre um `pg_sleep(2)` de verdade. Sem
elas, o `< 1 s` das sondas de corte vale zero: `count(*)` devolve 0 tanto para
«o servidor parou» quanto para «o pid está errado».

**Verde medido (a sonda viva inteira, com as cinco sondas novas).**

```text
$ cd "C:/Aether AI/src-tauri" && source "../scratch/sonda_viva.sh" \
    && cargo test --lib bancos::motor::vivo -- --ignored --nocapture --test-threads=1
postgres varredor sobre o sono: ["0.01s→1", "0.26s→1", "0.52s→1", "0.77s→1", "1.03s→1", "1.28s→1", "1.54s→1", "1.79s→1", "2.05s→0", … "6.13s→0"]
mysql varredor sobre o sono:    ["0.00s→1", "0.25s→1", "0.51s→1", "0.76s→1", "1.01s→1", "1.26s→1", "1.51s→1", "1.77s→1", "2.02s→0", … "6.05s→0"]
postgres corte em voo: 213.2542ms -> pedido cancelado
postgres varredura depois do corte: ["0.01s→0", "0.26s→0", "0.52s→0", … "3.07s→0"]
postgres parou em 5.5922ms
mysql corte em voo: 214.6234ms -> pedido cancelado
mysql varredura depois do corte:    ["0.00s→1", "0.25s→0", "0.51s→0", … "3.03s→0"]
mysql parou em 254.6024ms
mssql corte em voo: 209.1569ms -> pedido cancelado
mssql com a conexão viva (spid 55): ["0.00s→1", "0.27s→1", "0.52s→1", "0.78s→1", "1.03s→1", "1.29s→1", "1.54s→1", "1.80s→1", "2.06s→1"]
mssql depois de fechar o soquete:   ["0.00s→0", "0.26s→0", "0.52s→0", "0.77s→0", "1.03s→0", "1.28s→0", "1.54s→0", "1.79s→0", "2.05s→0"]
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 922 filtered out; finished in 41.14s
```

Os dois números que a §7 e a §8 não podiam dar: **5,59 ms** entre a parada vencer e
o backend do Postgres deixar de existir em `pg_stat_activity`, e **254,60 ms** entre
a parada vencer e a linha sumir do `processlist` do MySQL. O do MySQL é maior pela
razão prevista — o `KILL QUERY` custa uma conexão nova e o Postgres não — e é
ainda assim 30× menor que o sono inteiro. A metade de cá não mudou: os cortes desta
corrida saíram em 202,98 / 207,04 / 213,25 / 213,54 / 214,62 ms, os mesmos ~210 ms
de §8, com os pares sem parada em 8,011 s e 8,002 s.

**Vermelho medido — o corte desligado, com servidor vivo.** A prova de que as duas
sondas acima não são decorativas é a §8 reescrita à mão: mesmo varredor, mesma
consulta, com o `if let Some(corte) = corte { corte(); }` apagado do
`correndo_com_corte` (`scratch/muta_corte_vivo.sh`):

```text
$ cargo test --lib -- --ignored --nocapture --test-threads=1 o_parar_manda
mysql corte em voo: 220.0836ms -> pedido cancelado
o cancelamento não chegou ao servidor nesta janela: ["0.00s→1", "0.25s→1", "0.51s→1", "0.76s→1", "1.01s→1", "1.26s→1", "1.51s→1", "1.77s→1", "2.02s→1", "2.27s→1", "2.52s→1", "2.78s→1", "3.03s→1"]
postgres corte em voo: 214.9307ms -> pedido cancelado
o cancelamento não chegou ao servidor nesta janela: ["0.00s→1", "0.26s→1", "0.51s→1", "0.77s→1", "1.02s→1", "1.28s→1", "1.53s→1", "1.79s→1", "2.04s→1", "2.30s→1", "2.55s→1", "2.81s→1", "3.06s→1"]
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 938 filtered out; finished in 6.59s
```

Treze amostras de treze, nos dois lados, com o trabalho vivo, enquanto a ferramenta
já tinha devolvido — e devolvido em 215 ms. É a tabela de §8 (7,59 s de `active`)
reproduzida como mutante. A árvore foi restaurada por cópia, `touch`-ada, e a suíte
offline voltou a **138 / 0 / 2,19 s** antes desta doc ser escrita; a agulha do
mutante foi conferida por contagem (`grep -c 'if let Some(corte)'` → 1).

**Vermelho medido (offline) — quatro mutantes, um por metade do fio.**

```text
$ cd "C:/Aether AI/src-tauri" && PYTHONIOENCODING=utf-8 python "../scratch/mutantes_corte.py"
M1 o corte nunca dispara: VERMELHO | test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 939 filtered out; finished in 0.01s
M2 o corte dispara tambem na viagem que venceu: VERMELHO | test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 939 filtered out; finished in 0.07s
M3 a espera descarta a alca: VERMELHO | test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 939 filtered out; finished in 0.00s
M4 a abertura nao guarda a alca: VERMELHO | test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 939 filtered out; finished in 0.00s
{"restaurado": ["1", "1"]}
```

Cada corrida é `cargo test --lib -- <um teste>`, então «1 failed, 939 filtered out» é
o teste nomeado caindo sozinho: M1 e M2 em
`bancos::motor::postgres::tests::a_viagem_cortada_pede_para_o_servidor_parar`, M3 e M4
em `…tests::a_conexao_constroi_a_alca_e_a_espera_a_usa`.

M1 desliga o degrau inteiro. M2 é o vizinho perigoso: um corte que dispara também na
viagem que **venceu** cancela a consulta que o modelo pediu — o teste conta quantas
vezes a alça chamou (`1` depois de um corte, `0` depois de uma viagem completa),
então ele pega os dois sentidos. M3 e M4 são o fio de trás para frente: a alça
construída e descartada na espera, e a espera lendo uma alça que a abertura nunca
guardou. Os dois últimos são gates textuais (`postgres.rs:1047`), e isso é dito
como o que é: eles prendem a estrutura, não o comportamento. M1 é o gate de
comportamento, e ele tem par vivo.

**A correção de §8: o zero do SQL Server era outra coisa.** §8 escreveu «não sei
dizer por quê» e a doc respondeu antes de saber. `o_que_derruba_o_waitfor_do_mssql_e_o_soquete_fechando`
(`vivo.rs:762`) roda as duas pontas na mesma corrida: com o motor **vivo** depois do
corte client-side, a sessão `55` aparece em `sys.dm_exec_requests` em **nove de nove
amostras** — o trabalho não parou, e a frase de §8 («em nenhuma das dez amostras
seguintes») não descreve o que este driver faz quando a conexão fica de pé. O zero
aparece no `drop` da conexão: **nove de nove** amostras `→0` depois de fechar o
soquete. É o canal fechando que interrompe o `WAITFOR`, e não um attention packet
que o tiberius nunca escreve. §8 fica como foi medida — a régua de 20 s de outro
terminal aparecia suspensa e a nossa não —, e a explicação que ela pedia é esta.

**Verde medido (a árvore de agora).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 138 passed; 0 failed; 22 ignored; 0 measured; 780 filtered out; finished in 2.17s
$ cargo test --lib
test result: ok. 910 passed; 0 failed; 30 ignored; 0 measured; 0 filtered out; finished in 7.91s
$ touch src/lib.rs && cargo check --all-targets                        → Checking aether, 0 linhas "warning", 16,25 s
$ touch src/lib.rs && cargo check --all-targets --features oracle-real  → Checking aether, 0 linhas "warning", 6,58 s
$ cd "C:/Aether AI" && npm run build → ✓ built in 740ms, chunk de entrada 77.87 kB (= 77.872 B) <= teto 160000 B
```

`bancos` foi de 136 a 138 (os dois gates offline do fio) e de 17 a 22 ignorados (as
cinco sondas vivas); o censo de `--lib` foi de 933 a **940 = 910 + 30**.

**O que este degrau não mede.**

- **Oracle continua sem servidor e sem alça.** O `oracledb` é síncrono, não há
  futuro a cortar nem `Corte` a construir; `a_parada_corta_a_leitura_na_linha_seguinte`
  (`oracle.rs:991`) segue `#[ignore]` atrás de `oracle-real`.
- **Mongo não tem primitiva de dormida ligada.** A sonda dele lê coleções e escreve
  (`vivo.rs`, as duas sondas `o_mongo_vivo_*`); não há um `sleep(8)` equivalente para
  interromper, então o `Mongo` ficou no `correndo_com_parada` sem medida do outro lado.
- **O corte é pedido, não confirmado.** Nenhum dos dois caminhos sabe se o servidor
  atendeu — a doc do `CancelToken` diz isso com todas as letras, e por isso o tipo é
  `Fn()`. O que se mede é o efeito na planilha do servidor, não o retorno do pedido.
- **Uma máquina, uma ponte de docker, `127.0.0.1`.** Latência real de rede não entrou.
- **Nenhuma tela.** Continua devendo a janela à tarefa #6, agora pela quinta roda.

**Pontos que mudaram de linha.** `motor/mod.rs` ganhou 65 linhas e dois itens — as
 deltas abaixo são a medida, todas conferidas na árvore desta doc: `Parada` saiu de
`:119` para `:133`, `PASSO_PARADA` de `:123` para `:137`, `ate_parada` de `:133` para
`:171`, `correndo_com_parada` de `:153` para `:195`, `conferir_parada` de `:172` para
`:236`, `abrir_para` de `:497` para `:562`, e a sonda viva de `:550` para `:615`. O que
desceu com eles: `Corte` em `:161` e `correndo_com_corte` em `:211`. Em `postgres.rs`,
`esperar_prazo` está em `:210`, `corte_de` em `:246`, a construção em `:297`, a espera
em `:308`, o par de testes offline em `:995` e `:1047`; em `mysql.rs`, `esperar_prazo`
`:248`, `corte_de` `:276`, construção `:323`; em `vivo.rs`, `escalar` `:128`, `varrer`
`:154`, `confira_chegou` `:183`, e as cinco sondas novas em `:615`, `:652`, `:690`,
`:723`, `:762`. Os três handshakes ignorados de §8 andaram com as rodas seguintes:
`com_a_flag_ligada_texto_puro_nunca_e_aceito` em `postgres.rs:1179`,
`um_servidor_auto_assinado_e_recusado_com_a_flag_ligada` em `mssql.rs:993`,
`tls_conferido_so_falha_com_servidor_verdadeiro` em `mongo.rs:1101`.

