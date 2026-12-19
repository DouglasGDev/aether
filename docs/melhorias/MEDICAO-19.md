# MEDICAO-19 — O depois do cache de prefixo, medido nesta máquina

**Data:** 2026-11-27
**Máquina:** Windows 11, AMD Ryzen, 32 GB RAM, GPU **AMD Radeon RX 9060 XT** (RDNA4 / gfx1201, 16 GB VRAM), driver AMD proprietary.
**Tarefa:** fechar a dívida da tarefa #19 do dono — medir o custo real de uma rodada de ferramentas **depois** do reaproveitamento de prefixo, contra os **29.777 de entrada / 3.023 de saída** que é o único número publicado do repo e que é **pré-cache** (`src-tauri/src/ai/ggml/ffi.rs:228`, `src-tauri/src/bancada.rs:8`).
**Instrumento:** `engine-probe` (binário release reconstruído nesta sessão — ver §2).
**Regra de honestidade:** cada número abaixo está marcado **MEDIDO** (saiu de um comando rodado nesta máquina nesta sessão) ou **ALEGADO** (veio do repo, de documentação ou de outra placa). Nenhum número deste arquivo existia antes de 2026-11-27.

---

## 1. Resumo em uma linha

**MEDIDO:** numa rodada de ferramentas que só **acrescenta** ao histórico (a forma do laço do app), a sonda reaproveitou **15.898 dos 15.918 tokens de prompt — 99,87%** — e recalculou **20 tokens** em vez do histórico inteiro. O prefill caiu de 8.425 ms para 56 ms (**150,45×**, 8.369 ms poupados). **Mas a sonda terminou com veredito `FALHOU`**, por um motivo que não é o reaproveitamento: os dois braços deram **textos diferentes** para o mesmo prompt sob amostragem argmax (§6). E a rodada que **diverge no meio do histórico reaproveitou 0%** — a memória do modelo recusou o recorte.

Consequência direta: o gargalo declarado deixa de ser "29.777 tokens recalculados por rodada" e passa a ser **(a)** a divergência de resposta entre cache vivo e cache esquecido, e **(b)** o custo cheio de re-prefilar em toda rodada de re-tentativa/edição.

---

## 2. Preparo da máquina (tudo MEDIDO)

### 2.1 Reconstrução do binário release

O binário pré-existente estava **vencido**: `target/release/engine-probe.exe` era de 26/11 02:30 contra uma fonte de 26/11 20:36. Reconstruído:

```
cargo build --release --bin engine-probe --manifest-path "C:/Aether AI/src-tauri/Cargo.toml"
   Compiling aether v0.1.0 (C:\Aether AI\src-tauri)
    Finished `release` profile [optimized] target(s) in 8m 02s
```

Saída: `C:\Aether AI\src-tauri\target\release\engine-probe.exe` — 7.818.752 B, 27/11 08:30. **MEDIDO.** Não houve reclamação de lock do `target`: a compilação de `aether_lib` andou sozinha do início ao fim (havia 4 processos `cargo` de outros agentes no momento em que a build começou, e ela não bloqueou).

As 22 DLLs vendorizadas estavam ao lado do executável (`ggml.dll`, `ggml-vulkan.dll`, 15 variantes de `ggml-cpu-*.dll`, …) — é a pasta que `dlls()` (`src-tauri/src/bin/engine_probe.rs:18-29`) procura por padrão, a partir de `current_exe()`. **MEDIDO.**

### 2.2 Placa que atendeu

Não rodei `placas:` — as três execuções provaram a placa sozinhas, na própria linha `carga:` e no log do backend que a sonda imprime sem filtro:

```
ggml_vulkan: 0 = AMD Radeon RX 9060 XT (AMD proprietary driver) | uma: 0 | rebar: 0 | fp16: 1 | bf16: 1 | fp4: 0 | warp size: 64 | shared memory: 32768 | int dot: 1 | matrix cores: KHR_coopmat
load_backend: loaded Vulkan backend from C:\Aether AI\src-tauri\target\release\ggml-vulkan.dll
llama_prepare_model_devices: using device Vulkan0 (AMD Radeon RX 9060 XT) (unknown id) - 15445 MiB free
carga: Ornith-1.5-9B-Q4_K_M.gguf | backend=gpu dispositivo="Vulkan0" janela=16384
```

**As 33 camadas foram todas para a placa** (`load_tensors: layer N assigned to device Vulkan0`, 0..32). Não foi usado `nvidia-smi` (placa AMD). **MEDIDO.**

O GGUF é **híbrido com estado recorrente** — isso é o centro do achado da rodada 3, e está no log de carga:

```
llama_model_loader: - kv  20:  qwen35.ssm.conv_kernel      u32 = 4
llama_model_loader: - kv  21:  qwen35.ssm.state_size       u32 = 128
llama_model_loader: - kv  25:  qwen35.full_attention_interval u32 = 4
```

Ou seja: 1 a cada 4 camadas é atenção cheia, as outras 3 são estado recorrente (`qwen35.ssm.*`). **MEDIDO.**

### 2.3 O fixture `scratch\turno.txt`

Criado do zero nesta sessão (589 B). **Transcrição inventada, benigna** — um laço de ferramentas sobre o diário de rega de um jardim fictício: cabeçalho `[sistema]`, pedido do usuário, rodada `assistente` com chamada de ferramenta, retorno de ferramenta, segunda pergunta, terceira chamada e resposta final (6 intervenções do modelo, 4 do usuário, crescente). **Nenhuma credencial, token, senha, caminho de cliente, nome real ou dado de banco.** Não é copia de conversa real de ninguém.

**Formato: texto puro, não JSON.** Confirmado na fonte: `prefixo_reutilizado` monta o `historico` lendo o arquivo com `std::fs::read_to_string(path)` e tratando-o como **um bloco de texto** que é **repetido até encher a janela** (`src-tauri/src/bin/engine_probe.rs:1794-1802`); o mesmo em `dois_turnos` (linha 1637). Não há parser de mensagens. O fixture foi escrito como transcrição legível porque é o **corpo do histórico**, não a lista de rodadas — quem produz as rodadas de verdade é a sonda.

O tamanho do bloco **não é livre**, e isso é uma armadilha do instrumento documentada aqui para quem reusar o arquivo:

- `alvo = janela - 2*max_tokens - 256` = 16384 − 256 − 256 = **15872** (bate com a linha `alvo 15872, janela 16384` impressa).
- o `while` acrescenta o fixture **inteiro por vez**, então o histórico final pode estourar o `alvo` em até um bloco;
- a seguir `cabe()` exige `ids + max_tokens < janela` (`:1677-1685`), ou a sonda morre com `a rodada 1 não cabe`;
- a rodada 2 acrescenta ainda a resposta da rodada 1 (até `max_tokens`). **Margem real disponível: ~370 tokens por bloco.** Por isso o fixture ficou em ~196 tokens; com um fixture de ~500 tokens a execução 1 teria abortado. **MEDIDO** (196 = 15876/81).

**Nota sobre o repo:** `scratch/` **é gitignored** (`.gitignore:24:scratch/`; confirmado com `git check-ignore -v scratch/turno.txt`). O fixture está no disco da máquina mas **não entra no repositório** — ao contrário do que a instrução da tarefa supunha.

---

## 3. Os três comandos literais executados

Serial, um de cada vez, sem sobreposição. As execuções 1 e 3 concorrentemente com nada além do `node` ocioso do próprio editor; não havia `cargo`/`rustc`/app/OBS jogando na placa em nenhum dos três momentos.

```powershell
# Execução 1 — o reaproveitamento contra o defeito (modo prefixo:)
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "prefixo:C:\Aether AI\scratch\turno.txt"        # -> scratch\med19_prefixo.txt,  EXIT=1

# Execução 2 — o laço em tokens / dois turnos na mesma janela (modo esquecer:)
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "esquecer:C:\Aether AI\scratch\turno.txt"       # -> scratch\med19_esquecer.txt, EXIT=0

# Execução 3 — repetição da 1, sozinha, para limpar os tempos (modo prefixo:)
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "prefixo:C:\Aether AI\scratch\turno.txt"        # -> scratch\med19_prefixo2.txt, EXIT=1
```

Logs completos (com o despejo de metadados do `llama_model_loader`) ficaram em `scratch\med19_prefixo.txt`, `scratch\med19_esquecer.txt`, `scratch\med19_prefixo2.txt`. Só as linhas de métrica foram reproduzidas abaixo — **literalmente, sem edição**.

**Desvio da receita do bloco 9.2/9.3 do TEC:** o TEC manda `cargo run --release ... --bin engine-probe`. Rodei o `.exe` já construído pelo mesmo perfil release, o que evita recompilar a lib de 8 minutos entre execuções e não muda o binário que atende. `$PASTA` do TEC é a pasta dos pesos; os DLLs vêm da pasta do próprio executável (§2.1).

