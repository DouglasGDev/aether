# ROTA — o agente de fora respondendo pela placa (tarefas 14 a 18) e os dois braços (31)

Frente deflagrada pelo pedido do dono: «preciso uma rota que use o opencode tbm, se nao
tiver ele instala e roteia o local com o opencode tbm... bem completo de fato». O
referencial é a *ideia* do `nightly-labs/openbot` (vários bots, um dono por conversa), não
o código dele. A rota atravessa dois módulos novos: `src-tauri/src/ai/ponte.rs` (a placa
servindo para fora) e `src-tauri/src/ai/opencode.rs` (o processo de fora servindo a placa).

Nenhum crate novo: `tokio`, `reqwest`, `hyper` e `futures-util` já estavam no manifesto.

> **Re-derivado em 2026-12-19.** Cada `arquivo:NNN` desta folha foi re-aberto contra a árvore
> deste dia — inclusive os nus, os que só dizem `:NNN` e herdam o arquivo da frase, que o
> auditor não enxerga. O deslocamento não é um só: em `ai/opencode.rs` são +20 linhas até a
> região do `Rota`, +21 entre a sonda e o `esquecer_sessao`, +54 do bloco da ferramenta até o
> meio dos testes e +89 no fim do módulo de testes; em `ai/session.rs` são +12 na guarda de
> frases, +13/14 no bloco da síntese e +183 na bateria de turno; em `commands.rs`, +5 na
> abertura e +129 nos testes. Onde a folha apontava para uma linha que hoje pertence a outra
> função, o número mudou e a linha foi relida; os pares escritos `:X`→`:Y` são histórico
> declarado — dizem de onde um ponteiro saiu, não onde ele mora.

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

`Maquina` (`opencode.rs:2074`) mora no estado do aplicativo, não na tela: um `Child` precisa
de alguém que o espere, e a descoberta custa um processo por candidato.

- `descobrir` (`opencode.rs:381`) percorre os candidatos e para no primeiro que responde um
  número; o shim do `PATH` que responde erro não encerra a procura — o binário da
  plataforma vem logo abaixo.
- `Servidor::abrir` (`opencode.rs:1059`) escolhe porta livre, injeta config e senha, e chama
  `esperar` (20 s de prazo).
- `Servidor::vivo` (`opencode.rs:1152`) é a prova de vida: `try_wait` vê o processo que saiu,
  o pedido curto de `PRAZO_VIDA` (5 s, `opencode.rs:109`) vê o processo vivo que parou de
  responder. Os dois andam juntos porque cada um vê uma morte diferente.
- `Maquina::abrir` (`opencode.rs:2406`) revalida **sempre**: o slot preenchido não é prova
  de porta aberta. Morto, `conta_caida` (`opencode.rs:2488`) grava a linha `ok: false` e o
  filho é levantado de novo no mesmo turno.
- `rota_do_turno` (`commands.rs:2052`) chama `abrir` em todo turno pela rota, e não só
  quando falta servidor. É isso que torna a morte do filho recuperável em vez de beco.

`fecho` (`tokio::Mutex` em `Maquina`) segura a sequência inteira — olhar, provar, matar o
morto, levantar o novo. Sem ele, a janela aberta pela prova de vida faria um segundo pedido
ver o slot vazio e criar outro processo dono de uma porta que ninguém sabe onde está.

## 3. O eco do filho

Os dois tubos do filho são tubados e bebidos desde o nascimento (`regar`, `opencode.rs:1028`) até um
anel de 40 linhas (`LINHAS_DA_SAIDA`, `opencode.rs:120`) que pertence à **máquina**, não ao
servidor: a pergunta «por que caiu» chega depois de o filho sair, quando o slot já está
vazio. Ler não é opcional — tubo cheio trava o processo do outro lado.

Sai pela tela por `opencode_saida` (`commands.rs:773`) → `api.opencodeSaida()` → o bloco
`.server-eco` da linha da rota (`ServerDialog.tsx:797`), com o rótulo `opencode.eco`.

Medido no aplicativo real (CDP na janela, sem input sintético e sem captura): anel em **0** linhas
antes, `opencode_estado` → `pronto` com o 1.19.6, `opencode_abrir` → filho de pé em **1,7 s** na porta
60078 com o braço `gratis`, e o anel com **1** linha — `opencode server listening on http://127.0.0.1:60078`,
que é o banner do `stdout` e era exatamente o tubo tampado. A mesma linha lida no DOM sob o rótulo
«Saída do servidor». Um turno pela rota (`opencode_perguntar`) devolveu o texto pedido em **5,9 s** sem
acrescentar nada ao anel. Conferência de sigilo nas linhas do anel: **0** contendo o token da ponte
(comparado com `ponte_token`, nunca impresso), **0** com forma de sigilo (`[0-9a-f]{24,}` ou 32+ de
alfabeto base64) e **0** com `password`/`senha`/`Bearer`/`token` — a `senha` do filho e o token da ponte
entram por ambiente (`opencode.rs:1076`/`:1079`), não pela saída. As provas de mutação corridas:
trocar o `.stdout(Stdio::piped())` de volta por `null` no `Servidor::abrir` e commentar um dos dois
`regar` vestem de vermelho o guarda de fonte
(`o_filho_do_serve_deixa_os_dois_tubos_para_serem_lidos`, `opencode.rs:4627`); o teste de comportamento
(`os_dois_tubos_do_filho_chegam_ao_mesmo_anel`, `opencode.rs:4584`) prova o `regar` dos dois canos e fica
vermelho quando um deles deixa de ser bebido. Cada mutação foi desfeita com o arquivo byte-idêntico.

## 4. A tela diz quem responde

`Fonte::{Local, Remoto, Opencode}` é estado do núcleo, lido do `geracao.json` pela mesma
folha que mostra o modelo em memória: `ai_status.fonte` → `App.tsx` → a marca
`Servidores · ligada` no menu (`marcasMenu`), que sobrevive a fechar a folha porque a
escolha não é da janela. `fonte_escolher` (`commands.rs:935`) grava; `fonte_painel`
(`commands.rs:841`) entrega a linha da casa, a do `opencode` e cada cadastrado, menos o da
visão. O campo `responde` de cada linha (`provedores.rs:460`) fica reservado: hoje todas são
verdadeiras, e o turno abre o cliente remoto no topo, cobrando o erro ali (`commands.rs:2254`).

A folha do turno nomeia o **braço** que respondeu, não só o motor: `etiqueta_da_folha`
(`commands.rs:2141`) recebe o `Alvo` persistido quando a fonte é `Opencode` e escreve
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

A rota tem dois clientes `reqwest` e dois relógios (`Rota::com_prazos`, `opencode.rs:1555`):

- `controle` (`opencode.rs:1501`) — `PRAZO_SERVIDOR` de 20 s (`opencode.rs:102`). São os
  pedidos que têm de responder em segundos: abrir a sessão e recusar a permissão.
- `turno` (`opencode.rs:1488`) — **sem prazo total**, só `connect_timeout` de 10 s. São os dois
  pedidos cujo corpo é o turno. O que corta é o silêncio do fluxo
  (`SILENCIO_SEGUNDOS` = 120 s, o mesmo do provedor remoto, campo `silencio` em
  `opencode.rs:1492`), e o Parar é olhado dentro da espera (`aguardar`, `provedores.rs:876`),
  não só entre eventos.
- O que não muda a resposta que a pessoa lê tem prazo de cortesia: o `PRAZO_CONTROLE` de 5 s (`opencode.rs:115`)
  corta o `abortar` (`opencode.rs:1818`) e a espera pelo `envio` do `POST /message` pendurado (`opencode.rs:1777`).
  Um filho travado não herda a janela da tela.

**O relógio do silêncio não é a autoridade.** Vencido, a rota pergunta ao filho —
`Rota::sessao_ocupada` (`opencode.rs:1838`) lê o mapa `sessão → estado` do
`GET /session/status`, e corta apenas quando o filho diz `idle`, quando a sessão não está no
mapa, ou quando ele próprio não responde. Ramo em `opencode.rs:1885`.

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
é queda — por isso `Chegada::Peca(None)` devolve `erros.opencodeCaiuFora` (`opencode.rs:1887`)
em vez de entregar meia resposta como se fosse inteira.

Provas, todas com mutação conferida (cada uma cai sozinha quando a regra correspondente é
invertida):

- `o_turno_da_rota_nao_obedece_ao_prazo_do_controle` (`opencode.rs:3901`) — controle de 300 ms,
  turno de 700 ms, resposta inteira.
- `o_turno_da_rota_le_os_deltas_e_para_na_sessao_ociosa` (`opencode.rs:3990`) — deltas chegam à
  tela e quem fecha é o evento.
- `o_filho_ocupado_passa_pelo_silencio_sem_ser_cortado` (`opencode.rs:4097`) — `busy` **e**
  `retry` atravessam três vencimentos do relógio sem um `/abort`.
- `o_silencio_do_filho_corta_o_turno_e_manda_abortar` (`opencode.rs:4022`) e
  `o_filho_que_nao_diz_o_estado_da_sessao_e_cortado` (`opencode.rs:4127`) — `idle` dito e mapa
  vazio cortam, e o `/abort` sai.
- `o_parar_e_visto_enquanto_o_filho_nao_manda_nada` (`opencode.rs:4060`) — o botão não espera o
  relógio.
- `o_fluxo_que_fecha_no_meio_nao_vira_meia_resposta` (`opencode.rs:4152`).
- `a_rota_nasce_com_o_silencio_do_remoto` (`opencode.rs:3924`).
- `o_turno_real_sobrevive_ao_silencio_do_provedor` (`opencode.rs:3135`, `#[ignore]`) — a cadeia
  contra o binário de 203 MB com o provedor calado **21 s**, de propósito acima dos 20 s do
  prazo antigo: abaixo disso o regresso passaria escondido. Rodada aqui: verde em 24,55 s.
  Devolver o `.timeout(PRAZO_SERVIDOR)` ao cliente do turno faz esta sonda morrer com a frase
  exata do dono — `o turno pedido ao opencode falhou: error sending request for url
  (http://127.0.0.1:…/session/ses_…/message)` — que é a prova de causa, não de coincidência.

## 8. O que ainda não é

O `opencode` real escreve pouco no eco do filho vivo: medido na §3, o anel do vivo tem **1** linha — o
banner do `opencode serve` no `stdout` — e um turno pela rota não acrescenta nada. Antes da volta do
tubo essa contagem era **0**, e era isso que esta seção registrava. O anel está provado com um filho
próprio (`a_saida_do_filho_chega_ao_anel`, `opencode.rs:3291`), e só ganha corpo quando o processo tem
o que dizer. O braço `Remoto` continua sem servir — o que falta nele é o template canônico de ChatML,
não a porta.

A **conta de tokens** da rota não batia, e a volta medida acima é que mostrou: o parser
procurava `session.next.step.ended` (`FIM_DE_PASSO`, `opencode.rs:1252`) e o censo de uma volta
real não viu nenhum evento `session.next.*`. O efeito, nos dois braços: a folha lê
«0 tokens de saída», porque `generated_tokens` e `reused_tokens` saíam zerados da `Generation`
(`opencode.rs:2021-2024`), e só `prompt_tokens` tinha número — a estimativa local, que o `max`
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

