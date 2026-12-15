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
| senha do filho | `OPENCODE_SERVER_PASSWORD` (`opencode.rs:117`) | nós → `opencode serve` (basic auth dele) | log, `Servindo`, folha |
| sigilo da ponte | `AETHER_PONTE_TOKEN` (`ponte.rs:102`) | filho → ponte (Bearer) | arquivo de config, tela |

A config injetada (`VAR_CONFIG = OPENCODE_CONFIG_CONTENT`, `opencode.rs:116`) leva o
endereço da ponte e `{env:AETHER_PONTE_TOKEN}` no lugar da chave. O texto é provado por
`a_config_aponta_para_a_ponte_sem_levar_o_segredo_no_texto`, e o `#[ignore]` da sonda real
prova que o servidor resolve a variável ao responder `/config`. Nada é escrito na config do
usuário.

## 2. O ciclo de vida do filho

`Maquina` (`opencode.rs:1729`) mora no estado do aplicativo, não na tela: um `Child` precisa
de alguém que o espere, e a descoberta custa um processo por candidato.

- `descobrir` (`opencode.rs:336`) percorre os candidatos e para no primeiro que responde um
  número; o shim do `PATH` que responde erro não encerra a procura — o binário da
  plataforma vem logo abaixo.
- `Servidor::abrir` (`opencode.rs:873`) escolhe porta livre, injeta config e senha, e chama
  `esperar` (20 s de prazo).
- `Servidor::vivo` (`opencode.rs:966`) é a prova de vida: `try_wait` vê o processo que saiu,
  o pedido curto de `PRAZO_VIDA` (5 s, `opencode.rs:101`) vê o processo vivo que parou de
  responder. Os dois andam juntos porque cada um vê uma morte diferente.
- `Maquina::abrir` (`opencode.rs:2024`) revalida **sempre**: o slot preenchido não é prova
  de porta aberta. Morto, `conta_caida` (`opencode.rs:2106`) grava a linha `ok: false` e o
  filho é levantado de novo no mesmo turno.
- `rota_do_turno` (`commands.rs:1906`) chama `abrir` em todo turno pela rota, e não só
  quando falta servidor. É isso que torna a morte do filho recuperável em vez de beco.

`fecho` (`tokio::Mutex` em `Maquina`) segura a sequência inteira — olhar, provar, matar o
morto, levantar o novo. Sem ele, a janela aberta pela prova de vida faria um segundo pedido
ver o slot vazio e criar outro processo dono de uma porta que ninguém sabe onde está.

## 3. O eco do filho

O `stderr` do filho é tubado e bebido desde o nascimento (`regar`, `opencode.rs:842`) até um
anel de 40 linhas (`LINHAS_DA_SAIDA`, `opencode.rs:112`) que pertence à **máquina**, não ao
servidor: a pergunta «por que caiu» chega depois de o filho sair, quando o slot já está
vazio. Ler não é opcional — tubo cheio trava o processo do outro lado.

Sai pela tela por `opencode_saida` (`commands.rs:736`) → `api.opencodeSaida()` → o bloco
`.server-eco` da linha da rota (`ServerDialog.tsx:709`), com o rótulo `opencode.eco`.

## 4. A tela diz quem responde

`Fonte::{Local, Remoto, Opencode}` é estado do núcleo, lido do `geracao.json` pela mesma
folha que mostra o modelo em memória: `ai_status.fonte` → `App.tsx` → a marca
`Servidores · ligada` no menu (`marcasMenu`), que sobrevive a fechar a folha porque a
escolha não é da janela. `fonte_escolher` (`commands.rs:811`) grava; `fonte_painel` só entrega
os braços que respondem de verdade (a folha de provedores diz `responde: false` para o braço
remoto ainda sem template canônico, e o turno recusa `Fonte::Remoto` no topo —
`commands.rs:1980`).

A folha do turno nomeia o **braço** que respondeu, não só o motor: `etiqueta_da_folha`
(`commands.rs:1928`) recebe o `Alvo` persistido quando a fonte é `Opencode` e escreve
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

A rota tem dois clientes `reqwest` e dois relógios (`Rota::com_prazos`, `opencode.rs:1273`):

- `controle` (`opencode.rs:1237`) — `PRAZO_SERVIDOR` de 20 s (`opencode.rs:94`). São os
  pedidos que têm de responder em segundos: abrir a sessão e recusar a permissão.
- `turno` (`opencode.rs:1244`) — **sem prazo total**, só `connect_timeout` de 10 s. São os dois
  pedidos cujo corpo é o turno. O que corta é o silêncio do fluxo
  (`SILENCIO_SEGUNDOS` = 120 s, o mesmo do provedor remoto, campo `silencio` em
  `opencode.rs:1248`), e o Parar é olhado dentro da espera (`aguardar`, `provedores.rs:786`),
  não só entre eventos.