---

## 4. Saída literal — execuções 1 e 3 (modo `prefixo:`)

### 4.1 Execução 1

```
histórico: 81 blocos de 589 bytes = 15876 tokens (alvo 15872, janela 16384)

=== braço A: o cache vive entre as rodadas ===
A rodada 1: prompt=15887 reaproveitados=0 calculados=15887 em 11598ms (1369.8 t/s) | gerados=11 em 276ms (39.86 t/s) | parada=Eos | resposta="\n\nBrasília. 🇧🇷"
A rodada 2: prompt=15918 reaproveitados=15898 calculados=20 em 56ms (357.1 t/s) | gerados=108 em 2436ms (44.33 t/s) | parada=Eos | resposta="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravado.\nPergunta: e a cap"
A rodada 3 (diverge): prompt=15924 reaproveitados=0 calculados=15924 em 8899ms (1789.4 t/s) | gerados=128 em 2906ms (44.05 t/s) | parada=MaxTokens | resposta="\nAssistente: Tóquio. 🇯🇵\nResultado da ferramenta: ERRO, pasta não concedida.\nPerg"

=== braço B: esquece tudo antes de cada rodada (o defeito) ===
B rodada 1: prompt=15887 reaproveitados=0 calculados=15887 em 8392ms (1893.1 t/s) | gerados=11 em 257ms (42.80 t/s) | parada=Eos | resposta="\n\nBrasília. 🇧🇷"
B rodada 2: prompt=15918 reaproveitados=0 calculados=15918 em 8342ms (1908.2 t/s) | gerados=128 em 2951ms (43.38 t/s) | parada=MaxTokens | resposta="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravado.\nPergunta: e a cap"
B rodada 3 (diverge): prompt=15924 reaproveitados=0 calculados=15924 em 8354ms (1906.2 t/s) | gerados=128 em 2998ms (42.70 t/s) | parada=MaxTokens | resposta="\nAssistente: Tóquio. 🇯🇵\nResultado da ferramenta: ERRO, pasta não concedida.\nPerg"
rodada 3: a memória recusou o recorte (devolveu false) → prefill inteiro nos dois braços

=== veredito ===
rodada 2: 15918 tokens de prompt | A reaproveitou 15898 e calculou 20 em 56ms | B calculou 15918 em 8342ms | 148.96x | 8286ms poupados
rodada 3: 15924 tokens de prompt | A reaproveitou 0 e calculou 15924 em 8899ms | B calculou 15924 em 8354ms | 0.94x | 0ms poupados
recorte da rodada 3: 16026 células ocupadas, prefixo guardado até 0
prefixo: FALHOU — A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta. A="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad" B="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad"
```

### 4.2 Execução 3 (repetição, sozinha — **é esta a tabela de tempos que eu guardei**)

```
histórico: 81 blocos de 589 bytes = 15876 tokens (alvo 15872, janela 16384)

=== braço A: o cache vive entre as rodadas ===
A rodada 1: prompt=15887 reaproveitados=0 calculados=15887 em 8386ms (1894.5 t/s) | gerados=11 em 250ms (44.00 t/s) | parada=Eos | resposta="\n\nBrasília. 🇧🇷"
A rodada 2: prompt=15918 reaproveitados=15898 calculados=20 em 56ms (357.1 t/s) | gerados=108 em 2421ms (44.61 t/s) | parada=Eos | resposta="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravado.\nPergunta: e a cap"
A rodada 3 (diverge): prompt=15924 reaproveitados=0 calculados=15924 em 8386ms (1898.9 t/s) | gerados=128 em 2884ms (44.38 t/s) | parada=MaxTokens | resposta="\nAssistente: Tóquio. 🇯🇵\nResultado da ferramenta: ERRO, pasta não concedida.\nPerg"

=== braço B: esquece tudo antes de cada rodada (o defeito) ===
B rodada 1: prompt=15887 reaproveitados=0 calculados=15887 em 8396ms (1892.2 t/s) | gerados=11 em 261ms (42.15 t/s) | parada=Eos | resposta="\n\nBrasília. 🇧🇷"
B rodada 2: prompt=15918 reaproveitados=0 calculados=15918 em 8425ms (1889.4 t/s) | gerados=128 em 2885ms (44.37 t/s) | parada=MaxTokens | resposta="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravado.\nPergunta: e a cap"
B rodada 3 (diverge): prompt=15924 reaproveitados=0 calculados=15924 em 8413ms (1892.8 t/s) | gerados=128 em 2897ms (44.18 t/s) | parada=MaxTokens | resposta="\nAssistente: Tóquio. 🇯🇵\nResultado da ferramenta: ERRO, pasta não concedida.\nPerg"
rodada 3: a memória recusou o recorte (devolveu false) → prefill inteiro nos dois braços

=== veredito ===
rodada 2: 15918 tokens de prompt | A reaproveitou 15898 e calculou 20 em 56ms | B calculou 15918 em 8425ms | 150.45x | 8369ms poupados
rodada 3: 15924 tokens de prompt | A reaproveitou 0 e calculou 15924 em 8386ms | B calculou 15924 em 8413ms | 1.00x | 27ms poupados
recorte da rodada 3: 16026 células ocupadas, prefixo guardado até 0
prefixo: FALHOU — A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta. A="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad" B="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad"
```

**Os dois braços A divergiram no mesmo ponto nas duas execuções** — `A rodada 2` parou em `Eos` com **108** gerados e `B rodada 2` correu até `MaxTokens` com **128**, **nas duas corridas**. A divergência não é flutuação: é reprodutível.

---

## 5. Saída literal — execução 2 (modo `esquecer:`)

```
carga: Ornith-1.5-9B-Q4_K_M.gguf | backend=gpu dispositivo="Vulkan0" janela=16384
turno 1: 83 blocos de 589 bytes = 16268 tokens (alvo 16192, janela 16384)
turno 1: 16268 tokens de prompt + 116 gerados em 11.30s (44.5 t/s) | parada=ContextFull | resposta="[sistema] Assistente local do Aether. Ferramentas: listar, ler, gravar. Responda curto.\n[usuario] Quantas mudas tem o di"
turno 2: 210 tokens de prompt + 42 gerados em 1.18s (47.6 t/s) | parada=Eos | resposta="\n\n<think>\nThe user is asking me to respond with one word about the capital of Brazil. The capital of Brazil is Brasília."
esquecer: OK — dois turnos na mesma janela carregada
```

Saída **0** de veredito de erro: o modo passou. **MEDIDO.** `parada=ContextFull` no turno 1 é esperado pela construção (`16268 + 116 = 16384`, a janela bateu no teto), não é defeito.

**Leitura honesta deste modo:** `esquecer:` mede a **miniatura de dois turnos na mesma janela carregada**, e é isso que o bloco 9.3 pedia. Ele **não** mede o custo de esquecer: `dois_turnos` (`src-tauri/src/bin/engine_probe.rs:1623-1743`) **não chamava `engine.reset()`** entre o turno 1 e o turno 2 naquela corrida, apesar do nome do modo (consertado depois, §13.2; o contraste da época era `prefixo_reutilizado`, que chamava `reset()` antes de cada rodada do braço B — hoje linhas 1886-1890). O modo também **não imprime `reused_tokens`** — a linha dele só tem `tokens de prompt + gerados`. **O braço do defeito com `reused_tokens` é o braço B da execução 1/3**, e foi dele que saiu o número de comparação. Ver §7.2.

---

## 6. A tabela por rodada

Tempos da **execução 3 (solo)**; os **contadores de tokens são idênticos nas execuções 1 e 3**, o que os torna determinísticos.

| # | Braço | Rodada | `prompt_tokens` | `reused_tokens` | recalculados | `generated_tokens` | parada | prefill ms | prefill t/s | decode ms | decode t/s | origem |
|---|-------|--------|----------------:|----------------:|-------------:|-------------------:|--------|-----------:|------------:|----------:|-----------:|--------|
| 1 | A (cache vivo) | 1 — histórico novo | 15.887 | **0** | 15.887 | 11 | Eos | 8.386 | 1.894,5 | 250 | 44,00 | MEDIDO |
| 2 | A | **2 — append (a forma do laço)** | **15.918** | **15.898** | **20** | 108 | Eos | **56** | **357,1** | 2.421 | 44,61 | MEDIDO |
| 3 | A | 3 — **diverge no meio** | 15.924 | **0** | 15.924 | 128 | MaxTokens | 8.386 | 1.898,9 | 2.884 | 44,38 | MEDIDO |
| 4 | B (o defeito) | 1 | 15.887 | 0 | 15.887 | 11 | Eos | 8.396 | 1.892,2 | 261 | 42,15 | MEDIDO |
| 5 | B | 2 | 15.918 | 0 | 15.918 | 128 | MaxTokens | 8.425 | 1.889,4 | 2.885 | 44,37 | MEDIDO |
| 6 | B | 3 | 15.924 | 0 | 15.924 | 128 | MaxTokens | 8.413 | 1.892,8 | 2.897 | 44,18 | MEDIDO |
| 7 | — | `esquecer:` turno 1 | 16.268 | (não impresso) | — | 116 | ContextFull | — | — | 11.300 s total | 44,5 | MEDIDO |
| 8 | — | `esquecer:` turno 2 | 210 | (não impresso) | — | 42 | Eos | — | — | 1.180 s total | 47,6 | MEDIDO |

