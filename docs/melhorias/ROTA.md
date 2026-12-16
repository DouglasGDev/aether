# ROTA — o agente de fora respondendo pela placa (tarefas 14 a 18) e os dois braços (31)

Frente deflagrada pelo pedido do dono: «preciso uma rota que use o opencode tbm, se nao
tiver ele instala e roteia o local com o opencode tbm... bem completo de fato». O
referencial é a *ideia* do `nightly-labs/openbot` (vários bots, um dono por conversa), não
o código dele. A rota atravessa dois módulos novos: `src-tauri/src/ai/ponte.rs` (a placa
servindo para fora) e `src-tauri/src/ai/opencode.rs` (o processo de fora servindo a placa).

Nenhum crate novo: `tokio`, `reqwest`, `hyper` e `futures-util` já estavam no manifesto.

## 1. Os dois sentidos, e os dois segredos

```
tela → chat_send → Fonte::Opencode → Rota ──HTTP──▶ opencode serve ──HTTP──▶ Ponte ──▶ Engine ──▶ GPU
                                       (comandos do         (provedor           (OpenAI)
                                        agente)              "aether/local")
```

Duas portas, duas senhas, e nenhuma delas atravessa o IPC da tela:

| segredo | variável | de quem para quem | nunca vai para |
|---|---|---|---|
| senha do filho | `OPENCODE_SERVER_PASSWORD` (`opencode.rs:125`) | nós → `opencode serve` (basic auth dele) | log, `Servindo`, folha |
| sigilo da ponte | `AETHER_PONTE_TOKEN` (`ponte.rs:102`) | filho → ponte (Bearer) | arquivo de config, tela |

A config injetada (`VAR_CONFIG = OPENCODE_CONFIG_CONTENT`, `opencode.rs:124`) leva o
endereço da ponte e `{env:AETHER_PONTE_TOKEN}` no lugar da chave. O texto é provado por
`a_config_aponta_para_a_ponte_sem_levar_o_segredo_no_texto`, e o `#[ignore]` da sonda real
prova que o servidor resolve a variável ao responder `/config`. Nada é escrito na config do
usuário.

## 2. O ciclo de vida do filho

`Maquina` (`opencode.rs:2008`) mora no estado do aplicativo, não na tela: um `Child` precisa
de alguém que o espere, e a descoberta custa um processo por candidato.

- `descobrir` (`opencode.rs:381`) percorre os candidatos e para no primeiro que responde um
  número; o shim do `PATH` que responde erro não encerra a procura — o binário da
  plataforma vem logo abaixo.
- `Servidor::abrir` (`opencode.rs:1036`) escolhe porta livre, injeta config e senha, e chama
  `esperar` (20 s de prazo).
- `Servidor::vivo` (`opencode.rs:1129`) é a prova de vida: `try_wait` vê o processo que saiu,
  o pedido curto de `PRAZO_VIDA` (5 s, `opencode.rs:109`) vê o processo vivo que parou de
  responder. Os dois andam juntos porque cada um vê uma morte diferente.
- `Maquina::abrir` (`opencode.rs:2339`) revalida **sempre**: o slot preenchido não é prova
  de porta aberta. Morto, `conta_caida` (`opencode.rs:2421`) grava a linha `ok: false` e o
  filho é levantado de novo no mesmo turno.
- `rota_do_turno` (`commands.rs:2076`) chama `abrir` em todo turno pela rota, e não só
  quando falta servidor. É isso que torna a morte do filho recuperável em vez de beco.

`fecho` (`tokio::Mutex` em `Maquina`) segura a sequência inteira — olhar, provar, matar o
morto, levantar o novo. Sem ele, a janela aberta pela prova de vida faria um segundo pedido
ver o slot vazio e criar outro processo dono de uma porta que ninguém sabe onde está.

## 3. O eco do filho

O `stderr` do filho é tubado e bebido desde o nascimento (`regar`, `opencode.rs:1005`) até um
anel de 40 linhas (`LINHAS_DA_SAIDA`, `opencode.rs:120`) que pertence à **máquina**, não ao
servidor: a pergunta «por que caiu» chega depois de o filho sair, quando o slot já está
vazio. Ler não é opcional — tubo cheio trava o processo do outro lado.

Sai pela tela por `opencode_saida` (`commands.rs:801`) → `api.opencodeSaida()` → o bloco
`.server-eco` da linha da rota (`ServerDialog.tsx:771`), com o rótulo `opencode.eco`.

## 4. A tela diz quem responde

`Fonte::{Local, Remoto, Opencode}` é estado do núcleo, lido do `geracao.json` pela mesma
folha que mostra o modelo em memória: `ai_status.fonte` → `App.tsx` → a marca
`Servidores · ligada` no menu (`marcasMenu`), que sobrevive a fechar a folha porque a
escolha não é da janela. `fonte_escolher` (`commands.rs:949`) grava; `fonte_painel`
(`commands.rs:860`) entrega a linha da casa, a do `opencode` e cada cadastrado, menos o da
visão. O campo `responde` de cada linha (`provedores.rs:460`) fica reservado: hoje todas são
verdadeiras, e o turno abre o cliente remoto no topo, cobrando o erro ali (`commands.rs:2221`).

A folha do turno nomeia o **braço** que respondeu, não só o motor: `etiqueta_da_folha`
(`commands.rs:2165`) recebe o `Alvo` persistido quando a fonte é `Opencode` e escreve
`provedor/modelo` com o motivo `roteador.opencodeGratis`; braço `placa` e fonte sem rota
continuam mostrando o motor, este último com o motivo `roteador.fixado`. Sem isso a folha
anunciava `Ornith 1.5 9B Q4_K_M` num turno respondido por `openrouter/openrouter/auto` — o
que a rede provou ser mentira. `a_folha_nomeia_o_brasco_que_respondeu` cobre os três ramos.

## 5. O vermelho que a roda real achou

Quatro falhas que nenhum teste de mesa via, e que só a cadeia ligada mostrou:

1. **Slot defunto entregue como vivo.** Depois de o `opencode.exe` morrer no meio das
   voltas, `opencode_servindo` ainda anunciava a porta e o turno errava em
   `... /session`. É o que `vivo` + o `abrir` incondicional fecharam.
2. **Travação por reentrância.** `Ponte::abrir` (`ponte.rs:201`) devolvia `self.estado()`
   ainda segurando a guarda de `ativa` — a temporária de um `if let` vive até o fim do
   bloco, e `estado` pega essa mesma trava. Como `Mutex` padrão não é reentrante, a
   segunda publicação morria com a reserva do turno na mão: `chat_send` seguinte respondia
   «já há um turno em andamento» para sempre, e nada reiniciava o app sem intervenção.
   A guarda agora sai antes da chamada, e
   `a_ponte_ja_publicada_responde_em_vez_de_esperar_por_si_mesma` roda a ponte numa thread
   separada — dentro do mesmo futuro nenhum `timeout` dispara, porque o futuro travado no
   `Mutex` nunca devolve o controle.