- O que não muda a resposta que a pessoa lê tem prazo de cortesia: `PRAZO_CONTROLE` de 5 s
  (`opencode.rs:107`) para o `abortar` (`opencode.rs:1479`) e para a espera final pelo
  `POST /message` pendurado (`opencode.rs:1438`). Um filho travado não herda a janela da tela.

**O relógio do silêncio não é a autoridade.** Vencido, a rota pergunta ao filho —
`Rota::sessao_ocupada` (`opencode.rs:1499`) lê o mapa `sessão → estado` do
`GET /session/status`, e corta apenas quando o filho diz `idle`, quando a sessão não está no
mapa, ou quando ele próprio não responde. Ramo em `opencode.rs:1566`.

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
é queda — por isso `Chegada::Peca(None)` devolve `erros.opencodeCaiuFora` (`opencode.rs:1548`)
em vez de entregar meia resposta como se fosse inteira.

Provas, todas com mutação conferida (cada uma cai sozinha quando a regra correspondente é
invertida):

- `o_turno_da_rota_nao_obedece_ao_prazo_do_controle` (`opencode.rs:3025`) — controle de 300 ms,
  turno de 700 ms, resposta inteira.
- `o_turno_da_rota_le_os_deltas_e_para_na_sessao_ociosa` (`opencode.rs:3058`) — deltas chegam à
  tela e quem fecha é o evento.
- `o_filho_ocupado_passa_pelo_silencio_sem_ser_cortado` (`opencode.rs:3165`) — `busy` **e**
  `retry` atravessam três vencimentos do relógio sem um `/abort`.
- `o_silencio_do_filho_corta_o_turno_e_manda_abortar` (`opencode.rs:3090`) e
  `o_filho_que_nao_diz_o_estado_da_sessao_e_cortado` (`opencode.rs:3195`) — `idle` dito e mapa
  vazio cortam, e o `/abort` sai.
- `o_parar_e_visto_enquanto_o_filho_nao_manda_nada` (`opencode.rs:3128`) — o botão não espera o
  relógio.
- `o_fluxo_que_fecha_no_meio_nao_vira_meia_resposta` (`opencode.rs:3220`).
- `a_rota_nasce_com_o_silencio_do_remoto` (`opencode.rs:3048`).
- `o_turno_real_sobrevive_ao_silencio_do_provedor` (`opencode.rs:2421`, `#[ignore]`) — a cadeia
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

A **conta de tokens** da rota ainda não bate, e a volta medida acima é que mostrou: o parser
procura `session.next.step.ended` (`FIM_DE_PASSO`, `opencode.rs:1058`) e o censo de uma volta
real não viu nenhum evento `session.next.*` — os números vêm em `message.updated`
(`info.tokens`), que a rota hoje ignora. O efeito, nos dois braços: a folha lê
«0 tokens de saída», porque `generated_tokens` e `reused_tokens` saem zerados de
`opencode.rs:1697-1699`, e só `prompt_tokens` tem número — a estimativa local, que o `max`
em `opencode.rs:1696` mantém de pé. Zero é o comportamento honesto de
`um_servidor_que_nao_contou_devolve_zero_e_nao_finge_medida`, mas não é o que o servidor
sabe. Ler `message.updated` é o próximo passo, e ele é separado deste.

## 9. Os dois braços, e o que a máquina faz sozinha (tarefa 31)

Pedido do dono: «validar se a máquina tem instalado, se não tem, fazer instalar... se não tá
rodando, iniciar o opencode de forma automática... só o instalar que tem que ter algum lugar
pro usuário instalar certinho, aí chamamos o melhor modelo opencode grátis». A rota hoje faz
todo o resto sozinha e mostra, na linha da própria rota, os dois braços entre os quais ele
quis escolher.

**Onde mora a escolha.** `Braco::{Placa, Gratis}` (`opencode.rs:443`) e o `Alvo`
(`opencode.rs:476`) que ele nomeia vivem em `<config>/opencode.json` (`ARQUIVO`,
`opencode.rs:434`) como `Preferencias` (`opencode.rs:519`): braço, `provedor/modelo` grátis e
o binário apontado. É arquivo separado do `visao.json`, que responde outra pergunta — *quem*
responde o turno (`Fonte`) — e os dois não se sobrescrevem. `carregar_preferencias`
(`opencode.rs:539`) trata ausente, ilegível e torto como o padrão da casa, que é a **placa**:
um JSON quebrado não manda tráfego para fora sozinho.

**Sem queda automática.** `Alvo::do_braco` (`opencode.rs:505`) devolve a recusa
(`erros.opencodeSemModeloGratis`) quando o braço é grátis e não há par resolvido — nunca o par
da placa. O caminho inverso também não existe: a única lista que a rota percorre sozinha é a
de candidatos da sonda, e ela inteira cabe dentro do braço grátis.