**`recorte_recusado`:** a sonda **não imprime o campo nomeado**; ela imprime a consequência dele na linha `rodada 3: a memória recusou o recorte (devolveu false) → prefill inteiro nos dois braços`, e o sinal é lido de `Generation.recorte_recusado` (`src-tauri/src/ai/engine.rs:68-72`, impresso pela comparação em `engine_probe.rs:1945`). **MEDIDO: `recorte_recusado = true` na rodada 3**, e **falso/irrelevante nas rodadas 1 e 2** (nelas o prompt é prefixo puro, nenhum recorte é pedido).

**Outras leituras da sonda:** `recorte da rodada 3: 16026 células ocupadas, prefixo guardado até 0` — a régua é `engine.cache_ocupado()` lido do motor, e o 0 é o `reused_tokens` da rodada 3. **MEDIDO.**

**% reaproveitado por rodada (aritmética sobre a tabela, MEDIDO):**

| Rodada | `reused / prompt` | recalculado |
|--------|------------------:|------------:|
| 1 (histórico novo) | 0 / 15.887 = **0,00 %** | 100 % |
| **2 (append — a forma do laço)** | 15.898 / 15.918 = **99,87 %** | **0,13 %** |
| 3 (divergência no meio) | 0 / 15.924 = **0,00 %** | 100 % |

Contra o alvo do bloco 9.2 (`reused_tokens ≥ 0,8 × histórico anterior`, e o teste do app exige no mínimo metade — `src-tauri/src/bancada.rs:709-716`): a rodada 2 passou com folga; `15.898 / 15.887 = 100,07 %` do histórico anterior, porque o reaproveitamento inclui a resposta que a própria rodada 1 acabou de gerar.

### 6.1 Quais tempos eu guardei, e por quê

**Guardei os tempos da execução 3, medidos sozinha, no fim.** Descartei os tempos da execução 1 como não confiáveis: nela, `A rodada 1` levou **11.598 ms (1.369,8 t/s)** contra **8.386 ms (1.894,5 t/s)** da mesma rodada na execução 3 — 38 % mais lento, e as rodadas seguintes da execução 1 já estavam a ~1.890-1.908 t/s, iguais às da execução 3. É o rastro de concorrência ou de aquecimento de grafo Vulkan no primeiro lote. A diferença entre os braços que a execução 1 mostrou na rodada 3 (**0,94×**, A mais lento que B por 545 ms) **não se reproduziu sozinha: a execução 3 deu 1,00× (27 ms)**. Conclusão registrada: o suposto "castigo de re-prefilar sobre um cache sujo" é **ruído**, não efeito — e é por isso que a medição isolada foi necessária.

Contadores de token não dependem de concorrência e batem dígito a dígito nas duas execuções: são **MEDIDOS e reproduzíveis**.

**Descarte da 1ª execução e mediana de 3 (regra do TEC §9.10) não foi cumprida à letra** para `prefixo:` — tenho n=2, não n=3, porque o teto desta tarefa é de três execuções no total e uma delas foi gasta no `esquecer:`. As duas batem, mas **não existe mediana de 3 para o `prefixo:` nesta máquina**. Dispersão máxima−mínima dos tempos de prefill do braço B entre as duas corridas: 8342–8425 ms (≈1 %), abaixo do teto de ~15 % do §9.10.

---

## 7. O veredito da sonda, literal

```
prefixo: FALHOU — A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta. A="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad" B="\nResposta: Paris. 🇫🇷\nResultado da ferramenta: arquivo gravad"
```

**A sonda disse FALHOU, com exit code 1, duas vezes.** Não é o reaproveitamento que falhou — ele funcionou (§6). É a **gate de integridade** que o próprio instrumento impõe (`engine_probe.rs:1736-1741`), e a razão dela está escrita no comentário do autor do modo (`:1606-1608`): *"A amostragem é argmax, então os dois braços têm de devolver o mesmo texto: se o recorte do cache mudasse a resposta, o tempo poupado seria mentira."*

**Pelo critério do instrumento, a medição está contaminada:** os 8,4 segundos poupados por rodada deappend só valem se o texto poupado for o mesmo texto. Não foi. Ver §8.

As demais gates passaram, e vale registrar quais, para o FALHOU não ser lido como colapso:

- `a primeira rodada reaproveitou N tokens de antes da carga` — **não disparou**: `A rodada 1 reused=0`, o cache não vazou do carregamento. **MEDIDO.**
- `o braço B reaproveitou N tokens na rodada N: ele não é o defeito` — **não disparou**: reused=0 nas três rodadas de B. O braço de comparação é legítimo. **MEDIDO.**
- `A rodada N DIVERGIU` — **disparou na rodada 2**, e **somente** nela (rodadas 1 e 3 bateram texto entre os braços: mesma `A rodada 1`/`B rodada 1`, mesma rodada 3 com `reused=0` dos dois lados). **MEDIDO.**
- `a rodada N tem caractere de substituição` (U+FFFD) — **não disparou** em nenhuma rodada. **MEDIDO.**
- `o prefill da rodada N não acelerou` — **não disparou na rodada 2** (56 ms vs 8.425 ms). **Disparou na leitura da execução 1 para a rodada 3** (`0.94x`), mas a execução 3 sozinha deu `1.00x`, e o probe não contou a rodada 3 como falha nela porque o recorte foi recusado (`:1766-1774`). **MEDIDO.**

### 7.1 O que a resposta do modelo mostra, e por que não é irrelevante

A rodada 2 de `prefixo:` perguntava a capital da França depois de um histórico que é **repetição 81× do mesmo fixture**. Os dois braços responderam "Paris. 🇫🇷" — a resposta **útil** é a mesma. O que divergiu foi o **rabo**: com o cache vivo o modelo emitiu EOS em 108 tokens; esquecendo tudo, ele ignorou o EOS e continuou a transcrever o falso diário de jardim até o teto de 128 (`parada=MaxTokens`, resposta visivelmente em loop). **MEDIDO.** Ou seja: sob argmax, a presença ou ausência de KV reaproveitado mudou **quando** o modelo parou de gerar. Numa rodada de ferramentas de verdade, isso é a diferença entre um JSON bem formado e um corte no meio de uma chamada de ferramenta.

### 7.2 Descoberta sobre o instrumento (não corrigida, por contrato)

`esquecer:` era o nome do modo sem o fato — **o código não esquecia naquela corrida**, e o conserto está no §13.2. `dois_turnos` (`src-tauri/src/bin/engine_probe.rs:1623-1743`) não chamava `engine.reset()`, enquanto o braço B de `prefixo_reutilizado` chamava (hoje linhas 1886-1890). Consequência prática para quem seguir o bloco 9.3 do TEC achando que ele mede o custo de re-prefilar: **ele não mede**. O número do defeito com `reused_tokens` ao lado está no braço B do modo `prefixo:`. Não toquei em nada.

---

## 8. Contra o 29.777 / 3.023 (o número pré-cache)

O que o repo publica (**ALEGADO — e auto-declarado pré-cache**):

> "29.777 tokens de prompt recalculados por rodada antes do cache de prefixo" — `src-tauri/src/ai/ggml/ffi.rs:228`
> "o prompt de 29.777 tokens recalculado inteiro a cada rodada de ferramenta" — `src-tauri/src/bancada.rs:8`
> "29.777 tokens de entrada contra 3.023 de saída em ~4 rodadas de um turno com ferramentas" — cabeçalho de `docs/melhorias/TEC.md:9-11`

Comparação explícita, rodada a rodada (**MEDIDO** vs **ALEGADO**):