3. **O turno media-se pelo relógio do controle.** A rota tinha um cliente `reqwest` só, com
   `timeout(20 s)` — e no reqwest 0.13 esse prazo cobre o corpo inteiro da resposta. Os dois
   pedidos que duram o turno são justamente os de corpo longo: o `POST /session/{id}/message`
   é síncrono (a cabeça da resposta só vem quando o turno acaba) e o `GET /event` é um SSE sem
   fim. A folha media, no mesmo dia, voltas pela ponte de 61 990 / 60 740 / 119 049 /
   63 725 ms. O que a pessoa via era a frase do reqwest, que é a mesma de uma conexão
   recusada: `error sending request for url (…/message)`.
4. **Silêncio era lido como morte — e fim de fluxo como resposta inteira.** Corrigir o prazo
   sem olhar isto trocaria um erro por outro: um turno vivo cortado pelo relógio, ou uma
   meia-resposta entregue como se fosse a resposta. §7 tem as medidas.

## 6. A roda real, medida (13/12/2026, RTX 9060 XT)

Cadeia `opencode → ponte → GPU` com `ornith-1.5-9b-Q4_K_M` e `fonte = opencode`, folha em
`acoes.sqlite`:

| seq | hora | linha | o que prova |
|---|---|---|---|
| 14 | 10:34:58 | `servidor ok=1` :59969 | filho levantado pela tela |
| 15 | 10:35:13 | `servidor ok=0` :59969 | morte detectada (`erros.opencodeCaiuFora`) |
| 16 | 10:35:15 | `servidor ok=1` :55697 | reerguido **dentro do mesmo turno**, 2 s depois |
| 17 | 10:35:28 | `completar ok=1` 11 056 ms | `mensagens: 2`, `ferramentas: 11` servidos pela placa |

O turno inteiro levou 17,9 s e respondeu certo. A roda anterior, com filho morto no slot,
não respondia nunca. A escolha voltou para `local` e nenhum processo ficou de pé.

## 7. O relógio do turno, medido no binário (13/12/2026)

A rota tem dois clientes `reqwest` e dois relógios (`Rota::com_prazos`, `opencode.rs:1509`):

- `controle` (`opencode.rs:1435`) — `PRAZO_SERVIDOR` de 20 s (`opencode.rs:102`). São os
  pedidos que têm de responder em segundos: abrir a sessão e recusar a permissão.
- `turno` (`opencode.rs:1442`) — **sem prazo total**, só `connect_timeout` de 10 s. São os dois
  pedidos cujo corpo é o turno. O que corta é o silêncio do fluxo
  (`SILENCIO_SEGUNDOS` = 120 s, o mesmo do provedor remoto, campo `silencio` em
  `opencode.rs:1446`), e o Parar é olhado dentro da espera (`aguardar`, `provedores.rs:876`),
  não só entre eventos.
- O que não muda a resposta que a pessoa lê tem prazo de cortesia: `PRAZO_CONTROLE` de 5 s
  (`opencode.rs:115`) para o `abortar` (`opencode.rs:1752`) e para a espera final pelo
  `POST /message` pendurado (`opencode.rs:1711`). Um filho travado não herda a janela da tela.

**O relógio do silêncio não é a autoridade.** Vencido, a rota pergunta ao filho —
`Rota::sessao_ocupada` (`opencode.rs:1772`) lê o mapa `sessão → estado` do
`GET /session/status`, e corta apenas quando o filho diz `idle`, quando a sessão não está no
mapa, ou quando ele próprio não responde. Ramo em `opencode.rs:1839`.

Medido nesta máquina contra o `opencode.exe` 1.19.6 de verdade, com um provedor
OpenAI-compatível de sonda que emudece antes de falar. O instrumento foi montado fora do
repositório; o que ficou dentro dele como prova repetível é o `#[ignore]`
`o_turno_real_sobrevive_ao_silencio_do_provedor`, que roda o binário da máquina:

| o que foi visto | valor |
|---|---|
| buraco no `/event` com o provedor calado 6 s | 6 030 ms entre pedaços |
| `/session/status` durante o buraco | `{"ses_…":{"type":"busy"}}` |
| `/session/status` antes da sessão e depois do turno | `{}` — sessão ociosa **sai** do mapa |
| `session.idle` no `/event` | 1 evento, ~12 ms antes de o `POST /message` resolver |
| o `/event` fechou sozinho? | não — fluxo seguiu aberto até o processo morrer |
| censo de tipos da volta | `message.part.delta` 2, `message.part.updated` 5, `session.status` 4, `session.idle` 1, `server.heartbeat` 1 — **nenhum** `session.next.*` |

As três regras que a tabela sustenta: o relógio sozinho cortaria um turno vivo (o buraco
medido é exatamente a calma do provedor, e pela ponte isso escala para os 119 s da folha);
sessão ausente do mapa é filho ocioso, não filho ocupado; e fim de fluxo sem `session.idle`
é queda — por isso `Chegada::Peca(None)` devolve `erros.opencodeCaiuFora` (`opencode.rs:1821`)
em vez de entregar meia resposta como se fosse inteira.

Provas, todas com mutação conferida (cada uma cai sozinha quando a regra correspondente é
invertida):

- `o_turno_da_rota_nao_obedece_ao_prazo_do_controle` (`opencode.rs:3566`) — controle de 300 ms,
  turno de 700 ms, resposta inteira.
- `o_turno_da_rota_le_os_deltas_e_para_na_sessao_ociosa` (`opencode.rs:3655`) — deltas chegam à
  tela e quem fecha é o evento.
- `o_filho_ocupado_passa_pelo_silencio_sem_ser_cortado` (`opencode.rs:3762`) — `busy` **e**
  `retry` atravessam três vencimentos do relógio sem um `/abort`.
- `o_silencio_do_filho_corta_o_turno_e_manda_abortar` (`opencode.rs:3687`) e
  `o_filho_que_nao_diz_o_estado_da_sessao_e_cortado` (`opencode.rs:3792`) — `idle` dito e mapa
  vazio cortam, e o `/abort` sai.
- `o_parar_e_visto_enquanto_o_filho_nao_manda_nada` (`opencode.rs:3725`) — o botão não espera o
  relógio.
- `o_fluxo_que_fecha_no_meio_nao_vira_meia_resposta` (`opencode.rs:3817`).
- `a_rota_nasce_com_o_silencio_do_remoto` (`opencode.rs:3589`).
- `o_turno_real_sobrevive_ao_silencio_do_provedor` (`opencode.rs:2853`, `#[ignore]`) — a cadeia
  contra o binário de 203 MB com o provedor calado **21 s**, de propósito acima dos 20 s do
  prazo antigo: abaixo disso o regresso passaria escondido. Rodada aqui: verde em 24,55 s.
  Devolver o `.timeout(PRAZO_SERVIDOR)` ao cliente do turno faz esta sonda morrer com a frase
  exata do dono — `o turno pedido ao opencode falhou: error sending request for url
  (http://127.0.0.1:…/session/ses_…/message)` — que é a prova de causa, não de coincidência.

## 8. O que ainda não é

O `opencode` real nunca escreveu nada no eco do filho vivo (0 linhas no teste com o binário
da máquina): o anel está provado com um filho próprio (`a_saida_do_filho_chega_ao_anel`), e
só ganha corpo quando o processo tem o que dizer. O braço `Remoto` continua sem servir — o
que falta nele é o template canônico de ChatML, não a porta.

