# MCP — as duas portas do mesmo cadastro

Dono: maintainer. Frente sobre o servidor MCP que o próprio aplicativo publica e
sobre o cliente que instala os servidores do catálogo. Cinco defeitos, cada um
visto vermelho antes da correção.

## M1 — um npm que só fala em stderr prendia o instalador para sempre

**Defeito (lido).** `mcp/instalador.rs` lançava o `npm` com stdout e stderr em
canos, lia as linhas do stdout até o fim e **só depois** chamava
`stderr.read_to_string`. O cano de stderr cabe alguns kilobytes: quando o
processo despeja mais que isso, ele para de escrever até alguém ler — e quem
deveria ler estava esperando o `wait()`, que nunca voltava. Um pacote que emite
avisos suficientes travava a instalação indefinidamente, sem cancelamento
possível pelo caminho do `wait`.

**Correção.** A leitura do despejo passa a correr ao lado do laço de stdout
(`instalador.rs:311`, tarefa `tokio::spawn` sobre o `stderr` tomado antes de o
filho ser esperado), e o texto é colhido depois do `wait()` com
`derrame.await.unwrap_or_default()` (`instalador.rs:345`). O cano fecha quando o
processo morre, então a espera termina sozinha; uma tarefa que estourou devolve
stderr vazio e a mensagem volta a cair na saída padrão, o caminho de antes quando
não havia nada para ler. No ramal de cancelamento a tarefa é abortada e o filho
morto antes do `bail!` (`instalador.rs:320-325`).

**Medido.** Vermelho (leitura depois do `wait()`, filho despejando ~1 MB de
stderr): o teste ficou **10,01 s** pendurado e a asserção acusou
`o instalador ficou 10 s pendurado num processo que só despejou stderr` — o teto
de 10 s do próprio teste, não o tempo do instalador. Verde, hoje, com o mesmo
teste: `cd src-tauri && cargo test --lib mcp::instalador` → **19 passaram, 0
falharam, 0 ignored, finished in 0.06 s**.
Teste: `mcp::instalador::testes::um_filho_que_inunda_o_stderr_nao_prende_o_instalador`.

## M2 — o que o grafo desliga continuava vivo na placa publicada

**Defeito (lido).** As ferramentas locais têm duas portas: o laço de conversa
(`computador__ler_arquivo`) e o servidor MCP publicado (`aether__ler_arquivo`).
A allowlist desenhada na tela do grafo vive no cadastro do conector embutido e
era conferida só pelo laço, em `mcp/manager.rs::permitidas` e
`ToolMeta::resolve`. `mcp/servidor.rs` resolvia o efeito e montava o anúncio a
partir de `catalogo_publicado()`, que não consultava cadastro nenhum: com
`computador` recortado para duas ferramentas, o servidor anunciava as 21 e
aceitava a escrita desligada. Não era um segundo gate — era a ausência dele: um
`FullAccess` do cliente bastava para rodar o que o usuário fechou.

**Correção.** O cadastro passa a ser um só objeto dividido com a execução:
`McpManager` guarda `Arc<RwLock<Registry>>` (`manager.rs:97`) e o entrega à
`Execucao` no construtor (`manager.rs:159`), campo declarado em
`execucao.rs:34`. A leitura é `Execucao::permite_local` (`execucao.rs:116`), que
confere a allowlist do conector embutido e responde `false` quando o cadastro não
tem o conector — a mesma resposta de `manager::permitidas`, para o mesmo ato não
ter duas. O servidor usa isso nos três lugares onde fala do catálogo:

- `catalogo_publicado(&execucao)` filtra (`servidor.rs:359`);
- `ferramentas_anunciadas(&execucao)` anuncia o recorte (`servidor.rs:369`);
- `call_tool` resolve o efeito no recorte (`servidor.rs:314`): nome desligado cai
  no ramo que já existia — `erros.ferramentaInexistente`, com a lista das
  ferramentas realmente ligadas. Nenhuma chave de i18n nova, nenhum caminho novo,
  e a lista que devolve o nome errado não entrega capacidade desligada.

