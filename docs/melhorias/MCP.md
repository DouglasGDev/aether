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
`Execucao` no construtor (`manager.rs:165`), campo declarado em
`execucao.rs:37`. A leitura é `Execucao::permite_local` (`execucao.rs:208`), que
confere a allowlist do conector embutido e responde `false` quando o cadastro não
tem o conector — a mesma resposta de `manager::permitidas`, para o mesmo ato não
ter duas. O servidor usa isso nos três lugares onde fala do catálogo:

- `catalogo_publicado(&execucao)` filtra (`servidor.rs:359`);
- `ferramentas_anunciadas(&execucao)` anuncia o recorte (`servidor.rs:374`);
- `call_tool` resolve `ferramenta.efeito` no recorte (`servidor.rs:319`): nome desligado cai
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

**Correção.** `temporario_de` (`arquivos.rs:532`) mantém o nome inteiro do alvo —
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

**Correção.** `PRAZO_CONEXAO` de 45 s (`manager.rs:1095`) — folgado o bastante
para um `npx` que precisa baixar o pacote, apertado o bastante para não ser a
tela girando. `dentro_do_prazo` (`manager.rs:1105`) recebe o prazo como parâmetro
para a conta poder ser conferida em teste sem esperar 45 s reais, e o erro diz
**qual** servidor ficou calado (`erros.servidorSemResposta`, nos dois idiomas).
Coberto o `dial` (`manager.rs:967`, chamado em `:383` e `:386`) e a descoberta
(`:408`); se a descoberta estoura, o cliente é cancelado antes de devolver o erro. Na saída do aplicativo,
`desligar` (`manager.rs:952`) derruba o servidor publicado e cada conector, e
entra no gancho de `RunEvent::Exit` (`lib.rs:503-508`) com teto próprio de 5 s
(`PRAZO_DESLIGAR`, `lib.rs:536`)
para um servidor teimoso não segurar a janela aberta.