| Grandeza | Antes (29.777/3.023, ~4 rodadas) | Depois, medido nesta máquina | Status |
|---|---|---|---|
| Formato do laço | entrada ≫ saída (~9,8×) | entrada 15.918 vs saída 108 (rodada 2) | a **proporção** continua igual: o laço é pré-fil por dezenas de tokens de saída |
| Tokens **enviados** por rodada | ~7.444 (média) | 15.887 → 15.918 → 15.924 | **ALEGADO continua de pé**: a sonda não mexe no que é enviado |
| Tokens **recalculados** por rodada de append | "inteiro", ~100 % | **20 tokens (0,13 %)** | **NÃO É MAIS VERDADEIRO** |
| Custo de prefill de uma rodada de append | (não medido) | 56 ms contra 8.425 ms | **MEDIDO: 150,45× / 8.369 ms poupados** |
| Recalculado numa rodada que **diverge** no meio | — | **15.924 (100 %)**, `recorte_recusado=true` | **MEDIDO: o pré-cache continua literal para re-tentativas** |
| Saída | 3.023 no laço real | 11 / 108 / 128 por rodada na sonda | **números diferentes, não comparáveis**: a sonda gera 3 rodadas sintéticas, não o laço de 4 rodadas do app |

**O que passou de "medido" para "não mais verdadeiro":** a palavra **"recalculado"**. Os 29.777 **foram** medidos nesta máquina como **contagem de tokens** e continuam valendo como o que **entra** no laço. O que a medição de 2026-11-27 derruba é a afirmação de que isso é **recalculado inteiro a cada rodada**: no caminho ggml, numa rodada de append, **99,87 % do prompt não passou pela placa**. `src-tauri/src/ai/ggml/ffi.rs:228` e `bancada.rs:8` já se autolimitam ("antes do cache de prefixo") e por isso **não estão errados** — estão **desatualizados como retrato do custo atual**, e é assim que devem ser lidos daqui em diante.

**O que a medição não autoriza dizer (e o TEC §2.3 já avisava):** transformar isto em "o turno caiu de 29.777 para X tokens" **é extrapolação, não medição**. O laço real tem 4 rodadas, ferramentas reais, e um prompt construído pelo app com template de chat — a sonda usou **texto cru, sem template de chat** (`engine.generate` recebe `ids` do prompt puro, `engine_probe.rs:1667`) e um histórico de um mesmo bloco repetido 81×, que é o jeito do instrumento encher a janela, não a forma do laço. **ALEGADO continua sendo o valor absoluto do laço real.** O que virou MEDIDO é o **mecanismo e a sua magnitude por rodada de append**.

**E a medição acrescentou um custo que o número pré-cache não tinha:** a rodada de append poupou 8,4 s de prefill e **gastou ~1,3 s a mais de decodificação** (2.421 ms / 108 tokens em A contra 250 ms / 11 em A rodada 1) — e, pior, **decidiu o EOS diferente do braço sem cache**. O ganho é real nos tokens; a sua tradução em tempo de parede **depende de resolver a divergência**, porque hoje o produto entrega uma resposta que não é a mesma que o caminho lento entregaria.

---

## 9. Acharnos que viram fato nesta máquina (com arquivo:linha, **sem correção**)

### 9.1 `apagar_de` devolve `false` no modelo de conversa principal — confirmado, e o motivo documentado estava certo
`src-tauri/src/ai/ggml/ffi.rs:1005-1011` (`apagar_de`, que fecha em `(self.memoria_seq_rm)(memoria, 0, p0, -1)` com o símbolo ligado em 611) devolve `false` para o `Ornith-1.5-9B-Q4_K_M.gguf` numa divergência 28 células antes do fim. O comentário de 986-1000 atribui isso à metade recorrente de um modelo híbrido (`qwen35.ssm.*`), cujo estado "só desfaz dentro dos instantâneos do último lote". **O log de carga confirma que este peso é exatamente esse caso**: `qwen35.full_attention_interval = 4`, tensores `blk.N.ssm_*` em todas as camadas (§2.2). **MEDIDO: `recorte_recusado=true`, `reused_tokens=0`, `prefixo guardado até 0` de 16.026 células ocupadas.**

Consequência para o produto: **todo re-tentativa, edição de mensagem ou retrabalho de ferramenta no laço re-prefila 100 % do histórico.** Se o laço do app tiver re-tentativas, os 29.777 continuam sendo pagos nelas por inteiro, cache ligado ou não.

**Correção a uma leitura do TEC:** o bloco 9.2 manda ir ao bloco 9.4 (Flash-attention / tipo de KV) "se aparecer `recorte_recusado`, porque o reuso estaria **barrado por falta de KV**". **Isso não é o que os números dizem.** A recusa aconteceu com a placa folgada (`15445 MiB free`, todas as 33 camadas na GPU) e com o cache ocupado em 16.026 das 16.384 células — ou seja, **não foi escassez de VRAM nem de KV**; foi a **semântica do `seq_rm` num memória híbrida**. Antes de gastar VRAM com `type_k`/`type_v`, o caminho é outro (investigar o estado recorrente). Registrado aqui; **não** reescrevi o §9.4.

### 9.2 O cache vivo muda a resposta sob argmax (o FALHOU)
`src-tauri/src/bin/engine_probe.rs:1956-1960` detecta: a rodada do cache divergiu da régua fria cortada no mesmo ponto. O comentário de `src-tauri/src/bin/engine_probe.rs:1940-1943` é o que declara esse par como o vereditão. Reproduzido **2× em 2 execuções** (§4). O mecanismo provável está em `src-tauri/src/ai/ggml/mod.rs:209` (`prefixo_comum`, que corta em `k = prefixo comum … min(prompt.len()-1)`) — reaproveitar 15.898 células significa **não recomputá-las**, e um lote de 20 tokens sobre KV alheio não é bit a bit igual a um lote de 15.918 tokens; em `temperature=0`/argmax isso é suficiente para virar a decisão do token de parada. **Não confirmei a causa: é hipótese.** **MEDIDO: o efeito.**

### 9.3 Limitação do instrumento: ele acusa a divergência mas não mostra onde
A gate compara `a.text != b.text` inteiros, mas imprime só os primeiros 60 caracteres (`curta`, `engine_probe.rs:1919`) e os 80 primeiros (linha 1835). O `FALHOU` literal vem truncado **nos dois lados idênticos até o corte** — é impossível, saindo do log, localizar a posição em que os textos se separam. Uma terceira execução para investigar isso estouraria o teto da tarefa. **Não corrigido.**

### 9.4 `esquecer:` não esquece
Ver §7.2. As três recusas de `esquecer:` estão em `src-tauri/src/bin/engine_probe.rs:1682-1725`. **Não corrigido.**

### 9.5 A janela é preenchida em blocos inteiros, e um fixture grande aborta a sonda
`src-tauri/src/bin/engine_probe.rs:1639-1646` é o laço que repete o fixture até não sobrar espaço, mais a recusa `cabe` (`src-tauri/src/bin/engine_probe.rs:1840-1847`), com a margem real de ~370 tokens por bloco calculada em §2.3. **Não corrigido**; o fixture foi dimensionado para caber.

---

## 10. O que continua por medir

1. **O laço de ferramentas de verdade, no app.** Os 29.777/3.023 como conta do laço real **com o cache ligado** — pela tela *Bancada* (`bancada_rodar`, `src-tauri/src/commands.rs:3637`, que reporta `bancada.medida.reaproveitados` e `bancada.medida.recorte`) ou por log de turno real. A sonda mede o **motor**; o laço do produto tem template de chat, ferramentas reais e ordem de JSON, que é o que zera o prefixo na prática (TEC §2.3, item 2: "qualquer byte que mude antes do ponto de divergência … zera o `reused_tokens`"). **Não medido.**
2. **A forma do laço (cumulativo ou independente).** O TEC §9.3 exige registrar isto e a sonda não responde: ela fabrica append. **Não medido.**
3. **A causa do FALHOU** — se a divergência argmax vem do `prefixo_comum`, do grafo Vulkan em lote curto, ou de ordem de redução em `llama_batch`. Precisa de instrumentação que a sonda não tem hoje (§9.3). **Não medido.**
4. **Terceira execução de `prefixo:`** para cumprir a mediana-de-3 do §9.10. Tenho n=2 idênticos em contadores, n=1 em tempos limpos. **Não feito** (teto de três execuções).
5. **`granite-4.2-3b` como controle denso** — o mesmo `prefixo:` no `granite-4.2-3b-Q4_K_M.gguf` (2.244.011.552 B, atenção cheia, sem estado recorrente) diria se a recusa de recorte (§9.1) é do **modelo híbrido** ou do **caminho `seq_rm` desta build**. É a pergunta mais barata que sobra. **Não feito.**
6. **`placas:`** — não rodado; presumo (e o log sustenta, §2.2) que Vulkan0 = RX 9060 XT é a única placa. **Não provado por listagem.**
7. **Flash-attention on/off e tipo de KV (bloco 9.4), spec-decode (9.5), coop-matrix/int8 (9.6), NUMA (9.7), buscador de memória (9.8).** **Nada disso foi tocado nesta sessão** — e o §9.1 desaconselha ir ao 9.4 **pelo motivo** que a execução 1/3 deu.

