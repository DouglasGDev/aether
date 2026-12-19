# MEM — memória e persistência

Frente delegada a um agente, dono único de ai/memoria.rs, conversas.rs e
ai/download.rs. O agente entregou M4 em memoria.rs e parou por estouro de limite
de crédito. O maintainer fechou em cima o resto — os dois HIGH de memoria.rs
(M1, M2) e depois M6, M7, M5 e M3 — cada um com vermelho-primeiro medido e, no
caso dos quatro últimos, o vermelho confirmado contra o código de produção antes
de verdir. O que segue é lido do git diff desta árvore.

Os `arquivo:linha` abaixo foram re-derivados na passagem de 2026-12-01, depois da
terceira metade de M1 (o codificador emprestado por peça, abaixo) e das frentes
que mexeram os três arquivos desde 2026-11-20 — M8 (download.rs), CONC2, CONTRATO
(os `lock()` viraram `trava_estado`, `state.rs:31`) e REDE. Cada âncora é a linha
do símbolo no arquivo de hoje, conferida por `grep -n`.

## Linha de base medida neste lote

- cargo test --lib em src-tauri: 499 passaram, 0 falharam, 7 ignored (gate
  central do maintainer no ponto em que M4, M1 e M2 estavam na árvore, depois da
  correção de compilação). Número da árvore de 2026-11-20, não de hoje.
- npm run build: OK.
- O número re-medido na árvore de hoje está na Finalização embaixo.

## FEITO — M4 [MED] conversa truncada deixa de ser fingida como vista

O defeito: uma conversa cortada pelo teto LIMITE_TRECHOS no meio do laço era
salva no índice com a prova COMPLETA. conversa_vista então a marcava como lida
para sempre, e os trechos que faltaram nunca voltavam a ser indexados.