Que o gancho é chamado antes do `cleanup_before_exit()` é lido do fonte do
tauri 2.12.5 (no registro do cargo: as linhas 1449 a 1452 de `tauri-2.12.5/src/app.rs` — o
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
(`servidor.rs:203`) voltava, o `fechar` devolvia `true`, a tela registrava
"parado", e uma conexão aberta antes do fecho continuava viva dentro de uma tarefa
órfã. Pior: aquela tarefa não selecionava o `CancellationToken` nenhum — o
cancelamento era conferido entre aceitações, nunca dentro de uma conexão — então
um cliente keep-alive com a soquete de pé era servido para sempre por um servidor
que o aplicativo já declarava derrubado, ainda autenticado pelo token antigo que a
tela esqueceu. Não é só higiene: `desligar` do aplicativo tem 5 s para derrubar o
gerente inteiro (`lib.rs:278`) e o servidor MCP é uma das coisas que ele derruba.

**Correção.** O conjunto de conexões passa a ser do laço, e o laço é esperado:

- `conexoes: tokio::task::JoinSet<()>` criado no topo do `aceitar`
  (`servidor.rs:430`) e `drenar` antes de devolver (`servidor.rs:444`);
- `conectar` (`servidor.rs:451`) registra em vez de soltar: `conexoes.spawn`
  (`servidor.rs:466`). Um erro de aceitação continua sendo um pacote fora do
  lugar, não a morte do servidor: o `let Ok(..) else { return }` dentro do
  `conectar` (`servidor.rs:458`) preserva o comportamento do `match` antigo;
- cada conexão também cai com o servidor: o `serve_connection` entra num
  `tokio::select!` ao lado de `parada.cancelled()` (`servidor.rs:471-496`),
  porque uma soquete pendurada no meio de um pedido não é razão para o fecho não
  acontecer;
- as que terminam saem do conjunto enquanto o laço ainda aceita
  (`servidor.rs:439`), senão a lista só cresceria até o `fechar`;
- `drenar` (`servidor.rs:503`) espera o que está em curso com teto
  (`PRAZO_DRENO`, 2 s em `servidor.rs:417`) e, estourado, corta o resto com
  `conexoes.shutdown()` (`servidor.rs:509`) — o `fechar` do aplicativo não fica
  refém de um cliente mudo do outro lado da loopback. Os dois segundos cabem nos
  cinco de `PRAZO_DESLIGAR` (`lib.rs:536`) com folga, e é por isso que o valor é 2.

**Medido.** Vermelho, com o teste da árvore contra o comportamento de antes (spawn
solto, sem `parada` e sem dreno):
`cd src-tauri && cargo test --lib mcp::servidor::tests::fechar_corta` →
**`test result: FAILED. 0 passed; 1 failed; finished in 2.13 s`**, pânico
`fechar devolveu com a conexão em curso viva: nada chegou e nada foi fechado`.
Verde, hoje: `cargo test --lib mcp::servidor` → **12 passaram, 0 falharam,
finished in 0.12 s**.

O teste (`fechar_corta_a_conexao_que_ja_estava_aberta`, `servidor.rs:768`) é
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
o `desligar` dentro dos 5 s reais de `lib.rs:508` (o teto é `PRAZO_DESLIGAR`,
`lib.rs:536`) — o teste fecha uma conexão que
não está no meio de um trabalho, então o ramo do `shutdown()` é lido do fonte, não
cronometrado.

## M6 — o Parar devolvia a conversa e o `cmd` ficava escrevendo na pasta

**Defeito (medido antes de tocar no código).** A cadeia de cancelamento termina em
`bloqueante_cancelavel` (`execucao.rs:563`), que corta a **espera** do
`spawn_blocking` e não o trabalho: derrubar o `JoinHandle` não mata um
`std::process::Command` — é o que o teste `cancelamento_encerra_a_espera_do_spawn_blocking_sem_matar_o_processo`
(`execucao.rs:1556`) declara verde, e ele continua verde hoje. Faltava o ramo local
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

- `local::Parada` (`local/mod.rs:49`) é o alias estrutural
  `Arc<dyn Fn() -> bool + Send + Sync>`, duplicado de propósito: `local` não passa
  a depender de `bancos::motor` por causa de um tipo.
- `local::executar` ganhou o último parâmetro (`local/mod.rs:405-411`) e o entrega só ao
  ramo que espera um processo: `"executar_comando" => terminal::executar_com_parada(&args, pastas, parada)`
  (`local/mod.rs:429`). Os outros doze braços continuam sem receber nada porque não há
  o que cortar neles — `ler_arquivo` volta quando o disco volta. (Na manhã desta
  roda eram treze com um vazio: `buscar_na_web` passou a receber o predicado à
  tarde, `local/mod.rs:454`, e o braço saiu desta lista no §15 de `REDE.md`.)
- `terminal::executar_com_parada` (`local/terminal.rs:208`) é a função de verdade e
  `terminal::executar` (`local/terminal.rs:200`) virou o wrapper `None`, o que deixou as
  sete chamadas existentes de `executar` no arquivo apontando para o mesmo caminho,
  sem tocar nelas.
- A checagem está dentro do laço de 30 ms (`PASSO`, `local/terminal.rs:22`), no ramo
  `Ok(None)` (`local/terminal.rs:277-282`) — ali o filho está provado vivo, e é isso que
  distingue a parada de uma conferência na entrada, que só adiaria a ida. Estourado
  o prazo (`local/terminal.rs:285`) ou cancelado o turno, o mesmo `encerrar` derruba a
  árvore: no Windows é o job object (`local/terminal.rs:187-190`, `Arvore::cortar` em
  `:157`), que derruba a lista inteira de uma vez; o `taskkill /T /F` de antes abortava no
  primeiro processo que não matava e deixava um `npm` rodando escondido.
- Devolver `Err(erros.pedidoCancelado)` (`local/terminal.rs:303-305`) em vez de um campo
  `cancelado` em `Vista::Comando`: a chave `erros.pedidoCancelado` já existe (`locales/pt-BR.json:1448`), o
  contrato da frente não muda, e o cartão não corre o risco de desenhar como
  resultado uma saída lida pela metade — os tubos nem são drenados nesse ramo.
- A fiação: o token do turno vira `parada` (`execucao.rs:523`)
  e vai ao ramo do terminal na linha 531 do mesmo arquivo.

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

(O pânico saiu em `:376` porque a árvore do mutante tinha seis linhas a menos ali
dentro e o arquivo da época era outro; na de hoje a mesma linha é `local/terminal.rs:650`.) Os 5,15 s do primeiro são o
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
obedecida por um ramo. `web::buscar` (`local/web.rs:922`, despachada em `local/mod.rs:454`)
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

Cada `arquivo:NNN` deste dossiê foi re-aberto contra a árvore daquele dia. O que
estava velho subiu no corpo do texto: as linhas 80 e 138 de `manager.rs` foram para
97 e 159 (o campo `registry` e o `Execucao::nova` que o recebe), as 30 e 112 de
`execucao.rs` para 34 e 116, as 358, 368 e 313 de `servidor.rs` para 359, 369 e 314,
a 198 para 197, as 424 e 438 para 425 e 439, a 430 para 434, as 494, 408 e 500 para
498, 412 e 504, a 709 para 758, as linhas 721, 731, 354, 361 e 633 de `manager.rs`
para 1050, 1060, 938 (com as chamadas em 391 e 394), 400 e 923, e os três `lib.rs`
para 275-280, 278 e 286. Nenhum deles apontava para uma linha inexistente: apontava
para outra coisa do mesmo arquivo, que é o erro que o `cargo` não vê. A passagem de
2026-12-19 re-derivou a lista inteira de novo — os números acima são os daquela
tarde, e o corpo do texto é o que traz os de hoje.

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

| peça | onde estava (linha da árvore do registro, dita como prosa) | quem mais usa |
|---|---|---|
| `connector_tools` → `McpManager::tools` | linha 193 de `commands.rs` | `tools` tem outros chamadores (`all_tools`, `anunciadas`) — **fica** |
| `tool_catalog` → `McpManager::catalog` | linha 198 de `commands.rs`, linha 324 de `manager.rs` | nenhum outro — **sai** |
| `resolve_intent` → `search_tools` → `intent::rank` | linha 203 de `commands.rs`, linha 315 de `manager.rs`, linha 13 de `intent.rs` | `rank` só tinha este chamador — **sai** |
| `chat_history` → `session::trava_historico` | linha 1465 de `commands.rs`, linha 668 de `session.rs` | a trava tem quinze chamadores — **fica** |
| `mcp/catalog.rs` (`CatalogBudget`, `CatalogEntry`, `render`, `estimate_tokens`) | 140 linhas, 6 testes | `render` só era chamado pela linha 335 de `manager.rs` — **sai** |
| `mcp/intent.rs` (`tokens`, `rank`) | 117 linhas, 7 testes | só a linha 321 de `manager.rs` — **sai** |

`crate::ai::catalog` é outro catálogo — o dos modelos GGUF — e não foi tocado: as
cinquenta e tantas citações a `catalog::` nesse sentido são dele, e a varredura
que separou as duas coisas foi lida antes de qualquer `rm`.

**O que saiu.** Os quatro `#[tauri::command]` de `commands.rs` e os quatro
registros de `lib.rs`; `McpManager::search_tools` e `McpManager::catalog`
(as linhas 315 a 336 de `manager.rs` naquela árvore) com o `use super::catalog::
{CatalogBudget, CatalogEntry, render}` da linha 2 dele; os módulos `mcp/catalog.rs` e `mcp/intent.rs`, com os
`pub mod` e o `pub use catalog::{CatalogBudget, CatalogEntry}` de `mcp/mod.rs`
(16 linhas para 12); e o `use crate::mcp::catalog::CatalogBudget` de
`commands.rs:20`. Antes de apagar os dois arquivos, os dois foram conferidos em
`git ls-files --error-unmatch` e limpos no índice — a remoção é reversível pelo
git, não só por cópia.

**Os comentários que citavam o comando morto.** Três doc comments usavam
`chat_history` como exemplo de comando síncrono que lê a trava do histórico sem
`Result` na assinatura: as linhas 25 e 26 de `state.rs` e as linhas 570 e 1669 de
`ai/session.rs`, todas da árvore daquele dia. O que sobra vivo é `ai_status`
(`commands.rs:1182`), síncrono, sem `Result`, lendo o `.len()` de
`trava_historico(&ai.history)` na linha 1195 dele, e `adaptadores_estado`
(`commands.rs:3485`). Os três foram
reescritos para citar só o que existe — um comentário que aponta para um comando
apagado é o mesmo erro que o `cargo` não vê, citado na sexta leitura acima.

**A guarda do censo** — `todo_comando_registrado_tem_um_chamador_na_frente`
(`commands.rs:4738`) lê os `commands::<nome>,` de `src/lib.rs` com a linha de cada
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
registrado no `invoke_handler` de `src-tauri/src/lib.rs:314`, sem nenhum `invoke` na frente, deixa o teste vermelho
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
`chat_history` com a linha 773 daquela árvore no `commands.rs`; são o censo
de um lote fechado e continuam dizendo o que foi medido então. O que mudou é o
hoje, e é este parágrafo que o diz.

## Oitava leitura (2026-12-16): menção literal não é chamada

**O que estava pendente.** A sétima leitura deixou a guarda segurando 179
comandos com **menção literal** na frente (`MCP.md:438-449`). A pergunta que
faltava era outra: menção literal é chamada? Medida em `HEAD`, não. Sete
comandos registrados tinham na frente um wrapper da `api.ts` que ninguém chama —
e o wrapper já é o nome entre aspas que a varredura procura, então os sete
passaram verdes. O buraco era da guarda, não do censo.

**O censo.** `git grep -n "<wrapper>(" HEAD -- src`, sem `src/lib/api.ts`:
nenhuma chamada para nenhum dos sete.

| comando | wrapper em `HEAD:src/lib/api.ts` | o que a informação já tinha | decisão |
|---|---|---|---|
| `terminal_listar` | `:219` | nada: a lista nunca era lida | capacidade — ganha tela |
| `canais_definir_instrucoes` | `:267` | nada: só a ordem **por sessão** era gravável | capacidade — ganha tela |
| `opencode_perguntar` | `:293` | nada: só a sonda da cadeia existia | capacidade — ganha tela |
| `voz_falar` | `:311` | nada: os ajustes eram salvos, nunca ditos | capacidade — ganha tela |
| `opencode_catalogar` | `:284` | `opencode_cadeia` já devolve o censo — `CadeiaOpencode` em `src/lib/types.ts:198` | redundante — sai |
| `opencode_provar` | `:285` | `opencode_cadeia` já devolve a prova — `CadeiaOpencode` em `src/lib/types.ts:199` | redundante — sai |
| `ide_vigia_estado` | `:242` | `ide_vigia_ligar`/`desligar` já devolvem a situação e `ide_vigia_ouvir` os lotes | redundante — sai |

`canais_definir_instrucoes_sessao` (`:273`) não estava na lista: tinha chamador
em `HEAD:src/components/CanaisDialog.tsx:300`.

**As três que saíram.** O `#[tauri::command]` de `commands.rs`, o registro de
`src-tauri/src/lib.rs` e o wrapper da `src/lib/api.ts` — três de cada. Os tipos
`CensoOpencode` **fica** em `src/lib/types.ts:172` e `ProvaOpencode` em `:187`: a
cadeia continua devolvendo os dois, e `ServerDialog.tsx:347-348` os lê.

**As quatro que ganharam tela.**

| comando | onde entrou | o que a tela faz |
|---|---|---|
| `canais_definir_instrucoes` | `api.ts:286`, com o chamado `canaisDefinirInstrucoes` em `CanaisDialog.tsx:294` | o cartão do canal, aberto, ganha a ordem do canal: textarea com rascunho local e um gravar que limpa o rascunho depois de escrever |
| `opencode_perguntar` | `api.ts:310`, com o chamado `opencodePerguntar` em `ServerDialog.tsx:422` | a linha do opencode ganha um turno: uma pergunta escrita à mão que a rota responde sem conversa no meio, e a resposta sai num `pre.server-log` |
| `terminal_listar` | `api.ts:224`, com o chamado `terminalListar` em `PainelDeTerminal.tsx:151` | a casca sem dono depois de um reload vira chip, com Reaparelhar (a mais velha) e Encerrar |
| `voz_falar` | `api.ts:327`, com o chamado `vozFalar` em `VozDialog.tsx:120` | a aba Fala ganha "Dizer com o que está gravado": o texto dito pelo que está salvo agora |

A ordem do canal não é fallback de sessão: o prompt empilha três blocos —
objetivo do agente, ordem do canal, ordem da sessão (`canais/registro.rs:467-482`)
— e é isso que a dica na tela diz, em vez de inventar uma palavra nova.

**O portão que a app de pé corrigiu.** O botão do turno nasceu ligado a
`rota?.situacao === "pronto"`. Premido com a rota assim, o comando recusou:
`opencode_perguntar` (`commands.rs:781`, rota montada na linha 805) monta a rota com `state.opencode.rota`,
e `rota()` → `rota_para()` exige o filho de pé (`ai/opencode.rs:2554-2560`).
«Pronto» só diz que a cadeia foi conferida. O portão passou a
`servindo === null` (`ServerDialog.tsx:918-921`), que é o que
`recarregarRota` (`:107-116`) mantém fresco — e o botão «Levantar servidor» está
na mesma linha, então o desligado tem dono visível.

**A guarda endurecida.** `todo_comando_registrado_tem_um_chamador_na_frente`
(`commands.rs:4743`, doc em `:4716-4741`) agora lê a frente em dois montes: a
`api.ts`, que só troca nome de comando por wrapper, e todo o resto, que é quem
pede. Um comando registrado passa se **ou** o nome aparece entre aspas fora da
`api.ts`, **ou** um wrapper dele é chamado (`.wrapper(`) fora dela. A leitura da
`api.ts` é de linha — chave com dois espaços, `invoke` na mesma linha ou na de
baixo — e os três andares têm piso medido (`:4758-4762` registros, `:4790-4793`
arquivos, `:4831-4835` wrappers) para que um leitor quebrado não passe verde.

Medido hoje, com a guarda verde:

```
$ cd src-tauri && cargo test --lib todo_comando_registrado -- --nocapture
176 comandos registrados em lib.rs, 176 deles com wrapper na api.ts, todos com um caminho na frente em 76 arquivos lidos fora da api.ts
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1512 filtered out
```

As duas mutações, ambas corridas na mão nesta árvore — as da sétima leitura eram
de outra árvore e não provam a guarda de hoje:

```
(1) comando fantasma registrado, sem menção na frente:
src/lib.rs:422 registra comando_fantasma, e nenhum arquivo da frente pede o nome

(2) comando registrado com wrapper na api.ts que ninguém chama — o caso que
    passava verde:
src/lib.rs:422 registra comando_fantasma, e o wrapper `comandoFantasma` da api.ts não é chamado por ninguém
```

Em ambas o `cargo test` ficou vermelho (`test result: FAILED`) com o assert de
`commands.rs:4848-4852` nomeando o registro, e a árvore voltou byte por byte:
sha256 conferido antes e depois de cada mutação — `commands.rs` `a1fed280…`,
`lib.rs` `85246178…`, `api.ts` `7443e21d…`. O
limite continua honesto: um comando chamado com o nome montado em runtime não
seria visto. Hoje nenhum é.

**O espelho: o que a frente pede e o núcleo não registra.** A guarda acima caminha
sobre a lista do `lib.rs`, então um `invoke("…")` sem registro é invisível para ela —
não está na lista que ela percorre. Do lado da frente o defeito não é uma linha morta
respondendo a ninguém: é `command not found` na tela, no momento do clique, com a
janela já aberta.

Nasceu de um relato colado pelo dono, de que `opencode_abrir` e `opencode_estado`
estavam «fora da allow-list de IPC». Conferido, o diagnóstico não se sustenta: os dois
existem (`commands.rs:752` e `:618`) e estão registrados (`lib.rs:373-385`), e em
Tauri 2 comando da própria app não passa por `capabilities/default.json`, que é só
permissão de plugin e `core:default` (`capabilities/default.json:6-13`), e é disso
que ele fala. O relato estava errado, mas apontou um buraco de guarda que é real,
e ele foi fechado: `todo_invoke_da_frente_tem_comando_registrado` (`commands.rs:4894`).

A regra do que conta como pedido é estrita de propósito: `invoke` seguido de `(` ou
`<`, com o nome entre aspas na mesma linha, e o caractere anterior não sendo
identificador. Sem isso o `import { invoke }` da `api.ts:1` entraria como se o comando
se chamasse `@tauri-apps/api/core`, e as três menções em comentário
(`BarraDeTrabalho.tsx:10`, `PainelDeTerminal.tsx:181`, `VozDialog.tsx:126`) virariam
pedidos falsos. A regra foi medida num descarte de `scratch/` **antes** de o teste
existir: 176 pedidos, um por nome, 176 registrados, zero nos dois sentidos, e
exatamente 4 `invoke` rejeitados — o import e os três comentários. Nenhum invoke
montado em runtime, nenhum quebrado em duas linhas.

Mutação provada na mão nesta árvore: um wrapper `fantasmaDaMutacao` injetado na linha 308 de `api.ts`
pedindo `comando_que_o_lib_nao_registra`.

```
$ cd src-tauri && cargo test --lib commands::tests::todo_ -- --nocapture
a frente pede comandos que o lib.rs não registra:
comando_que_o_lib_nao_registra, pedido em src\lib\api.ts:308
test commands::tests::todo_invoke_da_frente_tem_comando_registrado ... FAILED
176 comandos registrados em lib.rs, 177 deles com wrapper na api.ts, todos com um caminho na frente em 77 arquivos lidos fora da api.ts
test commands::tests::todo_comando_registrado_tem_um_chamador_na_frente ... ok
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 1562 filtered out
```

A mutação isola a lacuna: a guarda nova fica vermelha nomeando o comando e a linha do
wrapper, e a existente **passa** — ela leu o wrapper fantasma a mais (177 em vez de
176) e não teve motivo para reclamar, porque percorre só o que está registrado. As
duas guardas juntas cobrem os dois sentidos do contrato, e nenhuma cobre o outro sozinha.

A `api.ts` voltou byte por byte (`sha256sum -c` → `src/lib/api.ts: OK`, hash
`4dcd880a…` antes e depois), e o `lib.rs` também (`2011caed…`). O `commands.rs` mudou
de propósito, para `5e0f78be…`.

Gates depois da reversão: `cargo test --lib` → **1529 passed, 0 failed, 35 ignored**
(10,78 s), um a mais que os 1528 da vigésima quarta leva; `cargo check --all-targets`
→ zero avisos, zero erros; `npm run build` → ✓ 414 ms, chunk de entrada 121487 B ≤
teto 160000 B.

**O que não virou guarda, e por quê.** Os 19 eventos que a frente escuta
(`listen("…")`) foram conferidos à mão: todos são emitidos. Sete pareciam órfãos para
uma varredura literal (`agente-evento`, `global-shortcut`, `ide-problemas`,
`ide-terminal`, `ide-vigia`, `opencode-garantia`, `tarefa-evento`) porque o nome não
está no chamado — viaja em `pub const` (`agentes.rs:65`, `ide/problemas.rs:16`,
`ide/terminal.rs:21`, `ide/vigia.rs:47`, `ai/opencode.rs:2633`) ou num emit quebrado
em duas linhas (`commands.rs:1719`), e `global-shortcut` sai do plugin
(`lib.rs:307`). Uma guarda de evento precisaria resolver constante e quebra de linha
para não acusar esses sete; sem isso ela nasceria com sete falsos positivos, e uma
guarda que grita no dia um é uma guarda que desligam. Fica a medida feita à mão, e o
follow-up continua aberto.

**A verificação na app de pé** (WebView2 com CDP em 9333, `npm run tauri dev`;
o painel é lido pelo DOM, não por captura de tela).

- **Servidores.** O campo aparece (`ServerDialog.tsx:887`) com o lugar certo;
  o botão fica desligado com o campo vazio e ligado com texto. Premido com o
  servidor de pé ele marca «Perguntando…», e a rota devolveu `ok` no
  `pre.server-log`. Antes disso, premido com a rota apenas conferida, saiu a
  faixa de erro `erros.opencodeServidorParado` (`locales/pt-BR.json:1808`) — foi
  essa medida que mudou o portão. O servidor foi levantado pelo próprio botão da
  tela e derrubado no fim: nada ficou de pé.
- **Voz.** O campo aparece, o botão desliga com o texto vazio e liga com texto
  (`VozDialog.tsx:313`). **Falar não foi premido**: isso emitiria áudio sem que
  ninguém tivesse pedido.
- **Terminal.** Um reload da webview deixou a casca `cmd.exe · 7480` sem dona. O
  painel respondeu com «1 cascas sem dono», Reaparelhar e Encerrar; Reaparelhar
  adotou a 7480 — e o prompt dela se redesenhou depois do redimensionar, que é a
  prova de que o resize foi para a casca adotada e não para a anterior. Encerrar
  fechou a órfã e a casca corrente sobreviveu.
- **Canais.** Verificado na nona leitura, depois de criar um canal de prova pelo
  próprio formulário da tela (`cdp-prova`): o bloco de `CanaisDialog.tsx:270-308`
  abriu, gravou, e o núcleo devolveu o texto guardado. O canal foi apagado no fim
  e o registro voltou a vazio.

**Gates.** `cargo test --lib` → **1478 passaram, 0 falharam, 35 ignored** (o
mesmo número da sétima leitura: nada de Rust entrou ou saiu à conta de teste).
`npm run build` → `tsc` limpo e chunk de entrada **119975 B ≤ teto 160000 B**. O
`tsc` pegou um erro que a leitura não pegou: `requestAnimationFrame(ajustar)`
passava o tempo do quadro como se fosse o id da casca, depois de `ajustar`
ganhar dono (`PainelDeTerminal.tsx:131`); o quadro agora chama `ajustar()`
(`:244`).

**Follow-up honesto.**

1. «1 cascas sem dono» não flexiona. A casa inteira não flexiona: as 82 chaves
   com `{n}` nos dois locales seguem o mesmo padrão (`canais.sessoesN`,
   `servidores.ferramentas`, `memoria.trechosIndexados`…). Arrumar só esta deixaria
   a tela incoerente com as outras; arrumar todas é varredura de outro lote.
   **Fechado em 2026-12-17**, pela quarta passagem de `I18N.md`. A varredura mede
   **83** chaves com `{n}` nos dois locales — o 82 desta lista era estimativa — e
   delas 65 ganharam irmã `.um`; mais 13 plurais foram reescritos porque traziam o
   plural escrito à mão (`linha(s)`, `pedido(s) recusado(s)`, `painel(is)
   regulável(is)`). As duas línguas leem a mesma chave, no núcleo
   (`src-tauri/src/idiomas.rs:162`) e na tela (`src/lib/idiomas.ts:140`), com a regra
   espelhada uma na outra (`src/lib/plural.ts:19` ↔ `idiomas.rs:136`). O resíduo que
   sobrou — dois pares em que um nome vem antes da contagem — está escrito no
   follow-up da quarta passagem.
2. O bloco de ordem do canal (`CanaisDialog.tsx:270-308`) foi para a tela na nona
   leitura, com o registro limpo depois.
3. O log do dev avisa versões desencontradas de pacotes: `tauri (v2.12.5) :
   @tauri-apps/api (v2.13.0)` e `tauri-plugin-dialog (v2.7.3) :
   @tauri-apps/plugin-dialog (v2.9.0)` (`scratch/app-cdp.log:11-13`). Não é deste
   lote e mexer nas versões é outro.
   **Re-medido em 2026-12-17** (`scratch/dev-app.log`, mesma janela que serviu à prova
   viva da dica): o aviso continua lá, palavra por palavra, e ele é **determinístico** —
   `package-lock.json` trava `@tauri-apps/api` 2.13.0, `@tauri-apps/plugin-dialog` 2.9.0
   e `@tauri-apps/cli` 2.12.4, e `src-tauri/Cargo.lock` trava `tauri` 2.12.5 e
   `tauri-plugin-dialog` 2.7.3; quem clonar e instalar do lock recebe o mesmo par, não
   um par diferente. O caminho que fecha o aviso é subir o lado Rust (`cargo update -p
   tauri --precise 2.13.1`, `cargo update -p tauri-plugin-dialog --precise 2.9.0`, ambos
   os números lidos no registro do cargo em 2026-12-17) para o mesmo minor do npm, o que
   é upgrade de framework: pede `cargo check`, a suíte inteira e uma rodada viva antes de
   qualquer palavra «resolvido». Rodado com o app aberto e funcionando — o aviso não
   impede a janela, o `all_tools` nem a execução de comando.
   **Fechado em 2026-12-17**, mas não pelo caminho que esta lista propunha.
   `cargo update -p tauri --precise 2.13.1` sozinho **aborta** com conflito de `links`:
   só um pacote da grafo pode segurar `links = "gtk-3"`, e o `rfd` 0.16.1 (que entra pelo
   `tauri-plugin-dialog` 2.7.3) pede `gtk-sys` ^0.18 enquanto o `tauri` 2.13.1 puxa o gtk
   0.19, que pede ^0.19. O que fecha é o **outro** comando:
   `cargo update -p tauri-plugin-dialog --precise 2.9.0` resolve a grafo e sobe o `tauri`
   para 2.13.1 sozinho — os dois alvos num comando só, sem `--precise` nenhum no `tauri`.
   A tentativa abortada não tocou o lock, conferido por `sha256sum -c` contra a cópia
   tirada antes dela.

   O que a grafo trocou, medido comparando o `Cargo.lock` com a cópia anterior:
   **701 → 698 pacotes**, 9 saíram (`bs58`, os cinco `jiff*`, os dois
   `proc-macro-error*`, `softbuffer`), 6 entraram (`async-channel`, `concurrent-queue`,
   `event-listener`, `event-listener-strategy`, `objc2-uniform-type-identifiers`,
   `parking`), 62 mudaram de versão. Os que importam: `tauri` 2.12.5 → 2.13.1,
   `tauri-plugin-dialog` 2.7.3 → 2.9.0, `rfd` 0.16.1 → 0.18.0, `wry` 0.57.2 → 0.58.2,
   `tao` 0.37.2 → 0.38.0, `tray-icon` 0.25.1 → 0.27.0, `muda` 0.20.0 → 0.22.3,
   `webkit2gtk` 2.0.2 → 3.1.0.

   **O custo que ninguém pediu: o teto do MSRV subiu de 1.88 para 1.94.** A medição, os
   17 crates acima de 1.88 e o fato de o aviso do cargo («requires Rust 1.92») ficar
   **abaixo** do teto estão todos em `FFI.md`, item 6. O `Cargo.toml:11` acompanhou o teto
   medido, com o motivo no comentário (`:6-10`). A toolchain 1.94 não está nesta máquina
   (`rustup` tem 1.96 e 1.89), então o teto continua provado pelo manifesto e pelo cache do
   registro — não por uma compilação com aquele compilador. Quem quiser o piso 1.88 de
   volta tem de abrir mão do par de versões que fecha o aviso.

   **Gates.** `cargo check --all-targets` → saída 0 e **0 avisos** (2m20s a frio na grafo
   nova, 1,38 s depois da edição do `rust-version`). `cargo test --lib` → **1521 passaram,
   0 falharam, 35 ignored** em 10,85 s, 0 avisos: o mesmo número de antes do upgrade, ou
   seja nada entrou ou saiu à conta de teste. `npm run build` → saída 0, `✓ built in
   814 ms`, chunk de entrada **121487 B ≤ teto 160000 B**.

   **Rodada viva.** Duas, ambas com **zero** ocorrências de `mismatched`. A primeira
   (`scratch/dev-app-pos-upgrade.log`) foi de `VITE v8.3.8 ready in 247 ms` (`:7`) direto
   para `Running DevCommand` (`:11`), sem o bloco de duas linhas que
   `scratch/app-cdp.log:11-13` e `scratch/dev-app.log:12-13` imprimiam;
   `Finished dev profile … in 2m 10s` (`:14`) e `Running target\debug\aether.exe`, com o
   processo confirmado no ar pelo `tasklist`.

   A segunda (`scratch/dev-app-cdp-pos-upgrade.log`, mesma ausência de aviso em `:7` e
   `:11`) abriu com `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
   para que a janela fosse **lida** em vez de apenas contada. A sonda
   `scratch/cdp-janela-pos-upgrade.mjs` mediu: **448 nós em `#root`** com `readyState:
   complete` — a primeira carga depois do `tauri dev` parece morta por ~18-20 s enquanto o
   vite transforma os módulos por pedido, então a sonda pole a estrutura em vez de ler
   texto; `__TAURI_INTERNALS__` presente e `invoke` função, ou seja a ponte que o `wry`
   0.58 e o `tao` 0.38 traz; e o censo voltou pelo IPC de verdade: **46 ferramentas**,
   todas com esquema, distribuídas em `read-only` 19, `mutating` 20, `destructive` 4 e
   `rede` 3 — os quatro efeitos na forma que eles viajam pelo fio, não na forma do enum.
   Nenhuma linha de conversa foi lida: o que a sonda imprime é estrutura e contagem.

## Nona leitura (2026-12-16): varredura de console e a checagem «qualquer PC»

A cobrança foi «garante que não tenha erro de front nem nada, preciso
compatibilidade com qualquer PC». Duas frentes: medir a tela rodando e reler o
repositório como se ele fosse clonado noutra máquina.

**O buraco que a varredura achou.** Fechar o painel do terminal — trocar de aba
de baixo, fechar a IDE — soltava no console
`warn: [TAURI] Couldn't find callback id <n>. This might happen when the app is
reloaded while Rust is running an asynchronous operation.` Três ciclos de
fechar/reabrir deram três avisos; a mensagem do runtime aponta reload, mas o
reload não aconteceu: a página era a mesma. A causa era o desligar da escuta: o
painel chamava `unlisten` na limpeza do efeito
(`PainelDeTerminal.tsx:86-114`) enquanto o leitor do PTY ainda tinha quadros na
fila, e o quadro entregue a um id já apagado é o que o runtime reclama.

Duas pontas, uma de cada lado do tubo:

- **Núcleo** (`src-tauri/src/ide/terminal.rs`): a thread colher anunciava o fim
  da casca sempre, inclusive quando o pedido de fechar veio da própria tela —
  que já tinha desligado a escuta. `anunciar_fim` (`:53-55`) lê a mesma bandeira
  que `fechar` e `encerrar_tudo` baixam antes de matar, com `swap`, e o
  anúncio agora passa por ela (`:209`). Casca que sai sozinha continua
  anunciando; a que a tela mandou fechar silencia.
- **Tela** (`src/lib/api.ts:104-105`, `:225-240`): `terminalOuvir` deixou de
  registrar um `listen` por painel. A escuta `ide-terminal` agora é uma só para a
  página e os painéis assinam um `Set`; o `parar` que o painel recebe só tira do
  conjunto, então desmontar não apaga id de callback nenhum. A recusa do
  `listen` volta `escutaDoTerminal` a nulo e limpa o conjunto, para uma nova
  montagem tentar de novo.

**Prova de mutação** (o teste novo é `fim_pedido_nao_acorda_escuta_morta`,
`src-tauri/src/ide/terminal.rs:404`; `M1` trocou o `swap` por `load`, `M2` fez a
função devolver `true` sempre — que é o comportamento antigo):

```
M1 → panicked at src\ide\terminal.rs:412:9: a morte se anuncia uma vez só
M2 → assertion failed: !anunciar_fim(&pedida)
```

Verde depois de restaurar: `ide::terminal` → **10 passed; 0 failed**, e a árvore
voltou byte-idêntica ao arquivo corrigido (sha256
`78dae48630e5ad0b057fbb71d1c43b9e989f4724263959e0b85f26eddb0b10b2`, o mesmo antes
e depois das mutações).

**A varredura na app de pé** (WebView2 + CDP em 9333, leitura pelo DOM): tour
pelos painéis de Configurações — Canais, Voz, Servidores abrem e fecham; Canais
ganharam a prova que faltava, com um canal `cdp-prova` criado pelo formulário, o
editor de ordem gravando `instrucao gravada pela tela`, `canais_listar`
devolvendo o texto guardado e o botão de lixo esvaziando o registro de novo. No
terminal: `echo` pelo `terminal_escrever` real voltou desenhado na grade, três
ciclos de fechar/reabrir a barra, `terminal_listar` com uma casca viva só no
fim. Contador de console (error, warn e `unhandledrejection`) no estado final:
**zero entradas**. Depois de parar o dev: nenhum `aether.exe` e **0** `cmd.exe`
com `aether-cargo` na linha de comando.

Duas medidas merecem a ressalva. Numa rodada apareceram 26 avisos de id de
callback: vieram das sondas que eu mesmo registrei com
`plugin:event|listen` + `transformCallback` cru para ver se o núcleo anunciava o
fim — a página limpa voltou a zero, e foi assim que se separou o ruído da
instrumentação do ruído da app. A sonda, porém, deu a resposta que importava:
`{"sessao":"s20","codigo":0}` chegou depois do `exit`, e `terminal_listar` marcava
`s20:false` — o portão novo não calou a morte espontânea.

**Compatibilidade relida no repositório.** `locales/pt-BR.json` e
`locales/en-US.json` têm **1919 chaves cada**, diferença de conjuntos vazia, e as
84 chaves com `{n}` batem de um lado ao outro. Nada específico de plataforma
entrou no diff da tela. O build mira `es2022` (`vite.config.ts:12`). As
dependências de Windows estão atrás de cfg (`src-tauri/Cargo.toml:120`), o
pseudo-terminal vem de `portable_pty::native_pty_system`
(`src-tauri/src/ide/terminal.rs:15`) e a casca padrão é escolhida por
`#[cfg(windows)]` (`:93`) com ramo `#[cfg(not(windows))]` (`:103`). Os dois
arquivos de trava estão versionados e intactos versus HEAD
(`package-lock.json`, `src-tauri/Cargo.lock`), com **0** ocorrências de `file:` ou
`link:` no travamento do npm.

**Gates.** `cargo test --lib` → **1479 passaram, 0 falharam, 35 ignored** (o
passado a mais é o teste novo). `touch src/lib.rs && cargo check --all-targets`
→ **0** linhas de aviso e de erro. `npm run build` → `tsc` limpo, chunk de
entrada **120092 B ≤ teto 160000 B**.

**O que fica de fora, dito.**

1. `core.autocrlf=true` e nenhum `.gitattributes` no repo: num clone em outra
   máquina os textos viram CRLF no checkout, e o git avisa. A arrumação é uma
   linha de política (`* text=auto eol=lf`), não foi aplicada porque reescreve a
   árvore de quem já tem o clone — decisão da pessoa, não do lote.
2. `package.json` não declara `engines`; o Node usado aqui é o 24. É aviso, não
   bloqueio, e entrou na lista pelo mesmo motivo do item anterior.
3. A linha «a casca fechou com código (0)» é escrita na grade, mas o último quadro
   do `cmd.exe` reposiciona o cursor (`ESC[?25l` + `ESC[H`) e a engole antes de a
   tela assentar. O estado chega (`setMorta`) e a tela mostra «Nova casca», que é
   onde a informação fica. Já era assim antes deste lote.
4. Nada aqui foi medido fora do Windows: `tsc`, o build e o `cargo check` roderam
   nesta máquina. Os ramos `cfg(not(windows))` foram lidos, não executados.

## Décima leitura (2026-12-16): a aspa do comando chegava escapada ao filho

A roda viva da escalada (ROTA.md §14) pôs a placa para ler um arquivo fora da pasta
concedida e ela gastou 21 chamadas sem conseguir. Metade das falhas não era a placa:
era este módulo entregando o comando partido ao `cmd`. O modelo escreveu

```
powershell -NoProfile -Command "(Get-Content 'C:\...\hosts').Count"
```

e o `cmd` respondeu `'\"powershell -NoProfile -Command \"' não é reconhecido como um
comando interno ou externo`. Mesma assinatura em `for %i in (...) do @echo %~fi` e em
`dir C:\...\hosts`.

**A causa, medida fora do repositório.** `terminal::executar_com_parada` passava a linha
por `Command::args(["/C", &comando])`. O Rust, ao montar a linha de comando do Windows,
escapa cada aspa interna com backslash; o `cmd.exe` não desfaz isso — repassa os
backslashes ao filho. Um programa à parte (`scratch/cotacao.rs`, `rustc` 1.96) mediou as
duas formas com o mesmo `cmd`:

| comando pedido | com `args` (o que estava) | com `raw_arg` (o que ficou) |
| --- | --- | --- |
| `echo "um dois"` | stdout `\"um dois\"` | stdout `"um dois"` |
| `cmd /c echo "com aspas" && echo depois` | `\"com aspas\"` + `depois` | `"com aspas"` + `depois` |
| `findstr /c:"um dois" "arquivo com espaco.txt"` | FINDSTR tenta abrir `dois"`, `"arquivo`, `com`, `espaco.txt"` | FINDSTR reclama do nome verdadeiro, `arquivo com espaco.txt` |
| `for %i in (a b) do @echo %~i` | `a`, `b` | `a`, `b` |
| `echo um<nova linha>echo dois` | só `um` | só `um` |

As duas últimas linhas são o contra-teste: onde a forma antiga já acertava, a nova
acerta igual, e o comportamento multi-linha não mudou. Não há ganho sem perda medida aqui.

**Correção.** `local/terminal.rs:231-249`: o `/C` continua por `arg` (não tem espaço nem
aspa), e a linha do pedido sai por `raw_arg` (`:248`), que acrescenta o texto como ele é —
exatamente o que uma pessoa digitaria no prompt. O ramo `sh` (`:237`) fica com `args`: ali
o comando é um único `argv`, sem camada de citação do Windows a atravessá-lo. O `use` de
`CommandExt` entra sob `#[cfg(windows)]`, como o `creation_flags` do `SEM_JANELA` logo
abaixo já fazia, para o fonte continuar compilando fora do Windows.

**Prova de mutação.** O teste novo é `a_aspa_do_comando_chega_como_aspa_ao_filho`
(`local/terminal.rs:426-446`, com a nota de origem em `:421-425`), com duas asserções: a saída literal de `echo "um dois"` e o
`findstr` que só acha o par `/c:"um dois"` se a aspa sobreviveu. Verde com a correção
(13/13 em `local::terminal::tests`, 1484 na suíte, zero avisos). `M1` tirou o `raw_arg` de
`:248` e devolveu o vermelho com a diferença escrita na cara:

```
assertion `left == right` failed: "\\\"um dois\\\""
  left: "\\\"um dois\\\""
 right: "\"um dois\""
test result: FAILED. 0 passed; 1 failed
```

Restaurado byte a byte: `sha256 src/local/terminal.rs` =
`e97ab377bd8ae74cd3abb913bd18f227eb0c543cde88412d0c3fad73835efe46`, igual ao registrado antes
da mutação. Os ponteiros deste arquivo que apontavam para dentro de `terminal.rs` foram
re-derivados com o crescimento (`:168-172`, `:173`, `:191-193`, `:419`); `PLANO.md:1184`
cita `local/terminal.rs:158` como exemplo de sintaxe de ponteiro, não como fato do fonte, e
ficou como estava. Essa lista é a contagem da época: a leitura seguinte voltou a andar com
elas, e a tabela do fim desta página traz os números de hoje.

## Décima primeira leitura (2026-12-16): a página OEM do console e a aspa que o modelo escapou

A tela do aplicativo devolveu dois comandos mortos e um texto ilegível para explicar a morte:

```
'\"for %i in (C:\Windows\System32\drivers\etc\hosts) do @echo %~fi\"' nÆo ‚ reconhecido como um comando interno
cmd /c "dir C:\Windows\System32\drivers\etc\hosts"  →  70 ms · código 1
'\"dir C:\Windows\System32\drivers\etc\hosts\"' nÆo ‚ reconhecido como um comando interno
```

Dois defeitos distintos, e um deles era nosso.

**O nosso: a mensagem chegava na página errada.** Medido nesta máquina:
`GetOEMCP() = 850`, `GetACP() = 1252`. O `cmd` escreve o próprio erro na página **OEM**, então
«não é» sai os bytes `6E C6 6F 20 82`. Lidos como cp850: «não é». Lidos como cp1252 — que é o que `decodificar` fazia no ramo de contingência — dão
«nÆo ‚», letra por letra o que estava na
tela. `encoding_rs` não resolve: a lista dele é o conjunto WHATWG, e a 850 não está nela (o
rótulo `cp850` não tem `Encoding` correspondente). A saída correta é perguntar ao sistema:
`MultiByteToWideChar(GetOEMCP(), …)` com `String::from_utf16_lossy` por cima
(`local/terminal.rs:76-98`, a função hoje se chama `decodificar_console` porque o `ipconfig`,
o `tasklist` e o `reg query` de `system_utils.rs` escrevem na mesma página e passaram a usar a
mesma mão: `system_utils.rs:109`, `:200` e `:258`, com o `use` condicionado em `:9`). UTF-8 continua vindo antes, porque é o que toda ferramenta moderna
escreve, e a 1252 continua sendo o último recurso se a API falhar. Fora do Windows o ramo é o
de sempre (`local/terminal.rs:101-106`), e o recurso `Win32_Globalization` entrou no manifesto
(`Cargo.toml:132`). Isso vale para qualquer PC: 437, 850, 932 ou 65001 — é a página da máquina
que decide, não uma tabela nossa.

**O do modelo: as duas barras antes das aspas.** Reproduzido fora do aplicativo, com a linha
chegando crua exatamente como `raw_arg` entrega:

| a linha passada ao `cmd /C` | resultado |
|---|---|
| `cmd /c "dir C:\Windows\System32\drivers\etc\hosts"` | código 0, listou o arquivo |
| `cmd /c \"dir C:\Windows\System32\drivers\etc\hosts\"` | código 1, `'\"dir …\"' não é reconhecido` |
| `for %i in (…) do @echo %~fi` | código 0, devolveu o caminho |
| `\"for %i in (…) do @echo %~fi\"` | código 1, `'\"for …\"' não é reconhecido` |

Ou seja: a aspa limpa funciona e o `\"` morre — e não há mão nossa no meio do caminho. Há um
único ponto de produção que spawninga `cmd` (`local/terminal.rs:231-249`), ele usa `raw_arg`
desde a leitura anterior, e os outros `Command::new("cmd")` do fonte são fixtures com `args`
literal (`ide/problemas.rs:836`) e `args` em `ai/opencode.rs:3208`. O parser também não inventa barra:
`parse_argument` (`ai/chat.rs:431`) decodifica JSON quando o valor inteiro é uma string JSON —
e aí o `\"` vira `"` corretamente — e devolve o texto cru quando não é, cru do jeito que o
modelo escreveu. As barras vieram do texto do modelo, que escreveu o comando como se ainda
estivesse dentro de uma string JSON.

**Por que não consertar no caminho.** Retratar `\"` → `"` antes de executar seria adivinhar: a
sequência é legítima dentro de `powershell -Command "…\"…\"…"`, onde a barra faz parte da
gramática do `PowerShell`, e o laço já tem quem decida o que executar — o modelo, com o cartão
de aprovação mostrando a linha inteira. O conserto é dizer a regra onde ela é lida:
`argumentos.comandoDescricao` nos dois idiomas (`locales/pt-BR.json:872`, `locales/en-US.json:872`)
promete que a linha vai crua ao `cmd` e que aspas entram sem barra.

**As três guardas.** `a_mensagem_que_o_console_escreve_na_pagina_oem_volta_acento`
(`local/terminal.rs:502-529`) não fixa bytes: pede ao próprio Windows como a página OEM desta
máquina escreve «não é reconhecido», exige que `decodificar_console` devolva a mesma frase e, quando a
página OEM difere da de ANSI, exige que a 1252 **não** devolva — sem essa segunda asserção o
teste seria verde em qualquer escolha. `as_tres_leituras_de_console_de_system_utils_passam_pela_pagina_oem`
(`local/terminal.rs:537-549`) lê o fonte irmão e não deixa nenhum dos três programas de console
voltar a `from_utf8_lossy`. `a_descricao_do_comando_diz_a_que_shell_a_linha_vai_em_todo_idioma`
(`local/mod.rs:869-880`) varre `idiomas::EMBUTIDOS` e cobra a palavra `cmd` em todo catálogo
embutido, não só no idioma escolhido na hora. Verde: 16/16 em `local::terminal::tests` e 1501
testes passos, zero falhas e zero avisos na suíte inteira (`cargo test --lib`, 35 ignorados,
10,70 s em `scratch/suite-final.log`).

**A dica que fecha o turno do tropeço.** A descrição do campo já promete que a linha vai crua
ao `cmd` (é o que a guarda de `local/mod.rs:869-880` cobra em todo idioma), e mesmo assim o
modelo escreveu `cmd /c \"dir …\"` na máquina do dono: a resposta foi «não é reconhecido», com
acento quebrado, 70 ms e código 1 — e o turno seguinte repetiu a mesma barra. O erro do `cmd`
nomeia as próprias aspas mas não nomeia o defeito da escrita, então a conversa girava sem que
nenhuma volta dissesse o que mudar. A linha nova entra na montagem de `para_modelo`, depois do
código de saída (`local/terminal.rs:331-340`): se o processo é Windows, se o código veio
diferente de zero, e se a linha contém a sequência barra-aspa, acrescenta `erros.comandoAspasEscapadas`
(`locales/pt-BR.json:1523`, `locales/en-US.json:1523`) — «escreva a aspa sem a barra». As três
condições são a régua: dentro de um `powershell -Command "…\"…\""` a barra é gramática legítima,
e uma linha que executou bem não tem o que ouvir. Não se retrata a linha antes de executar
(por quê, logo acima); diz-se o defeito depois, no turno em que ele custou.

O teste é `a_aspa_escapada_por_barra_recebe_a_dica_so_quando_a_linha_falha`
(`local/terminal.rs:454-495`, nota `:448-453`) e corre três casos pela casca real: a linha
escapada e caída recebe a dica; a linha que falha **sem** barra (`cmd /C dir arquivo-que-nao-existe`)
não recebe; e a linha escapada que **funciona** (`echo a\"b`, que devolve zero) também não. O
terceiro caso é o que impede a dica de virar sermão, e é escolhido em vez de um
`powershell -Command` justamente para valer em qualquer PC — nem toda máquina tem PowerShell,
todas têm `echo`.

**Prova viva pela porta real (2026-12-17).** A roda de 2026-12-16 abriu o aplicativo nativo com
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` e atravessou o `decodificar_console`
pelo CDP; a dica voltou pela mesma porta, agora com o `executar_com_parada` que já carrega o job
object. O instrumento é `scratch/cdp-dica.mjs`, o log é `scratch/cdp-dica.log`. Antes dos dois casos,
a sonda `scratch/cdp-sonda-dica.mjs` conferiu a superfície: página «Aether» em `localhost:5173`,
`all_tools` devolve 46 ferramentas, `computador__executar_comando` está entre elas e
`pending_approvals` responde zero. Cada caso sai pela `call_tool` real do turno do dono e é aprovado
pelo cartão, exatamente como numa conversa.

```
== com barra (escrita do modelo no turno do dono): cmd /C \"dir arquivo-que-nao-existe-dx9.txt\"
  cartão: executar_comando | argumentos na tela: (sem .approval-args)
  isError: false
  tem a dica no texto do modelo: SIM
  tem a dica na vista: NÃO
  texto: $ cmd /C \"dir arquivo-que-nao-existe-dx9.txt\" Erros: '\"dir arquivo-que-nao-existe-
         dx9.txt\"' não é reconhecido como um comando interno ou externo, um programa operável
         ou um arquivo em lotes. código 1 a linha chegou com aspa dupla escapada por barra (\")…

== sem barra (falha por outro motivo): cmd /C dir arquivo-que-nao-existe-dx9.txt
  isError: false
  tem a dica no texto do modelo: NÃO
  texto: $ cmd /C dir arquivo-que-nao-existe-dx9.txt O volume na unidade C não tem nome. […]
         Erros: Arquivo não encontrado código 1

A DICA SÓ NA LINHA COM BARRA: confirmado pela porta real
```

As duas voltas caem com código 1, e só a primeira ouve falar de aspa — o portão de três condições
funciona fora do `cargo test`, na peça montada. A primeira volta faz mais uma prova de carona: a
mensagem do `cmd` chega «não é reconhecido», com o til e o acento no lugar, o que repete na janela
viva o que `a_mensagem_que_o_console_escreve_na_pagina_oem_volta_acento` mede no teste. O caso sem
barra traz inclusive o volume em português («O volume na unidade C não tem nome»), ou seja, a
decodificação não troca só a linha de erro.

O que a corrida **não** mede, dito com todas as letras:

- `isError` fica `false` nos dois casos. Não é descuido: a ferramenta executou o que recebeu e o
  código de saída mora no texto (`código 1`). Quem decide se a volta é um erro de transporte é o
  `tool_error`, e um comando que terminou errado não é um transporte que falhou.
- A dica aparece no `content[].text`, não no `structuredContent`. É o texto que o cliente MCP entrega
  ao modelo, e a vista estruturada continua limpa para quem só quer a saída crua; a folha registra a
  assimetria em vez de chamá-la de bug.
- «argumentos na tela: (sem .approval-args)» é efeito do instrumento, não do aplicativo. O cartão só
  mostra a linha quando `requests[approval.id]` tem entrada (`src/App.tsx:2353`), e esse mapa é
  alimentado pelo evento `approvalRequested` de um turno de conversa (`src/App.tsx:414-419`), porque
  o `pending_approvals` não devolve os argumentos. Aqui o pedido foi disparado direto pela IPC da
  página, então o bloco condicional de `src/components/ApprovalCard.tsx:47-64` não tinha o que renderizar.
  Num turno real o argumento aparece; esta corrida não provou isto — as duas portas foram corridas
  depois, na janela aberta, e está em `FRONT2.md`.
- Que o modelo *muda* de escrita depois de ler a dica é outra história, e ela mora no transcript — a
  corrida prova que a frase chega, não que ela é obedecida.

**Provas de mutação** (`scratch/muta-cmd.py`, cada âncora com contagem 1, restauração conferida
por sha256 e gate final nos três arquivos):

| | mutação | que fica vermelho | o dano |
|---|---|---|---|
| M-C1 | `GetOEMCP()` → `GetACP()` na escolha da página | `a_mensagem_que_o_console_escreve_na_pagina_oem_volta_acento` | ler pela página do Windows faz «não é» chegar como «nÆo ‚» |
| M-C2 | cai «ao cmd» da descrição em pt-BR | `a_descricao_do_comando_diz_a_que_shell_a_linha_vai_em_todo_idioma` | o modelo perde a palavra que diz a que shell a linha vai e volta a escapar aspas |
| M-C3 | volta um `from_utf8_lossy` no `ipconfig` de `system_utils.rs` | `as_tres_leituras_de_console_de_system_utils_passam_pela_pagina_oem` | o nome acentuado de uma placa de rede vira caractere de substituição na tela de utilitários |
| M-C4 | cai a cláusula `comando.contains("\\\"")` do portão da dica | `a_aspa_escapada_por_barra_recebe_a_dica_so_quando_a_linha_falha` | qualquer falha passa a ouvir sobre aspa escapada, inclusive a linha que nunca escreveu barra |
| M-C5 | cai o teste do código (`codigo.is_some_and(…)`), a dica sai com a barra e com sorte | `a_aspa_escapada_por_barra_recebe_a_dica_so_quando_a_linha_falha` | quem executou bem (`echo a\"b`) recebe sermão de graça, e o modelo aprende a desconfiar de uma aspa que estava certa |

As cinco sairam vermelhas com o nome do teste escrito, e os arquivos voltaram byte-idênticos ao
baseline tirado antes da primeira mutação:
`sha256 src/local/terminal.rs` = `435a5f8d47a2f1bed32041c7ee541677b94aff9d65df278a42b5bb773a4ab431`,
`sha256 src/system_utils.rs` = `110be6566286ca7df21b02f4a9f36b4b617122dbfb360c3d93cea07a648d286d`,
`sha256 locales/pt-BR.json` = `8849f61d14172652f898c49490ac675c1b77b9f04645693763aa236ab3461816`.
O log da corrida está em `scratch/muta-cmd.log`. As três primeiras (`M-C1` a `M-C3`) já haviam
saído vermelhas na roda anterior, sobre o arquivo de sha256
`90c7f960544365635180952c03fb9db68ef31580a9d4df72c64c72cfd6a3e680` e `pt-BR.json` de
`c33147cd09781b2df2d759941a069cd236acb233e857ab3df9d5a37adb5aca3b`; foram re-corridas hoje porque
o arquivo cresceu desde então, e a prova vale sobre a forma que está no disco agora.

**Ponteiros re-derivados.** A função nova cresceu trinta e cinco linhas, o teste da página mais
trinta e sete, e o parágrafo que explica o nome acrescentou quatro — tudo abaixo disso andou
outra vez. Os números daquele dia, medidos no fonte à época: `executar` `:128`, `executar_com_parada` `:136`,
`encerrar` de Windows `:109-120`, o ramo `Ok(None)` `:204-208`, o prazo `:212`, o
`Err(pedidoCancelado)` `:230-232`, o bloco da correção de aspas `:159-177` (com `raw_arg` `:176`
e o ramo `sh` `:164`), o teste da leitura anterior `:345-363` (nota `:338-342`), a guarda da
página `:372-397`, a guarda de `system_utils` `:406-417` e o pânico registrado acima, que à
época estava em `:512`. Fora daqui: `ai/opencode.rs:2737` (o passo do `cmd` — a nota
citava a função, e no arquivo dele o passo é `PASSO_DA_PARADA`; o do terminal é
`PASSO`, `local/terminal.rs:22`), e `mcp/execucao.rs`, que voltou a não citar nada,
`local/web.rs:1319`, as duas linhas de `docs/melhorias/ROTA.md` que a nota citava como 658
e 980 (ambas chamavam o `encerrar` de `:105` daquela época), e o comentário de
`local/mod.rs:864`, que punha o `raw_arg` em `:172`. A passada do
job object voltou a mover tudo abaixo de `:106`: setenta e duas linhas a mais, e os
números daquele dia foram `executar` `:200`, `executar_com_parada` `:208`, `encerrar`
`:187-190`, `Ok(None)` `:277-282`, prazo `:285`, `Err(pedidoCancelado)` `:303-305`, bloco da
correção `:231-249` (`raw_arg` `:248`, ramo `sh` `:237`), teste da aspa `:418-436` (nota
`:411-415`), guarda da página `:445-470`, guarda de `system_utils` `:479-490` e o pânico
`:585`.

**A passada da dica de aspa (2026-12-17).** O bloco novo são dez linhas dentro de
`executar_com_parada` e o teste que o mede são quarenta e oito embaixo, então tudo abaixo de
`:330` andou de novo e nada acima dele mexeu. Continuam valendo, medidos hoje: `PASSO` `:22`,
`decodificar_console` `:76-98` (e o ramo de fora de Windows `:101-106`), `Arvore` `:120-173` com
`AssignProcessToJobObject` `:143` e `TerminateJobObject` `:160`, o gêmeo inerte `:175-184`,
`encerrar` `:187-190`, `executar` `:200`, `executar_com_parada` `:208`, o bloco da correção
`:231-249` (`raw_arg` `:248`, ramo `sh` `:237`), `Arvore::amarrar` na chamada `:265`, o ramo
`Ok(None)` `:277-282`, o prazo `:285` e o `if cancelou` `:303-305`. Andaram: a dica nova mora em
`:331-340` (comentário `:331-336`, o `if` `:337-340`), o `Ok(Saida::nova(…))` é `:358-370`, o
teste da aspa `:426-446` (nota `:421-425`), o teste novo `:454-495` (nota `:448-453`), a guarda
da página `:502-529`, a guarda de `system_utils` `:537-549` e o pânico do Parar `:644`. Números
batidos a `grep` no arquivo de sha256 `435a5f8d47a2f1bed32041c7ee541677b94aff9d65df278a42b5bb773a4ab431`,
o mesmo antes e depois das cinco mutações de `scratch/muta-cmd.py`. O renome do teste da página
(`volha_acento` → `volta_acento`, erro de digitação que a folha carregava desde a origem) não
mexeu em nenhum número: mesmo comprimento, mesmas 708 linhas, as posições acima conferidas depois
da troca. Desde essa roda o arquivo cresceu sete linhas e o sha é
`8379aaa2b3d5e853c3adc291f50175945af01a5330bf264dfc636f6e3640751b`; o pânico do Parar passou a
650 — as outras posições da lista foram conferidas de novo neste dia e continuam batidas. Fora
do arquivo, o comentário de `local/mod.rs:864` e a nota de `local/web.rs:1319` apontam para
`:248` e `:76`, ambos intocados.

**Prova no aplicativo em execução.** Reaberta a janela com o fonte novo (`npm run tauri dev` com
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`), os três casos foram
disparados pela própria página, pelo `invoke` real do Tauri: `call_tool` com
`computador__executar_comando` (o nome veio de `all_tools`), e as três aprovações resolvidas por
`pending_approvals` + `resolve_approval`. Nenhum toque simulado no teclado, nenhuma captura de
tela — o resultado é o texto que a ferramenta devolveu. Script em `scratch/cdp-aspa-oem.mjs`.

| o caso | o que a ferramenta devolveu |
|---|---|
| `cmd /c dir "…\etc\hosts"` | `código 0`, com «O volume na unidade C não tem nome» e «Pasta de C:\Windows\System32\drivers\etc» |
| `cmd /c \"dir …\etc\hosts\"` | `código 1` e `'\"dir C:\Windows\System32\drivers\etc\hosts\"' não é reconhecido como um comando interno ou externo, um programa operável ou um arquivo em lotes.` |
| `cmd /c dir "C:\nao-existe-aether-x"` | `código 1`, «Arquivo não encontrado» |

A segunda linha é o texto que o usuário colou, e a diferença é só o acento: onde estava
`nÆo ‚ reconhecido … um programa oper vel` está `não é reconhecido … um programa operável`. A
página OEM foi conferida na janela real, não só no teste.

**O que esta leitura não prova.** A aspa escapada é um hábito do modelo: a descrição nova só vale
a partir da próxima vez que o catálogo for montado, e isso ainda precisa de um turno vivo — o que
foi provado aqui é que a linha escapada chega crua ao `cmd` e que o erro agora é legível, não que
o modelo deixou de escrevê-la.

## Décima segunda leitura (2026-12-16): o `taskkill` mentiu e o corte do Parar virou job object

A suíte inteira ficou vermelha duas vezes em cinco corridas no mesmo teste,
`mcp::execucao::tests::o_parar_derruba_o_processo_do_comando`, e ficava verde quando o mesmo teste
corria sozinho. A régua dele era relógio de parede: um `ping -n 6` lá no fundo da árvore, uma marca
escrita no fim e uma espera de 6,5 s. Sob carga da suíte, o laço de espiada atrasa, a marca nasce
antes de o corte ser percebido, e o vermelho passa a afirmar uma coisa que não aconteceu.

**A medição.** Espelhando fora do aplicativo exatamente o `cmd /C <linha>` que o `raw_arg` entrega
(`scratch/prova-arvore.mjs`, com `windowsVerbatimArguments` para bater com o `raw_arg`):

```text
PID do pai: 17364
andares abaixo de A: 32060 conhost.exe de=17364 | 7596 cmd.exe de=17364
netos: 29920 PING.EXE de=7596
taskkill código: 255 diz: ERRO: o processo com PID 12608 (processo filho de PID 7596) não pôde ser finalizado. Razão: Não há suporte para a operação tentada.
tiques depois do corte: 329 | cresceu: 126
```

O `encerrar` chamava `taskkill /T /F`, e a ferramenta mata um a um: no primeiro processo que não
consegue derrubar ela **aborta o resto da árvore**, devolve 255 e sai pela tangente. O nosso
`let _ = Command::new("taskkill")…status()` deitava fora exatamente o único sinal de que o corte
não tinha acontecido. Cento e vinte e seis linhas escritas depois de um Parar que se anunciou
como sucesso.

**A troca.** `local/terminal.rs:120-173` ganhou `Arvore`: `CreateJobObjectW` +
`AssignProcessToJobObject` logo depois do `spawn` (`:265`) e `TerminateJobObject` no `encerrar`
(`:187-190`), chamado nos três ramos que já cortavam — parada, prazo e erro do `try_wait`. O job é
a lista que o próprio kernel mantém dos processos que nasceram ali dentro, então o corte não
precisa enumerar filho por filho nem falha pela metade. Fora do Windows o gêmeo é `:175-184` e não
faz nada, como já não fazia.

**Duas escolhas registradas.** Não se pôs `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: fechar a alça
mataria tudo que o comando deixou de pé, e um servidor lançado pela ferramenta continuaria morrendo
na volta boa do turno — o corte tem de acontecer no Parar e no prazo, não no sucesso. E o
`taskkill` saiu do caminho em vez de ficar de contingência: com o job presente ele é redundante, e
com o job ausente (o caso raro de um processo-mãe dentro de um job que recusa ninho, em que
`Arvore::amarrar` devolve alça vazia) o corte volta a ser o `filho.kill()` de sempre — nem melhor
nem pior que antes, e sem depender do código de saída de um programa de console.

**A fixture nova.** `o_parar_derruba_o_processo_do_comando` (`mcp/execucao.rs:1628`) não espera mais
marca tardia. O neto escreve um tique por iteração num `for /L` de 1200 voltas; o teste lê o
tamanho do arquivo 400 ms depois de o corte devolver, espera 1,5 s e exige o mesmo número. Um
sobrevivente escreve dezenas por segundo — os 126 em 2,5 s da medição acima —, então a asserção não
depende de ganhar de um processador ocupado. O teto de 1200 existe para uma corrida mutante não
deixar um laço escrevendo para sempre na pasta temporária. O teste também encurtou: ~2,0 s contra os
6,6 s de antes.

**Verde.** Seis corridas seguidas da suíte inteira depois da troca: 1500 passos, zero falhas, 35
ignorados e zero avisos (`cargo test --lib`; a última em `scratch/suite-final.log`, 10,70 s). Antes da
troca eram duas vermelhas nas cinco.

**Provas de mutação** (`scratch/muta-rota.py`, log em `scratch/muta-job.log` e
`scratch/muta-job-p1.log`; `terminal.rs` em `471467d1508c…`). As duas cobrem os dois braços do corte,
porque matar o `TerminateJobObject` e matar a amarração são danos diferentes que o mesmo verde
esconderia igual.

| Mutação | O que se corta no fonte | Teste que fica vermelho | Vermelho | Byte-idêntico |
|---|---|---|---|---|
| M-P1 | o corpo de `Arvore::cortar` perde o `TerminateJobObject(job, 1)` (`local/terminal.rs:160`) | `mcp::execucao::tests::o_parar_derruba_o_processo_do_comando` | SIM | SIM |
| M-P2 | `AssignProcessToJobObject(job, processo)` é trocado por um `Ok(())` fingido (`local/terminal.rs:143`) | o mesmo teste, pelo ramo do neto solto | SIM | SIM |

M-P1 responde "o job existe e nada cai"; M-P2 responde "o filho nunca entrou no job, então o corte
derruba um vazio". A primeira corrida de M-P1 saiu com código 2 porque a rede de segurança do driver
pegou `local/mod.rs` fora do baseline — eu estava editando um comentário de doc naquele arquivo enquanto
o loop rodava, não sobra de mutação; refeita isolada (`scratch/muta-job-p1.log`) deu vermelho SIM,
byte-idêntico SIM e `todos os arquivos no baseline`.

Os avisos `unused import: TerminateJobObject` / `AssignProcessToJobObject` que aparecem no `dev-app.log`
não são do estado restaurado: o vigia de arquivos do `tauri dev` compilou o fonte durante as janelas de
mutação. O build em pé agora — o do exe de 23:07, `Finished dev profile in 57.06s` — não tem aviso nenhum.

**O que esta leitura não prova.** O 255 foi reproduzido uma vez, na medição acima, com a árvore de
exemplo do próprio teste — não se caçou o motivo exato pelo qual `TerminateProcess` respondeu
"Não há suporte para a operação tentada" naquele `PING.EXE`, e pode haver processos que nem o job
derrube (protegidos por política, por exemplo). O corte por job está provado no processo do comando
e no neto que ele lança; não está provado em árvore de quatro andares nem sob anti-vírus que segure
processo.

**Prova viva pela porta real** (`scratch/cdp-corte.mjs`, aplicativo de verdade com CDP na 9222, exe
de 23:07 já com o job): um `executar_comando` com `tempoLimite: 1` e um laço de 400 voltas que escreve
um tique por volta em `scratch/tique-live.txt`. Aprovou-se pelo card de aprovação e deixou-se o prazo
estourar.

```text
disparado: cmd /C "for /L %i in (1,1,400) do @(echo t >> scratch\tique-live.txt & ping -n 1 127.0.0.1 >nul)"
aprovação vista: true
devolvido: $ cmd /C "for /L %i in (1,1,400) do @(echo t >> … & ping -n 1 127.0.0.1 >nul)" o comando passou de 1 segundos e foi interrompido
tiques no instante do retorno: 58
cadência: referência 58 → +2 s 58 | cresceu 0
ÁRVORE MORTA VIVA
```

Cinquenta e oito tiques até o corte e zero depois: o arquivo parou de crescer no instante em que a
ferramenta devolveu. Conferido por fora, `scratch/filhos-vivos.ps1` não achou `cmd.exe` nem `PING.EXE`
órfão (máquina inteira: zero processos `ping`), e o único filho vivo do `aether.exe` era o próprio
`msedgewebview2.exe`. Contra os 126 tiques que o `taskkill` deixava escrever, o corte agora é feito.

Falta o clique real no Parar da janela: `chat_cancel` (`commands.rs:1477-1482`) só age quando há turno
ativo, e para haver turno ativo teria de se escrever numa conversa dele — o que eu não faço na janela
aberta do usuário. O ramo da parada é o mesmo `encerrar` do prazo e está coberto no processo de verdade
pelo teste `a_parada_e_ouvida_enquanto_o_comando_ainda_rodava` (`local/terminal.rs:639`), cujo
pânico "a parada não cortou" está na 650; o que continua provado só no tubo de
teste é o botão, não o corte.

---

## Décima terceira leitura (2026-12-16): o cartão tinha duas portas, e uma escrevia a credencial

A régua do resumo foi medida pelo caminho real da página, e o achado não estava na linha do
snapshot — estava na outra porta. O mesmo cartão tinha duas origens: o evento
`McpEvent::ApprovalRequested`, que o front desenha chave por chave, e o snapshot
`pending_approvals`, que sobrevive ao reload e já trazia `chave=•`. O evento levava os
argumentos crus:

```
na tela: cartões= 1 | .approval-args= 1 | .approval-resumo= null | porta= evento
cartão inteiro na tela: … Comando cmd /C echo pronto-resumo  Chave sk-…  Negar …
```

O conserto ficou no núcleo, em dois pontos que não se confundem:

- `mcp/approval.rs:25` — `ApprovalRequest::para_tela`, a cópia que sai para a janela, publicada
  em `mcp/execucao.rs:285`. O pedido bruto fica no `Execucao` e é o que a ferramenta recebe;
  `lib.rs:251` é o único assinante em produção, então a máscara não tem como alcançar execução.
- `permissions/mod.rs:168` — `argumentos_mascarados`, e `:175` `varre_valor`: `•` por nome de
  chave e o `[redigido]` canônico por forma de valor, descendo objeto e array. A regra por nome
  sozinha deixaria passar um `token: "abc123"` sem forma de nada; a por forma sozinha deixaria
  passar uma chave sob nome neutro. Os dois eixos estão travados em
  `a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar`.

Transcrições completas, antes e depois, em `FRONT2.md`. A defesa contra o conserto que mente —
mascarar a janela e corromper o que foi aprovado — é
`a_janela_ve_mascarado_e_a_ferramenta_recebe_o_bruto` (`mcp/execucao.rs:1059`), que escreve um
arquivo real e lê o byte original de volta.

## Décima quarta leitura (2026-12-17): um reload, dois cartões, duas execuções

A prova da recarga achou um defeito do produto enquanto conferia se o cartão sobrevive ao F5.
Uma `call_tool` no ar, a janela recarregada, e o núcleo passa a ter **duas** fichas penduradas
da mesma chamada:

```
depois do disparo: ["apr-7"]                       ← controle, sem recarga
t+1s depois do reload: ["apr-8","apr-9"]           ← Page.reload do CDP
t+1s depois do reload: ["apr-10","apr-11"]         ← location.reload() da própria página
```

Aprovadas as duas, a folha gravou duas execuções com tempos próprios — `seq 616` `dur 17203` e
`seq 617` `dur 17491`, ambas `aprovada, ok: true`. Não é o instrumento batendo duas vezes: o
`--reload-js` dispensa o CDP depois do disparo, e a recarga partida da página duplica igual.

O lado culpado foi medido, não deduzido. `scratch/cdp-posta-contagem.mjs` rubrica o
`chrome.webview.postMessage` e conta no `sessionStorage`, que sobrevive ao reload na mesma aba:

```
depois do disparo: ["apr-12"]
posts depois do reload: {"pw":1, "rubricaViva":false}
cartões com este carimbo depois do reload: ["apr-12","apr-13"]
```

Um post da página, duas fichas no núcleo: o reenvio está no transporte WebView2/Tauri, abaixo do
código do aplicativo — e `src/` não tem fila de reenvio alguma (o `localStorage` da casa guarda
idioma em `src/main.tsx:16` e templates em `src/lib/snippets.ts:18`). Como não somos donos do transporte, a
guarda fica onde o efeito é decidido:

- `src-tauri/src/permissions/mod.rs:236` — `chave_do_pedido`: conector + ferramenta + turno + argumentos em
  forma canônica (a `escrita_canonica` de 253, chaves de objeto ordenadas, array na ordem recebida).
- `src-tauri/src/permissions/mod.rs:366` — `PermissionGate::pendurar`: conferir e registrar na mesma trava,
  para duas entregas simultâneas não passarem ambas pelo «não tem».
- `src-tauri/src/mcp/execucao.rs:261-298` — o ramo `Ask` pendura por ela; a cópia não ganha cartão, não dispara
  evento, desamarra o próprio `waiter` (`src-tauri/src/mcp/approval.rs:79`) e sai recusada com o veredicto novo `duplicada`
  (`src-tauri/src/registro.rs:161`; a variante `Duplicada` está em `src-tauri/src/registro.rs:139`), que aparece na folha e no filtro da tela.

`a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita` (`mcp/execucao.rs:1121`) segura
os dois lados da moeda: a cópia é recusada sem abrir ficha nem escrever duas vezes, **e** repetir
depois de resolvida volta a ser uma chamada nova com cartão novo. Uma guarda que recusasse para
sempre seria o remédio virando o buraco.

Re-medido no aplicativo real depois do conserto, com as duas recargas — `--aprova` aprova tudo
o que traz o carimbo da corrida e conta as linhas do arquivo de scratch:

```
comando: cmd /C echo carimbo-1797530599611>> … | recarga: true | aprova: true
depois do disparo: ["apr-1"]            ← Page.reload do CDP
cartões com este carimbo: ["apr-1"]
EXECUÇÕES: 1 para 1 cartões

depois do disparo: ["apr-3"]            ← location.reload() da própria página
EXECUÇÕES: 1 para 1 cartões
```

E a folha conta a cópia recusada ao lado da aprovada, com os mesmos argumentos da mesma corrida
(`scratch/cdp-folha.mjs`; o texto que segue a linha `duplicada` some porque a régua corta o
`alvo` em 90 caracteres, não porque o motivo esteja vazio):

```
{"seq":623,"ferramenta":"executar_comando","veredicto":"aprovada","ok":true,"dur":17736}
{"seq":622,"ferramenta":"executar_comando","veredicto":"duplicada","ok":false,"dur":0}
{"seq":621,"ferramenta":"executar_comando","veredicto":"aprovada","ok":true,"dur":16556}
{"seq":620,"ferramenta":"executar_comando","veredicto":"duplicada","ok":false,"dur":0}
```

Sobre a mesma árvore, as duas réguas do cartão mascarado voltaram verdes depois da guarda:
`Chave •` na tela com `volta do comando: … código 0`, e `.approval-resumo:
"chave=• · comando=cmd /C echo recarga-resumo"` depois do F5.

### Provas de mutação (`scratch/muta-resumo.py`, 17 braços)

Cada âncora exigiu contagem 1 no fonte, e a restauração devolve o texto que a mutação leu — não
a mutação procurada de volta, que era como a corrida anterior abandonava um braço no arquivo. A
corrida de 2026-12-17 está em `scratch/muta-resumo-2.log`; os dez primeiros braços foram
re-corridos junto porque os dois arquivos cresceram desde a rodada de 2026-12-16.

| | mutação | que fica vermelho | o dano |
|---|---|---|---|
| M-R1 | cai a máscara por nome do laço do resumo | `o_resumo_do_pedido_mascara_quem_fala_de_credencial` | o cartão vira onde o segredo aparece |
| M-R2 | igualdade em vez de substring na lista de chaves | `o_resumo_do_pedido_mascara_quem_fala_de_credencial` | `api_key` deixa de ser `key` e o valor vai cru para a tela |
| M-R3 | cai o `pares.sort()` | `o_resumo_do_pedido_ordena_as_chaves_e_cabe_na_tela` | com `preserve_order`, dois cartões do mesmo pedido trocam a linha |
| M-R4 | cai o `deixa_na_medida` do resumo | `o_resumo_do_pedido_ordena_as_chaves_e_cabe_na_tela` | um `command` de três páginas empurra os botões para fora da janela |
| M-R5 | `resumo: String::new()` na ficha pendurada | `o_cartao_pendente_carrega_a_linha_dos_argumentos_sem_o_segredo` | a função certa com o fio solto: o cartão volta a ficar cego depois do F5 |
| M-R6 | evento volta a levar `request.clone()` | `a_janela_ve_mascarado_e_a_ferramenta_recebe_o_bruto` | a porta do evento: era por aqui que a `Chave sk-…` chegava escrita |
| M-R7 | `pedaco_da_valor` corta sem rubricar | `o_resumo_rubrica_o_que_nao_tem_nome_de_segredo` | segredo partido ao meio perde a forma e passa inteiro |
| M-R8 | `varre_valor` devolve a string crua | `a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar` | um `auth.bearer` com cara de chave passa pelo cartão |
| M-R9 | array deixa de recursar | `a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar` | parar no primeiro andar esconde o token do array |
| M-R10 | `if false` na regra por nome | `a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar` | a forma não pega `token: "abc123"`; só o nome pega |
| M-R11 | `pendurar` para de comparar a digital | `a_mesma_chamada_nao_pende_duas_vezes` | toda entrega repetida ganha ficha própria, e duas fichas aprovadas são duas escritas |
| M-R12 | o ramo `Ask` ignora a duplicata devolvida | `a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita` | a guarda calcula e joga fora: o reload volta a rodar o efeito |
| M-R13 | turno fora da digital | `pedido_diferente_tem_cartao_novo` | dois agentes escrevendo o mesmo arquivo fundem, e um é recusado por engano |
| M-R14 | objeto escrito sem ordenar as chaves | `a_chave_canonica_ordena_objeto_e_preserva_array` | o mesmo pedido em outra ordem abre outro cartão |
| M-R15 | array ordenado na forma canônica | `a_chave_canonica_ordena_objeto_e_preserva_array` | `[a,b]` e `[b,a]` viram a mesma chamada: escrita legítima recusada |
| M-R16 | recusa sem desamarrar o `waiter` | `a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita` | fica uma ficha órfã que ninguém vê e alguém ainda pode resolver |
| M-R17 | `duplicada` troca por `negada-card` | `a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita` | a folha diria que a pessoa negou o cartão que ela nunca viu |

Os dezessete saíram vermelhos com o nome do teste escrito, e os arquivos voltaram
byte-idênticos ao baseline tirado antes da primeira mutação: `sha256
src-tauri/src/permissions/mod.rs` =
`951bbaab2535e7ddbdd79e8e3e117166e42fe1f9a2c4c6dd460fd8aed3566e6f`, `sha256
src-tauri/src/mcp/execucao.rs` =
`e86bcb2b87e8318e9bb34da009fadc53449abc948276795f0d7f56309c7d1a17`. O driver fecha com
`todos os arquivos no baseline` e sai 2 se qualquer arquivo driftar.