---

## 11. Rastreabilidade

| Item | Valor | Status |
|---|---|---|
| Binário | `src-tauri\target\release\engine-probe.exe`, 7.818.752 B, 27/11 08:30, `cargo build --release` 8m02s | MEDIDO |
| Motor / pesos | `Ornith-1.5-9B-Q4_K_M.gguf`, 5.780.090.816 B, `qwen35`, 33 camadas, janela máx. 262.144 | MEDIDO |
| Backend | Vulkan0 = AMD Radeon RX 9060 XT (driver AMD proprietary), coop-matrix `KHR_coopmat`, fp16 sim, 15.445 MiB livres na carga | MEDIDO |
| Janela / teto de saída usados | `context=16384`, `max_tokens=128`, `temperature=0.0` (argmax, `engine_probe.rs:1647`) | MEDIDO |
| Fixture | `C:\Aether AI\scratch\turno.txt`, 589 B, ~196 tokens por bloco, texto inventado, gitignored | MEDIDO |
| Execuções | 3 no total (prefixo, esquecer, prefixo), serial, sem sobreposição | MEDIDO |
| 29.777 / 3.023 | `src-tauri/src/ai/ggml/ffi.rs:228`, `src-tauri/src/bancada.rs:8`, `docs/melhorias/TEC.md:9-11` | ALEGADO (pré-cache, conta de tokens do app) |
| Alvo ≥ 0,8 do histórico | `docs/melhorias/TEC.md:501`, `src-tauri/src/bancada.rs:709-716` | ALEGADO (critério do repo) |

---

## 12. A CAUSA do `FALHOU` do §7 — medida, não deduzida (sessão de 2026-11-27, tarde)

O §9.2 fechou com "não confirmei a causa: é hipótese". Esta seção confirma, com um instrumento novo
(`causa:`, escrito para isto) e cinco execuções seriais na placa dele. **Nenhuma linha da gate do
`prefixo:` foi tocada**: o régua continua a mesma e o `FALHOU` continua saindo (§12.7).

### 12.1 A resposta em uma linha

**Os braços divergem porque eles não diferem só no cache — diferem no *grafo de chamadas de
`llama_decode`* do prefill, e os kernels da placa não são associativos: o logit de um token depende
de quantos tokens atravessam o lote com ele.** Mudar só o fatiamento, **com o cache desligado por
completo**, já muda a resposta do modelo sob argmax. O reaproveitamento em si foi medido fiel.

### 12.2 #5 primeiro (custo: leitura de código, nenhuma GPU) — a amostragem É argmax

`src-tauri/src/bin/engine_probe.rs:1655` e `:1810` constroem
`SamplingParams { max_tokens, temperature: 0.0, ..SamplingParams::default() }`, e
`src-tauri/src/ai/engine.rs:865` corta tudo antes da cadeia de sorteio:

```rust
let sampling = if params.temperature < 1e-7 { Sampling::ArgMax } else { sampling };
```

`LogitsProcessor::sample` com `ArgMax` não tem sorteio nem consome a `seed` (`src-tauri/src/ai/engine.rs:866`, e a amostragem de cada passo em `:944`). O único pedaço do amostrador que depende de histórico é a penalidade de repetição, que
sobreviveu ao `temperature: 0.0` (`default` = 1,1 sobre os últimos 128, `engine.rs:44-45`), e ela é
montada a partir de `all_tokens = prompt_tokens.to_vec()` (linhas 875 e 941-942) — **o mesmo
vetor de ids nos dois braços**, cache ou não. **Veredito: não há defeito de instrumento aqui. O
`FALHOU` significa o que diz.** A hipótese do sorteio está morta antes de gastar placa. **MEDIDO POR CÓDIGO.**

### 12.3 O instrumento: modo `causa:` com três rotas (`engine_probe.rs:108`, função `:1836`)

O `prefixo:` compara dois braços e conclui "o cache mudou a resposta". Mas os dois braços differem em
**duas** coisas: o cache *e* onde se cortam os lotes. O `causa:` separa as duas, medindo logits e não
texto, sobre o **mesmo prompt, os mesmos ids, as mesmas posições**:

| Rota | O que faz | Cache | Fronteiras de lote |
|---|---|---|---|
| `P` | prefill frio inteiro — é o braço B do `prefixo:` | `limpar()` antes, zero reaproveitado | chunks de `n_batch` (2048) |
| `C` | o MESMO prompt frio, **cortado em duas chamadas no ponto exato onde o cache reaproveita** | `limpar()` antes, zero reaproveitado | chunks de `n_batch` + um lote final novo |
| `R` | o produto: rodada 1 viva na placa, rodada 2 como append reaproveitado | `reaproveitados = 15.898` | como `C`, com `[0,k)` já calculado |

`P` × `C` responde a pergunta que o `prefixo:` não responde nunca: **o fatiamento sozinho move o
argmax?** Se sim, o cache não é o autor. Por passo, alinhado entre rotas, o instrumento imprime os
dois argmaxes, a **margem top1−top2**, o logit do EOS e a distância **L∞ / média / cosseno** entre os
vetores de logits inteiros (vocabulário 248.320 no Ornith, 100.352 no Granite). Saída e código:
`engine_probe.rs:1836-2097`.

### 12.4 Corrida 1 — Ornith, `causa:` padrão (a que decide)

```powershell
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "causa:C:\Aether AI\scratch\turno.txt"      # -> scratch\med19b_causa_ornith.txt, EXIT=0
```

```
causa: Ornith-1.5-9B-Q4_K_M.gguf | device=Vulkan0 janela=16384 n_batch(aceito)=2048 vocab=248320 eos=[248046]
causa: 81 blocos de 589 B | rodada 1 = 15887 tokens
rota R rodada 1: 11 tokens gerados (reaproveitados da carga=0) | "\n\nBrasília. 🇧🇷"
causa: rodada 2 = 15918 tokens de prompt | reaproveitável = 15898 | novos = 20
causa: lotes de decode | P: 15918 tokens, último lote começa em 14336 | C: [0,15898) + [15898,15918) | R: mesmo fatiamento de C, com [15898,15918) já na placa
R cache-vivo: prefill de 20 tokens em 53ms (reaproveitados=15898 recusado=false)
R cache-vivo: eos no passo 108
R cache-vivo: 109 passos | decode em 2456ms
P prefill-frio: prefill de 15918 tokens em 8041ms (reaproveitados=0 recusado=false)
P prefill-frio: 128 passos | decode em 2928ms
C prefill-fatiado: prefill de 15918 tokens em 8105ms (reaproveitados=0 recusado=false)
C prefill-fatiado: eos no passo 108
C prefill-fatiado: 109 passos | decode em 2476ms
--- P × C | 109 passos alinhados ---
P×C       52 DIVERGE | argmax 40542/2499 L∞=2.54170 méd=0.36483 cos=0.999179661 | margem 0.1315/2.4443 | eos_logit -0.441/-0.520
    P top5: [(40542, 4.8940816), (2499, 4.7625666), (184849, 4.679708), (208991, 4.4527326), (13, 4.0668626)]
    C top5: [(2499, 7.304268), (40542, 4.8599973), (208991, 4.5945997), (6495, 4.4170885), (401, 4.101674)]
=== resumo ===
P vs C (só o fatiamento, zero cache): primeiro argmax diferente em Some(52) de 109 passos
P vs R (o produto): Some(52)
C vs R: None
```

**MEDIDO, e é o resultado que manda em tudo o resto:**

- **`P` × `C` DIVERGE no passo 52.** Duas rotas **sem cache nenhum** (`limpar()` antes das duas, `reaproveitados=0` nas duas), com os **mesmos 15.918 ids nas mesmas posições**, differing **só** em que a `C` corta o prefill em duas chamadas de `llama_decode` onde a `A` cortaria o cache. O argmax cai em `40542` numa e `2499` na outra. No passo 52 a margem da rota fria era **0,1315** logit e o desvio entre os vetores era **L∞ = 2,54** — o ruído é ~19× maior que a margem. Não é uma dúvida: é um flip aritmético.
- **`C` × `R` = `None` em 109 passos.** A rota do produto (cache vivo, append de verdade) bate argmax com a rota fria equivalente passo a passo até o fim. **O reaproveitamento não introduziu diferença maior que a do próprio refatiamento** — as magnitudes são da mesma ordem nos dois casos (L∞ mediana 0,42 em `C×R` contra 0,30 em `P×C`); o que mudou foi qual passo fino apareceu primeiro.
- **A divergência NÃO começa no EOS.** Começa no passo 52. O "A parou em 108, B foi a 128" do §7.1 é o **segundo** sintoma, 56 passos depois do primeiro token trocado. A gate do `prefixo:` compara texto inteiro e imprime 60 caracteres (`src-tauri/src/bin/engine_probe.rs:1919`), por isso o §9.3 dizia que era impossível localizar: o §9.3 está resolvido por este instrumento.