A contagem que a tela lê (`Estado.ferramentas`) sai do mesmo recorte
(`servidor.rs:125`, usado em `abrir` e no estado inativo), porque um número que
não bate com o `tools/list` diria "ligada" uma ferramenta que o grafo fechou.

**Medido.** Vermelho, com o cadastro recortado para `["ler_arquivo",
"info_sistema"]`:

```
desligada no grafo não é anúncio: ["ler_arquivo", "listar_pasta", "buscar_texto",
"buscar_memoria", "ler_resultado", "escrever_arquivo", "editar_arquivo",
"criar_pasta", "mover", "apagar", "executar_comando", "info_sistema",
"bancos_listar", "bancos_tabelas", "bancos_colunas", "bancos_consultar",
"bancos_contar", "bancos_inserir", "bancos_atualizar", "bancos_apagar",
"bancos_sql"]
```

21 anunciadas onde o grafo deixou 2, e a escrita chegava ao disco. Verde, hoje:
a mesma asserção passa, o `call_tool` de `escrever_arquivo` responde
`is_error = true` e o arquivo não existe. Testes novo:
`o_recorte_do_grafo_vale_na_placa_publicada` (pelo protocolo, cliente real na
placa de retorno) e `a_contagem_do_estado_e_o_recorte_do_grafo` na frente do
servidor, mais `a_allowlist_do_grafo_decide_o_que_a_execucao_aceita` e
`sem_cadastro_nao_ha_permicao` na execução.
`cd src-tauri && cargo test --lib mcp::servidor` → **11 passaram, 0 falharam,
finished in 0.03 s**; `cargo test --lib mcp::execucao` → **10 passaram, 0
falharam, finished in 0.01 s**.

## M3 — duas escritas concorrentes podiam publicar o corpo uma da outra

**Defeito (lido).** `local/arquivos.rs::escrever_atomico` gravava
`<tronco>.aether-tmp` ao lado do alvo e renomeava. O tronco é o nome sem
extensão, então `LEIA-ME.md` e `LEIA-ME.txt` escreviam no **mesmo** temporário —
e o chat e um cliente MCP na placa de retorno chamam a mesma ferramenta, ao mesmo
tempo. Quem renomeasse primeiro publicaria o corpo da outra.

**Correção.** `temporario_de` (`arquivos.rs:361`) mantém o nome inteiro do alvo —
para um `aether-tmp` perdido na pasta dizer de que arquivo ele era — e acrescenta
pid e um contador estático (`arquivos.rs:355`, `AtomicU64`), único por escrita
dentro do processo. O nome continua derivado do alvo, nunca sorteado às cegas, e
um alvo sem extensão também tem temporário ao lado.

**Medido.** Vermelho: `assert_eq!` dos dois caminhos, e os dois eram literalmente
`p/LEIA-ME.md.aether-tmp`. Verde, hoje:
`cd src-tauri && cargo test --lib local::arquivos` → **32 passaram, 0 falharam,
finished in 0.04 s**. Testes:
`dois_alvos_com_o_mesmo_tronco_tem_temporarios_diferentes` (inclui duas escritas
no mesmo caminho) e `um_alvo_sem_extensao_tem_temporario_ao_lado`; o teste antigo
que conferia um nome fixo virou uma varredura da pasta atrás de qualquer
`aether-tmp` sobrando.

## M4 — um servidor mudo pendurava o botão de conectar para sempre

**Defeito (lido).** `conectar` esperava o aperto de mão e a descoberta de
ferramentas sem relógio nenhum. O laço do rmcp delimita essa espera só pelo
`CancellationToken` (`serve_client_with_lifecycle_and_ct` não tem prazo embutido),
então um servidor que nasce sem falar — o script certo lendo uma entrada que nunca
chega, o binário que abre o socket e fica quieto — deixava a tela girando para
sempre, sem erro nenhum. Não é hipótese: é o caminho que um `npx` mal configurado
faz por padrão.