**A cadeia, num clique só.** `opencode_cadeia` (`commands.rs:666`) → `Maquina::erguer`
(`opencode.rs:2173`): descobrir → **levantar o filho** → e só no braço grátis ainda sem modelo
gravado, censo e sonda. A ordem é do filho primeiro porque uma sonda sem porta diria «nada
grátis» quando o que falta é um processo. O que volta é `Cadeia` (`opencode.rs:2218`) com
`falta_instalar` — a única palavra que ainda é da pessoa. O botão «Conferir rota»
(`ServerDialog.tsx:332`) roda a mesma cadeia; «Placa»/«Grátis» (`ServerDialog.tsx:716-736`)
gravam a escolha e conferem na mesma batida (`escolherBraco`, `ServerDialog.tsx:350`), porque o
clique em «grátis» tem de terminar com um modelo que respondeu, não com um botão escolhido.

**Instalar é o passo com cara.** `opencode_instalar` (`commands.rs:687`) → `instalar`
(`opencode.rs:383`) roda `npm install --prefix <local data>/opencode --no-audit --no-fund
opencode-ai` — no prefixo do aplicativo, não `--global`, e sem `--ignore-scripts` justamente
para o postinstall do pacote trazer o binário da plataforma. Ao lado dele existe o outro caminho
que o dono pediu: o campo «Caminho de um opencode já instalado» → `opencode_binario_apontar`
(`commands.rs:656`) → `apontar_binario` (`opencode.rs:1819`), que valida **por versão respondida**
(`ensaiar`), não por nome de arquivo, e desfaz com string vazia. É o que evita baixar 213 MB de
novo quando o executável já existe — medido aqui, o binário apontado
(`.../npm/node_modules/opencode-ai/node_modules/opencode-windows-x64/bin/opencode.exe`) venceu a
procura e a cadeia subiu sem instalar nada.

**O censo do melhor grátis.** `modelos_na_saida` (`opencode.rs:709`) recorta os blocos JSON da
saída de `opencode models --verbose`; `gratis_na_ordem` (`opencode.rs:742`) deixa só o que é
grátis **e** tem `toolcall` — um modelo sem ferramentas não serve ao laço — e ordena por
`altura` (`opencode.rs:737`): ativo antes de beta, depois a janela maior. Medido nesta máquina
em 13/12/2026: **439 modelos · 28 grátis · 24 com ferramentas** (438 `active`, 1 beta), topo
`openrouter/openrouter/auto` (contexto 2 000 000), e o censo levou 2,1 s para 564 131 bytes /
30 375 linhas, com o `PRAZO_CATALOGO` de 20 s (`opencode.rs:76`) de folga. Uma correção que a
medição fez: o comentário antigo dizia que o censo não toca a rede — **toca**. A janela do
processo do censo mostrou uma conexão `Established` para `104.18.11.66:443` durante o pedido, e
o texto em `opencode.rs:778` agora diz isso. É mais um motivo para o censo só rodar no braço
grátis, que já autorizou tráfego de fora.

**A sonda, que é um turno de verdade.** `Maquina::provar` (`opencode.rs:1882`) percorre no
máximo `SONDAS` = 3 (`opencode.rs:81`) candidatos — o gravado primeiro, mesmo fora do catálogo
de hoje (`candidatos_de_sonda`, `opencode.rs:1943`) — e para no primeiro que devolve texto,
gravando-o. Cada sonda é um pedido de fora, então o teto existe para um clique não virar uma
varredura. `PRAZO_SONDA` é 45 s (`opencode.rs:85`) e, vencido, a rota **levanta a bandeira e dá
mais `PRAZO_CONTROLE` ao fluxo** antes de desistir (`opencode.rs:1909-1917`): cortar o futuro na
hora deixaria o filho gerando uma sessão que ninguém mais espera. Quem não respondeu fica
listado na tela («Quem não respondeu», `ServerDialog.tsx:697`) com o motivo do lado.

**A morte da rota.** `provar` cria e larga uma `Rota` por candidato, e cada rota carrega um
`tokio::runtime::Runtime` — solto dentro de um pedido async, o tokio panicou no log do app vivo
com `Cannot drop a runtime in a context where blocking is not allowed`, e a thread pega é a do
aplicativo. O runtime vive agora num `Adeus` (`opencode.rs:1177`) que entrega o `drop` a uma
thread que não é de runtime nenhum, onde o tokio pode esperar os pedidos em voo acabarem. Prova:
`uma_rota_morre_sem_panicar_debaixo_de_outro_runtime` (`opencode.rs:3593`). Mutar o `Adeus` de
volta para um `drop(runtime)` no lugar do `spawn` reproduz a frase exata do pânico — é a prova de
causa, não de coincidência.