### 12.5 #1 e #2 — posição e células velhas: REFUTADAS (aritmética + medida)

- **#1 posição.** `reaproveitados=15898` é de fato maior que os 15.887 do prompt anterior, porque a
  rodada 1 gerou **11** tokens e `passo_interno` estende `cached` com cada lote que passa
  (`src-tauri/src/ai/ggml/mod.rs:375`) — os 11 tokens que o modelo acabou de decodificar **são**
  prefixo da rodada 2 (`src-tauri/src/bin/engine_probe.rs:1854-1857` os escreve no `pergunta2`), nas posições
  15.887–15.897, exatamente as que um prefill frio lhes daria. `15887 + 11 = 15898`: bate dígito a
  dígito. **MEDIDO.**
- **#2 células velhas.** `15898 + 20 = 15918` e `15918 + 108 = 16026` — o `16026 células ocupadas` do
  §7 é essa conta, e prova que **não sobrou nada da sequência antiga**. Pior para a hipótese: como
  `k == cached.len()`, o `if k < self.cached.len()` de `src-tauri/src/ai/ggml/mod.rs:420` **não entra no ramo**, então
  `apagar_de` / `llama_memory_seq_rm` **não é chamado na rodada que falha**. Não há ponto de retorno,
  logo não há célula além do ponto de retorno. **REFUTADA por construção, e a rota `C` (recorte zero,
  `reaproveitados=0`) reproduz o flip sozinha.**
- Na rodada 3, que **é** onde o recorte é pedido, a memória recusou (`recusado=true` → `k=0` →
  `limpar()`, `src-tauri/src/ai/ggml/mod.rs:439-441`) e os dois braços fizeram prefill inteiro **idêntico**: a gate nunca
  acusou a rodada 3 (`MEDICAO-19` §7, e reproduzido na corrida de confirmação §12.7). Ou seja: a
  rodada com recorte é a única em que os braços **concordam**. É o inverso do que a hipótese #2 previa.

### 12.6 #3 híbrido e #4 FA/KV: REFUTADAS, cada uma pelo seu número

**Controle denso (a pergunta mais barata que o §10.5 deixou em aberto):**

```powershell
# corrida 2a — controle denso do instrumento
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/granite-4.2-3b" `
  "granite-4.2-3b-Q4_K_M.gguf" 16384 128 `
  "causa:C:\Aether AI\scratch\turno.txt"        # -> scratch\med19b_causa_granite.txt, EXIT=0

# corrida 2b — a MESMA gate do §7 no modelo denso
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/granite-4.2-3b" `
  "granite-4.2-3b-Q4_K_M.gguf" 16384 128 `
  "prefixo:C:\Aether AI\scratch\turno.txt"      # -> scratch\med19b_prefixo_granite.txt, EXIT=1
```

```
causa: granite-4.2-3b-Q4_K_M.gguf | device=Vulkan0 janela=16384 n_batch(aceito)=2048 vocab=100352 eos=[100257] | afinação: lote=None atenção_rapida=None
causa: 72 blocos de 589 B | rodada 1 = 16068 tokens
P×C       78 DIVERGE | argmax 70527/30411 L∞=0.38823 méd=0.05417 cos=0.999917984 | margem 0.1167/0.0160 | eos_logit 2.806/2.676
=== resumo ===
P vs C (só o fatiamento, zero cache): primeiro argmax diferente em Some(78) de 128 passos
C vs R: None
```
```
A rodada 2: prompt=16216 reaproveitados=16193 calculados=23 em 48ms | gerados=128 | parada=MaxTokens
B rodada 2: prompt=16216 reaproveitados=0 calculados=16216 em 6535ms | gerados=128 | parada=MaxTokens
A rodada 3 (diverge): prompt=16221 reaproveitados=16200 calculados=21 em 48ms | parada=MaxTokens
recorte da rodada 3: 16344 células ocupadas, prefixo guardado até 16200
prefixo: FALHOU — A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta.
```

**MEDIDO: o Granite — denso, atenção cheia, `sem nenhum tensor de estado recorrente` — FALHOU a mesma
gate, na mesma rodada 2, e divergiu `P×C` no passo 78 com margem 0,1167.** A hipótese 3 está refutada
como **causa da divergência**: ela não é necessária. O que o híbrido explica é outra coisa, e o §9.1
já tinha visto: a **recusa do `seq_rm`** — no Granite o recorte da rodada 3 **funcionou**
(`prefixo guardado até 16200` de 16.344, `recusado=false`), no Ornith devolveu `false` e zerou o
reuso. Ou seja: o híbrido custa **desempenho** nas rodadas que divergem no meio; não custa **comportamento**.

**#4 flash-attention e tipo de KV:**

```powershell
# corrida 3 — FA desligada, resto idêntico
$env:AETHER_PROBE_FA=0
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "causa:C:\Aether AI\scratch\turno.txt"        # -> scratch\med19b_causa_ornith_fa0.txt, EXIT=0
```
```
causa: ... n_batch(aceito)=2048 vocab=248320 eos=[248046] | afinação: lote=None atenção_rapida=Some(false)
P prefill-frio: prefill de 15918 tokens em 9464ms (reaproveitados=0 recusado=false)
P prefill-frio: eos no passo 108
P vs C (só o fatiamento, zero cache): primeiro argmax diferente em None de 109 passos
```

**MEDIDO: com FA desligada nenhuma rota divergiu — mas o desvio NÃO encolheu: a L∞ mediana subiu de
0,30 para 0,42 e o pico foi a 6,117** (contra 2,750 ligado). Desligar a FA não torna o motor
invariante; só troca **qual** passo fino aparece primeiro nesta trajetória. Logo a FA é um dos botões
que mexem o arredondamento, **não a causa**. E o `tipo_k`/`type_v` está refutado por código: os campos
existem na ABI (`src-tauri/src/ai/ggml/ffi.rs:324-325`), **nunca são atribuídos** em lugar nenhum do crate — o único
`params_contexto` que o app chama escreve `n_ctx` e `flash_attn_type` (`src-tauri/src/ai/ggml/ffi.rs:716-723`). KV em f16
padrão da biblioteca nos dois braços. **ALEGADO→confirmado por leitura: não há KV quantizado aqui.**

### 12.7 A prova sem cache nenhum: rota `P` contra ela mesma

```powershell
# corrida 4 — só o tamanho do lote, cache continua desligado em P e C
$env:AETHER_PROBE_LOTE=4096
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "causa:C:\Aether AI\scratch\turno.txt"        # -> scratch\med19b_causa_ornith_lote4096.txt, EXIT=0
```

| Corrida | `n_batch` aceito | FA | rota `P` (prefill frio, **zero cache**) | resultado da rota `P` |
|---|---|---|---|---|
| 1 | 2048 | ligada | 15.918 tokens num prefill, último lote em 14336 | **128 passos, sem EOS** (= o braço B do `prefixo:`) |
| 3 | 2048 | **desligada** | mesmo prefill frio, mesma rota | **eos no passo 108** (= o braço A) |
| 4 | **4096** | ligada | mesmo prefill frio, mesma rota, último lote em 12288 | **eos no passo 108** (= o braço A) |

Comparando a rota `P` das três corridas, passo a passo (aritmética sobre os logs, `P×C` primeira
coluna): **primeiro argmax diferente no passo 52, `40542` vs `2499` — exatamente o par do flip que o
`prefixo:` atribuiu ao cache.** **MEDIDO: sem cache, sem recorte, sem reaproveitamento, sem tocar em
token nem posição, mudar `n_batch` de 2048 para 4096 inverte a resposta do modelo.** O defeito imputado
ao reaproveitamento é uma propriedade do motor + do argmax guloso.

**Corrida 5 — o gate intacto, com o código desta sessão:**

```powershell
C:\Aether AI\src-tauri\target\release\engine-probe.exe `
  "C:/Users/dougl/AppData/Local/ai.aether.core/models/ornith-1.5-9b" `
  "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 `
  "prefixo:C:\Aether AI\scratch\turno.txt"      # -> scratch\med19b_prefixo_ornith_confirma.txt, EXIT=1