A nota de reconhecimento que vinha com esta frente alegava outra coisa — que uma
conexão fracassada **vazava um `node.exe` vivo**. **Falso**, lido no fonte
instalado (rmcp 3.10.0, `transport/child_process.rs`): a futura stdio carrega o
`TokioChildProcess`, e o `Drop` dele (`ChildWithCleanup`) mata o filho. Registrar
assim para ninguém "consertar" o que não existe; o defeito real era a falta de
prazo.

**Correção.** `PRAZO_CONEXAO` de 45 s (`manager.rs:1050`) — folgado o bastante
para um `npx` que precisa baixar o pacote, apertado o bastante para não ser a
tela girando. `dentro_do_prazo` (`manager.rs:1060`) recebe o prazo como parâmetro
para a conta poder ser conferida em teste sem esperar 45 s reais, e o erro diz
**qual** servidor ficou calado (`erros.servidorSemResposta`, nos dois idiomas).
Coberto o `dial` (`manager.rs:938`, chamado em `:391` e `:394`) e a descoberta
(`:400`); se a descoberta estoura, o cliente é cancelado antes de devolver o erro. Na saída do aplicativo,
`desligar` (`manager.rs:923`) derruba o servidor publicado e cada conector, e
entra no gancho de `RunEvent::Exit` (`lib.rs:275-280`) com teto próprio de 5 s
(`PRAZO_DESLIGAR`, `lib.rs:286`)
para um servidor teimoso não segurar a janela aberta.

Que o gancho é chamado antes do `cleanup_before_exit()` é lido do fonte do
tauri 2.12.5 (no registro do cargo: `tauri-2.12.5/src/app.rs:1449-1452` — o
`RunEvent::Exit` dispara o callback em `:1451` e só então chama o cleanup em
`:1452`), e o `async_runtime` guarda o runtime do processo
numa `OnceLock` — por isso o `block_on` na saída é seguro, não um acaso.

**Medido.** Vermelho, com o helper ainda parado num `Ok(()) { sleep(5s) }`:
**5,02 s** de espera contra a régua de 50 ms do teste, exatamente a tela girando.
Verde, hoje: `cargo test --lib mcp::manager` → **os dois testes novos passam**,
e a medição do mesmo teste caiu para **0,06 s**. Testes:
`o_servidor_que_nao_responde_devolve_um_erro_em_vezes_de_ficar_pendurado` (o texto
precisa nomear o servidor *e* dizer que não respondeu, para o erro não virar
"falhou" genérico) e `o_servidor_que_responde_passa_pela_regua_inteiro` (a régua
não pode cortar quem fala a tempo).

**ALEGADO, não medido aqui:** o gancho de saída e os 45 s contra um servidor
realmente mudo exigem fechar a janela do aplicativo, o que estava proibido nesta
passagem. O que está medido é o `dentro_do_prazo` com prazos de teste; o valor
`45` é escolha documentada, não algo que a suíte espera.

## M5 — o servidor caía e a conexão aberta continuava sendo atendida

**Defeito (lido).** `aceitar` ouvia a placa e, para cada soquete aceito, chamava
`tokio::spawn` sem registrar a tarefa em lugar nenhum. `fechar` (`servidor.rs:197`)
promete outra coisa — "cancela o laço de aceitação, espera a tarefa sair e só então
solta a porta" — e essa promessa só alcançava o laço: a tarefa do listener
(`servidor.rs:204`) voltava, o `fechar` devolvia `true`, a tela registrava
"parado", e uma conexão aberta antes do fecho continuava viva dentro de uma tarefa
órfã. Pior: aquela tarefa não selecionava o `CancellationToken` nenhum — o
cancelamento era conferido entre aceitações, nunca dentro de uma conexão — então
um cliente keep-alive com a soquete de pé era servido para sempre por um servidor
que o aplicativo já declarava derrubado, ainda autenticado pelo token antigo que a
tela esqueceu. Não é só higiene: `desligar` do aplicativo tem 5 s para derrubar o
gerente inteiro (`lib.rs:278`) e o servidor MCP é uma das coisas que ele derruba.