A **conta de tokens** da rota não batia, e a volta medida acima é que mostrou: o parser
procurava `session.next.step.ended` (`FIM_DE_PASSO`, `opencode.rs:1229`) e o censo de uma volta
real não viu nenhum evento `session.next.*`. O efeito, nos dois braços: a folha lê
«0 tokens de saída», porque `generated_tokens` e `reused_tokens` saíam zerados da `Generation`
(`opencode.rs:1975-1978`), e só `prompt_tokens` tinha número — a estimativa local, que o `max`
da mesma linha mantém de pé.

**Fechado em 2026-12-15, com censo próprio.** Duas voltas contra um provedor de sonda
([`scratch/probe-tokens.mjs`](file:///C:/Aether%20AI/scratch/probe-tokens.mjs): um
OpenAI-compatível local que devolve `prompt_tokens: 4242` dos quais `cached_tokens: 1000`, e
`completion_tokens: 1717` dos quais `reasoning_tokens: 7`; logs em
[`scratch/probe-tokens.log`](file:///C:/Aether%20AI/scratch/probe-tokens.log) e
[`scratch/probe-cache.log`](file:///C:/Aether%20AI/scratch/probe-cache.log)). No `/event` do
1.19.6 não chegou **nenhum** `session.next.*`: chegaram treze tipos, e a rota lê três deles —
`message.part.delta` (2), `message.updated` (6) e `session.idle` (1). O servidor escreve a conta
do turno em `info.tokens` da mensagem do **assistente**, separada em metades que não são as da
folha: `input: 3242` (o que ele recalculou, sem o cache), `output: 1710` (sem o raciocínio),
`reasoning: 7`, `cache.read: 1000`, `total: 5959`.

A régua é `registrar_conta` (`opencode.rs:1341`), chamada dos dois ramos que podem trazer conta —
`FIM_DE_PASSO` (`:1264`) e `FIM_DE_MENSAGEM` (`:1268`) — e faz `entrada = input + cache.read`,
`saida = output + reasoning`, `em_cache = cache.read`, tudo por `max` e não por atribuição: o
1.19.6 manda o mesmo número duas vezes no fim da volta, e um evento atrasado com zero não pode
apagar a conta que já chegou. O ramo da mensagem tem uma régua de papel antes dos números
(`:1274`): só a mensagem do assistente conta, porque o `message.updated` do pedido não trouxe
campo `tokens` no censo e a régua não pode depender disso. A régua do passo fica de pé de
propósito — o `/doc` que o próprio binário serve (OpenAPI 3.1) lista `session.next.step.ended`
como nome válido, então uma versão que o emita encontra a régua pronta. O zero honesto de
`um_servidor_que_nao_contou_devolve_zero_e_nao_finge_medida` (`:3281`) continua sendo o que a
folha mostra quando o servidor não contou.

Quatro testes (`:3163`, `:3190`, `:3214`, `:3244`) e a bateria
[`scratch/mut-conta-de-token.sh`](file:///C:/Aether%20AI/scratch/mut-conta-de-token.sh): **sete
mutantes, sete vermelhos** ([`scratch/mut-conta-de-token.log`](file:///C:/Aether%20AI/scratch/mut-conta-de-token.log)),
com o `md5sum` do fonte igual ao do início (`b6e87988bd98e8d1d884ac9304f890ba`). O primeiro
mutante quase não entrou, e é a parte que a bateria guarda:
`a_conta_chega_na_mensagem_do_assistente` saiu **verde** com a constante trocada por
`"message.updated."`, porque o teste construía o evento citando a própria constante — mutar a
constante não mudava o que o teste mandava para a rota. Os testes de conta agora escrevem o nome
de fio à mão, que é o que o censo mediu. Na tela, o número que chega é o de
[`Conversation.tsx:387-401`](file:///C:/Aether%20AI/src/components/Conversation.tsx#L387): a
frase «N tokens» com `generatedTokens` e `promptTokens`, e o chip «M reaproveitados» só quando
`reusedTokens > 0` — antes desta passada o chip nunca apareceu: a única régua que escrevia
`em_cache` era a do fim do passo, e o censo não viu nenhum `session.next.*`.

## 9. Os dois braços, e o que a máquina faz sozinha (tarefa 31)

Pedido do dono: «validar se a máquina tem instalado, se não tem, fazer instalar... se não tá
rodando, iniciar o opencode de forma automática... só o instalar que tem que ter algum lugar
pro usuário instalar certinho, aí chamamos o melhor modelo opencode grátis». A rota hoje faz
todo o resto sozinha e mostra, na linha da própria rota, os dois braços entre os quais ele
quis escolher.

**Onde mora a escolha.** `Braco::{Placa, Gratis}` (`opencode.rs:606`) e o `Alvo`
(`opencode.rs:639`) que ele nomeia vivem em `<config>/opencode.json` (`ARQUIVO`,
`opencode.rs:597`) como `Preferencias` (`opencode.rs:682`): braço, `provedor/modelo` grátis e
o binário apontado. É arquivo separado do `visao.json`, que responde outra pergunta — *quem*
responde o turno (`Fonte`) — e os dois não se sobrescrevem. `carregar_preferencias`
(`opencode.rs:702`) trata ausente, ilegível e torto como o padrão da casa, que é a **placa**:
um JSON quebrado não manda tráfego para fora sozinho.

**Sem queda automática.** `Alvo::do_braco` (`opencode.rs:668`) devolve a recusa
(`erros.opencodeSemModeloGratis`) quando o braço é grátis e não há par resolvido — nunca o par
da placa. O caminho inverso também não existe: a única lista que a rota percorre sozinha é a
de candidatos da sonda, e ela inteira cabe dentro do braço grátis.

**A cadeia, num clique só.** `opencode_cadeia` (`commands.rs:696`) → `Maquina::erguer`
(`opencode.rs:2501`): descobrir → **levantar o filho** → e só no braço grátis ainda sem modelo
gravado, censo e sonda. A ordem é do filho primeiro porque uma sonda sem porta diria «nada
grátis» quando o que falta é um processo. O que volta é `Cadeia` (`opencode.rs:2569`) com
`falta_instalar` — a única palavra que ainda é da pessoa. O botão «Conferir rota»
(`ServerDialog.tsx:345`) roda a mesma cadeia; «Placa»/«Grátis» (`ServerDialog.tsx:782-797`)
gravam a escolha e conferem na mesma batida (`escolherBraco`, `ServerDialog.tsx:363`), porque o
clique em «grátis» tem de terminar com um modelo que respondeu, não com um botão escolhido.

**Instalar é o passo com cara.** `opencode_instalar` (`commands.rs:717`) → `instalar`
(`opencode.rs:540`) roda `npm install --prefix <local data>/opencode --no-audit --no-fund
opencode-ai` — no prefixo do aplicativo, não `--global`, e sem `--ignore-scripts` justamente
para o postinstall do pacote trazer o binário da plataforma. Ao lado dele existe o outro caminho
que o dono pediu: o campo «Caminho de um opencode já instalado» → `opencode_binario_apontar`
(`commands.rs:656`) → `apontar_binario` (`opencode.rs:2102`), que valida **por versão respondida**
(`ensaiar`), não por nome de arquivo, e desfaz com string vazia. É o que evita baixar 213 MB de
novo quando o executável já existe — medido aqui, o binário apontado
(`.../npm/node_modules/opencode-ai/node_modules/opencode-windows-x64/bin/opencode.exe`) venceu a
procura e a cadeia subiu sem instalar nada.

**O censo do melhor grátis.** `modelos_na_saida` (`opencode.rs:872`) recorta os blocos JSON da
saída de `opencode models --verbose`; `gratis_na_ordem` (`opencode.rs:905`) deixa só o que é
grátis **e** tem `toolcall` — um modelo sem ferramentas não serve ao laço — e ordena por
`altura` (`opencode.rs:900`): ativo antes de beta, depois a janela maior. Medido nesta máquina
em 13/12/2026: **439 modelos · 28 grátis · 24 com ferramentas** (438 `active`, 1 beta), topo
`openrouter/openrouter/auto` (contexto 2 000 000), e o censo levou 2,1 s para 564 131 bytes /
30 375 linhas, com o `PRAZO_CATALOGO` de 20 s (`opencode.rs:84`) de folga. Uma correção que a
medição fez: o comentário antigo dizia que o censo não toca a rede — **toca**. A janela do
processo do censo mostrou uma conexão `Established` para `104.18.11.66:443` durante o pedido, e
o texto em `opencode.rs:943` agora diz isso. É mais um motivo para o censo só rodar no braço
grátis, que já autorizou tráfego de fora.

**A sonda, que é um turno de verdade.** `Maquina::provar` (`opencode.rs:2165`) percorre no
máximo `SONDAS` = 3 (`opencode.rs:89`) candidatos — o gravado primeiro, mesmo fora do catálogo
de hoje (`candidatos_de_sonda`, `opencode.rs:2226`) — e para no primeiro que devolve texto,
gravando-o. Cada sonda é um pedido de fora, então o teto existe para um clique não virar uma
varredura. `PRAZO_SONDA` é 45 s (`opencode.rs:93`) e, vencido, a rota **levanta a bandeira e dá
mais `PRAZO_CONTROLE` ao fluxo** antes de desistir (`opencode.rs:2192-2200`): cortar o futuro na
hora deixaria o filho gerando uma sessão que ninguém mais espera. Quem não respondeu fica
listado na tela («Quem não respondeu», `ServerDialog.tsx:761-766`) com o motivo do lado.

**A morte da rota.** `provar` cria e larga uma `Rota` por candidato, e cada rota carrega um
`tokio::runtime::Runtime` — solto dentro de um pedido async, o tokio panicou no log do app vivo
com `Cannot drop a runtime in a context where blocking is not allowed`, e a thread pega é a do
aplicativo. O runtime vive agora num `Adeus` (`opencode.rs:1375`) que entrega o `drop` a uma
thread que não é de runtime nenhum, onde o tokio pode esperar os pedidos em voo acabarem. Prova:
`uma_rota_morre_sem_panicar_debaixo_de_outro_runtime` (`opencode.rs:4190`). Mutar o `Adeus` de
volta para um `drop(runtime)` no lugar do `spawn` reproduz a frase exata do pânico — é a prova de
causa, não de coincidência.

**A folha diz o braço** (`etiqueta_da_folha`, `commands.rs:2165`, §4): o `Opencode` respondendo
pela placa mostra o motor com «Opencode respondendo pela sua placa.», o braço grátis mostra
`provedor/modelo` com «Opencode respondendo pelo modelo grátis.».

Medido na janela viva, 13/12/2026, depois de reiniciar o aplicativo — a atribuição é da rede do
filho (`Get-NetTCPConnection -OwningProcess`), não da cara da tela, e o `ParentProcessId` do
`opencode.exe` em ambas as voltas era o `aether.exe`:

| braço | o que a folha nomeou | o que a rede mostrou |
|---|---|---|
| Grátis | `openrouter/openrouter/auto` · «Opencode respondendo pelo modelo grátis.» — `ROTAGRATIS2` devolvido em 26 s, 272 caracteres | 2 conexões `Established` para fora (104.18.3.115, 104.18.10.66) |
| Placa | `Ornith 1.5 9B Q4_K_M` · «Opencode respondendo pela sua placa.» | 3 conexões `Established` em `127.0.0.1` — o filho batendo na ponte |

A volta da placa é o rótulo e a rede, não a resposta inteira: o instrumento de 240 s
(`scratch/turno.mjs`, jogado pela CDP do WebView2) deixou a bolha em andamento — `12 tokens no
pedido`, `uso de ferramentas` já na folha e o filho com as três portas de casa abertas, então
ele estava gerando, só não fechou dentro da janela. A resposta completa pelo mesmo caminho está
medida no §6 (17,9 s, `opencode → ponte → GPU`).

Ficou gravado na máquina, ao fim da medição: `visao.json` com `ativo = "opencode"` (a rota que o
dono pediu, não o atalho de antes), `opencode.json` com `braco = placa` — a escolha de casa, que
não fala com fora —, o modelo grátis provado guardado para o próximo clique não re-sondar, e o
binário apontado. Nenhum filho ficou de pé e a ponte foi fechada; um clique em «Local» devolve o
turno ao motor de sempre.

## 10. O opencode sempre presente: achar onde estiver, instalar se faltar (2026-12-14)

Pedido do dono: «lembrando que tem que ter opencode, verificar se ta instalado em algum lugar se
não tiver, instala, enfim, userfriendly». Até aqui a §9 deixava instalar como botão dentro da
folha do servidor — decisão escrita como «um clique que baixa 213 MB sem a pessoa autorizar é
gambiarra». O dono autorizou: a rota agora instala sozinha, e a frase antiga foi trocada no código
(`Maquina::erguer`, `ServerDialog.tsx`, `opencode_cadeia`, `rota_do_turno`) em vez de ficar
mentindo ao lado da mudança.

**O que a máquina tinha, medido antes de mexer.** O `opencode` existia em dois lugares:
`%USERPROFILE%\.opencode\bin\opencode.exe` (instalador oficial, responde `1.14.48`) e o global do
npm em `%APPDATA%\npm` (o aninhado da plataforma responde `1.19.6`). O primeiro **não está no
`PATH`** do usuário, e o Aether só achava algum porque o caminho estava apontado à mão em
`opencode.json`. Uma máquina nova com o instalador oficial ficaria «ausente».

**Achar.** `casas_conhecidas` (`opencode.rs:280`) é uma lista fixa — instalador oficial
(`~/.opencode/bin`), bun, scoop, o global do npm (`%APPDATA%\npm`) e, fora do Windows,
`~/.local/bin`, `~/.npm-global/bin`, `/usr/local/bin`, `/opt/homebrew/bin` —, somada aos
candidatos depois do `PATH` (`:268`), com o mesmo quarteto de caminhos do pacote npm em cada uma.
Não é varredura: é onde os instaladores conhecidos escrevem.

**A versão é a medida, não a última.** `VERSAO = "1.19.6"` (`opencode.rs:71`). O GitHub já publica
uma linha `v2.5.1`; o `latest` do npm, lido em 2026-12-14, é `1.19.6`, a mesma em que a §7 mediu
as variáveis, o `serve` e a config injetada. O npm instala `opencode-ai@1.19.6`
(`argumentos_do_npm`, `:437`) — antes ia sem número e pegaria o que viesse.

**Instalar sem Node.** `instalar` tenta o npm primeiro (`:552`); sem Node, ou com o npm
recusando, baixa o release oficial `v1.19.6` (`url_do_release`, `:448`, nome do arquivo lido na API
do GitHub: `opencode-windows-x64.zip`, 81 943 749 B) e descompacta com o `tar.exe` do `System32`
(`tar_do_sistema`, `:457`) — o bsdtar do Windows abre zip, o `tar` do Git Bash não, por isso é
chamado pelo caminho. `baixar_release` (`:467`) deixa o binário em `<raiz>/bin`, o primeiro lugar que
a procura olha, e apaga o arquivo baixado no fim, dando certo ou não. Medido: o zip traz só
`opencode.exe` (213 026 184 B) na raiz.

**Garantir na abertura.** `Maquina::garantir` (`opencode.rs:2306`) procura e, sem um binário que
responda versão, instala; cada fase sai em `opencode-garantia` (`:2541`, `Garantia` em `:2546`).
`garantir_opencode` (`commands.rs:750`) segura a mesma trava do botão «Instalar» — dois npm na
mesma pasta brigam pelo `node_modules`. Quem chama é a tela, ao montar: `FaixaOpencode`
(`src/components/FaixaOpencode.tsx`, montada em `App.tsx:2383`), que escuta antes de pedir para
não perder a primeira fase. Achado de primeira, **a faixa não aparece**; instalando, mostra a
última linha do npm ou do download; instalado, diz a versão por 6 s; falhando, diz o motivo com
«Tentar de novo». O botão da folha do servidor continua como refazer à mão.

### 10.1 Provas

| teste | o que prova |
| --- | --- |
| `os_lugares_dos_instaladores_conhecidos_entram_na_procura` (`opencode.rs:2603`) | a lista e a fiação: `~/.opencode/bin/opencode.exe` real está em `candidatos` |
| `a_instalacao_pede_a_versao_medida_e_nao_a_ultima` (`:2623`) | `opencode-ai@1.19.6`, sem `--global`, e a URL `v1.19.6/opencode-windows-x64.zip` |
| `a_fase_da_garantia_tem_a_forma_que_a_tela_le` (`:2646`) | o JSON `{"fase":"pronto","versao",…}` que `FaixaOpencode` lê |
| `o_release_oficial_baixa_extrai_e_responde_a_versao` (`:2663`, `#[ignore]`, rede) | baixou, extraiu e a procura achou `1.19.6` em `<raiz>/bin`, sem o zip no disco — **passou em 4,69 s** com `--ignored` |

Mutações, cada uma aplicada (contagem 1 no grep) e revertida com md5 conferido: **M-O1** tirar
`casas_conhecidas` de `candidatos` → só o primeiro teste vermelho; **M-O2** `PACOTE` sem versão →
só o segundo; **M-O3** `tag = "etapa"` no lugar de `"fase"` → só o terceiro.

Gates: `cargo test --lib` → **1.438 passaram, 1 falhou, 35 ignorados**, 0 avisos; a falha é a
mesma de `IDE.md` §16.1 (`cabecalho`, o `gemma-4-12b-it-Q6_K.gguf` regravado no disco), sem
relação com esta passada. `npm run build` → entrada 119.004 B ≤ 160.000 B. i18n: 1.800 chaves em
cada língua, zero de um lado só, zero placeholders divergentes.

**Não medido.** A instalação pelo npm não foi refeita aqui (o `opencode` desta máquina já existe,
e a garantia o acha sem instalar); o `.tar.gz` do Linux e o zip do macOS não foram abertos —
o nome do arquivo veio da API do GitHub, a forma do conteúdo não. Uma versão **mais nova** que a
medida (a linha 2.x) é aceita como está: quem a instalou escolheu, e ela também não foi medida.

**A mais velha não passa.** A `1.14.48` de `~/.opencode/bin` responde versão, mas fala uma
superfície que a §7 não mediu. `garantir` compara número a número (`mais_velha`, `opencode.rs:431`;
a regra em `:2201`) e, achando só uma mais velha, instala a medida na pasta do aplicativo, que a
procura olha antes do `PATH` e das casas conhecidas. O binário **apontado à mão** fica de fora da
regra: ele vence a procura, e reinstalar por cima dele seria baixar a cada abertura algo que nunca
seria usado. Prova: `a_versao_mais_velha_que_a_medida_e_reconhecida` (`:2636`) — com `1.100.0`,
que só número a número fica depois de `1.19.6`; **M-O4** (comparar o texto em vez dos números)
avermelhou só ele, e foi revertida com md5 conferido.

## 11. Por que a rota ficou lenta, e a sessão que passa a durar (2026-12-14)

Pedido do dono: «revisa pq fica tão lento pra responder, antes não tinha isso». O que mudou não
foi o motor: desde 13/12 `visao.json` está com `ativo = "opencode"` (§9), então toda pergunta
passa pelo agente do `opencode` antes de chegar à placa.

**Medido no registro (`acoes.sqlite`, linhas `completar` da ponte; só números).** Os primeiros
pedidos de cada pergunta — **2 mensagens**, sistema e usuário — cresceram de 74 KB / 18.110
tokens (13/12 10:05, 11,3 s) para 217–268 KB / 54.657–64.756 tokens, 36 a 64 s cada. Às 14:17 de
hoje seis falharam em 0,1 s com 268.427 B: não cabiam na janela de 65.536. Na pergunta das 20:06, o
primeiro pedido levou 51,2 s (58.935 tokens), o segundo 44,4 s, e depois vieram **35 chamadas de
ferramenta seguidas** de ~3,5 s cada, com a entrada subindo de 59.250 a 64.668 tokens: três minutos
para uma pergunta.

**A causa, no código.** `Rota::gerar` mandava `prompt.texto` — o prompt que o laço do Aether
renderiza, com o prompt de sistema, as ferramentas do Aether e **a conversa inteira** — como uma
mensagem só, numa **sessão nova a cada pedido** (`POST /session`). O que crescia dia a dia era a
conversa: 400 mensagens. O `opencode` ainda soma o prompt e as 11 ferramentas dele, e a janela cheia
deixa o agente dele sem espaço para trabalhar.

**A correção.** Uma sessão do `opencode` por conversa do Aether, que dura entre os turnos:
`Continuidade` (`opencode.rs:1468`) e o mapa `Sessoes` (`:1459`, chave `url do filho|conversa`, na
`Maquina`), entregues por `rota_da_conversa` (`:2479`). Numa sessão conhecida e viva
(`sessao_existe`, `:1612`, um `GET /session/{id}` no cliente de controle) vai **só o pedido novo**,
com os blocos vivos colados (memória e IDE); numa sessão nova vai antes a abertura
(`sessao_da_conversa`, `:1623`). A abertura é montada em `continuidade_do_turno`
(`commands.rs:2100`): pastas, resumo e as últimas `TROCAS_NA_ABERTURA = 6` trocas (`:2095`), cada uma
cortada em 1.500 caracteres — o bastante para um filho recém-nascido não recomeçar do zero, sem
reenviar o histórico. Uma segunda volta no mesmo turno manda só o que o laço acrescentou. A sonda
(`provar`) não tem conversa e continua como era: sessão nova, prompt inteiro. O histórico da
sessão passa a ser do `opencode`, que o resume quando enche.

### 11.1 Provas

- `a_conversa_continua_a_mesma_sessao_e_manda_so_o_pedido_novo` (`opencode.rs:3599`), contra o
  filho falso, que agora guarda o corpo de cada `POST .../message`: duas perguntas, **um**
  `POST /session`; a primeira leva abertura e pedido, a segunda só o pedido; o texto renderizado
  inteiro não chega ao filho em nenhuma.
- `a_rota_recebe_o_pedido_e_so_as_ultimas_trocas_na_abertura` (`commands.rs:4258`): pedido com os
  blocos colados; abertura com pastas e resumo, sem o prompt de sistema, sem o pedido de agora, com
  6 trocas e a longa cortada.

Mutações, aplicadas (contagem 1) e revertidas com md5 conferido: **M-R1** esquecer a sessão
conhecida → só o primeiro vermelho; **M-R2** voltar a mandar `prompt.texto` → só o primeiro; **M-R3**
`TROCAS_NA_ABERTURA = 60` → só o segundo.

Gates: `cargo test --lib` → **1.442 passaram, 1 falhou, 35 ignorados**, 0 avisos (a falha é a do
`cabecalho`, `IDE.md` §16.1); `npm run build` → entrada 119.004 B; i18n 1.804 chaves em cada língua,
zero de um lado só, zero placeholders divergentes.

**Não medido.** Nenhuma pergunta real foi feita pela rota depois da correção — escreveria na
conversa dele. O piso esperado é o da primeira linha medida acima (18 mil tokens, 11 s, numa
sessão nova) e, nas perguntas seguintes, só o pedido novo sobre o prefixo da sessão; o número de
verdade é o próximo `completar` do registro. As 35 chamadas seguidas são do agente do `opencode`,
não do Aether: a janela cheia é a suspeita mais forte, mas isso só a próxima medição confirma.
`sessao_existe` não tem teste que a derrube (o filho falso responde 2xx a qualquer `GET`). Editar
ou apagar mensagens no Aether não reescreve a sessão do `opencode`.

### 11.2 O eco que a sessão nova herdou (2026-12-14, 21:22)

A primeira pergunta depois da correção mediu o que se esperava da velocidade — **1 pedido,
12.647 tokens de entrada, 7,1 s** (contra 58.935 tokens e 3 minutos às 20:06) — e voltou com 5
tokens que a guarda de eco recusou. A causa estava na abertura: as 6 últimas trocas desta conversa
são a cadeia contaminada do `ECO.md` §1 (índices 394–399: `ROTAGRATIS2`, `ROTAGRATIS3`,
`ROTAGRATIS4`), e a sessão nova as leu como exemplo.

Duas regras novas:

- A abertura não leva eco: uma resposta que é eco de outra anterior fica fora das trocas, pela
  mesma `session::eco` da guarda (`commands.rs:2124`; `eco` passou a `pub(crate)`). Os pedidos da
  pessoa ficam — o de trabalho dele («no k perdeu efeito…») é justamente o que a sessão precisa ler.
- Turno recusado esquece a sessão: o Aether não grava o eco, mas a sessão do `opencode` já o guardou
  como resposta dela, e a pergunta seguinte continuaria dali. Na falha de um turno pela rota,
  `esquecer_sessao` (`opencode.rs:2473`, chamado em `commands.rs:2636`) tira o vínculo daquela
  conversa em qualquer filho, e a próxima pergunta abre sessão nova, já com a abertura sem ecos.

Provas: `a_abertura_da_rota_nao_leva_a_cadeia_de_eco` (`commands.rs:4293`, com a cauda medida) e
`esquecer_a_sessao_tira_so_a_da_conversa` (`opencode.rs:3638`, a conversa `c10` vizinha de `c1`
fica). **M-E1** (o filtro devolvendo sempre `true`) e **M-E2** (`esquecer_sessao` sem efeito)
avermelharam cada um só o seu, e foram revertidas com md5 conferido. O teste do §11.1 usava
«resposta 0»…«resposta 19», que a regra calibrada chama de eco com razão (10 de 11 caracteres de
prefixo comum): os dados do teste foram trocados por respostas que não se repetem, e a regra ficou
como estava. A chamada de `esquecer_sessao` no turno não tem teste próprio — é fiação, e o que a
prova é a próxima pergunta dele pela rota.

## 12. A síntese do teto devolvia erro na cara de uma resposta pronta (2026-12-14)

O dono recebeu isto no chat, depois de um turno longo: **«o limite de ferramentas foi atingido,
mas não foi possível gerar uma síntese; nenhuma chamada adicional foi executada»**
(`erros.respostaFinalVazia`). A frase era verdadeira em cada palavra e inútil como resposta: as
voltas anteriores tinham acontecido, o trabalho estava feito, e a tela não dizia nada disso.

**O laço.** Ao bater o teto de rodadas, `run_turn` não errora na hora — ele vira para uma rodada de
síntese (`VereditoRodada::Teto`, `session.rs:1553`): `sintese_sem_ferramentas` (`:1186`) levanta a
mão, o `TurnConfig` da rodada vai com `tools: &[]` e a instrução `conversa.finalizacaoSemFerramentas`
entra no bloco de sistema (`:1199`). A ideia é certa: o modelo resume o que já está no histórico, sem
executar mais nada. O que acontecia é que um 9B que passou doze voltas abrindo chamada imita a
chamada outra vez — é o ritmo que a conversa inteira tem diante dele — e a regra era

```rust
if sintese_sem_ferramentas && !chamadas_detectadas.is_empty() { bail!(respostaFinalVazia) }
```

uma linha antes de olhar o que veio junto. Prosa boa na mesma resposta, jogada fora.

**A regra agora** (`:1426`–`:1445`), na ordem:

- **tem prosa** → a prosa é a resposta. A chamada imitada não executa: `calls` já nasce vazio na
  rodada de síntese (`:1445`), antes de qualquer veredito.
- **sem prosa, primeira vez** → uma retomada, com a instrução subida de tom
  (`conversa.finalizacaoSoEmProsa`, colada em `:1202`), guardada por `sintese_repedida` (`:1190`) —
  uma vez só, pelo mesmo motivo do `cabeceira_usada`: sem o bool o turno reinveste a instrução para
  sempre.
- **sem prosa na segunda vez também** → a frase antiga, que aí descreve o que houve.

O histórico recebe o texto limpo, não o bruto (`texto_historico`, `:1510`) — a chamada imitada
gravada seria exemplo novo para o turno seguinte, exatamente o erro que a guarda de eco combate no
§11.2. E a prosa da síntese passa a atravessar a mesma guarda de eco (`:1507`) que qualquer resposta:
se o resumo for quase igual a uma prosa que a conversa já tem, o turno errora como errorava antes com
`respostaEco` — escolha deliberada, porque gravar eco é o que trava a conversa de vez.

**Segundo defeito, mesma frase.** O `bail` de resposta vazia (`:1478`) era compartilhado com o turno
comum: um modelo que devolve a rodada em branco, sem chamar nada, ouvia «limite de ferramentas
atingido» — acusação falsa sobre o que houve. Agora a chave sai do contexto (`:1485`):
`erros.respostaFinalVazia` na síntese, `erros.respostaEmBranco` fora dela.

### 12.1 Provas

Três testes novos em `session.rs`, sobre o ajudante `ate_a_sintese` (`:3238`), que roda doze voltas
de `test__echo` distintas — o que corta é o teto, nunca a guarda de laço — e devolve prompts, chamadas
executadas, histórico e desfecho:

- `a_sintese_sem_prosa_tenta_de_novo_em_voz_alta_e_nao_executa` (`:3261`): 15 prompts, 12 execuções
  (a imitada não rodou), `TOOLS=[]` nas duas rodadas de síntese, a segunda carregando a instrução que
  subiu de tom, e o histórico sem `CALL_OPEN`.
- `a_sintese_com_prosa_devolve_a_prosa_e_para_ali` (`:3291`): prosa + chamada na mesma rodada → 14
  prompts só, sem retomada, mesma contagem de execuções.
- `a_rodada_em_branco_nao_culpa_o_limite_de_ferramentas` (`:3314`): zero chamadas, erro ==
  `erros.respostaEmBranco` e ≠ `erros.respostaFinalVazia`, histórico intacto em uma mensagem.

Mutações, cada uma aplicada literalmente, corrida e revertida com md5 conferido
(`f54ded019d842e08dd0ce3687d56127a`): **M-S1** volta o `bail!` cru → os dois testes de síntese
vermelhos; **M-S2** tira o `sintese_repedida = true` (retomada sem fim) → o teste da retomada cai por
falta de saída programada; **M-S3** não sobe o tom na retomada → vermelho na asserção «a retomada não
subiu o tom da instrução»; **M-S4** sempre `respostaFinalVazia` → o teste da rodada em branco vermelho
nas duas asserções de frase.

Suíte: `cargo test --lib` → **1.450 passaram, 1 falhou, 35 ignorados** (a falha é a do `cabecalho`
gguf, §16.1 do `IDE.md`), 0 avisos novos. i18n: **1.819** chaves em cada língua, zero de um lado só,
zero placeholders divergentes.

**Não medido.** Se o 9B do dono escreve prosa na retomada. A segunda instrução é uma chance, não uma
garantia: se ele ainda assim devolver só a chamada, a tela mostra o erro antigo — correto, mas o caso
para olhar de novo é esse, e a peça que falta seria a chamada sair do prompt em vez de só do
veredito.

## 13. Uma rodada em branco passou a ter cinco causas (2026-12-15)

O dono colou na tela «modelo devolveu a rodada sem texto nenhum e sem pedir ferramenta» junto de um
bloco de log do `llama.cpp` (`llama_graph_n_input_tensors`, `attn_inp_kq_mask [f16, ne = { 65536, 512, …}]`,
`sched_reserve: Vulkan0 compute buffer size = 581.02 MiB`, `graph: nodes = 1905`, `reserve took 59.59 ms`,
`set_adapters_lora`, `set_abort_callback: call`). São duas perguntas, e as duas foram medidas: a frase
mentia sobre o que houve, e o log é a placa conversando no carregamento.

### 13.1 As cinco histórias do `text.is_empty()`

Havia duas chaves para uma rodada sem resposta — a da síntese (§12.2) e a genérica — e a genérica
afirmava duas coisas que nem sempre eram verdade: que não havia texto (havia, mas invisível) e que não
havia pedido de ferramenta (havia, mas jogado fora). A guarda de saída escolhe entre cinco frases
(`session.rs:1485`–`:1495`), cada uma com um predicate próprio:

| # | predicate | linha | o que houve na placa | o remédio dito na tela |
| --- | --- | --- | --- | --- |
| 1 | `sintese_sem_ferramentas` | `:1486` | a rodada de síntese devolveu só a chamada imitada | §12 |
| 2 | `pensamento_sem_resposta(&raw, thinking, stop)` | `:946` | o teto acabou dentro de um pensamento **fechado**, sem sobrar prosa | subir «Tokens da resposta» ou desligar o raciocínio |
| 3 | `chamada_descartada(&answer)` | `:967` | abriu o marcador de chamada e nada do bloco virou execução | corpo que não coube, ou ferramenta que não está conectada |
| 4 | `rodada_sem_texto_visivel(&raw, gerados)` | `:978` | a placa contou tokens e a pessoa não recebeu **nenhum** | troque o arquivo/template, não o pedido |
| 5 | genérica | `:1494` | rodada em branco de verdade (EOS na primeira peça) | repetir o pedido ou trocar o modelo |

O que faz de cada linha uma medida, e não uma opinião:

- **2 e 3** vêm do parser. `extrair` marca o bloco não terminado como texto escondido **sem** devolver
  chamada (`chat.rs:347`), e `chamada_pendente` recusa retomar nome que não está conectado
  (`chat.rs:318`): o turno pediu, e a tela descreve como se não tivesse. O predicate 3 não pergunta *por
  que* nada rodou — corpo cortado e nome inventado têm o mesmo resultado na tela, e a frase nomeia as
  duas pontas em vez de escolher uma.
- **4** é o par da contagem: `generated_tokens` conta também o token especial (`engine.rs:913`), enquanto
  o `TextStream` visível pula os especiais (`engine.rs:213`) — só a vigia (`TextStream::bruto`) os vê.
  `erros.respostaSemTextoVisivel` carrega `{tokens}`: «a placa gerou 40 e você recebeu 0» é conferível.
- **5** só alcança `gerados == 0`.
- Não há asserção de **ordem** entre os ramos porque as formas se excluem: a 2 exige o texto depois do
  fecho do pensamento vazio, a 3 exige marcador de chamada nesse mesmo texto, e a 4 exige `raw` em
  branco. Uma prova de ordem seria uma asserção sobre código que não pode divergir.

A frase 4 obrigou a régua a parar de mentir: o `GeradorDeTeste` devolvia `generated_tokens: 1` até para
saída vazia — exatamente o caso que a frase nova distingue. O padrão passou a ser a conta honesta do
falso (`session.rs:2938`: texto que chegou à tela vale 1, vazio vale 0) e a fila `gerados` serve para o
teste mentir de propósito quando é disso que o laço precisa.

### 13.2 Provas

Unidade — `pensamento_que_gastou_o_teto_sem_resposta_tem_outro_motivo` (`:1770`, seis asserções, com
cauda de espaço e os negativos `Eos` e pensamento desligado), `rodada_so_com_marcadores_nao_e_o_mesmo_que_modelo_mudo`
(`:1796`), `a_chamada_que_nao_rodou_nao_e_rodada_em_branco` (`:1810`, sete asserções: corpo cortado com
nome conectado e com nome inventado, nome partido antes do `>`, JSON de ferramenta que não existe,
prosa, corda vazia e o marcador incompleto do fim da tela). Ponta a ponta, pelo cano `um_turno`
(`:3181`) — `a_rodada_em_branco_nao_culpa_o_limite_de_ferramentas` (`:3314`),
`a_rodada_so_com_marcadores_chega_com_numero` (`:3328`), `o_pensamento_que_gastou_o_teto_nao_e_modelo_mudo`
(`:3346`), `a_chamada_cortada_chega_com_a_frase_de_pedido_descartado` (`:3363`): cada um confere a frase
exata, a diferença contra a genérica, quantas chamadas rodaram e que nada foi gravado na conversa.

Mutações, cada uma aplicada literalmente no fonte, corrida contra o teste-vítima e revertida com md5
conferido no fim (`05c3fc3b3985dc2e70df12fadd463b15`):

| mutante | o que tira | vermelho medido |
| --- | --- | --- |
| M-B1 | o `gerados > 0` da conta de tokens invisíveis | `rodada_so_com_marcadores...` (`!rodada_sem_texto_visivel("", 0)`) e o E2E da rodada em branco |
| M-B2 | o `stop != MaxTokens` do pensamento | `pensamento_que_gastou_o_teto...` (`:1790`, caso `Eos`) |
| M-B3 | o ramo do pensamento na guarda | o E2E `o_pensamento_que_gastou_o_teto_nao_e_modelo_mudo` |
| M-B4 | o ramo dos tokens invisíveis | o E2E `a_rodada_so_com_marcadores_chega_com_numero` |
| M-B5 | o `trim()` depois do fecho do pensamento | `pensamento_que_gastou_o_teto...` (`:1777`, cauda de espaço) |
| M-B6 | o ramo da chamada descartada na guarda | o E2E `a_chamada_cortada_chega_com_a_frase_de_pedido_descartado` |
| M-B7 | o predicate da chamada sempre falso | a unidade `a_chamada_que_nao_rodou...` **e** o E2E da frase |
| M-B8 | exige só «sobrou texto» em vez do marcador de chamada | a unidade, na asserção da prosa |

Gates desta passada: `cargo test --lib` → **1.457 testes na suíte, 35 ignorados, zero avisos** em
11,34 s. A corrida paralela devolveu 1.456 verdes e um falso-vermelho que não é desta frente:
`mcp::execucao::o_parar_derruba_o_processo_do_comando` (`execucao.rs:998`) marcou «o comando sobreviveu
ao Parar». A régua do fixture é apertada contra a máquina: o `ping -n 2` que ele roda escreve a marca
cerca de 1,1 s depois do spawn, o cancelamento entra em 120 ms, e a derrubada da árvore
(`local/terminal.rs:70`, um `taskkill /T /F` síncrono) não coube nos ~900 ms que sobram quando
a máquina tem oito builds de mutação competindo. Isolado, verde em 3 corridas de 1,75 s. Nada aqui
mexe nele; o que fica medido é que o teste confunde «a árvore caiu tarde» com «não caiu», e abrir
isso é trabalho de outra passada.
Catálogo: **1.822** chaves em cada língua, `erros` de **442 → 446** (a do §12 e as três novas:
`respostaSoPensamento`, `respostaSemTextoVisivel`, `respostaChamadaDescartada`), com a varredura que
exige toda `tr("literal")` publicada nos dois idiomais verde.

### 13.3 O log colado, medido nos sondas

As linhas são o `sched_reserve` do carregamento, não o turno. Nos oito registros de sonda do mesmo
arquivo (`scratch/alojar_ornith*.txt`), de 32.768 a 262.144 de janela, o grafo é sempre
`nodes = 1905, splits = 2, input objects = 4, input tensors = 10` e a família
`... is used by node ...` tem **564** linhas em todos eles — o tamanho da janela não muda o tamanho do
grafo nem o volume da conversa. O custo é de uma vez só por carga:

| janela | `reserve took` | `Vulkan0 compute buffer` |
| --- | --- | --- |
| 32.768 | 50,55 ms | 549,02 MiB |
| 65.536 | 56,51 ms | 581,02 MiB |
| 131.072 | 88,71 ms | — |
| 262.144 | 665,98 ms | 773,02 MiB |

A conta que explica o crescimento está no próprio log: a máscara larga é `n_ctx × 512 × 2 B` — 32 MiB
em 32K, 64 MiB em 64K, 256 MiB em 262K — e os deltas medidos do *compute buffer* (581,02 − 549,02 = 32
MiB; 773,02 − 581,02 = 192 MiB) batem com os deltas dela (64 − 32 e 256 − 64) sem sobra. O `512` é o
`n_batch` da biblioteca, que o caminho do produto nunca mexe (`ffi.rs:703`–`:716`), e o produto usa
`Afinacao::nenhuma()`. Na mesma sonda de 64K: KV de 2.048 MiB, 34 de 34 camadas na placa, 7.602 MiB
livres dos 15.445 MiB. Nada ali diz respeito a uma rodada vazia nem a resposta lenta: é reserva de
buffer, uma vez por carga. O app não chama `llama_log_set` em lugar nenhum, então essa conversa inteira
sai no stderr do processo — quem a vê é quem roda pelo `start.bat`, não quem usa a janela.

### 13.4 A lentidão, medida no registro do app

Fechando a dívida do §11: no `acoes.sqlite` de `%LOCALAPPDATA%\ai.aether.core`, a ação `completar` (uma
volta de modelo) tem mediana de **3,4 s** em 418 registros, e o corpo dela melhorou depois de 867e900 —
p95 de 56.985 ms em 13/12 para 5.837 ms em 14/12. Todo o resto do registro fica abaixo de 1 s, com uma
exceção medida: um `escrever_arquivo` de 47 s. Ou seja, o turno lento é soma de voltas de modelo, não
de app.

**Não medido.** A rodada específica que ele perdeu: nada no registro guarda o motivo de parada de um
turno que falhou — `acoes` é de chamada de ferramenta e de conclusão (`registro.rs:624`–`:643`,
`ponte.rs:1240`–`:1278`), e a `Medicao` só é emitida no `Done`, nunca na saída de erro. As cinco frases
cobrem as formas que o fonte consegue distinguir; qual delas foi a daquele turno não tem como saber
depois. Se acontecer de novo, a tela agora diz qual história foi.

### 13.5 Dois vermelhos que a suíte devia

- **A ordem do lote paralelo** (`a_ordem_devolvida_e_a_pedida_mesmo_com_o_termino_invertido`,
  `session.rs:2378`) falhava às vezes com `["a","b","c"]` ou `["b","a","c"]`. A causa era da fixture, em
  dois degraus: ela incrementava o contador de concluídas **antes** de registrar onde terminou — então a
  thread de «a» podia ver o sinal de uma chamada que ainda não escreveu seu fim — e ordenava por
  `Instant`, que empata na resolução do relógio quando as três fecham no mesmo tique. O registro passou a
  ser por contador atômico e vem antes do aviso. Verde em 10 corridas isoladas e em 4 suítes completas
  paralelas.
- **A conta do GGUF em disco** (`o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo`,
  `cabecalho.rs:1219`) cobrava `inicio_dos_dados + Σ fichas == tamanho`, e o `gemma-4-12b-it-Q6_K.gguf`
  tem 1.344 B a mais que a soma: é o padding de `general.alignment` entre tensores, que o `llama.cpp`
  escreve e peso nenhum ocupa. A régua passou a fechar o arquivo pelo fim do último tensor
  (`máx(deslocamento + fichas)`) e a conferir que todo deslocamento é múltiplo do alinhamento — sem
  isso, fechar por acaso não provaria nada. Medido: 4 GGUF inteiros em disco, 1.344 B de padding no
  total, todos do gemma. Era a falha aberta em `IDE.md` §16.1; fecha aqui.