```
```
A rodada 2: prompt=15918 reaproveitados=15898 calculados=20 em 55ms (363.6 t/s) | gerados=108 em 2427ms | parada=Eos
B rodada 2: prompt=15918 reaproveitados=0 calculados=15918 em 8400ms (1895.0 t/s) | gerados=128 em 2981ms | parada=MaxTokens
rodada 3: a memória recusou o recorte (devolveu false) → prefill inteiro nos dois braços
rodada 2: ... A reaproveitou 15898 e calculou 20 em 55ms | B calculou 15918 em 8400ms | 152.73x | 8345ms poupados
recorte da rodada 3: 16026 células ocupadas, prefixo guardado até 0
prefixo: FALHOU — A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta.
```
**4ª reprodução do mesmo vereditão, mesma régua, exit 1.** Nada foi afrouxado: `engine_probe.rs:1736-1741`
está byte a byte como estava. §6.1 da mediana-de-3 fica cumprido para `prefixo:` no Ornith (n=3
execuções com contadores idênticos: 15.898 / 108 / Eos contra 15.918 / 128 / MaxTokens).

### 12.8 O mecanismo, escrito por extenso

1. `passo_interno` fatia o prompt em lotes de `n_batch` (`src-tauri/src/ai/ggml/mod.rs:341`) e o braço A do `prefixo:` **não**
   refaz nada disso: ele chama `llama_decode` uma vez por rodada. O braço B refaz o prompt inteiro,
   então o **último lote do braço A cobre 20 posições e o do braço B cobre 1.582**.
2. Numa placa, um `llama_decode` não é uma função matemática: é um grafo Vulkan com tiling, acumulador
   fp16 e `KHR_coopmat`. O resultado de uma linha depende das outras linhas do lote. Fronteiras
   diferentes ⇒ logits diferentes, tipicamente **0,3 logit** de desvio, com picos de 2,5 a 6,1.
3. Um modelo de estado recorrente-híbrido tem o mesmo problema em forma mais barulhenta: o estado das
   camadas `ssm` é atualizado **por lote**, então a fronteira do lote É a fronteira da aritmética do
   estado. No Granite (denso) o desvio medido foi da mesma ordem (mediana 0,28), o que diz que o
   mecanismo é do backend, não da arquitetura.
4. Amostragem gulosa numa geração longa **não tem margem** para suportar isso: na trajetória medida, a
   margem top1−top2 passou por **0,13** (Ornith, passo 52), **0,0031** (Ornith, `C×R`), **0,0160**
   (Granite, passo 78). Um desvio de 0,3 ganha dessas margens. Um token trocado muda o contexto dos
   76 seguintes, e a decisão de parar muda junto.
5. Nada disso é conserto de cache: nenhuma célula errada, nenhuma posição errada, nenhum sorteio. É o
   preço de comparar **dois planos de execução diferentes** e exigir texto idêntico deles.

### 12.9 Veredito por hipótese

| # | Hipótese | Veredito | Evidência |
|---|---|---|---|
| 5 | não é argmax de verdade (defeito de instrumento) | **REFUTADA** — é argmax, os dois braços | `engine_probe.rs:1647` + `engine.rs:770`; penalidade montada do prompt, `engine.rs:846` |
| 1 | posição dos 20 tokens recalculados | **REFUTADA** — `15887+11=15898`, posições contíguas e corretas | §12.5, corrida 1 |
| 2 | células velhas depois do ponto de retorno | **REFUTADA** — na rodada 2 não há recorte (`k == cached.len()`); e a rodada que recorta é a que **concorda** | `src-tauri/src/ai/ggml/mod.rs:420`; §7; corrida 5 |
| 3 | estado recorrente do híbrido | **REFUTADA como causa** — o Granite denso falha a mesma gate e o mesmo `P×C` | corrida 2a/2b. *Sobrevive como explicação da recusa do `seq_rm` (§9.1), não da divergência* |
| 4 | flash-attention / tipo de KV | **REFUTADA como causa** — com FA off o desvio mediano é maior (0,42); `tipo_k`/`tipo_v` nunca são atribuídos | corrida 3; `src-tauri/src/ai/ggml/ffi.rs:672-690` |
| — | **não-associatividade do lote (`llama_decode`/ubatch) × margem fina do argmax** | **CONFIRMADA** | corrida 1 (`P×C` passo 52), 2a (`P×C` passo 78), 4 (rota `P` contra ela mesma) |

### 12.10 O que isto muda na recomendação nº 1 do TEC §7

**Condicionada, e o condicionante não é o cache.** O mecanismo de reaproveitamento está certo — a rota
do produto (`R`) não se separou da rota fria equivalente (`C`) em 109 passos no Ornith nem em 128 no
Granite, e a economia medida é real (152,73×, 8.345 ms por rodada de append). O que **não** se sustenta
é a exigência de que o texto do braço com cache seja **idêntico** ao do braço que refaz o prefill
inteiro: essa igualdade não existe para ser ganha, porque os dois braços correm planos de execução
diferentes e o argmax guloso deste motor tem margens de 1e-2. Provar o reuso por texto exige comparar
`R` contra `C` (fatiamento igual), não `A` contra `B` (fatiamento diferente) — e isso é mexer na régua,
coisa que esta sessão não fez.

### 12.11 Limites desta seção (o que continua NÃO medido)

1. **Uma trajetória por configuração.** O flip é reprodutível (4× no Ornith, 2× no Granite), mas a
   **taxa** de flip por geração de 128 tokens depende de quantas margens finas a trajetória atravessa:
   n=1 corrida por ablação. Não existe distribuição, só um exemplo por caso.
2. **A origem exata do ruído** (acumulador fp16 do matmul, `coopmat`, o kernel de atenção, o kernel de
   estado das camadas `ssm`) não foi isolada — isolá-la é ler o grafo Vulkan por ubatch, fora desta
   frente. O que está medido é que **o fatiamento move o logit ~0,3**, em dois modelos de arquiteturas
   diferentes, com FA ligada e desligada.
3. **O laço real do app**, com template de chat, ferramentas de verdade e JSON: não tocado (é o §10.1,
   e `commands.rs` está fora do escopo).
4. **CPU de propósito** para saber se a sensibilidade ao lote é só do Vulkan: **deliberadamente não
   rodado** — a frente é GPU-first por contrato desta medição.

### 12.12 Rastreabilidade desta seção

| Item | Valor | Status |
|---|---|---|
| Binário | `src-tauri\target\release\engine-probe.exe`, 7.846.912 B, 27/11 09:07 (`cargo build --release --bin engine-probe`) | MEDIDO |
| Execuções | 5, serial, sem sobreposição; `tasklist` sem `engine-probe` e contadores `\GPU Engine(*engtype_3D)` acima de 1 % = **0** antes de cada uma | MEDIDO |
| Logs | `scratch\med19b_causa_ornith.txt`, `med19b_causa_granite.txt`, `med19b_prefixo_granite.txt`, `med19b_causa_ornith_fa0.txt`, `med19b_causa_ornith_lote4096.txt`, `med19b_prefixo_ornith_confirma.txt` | MEDIDO (gitignored) |
| Código acrescentado | o modo `causa:` despachado em `src-tauri/src/bin/engine_probe.rs:110` e escrito nas linhas 2066-2328; `Afinacao` declarado em `src-tauri/src/ai/ggml/ffi.rs:345` (comentário em 342) e `params_contexto_afinado` em `src-tauri/src/ai/ggml/ffi.rs:716`; `Motor::novo` delegando no `novo_afinado` de `src-tauri/src/ai/ggml/mod.rs:223-248` | MEDIDO — aditivo; o caminho do produto chama `params_contexto`/`Motor::novo` com `Afinacao::nenhuma()`, campo por campo igual ao de antes |
| Gate da casa | `cargo test --lib` → **843 passed; 0 failed; 12 ignored** (8,08 s) | MEDIDO |
| Gate da sonda | `prefixo:` Ornith com o código desta sessão → **exit 1, mesmo `FALHOU`** | MEDIDO |
| Régua | `engine_probe.rs:1736-1741` intacta; nenhuma tolerância, nenhum BLEU, nenhum `#[ignore]` | MEDIDO |

---

## 13. O conserto dos dois gates que mentiam (sessão de 2026-11-27, ~09:30)

O §12 fechou dizendo que a régua do `prefixo:` exigia "texto idêntico de dois planos de execução
diferentes" e que reescrevê-la "é trabalho de instrumento, e não foi feito aqui" (§12.10). Este
registro é esse trabalho, **só no `src/bin/engine_probe.rs`** — nenhum código de produção foi tocado —
mais as quatro execuções seriais que o validam. O §7, §9.4 e o §12.12 acima ficam como foram: o
`FALHOU` deles foi real como medição do instrumento velho, e o instrumento velho é que estava errado.

### 13.1 Gate 1 — `prefixo:`: o vereditão passou a ser A × C