**Correção.** O conjunto de conexões passa a ser do laço, e o laço é esperado:

- `conexoes: tokio::task::JoinSet<()>` criado no topo do `aceitar`
  (`servidor.rs:425`) e dreno antes de devolver (`servidor.rs:439`);
- `conectar` (`servidor.rs:445`) registra em vez de soltar: `conexoes.spawn`
  (`servidor.rs:460`). Um erro de aceitação continua sendo um pacote fora do
  lugar, não a morte do servidor — o `let Ok(..) else { return }` preserva o
  comportamento que já existia no `match` antigo (`servidor.rs:452`);
- cada conexão também cai com o servidor: o `serve_connection` entra num
  `tokio::select!` ao lado de `parada.cancelled()` (`servidor.rs:465-490`),
  porque uma soquete pendurada no meio de um pedido não é razão para o fecho não
  acontecer;
- as que terminam saem do conjunto enquanto o laço ainda aceita
  (`servidor.rs:434`), senão a lista só cresceria até o `fechar`;
- `drenar` (`servidor.rs:498`) espera o que está em curso com teto
  (`PRAZO_DRENO`, 2 s em `servidor.rs:412`) e, estourado, corta o resto com
  `conexoes.shutdown()` (`servidor.rs:504`) — o `fechar` do aplicativo não fica
  refém de um cliente mudo do outro lado da loopback. Os dois segundos cabem nos
  cinco de `PRAZO_DESLIGAR` (`lib.rs:286`) com folga, e é por isso que o valor é 2.

**Medido.** Vermelho, com o teste da árvore contra o comportamento de antes (spawn
solto, sem `parada` e sem dreno):
`cd src-tauri && cargo test --lib mcp::servidor::tests::fechar_corta` →
**`test result: FAILED. 0 passed; 1 failed; finished in 2.13 s`**, pânico
`fechar devolveu com a conexão em curso viva: nada chegou e nada foi fechado`.
Verde, hoje: `cargo test --lib mcp::servidor` → **12 passaram, 0 falharam,
finished in 0.12 s**.

O teste (`fechar_corta_a_conexao_que_ja_estava_aberta`, `servidor.rs:758`) é
auto-provado de propósito, nas três leituras que faz:

1. um `GET /mcp` com o bearer precisa **ser respondido** antes do `fechar` — sem
   isso o teste passaria pelo motivo errado, porque a soquete nunca teria chegado
   ao servidor;
2. a conexão tem de continuar **de pé** depois da resposta — uma queda antes do
   fecho não deixaria nada para drenar, e o verde seria a porta do SO;
3. depois de `fechar`, o que decide é o que o **cliente lê** (EOF ou reset), não o
   que a tarefa do laço devolve.

A segunda leitura é um laço tolerante porque foi medida, não suposta: um `GET`
na placa responde `405 Method Not Allowed` com `content-length: 18` e o corpo
chega numa leitura posterior. Uma asserção ingênua de "o servidor não empurra
nada sem pedido" reprovava um servidor correto — o `assert!(!caiu, ...)` da
árvore só conta FIN ou reset como queda.

**Correção de nota anterior.** Esta frente estava registrada como pendência "só
verificável com o app aberto". **Falso**: `publicador()` + `abrir()` já exercitam
o laço inteiro numa porta efêmera de loopback, pelo mesmo caminho do teste antigo
`abrir_e_idempotente_e_fechar_solta_a_porta`. O que continua **ALEGADO**, e não
medido aqui: o estouro do teto de 2 s contra um `tools/call` comprido de verdade e
o `desligar` dentro dos 5 s reais de `lib.rs:278` (o teto é `PRAZO_DESLIGAR`,
`lib.rs:286`) — o teste fecha uma conexão que
não está no meio de um trabalho, então o ramo do `shutdown()` é lido do fonte, não
cronometrado.

## M6 — o Parar devolvia a conversa e o `cmd` ficava escrevendo na pasta