A régua é `registrar_conta` (`opencode.rs:1407`), chamada dos dois ramos que podem trazer conta —
`FIM_DE_PASSO` (`:1252`) e `FIM_DE_MENSAGEM` (`:1253`) — e faz `entrada = input + cache.read`,
`saida = output + reasoning`, `em_cache = cache.read`, tudo por `max` e não por atribuição: o
1.19.6 manda o mesmo número duas vezes no fim da volta, e um evento atrasado com zero não pode
apagar a conta que já chegou. O ramo da mensagem tem uma régua de papel antes dos números
(`:1345`): só a mensagem do assistente conta, porque o `message.updated` do pedido não trouxe
campo `tokens` no censo e a régua não pode depender disso. A régua do passo fica de pé de
propósito — o `/doc` que o próprio binário serve (OpenAPI 3.1) lista `session.next.step.ended`
como nome válido, então uma versão que o emita encontra a régua pronta. O zero honesto de
`um_servidor_que_nao_contou_devolve_zero_e_nao_finge_medida` (`:3563`) continua sendo o que a
folha mostra quando o servidor não contou.

Quatro testes (`:3445`, `:3472`, `:3496`, `:3526`) e a bateria
[`scratch/mut-conta-de-token.sh`](file:///C:/Aether%20AI/scratch/mut-conta-de-token.sh): **sete
mutantes, sete vermelhos** ([`scratch/mut-conta-de-token.log`](file:///C:/Aether%20AI/scratch/mut-conta-de-token.log)),
com o `md5sum` do fonte igual ao do início (`b6e87988bd98e8d1d884ac9304f890ba`). O primeiro
mutante quase não entrou, e é a parte que a bateria guarda:
`a_conta_chega_na_mensagem_do_assistente` saiu **verde** com a constante trocada por
`"message.updated."`, porque o teste construía o evento citando a própria constante — mutar a
constante não mudava o que o teste mandava para a rota. Os testes de conta agora escrevem o nome
de fio à mão, que é o que o censo mediu. Na tela, o número que chega é o de
[`Conversation.tsx:419-433`](file:///C:/Aether%20AI/src/components/Conversation.tsx#L419): a
frase «N tokens» com `generatedTokens` e `promptTokens`, e o chip «M reaproveitados» só quando
`reusedTokens > 0` — antes desta passada o chip nunca apareceu: a única régua que escrevia
`em_cache` era a do fim do passo, e o censo não viu nenhum `session.next.*`.

## 9. Os dois braços, e o que a máquina faz sozinha (tarefa 31)

Pedido do dono: «validar se a máquina tem instalado, se não tem, fazer instalar... se não tá
rodando, iniciar o opencode de forma automática... só o instalar que tem que ter algum lugar
pro usuário instalar certinho, aí chamamos o melhor modelo opencode grátis». A rota hoje faz
todo o resto sozinha e mostra, na linha da própria rota, os dois braços entre os quais ele
quis escolher.

**Onde mora a escolha.** Os dois braços `Placa` e `Gratis` do `Braco` (`opencode.rs:606`) e o
`Alvo` (`opencode.rs:639`) que ele nomeia vivem como `Preferencias` (`opencode.rs:682`) no
arquivo `ARQUIVO` (`opencode.rs:597`), `<config>/opencode.json`: braço, `provedor/modelo` grátis e
o binário apontado. É arquivo separado do `visao.json`, que responde outra pergunta — *quem*
responde o turno (`Fonte`) — e os dois não se sobrescrevem. `carregar_preferencias`
(`opencode.rs:702`) trata ausente, ilegível e torto como o padrão da casa, que é a **placa**:
um JSON quebrado não manda tráfego para fora sozinho.

**Sem queda automática.** `Alvo::do_braco` (`opencode.rs:668`) devolve a recusa
(`erros.opencodeSemModeloGratis`) quando o braço é grátis e não há par resolvido — nunca o par
da placa. O caminho inverso também não existe: a única lista que a rota percorre sozinha é a
de candidatos da sonda, e ela inteira cabe dentro do braço grátis.

**A cadeia, num clique só.** `opencode_cadeia` (`commands.rs:668`) → `Maquina::erguer`
(`opencode.rs:2571`): descobrir → **levantar o filho** → e só no braço grátis ainda sem modelo
gravado, censo e sonda. A ordem é do filho primeiro porque uma sonda sem porta diria «nada
grátis» quando o que falta é um processo. O que volta é `Cadeia` (`opencode.rs:2615`) com
`falta_instalar` — a única palavra que ainda é da pessoa. O botão «Conferir rota»
(`ServerDialog.tsx:828`) roda a mesma cadeia; «Placa»/«Grátis» (`ServerDialog.tsx:808-822`)
gravam a escolha e conferem na mesma batida (`escolherBraco`, `ServerDialog.tsx:369`), porque o
clique em «grátis» tem de terminar com um modelo que respondeu, não com um botão escolhido.

**Instalar é o passo com cara.** `opencode_instalar` (`commands.rs:684`) → `instalar`
(`opencode.rs:540`) roda `npm install --prefix <local data>/opencode --no-audit --no-fund
opencode-ai` — no prefixo do aplicativo, não `--global`, e sem `--ignore-scripts` justamente
para o postinstall do pacote trazer o binário da plataforma. Ao lado dele existe o outro caminho
que o dono pediu: o campo «Caminho de um opencode já instalado» → `opencode_binario_apontar`
(`commands.rs:658`) → `apontar_binario` (`opencode.rs:2168`), que valida **por versão respondida**
(`ensaiar`), não por nome de arquivo, e desfaz com string vazia. É o que evita baixar 213 MB de
novo quando o executável já existe — medido aqui, o binário apontado
(`.../npm/node_modules/opencode-ai/node_modules/opencode-windows-x64/bin/opencode.exe`) venceu a
procura e a cadeia subiu sem instalar nada.

**O censo do melhor grátis.** `modelos_na_saida` (`opencode.rs:875`) recorta os blocos JSON da
saída de `opencode models --verbose`; `gratis_na_ordem` (`opencode.rs:908`) deixa só o que é
grátis **e** tem `toolcall` — um modelo sem ferramentas não serve ao laço — e ordena por
`altura` (`opencode.rs:903`): ativo antes de beta, depois a janela maior. Medido nesta máquina
em 13/12/2026: **439 modelos · 28 grátis · 24 com ferramentas** (438 `active`, 1 beta), topo
`openrouter/openrouter/auto` (contexto 2 000 000), e o censo levou 2,1 s para 564 131 bytes /
30 375 linhas, com o `PRAZO_CATALOGO` de 20 s (`opencode.rs:84`) de folga. Uma correção que a
medição fez: o comentário antigo dizia que o censo não toca a rede — **toca**. A janela do
processo do censo mostrou uma conexão `Established` para `104.18.11.66:443` durante o pedido, e
o texto em `opencode.rs:946` agora diz isso. É mais um motivo para o censo só rodar no braço
grátis, que já autorizou tráfego de fora.

**A sonda, que é um turno de verdade.** `Maquina::provar` (`opencode.rs:2232`) percorre no
máximo `SONDAS` = 3 (`opencode.rs:89`) candidatos — o gravado primeiro, mesmo fora do catálogo
de hoje (`candidatos_de_sonda`, `opencode.rs:2293`) — e para no primeiro que devolve texto,
gravando-o. Cada sonda é um pedido de fora, então o teto existe para um clique não virar uma
varredura. `PRAZO_SONDA` é 45 s (`opencode.rs:93`) e, vencido, a rota **levanta a bandeira e dá
mais `PRAZO_CONTROLE` ao fluxo** antes de desistir (`opencode.rs:2263-2268`): cortar o futuro na
hora deixaria o filho gerando uma sessão que ninguém mais espera. Quem não respondeu fica
listado na tela («Quem não respondeu», `ServerDialog.tsx:785-794`) com o motivo do lado.

**A morte da rota.** `provar` cria e larga uma `Rota` por candidato, e cada rota carrega um
`tokio::runtime::Runtime` — solto dentro de um pedido async, o tokio panicou no log do app vivo
com `Cannot drop a runtime in a context where blocking is not allowed`, e a thread pega é a do
aplicativo. O runtime vive agora num `Adeus` (`opencode.rs:1441`) que entrega o `drop` a uma
thread que não é de runtime nenhum, onde o tokio pode esperar os pedidos em voo acabarem. Prova:
`uma_rota_morre_sem_panicar_debaixo_de_outro_runtime` (`opencode.rs:4560`). Mutar o `Adeus` de
volta para um `drop(runtime)` no lugar do `spawn` reproduz a frase exata do pânico — é a prova de
causa, não de coincidência.

**A folha diz o braço** (`etiqueta_da_folha`, `commands.rs:2141`, §4): o `Opencode` respondendo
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
candidatos depois do `PATH` (`:269`), com o mesmo quarteto de caminhos do pacote npm em cada uma.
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

**Garantir na abertura.** `Maquina::garantir` (`opencode.rs:2373`) procura e, sem um binário que
responda versão, instala; cada fase sai em `opencode-garantia` (`:2633`, `Garantia` em `:2638`).
`garantir_opencode` (`commands.rs:722`) segura a mesma trava do botão «Instalar» — dois npm na
mesma pasta brigam pelo `node_modules`. Quem chama é a tela, ao montar: `FaixaOpencode`
(`src/components/FaixaOpencode.tsx`, montada em `App.tsx:2401`), que escuta antes de pedir para
não perder a primeira fase. Achado de primeira, **a faixa não aparece**; instalando, mostra a
última linha do npm ou do download; instalado, diz a versão por 6 s; falhando, diz o motivo com
«Tentar de novo». O botão da folha do servidor continua como refazer à mão.

### 10.1 Provas

| teste | o que prova |
| --- | --- |
| `os_lugares_dos_instaladores_conhecidos_entram_na_procura` (`opencode.rs:2885`) | a lista e a fiação: `~/.opencode/bin/opencode.exe` real está em `candidatos` |
| `a_instalacao_pede_a_versao_medida_e_nao_a_ultima` (`:2905`) | `opencode-ai@1.19.6`, sem `--global`, e a URL `v1.19.6/opencode-windows-x64.zip` |
| `a_fase_da_garantia_tem_a_forma_que_a_tela_le` (`:2928`) | o JSON `{"fase":"pronto","versao",…}` que `FaixaOpencode` lê |
| `o_release_oficial_baixa_extrai_e_responde_a_versao` (`:2945`, `#[ignore]`, rede) | baixou, extraiu e a procura achou `1.19.6` em `<raiz>/bin`, sem o zip no disco — **passou em 4,69 s** com `--ignored` |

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
a regra em `:2388`) e, achando só uma mais velha, instala a medida na pasta do aplicativo, que a
procura olha antes do `PATH` e das casas conhecidas. O binário **apontado à mão** fica de fora da
regra: ele vence a procura, e reinstalar por cima dele seria baixar a cada abertura algo que nunca
seria usado. Prova: `a_versao_mais_velha_que_a_medida_e_reconhecida` (`:2918`) — com `1.100.0`,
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
`Continuidade` (`opencode.rs:1534`) e o mapa `Sessoes` (`:1525`, chave `url do filho|conversa`, na
`Maquina`), entregues por `rota_da_conversa` (`:2546`). Numa sessão conhecida e viva
(`sessao_existe`, `:1678`, um `GET /session/{id}` no cliente de controle) vai **só o pedido novo**,
com os blocos vivos colados (memória e IDE); numa sessão nova vai antes a abertura
(`sessao_da_conversa`, `:1689`). A abertura é montada em `continuidade_do_turno`
(`commands.rs:2081`): pastas, resumo e as últimas `TROCAS_NA_ABERTURA = 6` trocas (`:2076`), cada uma
cortada em 1.500 caracteres — o bastante para um filho recém-nascido não recomeçar do zero, sem
reenviar o histórico. Uma segunda volta no mesmo turno manda só o que o laço acrescentou. A sonda
(`provar`) não tem conversa e continua como era: sessão nova, prompt inteiro. O histórico da
sessão passa a ser do `opencode`, que o resume quando enche.

### 11.1 Provas

- `a_conversa_continua_a_mesma_sessao_e_manda_so_o_pedido_novo` (`opencode.rs:3934`), contra o
  filho falso, que agora guarda o corpo de cada `POST .../message`: duas perguntas, **um**
  `POST /session`; a primeira leva abertura e pedido, a segunda só o pedido; o texto renderizado
  inteiro não chega ao filho em nenhuma.
- `a_rota_recebe_o_pedido_e_so_as_ultimas_trocas_na_abertura` (`commands.rs:4456`): pedido com os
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
  mesma `session::eco` da guarda (`commands.rs:2100`; `eco` passou a `pub(crate)`). Os pedidos da
  pessoa ficam — o de trabalho dele («no k perdeu efeito…») é justamente o que a sessão precisa ler.
- Turno recusado esquece a sessão: o Aether não grava o eco, mas a sessão do `opencode` já o guardou
  como resposta dela, e a pergunta seguinte continuaria dali. Na falha de um turno pela rota,
  `esquecer_sessao` (`opencode.rs:2540`, chamado em `commands.rs:2746`) tira o vínculo daquela
  conversa em qualquer filho, e a próxima pergunta abre sessão nova, já com a abertura sem ecos.

Provas: `a_abertura_da_rota_nao_leva_a_cadeia_de_eco` (`commands.rs:4491`, com a cauda medida) e
`esquecer_a_sessao_tira_so_a_da_conversa` (`opencode.rs:3973`, a conversa `c10` vizinha de `c1`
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
síntese (`VereditoRodada::Teto`, `session.rs:1738`): `sintese_sem_ferramentas` (`:1346`) levanta a
mão, o `TurnConfig` da rodada vai com `tools: &[]` e a instrução `conversa.finalizacaoSemFerramentas`
entra no bloco de sistema (`:1359`). A ideia é certa: o modelo resume o que já está no histórico, sem
executar mais nada. O que acontecia é que um 9B que passou doze voltas abrindo chamada imita a
chamada outra vez — é o ritmo que a conversa inteira tem diante dele — e a regra era

```rust
if sintese_sem_ferramentas && !chamadas_detectadas.is_empty() { bail!(respostaFinalVazia) }
```

uma linha antes de olhar o que veio junto. Prosa boa na mesma resposta, jogada fora.

**A regra agora** (`:1591`–`:1611`), na ordem:

- **tem prosa** → a prosa é a resposta. A chamada imitada não executa: `calls` já nasce vazio na
  rodada de síntese (`:1611`), antes de qualquer veredito.
- **sem prosa, primeira vez** → uma retomada, com a instrução subida de tom
  (`conversa.finalizacaoSoEmProsa`, colada em `:1362`), guardada por `sintese_repedida` (`:1350`) —
  uma vez só, pelo mesmo motivo do `cabeceira_usada`: sem o bool o turno reinveste a instrução para
  sempre.
- **sem prosa na segunda vez também** → a frase antiga, que aí descreve o que houve.

O histórico recebe o texto limpo, não o bruto (`texto_historico`, `:1676`) — a chamada imitada
gravada seria exemplo novo para o turno seguinte, exatamente o erro que a guarda de eco combate no
§11.2. E a prosa da síntese passa a atravessar a mesma guarda de eco (`:1673`) que qualquer resposta:
se o resumo for quase igual a uma prosa que a conversa já tem, o turno errora como errorava antes com
`respostaEco` — escolha deliberada, porque gravar eco é o que trava a conversa de vez.

**Segundo defeito, mesma frase.** O `bail` de resposta vazia (`:1663`) era compartilhado com o turno
comum: um modelo que devolve a rodada em branco, sem chamar nada, ouvia «limite de ferramentas
atingido» — acusação falsa sobre o que houve. Agora a chave sai do contexto (`:1651`):
`erros.respostaFinalVazia` na síntese, `erros.respostaEmBranco` fora dela.

### 12.1 Provas

Três testes novos em `session.rs`, sobre o ajudante `ate_a_sintese` (`:3506`), que roda doze voltas
de `test__echo` distintas — o que corta é o teto, nunca a guarda de laço — e devolve prompts, chamadas
executadas, histórico e desfecho:

- `a_sintese_sem_prosa_tenta_de_novo_em_voz_alta_e_nao_executa` (`:3881`): 15 prompts, 12 execuções
  (a imitada não rodou), `TOOLS=[]` nas duas rodadas de síntese, a segunda carregando a instrução que
  subiu de tom, e o histórico sem `CALL_OPEN`.
- `a_sintese_com_prosa_devolve_a_prosa_e_para_ali` (`:3911`): prosa + chamada na mesma rodada → 14
  prompts só, sem retomada, mesma contagem de execuções.
- `a_rodada_em_branco_nao_culpa_o_limite_de_ferramentas` (`:3934`): zero chamadas, erro ==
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
(`session.rs:1651`–`:1661`), cada uma com um predicate próprio:

| # | predicate | linha | o que houve na placa | o remédio dito na tela |
| --- | --- | --- | --- | --- |
| 1 | `sintese_sem_ferramentas` | `:1651` | a rodada de síntese devolveu só a chamada imitada | §12 |
| 2 | `pensamento_sem_resposta(&raw, thinking, stop)` | `:1039` | o teto acabou dentro de um pensamento **fechado**, sem sobrar prosa | subir «Tokens da resposta» ou desligar o raciocínio |
| 3 | `chamada_descartada(&answer)` | `:1057` | abriu o marcador de chamada e nada do bloco virou execução | corpo que não coube, ou ferramenta que não está conectada |
| 4 | `rodada_sem_texto_visivel(&raw, gerados)` | `:1071` | a placa contou tokens e a pessoa não recebeu **nenhum** | troque o arquivo/template, não o pedido |
| 5 | genérica | `:1659` | rodada em branco de verdade (EOS na primeira peça) | repetir o pedido ou trocar o modelo |

O que faz de cada linha uma medida, e não uma opinião:

- **2 e 3** vêm do parser. `extrair` marca o bloco não terminado como texto escondido **sem** devolver
  chamada (`chat.rs:347`), e `chamada_pendente` recusa retomar nome que não está conectado
  (`chat.rs:318`): o turno pediu, e a tela descreve como se não tivesse. O predicate 3 não pergunta *por
  que* nada rodou — corpo cortado e nome inventado têm o mesmo resultado na tela, e a frase nomeia as
  duas pontas em vez de escolher uma.
- **4** é o par da contagem: `generated_tokens` conta também o token especial (`engine.rs:960`), enquanto
  o `TextStream` visível pula os especiais (`engine.rs:213`) — só a vigia (`TextStream::bruto`) os vê.
  `erros.respostaSemTextoVisivel` carrega `{tokens}`: «a placa gerou 40 e você recebeu 0» é conferível.
- **5** só alcança `gerados == 0`.
- Não há asserção de **ordem** entre os ramos porque as formas se excluem: a 2 exige o texto depois do
  fecho do pensamento vazio, a 3 exige marcador de chamada nesse mesmo texto, e a 4 exige `raw` em
  branco. Uma prova de ordem seria uma asserção sobre código que não pode divergir.

A frase 4 obrigou a régua a parar de mentir: o `GeradorDeTeste` devolvia `generated_tokens: 1` até para
saída vazia — exatamente o caso que a frase nova distingue. O padrão passou a ser a conta honesta do
falso (`session.rs:3135`: texto que chegou à tela vale 1, vazio vale 0) e a fila `gerados` serve para o
teste mentir de propósito quando é disso que o laço precisa.

### 13.2 Provas

Unidade — `pensamento_que_gastou_o_teto_sem_resposta_tem_outro_motivo` (`:1980`, seis asserções, com
cauda de espaço e os negativos `Eos` e pensamento desligado), `rodada_so_com_marcadores_nao_e_o_mesmo_que_modelo_mudo`
(`:2006`), `a_chamada_que_nao_rodou_nao_e_rodada_em_branco` (`:2020`, sete asserções: corpo cortado com
nome conectado e com nome inventado, nome partido antes do `>`, JSON de ferramenta que não existe,
prosa, corda vazia e o marcador incompleto do fim da tela). Ponta a ponta, pelo cano `um_turno`
(`:3419`) — `a_rodada_em_branco_nao_culpa_o_limite_de_ferramentas` (`:3934`),
`a_rodada_so_com_marcadores_chega_com_numero` (`:3948`), `o_pensamento_que_gastou_o_teto_nao_e_modelo_mudo`
(`:3966`), `a_chamada_cortada_chega_com_a_frase_de_pedido_descartado` (`:3983`): cada um confere a frase
exata, a diferença contra a genérica, quantas chamadas rodaram e que nada foi gravado na conversa.

Mutações, cada uma aplicada literalmente no fonte, corrida contra o teste-vítima e revertida com md5
conferido no fim (`05c3fc3b3985dc2e70df12fadd463b15`):

| mutante | o que tira | vermelho medido |
| --- | --- | --- |
| M-B1 | o `gerados > 0` da conta de tokens invisíveis | `rodada_so_com_marcadores...` (`!rodada_sem_texto_visivel("", 0)`) e o E2E da rodada em branco |
| M-B2 | o `stop != MaxTokens` do pensamento | `pensamento_que_gastou_o_teto...` (`session.rs:1980`, caso `Eos` no ramo `:1040`) |
| M-B3 | o ramo do pensamento na guarda | o E2E `o_pensamento_que_gastou_o_teto_nao_e_modelo_mudo` |
| M-B4 | o ramo dos tokens invisíveis | o E2E `a_rodada_so_com_marcadores_chega_com_numero` |
| M-B5 | o `trim()` depois do fecho do pensamento | `pensamento_que_gastou_o_teto...` (`session.rs:1980`, cauda de espaço no ramo `:1044`) |
| M-B6 | o ramo da chamada descartada na guarda | o E2E `a_chamada_cortada_chega_com_a_frase_de_pedido_descartado` |
| M-B7 | o predicate da chamada sempre falso | a unidade `a_chamada_que_nao_rodou...` **e** o E2E da frase |
| M-B8 | exige só «sobrou texto» em vez do marcador de chamada | a unidade, na asserção da prosa |

Gates desta passada: `cargo test --lib` → **1.457 testes na suíte, 35 ignorados, zero avisos** em
11,34 s. A corrida paralela devolveu 1.456 verdes e um vermelho que não era desta frente:
`mcp::execucao::o_parar_derruba_o_processo_do_comando` (`execucao.rs:1628`) marcou «o comando sobreviveu
ao Parar». A culpa medida depois não foi a máquina: o `ping -n 2` do fixture ia com `>nul`, e `ping` de
loopback com `>nul` leva ~0,13 s no tubo (medido cru, `cmd /C`) contra ~1,1 s sem ele — a marca nascia
antes dos 120 ms da parada, então o verde dependia de o `spawn_blocking` atrasar. O
`taskkill /T /F` estava certo **naquele dia**: a leitura décima segunda de `MCP.md` mediu a mesma
ferramenta abortando com código 255 no primeiro processo que não derrubou e deixando o neto vivo, e o
corte passou a ser job object (`local/terminal.rs:187-190`). O teste foi refeito naquela passada: dois andares
de `cmd`, o Parar só depois de `nasceu.txt` e `dentro.txt`, vermelho garantido ao cortar só o pai ou ao
ignorar a parada, e 1.493 verdes na suíte cheia em duas corridas seguidas.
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
`n_batch` da biblioteca, que o caminho do produto nunca mexe (`src-tauri/src/ai/ggml/ffi.rs:704-725`), e o produto usa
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
turno que falhou — `acoes` é de chamada de ferramenta e de conclusão (`src-tauri/src/registro.rs:629`–`:648`,
`ponte.rs:1240`–`:1278`), e a `Medicao` só é emitida no `Done`, nunca na saída de erro. As cinco frases
cobrem as formas que o fonte consegue distinguir; qual delas foi a daquele turno não tem como saber
depois. Se acontecer de novo, a tela agora diz qual história foi.

### 13.5 Dois vermelhos que a suíte devia

- **A ordem do lote paralelo** (`a_ordem_devolvida_e_a_pedida_mesmo_com_o_termino_invertido`,
  `session.rs:2575`) falhava às vezes com `["a","b","c"]` ou `["b","a","c"]`. A causa era da fixture, em
  dois degraus: ela incrementava o contador de concluídas **antes** de registrar onde terminou — então a
  thread de «a» podia ver o sinal de uma chamada que ainda não escreveu seu fim — e ordenava por
  `Instant`, que empata na resolução do relógio quando as três fecham no mesmo tique. O registro passou a
  ser por contador atômico e vem antes do aviso. Verde em 10 corridas isoladas e em 4 suítes completas
  paralelas.
- **A conta do GGUF em disco**: o teste
  `o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo` (`cabecalho.rs:1219`) cobrava a
  equação `inicio_dos_dados + Σ fichas == tamanho`, e o `gemma-4-12b-it-Q6_K.gguf`
  tem 1.344 B a mais que a soma: é o padding de `general.alignment` entre tensores, que o `llama.cpp`
  escreve e peso nenhum ocupa. A régua passou a fechar o arquivo pelo fim do último tensor
  (`máx(deslocamento + fichas)`) e a conferir que todo deslocamento é múltiplo do alinhamento — sem
  isso, fechar por acaso não provaria nada. Medido: 4 GGUF inteiros em disco, 1.344 B de padding no
  total, todos do gemma. Era a falha aberta em `IDE.md` §16.1; fecha aqui.



## 14. O turno atolado pede leitura a uma segunda cabeça, e a folha mostra o que ela respondeu (2026-12-16)

A §9 fechava com «sem queda automática»: o **alvo** da rota não cai sozinho para outro modelo.
Continua verdade. O que mudou é o **turno** — quando a fonte que responde atola, o laço pede um
parecer a uma cabeça diferente, uma vez só, e trabalha com o que vier.

### 14.1 Onde mora cada parte

O laço não conhece as fontes, sabe só que esbarrou (`session.rs:1232`, o parâmetro `escalar`). Quem sabe o que existe
nesta máquina é o closure `escalar` (`commands.rs:2652`), injetado como parâmetro de `run_turn`
(`session.rs:1287`). A contabilidade cabe numa função: `pedir_fora` (`session.rs:1227`) recusa se já
há parecer na mesa ou se a reserva já foi pedida (`:1235`), **incrementa `pedidas` antes de a
resposta chegar** (`:1238`) — por isso uma reserva que demora não vira duas reservas — e emite o
cartão nos três desfechos: parecer (`:1252`), parecer vazio (`:1255`), reserva muda (`:1262`). Junto
com o parecer, a fila e a escada zeram (`:1248-1249`): medir escada velha contra uma resposta que
acabou de chegar acusaria de atolar um turno que tem novidade.

Duas assinaturas de atolar, e só estas:

- **Repetição** — a mesma chamada pedida de novo (`session.rs:508-512`), cobrada uma volta antes do
  corte (`:1725`).
- **Escada** — `FALHAS_SEGUIDAS_TETO = 3` chamadas consecutivas que não rodaram (`:418`, o ramo
  `:1833`). Um sucesso no meio zera a escada (`um_sucesso_no_meio_nao_deixa_a_escada_fechar`, `:3720`).

`VereditoRodada::Teto` (acabaram as rodadas) **não** dispara escalada de propósito: a síntese do teto
já é o caminho dele, e a §12 mostrou o que acontece quando duas regras assim se confundem. Recusa de
aprovação conta como «não rodou» — é justamente o beco que a reserva existe para ver — mas o corte
por Parar não conta.

O parecer entra no `objetivo` das rodadas seguintes (`session.rs:1371-1376`) e **nunca** vira linha da
conversa; a guarda `historia.iter().all(|m| !m.content.contains("PARECER-EXTERNO"))` (`:3575`) é o que
impede a ajuda de fora de sequestrar o histórico persistido.

### 14.2 De onde veio o teto de 3, re-medido na folha viva

O comentário antigo dizia «436 linhas com turno, mediana 9,5 chamadas por turno, um turno empilhou
seis falhas consecutivas». Refiz a conta hoje na base do dono (`%LOCALAPPDATA%\ai.aether.core\acoes.sqlite`,
aberta somente-leitura) e **nenhum dos três números se reproduz** como afirmação sobre a escada:

- 587 linhas, 511 com turno, **7 valores distintos de turno**. `turno` não é identidade de volta — é
  contador por conversa, e as duas voltas de hoje ambas carregam `turno = 4`, a 19 minutos de distância
  (20:12 e 20:31), com linhas de `turno = NULL` no meio. Agrupar por `turno` sozinho soma conversas
  diferentes: o grupo maior sai com 325 linhas, o que não é «um turno».
- Veredictos: `aprovada` 493, `permitida` 81, `negada-modo` 7, `negada-card` 6. A fila mais longa de
  recusas de card em toda a folha é **3**, e ocorre exatamente duas vezes — `seq` 575-577
  (20:12:12→20:12:16) e `seq` 581-583 (20:31:25→20:31:29), cada uma seguida ~3 s depois por
  `publicar` + `servidor` com `turno = NULL`, que é o cartão indo à tela. São as duas voltas deste
  trabalho: o cartão vermelho e o verde.
- Os «6 consecutivos» existem, mas noutro eixo: são linhas com `ok = 0` no mesmo grupo, e `ok = 0`
  misturar chamada que **rodou e errou** com chamada que não rodou. A escada conta a segunda, porque a
  primeira fez efeito e mudou o estado — erro com novidade é progresso, não parede.

Achei de propósito uma segunda divergência ao mexer aí: `negada-modo` sai com `ok = 1`
(`opencode.rs:1950`, a rota gravando a própria recusa de permissão) enquanto `negada-card` sai com
`ok = 0` (`mcp/execucao.rs:358`). Duas portas, dois sentidos para a mesma coluna. Não é defeito de
registro — é motivo para nunca calibrar a escada por `ok`.

**Correção aplicada no comentário** (`session.rs:412-418`), não no número: o teto continua 3, agora
justificado pela única coisa que a folha mostra — três recusas de card em fila é o teto já observado,
duas vezes, e nada passa disso.

### 14.3 O cartão vermelho: a reserva existia e a causa não

Volta viva com a arena (`scratch/cdp-escalada-arena.mjs`): a placa pediu `computador__mover` três
vezes e a regente negou as três — o desenho funcionando. O cartão saiu, primeira escalada já vista na
tela, e dizia:

```
A RESERVA NÃO RESPONDEU   5496 ms
3 chamadas seguidas não rodaram (computador__mover, computador__mover, computador__mover)
o opencode devolveu o turno com erro: APIError
```

«APIError» é a **classe** do erro no servidor do `opencode`, não a causa. O tratador do fluxo guardava
só `error.name`; o filho escreve a resposta inteira do provedor em `error.data.message`. A causa real,
que a própria placa citou na prosa da volta: 400 em
`https://models.github.ai/inference/chat/completions` e, noutra volta, 404 «Publisher could not be
found for model id: xiaomi/mimo-…». Um cartão com a palavra «APIError» mandava o dono da máquina
procurar sozinho o que o gateway já tinha dito.

**Correção.** `causa_do_erro` (`opencode.rs:1274`) junta nome e frase — `APIError: Status code: 400,
body: {…}` — colapsando o espaço do corpo JSON (`recortar`, `:1296`) e cortando em `CAUSA_MAX = 400`
caracteres (`:1262`), por caractere e não por byte, para o corte não partir um «ã» ao meio. O ramo
`ERRO` chama a função (`:1377`, e `Escala` ganhou `#[derive(Debug)]` (`session.rs:475`) para o cartão
poder ser impresso num panic sem perder o caso.

### 14.4 A reserva queimada num 404 de capricho

O gateway do braço grátis escolhe o modelo ele mesmo, e oscila: na mesma máquina, no mesmo minuto, a
pergunta direta à rota respondeu em **3 275 ms** com um parecer de três linhas
(`opencode_perguntar`, `commands.rs:781`), e a volta do turno tinha morrido em **5 496 ms** com 404.
Uma tentativa por turno é certa; **uma volta por tentativa** não era.

**Correção.** `reserva_perguntada` (`commands.rs:2177`) com `TENTATIVAS_RESERVA` = 2 (`:2163`) e
`ESPERA_RESERVA = 400 ms`. A regra mora numa função só porque as duas reservas que existem — o
`opencode` (`:2686`) e um serviço cadastrado (`:2709`) — fazem a mesma chamada; espalhada pelos dois
ramos, a segunda divergiria sem ninguém olhar. Resposta em branco conta como volta perdida (chave
nova `erros.reservaEmBranco`, nos dois idiomas), a causa mostrada é a da **última** volta, e o Parar é
ouvido antes de cada volta (`:2187`) — nada de pedir rede depois de a conversa ter virado a página.

### 14.5 O cartão verde, medido na tela

Depois das duas correções, volta viva completa (`scratch/escalada-arena4.out`,
`scratch/escalada-viva.log`):

| o que | número |
|---|---|
| fileiras de ferramenta | 5 — `ok`, `ok`, `fail`, `fail`, `fail` |
| aprovações | `listar_pasta` (read-only) aprovada; `mover` × 3 (mutating) negadas |
| evento `escalada` em `chat-event` | 1 — `turnId 4`, `erro: null`, `ms 11622` |
| `quem` | `opencode — openrouter/openrouter/auto` (o `rotulo` em `commands.rs:2669`) |
| título na folha | «PEDI LEITURA A OPENCODE · OPENROUTER/OPENROUTER/AUTO 11622 ms» |
| censo da volta | `delta 73`, `toolCall 4`, `toolResult 4`, `escalada 1`, `replace 1`, `memoria 1`, `choice 1`, `loading 1`, `started 1` |
| erros de página (`window.__erros`) | 0 |

O `openrouter/auto` devolve o próprio raciocínio antes da resposta, em inglês, e o parecer traz as
duas partes: `conversa.escaladaBloco` guarda o texto como saiu. Nada foi limpo ali — limpar seria
esconder o que o cérebro de fora pensou.

Rota provada por fora no mesmo boot (`scratch/cdp-opencode-prova.mjs`): filho em
`http://127.0.0.1:52401`, braço `gratis`, provedor `openrouter`, modelo `openrouter/auto`; descoberta
`pronto` com `opencode.exe` 1.19.6 em
`%APPDATA%\npm\node_modules\opencode-ai\node_modules\opencode-windows-x64\bin`. O `opencode_cadeia`,
definido em `commands.rs:668`, devolveu `censo: null` e `prova: null`.

### 14.6 Vermelhos que a suíte devia

- **M2** — `TENTATIVAS_RESERVA` de 2 para 1: vermelho em
  `a_reserva_que_falha_numa_volta_ainda_da_o_parecer_na_outra` (`commands.rs:5079`) com
  `assertion left == right failed: a segunda volta não aconteceu / left: 1 / right: 2`.
- **M3** — `data.message` ignorado de volta em `causa_do_erro`: vermelho em
  `a_frase_do_provedor_chega_na_causa_do_erro` (`opencode.rs:3615`) mostrando no pânico a string nua
  `APIError` — o sintoma vivo de §14.3 reproduzido pela mutação, a forma mais cara de dizer que o
  teste cobria o defeito real.

As outras quatro ficam de pé sozinhas: `a_reserva_que_nao_responde_em_nenhuma_volta_devolve_a_ultima_causa`
(`:5098`), `a_resposta_em_branco_gasta_a_volta_e_nao_vira_parecer` (`:5114`),
`a_parada_corta_a_reserva_antes_de_pedir_a_volta` (`:5126`), e no fonte do `opencode`
`a_causa_e_cortada_no_teto_sem_partir_acento` (`:3638`) e `um_erro_sem_objeto_e_a_causa_inteira`
(`:3652`).

Suíte depois de tudo: **1491 passaram, 0 falharam, 35 ignorados**, zero avisos em
`cargo test --lib --no-run`. Restauração provada por sha256: `commands.rs`
`fb684237596f18194dbcfdc208998f7702c51f58bd10c00ed3e82bc69d5dd9c3`, `ai/opencode.rs`
`db4d20e69bca44266d0dff8898634f4e02bc79cafe4bebcc31201aee500756fa`.

### 14.7 O que fica aberto, dito com o número

- **Nenhuma linha nova no ledger para a escalada.** Ela vive no cartão e no evento. Acrescentar uma
  família de linha pediria mudança de esquema (`src-tauri/src/registro.rs:629-648`) e a folha de hoje não teria com
  que calibrar nada novo. Decisão, não esquecimento — o rastro de 3 recusas em fila (§14.2) já é
  suficiente para reconstruir a volta.
- **A escada é de um turno, e a escada bate na porta uma vez.** `Atolar` (`ai/session.rs:425`)
  nasce de `Atolar::default()` dentro de `run_turn` (`:1318`), a poucos passos do `loop` (`:1354`),
  e morre com o turno; a mão que chama a rota (`let mut escalar`, `commands.rs:2652-2710`) é
  chamada uma vez por turno porque `pedidas` (`ai/session.rs:435`) é incrementada na tentativa e
  nunca zera dentro do mesmo turno. É a leitura do comentário de `:426` («um sucesso zera: o que
  se procura é a parede, não o histórico do dia») e do teto calibrado em §14.2, e vale para o caso
  em que o modelo tenta uma vez por turno, três turnas seguidas, e nunca vê a escada fechar: hoje
  isso não escala. Trocar para uma escada que sobreviva ao turno é decisão do dono, não remendo —
  custa pedido de rede e cartão de aprovação em turnos que podem não ter nada a ver com o anterior,
  e nada aqui foi medido com essa forma. Está escrito em vez de feito por isso.
- **O cartão é efêmero.** É evento, não mensagem persistida; reabrir a conversa perde a escalada. É o
  mesmo trato que o `toolResult` já tinha.
- **A causa continua opaca quando o filho escolhe o provedor.** A config injetada (`opencode.rs:757`)
  pin **só** o provedor da ponte; o braço grátis usa o que o próprio `opencode` tem logado — foi assim
  que um `openrouter/auto` nosso saiu pela URL do Copilot. E a rota entregue não desmente o caso:
  `Maquina::abrir` (`:2406`) não chama modelo nenhum nos dois caminhos. No filho vivo prova que a
  porta escuta (`:2427`) — `vivo` (`:1152`) é um `GET /config` que qualquer resposta HTTP satisfaz —
  e rotula o par (`:2334`) sem tê-lo consultado; no caminho novo, levanta o filho e rotula do mesmo
  jeito (`:2462`). Censo e sonda só correm em `Maquina::erguer`, e só com o modelo gravado vazio
  (`:2571`): um par escolhido antes da medição atravessa a tela com `censo: null` e `prova: null`, e
  é servido assim. As peças do remendo existem (`catalogar` `:951`, `Maquina::catalogar` `:2211`,
  `Maquina::provar` `:2232`); falta ligá-las. Isso é tarefa, não nota.

  **Fechado em 2026-12-18 — ligado, e não do jeito que a nota pedia.** A fuga não era arbitrária:
  `Maquina::catalogar` gravava o topo do ranking **sempre**, então correr o censo com um modelo
  escolhido era a máquina trocando o par da rota por um que ninguém pediu. Por isso a porta não foi
  aberta — o que foi feito é separar *medir* de *eleger*. `eleger_no_vazio` (`opencode.rs:967`) é a
  única porta de escrita do censo na preferência (`opencode.rs:2220`): sem nada gravado, o ranking
  elege; com algo gravado, o censo conta e não toca. `erguer` (`:2571`) corre censo e sonda no braço
  grátis **inteiro** (`:2604`), e não só no vazio, porque `candidatos_de_sonda` (`:2293`) já põe o
  gravado em primeiro lugar — logo a sonda responde à pergunta que a tela faz («o par da rota
  atende?») em vez de provar um modelo que ninguém escolheu.
  Os ponteiros desta nota eram do arquivo antes da passada e foram re-derivados: `Maquina::catalogar`
  `:2190`→`:2211`, `Maquina::provar` `:2211`→`:2232`, `Maquina::abrir` `:2385`→`:2406`, `rotulo`
  `:2313`→`:2334`, `vivo` `:1132`→`:1152`, `erguer` `:2568`→`:2571`, e a porta do censo `:2571`→
  `:2604`.
  A medição que falha vira **dado**, não exceção: `censo_erro`/`prova_erro` (`:2672-2673`) saem ao
  lado da medida ausente. Propagar o `Err` era a escolha errada porque `aplicar` da tela não roda num
  `Err` — o painel perdia até o endereço do filho que acabou de subir, e o botão diria «nada» onde há
  um processo de pé. Do outro lado: `censoErro`/`provaErro` (`src/lib/types.ts:200-201`), o estado
  (`src/components/ServerDialog.tsx:61-62`), a gravação (`:353-354`) e as duas caixas que dizem por que o chip não
  está ali (`:790-800`), pelas chaves `opencode.censoFalhou`/`opencode.provaFalhou` nos dois catálogos.
  **Continua aberto** o que a nota também dizia: `rotulo` (`:2334`) é chamado por `abrir` (`:2406`)
  sem consultar censo nem sonda, então o rótulo entregue a uma abertura continua sendo um par não
  provado. O que mudou é que «conferir a cadeia» mede ao lado do rótulo e confessa quando não mediu —
  não que o rótulo tenha passado a saber. E o censo segue fora da placa (`:2604`) por decisão, porque
  ele pede lista para fora.
  **Mutação que prova as três portas de `eleger_no_vazio`** (o hash do arquivo antes de qualquer
  braço era `2e8d2ae657a6d66065a2f5b9b107b43188f58bca83bd56add93872c048993bf1`, restaurado byte a byte
  depois de cada um): porta invertida → vermelho em `opencode.rs:4356`
  («sem modelo gravado, o topo do ranking é a eleição»); `trim()` removido → vermelho em `:4361`
  («espaço não é escolha»); eleger sempre, que é o atropelo original → vermelho em `:4369`
  («modelo gravado não é reescrito pelo ranking do censo»). Três braços, três linhas diferentes:
  nenhuma das três portas é coberta por outra.
  **Gates medidos na árvore:** `cargo test --lib` 1531 aprovados / 0 falhas / 35 ignorados;
  `cargo check --all-targets` sem um aviso; `npm run build` ✓ em 812 ms com o chunk de entrada em
  121 487 B sobre o teto de 160 000 B, e a guarda das chaves em 664 chaves escritas à mão / 78
  arquivos / 14 famílias / 2 idiomas.
  **ALEGADO, não medido:** nenhuma rodada viva nesta passada. Os dois campos novos só foram
  exercitados por compilação e typecheck — não houve filho de pé com o provedor recusando o
  catálogo, que é exatamente o caso em que a caixa deveria aparecer na tela.
- ~~**`opencode_saida` devolve `[]` no vivo**~~ — resolvido nesta passada, e nenhuma das duas hipóteses
  estava certa: o filho escreve, mas nós tampávamos a fonte. `Servidor::abrir` nascia com
  `.stdout(Stdio::null())`, e o banner do `opencode serve` 1.19.6 sai justamente no `stdout` — é o tubo
  de dentro, aberto com `.stdout(Stdio::piped())` (`opencode.rs:1081`) e bebido no mesmo bloco que o
  `stderr` (`filho.stdout.take()`, `:1092`). O `[]` que esta linha registrava era o tubo fechado, não o
  filho mudo: com a leitura no lugar o vivo devolve **1** linha (§3). O tubo virou leitura com guarda de fonte
  (`opencode.rs:4627`) e teste de comportamento (`opencode.rs:4584`). Continua aberto o que a rota *faz*
  com o que ouve: censo e prova seguem sem ligação (`:951`, `:2211`, `:2232`).

  **Fechado em 2026-12-18** — a ligação foi feita; ver a nota acima, que diz o remendo que se evitou
  e o que sobrou aberto. Os quatro ponteiros deste item estavam vencidos na árvore desta passada e
  foram re-derivados: `:1061`→`:1081`, `:1072`→`:1092`, `:4538`→`:4627`, `:4495`→`:4584`. Os três do
  parágrafo anterior (`:951`, `:2190`, `:2211`) viraram `:951`, `:2211`, `:2232`.

### 14.8 A régua estava na carta, não no `Ok` (medido 2026-12-18)

O dono pediu, com estas palavras: «preciso que o modelo entenda se ele não conseguiu resolver
um problema por algumas tentativas, ele mande pro opencode». Ele também alegou que não havia
fallback automático. Fui checar a alegação e ela saiu **refutada como código e confirmada como
experiência**, que é a pior espécie de bug: a máquina faz o que manda a nota e mesmo assim o
trabalho não anda.

A escada existe e está ligada — `commands.rs:2652` constrói a mão `escalar`, `:2724` a entrega,
`run_turn` (`session.rs:1287`) a segura, e ela bate em dois lugares: a repetição (`:1726`) e
`atolando.seguidas >= FALHAS_SEGUIDAS_TETO` (`:1833`, teto `3` em `:418`), ambas por dentro de
`pedir_fora` (`:1227`), que chama `escalar(&Atolamento{…})` em `:1241`. Quatro testes de turno
cobrem a fiação inteira.

O que não existia era **contagem do caso que o dono viveu**. A escada só ouvia o `Err` da
ferramenta. Um comando que o prazo derruba, ou que sai mancando, devolve `Ok` — e cada `Ok`
zera `seguidas`. Na prática, três `npm run build` que nunca terminam são um turno atolado que a
máquina registra como três vitórias e nunca pede a segunda cabeça.

**As três noções de «deu certo», antes desta passada.**

| Quem pergunta | O que lê | Onde | O que dizia de um `cmd` com código 1 |
|---|---|---|---|
| A escada do turno | `Execucao.ok` = «`run_tool` não devolveu `Err`» | `session.rs:1157-1159` | deu certo |
| A folha de ações | `is_error` ← `Saida.erro`, cujo único produtor do backend inteiro era `opencode.rs:2800` | `execucao.rs:607` | ato concluído |
| O cartão na tela | `vista.codigo === 0 && !vista.estourou` | `ToolCard.tsx`, `:287` à época; hoje `:301`, que chama `cartaSemFim` de `:74` | **não** deu certo |

Ou seja: a mesma chamada vestia chip verde na lista (`Conversation.tsx:348-355`, hoje `:355-362`),
cruz vermelha dentro do cartão (`ToolCard.tsx:325-327`, hoje `:339-341`) e linha de «feito» na folha. A
frente já sabia a resposta honesta; o núcleo era que não a escutava.

**Por que não virar `Saida.erro` a saída não-nula.** Era o remendo de uma linha e ele custa dois
pedaços de trabalho real. (a) `texto_para_modelo` derrama a saída longa no disco **só quando
`ok` é verdadeiro** (`session.rs:687-691`) — marcar o ato como erro joga fora o texto que o
modelo precisa para se corrigir. (b) `commands.rs:2564` transforma `is_error` em `bail!`, e o
braço de `Err` de `roda_uma` devolve `vista: None` (`session.rs:1148-1159`) — o cartão de comando
richo viraria parágrafo de erro. O que faltava era um sinal **novo**, consumido só pela escada e
pela folha, sem tocar no fio.

**A régua escolhida: `codigo: null`, não `codigo != 0`.** `codigo` é `None` exatamente quando o
processo não chegou a fim por conta própria — o prazo (`terminal.rs`) ou um `try_wait` ruim. O
cancelamento sai por `Err` e nem chega a ter carta. Contar saída não-nula trataria um `grep` sem
correspondência — um `1` legítimo — como parede, e três buscas que não acharam nada, que é um
turno saudável de exploração, fechariam a escada e mandariam o problema para fora **no meio do
trabalho certo**. A fronteira está escrita em `local/vista.rs:477` e pinada por
`um_codigo_diferente_de_zero_nao_deixa_a_escada_fechar` (`session.rs:3629`): o teste existe para
ficar vermelho se alguém alargar a porta por engano. Alargar de propósito é decisão do dono, não
remendo — ver «O que fica aberto» abaixo.

**Onde a régua entrou.** Uma função pura, duas representações da mesma regra, amarradas por
teste: `Vista::sem_fim` (`local/vista.rs:443`) lê o tipo antes de serializar, porque a folha
decide com a carta na mão e um `para_json` só para ver um campo copiaria cem kilobytes de
`stdout` à toa; `comando_sem_fim` (`:477`) lê o JSON, porque o turno só tem o
`structured_content` clonado em `commands.rs:2567`. Três bocas passaram a consultar a carta: o
lote serial (`session.rs:1770`), o lote paralelo (`:1814`) — ambas por `completou` (`:447`) — e o
registro de ações (`execucao.rs:548`). O portão do `type` dentro de `comando_sem_fim` não é
decoração: o JSON que chega é de **qualquer** servidor MCP de fora, e um campo `codigo` de
terceiro — código de país, código de voo — não tem o direito de contar como comando derrubado.

**A segunda boca que nenhum teste de comportamento alcança.** `lotes_de` (`session.rs:1120`) só
sobrepõe ferramenta listada em `somente_leitura`, e `executar_comando` é declarado `Mutating`
(`local/mod.rs:279`): nenhuma carta de comando entra num lote paralelo de verdade, então o sitio
`:1814` é inalcançável por teste de turno. Isso foi **medido, não suposto** — trocar `:1814` de
volta para o `ok` cru deixou a suíte inteira verde. A fiação está segurada por guarda de fonte,
`as_duas_bocas_da_escada_consultam_a_carta` (`session.rs:3677`), o mesmo remédio que a casa já
aceitou para os tubos do `serve` — o `o_filho_do_serve_deixa_os_dois_tubos_para_serem_lidos` de `opencode.rs:4627`: recorte do corpo até `#[cfg(test)]`,
linhas comentadas descartadas antes de contar.

**Mutação que prova as duas bocas e as três camadas** — cada arquivo restaurado byte a byte e
confirmado por hash depois de cada braço (session `853791f9…`, vista `6a2d599f…`, execução
`551d89ba…`):

| Braço | O que finge | Vermelho |
|---|---|---|
| M1 | a folha volta a ler só `Saida.erro` | `o_comando_que_o_prazo_derruba_deixa_falha_na_folha`, `execucao.rs:1772-1787` |
| M2 | boca serial passa o `ok` cru | `session.rs:3613` |
| M2b | boca paralela passa o `ok` cru | `session.rs:3703` |
| M2c | boca paralela comentada | `session.rs:3698` |
| M3 | `Vista::sem_fim` sempre falso | `vista.rs:600` |
| M4 | `comando_sem_fim` ignora o `type` | `vista.rs:567` |
| M5 | a régua alargada para «código ≠ 0» | `vista.rs:536`, `vista.rs:556`, `vista.rs:600`, `session.rs:3652` |

Os números acima são da árvore restaurada. M4 é o único braço que apaga uma linha do próprio
arquivo antes do teste, então a corrida mutante imprime `:566` onde a asserção mora em `:567`.

M2b e M2c existem **porque** a M2b sobrevivente foi o que abriu este buraco: a guarda de fonte
foi escrita depois de medir que o mutante verde. M5 é o retrato da porta que se recusou
alargar — quatro vermelhos, incluindo o teste cujo nome é a recusa.

**Gates medidos na árvore:** `cargo test --lib` 1539 aprovados / 0 falhas / 35 ignorados.

**ALEGADO, não medido:** nada disto saiu de uma corrida viva. Os cartões de prazo foram fabricados
em teste (`cartao_de_comando`), e `o_comando_que_o_prazo_derruba_deixa_falha_na_folha` usa um
`ping -n 30` real com `tempoLimite: 1` — real o bastante para o processo ser morto, não bastante
para provar que a tela do dono mostra a régua nova. O turno atolado de verdade, com `npm run
build` pendurado, continua por rodar.

**O que fica aberto, dito com o número.** (1) **Contar código ≠ 0 na escada** é decisão do dono:
a máquina hoje trata `1` como resultado lido. (2) A escada continua **viva só dentro do turno** —
`Atolar` nasce dentro de `run_turn`, então três turnos que atolam do mesmo jeito não fecham a
escada (`ROTA.md:886`). ~~(3) O chip de fora ainda pinta verde~~ — **fechado em 2026-12-18**: a
frente ganhou uma régua só, `cartaSemFim` (`src/components/ToolCard.tsx:74`), que é a tradução
frente-a-frente de `Vista::sem_fim` (`src-tauri/src/local/vista.rs:443`), e tanto o chip da lista
(`src/components/Conversation.tsx:354-362`) quanto a fita do cartão (`:365`) passaram a consultá-la.
O que NÃO mudou é o item (1): código `1` continua verde na lista, e verde dentro do cartão é
cruz — contradição que só some quando o dono decidir contar saída não-zero como falha. Guarda de
fonte em `local/vista.rs::a_frente_tem_uma_regua_so_para_o_comando_que_parou`, com seis mutações
provadas (F1 a F6) em `PLANO.md`.

---

## 15. A mão do laço: `rota_perguntar`

A escada de §14 sobe sozinha depois de tropeçar. Faltava o outro lado do pedido do dono: o modelo
**pedir** de caso pensado, dentro do turno, sem esperar o terceiro erro. Isso é uma ferramenta com
nome, esquema, portão e cartão — `rota_perguntar`, que o laço vê como `computador__rota_perguntar`
e que devolve o parecer como resultado de ferramenta, não como mensagem nova na conversa.

### 15.1 O que existe, e por onde entra

| peça | onde | o que é |
|---|---|---|
| `FERRAMENTA_ROTA` | `opencode.rs:2714` | o nome que o modelo lê depois do prefixo do conector |
| `ferramenta_rota()` | `opencode.rs:2719` | a declaração: efeito `Rede`, `{pergunta, motivo}`, só `pergunta` obrigatória |
| `.chain([...])` | `local/mod.rs:314` | entra no catálogo depois das ferramentas de agente |
| braço do despacho | `local/mod.rs:448` | `"rota_perguntar" => crate::ai::opencode::rota_perguntar(&args, parada)` |
| `Mao` / `MAO` | `opencode.rs:2688` / `:2694` | máquina, ponte e ajustes entregues uma vez |
| `ferramenta_instalar` | `opencode.rs:2700`, chamada em `lib.rs:190` | no `setup`, antes de `app.manage` |
| `rota_perguntar` | `opencode.rs:2812` | o corpo: abre, escolhe rota, pergunta, veste o cartão |
| `Vigia` | `opencode.rs:2745`, `Drop` em `:2774` | ponte entre o `Parar` (closure) e o `AtomicBool` da reserva |
| `escala_em_saida` | `opencode.rs:2789` | `Parecer` → cartão lido; `Vazio` → o mesmo cartão com `erro: true` |
| `Vista::Parecer` | `local/vista.rs:341` | `quem`, `texto`, `ms` |
| frente | `src/lib/types.ts:948`, `src/components/ToolCard.tsx:555`, `src/components/ResultCard.tsx:33` | a união, o `case` do cartão e a lista de vistas que o cartão aceita |
| frases | `rotaPergunta` (`locales/pt-BR.json:114`), `rotaMotivo` (`:115`), `escaladaTitulo` (`:126`), `rotaPerguntar` (`:741`–`:743`), `perguntaDescricao` (`:880`), `rotaSemMaquina` (`:1463`) — `locales/en-US.json` nas mesmas linhas | quadro do pedido, motivo, rótulo do cartão, título/descrição, recusa |

**Três escolhas que não são de gosto.**

- **A escada é uma só.** A ferramenta chama `reserva_perguntada` (`commands.rs:2177`, por isso a
  função passou a `pub(crate)`) em vez de escrever regra nova: duas voltas, resposta em branco conta
  volta perdida, a causa mostrada é a da última, Parar ouvido antes de cada volta. Duplicar a regra
  é exatamente o defeito que §14.4 custou caro corrigir.
- **`ToolEffect::Rede` de propósito.** É o único efeito que todo modo ainda aprova a olho
  (`permissions/mod.rs:61`): um parecer que sai da máquina tem de aparecer como cartão, e a guarda do
  portão roda a ferramenta da rota no mesmo laço das duas de web (`local/mod.rs:702`, o braço de
  classificação está em `:805`). E o cartão mostra o que vai sair: o `ApprovalRequest` leva os
  argumentos da chamada (`mcp/execucao.rs:247`), então quem aprova lê a pergunta antes de ela
  atravessar a máquina.
- **Sessão própria.** `maquina.rota(janela)` (`opencode.rs:2535`) abre conversa nova. §14.5 mostrou o
  rótulo trocando de dono quando a sessão é compartilhada, e a ferramenta não tem conversa para
  herdar; o rótulo é lido de `alvo()` **antes** de `abrir`, porque `abrir` pode trocar o par no meio
  (o braço grátis de §14.7) e a folha precisa dizer qual par estava gravado quando o pedido saiu.

**Por que não um runtime de mentira.** O despacho é síncrono e roda no `spawn_blocking` do turno
(`mcp/execucao.rs:456`), onde não há `State<AppState>` na mão. A casa já entrega estado por `OnceLock`
na abertura (`agentes.rs:735`, `:738`) e já reentra no runtime com `Handle::current()` + `block_on`
(`commands.rs:2556`, e `:2675` abre o `opencode` do mesmo jeito). Levantar um runtime corrente-único
faria a chamada funcionar e mataria as tarefas `regar` (`opencode.rs:1028`) que `Servidor::abrir` nasce
spawning — o anel do filho voltaria a ficar surdo, justo o defeito que §14.7 passou a cobrar.

**Parar atravessa de verdade.** `Vigia` espia a closure a cada 30 ms (`PASSO_DA_PARADA`,
`opencode.rs:2737`, o mesmo passo do `cmd` em `local/terminal.rs:22`) e grava no sinal que a reserva
lê; o `Drop` derruba o fio nos três caminhos de saída, inclusive o pânico de outra peça. Fio que não
nasce devolve `None` e não entra em pânico — escolha escrita no fonte (`opencode.rs:2751`).

**E sai pelo servidor publicado junto.** `catalogo_publicado` (`mcp/servidor.rs:363`) encadeia o mesmo
`local::catalogo()` do laço, e o conector embutido tem a allowlist forçada a `None` (`src-tauri/src/config.rs:75`) —
não há segundo cadastro a atualizar. Quem chama de fora passa por `call_tool` (`mcp/servidor.rs:295`),
lê o efeito do catálogo publicado e cai em `ferramenta_cancelavel`, onde `Rede` é `Ask` em todo modo
(`permissions/mod.rs:61`) e `Ask` emite cartão e suspende a chamada (`mcp/execucao.rs:262`–`:305`): um cliente
na placa de retorno pode pedir parecer de fora, mas nunca sem que a tela mostre isso.

### 15.2 Vermelhos que a suíte devia

Quatro testes novos: `o_parecer_vira_cartao_lido_e_o_vazio_vira_cartao_de_erro` (`opencode.rs:4681`),
`o_parar_do_turno_acorda_o_sinal_da_rota` (`:4722`), `a_rota_perguntar_tem_nome_decreto_e_esquema_batendo`
(`:4755`) e `a_rota_chega_no_despacho_e_recusa_por_falta_de_maquina` (`local/mod.rs:756`). O catálogo
mudou de tamanho com a entrada: trinta e duas ferramentas com a rede desligada e trinta e quatro com
ela ligada (`local/mod.rs:658`, `:670`, `:671`) — toda folha que dizia trinta e uma está errada.

As mutações, cada uma aplicada com contagem 1 na âncora e desfeita com sha256 conferido
(`scratch/muta-rota.py`):

| | mutação | que fica vermelho | o dano que a linha nomeia |
|---|---|---|---|
| M-R1 | o `parada()` do `Vigia` virou `false` | `o_parar_do_turno_acorda_o_sinal_da_rota` | o Parar deixa de atravessar: o fio olha e não acorda ninguém |
| M-R2 | `erro: true` → `false` no ramo `Vazio` | `o_parecer_vira_cartao_lido_e_o_vazio_vira_cartao_de_erro` | turno que não respondeu contaria como ajuda na folha |
| M-R3 | cai o `.chain([crate::ai::opencode::ferramenta_rota()])` | `o_catalogo_cobre_arquivos_memoria_base_resultados_terminal_sistema_aviso_e_painel` (`local/mod.rs:616`) | a ferramenta nasce no módulo e morre antes do catálogo |
| M-R4 | cai o braço do despacho | `a_rota_chega_no_despacho_e_recusa_por_falta_de_maquina` (`local/mod.rs:756`) | catálogo oferece uma porta que o despacho não conhece |
| M-R5 | efeito `Rede` → `ReadOnly` | `a_ferramenta_de_rede_tem_o_efeito_que_o_gate_nao_deixa_passar` (`local/mod.rs:695`) | um parecer que sai da máquina aprovado sem card |
| M-P1 | o `TerminateJobObject` do `encerrar` vira `let _ = job;` | `o_parar_derruba_o_processo_do_comando` (`mcp/execucao.rs:1628`) | o job existe e ninguém cai: o neto continua escrevendo |
| M-P2 | cai o `AssignProcessToJobObject` (o filho nunca entra no job) | `o_parar_derruba_o_processo_do_comando` (`mcp/execucao.rs:1628`) | o corte derruba um vazio e a árvore sobrevive |

**M-P1 e M-P2 existem porque a folga não era a resposta.** Esta folha afrouxou a janela duas vezes —
`ping -n 2` e 2,6 s, depois `ping -n 6` e 6,5 s — e o teste continuou vermelho duas vezes em cinco
corridas cheias, verde em separado. A terceira passada mediu em vez de alargar: fora do aplicativo, com o
mesmo `cmd /C <linha>` cru do `raw_arg`, o `taskkill /T /F` devolveu **código 255** («o processo com PID
12608 não pôde ser finalizado. Razão: Não há suporte para a operação tentada.»), abortou no filho que não
conseguiu matar e deixou o neto escrever 126 linhas nos 2,5 s seguintes. O `encerrar` jogava fora o código
de saída, então o Parar se anunciava como sucesso com a árvore de pé. A régua também era ruim: marca
tardia contra relógio de parede só prova que o escalonador não atrasou. Hoje o corte é job object
(`local/terminal.rs:120-173`, `:187-190`) e a fixture mede cadência (`mcp/execucao.rs:1628`) — 1500 verdes
em seis corridas seguidas, contra duas vermelhas nas cinco de antes. M-P1 e M-P2 mordem cada braço do
corte novo, e uma fixture mais folgada só valeria se ainda mordessem: mordem.
O driver (`scratch/muta-rota.py`) agora fecha conferindo o sha256 dos três arquivos tocados e aborta
com código 2 se qualquer um deles sair do baseline. A corrida desta folha passou pelas cinco mutações `M-R`
com `vermelho: SIM | byte-idêntico: SIM` (`scratch/muta-rota.log`), e as duas do corte de árvore saíram
na mesma régua (`scratch/muta-job.log` e `scratch/muta-job-p1.log`), com os três arquivos de volta ao
baseline do início. A primeira invocação do driver terminou com código 2 e `FORA DO BASELINE: ['local']`:
não foi mutação que ficou no fonte — foi esta própria sessão reescrevendo `local/mod.rs` (um ponteiro de
comentário) enquanto o driver rodava, e o gate pegou. M-P2 e a re-corrida limpa de M-P1 fecham em 0 com
`todos os arquivos no baseline`. A suíte inteira fechou em 1500 passos, zero falhas, 35 ignorados e zero
avisos.

**A armadilha do primeiro driver.** A primeira corrida devolveu «exit 0» com cinco vermelhos falsos:
`cargo test --lib <nome> -- --exact` com nome **sem o caminho do módulo** casa zero testes, e zero
testes devolve `test result: ok`. Nenhuma das cinco mutações tinha sido corrida de fato. O driver agora
exige `running 1 test` **e** a linha `…::<nome> … FAILED` do nomeado — vermelho que não nomeia o teste
não é prova, e este parágrafo existe porque a versão anterior dele ia mentir.

### 15.3 O que esta folha ainda não prova

- **Turno chamado pelo modelo.** A porta de ferramenta está medida viva (§15.4): catálogo, cartão `Rede`
  com a pergunta escrita, parecer com rótulo e milissegundos. O que continua fora da janela é o
  **modelo** decidir chamar `computador__rota_perguntar` dentro de um turno — isso exigiria escrever na
  conversa aberta do dono, e eu não faço isso sem ele pedir.
- **A escada automática não sabe que a porta existe.** O corte por tropeços (§14) continua sendo o
  caminho por defeito; nada no prompt do sistema diz «peça leitura de fora». O modelo sabe da
  ferramenta pelo que ela mesma declara (`ferramentas.rotaPerguntar.descricao`, `locales/pt-BR.json:744`).
- **O par servido sem censo** (§14.7) vale para a ferramenta tanto quanto valia para a escalada: um
  `rota_perguntar` pede parecer ao par gravado, e o par gravado pode nunca ter sido sondado.

### 15.4 A porta real, medida na janela (2026-12-16)

`scratch/cdp-rota.mjs` abre o WebView2 do aplicativo de verdade (CDP na 9222), pergunta o catálogo por
`all_tools`, dispara `call_tool` com `computador__rota_perguntar` e aprova pelo card. Saída corrida:

```text
catálogo é lista: true | itens: 46
rota no catálogo: computador__rota_perguntar
card: rota_perguntar | efeito: "rede" | conector: computador | composta: false
argumentos no cartão: DADOS Pergunta Responda apenas com a palavra ROCA-VIVA. Motivo prova viva da porta de ferramenta
isError: false
chaves da volta: resultType,content,structuredContent,isError
tem vista de parecer na volta: true
rótulo+ms: {"type":"parecer","quem":"opencode · openrouter/openrouter/auto","texto":"…"}
```

Quatro coisas que estavam escritas como intenção e agora têm medida:

1. A ferramenta sai no catálogo **que a própria porta do aplicativo entrega** — não só no `local::catalogo()`
   que o teste cobre. Os 46 itens são os que a tela oferece neste instante, com a rede ligada.
2. O portão pediu aprovação e o cartão mostrou a pergunta antes de ela sair da máquina. O
   `pending_approvals` devolve a visão enxuta (`id`, `connectorId`, `tool`, `effect`, `compound`,
   `ageSeconds` e `resumo` — o `PendingApprovalView` de `commands.rs:67-78`); os argumentos chegam ao cartão pelo `McpEvent::ApprovalRequested`
   com o `ApprovalRequest.arguments` (`mcp/approval.rs:10-18`), e foi o `.approval-args` do DOM que os
   imprimiu acima. Ler o IPC e concluir que «o cartão não mostra argumentos» seria erro de régua.
   O `resumo` entrou depois desta leitura (2026-12-17): é a mesma linha, mascarada e truncada,
   calculada no pedido por `resumo_dos_argumentos` (`permissions/mod.rs:200`, com o teto
   `LIMITE_RESUMO` em `:120` e a lista de chaves em `:130`) e guardada no
   `PendingApproval` (`permissions/mod.rs:97`) — porque o caminho do evento não sobrevive a um
   reload da janela, e um cartão sem linha deixa a pessoa aprovando um `run` que ela não leu.
   No mesmo dia se viu o contrário da porta do evento: ela levava os argumentos **crus**, e o cartão
   escrevia a credencial na tela (`mcp/approval.rs:25`, `permissions/mod.rs:169`).
3. O rótulo é o par gravado no instante da saída, no formato que a placa escreve. O `openrouter/openrouter/auto`
   dobrado não é defeito de formatação: o slug do auto-router dentro da OpenRouter **é**
   `openrouter/auto`, e `Alvo::de_id` corta no primeiro diagonal de propósito (`opencode.rs:651-663`)
   — medir isso ao vivo confirmou a escolha documentada em vez de desmenti-la.
4. A volta entra como resultado de ferramenta com `structuredContent` carregando a vista
   `{"type":"parecer","quem":…,"ms":…}` e `isError: false`, exatamente o formato que
   `ResultCard.tsx:33` aceita e `ToolCard.tsx:555-566` desenha.

**O que a corrida não tocou.** O cartão veio com `ms: 6570` (`scratch/rota-viva.json`, o dump completo
da volta), ou seja: 6,6 s entre o `abrir` e o parecer de uma única volta bem-sucedida da OpenRouter. Não
se mediu aqui o pior caso das duas voltas quando a primeira chega em branco, nem o que acontece quando o
portão devolve **negado** — o `resolve_approval(id, false)` não foi exercitado nesta folha.

## 16. A pasta concedida volta a ser lida pela rota de fora (2026-12-19)

O pedido do dono, na palavra dele: *«o problema que já permiti a pasta e ele não consegue
acessar»* e, depois, *«pode ajustar pra poder voltar leitura de pasta e ele poder ver»*.
A concessão nunca foi o obstáculo: `E:\teste` estava em
`%APPDATA%\ai.aether.core\pastas.json` (seis raízes hoje) e o turno corria no braço
`gratis` de `opencode.json` (`openrouter/openrouter/auto`). O que barrava era a resposta
que a rota dava a cada pergunta de permissão.

Tocados nesta roda: `src-tauri/src/ai/opencode.rs` — a régua (`:1432-1469`), o laço de
evento (`:1993`) e nove testes — e uma linha em `src-tauri/src/lib.rs:145`, onde
`Maquina::novo` passa a receber as pastas. Nenhum componente, nenhum `styles.css`,
nenhuma chave de idioma.

### 16.1 O livro-razão já dizia qual era a pergunta

Nesta máquina não há `sqlite3` (`which sqlite3` vazio); quem leu o banco foi o
`node:sqlite` do Node 24, em somente leitura, sobre
`%LOCALAPPDATA%\ai.aether.core\acoes.sqlite`, tabela `acoes` — **635 linhas** na leitura
de partida. Nove linhas trazem `ferramenta = 'permissão'`, todas `negada-modo`:

| seq | quando | o que pediu | padrões |
|---|---|---|---|
| 137 | 12-14 03:45 | `bash` | `node -e … readFileSync('landing_page.html')` |
| 139 | 12-14 03:46 | `external_directory` | `E:\teste\*` |
| 485 | 12-15 01:58 | `external_directory` | `E:\teste\*` |
| 491 | 12-15 04:25 | `external_directory` | `E:\teste\*` |
| 499, 500 | 12-16 23:06 | `glob` | `**/landing_page.html`, `**/*.html` |
| 501 | 12-16 23:06 | `external_directory` | `…\aether-cargo\projeto\*` |
| 632 | 12-20 00:47 | `external_directory` | `E:\teste\*` |
| 633 | 12-20 00:48 | `bash` | `ls -R "E:\teste"`, `head -n 200` |

**Nenhuma linha nomeia `read`.** A pergunta que barredava a pasta era o portão de escopo,
com o padrão `<pasta>\*`. A primeira versão desta correção aceitava só `read` e `list` e
não teria resolvido nada — o que a folha registra em 16.5.

### 16.2 O vocabulário, lido no binário

O `opencode.exe` de 213 026 184 B (8 de dezembro) carrega o esquema das permissões com os
ids `read, edit, glob, grep, list, bash, task, external_directory, todowrite, question,
webfetch, websearch, lsp, doom_loop, skill`, monta o recurso do portão como
`join(diretório, "*")` sob `action:"external_directory"` — o `<pasta>\*` do livro-razão —
e diz no texto de ajuda que workdir externo exige aprovação de `external_directory`.
`grep -a -o` conta 150 ocorrências do nome no arquivo e 14 na forma citada.

### 16.3 A régua, e por que abrir o portão não dá mão

`ruleset()` (`:1427`) continua perguntando tudo. Quem responde é `resposta_para`
(`:1462`), e a resposta tem três portas:

1. sem padrões → `reject`;
2. permissão que não é `read, list, glob, grep` (`LEITURA`, `:1440`) nem
   `external_directory` (`ESCOPO`, `:1454`) → `reject`;
3. qualquer padrão que não caia dentro de uma raiz concedida → `reject`.

A contenção é `Pastas::resolver` (`local/pastas.rs:149`), a mesma régua de todo o
aplicativo: `..` no meio, link para fora e caminho sem concessão saem recusados do mesmo
jeito de sempre. A resposta aceita é `once`, nunca `always` — cada pedido passa de novo
por esta folha.

Abrir o portão não entrega escrita: `external_directory` não é efeito, é escopo. Quem
escreve pergunta a própria permissão (`edit`, `write`, `patch`, `bash`) e continua
recusada — o teste `escrita_e_comando_nao_passam_mesmo_dentro_da_concessao` (`:3726`)
segura essa linha com as quatro ferramentas dentro da concessão.

### 16.4 Provas

**Unidade.** Nove testes na família da resposta; três nasceram nesta roda:
`portao_de_escopo_dentro_da_concessao_responde_uma_vez` (`:3767`), com o padrão na forma
que o livro-razão mostra (`<raiz>\*`), `portao_de_escopo_fora_da_concessao_responde_recusa`
(`:3782`) e `procura_relativa_dentro_da_primeira_raiz_responde_uma_vez` (`:3792`), que
cobre `glob` e `grep` mandando padrão relativo.

**Mutante.** Tirando a porta do `ESCOPO` da condição, `portao_de_escopo_dentro...` fica
vermelho em `:3775` com `left: "reject"`, `right: "once"`; a volta foi conferida relendo
a função (`:1462-1469`), não só pelo `Edit`.

**Vivo, na janela.** Instância de dev com `--remote-debugging-port=9333`, o pedido escrito
em `input.intent-input` e enviado por `button.intent-send` (`scratch/_turno.mjs`). O
livro-razão fechou com quatro linhas novas:

| seq | ferramenta | veredicto | alvo |
|---|---|---|---|
| 636 | `publicar` | aprovada | `http://127.0.0.1:62514/v1` |
| 637 | `servidor` | aprovada | `…\opencode.exe`, braço `gratis` |
| 638 | `permissão` | **permitida** | `{ferramenta: "external_directory", padroes: ["E:\teste\*"]}` |
| 639 | `permissão` | **permitida** | `{ferramenta: "read", padroes: ["E:\teste\landing_page.html"]}` |

E a resposta que ficou na tela traz o `<title>` do arquivo: *«Lendo
E:\teste\landing_page.html para extrair o título.Café Aconchego — Experiência que
Encanta»*. A linha 6 de `E:\teste\landing_page.html` é
`<title>Café Aconchego — Experiência que Encanta</title>` — igual, acento e travessão
inclusos.

**Limpeza medida.** A porta 9333 ficou com **0** ouvintes depois da corrida
(`Get-NetTCPConnection -LocalPort 9333 -State Listen`), o app voltou a subir sem a
variável de depuração e `localhost:5173` responde 200. O turno deixou uma quarta rodada na
conversa do dono — é o efeito visível da prova.

### 16.5 O erro que esta roda escreveu e corrigiu

A primeira versão da régua aceitava `read` e `list`, com o comentário afirmando que a
leitura não pergunta. O turno vivo derrubou a afirmação: `read` perguntou (seq 639) — e
pergunta justamente porque o portão de escopo, antes, caía primeiro e a leitura nem
chegava à sua própria pergunta. O comentário em `:1442-1453` agora diz o que foi medido.

### 16.6 Gates

| Gate | Medido nesta roda |
|---|---|
| `cargo test --lib` | **1556 passed; 0 failed; 35 ignored** em 10,75 s — censo 1591 |
| `cargo check --all-targets` com `touch` antes | `Checking aether v0.1.0` impresso, **0** linhas de `warning:`, Finished em 10,08 s |
| mutante | vermelho em `:3775`, revertido e relido |

O censo da folha anterior (918, em `FRONT5.md`) não foi reescrito: são populações de
rodadas diferentes, e a regra da casa é anotar o delta, não corrigir o número de ontem.

### 16.7 O que ficou de fora

1. **`bash` dentro da concessão continua recusado.** O padrão de `bash` é texto de
   comando, não caminho: não há régua que leia `ls -R "E:\teste"` sem interpretar shell,
   e interpretar shell é justamente o portão que o ruleset fecha. A leitura volta por
   `read`, `list`, `glob` e `grep`.
2. **Escrita em pasta concedida continua negada.** O pedido do dono foi leitura; `edit`,
   `write` e `patch` seguem na recusa, e o cartão de aprovação desta rota não foi
   exercitado nesta folha.
3. **O que a pessoa vê.** As duas permissões permitidas não viraram cartão na conversa: o
   único cartão da rodada foi o de memória. A trilha fica no livro-razão, não na tela —
   registrado, não corrigido.
4. **A origem da recusa.** O arquivo `ai/opencode.rs` nasce no commit 867e900 (2026-12-14
   13:39) já com `ruleset()` e `"reject"` — `git log -S` nos dois termos devolve só esse
   commit — e o livro-razão tem a primeira recusa de `E:\teste\*` às 03:46 do mesmo dia,
   antes do commit, na árvore de trabalho. Não há no histórico uma versão deste arquivo sem
   o portão fechado: o «antes funcionava» do dono não se aponta para uma linha deste
   módulo, e fica como alegado.
5. **As outras cinco raízes.** A mesma régua as cobre, mas só `E:\teste` foi caminhado ao
   vivo nesta roda.