**A folha diz o braço** (`etiqueta_da_folha`, `commands.rs:1928`, §4): o `Opencode` respondendo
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

**Garantir na abertura.** `Maquina::garantir` (`opencode.rs:2186`) procura e, sem um binário que
responda versão, instala; cada fase sai em `opencode-garantia` (`:2408`, `Garantia` em `:2413`).
`garantir_opencode` (`commands.rs:750`) segura a mesma trava do botão «Instalar» — dois npm na
mesma pasta brigam pelo `node_modules`. Quem chama é a tela, ao montar: `FaixaOpencode`
(`src/components/FaixaOpencode.tsx`, montada em `App.tsx:2383`), que escuta antes de pedir para
não perder a primeira fase. Achado de primeira, **a faixa não aparece**; instalando, mostra a
última linha do npm ou do download; instalado, diz a versão por 6 s; falhando, diz o motivo com
«Tentar de novo». O botão da folha do servidor continua como refazer à mão.

### 10.1 Provas

| teste | o que prova |
| --- | --- |
| `os_lugares_dos_instaladores_conhecidos_entram_na_procura` (`opencode.rs:2470`) | a lista e a fiação: `~/.opencode/bin/opencode.exe` real está em `candidatos` |
| `a_instalacao_pede_a_versao_medida_e_nao_a_ultima` (`:2490`) | `opencode-ai@1.19.6`, sem `--global`, e a URL `v1.19.6/opencode-windows-x64.zip` |
| `a_fase_da_garantia_tem_a_forma_que_a_tela_le` (`:2513`) | o JSON `{"fase":"pronto","versao",…}` que `FaixaOpencode` lê |
| `o_release_oficial_baixa_extrai_e_responde_a_versao` (`:2530`, `#[ignore]`, rede) | baixou, extraiu e a procura achou `1.19.6` em `<raiz>/bin`, sem o zip no disco — **passou em 4,69 s** com `--ignored` |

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
seria usado. Prova: `a_versao_mais_velha_que_a_medida_e_reconhecida` (`:2503`) — com `1.100.0`,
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
`Continuidade` (`opencode.rs:1433`) e o mapa `Sessoes` (`:1424`, chave `url do filho|conversa`, na
`Maquina`), entregues por `rota_da_conversa` (`:2444`). Numa sessão conhecida e viva
(`sessao_existe`, `:1577`, um `GET /session/{id}` no cliente de controle) vai **só o pedido novo**,
com os blocos vivos colados (memória e IDE); numa sessão nova vai antes a abertura
(`sessao_da_conversa`, `:1588`). A abertura é montada em `continuidade_do_turno`
(`commands.rs:2100`): pastas, resumo e as últimas `TROCAS_NA_ABERTURA = 6` trocas (`:2095`), cada uma
cortada em 1.500 caracteres — o bastante para um filho recém-nascido não recomeçar do zero, sem
reenviar o histórico. Uma segunda volta no mesmo turno manda só o que o laço acrescentou. A sonda
(`provar`) não tem conversa e continua como era: sessão nova, prompt inteiro. O histórico da
sessão passa a ser do `opencode`, que o resume quando enche.

### 11.1 Provas

- `a_conversa_continua_a_mesma_sessao_e_manda_so_o_pedido_novo` (`opencode.rs:3464`), contra o
  filho falso, que agora guarda o corpo de cada `POST .../message`: duas perguntas, **um**
  `POST /session`; a primeira leva abertura e pedido, a segunda só o pedido; o texto renderizado
  inteiro não chega ao filho em nenhuma.
- `a_rota_recebe_o_pedido_e_so_as_ultimas_trocas_na_abertura` (`commands.rs:4201`): pedido com os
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
  `esquecer_sessao` (`opencode.rs:2438`, chamado em `commands.rs:2636`) tira o vínculo daquela
  conversa em qualquer filho, e a próxima pergunta abre sessão nova, já com a abertura sem ecos.

Provas: `a_abertura_da_rota_nao_leva_a_cadeia_de_eco` (`commands.rs:4236`, com a cauda medida) e
`esquecer_a_sessao_tira_so_a_da_conversa` (`opencode.rs:3503`, a conversa `c10` vizinha de `c1`
fica). **M-E1** (o filtro devolvendo sempre `true`) e **M-E2** (`esquecer_sessao` sem efeito)
avermelharam cada um só o seu, e foram revertidas com md5 conferido. O teste do §11.1 usava
«resposta 0»…«resposta 19», que a regra calibrada chama de eco com razão (10 de 11 caracteres de
prefixo comum): os dados do teste foram trocados por respostas que não se repetem, e a regra ficou
como estava. A chamada de `esquecer_sessao` no turno não tem teste próprio — é fiação, e o que a
prova é a próxima pergunta dele pela rota.