**Defeito (medido antes de tocar no código).** A cadeia de cancelamento termina em
`bloqueante_cancelavel` (`execucao.rs:325`), que corta a **espera** do
`spawn_blocking` e não o trabalho: derrubar o `JoinHandle` não mata um
`std::process::Command` — é o que o teste `cancelamento_encerra_a_espera_do_spawn_blocking_sem_matar_o_processo`
(`execucao.rs:764`) declara verde, e ele continua verde hoje. Faltava o ramo local
ter a própria alça, e `local::executar` era o único chamador de
`bloqueante_cancelavel` sem predicado nenhum (o ramo de bancos já tinha o seu desde
a §6 de `BANCOS.md`). Medi com um teste temporário na porta, comando
`ping -n 6 127.0.0.1 >nul & echo vive > marca.txt`, `tempoLimite: 30`, cancelamento
aos 400 ms:

```text
MEDIDA espera_da_espera=0ms futuro_ok=true erro=Some("pedido cancelado")
MEDIDA marca_existe=true conteudo=Some("vive \r\n")
```

O turno voltou em zero centésimos — e cinco segundos depois o comando, intacto,
tinha escrito na pasta concedida. Não era um cartão atrasado na tela: era um
processo filho fazendo trabalho de um turno que o aplicativo já enterrava, com os
direitos daquele cadastro na mão.

**Correção.** O mesmo formato que a §6 usou no SQLite — um predicado emprestado, o
módulo local sem saber o que é turno:

- `local::Parada` (`local/mod.rs:43`) é o alias estrutural
  `Arc<dyn Fn() -> bool + Send + Sync>`, duplicado de propósito: `local` não passa
  a depender de `bancos::motor` por causa de um tipo.
- `local::executar` ganhou o último parâmetro (`local/mod.rs:351-358`) e o entrega só ao
  ramo que espera um processo: `"executar_comando" => terminal::executar_com_parada(&args, pastas, parada)`
  (`local/mod.rs:375`). Os outros doze braços continuam sem receber nada porque não há
  o que cortar neles — `ler_arquivo` volta quando o disco volta. (Na manhã desta
  roda eram treze com um vazio: `buscar_na_web` passou a receber o predicado à
  tarde, `local/mod.rs:382`, e o braço saiu desta lista no §15 de `REDE.md`.)
- `terminal::executar_com_parada` (`local/terminal.rs:97`) é a função de verdade e
  `terminal::executar` (`local/terminal.rs:89`) virou o wrapper `None`, o que deixou as
  sete chamadas existentes de `executar` no arquivo apontando para o mesmo caminho,
  sem tocar nelas.
- A checagem está dentro do laço de 30 ms (`PASSO`, `local/terminal.rs:22`), no ramo
  `Ok(None)` (`local/terminal.rs:158-162`) — ali o filho está provado vivo, e é isso que
  distingue a parada de uma conferência na entrada, que só adiaria a ida. Estourado
  o prazo (`local/terminal.rs:163`) ou cancelado o turno, o mesmo `encerrar` derruba a
  árvore: no Windows é `taskkill /T /F /PID` (`local/terminal.rs:70-81`), que mata o `cmd`
  e os netos; matar só o processo direto deixaria um `npm` rodando escondido.
- Devolver `Err(erros.pedidoCancelado)` (`local/terminal.rs:181-183`) em vez de um campo
  `cancelado` em `Vista::Comando`: a chave já existe (`locales/pt-BR.json:944`), o
  contrato da frente não muda, e o cartão não corre o risco de desenhar como
  resultado uma saída lida pela metade — os tubos nem são drenados nesse ramo.
- A fiação: `execucao.rs:304-305` converte o `CancellationToken` do turno no
  predicado e `execucao.rs:313` o entrega.

**Mutantes (três, cada um matando a metade que o teste dele afirma).**

A — a checagem arrancada do laço (a forma de antes, com `let _ = parada;` no lugar
para o `cargo` não avisar):