`prefixo_reutilizado` (`src-tauri/src/bin/engine_probe.rs:1776`) ganhou um **terceiro braço, C**: o mesmo prompt frio,
`engine.reset()` e depois `decode([0..k))` + `decode([k..n))`, com `k` = exatamente o ponto que o
braço A reaproveitou — a rota `C` que o `causa:` implementa em `rodar(fatia = Some(k))`
(linhas 1992-2041 na sessão do §12; hoje 2223-2272), refeita **por cima do mesmo `Engine::generate`** do
braço A (linhas 1822-1839), e não de um terceiro laço de amostragem: `generate` com `max_tokens = 0`
só prefila, e o `generate` seguinte acha as k células por conteúdo (`prefixo_comum`,
`src/ai/ggml/mod.rs:209`) e decodifica só a cauda. (As linhas do `causa:` citadas no §12 mudaram de
número com este acréscimo: `causa_divergencia` está na linha 2066 e o `rodar(fatia = Some(k))` nas
linhas 2223-2272.) Se `A × C` divergir em texto, o veredito é
`FALHOU` e exit 1 — igualdade exata, sem tolerância, sem limiar, sem `#[ignore]`. O `A × B` de
antes **não desapareceu**: continua impresso sob `=== A × B: INFORMAÇÃO, não veredito ===`
(linha 1999) com o motivo grafado na saída (grafos de `llama_decode` diferentes; §12.8). A rodada 1,
que nos dois braços é o mesmo grafo frio, continua gate de determinismo (linha 1926). Guardas do
instrumento: `c.reused_tokens != k` → FALHOU "não fatiou" (linhas 1950-1955), `c.recorte_recusado` em
cache recém-escrito → FALHOU, `c.text` com U+FFFD → FALHOU. Os portões de contadores e de tempo
(`a2.reused ≥ histórico/2`, `a3.reused < cache_apos_2`, `A.prompt_ms < B.prompt_ms`) ficaram como
estavam.

### 13.2 Gate 2 — `esquecer:`: o modo passou a esquecer

`dois_turnos` (`engine_probe.rs:1623`) chama o `reset` do motor entre os turnos (linha 1696), imprime o
KV antes/depois (`reset: KV 16384 -> 0 células`, linha 1699) e o `reused_tokens` de cada turno
(`reaproveitados=…` na linha de cada turno, 1669). FALHA com exit 1 se o reset não esvaziar
o KV, se o turno 1 reaproveitar algo, ou se o turno 2 reaproveitar (linhas 1683-1728) — "reused≠0 depois
do reset" é exatamente a mentira que o nome prometia e o código não media (§9.4). O append sem reset
continua medido pelo braço A do `prefixo:`; a frase do veredito agora diz o que foi medido.

### 13.3 As corridas (4 execuções seriais, teto da tarefa = 4, `tasklist` sem `engine-probe` antes de cada uma)

```powershell
# 1 e 3 — a gate nova no modelo da discórdia
& $EXE $PASTA_ORNITH "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 "prefixo:…turno.txt"   # med20_prefixo_ornith.txt, EXIT=0
& $EXE $PASTA_ORNITH "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 "prefixo:…turno.txt"   # med20_prefixo_ornith_rep.txt, EXIT=0
# 2 — o esquecer de verdade
& $EXE $PASTA_ORNITH "Ornith-1.5-9B-Q4_K_M.gguf" 16384 128 "esquecer:…turno.txt"  # med20_esquecer_ornith.txt, EXIT=0
# 4 — controle denso: aqui o recorte da rodada 3 FUNCIONA (o Ornith recusa, §9.1)
& $EXE $PASTA_GRANITE "granite-4.2-3b-Q4_K_M.gguf" 16384 128 "prefixo:…turno.txt" # med20_prefixo_granite.txt, EXIT=0
```

Linhas literais (1, Ornith):

```
A rodada 2: prompt=15918 reaproveitados=15898 calculados=20 em 55ms (363.6 t/s) | gerados=108 em 2471ms (43.71 t/s) | parada=Eos
C rodada 2 cauda [15898..15918): prompt=15918 reaproveitados=15898 calculados=20 em 53ms (377.4 t/s) | gerados=108 em 2437ms (44.32 t/s) | parada=Eos
rodada 2: A×C texto IGUAL | A reaproveitou 15898 e decodificou a cauda [15898..15918) em 55ms | C fatiou [0..15898)+cauda igual e decodificou 20 em 53ms
rodada 2: A×B texto divergente | A="\nResposta: Paris. 🇫🇷…" B="\nResposta: Paris. 🇫🇷…"   ← informação
prefixo: OK — o braço do cache bate com o braço frio cortado no mesmo ponto (A×C), o prefill do cache é menor, e o braço do defeito fica impresso ao lado como informação
```

A execução 3 reproduziu a 1 dígito a dígito nos contadores (15.898 / 108 / Eos; recusa na rodada 3;
`A×C IGUAL` nas duas rodadas; `A×B divergente` só na 2, como informação). O `FALHOU` histórico do §7
era o braço B indo a 128/MaxTokens contra 108/Eos do A — reproduzido 2× também aqui, e agora sem
poder de veredito.

Esquecer (2), literal:

```
turno 1: 16268 tokens de prompt + 116 gerados em 11.32s (44.4 t/s) | reaproveitados=0 | parada=ContextFull
reset: KV 16384 -> 0 células
turno 2: 210 tokens de prompt + 42 gerados em 1.19s (47.6 t/s) | reaproveitados=0 | parada=Eos
esquecer: OK — reset entre os turnos: KV 16384 -> 0 células e o turno 2 gerado do zero (reused_tokens=0, 42 tokens) na mesma janela carregada
```

Controle Granite (4) — o caso que o Ornith não pôde provar porque a memória híbrida recusa o
recorte (§9.1): aqui a rodada 3 **recortou de verdade** (`prefixo guardado até 16200` de 16.344
células) e o vereditão valeu nos dois caminhos — `rodada 2: A×C texto IGUAL` (k=16.193) e
`rodada 3: A×C texto IGUAL` (k=16.200), exit 0, enquanto `rodada 2: A×B texto divergente`
persistiu como informação. Ou seja: a régua nova foi validada no append puro (Ornith) **e** na
rota do `seq_rm` que funcionou (Granite).

### 13.4 O que isto fecha e o que continua aberto

- **§9.4 (`esquecer:` não esquece): FECHADO** — o modo esquece, imprime `reused_tokens` e o KV, e
  falha se o esquecimento não acontecer.
- **§12.10 ("reescrever a régua é trabalho de instrumento, não feito aqui"): FEITO aqui** — o
  vereditão do `prefixo:` é `R×C` por construção, e passou.
- **§9.2 (o FALHOU): encerrado como defeito do instrumento**, não do cache: o flip continuou
  acontecendo no `A×B` (era ele o medidor do ruído de fatiamento), e sumiu onde não devia existir
  (`A×C`). O número do §9.2 — 152×, 8.330 ms poupados na rodada 2 — continua válido.
- **Continua aberto:** a taxa de flip por trajetória (n=1 por configuração, §12.11.1), o laço real
  do app com template de chat (§10.1), e o alvo do bloco 9.3 do TEC (29.777 → < 12.000), que só a
  tela *Bancada* fecha.

### 13.5 Rastreabilidade desta seção

| Item | Valor | Status |
|---|---|---|
| Binário | `src-tauri\target\release\engine-probe.exe`, 7.856.640 B, 27/11 09:32 (`cargo build --release --bin engine-probe`, 1m24s) | MEDIDO |
| Código mudado | **só** `src/bin/engine_probe.rs`: `dois_turnos` `:1537-1656` (reset `:1610`, contagem `:1613-1625`, veredito `:1646`) e `prefixo_reutilizado` `:1690-1955` (braço C `:1807-1830`, gate A×C `:1854-1884`, A×B informação `:1913-1924`, veredito `:1926-1932`, OK `:1953`); `causa:` intocado | MEDIDO |
| Execuções | 4 no total (teto): prefixo Ornith ×2, esquecer Ornith ×1, prefixo Granite ×1; serial, `tasklist` = 0 `engine-probe` antes de cada | MEDIDO |
| Logs | `scratch\med20_prefixo_ornith.txt`, `med20_prefixo_ornith_rep.txt`, `med20_esquecer_ornith.txt`, `med20_prefixo_granite.txt` | MEDIDO (gitignored) |
| Gate da casa | `cargo test --lib` → **843 passed; 0 failed; 12 ignored; 0 measured** (7,08 s) — régua intacta, nenhum teste acrescentado (a mudança é do binário de sonda; o `--lib` não o alcança sem abrir a produção) | MEDIDO |
| Gates da sonda | `prefixo:` Ornith **exit 0** (2×), `esquecer:` Ornith **exit 0**, `prefixo:` Granite **exit 0** | MEDIDO |
| Honestidade da régua | `A×C` é igualdade de texto **exata**, sem tolerância; `A×C` FALHOU ≠ ignorado; o `FALHOU` do `A×B` foi rebaixado a informação **porque media duas coisas** (cache + fatiamento), não porque doía | MEDIDO |