- src-tauri/src/ai/memoria.rs:1278 `substituir_conversa` ganhou o quarto parâmetro `truncada: bool` (:1283); a
  `FichaConversa` guarda `truncada` (src-tauri/src/ai/memoria.rs:552, com #[serde(default)] em :551) para o
  índice antigo no disco continuar lendo, e a escrita da ficha está em :1299.
- O scan de custódia (src-tauri/src/ai/memoria.rs:3229, com `total_lidas` em :3262) marca `truncada` como
    `prontas.len() < total_lidas` (:3276): só o que coube inteiro é marcado visto.
- O caminho de leitura exige `!ficha.truncada` (src-tauri/src/ai/memoria.rs:947) junto da prova em `conversa_vista` (src-tauri/src/ai/memoria.rs:943), então a conversa
  truncada volta a ser trabalho no próximo turno.

Reparações de teste: os cinco sítios de teste que ainda chamavam
substituir_conversa com três argumentos foram completados com false (são
conversas completas) para destravar a compilação do gate central.

## FEITO — M2 [HIGH] a conta de dimensão não estoura mais

O defeito: no carregar, a checagem blob.len() == trechos.len() * dimensao * 4 era
multiplicação sem checagem. Em release um dimensao danificado no cabeçalho fazia
o produto embrulhar até casar com um blob curto, o índice carregava torto, e a
fatia `vetores[inicio..inicio+dimensao]` (src-tauri/src/ai/memoria.rs:1176, 1359) entrava em pânico
OOB mais tarde, por exemplo via revogar.

- src-tauri/src/ai/memoria.rs:2016 a conta virou uma cadeia `checked_mul`; overflow ou tamanho que
  não bate devolve None — o mesmo caminho honesto de um índice que não bate
  consigo mesmo (indexar de novo).
- Vermelho-primeiro: uma_dimensao_que_estoura_a_conta_nao_carrega
  (src-tauri/src/ai/memoria.rs:4104) — grava um índice de três peças, mente uma dimensão gigante
  (1 << 62) com blob vazio (a colisão que embrulhava para zero) e exige None.

## FEITO — M1 [HIGH] estado() não congela a UI durante a varredura

O defeito, na árvore de 2026-11-20: `varrer_e_embutir` tomava o guard de
`carregado` e o segurava do primeiro ao último arquivo, e `estado()` pedia o mesmo
lock. Como a tela chama `estado()` no seu loop, cada leitura de estado esperava a
varredura inteira — a mesma classe da UI congelada do task #40, agora pelo lado da
memória. A primeira metade da correção foi o espelho; a outra metade — o guard por
varredura inteira — ficou aberta até 2026-12-01 e está na seção abaixo.

- src-tauri/src/ai/memoria.rs:2534 InfoMotor é um espelho pequeno e estável dos fatos do motor
  carregado (dispositivo, na_placa, agrupamento, dimensao, lote), guardado em
  `info_motor: RwLock` está em `src-tauri/src/ai/memoria.rs:2629`, init na `:2679`.
- src-tauri/src/ai/memoria.rs:2847 o espelho é escrito dentro de `carregado()` (`src-tauri/src/ai/memoria.rs:2830`) — o
  único lugar onde um codificador entra no motor — sob o mesmo guard. Ordem de lock
  carregado antes de info_motor; como estado() só lê info_motor, não há ciclo.
- src-tauri/src/ai/memoria.rs:2705 (dentro de `ajustar`, `:2698`) e `:2778` (dentro de `soltar`, `:2768`) —
  os dois pontos de descarga (troca de codificador e
  soltar) limpam o espelho junto, para ele nunca mentir.
- src-tauri/src/ai/memoria.rs:3607 `estado()` lê o espelho (`trava_leitura` na `:3614`) e nunca encosta em
  `carregado`.

Vermelho-primeiro medido: o_estado_nao_espera_o_motor_da_varredura
(src-tauri/src/ai/memoria.rs:4135) segura o lock do motor como um vetor em curso faz e exige que
estado() devolva em até 500 ms. Confirmado vermelho com o lock do motor de volta em
estado() (panico programado por recv_timeout) e verde com o espelho. O gate
central rodou 499/0 depois de retirar a injeção de prova.

## FEITO — M1 (terceira passagem, 2026-12-01) o codificador é emprestado por peça

O defeito que sobrou: o espelho tirou a tela do caminho do lock, mas a varredura
continuou segurando `carregado` do primeiro ao último arquivo — e quem precisava do
motor para *responder* era recusado, não esperado. `buscar_com_notas` devolvia
`erros.memoriaIndexando` enquanto houvesse varredura, então uma conversa aberta
durante um índice não lembrava de nada: o "quando atinge, interfere em outros chats"
era este gate, e ele era pior num hardware sem placa, onde embutir é mais lento.

- src-tauri/src/ai/memoria.rs:2521 `Motor` é o que se descobre do codificador antes de contar vetor
  (ids, dimensao, agrupamento). O `ids` é o pino: `carregado()` pode trocar de
  codificador entre duas aquisições, e um índice com vetores de dois modelos não é
  um índice — é ruído comparado.
- src-tauri/src/ai/memoria.rs:2863 `motor()` lê e devolve o lock; src-tauri/src/ai/memoria.rs:2881 `com_motor()`
  empresta o codificador por uma unidade de vetor e recusa (`erros.memoriaTrocouModelo`,
  `locales/pt-BR.json:1714`, mesma linha no `en-US`) quando o pino não bate;
  src-tauri/src/ai/memoria.rs:2897 `pecas_do()`
  fatia sob o mesmo empréstimo e src-tauri/src/ai/memoria.rs:2903 `embeber()` conta um vetor.
- Os quatro laços que seguravam o guard passaram a tomar o motor peça por peça:
  `varrer_e_embutir` (`src-tauri/src/ai/memoria.rs:3713`) toma o motor por peça na `:3826` e na `:3840`, e no
  fim leva o histórico e a base (`:3885`, `:3891`); `fundir_conversas` (`src-tauri/src/ai/memoria.rs:3157` →
  `escrever_conversas` `:3229`, com a peça lida na `:3252` e o vetor contado na `:3268`);
  `sincronizar_base` (`src-tauri/src/ai/memoria.rs:3453` → `escrever_notas` `:3535`, com a `:3557` e a `:3565`).
  Os dois helpers perderam o parâmetro `carregado: &mut
  Carregado`, e com ele a razão de existirem separados: quem segurava o lock e
  chamava `carregado()` de novo morria ali, porque o mutex não é reentrante.
- src-tauri/src/ai/memoria.rs:3292 `buscar_com_notas` não pergunta mais por `esta_indexando()` (`:2715`). O que ela
  responde é o snapshot publicado, que a varredura renova a cada `SALVAR_A_CADA`
  arquivos (`:3857`) — o que ela ainda não leu está fora, e é para isso que o varrer serve.
- As recusas que não eram lock ficaram: `apagar` (src-tauri/src/ai/memoria.rs:2743) e `soltar`
  (`:2768`) não apagavam/descarregavam no meio de uma leitura de pesos, `revogar`
  (`:3032`) devolve 0 porque a própria varredura reterá o que saiu da lista, e
  `fundir_conversas` (`:3161`) e `sincronizar_base` (`:3465`) cedem o índice à
  varredura, que o regrava no fim.
- src-tauri/src/ai/memoria.rs:3836 o *Parar* agora é obedecido no meio de um arquivo: o laço de peças
  verifica `cancelado` antes de cada vetor e sai por `break 'varredura` (`:3838`) sem
  chamar `adicionar` (`:3843`), então o arquivo volta inteiro na próxima varredura — a
  assinatura dele não foi gravada.
- src-tauri/src/ai/memoria.rs:3165 a ordem declarada continua `escritores → carregado → indice`, com
  uma diferença: o carregado agora é tomado por peça, não por trabalho inteiro.

Vermelho-primeiro: `a_busca_responde_enquanto_a_varredura_corre` (src-tauri/src/ai/memoria.rs:4175)
declara a varredura em curso e exige que `buscar` atravesse o estado de `ocupado` e
responda pelo que falta de verdade — nenhum codificador instalado. Vermelho medido
com o gate de volta em src-tauri/src/ai/memoria.rs:3292: o erro devolvido era "a memória está
indexando as pastas agora". Verde sem ele.

O que continua sem medição é o prazo do empréstimo — "a busca espera no máximo o
vetor de uma peça" é aritmética do código (o guard morre dentro de `embeber`), não
número rodado: medir exige um codificador GGUF na máquina e a janela aberta, e o
número real depende do lote e da placa. Fica com o #6.

## Segunda passagem do maintainer — o que o limite de crédito deixou

M5, M6, M7 e M3 sobraram para o maintainer e estão fechados abaixo, cada um com
o vermelho-primeiro rodado contra o código de produção antes de verdir.

## FEITO — M6 [MED] um índice corrompido não apaga as conversas

O defeito: `Conversas::novo` lia o sumário com `ler_json::<Indice>().unwrap_or_default()`.
Um `indice.json` truncado virava lista vazia e cada `<id>.json` — que existe
sozinho, com mensagens, título e resumo — ficava órfão: a pessoa abre o app e
some o histórico inteiro, sem erro nenhum.

- conversas.rs:233 `reconstruir_indice` percorre a pasta, lê cada conversa e
  refaz a ficha (título, datas, ordem por `atualizada`).
- conversas.rs:269 o parse do sumário virou `match`: `Ok` usa o índice (:270), `Err`
  reconstrói do disco (:271). O sumário é cache, não fonte da verdade — quem manda é o
  arquivo da conversa.

Vermelho-primeiro: `um_sumario_corrompido_nao_apaga_as_conversas`
(src-tauri/src/conversas.rs:1202) grava uma conversa, pisa só no `indice.json` com `b"{"` e
exige que a reabertura liste a conversa, com o título certo, e que `abrir`
devolva o histórico do arquivo.

## FEITO — M7 [MED] o lock cobre o arquivo e o índice juntos

O defeito: `renomear` e `gravar` faziam ler→mudar→gravar do arquivo da conversa
fora do mutex; o lock protegia só o update do sumário depois. Um renomear durante
um save de turno lia o mesmo estado que o save e escrevia o arquivo inteiro por
cima — o último a escrever apagava o título escrito à mão ou as mensagens do
turno.

- `renomear` (conversas.rs:378, lock em :392) e `gravar` (conversas.rs:454, lock em :471) tomam
  `trava_estado(&self.indice)` antes de ler o arquivo e só soltam depois de
  `gravar_json` + update da ficha + `salvar_indice`. (A frente CONTRATO trocou o
  `.lock()` daquela hora por `trava_estado`, que recupera de lock envenenado.)
- Escrito no `gravar` e comprovado ao rodar: a escrita é atômica contra um
  leitor (`.tmp` + rename), não contra uma segunda escrita que começou lendo um
  estado anterior. As duas escritas ainda disputam o mesmo `<nome>.json.tmp`
  determinístico.

Vermelho-primeiro: `renomear_e_gravar_concorrentes_nao_se_atropelam`
(src-tauri/src/conversas.rs:1222) — 150 rodadas, cada uma semeando a conversa e soltando um
`renomear` e um `gravar` no mesmo id por `Barrier`, exigindo os dois efeitos no
arquivo final. Verde: 0 perdidas. Vermelho medido com o lock de volta só no
sumário: as 150 rodadas perderam efeito, e o sintoma foi pior que o previsto —
`JSON inválido em <id>.json: trailing characters`, as duas escritas no mesmo
`.tmp`. O lock também protege o arquivo temporário.

## FEITO — M5 [MED] escritores do índice serializados

O defeito: `revogar` e a revalidação de conversas de um turno (`fundir_conversas`)
faziam ler-cópia → mudar → gravar-disco → publicar sem trava compartilhada. Dois
escritores concorrentes liam a mesma cópia e o último publicar ressuscitava no
disco e na memória o trecho que o primeiro acabou de apagar — inclusive o de uma
pasta revogada.

- src-tauri/src/ai/memoria.rs:2642 guarda `escritores: Mutex<()>` no `Custodio`.
- src-tauri/src/ai/memoria.rs:3003 `escrever_indice` é o único caminho de escrita fora da
  varredura: trava (`:3007`) → lê → muda → grava → publica.
- src-tauri/src/ai/memoria.rs:3030 `revogar` passou a usar o helper; src-tauri/src/ai/memoria.rs:3157
  `fundir_conversas` segura a mesma trava do ler-cópia ao publicar (`:3167`).
- Ordem declarada: `escritores → carregado → indice`. A varredura não pega
  `escritores` — ela já é exclusiva por `ocupado`, e os escritores se recusam
  enquanto ela corre (`revogar` :3032 e `fundir_conversas` :3161 devolvem 0 antes
  de tomar a trava), então os dois conjuntos nunca se encontram na mesma trava. É
  por isso que a correção certa é a trava nova, não alargar a existente.

Vermelho-primeiro: `dois_escritores_do_indice_nao_se_atropelam` (src-tauri/src/ai/memoria.rs:4295)
semeia três arquivos, e por 150 rodadas solta dois `escrever_indice` concorrentes
apagando arquivos diferentes, exigindo que sobre só o terceiro. Verde: 0
perdidas. Vermelho medido com a trava retirada (sozinha, sem ela): 150 de 150
rodadas com o arquivo apagado de volta no índice — `left: 150, right: 0`.

## FEITO — M3 [MED] corpo silencioso e *Parar* durante o silêncio

O defeito: o cliente só tinha `connect_timeout`. Um servidor que aceita, manda os
cabeçalhos e então silencia no meio do corpo pendurava `stream.next()` para
sempre — o `.part` congelado no ar, sem falha e sem retentativa. E o cancelamento
era checado apenas quando um chunk chegava, então o botão *Parar* não fazia nada
durante a pendura.

- download.rs:72 `client()` chama `client_com_leitura(Duration::from_secs(30))`
  — a cadeia real de produção ganhou `.read_timeout` (a função em download.rs:78, a
  chamada em :88). É por leitura, não pelo corpo inteiro: um servidor lento mas vivo segue mandando
  peças; o que cai é o silêncio, e ele vira falha retentável na fila de
  tentativas. O prazo é parâmetro só para o teste encurtá-lo, sem duplicar a
  cadeia — o que se prova é a configuração da produção.
- download.rs:253 `vigiar_cancelamento` e download.rs:539: a espera por chunk
  virou `tokio::select!` contra o cancelamento, que devolve `Cancelled` no meio
  da espera por bytes (:541, com o `stream.next()` ao lado em :540).
- download.rs:1118 a variante `Silenciar { bytes }` do servidor de teste: anuncia
  o corpo inteiro, entrega `bytes` e então silencia com a conexão aberta, sem
  fechar. É o corpo que para depois que o `connect_timeout` já passou.

Vermelho-primeiro medido (os dois verdes acima, cada um com o guard retirado):
- `parar_responde_durante_um_corpo_que_silenciou` (download.rs:1453): sem o
  `select!`, o download ficou pendurado e o veredito de 5 s do próprio teste
  disparou — "o *Parar* não respondeu durante o silêncio".
- `um_corpo_que_silencia_vira_falha_retentavel_pelo_read_timeout`
  (download.rs:1487): sem o `.read_timeout` da produção, o download ficou
  pendurado e o veredito de 10 s disparou. Com ele, cada silêncio vira uma
  pedida e a retentativa para no número de tentativas, sem publicar nada.

Os dois vermelhos foram rodados contra o código de produção (a linha do
`read_timeout` foi retirada de `client_com_leitura`, não do teste).

## Finalização desta frente

M1, M2, M4, M5, M6, M7 e M3 estão na árvore, com M1 fechado em duas passagens: a
do espelho (2026-11-20) e a do codificador emprestado por peça (2026-12-01), que
é a que devolve a busca para uma conversa aberta durante a varredura.

Gate central re-medido na árvore de hoje, depois da terceira passagem de M1:
`cd src-tauri && cargo test --lib` → **859 passaram, 0 falharam, 12 ignored,
finished in 6,92 s**; `cargo check --all-targets` → **zero avisos**;
`npm run build` → **`✓ built in 573 ms`**, chunk de entrada 77.747 B abaixo do
teto de 160.000 B, sem aviso de bloco grande. A linha de 509 acima era a árvore
de 2026-11-20; os outros itens do lote (download, busca web, base curada, casa
`.aether`) entraram entre as duas datas e explicam a diferença.
memoria.rs, conversas.rs e download.rs continuam sob um único dono.