```text
test local::terminal::tests::a_parada_e_ouvida_enquanto_o_comando_ainda_rodava ... FAILED
  panicked at src\local\terminal.rs:376: a parada não cortou: o comando rodou até o fim
test result: FAILED. 0 passed; 1 failed; finished in 5.15s
test mcp::execucao::tests::o_parar_derruba_o_processo_do_comando ... FAILED
  panicked at src\mcp\execucao.rs:871: o comando sobreviveu ao Parar e escreveu a marca
test result: FAILED. 0 passed; 1 failed; finished in 1.75s
```

(O pânico sai em `:376` porque a árvore do mutante tem seis linhas a menos ali
dentro; na de hoje a mesma linha é `local/terminal.rs:382`.) Os 5,15 s do primeiro são o
`ping -n 6` inteiro, e é exatamente esse inteiro que o teste recusa.

B — a checagem fica, o `encerrar` do ramo cancelado sai: o terminal devolve
`pedido cancelado` em 0,05 s e o teste dele **passa**, porque ele afirma que a
parada foi lida no meio da espera, não que o processo morreu. A porta é que pega:
`FAILED ... execucao.rs:871: o comando sobreviveu ao Parar e escreveu a marca`,
1,74 s.

C — o terminal inteiro certo e a fiação devolvendo `None` no lugar de
`Some(parada)`: `local::terminal` → **12 passed em 1,21 s** e a porta → **FAILED**
no mesmo `:871`, 1,74 s. É por isso que o teste mora depois de `ferramenta_cancelavel`
e não só dentro de `local/terminal.rs`: é ali que o argumento se perde.

