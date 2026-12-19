# CONC — a troca de conversa não congela a UI no meio do turno

Dono: frente CONC. Arquivos exclusivos: `src-tauri/src/state.rs`,
`src-tauri/src/commands.rs`. Nada de refatorar a posse do motor neste lote.

## A1 — o defeito (lido no código antes da mudança)

O mutex do motor **é** segurado a geração inteira:

- `state.rs::acquire`, comentário "O guard é segurado durante a geração inteira"
  (linha 431 depois da mudança; ~390 antes). O `MutexGuard` devolvido por
  `acquire` vive até o fim de `run_chat_turn`.
- `commands.rs`, `:1122` à época `let mut guard = ai.acquire(spec)` e `:1181`
  `session::run_turn(&mut loaded.engine, …)` correm sob esse guard, incluindo o gate
  de permissão em `:1173` `runtime.block_on(manager.call_tool(…))`. Isso contradiz
  `CONTRIBUTING.md`, `:49-51` à época ("Lock de motor não é segurado durante a
  geração"). Ver follow-up abaixo, que fecha o item com os números de hoje.

O deadlock **original** de status já estava mitigado: `ai_status` lê `janela` e
`acelerador` em cache (`state.rs:539-541`, e `janela` na linha 676 dele; `commands.rs:1191`, `:1193`), não pelo
lock do motor. O risco **remanescente** e concreto era outro:

- `conversa_nova` / `conversa_abrir` / `conversa_apagar` eram comandos
  **síncronos** (correm na thread da janela) e faziam um check `is_busy` (linhas 806, 830 e
  851 de `commands.rs`, antes da mudança), seguido de `esquecer()` (821, 836, 858), que tomava
  `loaded.lock()` bloqueante
  (`state.rs:359-363` antes: `self.loaded.lock().expect(…)`).
- TOCTOU: o comando via `is_busy == false`, um `chat_send` começava nesse gap
  (`begin()` → `acquire()` segura o motor), e o `esquecer()` seguinte esperava o
  lock do motor **o turno inteiro** na thread da janela. A UI congelava; o card
  de aprovação da ferramenta que o turno espera nunca chegava.

## A correção mínima escolhida (opção a + b do brief)

Tornar a troca **atômica quanto ao início do turno**, reutilizando o próprio
portão de início de turno — o CAS `busy` de `begin()` — em vez de inventar um
lock novo:

1. `state.rs::troca_exclusiva` (364-379): reserva o lugar do turno com o mesmo
   `begin()` que `chat_send` usa. Se já há turno, recusa **na hora** com o motivo
   real (`erros.turnoEmAndamento`). Se não há, a reserva impede que um turno
   comece no meio da troca: o `begin()` do `chat_send` derrota no CAS e devolve
   antes de gerar. O `end()` fica num `Drop` (struct `Reserva`) para que um panic
   na troca não deixe o flag `busy` preso travando todos os turnos seguintes.
2. `state.rs::esquecer` (392-404): agora usa `try_lock`, **nunca** `lock()`. Motor
   ocupado devolve o motivo real (`erros.motorOcupado`) em vez de bloquear;
   envenenamento continua a panicar como o resto do arquivo. Dentro da reserva,
   o único ocupante possível do motor é uma carga (`preload`) ou aplicação de
   adaptadores — um turno já teria derrotado a reserva.
3. `commands.rs` `conversa_nova` (807-830), `conversa_abrir` (837-849),
   `conversa_apagar` (860-878): o corpo inteiro corre dentro de `troca_exclusiva`.
   O `esquecer()` vem **antes** de criar/abrir/apagar e de tocar no buffer vivo:
   se o motor recusar, nada foi mutado — recusa limpa, sem efeito pela metade.

**Por que não deadlock e não segura o lock na geração.** A reserva é um flag
atômico, não um lock: não cria aresta de ordenação. O `esquecer` usa `try_lock`
(nunca espera) e larga o guard antes de o corpo tomar `history`/`resumo`/
`conversas`. Nenhuma passagem nova segura o motor enquanto toma outro lock — a
ordem `loaded → history` que o turno usa continua a única, e a troca não a
percorre aninhada. O caminho de geração (`acquire`/`run_turn`/gate) fica
**intocado**: o guard continua segurado a geração inteira como antes. A correção
só garante que os comandos de conversa nunca **esperem** esse guard.

**Por que não a opção (c) (async).** Tornar os comandos async tiraria o trabalho
da thread da janela, mas não fecharia o TOCTOU nem a disputa de KV/histórico: a
troca ainda poderia correr no meio de um turno. A reserva atômica resolve a
causa, não só o sintoma, e mantém os comandos síncronos como o resto da tela.

## Testes vermelho-primeiro (`state.rs`, módulo `tests`)

- `o_esquecer_nao_espera_o_motor_no_meio_do_turno` (565): segura `loaded.lock()`
  na thread do teste (simula o turno com o motor preso) e chama `esquecer()`
  noutra thread. **Assertion:** `rx.recv_timeout(5s)` devolve um `Err` (motivo
  real), não expira. *Vermelho antes:* o `esquecer` antigo fazia `loaded.lock()`
  e devolvia `()` — bloqueava o turno inteiro, o timeout expirava (e o tipo `()`
  nem carregava uma recusa). *Verde agora:* `try_lock` → `WouldBlock` → `Err`.
- `a_troca_de_conversa_reserva_o_lugar_do_turno` (590): uma troca segura a
  reserva aberta; o teste tenta `ai.begin()` do lado de fora. **Assertion:**
  `!ai.begin()` enquanto a troca está dentro (um turno não começa no meio dela);
  depois de sair, `ai.begin()` volta a `true`. Prova a atomicidade check-and-act
  que fecha o TOCTOU.
- `a_troca_recusa_com_o_motivo_real_quando_ha_turno` (622): com `begin()` já
  tomado (turno em curso), `troca_exclusiva` recusa. **Assertion:** `Err` cujo
  texto contém "turno", e o corpo da troca **não** roda (`AtomicBool` fica
  false) — nada simulado, sem sucesso falso nem efeito pela metade.

Reprodução ao nível da lógica (flag + guard), sem hardware: o motor real não é
carregado; o guard preso simula a geração. Nenhum teste de hardware foi
necessário, então nada ficou `#[ignore]`.

## i18n

- **Reutilizada:** `erros.turnoEmAndamento` (pt-BR "já há um turno em andamento",
  en-US "a turn is already running") — a recusa quando há turno em curso. Já
  existia e já era usada por estes comandos.
- **Nova (registada para o maintainer; locales NÃO foram editados):**
  `erros.motorOcupado` — a recusa do `try_lock` quando o motor está ocupado por
  uma carga/aplicação (não um turno). Sem chave existente que diga isso com
  verdade; `tr` devolve a própria chave até o maintainer a adicionar (defeito
  visível, nunca texto inventado).
  - pt-BR: `"motorOcupado": "o motor está ocupado agora; espere a carga ou o turno terminar para trocar de conversa"`
  - en-US: `"motorOcupado": "the engine is busy right now; wait for the load or the turn to finish before switching conversations"`
  - Sem placeholders. Entra no objeto `erros` dos dois arquivos.

## Follow-up do item regra-vs-código: já tinha decidido (medido 2026-12-18)

O item pedia ao maintainer que escolhesse entre (1) dar ao turno um handle do motor
e (2) reescrever a regra para descrever o código. A escolha foi feita **no mesmo dia,
três horas depois de a folha ser escrita**, e a folha não ficou sabendo:

| hora | commit | o que ele fez |
|---|---|---|
| 12:59 | `b02a397` | escreve este follow-up afirmando que o fonte desmente a regra de `CONTRIBUTING.md` |
| 15:51 | `a7d5f2d` | «O app para de garantir memória que o modelo não leu» — o item de regra vira **«O guard do motor é segurado a geração inteira, e é assim de propósito»** |

Conferido nos dois blobs, não na memória: `git show b02a397:CONTRIBUTING.md` tem a
frase velha na linha 49, `git show a7d5f2d:CONTRIBUTING.md` tem a nova na mesma
linha. A opção 2 foi adotada, e `CONC2.md:39-46` registrou o motivo técnico — «a
regra como escrita estava errada, não o código». O que faltou foi voltar aqui:
`a7d5f2d` reescreveu a regra, abriu a folha `CONC2.md` e não abriu esta. É o segundo
exemplo do achado que a parte 8 de `PLANO.md` nomeou: follow-up mora na folha de quem
o abriu, e quem resolve o assunto escreve na folha do próprio lote.

Os números que as duas seções citavam eram a árvore de 2026-11-20. Contra a árvore
desta roda: a regra em `CONTRIBUTING.md:53-62` (desceu de `:49` porque entraram itens
acima), `acquire` em `state.rs:1068`, os quatro `acquire(` de `commands.rs` em `:2427`,
`:2497`, `:2771` e `:2884`, o `block_on` do gate em `commands.rs:2558`, `bancada::rodar(`
em `commands.rs:3652` dentro de `spawn_blocking` (`:3645`), e o que um clique síncrono
alcança usando `trava_motor_sem_esperar` (`state.rs:930`). Os cinco caminhos que chegam
ao motor pela superfície de IPC estão dentro de `spawn_blocking` de comandos `async`:
regra e fonte dizem a mesma coisa, e é assim que o item fecha.

**A opção 1 continua aberta, e não foi feita.** Um handle possuído pelo turno ainda é o
que separaria «o turno tem o motor» de «o modelo está carregando», e o custo registrado
na época permanece: refatorar a posse de `Engine`/`LoadedModel` dentro do
`Mutex<Option<…>>` e re-ver o gate, que hoje corre sob o guard — e, como `CONC2.md:36-38`
mede, os quatro leitores que hoje se protegem esperando o guard teriam de se proteger de
outra forma. É decisão de design do maintainer, não tarefa de lote cirúrgico.

### O que não havia e passou a haver: o instrumento

O item vivia só no texto do `CONTRIBUTING.md`, e a volta dele é um comando síncrono novo
que chame `ai.acquire(…)` — que é exatamente como `ai_status` travou a interface uma vez.
Entrou `contrato::testes::nenhum_comando_sincrono_espera_o_motor` em
`src-tauri/src/contrato.rs`: varre `commands.rs` bloco a bloco de `#[tauri::command]`,
exige ver os 176 comandos, exige que ao menos três citem o motor, proíbe que bloco
síncrono cite `acquire(`, `aplicar_adaptadores(` ou `bancada::rodar(`, e exige
`spawn_blocking` antes da primeira citação nos assíncronos. Seis mutações corridas
(bateria I, `scratch/mut-motor.py`), todas vermelhas e restauradas byte a byte: I1 e I2
são comandos síncronos falsos que esperam o motor — I2 por função de outro módulo, o
caso que a agulha `bancada::rodar(` existe para ver; I3 quebra a busca por
`spawn_blocking`; I4 quebra o marcador; I5 aponta o leitor para um arquivo que não
existe; I6 quebra a agulha `acquire(`.

## O que foi lido para confirmar

- `state.rs` inteiro (506→~660 linhas): `begin`/`end`/`is_busy` (CAS `busy`),
  `esquecer`, `acquire` (guard segurado), caches `janela`/`acelerador`/`loaded_id`.
- `commands.rs`: os três comandos de conversa, `chat_send` (`begin`→`spawn_blocking`
  →`run_chat_turn`→`end`), `run_chat_turn` (acquire/run_turn/gate sob o guard),
  `ai_status` (lê cache), `bancada_rodar` (mesmo portão `begin`).
- `conversas.rs:276,301,346,491`: `estado` devolve `Estado` e `criar`/`abrir`/`apagar` devolvem
  `anyhow::Result` (o `?` dentro da closure compõe com `troca_exclusiva`).
- `idiomas.rs:122-133`: `tr` cai na própria chave quando ausente — a chave nova
  não quebra a paridade nem o gate; `reset` em `engine.rs:809` limpa o motor `ggml`.
- grep: `AiRuntime::esquecer` só era chamado pelos três comandos (nenhum outro
  caller quebra com a nova assinatura `Result`).

`cargo`/`npm` **não** foram rodados (árvore compartilhada; gate central depois).
Verificação por leitura + testes escritos + raciocínio de ordenação de locks.