**Verde medido (a árvore de hoje).**

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib local::terminal
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 867 filtered out; finished in 1.20s
$ cd "C:/Aether AI/src-tauri" && cargo test --lib mcp
test result: ok. 89 passed; 0 failed; 0 ignored; 0 measured; 790 filtered out; finished in 1.75s
$ cd "C:/Aether AI/src-tauri" && cargo test --lib bancos
test result: ok. 104 passed; 0 failed; 4 ignored; 0 measured; 771 filtered out; finished in 1.54s
$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test result: ok. 867 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 8.67s
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets                        → 0 linhas "warning"
$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets --features oracle-real → 0 linhas "warning"
$ cd "C:/Aether AI" && npm run build → ✓ built in 710ms, chunk de entrada 77747 B <= teto 160000 B
```

12+867 = 89+790 = 104+4+771 = 879 = 867+12: o censo bate nos três recortes. Os dois
`cargo check` saem de rebuilds forçados (os três arquivos tocados antes de cada um,
com `Checking aether` impresso antes do `Finished`): check com cache não mede aviso.

**O que a parada ainda não fazia aqui.** Ela era aceita por `local::executar` e
obedecida por um ramo. `web::buscar` (`local/web.rs:916`, despachada em `local/mod.rs:382`)
corria até o `PRAZO_GERAL` de 15 s (`web.rs:97`) sem olhar quem chamou — a roda da
mesma tarde fechou esse ramo, com cinco mutantes, no §15 de `REDE.md`. Nos cinco
motores de banco de rede a §6 de `BANCOS.md` continua declarando o mesmo: `block_on`
até o fim, sem `select!` por dentro de `esperar_prazo` nos quatro que o têm. O que
mudou aqui é o único ramo local que deixava um processo vivo depois do Parar — que
é o ramo que escreve.

## Gates

`cd src-tauri && cargo test --lib` → **548 passaram, 0 falharam, 11 ignored,
finished in 4.60 s** (eram 544; os quatro novos são os testes de M2).
`npm run build` → **OK**, sem novos avisos.

Quarta passagem (medido 2026-11-20, com M4 na árvore):
`cd src-tauri && cargo test --lib` → **558 passaram, 0 falharam, 11 ignored,
finished in 4.98 s**; o recorte `mcp::manager` são **4 testes, 0,06 s**.
`cargo check --all-targets` → **zero avisos**.

Quinta passagem (medido 2026-11-20, com M5 na árvore):
`cd src-tauri && cargo test --lib` → **559 passaram, 0 falharam, 11 ignored,
finished in 4.22 s** (o um novo é o teste de M5); `cargo test --lib mcp::servidor`
→ **12 passaram, 0 falharam, finished in 0.12 s**.
`cargo check --all-targets` → **zero avisos, zero erros**; `npm run build` →
**OK, sem aviso** (`✓ built in 176 ms`).

## Sexta leitura (2026-12-01): os ponteiros re-derivados

Cada `arquivo:NNN` deste dossiê foi re-aberto contra a árvore de hoje. O que
estava velho e foi corrigido no corpo do texto: `manager.rs:80`/`138` → `:97`/`:159`
(o campo `registry` e o `Execucao::nova` que o recebe), `execucao.rs:30`/`112` →
`:34`/`:116`, `servidor.rs:358`/`368`/`313` → `:359`/`:369`/`:314`,
`servidor.rs:198` → `:197`, `:424`/`:438` → `:425`/`:439`, `:430` → `:434`,
`:494`/`:408`/`:500` → `:498`/`:412`/`:504`, `:709` → `:758`,
`manager.rs:721`/`731`/`354`/`361`/`633` → `:1050`/`:1060`/`:938` (com as chamadas
em `:391` e `:394`)/`:400`/`:923`, e os três `lib.rs` → `:275-280`, `:278`, `:286`.
Nenhum deles apontava para uma linha inexistente: apontava para outra coisa do mesmo
arquivo, que é o erro que o `cargo` não vê.

As portas de hoje, medidas antes de escrever este parágrafo:

```
$ cd src-tauri && cargo test --lib mcp
test result: ok. 88 passed; 0 failed; 0 ignored; 0 measured; 782 filtered out; finished in 0.15s
$ cargo test --lib mcp::servidor
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 857 filtered out; finished in 0.12s
$ cargo test --lib mcp::manager
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 857 filtered out; finished in 0.08s
```

88 + 782 = 870, o censo da suíte inteira **naquela árvore** — com M6, abaixo, ele
passou a 879 e as portas medidas são as daquele bloco, não as de agora. O recorte `mcp::manager` saiu de 4 para
13 e `mcp::servidor` de 12 para 13 desde a quinta passagem — os testes novos são
das rodadas seguintes, não desta lista de correções. Continua sem medição o que
o M5 já declarava: nenhum servidor MCP real foi conectado e nenhuma janela foi
aberta.

## Sétima leitura (2026-12-16): a superfície de IPC morta sai do núcleo

**O que estava pendente.** `FRONT2.md:286-296` e o item 2 da lista de follow-up
(`FRONT2.md:479-481`) registravam quatro comandos sem chamador na frente —
`connector_tools`, `tool_catalog`, `resolve_intent`, `chat_history` — e
entregavam o assunto à auditoria do núcleo, porque `src-tauri/` era intocável
naquela frente. O item nunca chegou ao `PLANO.md`: A9 trata de
`Motor::versao`/`Ggml::versao`, não destes quatro.

**O que foi medido antes de mexer.** Censo dos registros de `lib.rs` contra a
frente: 183 comandos registrados, quatro sem nenhum `invoke("…")` em `src/` —
exatamente os quatro nomeados acima. A cadeia que só eles mantinham viva, lida
linha a linha:

| peça | onde estava | quem mais usa |
|---|---|---|
| `connector_tools` → `McpManager::tools` | `commands.rs:193` | `tools` tem outros chamadores (`all_tools`, `anunciadas`) — **fica** |
| `tool_catalog` → `McpManager::catalog` | `commands.rs:198`, `manager.rs:324` | nenhum outro — **sai** |
| `resolve_intent` → `search_tools` → `intent::rank` | `commands.rs:203`, `manager.rs:315`, `intent.rs:13` | `rank` só tinha este chamador — **sai** |
| `chat_history` → `session::trava_historico` | `commands.rs:1468`, `session.rs:575` | a trava tem quinze chamadores — **fica** |
| `mcp/catalog.rs` (`CatalogBudget`, `CatalogEntry`, `render`, `estimate_tokens`) | 140 linhas, 6 testes | `render` só era chamado por `manager.rs:335` — **sai** |
| `mcp/intent.rs` (`tokens`, `rank`) | 117 linhas, 7 testes | só `manager.rs:321` — **sai** |

`crate::ai::catalog` é outro catálogo — o dos modelos GGUF — e não foi tocado: as
cinquenta e tantas citações a `catalog::` nesse sentido são dele, e a varredura
que separou as duas coisas foi lida antes de qualquer `rm`.

**O que saiu.** Os quatro `#[tauri::command]` de `commands.rs` e os quatro
registros de `lib.rs`; `McpManager::search_tools` e `McpManager::catalog`
(`manager.rs:315-336`) com o `use super::catalog::{CatalogBudget, CatalogEntry,
render}` (`manager.rs:2`); os módulos `mcp/catalog.rs` e `mcp/intent.rs`, com os
`pub mod` e o `pub use catalog::{CatalogBudget, CatalogEntry}` de `mcp/mod.rs`
(16 linhas para 12); e o `use crate::mcp::catalog::CatalogBudget` de
`commands.rs:20`. Antes de apagar os dois arquivos, os dois foram conferidos em
`git ls-files --error-unmatch` e limpos no índice — a remoção é reversível pelo
git, não só por cópia.

**Os comentários que citavam o comando morto.** Três doc comments usavam
`chat_history` como exemplo de comando síncrono que lê a trava do histórico sem
`Result` na assinatura: `state.rs:25-26`, `ai/session.rs:570` e
`ai/session.rs:1669`. O que sobra vivo é `ai_status` (`commands.rs:1181`,
síncrono, sem `Result`, lendo `trava_historico(&ai.history).len()` em
`commands.rs:1194`) e `adaptadores_estado` (`commands.rs:3355`). Os três foram
reescritos para citar só o que existe — um comentário que aponta para um comando
apagado é o mesmo erro que o `cargo` não vê, citado na sexta leitura acima.

**A guarda do censo** — `todo_comando_registrado_tem_um_chamador_na_frente`
(`commands.rs:4610`) lê os `commands::<nome>,` de `src/lib.rs` com a linha de cada
registro, caminha `src/**/*.ts{,x}` e exige que o nome apareça entre aspas em
algum deles. Os dois andares têm piso de sanidade (150 registros, 50 arquivos da
frente) para que um leitor quebrado não passe vermelho por não ler nada. Medido
hoje:

```
$ cd src-tauri && cargo test --lib commands::tests::todo_comando_registrado_tem_um_chamador_na_frente -- --nocapture
179 comandos registrados em lib.rs, todos pedidos literalmente em 77 arquivos da frente
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1512 filtered out
```

Mutação dita no comentário do teste e provada na mão: `comando_fantasma`
registrado em `lib.rs:315` sem nenhum `invoke` na frente deixa o teste vermelho
com o registro nomeado —

```
comandos registrados sem chamador na frente:
src/lib.rs:315 registra comando_fantasma, que nenhum arquivo da frente pede
```

— e os dois arquivos voltam byte por byte (sha256 `3d193f50…` de `lib.rs` e
`2dc1e1cf…` de `commands.rs`, antes e depois). O limite da guarda é honesto: um
comando chamado com o nome montado em runtime não seria visto. Hoje nenhum é.

**Gate.** `cargo test --lib` → **1478 passaram, 0 falharam, 35 ignored**: 1477
depois de saírem os 13 testes dos dois módulos mortos (6 de `catalog.rs`, 7 de
`intent.rs`), mais 1 da guarda nova. `cargo check --all-targets` → zero warnings,
zero erros. `npm run build` → OK (`✓ built in 866 ms`, chunk de entrada 120102 B
≤ teto 160000 B).

**Registros que não foram reescritos.** `CONC2.md:69` e `CONC2.md:185` citam
`chat_history` com os ponteiros daquela árvore (`commands.rs:773`); são o censo
de um lote fechado e continuam dizendo o que foi medido então. O que mudou é o
hoje, e é este parágrafo que o diz.
