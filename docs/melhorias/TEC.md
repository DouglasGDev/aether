# Aether — Opções técnicas de melhoria (TEC)

**Data:** 2026-11-27
**Máquina-alvo:** Windows 11, AMD Ryzen, 32 GB RAM, **uma GPU: AMD Radeon RX 9060 XT** (RDNA4 / gfx1201, 16 GB VRAM).
**Contrato do produto:** LLM inteiro na máquina do dono — Tauri 2 + React 19 + Rust, engine embarcada no bundle (llama.cpp Vulkan/CUDA em `src-tauri/vendor`, candle em Rust), GGUF local, sem LM Studio, sem Ollama, sem nuvem, sem chave de API.

> **Regra de honestidade deste documento:** todo número aqui é **ALEGADO**, salvo o obtido por um comando da seção **"Como medir aqui"** rodado nesta máquina. Números de outras placas (RX 7900 XTX, iGPU 890M, RX 7900 GRE) estão marcados como ALEGADO-OUTRA-PLACA e **não** devem ser tratados como ganho esperado na RX 9060 XT.

**Gargalo real do app:** 29.777 tokens de entrada contra 3.023 de saída em ~4 rodadas de um turno com
ferramentas. **Esta é a conta do laço antes do cache de prefixo**, e é assim que o próprio repo a cita, no
comentário de `LOTE_CPU` em `src-tauri/src/ai/ggml/ffi.rs:228-235`. O reaproveitamento já existe
no caminho ggml (`prefixo_comum`, `src-tauri/src/ai/ggml/mod.rs:209`), e o recorte que guarda
o prefixo é `apagar_de`, `src-tauri/src/ai/ggml/ffi.rs:1005-1011`; é reportado por geração
(`reused_tokens`, `src-tauri/src/ai/engine.rs:68-107`). **O número depois do cache foi medido nesta
máquina em 2026-11-27** (`docs/melhorias/MEDICAO-19.md`, bloco 9.2 abaixo): numa rodada de ferramentas
que só **acrescenta** ao histórico, a sonda reaproveitou **15.898 de 15.918 tokens de prompt
(99,87 %)** e recalculou **20** — prefill de 8.425 ms para 56 ms (**150,45×**). Portanto os 29.777 acima
**não são mais "recalculados a cada rodada"**: continuam valendo como tokens **enviados**, e o que
sobra recalculado é a cauda nova. Duas ressalvas medidas na mesma corrida: a rodada que **diverge no meio** do
histórico (re-tentativa, edição) reaproveitou **0 %** — `recorte_recusado=true` no `Ornith-1.5-9B` por
causa do estado recorrente `qwen35`, **não** por falta de KV — e a sonda fechou com
**`prefixo: FALHOU`**, porque os dois braços deram **textos diferentes** sob argmax, o que contamina a
poupança pelo critério do próprio instrumento. Secundários: busca web (que ganhou
concorrência, ranqueamento e cache em 2026-11-27, `docs/melhorias/REDE.md` §13) e carregamento só em
CPU.

---

## 1. llama.cpp no Vulkan / AMD RDNA3-4

Base factual local (não é web): `src-tauri/vendor/README.md` prende o motor à revisão **llama.cpp `b12387`**, asset oficial `llama-b12387-bin-win-vulkan-x64.zip`, carregada por `dlopen` (`src/ai/ggml/ffi.rs`), com `ggml-vulkan.dll` + 16 variantes de CPU (`ggml-cpu-zen4.dll`, `ggml-cpu-cannonlake.dll`, …). Os cabeçalhos em `vendor/llama-cpp/include/` são a fonte do que **existe na ABI deste build** — sinal de que qualquer item abaixo só vale se estiver em `llama.h`/`ggml.h`, não no CLI de outra versão.

### 1.1 Coop-matrix / matmul (Vulkan)

**Promessa.** O caminho de *cooperative matrix* (`VK_KHR_cooperative_matrix`) faz os GEMMs de FFN/atenção do ggml Vulkan trabalharem com instruções de matriz por *workgroup* em vez de FMA escalar. É o principal motor de `pp` (pré-filo) no backend Vulkan em RDNA. Como o gargalo do Aether são 29.777 tokens de entrada, isso ataca o custo unitário do token de entrada — não a *quantidade* deles.

**O que o upstream entrega hoje.**
- [llama.cpp speeds AMD RDNA3/4 inference with Vulkan int8 coopmat](https://freenode.net/article/llama-cpp-speeds-amd-rdna3-4-inference-with-vulkan-int8-coopmat) (2026-09-09) — **eu abri essa página**: ela afirma qualitativamente que "a new cooperative-matrix matmul path in the Vulkan backend lifts prompt and token throughput on Radeon RX 7900-class GPUs", usando **matrizes cooperativas int8**. Ela **não traz número de pp/tg, nem número de PR, nem detalhe de RDNA4/gfx1201**. É o único ponto da seção 1 em que RDNA4 aparece no título, e mesmo assim sem medida.
- [llama.cpp PR #26856 — "Faster Prefill, Better Quality"](https://www.reddit.com/r/StrixHalo/comments/1vl02db/llamacpp_pr26856_faster_prefill_better_quality/) — relato de que a conversão **BF16→F16** estava "killing the generation performance on RDNA GPUs and the Strix Halo", corrigida com caminho nativo. Afeta prefill em RDNA, direção favorável.
- Indício não verificado: um histórico de releases de terceiros lista `llama.cpp b12427` como "Vulkan backend optimizations target RDNA3/RDNA4 flash attention performance" (14/nov). **Não abri a página nem o changelog oficial** — trate como pista para procurar, não como fato. Nota: o Aether está em `b12387`, ou seja, *anterior* a essa revisão.

**Pré-condição e risco na RX 9060 XT.** Coopmat depende do driver expor as extensões e os shapes para `gfx1201` no Windows. O risco documentado mais próximo que encontrei é contra: [FlashML-org/FreeToken#122](https://github.com/FlashML-org/FreeToken/issues/122) (2026-08-23) reporta, **na RX 9060 XT (gfx1200/gfx1201) em Windows**, "RDNA4 --moe-backend offload decode unspecified launch failure / driver TDR". É ROCm, não Vulkan, mas é a mesma placa e a mesma classe de falha (TDR de driver) que um caminho de matriz novo pode tocar. Não há garantia de que `b12387` tenha o coopmat int8 maduro para RDNA4.

**Ganho esperado no gargalo real.** Desconhecido nesta máquina. Todo número disponível é de RX 7900-class ou Strix Halo → **ALEGADO-OUTRA-PLACA**, sem valor numérico sequer. Multiplicador honesto: se acelerar `pp` em X%, o pré-filo de cada uma das ~4 rodadas cai X% — mas as 4 rodadas continuam existindo.

**Custo de adoção.** Baixo *se* for só runtime: é escolha de build/env do backend Vulkan, sem tocar no FFI. Médio se exigir subir de revisão (o README do vendor avisa que o FFI repete campo por campo os cabeçalhos; subir revisão = reconferir `SHA256SUMS.txt` e o layout de struct).

**Veredito: MEDIR PRIMEIRO.** Custo de medição quase nulo (bloco 9.6), e sem medir não há como prometer nada aqui.

### 1.2 nag / MMNG

**Não achei fonte.** Busquei "MMNG", "nag", "fused matmul", "grouped gemm" no contexto Vulkan/llama.cpp 2026 e nada que nomeie essas siglas voltou de forma verificável. **Não vou descrever o que faz uma sigla que não confirmei**, nem inventar flag.

**Ação honesta em vez de aposta:** (a) procurar o token no vendor local (`Select-String -Path vendor\llama-cpp\include\*.h -Pattern "mmng|nag" -CaseSensitive:$false`); (b) se não existir na ABI `b12387`, a discussão é moot para o Aether até subir revisão.

**Veredito: DESCARTAR por enquanto** — não porque a ideia seja ruim, porque hoje eu não sei o que é. Custo dessa decisão: zero (nada foi construído em cima dela).

### 1.3 Flash-attention no path Vulkan

**Promessa.** Menos VRAM de cache KV e menos custo de atenção em pré-filo longo. Com 16 GB na 9060 XT e janelas de dezenas de milhares de tokens, o gargalo estrutural é VRAM.

**Estado no app (verificado no repo, não é alegação).** O Aether **já expõe e já decide** Flash-Attention: `flash_attn_type` está no FFI (`src/ai/ggml/ffi.rs:314`) e é atribuído em três pontos (`:719`, `:749` e `:776` — os dois primeiros conforme `escala.atencao_rapida`). No cabeçalho vendorizado o enum `llama_flash_attn_type` (`src-tauri/vendor/llama-cpp/include/llama.h:193-197`) traz `LLAMA_FLASH_ATTN_TYPE_AUTO`, `LLAMA_FLASH_ATTN_TYPE_DISABLED` e `LLAMA_FLASH_ATTN_TYPE_ENABLED`. **Este item não é "adotar"; é "confirmar que está ativo e medir o delta nesta placa."**

**O que o upstream entrega hoje.**
- [llama.cpp#24483 "Vulkan TG Performance Degradation at Large Context"](https://github.com/ggml-org/llama.cpp/issues/24483) (2026-06-11): throughput de TG cai **~36%** ao subir de prompt curto para 50k tokens em **RX 9070 XT (RDNA4) com Vulkan**. ALEGADO, outra placa, mas é a mesma família de chip e é *degradação* — informação diretamente relevante a um laço que carrega dezenas de milhares de tokens.
- [Flash attention for llama.cpp on RDNA3: 47% less KV VRAM, KLD almost unchanged](https://www.reddit.com/r/LocalLLaMA/comments/1tss1ca/flash_attention_for_llamacpp_on_rdna3_47_less_kv/) — FA + KV quantizado em RDNA3: **−47% de VRAM de KV** com perda de qualidade quase nula. ALEGADO-OUTRA-PLACA (7900 XTX), direção favorável.
- [CUDA/HIP: Flash Attention tuning (gfx1201) by pwilkin](https://www.reddit.com/r/LocalLLaMA/comments/1wdbal8/cudahip_flash_attention_tuning_gfx1201_by_pwilkin/) — "Nice pp improvements for RDNA4 (R9700) & 3.5 (**RX 9060 XT**, 8060S)". É o único item da seção que cita **esta placa**; é caminho **HIP/CUDA**, não Vulkan, e é comentário de Reddit → ALEGADO.
- [Vulkan + AMD GPU + FlashAttention: Extreme performance](https://github.com/ggml-org/llama.cpp/discussions/12629) (2025-03-28) — llama-bench com e sem FA em 7900 XTX. ALEGADO-OUTRA-PLACA e de 2025.
- **Contracanto (fontes discordantes existem):** issue "Unexpected massive performance drop with Vulkan Flash Attention" (2026-07-01) e "Prompt processing cliff with qwen3.6-27b" (#24711, 2026-07-01) — relatos de FA **piorando** muito no Vulkan e de atenção DeltaNet interagindo mal com quantização de V. Só tenho os títulos/snippets (páginas vieram por redirect e não abri); ainda assim bastam para proibir a frase "FA é sempre mais rápida".
- Indício não aberto: artigo de 2026-05-11 ("The wave32 commit that closes RDNA4's long-context …") afirma que o path de flash attention **escalar** do Vulkan default era **wave64** na AMD e que wave32 fecharia o buraco de contexto longo em RDNA4. **Não consegui abrir a URL canônica** — registro como pista, não como fato.

**Pré-condição e risco na RX 9060 XT.** FA é `bool`/enum de runtime, risco de código zero. Risco real é de resultado: em alguns modelos/quant o Vulkan perde com FA ligada, e KV quantizado muda qualidade da saída que alimenta o laço de ferramentas.

**Ganho esperado no gargalo real.** Dois efeitos distintos: (1) VRAM de KV menor → janela maior sem estouro, o que protege o pré-filo repetido de ser cortado; (2) `pp` um pouco mais rápido. Nenhum reduz o número de tokens re-processados.

**Custo de adoção.** Quase zero — a chave já existe (`escala.atencao_rapida`) e `type_k`/`type_v` já estão na ABI (`llama.h:405-406`, marcados `[EXPERIMENTAL]`; hoje o padrão é f16 de 2 bytes, como documentado em `src/ai/alojamento.rs:13,462`).

**Veredito: ADOTAR AGORA (confirmar ligado) + MEDIR.** Blocos 9.4 e 9.6.

### 1.4 int8 / w8a8 no matmul

**Promessa.** Pesos/int8 em matriz cooperativa (o núcleo do artigo de 2026-09-09 da seção 1.1) → menos largura de banda por GEMM, mais `pp` e `tg` em RDNA3/4.

**O que o upstream entrega hoje.** Apenas a afirmação qualitativa do mesmo artigo ("int8 cooperative matrices", RX 7900-class). **Não achei** documentação canônica do llama.cpp sobre suporte w8a8 para GGUF (`Q4_K_M`, `Q4_K_XL`, extra-tensor/imatrix) no backend Vulkan para RDNA4 em 2026. Na ABI `b12387` não encontrei campo correspondente em `llama.h` (o que existe de relacionado a tipo é `type_k`/`type_v` do cache KV, que é outra coisa).

**Pré-condição e risco na RX 9060 XT.** Depende de (a) existir na revisão vendorizada — hoje não vejo isso — e (b) imatrix/peso adequado. O risco que importa ao produto: **w8a8 mexe na qualidade da saída**, e a saída do Aether alimenta o laço de ferramentas e a decisão de busca. Erro de qualidade aqui vira erro de comportamento, não de texto feio.

**Ganho esperado no gargalo real.** Mesma lógica de 1.1: custo unitário do token, não contagem de token.

**Custo de adoção.** Alto: exige subir revisão do vendor + trocar/converter pesos + re-validar qualidade. Contra um gargalo que é de *reuso de prefixo*, é esforço mal direcionado.

**Veredito: DESCARTAR agora** (não existe na ABI vendorizada e o risco de qualidade é do tipo que contamina o laço). Reavaliar só depois de medir pp/tg (9.1) e confirmar que o teto é *compute*, não *re-trabalho*.

### 1.5 `--n-cpu-moe` (experts MoE em CPU)

**Promessa.** Manter os experts de um modelo MoE na RAM do host e mandar para a GPU só os ativados, liberando VRAM para KV/contexto.

**O que o upstream entrega hoje.** **Não confirmei a flag `--n-cpu-moe` em fonte de 2026.** O que existe, e isso é verificável no repo, é o equivalente de API C no build vendorizado: `llama.h:408-409`, `moe_cache_size` ("device cache in bytes for the experts kept in host memory … 0 = disabled") e `moe_cache_cpu_share` ("share of the MoE cache misses computed on the CPU instead of uploaded"), ambos **`[EXPERIMENTAL]`** em `llama_context_params`. CLI e FFI não são a mesma superfície: citar `--n-cpu-moe` como se estivesse disponível ao Aether seria inventar.

**Pré-condição e risco na RX 9060 XT.** Só faz sentido com peso MoE. `gemma-4-12b-it-Q4_K_M.gguf` é denso → campo inerte. Risco quando aplicar: [FreeToken#122](https://github.com/FlashML-org/FreeToken/issues/122), na **RX 9060 XT**, é justamente um *offload de MoE* morrendo em "unspecified launch failure / driver TDR". Em RDNA4 + Windows, esse caminho tem histórico ruim.

**Ganho esperado no gargalo real.** Zero para o peso atual. Positivo em VRAM se um dia o roteador escolher um MoE grande.

**Custo de adoção.** Baixo em código (dois campos), alto em validação (experimental + TDR).

**Veredito: DESCARTAR hoje; reativar como aposta futura condicionada a peso MoE** (bloco 9.7 mede o cenário).

### 1.6 `--numa`

**Promessa.** Prender threads ao nó de memória certo, cortando tráfego entre nós em máquinas multi-socket.

**O que o upstream entrega hoje.** **Não achei fonte de 2026** específica a `--numa` + Ryzen desktop + Windows. Duas coisas são verificáveis localmente: (a) o `--numa` é parâmetro do *CLI/`llama-server`* do upstream, não existe em `llama.h` (chequei `llama_context_params`/`llama_model_params`, linhas 330-415) — o Aether **não tem CLI no caminho**, tem FFI; (b) o campo `abort_callback` do cabeçalho já avisa que certos recursos "currently works only with CPU execution", lembrando que nem tudo do CLI chega ao binding.

**Pré-condição e risco na RX 9060 XT.** **Risco zero, ganho estruturalmente nulo:** Ryzen de desktop (Zen 4/5) expõe um único nó NUMA por SoC; `--numa` só paga em dual-socket/EPYC/Threadripper Pro. *Isto é inferência de arquitetura, não medição — mas é inferência barata de conferir.*

**Ganho esperado no gargalo real.** Nenhum. A CPU só importa aqui no carregamento e na parte CPU do grafo (seção 5.6).

**Custo de adoção.** Nulo se ignorado.

**Veredito: DESCARTAR na máquina-alvo.** Um `Get-CimInstance Win32_Processor` basta para confirmar que o nó é único (bloco 9.7).

### 1.7 Tabela de vereditos da seção 1

| Opção | Existe na ABI `b12387`? | Número confiável? | Veredito |
|---|---|---|---|
| 1.1 Coop-matrix Vulkan | build do vendor já é Vulkan; controle fino não visível no header | não (só RX 7900-class, qualitativo) | medir primeiro |
| 1.2 nag / MMNG | não encontrei | **não achei fonte** | descartar |
| 1.3 Flash-attention Vulkan | **sim** — `llama.h:193`, já usado em `src-tauri/src/ai/ggml/ffi.rs:656/678/705` | alegado, discordante | adotar/confirmar + medir |
| 1.4 int8 / w8a8 | não visto em `llama.h` | não | descartar |
| 1.5 `--n-cpu-moe` | só o equivalente `moe_cache_size`/`moe_cache_cpu_share` `[EXPERIMENTAL]` (`llama.h:408-409`) | não, e há TDR na 9060 XT | descartar hoje (peso denso) |
| 1.6 `--numa` | não é superfície FFI | n/a | descartar (NUMA único) |

**Conclusão da seção 1, dita sem rodeios:** a seção 1 inteira mexe no **custo por token de entrada**. O problema do Aether é o **número de tokens de entrada re-processados**. Nada aqui recupera os ~20.000 tokens que a seção 2 pode apagar.

---

## 2. Prompt / prefix caching

### 2.1 O que o llama.cpp entrega hoje (`--cache-reuse`, `prompt_cache`, KV-slot sharing)

**Promessa.** Não pré-filar de novo o que já está na KV. Num laço de ferramentas de 4+ rodadas com histórico estável, é a única classe de otimização que reduz a **contagem** de tokens de entrada, e portanto a única que ataca o gargalo medido.

**Superfície real na ABI vendorizada (verificado no repo, não é alegação de web).** `vendor/llama-cpp/include/llama.h` expõe o conjunto de manipulação de memória/sequência que implementa reuso de prefixo:

| API | Linha | Para que serve |
|---|---|---|
| `llama_memory_seq_rm(ctx, seq_id, p0, p1)` | 770 | derrubar KV de um intervalo sem derrubar o resto |
| `llama_memory_seq_cp(src, dst, ...)` | 779 | copiar o estado de uma sequência para outra (*KV-slot sharing*) |
| `llama_memory_seq_keep` / `seq_add` / `seq_div` | 787 / 794 / 804 | manter / deslocar posições |
| `llama_memory_seq_pos_min` / `pos_max` | 815 / 822 | descobrir até onde a KV está ocupada de verdade |

E o app **já usa isso**: o `memoria_seq_rm` tem a assinatura documentada em `src-tauri/src/ai/ggml/ffi.rs:399-403` e o símbolo sai do `simbolo` de `src-tauri/src/ai/ggml/ffi.rs:611`; no instrumento, o `llama_memory_seq_rm` recusado pela biblioteca está tratado em `src-tauri/src/bin/engine_probe.rs:1619`, e o `reused_tokens` de `src-tauri/src/ai/engine.rs:68-107` fecha a conta junto do `recorte_recusado` (com `calculados = prompt_tokens − reused_tokens`). Ou seja: **a reutilização de prefixo não é uma feature a adotar, é um mecanismo a ligar no laço de ferramentas.**

**Upstream do lado servidor (o que existe hoje, com as fontes que abri ou só vi em snippet).**
- [Tutorial: KV cache reuse with llama-server #13606](https://github.com/ggml-org/llama.cpp/discussions/13606) — "por padrão o llama-server tenta atribuir slot a uma nova requisição com base na similaridade do prompt; o parâmetro `-sps` controla esse comportamento". **Página não aberta por mim** (veio por redirect); o trecho citado é do resultado de busca.
- Artigo "Full Prompt Re-Processing: llama.cpp Cache Fixes That Work" (2026-07-29) — descreve "prompt cache / prefix reuse in a slot, via `--cache-prompt` (on by default) and `--cache-reuse` (0 by default)" e checkpoints de contexto em RAM via `--cache-ram`. **URL não aberta** (redirect); tratar como descrição a confirmar com `--help` no bloco 9.0.
- Issue "Why llama.cpp Reprocesses The Whole Prompt After A Tool call" (2026-11-10) — "the server also has a separate `--cache-reuse` setting that attempts reuse through KV shifting. The README says it requires prompt caching". **Tentei abrir e a página não veio** (página de verificação do Google); fica registrado como sintoma-idêntico-ao-do-Aether sem prova de conteúdo. Este é o **maço de lacuna** da seção: é exatamente o defeito medido aqui e eu não consegui ler a discussão.
- [PSA: llama.cpp `-cram` should be increased for agentic use](https://www.reddit.com/r/LocalLLaMA/comments/1wp5668/psa_llamacpp_cram_should_be_increased_for_agentic/) — argumento de que `--cache-ram` só é usado quando o llama.cpp decide que o slot "trocou de conversa", e que a heurística de similaridade erra em laços de ferramenta. ALEGADO (fórum), mas a *mecânica* bate com o que o `engine_probe` do Aether mede.
- ADR 007 "Prefix Caching (Same-Slot KV Reuse)" — mesma descrição do comportamento do servidor: cache por slot, compara o prefixo comum entre a requisição antiga e a nova. URL não aberta.

**A distinção que importa para o Aether:** `--cache-prompt`/`-sps` são política de *roteamento de slot* do `llama-server`. O Aether não roda `llama-server`; ele tem um `llama_context` próprio. Então o que o app pode herdar não é a flag, é a **mecânica**: mesma sequência, `seq_cp`/`seq_keep` para preservar a KV do prefixo e `seq_rm` só a partir do ponto de divergência. Fazer "ligar `--cache-reuse`" aqui é impossível; fazer o equivalente é `llama_memory_seq_*` + um prefixo que **não muda entre rodadas**.

### 2.2 O que há de real em runtime local em 2026 fora do llama.cpp

Sem fonte confiável aberta nesta rodada de pesquisa — **não achei** material de 2026 que descreva *prefix caching em runtime local embarcável* (ou seja, não-servidor) melhor do que o `llama_memory_*` já faz. O que existe no mercado de 2026 é prefix caching de **servidor** (multi-request, política de slot, `--cache-ram`) — que é o modelo do `llama-server` acima e não cabe direto num app single-context. Lacuna assumida e declarada, em vez de número inventado.

### 2.3 Ganho esperado num laço de 4+ rodadas com histórico estável

Aritmética sobre o número já medido no app (**29.777 de entrada / 3.023 de saída em ~4 rodadas**). Isto é **cálculo, não medição de velocidade**, e assume ~7.444 tokens por rodada (média) com prefixo reutilizável na fração `r`:

`total = P · (1 + 3·(1 − r))`

| `r` (prefixo comum real) | tokens de entrada no turno | vs 29.777 |
|---|---|---|
| 0 (hoje, no pior caso) | 29.777 | — |
| 0,50 | ~18.610 | −37,5% |
| 0,80 | ~11.910 | −60% |
| 0,90 | ~9.677 | −67,5% |
| 0,95 | ~8.561 | −71,2% |

Duas ressalvas que impedem de chamar isso de promessa:
1. **A forma do laço importa.** Se as rodadas são *cumulativas* (cada rodada carrega os resultados das ferramentas anteriores), a rodada 4 pode valer 12k dos 29.777 sozinha — aí o ganho de reuso é *maior* que a tabela. Se são independentes, é menor. O bloco 9.3 resolve isso em uma execução; sem ele a tabela é cenário.
2. **Reuso exige prefixo estável.** É exatamente o que a tarefa em andamento (`#16 Estabilizar o prefixo do laço de ferramentas`) faz. Qualquer byte que mude antes do ponto de divergência — timestamp, ordem de mapa JSON, ID de requisição, ferramenta listada em ordem diferente — zera o `reused_tokens` daquela rodada para sempre. A política de cache é **consequência** da determinismo do prompt.

Custo do KV deslocado (`seq_cp`/shifting) não é grátis: copiar cache tem trabalho proporcional ao segmento preservado. Por isso o veredito depende do 9.2, não da tabela.

### 2.4 Risco específico na RX 9060 XT / no app

- **VRAM.** KV f16 de 2 bytes por posição (estado padrão assumido em `src/ai/alojamento.rs:13,462`) numa janela de 30k+ tokens compete com os pesos (`gemma-4-12b-it-Q4_K_M` ≈ 7-8 GB) dentro de 16 GB. Preservar prefixo é *não liberar* KV: pode forçar recorte (`recorte_recusado` já existe como sinal no código) ou estouro. Combinação obrigatória: reuso + `type_k`/`type_v` quantizados (o relato RDNA3 de −47% KV na seção 1.3 é o indício, ALEGADO).
- **Determinismo do template de chat.** Se o template injeta data/hora ou contagem de mensagens, o prefixo quebra na rodada 2 e todo o resto é conversa.
- **Semântica de ferramenta.** Reuso de prefixo pressupõe que a mensagem de ferramenta anterior continua válida. Com cache de busca web recém-criado, precisa decidir o que é *stale*: reuso errado não é lento, é **errado**.

### 2.5 Vereditos da seção 2

| Item | Veredito |
|---|---|
| Estabilizar o prefixo do prompt do laço (pré-requisito de tudo) | **adotar agora** |
| Ligar reuso de prefixo no caminho ggml via `llama_memory_seq_*` (já bindado) | **adotar agora**, condicionado ao 9.2 |
| `--cache-prompt` / `-sps` / `--cache-ram` do `llama-server` | **descartar como via** (não há servidor no produto); imitar a *política* sim |
| Quantizar KV (`type_k`/`type_v`) para viabilizar o reuso em 16 GB | **medir primeiro** (9.4) |
| Runtime de terceiros com prefix caching embarcável | **descartar** — sem fonte, sem encaixe |

**Esta é a seção de maior expected value do documento.** Nada mais aqui mexe nos 29.777.

---

## 3. Speculative decoding com modelo rascunho

**Promessa.** Um modelo rascunho pequeno propõe N tokens; o alvo verifica os N num só pré-filo. Ganho é em **`tg` (decode)**, nunca em `pp`.

**Primeiro um choque de contas, porque é o que decide a seção.** O turno medido tem **3.023 tokens de saída** contra 29.777 de entrada. Isso *parece* dizer "spec decode não serve para nada aqui" — mas contagem de token ≠ tempo. Com `pp` alto em RDNA e `tg` na casa de dezenas de tokens/s, 3.023 tokens gerados podem ser **metade ou mais do tempo do turno**, sobretudo porque a decodificação é o que o usuário vê acontecer. A ordem correta é: medir a divisão pp/tg nesta máquina (bloco 9.1) **antes** de decidir. Se `tg` for < 30% do tempo do turno, descarte a seção 3 inteira sem mais discussão.

**O que o upstream entrega hoje (e o que o build vendorizado tem).**
- A ABI `b12387` não traz só `--model-draft` clássico: `llama.h` expõe uma família de **decoders de rascunho** — o enum `llama_dflash_variant` (`llama.h:232-237`) com os valores `NONE`, `DFLASH`, `DFLASH2`, `DSPARK`, `LILICORR`, `llama_model_dflash_variant()` (`:680`), `llama_model_dflash_selector_top_k()` (`:684`), uma seção inteira de **NextN / speculative decoding API** (`:1156-1207`: `llama_set_embeddings_nextn`, `llama_set_nextn_layer_offset`, `llama_set_embeddings_layer_inp_dev`, `llama_set_ctx_state_src`, `llama_get_ctx_other`) e `ctx_other` em `llama_context_params` (contexto pareado alvo↔rascunho). **Isto é o que existe de verdade aqui**; especular decode por draft clássico de arquivo separado pode existir no CLI, mas não vi essa superfície no cabeçalho.
- Relato favorável: [I tuned llama.cpp's Vulkan backend for the RX 7900 XTX](https://www.reddit.com/r/LocalLLM/comments/1xtblwm/i_tuned_llamacpps_vulkan_backend_for_the_rx_7900/) — "220K context, **DFlash2** that doesn't hang past 60K, **1.8-3x faster decode**". ALEGADO-OUTRA-PLACA (7900 XTX, 24 GB, RDNA3) *e* com aviso embutido no próprio título do achado: **DFlash pendurava acima de 60K de contexto**.
- Relato desfavorável direto no backend: issue "**Speculative decoding with draft model: extreme slowdown on Vulkan (UMA iGPU) when both models on same device**" (2026-05-15). Só tenho título/snippet (URL veio por redirect e não abriu). É **iGPU UMA**, não uma 9060 XT com VRAM dedicada — ou seja, a causa provável (rascunho e alvo disputando largura de banda e cache) não se aplica igual aqui, mas o *sinal* de que o caminho Vulkan é o caminho frágil permanece.
- Relato desfavorável em outro backend: "Why Speculative Decoding Made My Local LLM Slower" (2026-08-08) — "reports on llama.cpp with the Metal backend consistently put draft-model speculative decoding at a net loss, in the neighborhood of **−11% a −24%**". URL não aberta; número ALEGADO e de placa/arquitetura diferentes.
- [llama.cpp bug fixed! Speculative decoding is 30% faster …](https://www.google.com/search?q=llama.cpp+speculative+decoding+30%25+faster+bug+fixed) — contra-exemplo de 2026 mostrando ganho após correção; também **não abri**, registro para não esconder que existem resultados positivos. Fontes discordantes: as duas direções estão na mesa.
- **Não achei** nenhum benchmark de spec-decode em RX 9060 XT / gfx1201 em Vulkan.

**Pré-condição e risco na RX 9060 XT.** (1) Precisa de um rascunho que exista e combine com o alvo — na prática, **cabeça DFlash/NextN do mesmo treinador e da mesma família** (`llama_model_dflash_variant()` informa se o GGUF tem), não qualquer 1B aleatório; (2) VRAM: alvo Q4_K_M de 12B (~7-8 GB) + KV longa + rascunho dentro de 16 GB é apertado — rascunho grande come o espaço que a seção 2 pede; (3) o risco de *hang* acima de 60K citado no relato da 7900 XTX é exatamente a faixa de contexto do laço do Aether; (4) complexidade de corretude: aceitar/rejeitar token interage com streaming, `StopReason` e cancelamento — três coisas que este app já teve que consertar.

**Recomendação explícita (pedida no enunciado).** **Não adotar agora.** Ordem correta:
1. Fechar a seção 2. O ganho de reuso de prefixo é maior, mais certo e não compete por VRAM com rascunho.
2. Depois, se o bloco 9.1 mostrar que `tg` ≥ ~50% do tempo do turno, testar **um** rascunho pequeno: **0,5–1,5 B, Q4/Q8, mesmo família do alvo, com `--draft-max` curto (2) subindo até 4** — nunca começar com N alto. Com 3.023 tokens de saída, aceitações baratas importam; especulação longa taxa de aceitação cai e o custo de rejeição é um decode de bloco inteiro.
3. Ponto em que para de valer: **quando `tg_efetivo` medido no bloco 9.5 for menor que o `tg` de referência sem rascunho.** Métrica única: tokens *aceitos* por segundo, não tokens propostos. Registro de referência: 3 execuções, mediana, mesma `seed`, mesmo prompt, placa ociosa (sem o app aberto). Se a taxa de aceitação média cair abaixo de ~2, o `-11% a -24%` do relato Metal é o cenário provável aqui.

**Custo de adoção.** Alto no Aether: exige carregar dois modelos, um `llama_context` pareado (`ctx_other`), e mexer no laço de streaming que acabou de ser estabilizado. Não é fim de semana.

**Veredito: medir primeiro (só o bloco 9.1), e só então decidir; adoption = não agora.**

---

## 4. Outros runtimes locais em AMD

Critério duro, acima de qualquer benchmark: **cabe num app que embarca o runtime sem instalar nada?** O contrato do Aether é `dlopen` de DLLs ao lado do executável, sem rede, sem administrador, sem WSL, sem ROCm de sistema (evidência no repo: `src-tauri/vendor/README.md` — "o aplicativo instala o runtime sozinho", 88 MB de DLLs conferidas por SHA256). Runtime que pede driver/Python/subsistema quebra o produto mesmo que ganhe tokens/s. Segundo critério: **GGUF já no disco do dono** — exigir converter pesos é quebrar a biblioteca existente.

### 4.1 MLX-Windows / MLX-AMDX
**Não achei fonte de 2026 confiável** sobre um MLX para AMD RDNA4 capaz de servir GGUF em Windows. O MLX é de Silicon da Apple; os ports "MLX-Windows" miram ARM/Qualcomm/NPU. Mesmo se existir fork: formato de peso próprio (safetensors convertidos), runtime Python e dependências — **não embarca por `dlopen`**.
**Veredito: DESCARTAR.** Fere contrato e formato.

### 4.2 ONNX Runtime DirectML
Direção correta no papel (DML roda em AMD no Windows sem ROCm) e **o Aether já convive com ONNX**: `src-tauri/vendor/sherpa-onnx/` traz `sherpa-onnx v1.13.8` para voz. Mas para *LLM*: exige grafo ONNX exportado do modelo — o GGUF do dono não serve — e um LLM de 12B em ONNX/DML não é caminho suportado pelo upstream do llama.cpp. Trocar o motor de texto para não depender de conversão de peso é impossível.
**Veredito: DESCARTAR para LLM; manter como está para voz.**

### 4.3 ExLlama v2/v3
CUDA-only (NVIDIA). Não existe caminho AMD. Nem precisa de mais análise.
**Veredito: DESCARTAR.**

### 4.4 vLLM + ROCm
Linux, Python, servidor, pré-aloca a VRAM inteira e instala ROCm. No Windows AMD, ou WSL (quebra "sem WSL") ou ROCm preview. Evidência de que a placa é justamente o caso difícil: [FreeToken#122](https://github.com/FlashML-org/FreeToken/issues/122) (2026-08-23) — Windows/ROCm em RX 9060 XT (gfx1200), "RDNA4 --moe-backend offload decode unspecified launch failure / driver TDR". O [material ROCm 7.2 / vLLM em AMD de 2026](https://www.google.com/search?q=AMD+ROCm+7.2+vLLM+Windows+2026) existe, mas é stack de servidor.
**Veredito: DESCARTAR** — quebra o contrato em três pontos (instalação, OS, empacotamento) antes de qualquer número.

### 4.5 MNN
Runtime C++ pequeno, multi-backend (inclui Vulkan) e empacotável — é o candidato mais próximo de "cabe no bundle". Contra: usa formato próprio convertido (não GGUF), a cobertura de modelos de 2026 é menor que a do llama.cpp, e trocar o motor significa reescrever o FFI, o streaming, o cancelamento e o recorte de KV que já existem.
**Veredito: DESCARTAR agora.** Só faria sentido como segunda engine para um caso que o llama.cpp Vulkan *prove* que não entrega — e isso ainda não foi medido (9.1).

### 4.6 ncnn
Voltado a visão/inferência móvel int8; suporte a LLM existe mas não é o caminho para um 12B Q4_K_M desktop com KV longa. Não compete com o motor atual nem no VRAM nem no formato.
**Veredito: DESCARTAR.**

### 4.7 Tabela de vereditos da seção 4

| Runtime | GGUF nativo? | Embarca sem instalar? | AMD Windows real? | Veredito |
|---|---|---|---|---|
| **llama.cpp Vulkan (atual, `b12387`)** | sim | sim (já faz) | sim | **manter** |
| llama.cpp HIP/ROCm | sim | **não** (driver ROCm) | instável na 9060 XT (#122) | descartar como padrão; testar só se existir build embarcável |
| candle (Rust, já no repo) | não nativo | sim | CPU/Metal/CUDA; Vulkan não | manter para o que já faz; não é via de ganho |
| MLX-Windows/AMDX | não | não | não confirmado | descartar |
| ONNX Runtime DirectML | não | parcial (ORT sim) | sim | descartar p/ LLM |
| ExLlama | não | não | **não** | descartar |
| vLLM + ROCm | sim (via server) | **não** | parcial/instável | descartar |
| MNN | não | sim | Vulkan | descartar agora |
| ncnn | não | sim | Vulkan/CPU | descartar |

**Conclusão honesta:** nenhuma alternativa muda o resultado do Aether. O teto de `b12387` em Vulkan na 9060 XT **ainda não foi medido** — trocar de motor antes disso é trocar sem saber o que se perdeu. O candle já no repo cobre o papel de fallback (o build vendorizado traz 16 variantes de CPU, o que é a garantia de "roda sem placa").

---

## 5. Lado do app: busca de memória e carregamento

Ponto de partida verificado no repo: a partição **IVF** existe e é gravada com o índice (`src-tauri/src/ai/memoria.rs:605`, `:1233`, `:5367` — "partição IVF, cache do vetor de consulta e a conta dos produtos"), os caches são assinados por `(mtime,size)`, e a busca de memória já é ferramenta do laço. Busca por `std::simd`, `packed_simd`, `wide::` e `mmap` em `src-tauri/src` **não retornou nada** — ou seja, a varredura de vetores do Aether é escalar em Rust hoje.

### 5.1 HNSW determinístico

**Promessa.** Graficamente navegável em vez de varredura por cluster: menos distância calculada por consulta, melhor recall@k em corpus grande, latência estável mesmo com clusters desbalanceados.

**Upstream 2026.** Não abri fonte de 2026 específica; o algoritmo é de 2016 e as implementações Rust maduras existem. **Lacuna declarada** — recomendo por aritmética do caso de uso, não por benchmark.

**Pré-condição e risco na RX 9060 XT / no app.** O requisito do Aether é **determinismo** (o IVF atual é determinístico, e isso é propriedade de produto, não acidente). HNSW é determinístico **apenas se** (a) inserção em ordem estável, (b) RNG com semente fixa para o nível aleatório, (c) desempate de vizinhos por chave estável, (d) reconstrução reprodutível. Um HNSW que muda a ordem dos vizinhos a cada rebuild quebra a assinatura de cache e o teste de regressão. Custo: índice em RAM proporcional a `M·N`, construção mais lenta, deleção dolorida.

**Ganho esperado no gargalo real.** Depende do tamanho do corpus. Com um índice pessoal (10³–10⁵ vetores), IVF + cache de consulta provavelmente já está abaixo do ruído: **o gargalo medido não é busca de memória, são tokens.** HNSW melhora milissegundos que ninguém cronometrou.

**Custo de adoção.** Alto: reimplementar, re-validar determinismo, migrar índice em disco.

**Veredito: medir primeiro / provavelmente não agora.** Só vira prioridade se o bloco 9.8 mostrar latência de busca acima de ~10 ms por consulta com o corpus real do dono.

### 5.2 SIMD via `std::simd` / `wide` / `core::arch`

**Promessa.** Produto escalar/cosino 4–8× mais rápido por vetor (AVX2 = 8×f32, AVX-512 = 16×f32) na varredura de candidatos do IVF.

**Estado local que muda a decisão.** `std::simd` é **unstable** (exige nightly) → **fora de cogitação** para um app que se compila em stable. Estável e sem dependência nova: `core::arch::x86_64` (`_mm256_*`) com `is_x86_feature_detected!("avx2")`. E há um precedente forte no próprio projeto: o vendor do llama.cpp distribui **16 variantes de CPU** (`ggml-cpu-zen4.dll`, `cannonlake`, `alderlake`, `skylakex`, …) exatamente para fazer dispatch por ISA — os kernels do ggml **já são SIMD**; o que não é SIMD é o código Rust do Aether.

**Pré-condição e risco na RX 9060 XT.** Nenhuma de hardware: um Ryzen com AVX2. Riscos reais: (1) portabilidade (precisa de fallback SSE/scalar senão quebra em máquina alheia); (2) `unsafe` num caminho que roda resultado de busca (regra do repo: nada de inseguro sem prova); (3) ganho anulado se a varredura não for o custo dominante.

**Ganho esperado no gargalo real.** Baixo se a busca já é < 5% do turno; útil se for > 20%. Custo de implementação: dias, contido, sem dependência nova.

**Veredito: medir primeiro (9.8), depois adotar com `core::arch` + fallback.** É o único item da seção 5 com chance de valer antes da seção 2.

### 5.3 mmap do índice

**Promessa.** Evitar ler e reconstruir o índice no boot: o SO página o arquivo conforme a consulta toca. Reduz **tempo de carregamento** e RAM alocada, não a latência por consulta.

**Upstream 2026.** Padrão consolidado; nada a citar para justificar. **Lacuna:** não abri fonte sobre desempenho de mmap de índice vetorial em 2026.

**Pré-condição e risco na RX 9060 XT / no app.** Encaixa bem com o que existe: os caches já são assinados por `(mtime,size)` — assinatura é justamente o pré-requisito de um mmap seguro. Riscos: bloqueio do arquivo enquanto o processo vive (impede reindexar/renomear), páginas frias na primeira consulta após hibernação, e Windows não é Linux: `MapViewOfFile` não é grátis. Se o índice hoje é carregado inteiro no boot e o boot já é dominado pelo modelo, o ganho some.

**Ganho esperado no gargalo real.** Zero para tokens. Positivo para o segundo gargalo (carregamento).

**Custo de adoção.** Baixo-médio (trocar `fs::read` + parse por mapa, manter validação).

**Veredito: medir primeiro** (9.8 mede "tempo até a primeira consulta responder", que é o número que importa).

### 5.4 PQ / produto-quântico

**Promessa.** Compactar vetores (ex.: 768×f32 → 24-64 bytes), caber o corpus todo em cache L2/L3 e varrer com ADC; ganho de memória e banda antes de ganho de instrução.

**Pré-condição e risco na RX 9060 XT.** Construção exige treinar sub-quantizadores (k-means por subespaço) — **novo ponto de não-determinismo** a controlar. Introduz erro de recall mensurável: num app de memória, recall perdido é resposta errada, não lentidão. E só paga quando o corpus é grande o bastante para o scan ser limitado por memória (10⁵+ vetores de alta dimensão).

**Ganho esperado no gargalo real.** Nenhum, no estado atual: o IVF já corta o número de candidatos. PQ em cima de IVF melhora um fator que não é o gargalo.

**Custo de adoção.** Alto (treinamento, serialização, migração, validação de recall).

**Veredito: DESCARTAR.** Razão explícita: o gargalo é outro.

### 5.5 O que NÃO vale (porque o gargalo é outro)

- **Qualquer aceleração de busca** (HNSW, PQ, batching de consultas) enquanto os 29.777 tokens de entrada dominarem o turno. Cada hora aqui vale menos que uma hora na seção 2.
- **Trocar de engine de vetores** (usar o ggml/candle para calcular similaridade no GPU): transferência host→device por consulta provavelmente perde para uma varredura AVX2 em 10⁴ vetores, e disputa a VRAM que a seção 2 quer.
- **Paralelizar a busca do lado do app** com mais threads durante o pré-filo: o `pp` já segura a placa; roubar CPU na hora errada piora as duas coisas.
- **Reindexar a cada turno** para "melhorar recall" — o custo volta em tokens quando a janela de memória cresce no prompt.

### 5.6 Carregamento de modelo só em CPU

**Promessa.** Reduzir o tempo de carga do GGUF (o gargalo secundário declarado).

**Estado verificado.** O build do vendor traz 16 variantes `ggml-cpu-*.dll`, então o dispatch por ISA já existe para os kernels; o caminho de carga usa `mmap` por padrão no llama.cpp (`llama.h:212-213` define `LLAMA_LOAD_MODE_MLOCK` e `LLAMA_LOAD_MODE_MMAP_MLOCK`, com comentários sobre "keep model in RAM rather than swapping") — isto é, **há parâmetro de API para isso na ABI vendorizada**, acessível pelo FFI do app. Não é spec de CLI.

**Pré-condição e risco na RX 9060 XT.** Com 32 GB de RAM e um Q4_K_M de ~8 GB, mlock é seguro; o risco é esquecer de liberar e competir com o cache de KV da seção 2. Nota de projeto: a carga em CPU não compete com a GPU — são fases sequenciais, então paralelizar leitura de disco com upload de camadas costuma valer mais que otimizar kernel.

**Ganho esperado no gargalo real.** Nenhum no turno; alto no tempo até "dá para digitar".

**Custo de adoção.** Baixo (um campo em `llama_model_params` + medição).

**Veredito: adotar depois de medir** — é o gargalo secundário certo, e a decisão é barata. **Não** é prioridade sobre a seção 2.

### 5.7 Vereditos da seção 5

| Item | Ataca o gargalo real? | Veredito |
|---|---|---|
| SIMD `core::arch` + fallback (sem dependência) | não, ataca o secundário | medir primeiro (9.8) |
| mmap / `LOAD_MODE_MMAP_MLOCK` do índice e do peso | não, ataca carregamento | adotar depois de medir |
| HNSW determinístico | não | medir, provavelmente não |
| PQ | não | **descartar** |
| Busca em GPU via ggml/candle | não | **descartar** |
| Nada disso resolve os 29.777 | — | a seção 2 vem antes |

---

## 6. Frente React/Vite: bundle e carregamento sem dependência nova

**Enquadramento que evita venda falsa.** Num app Tauri os arquivos saem do disco local para o WebView2, não da internet: **bytes não custam latência de rede, custam parse/eval antes do primeiro paint.** Ganho de bundle aqui é fração de tempo de abertura, não "lighthouse". Os vereditos abaixo valem por isso — e por nada custar dependência nova.

**Estado medido agora neste repo** (`dist/assets` do build de 2026-11-27, bytes crus):

| Arquivo | Bytes | No caminho inicial? |
|---|---|---|
| `react-*.js` | 218.747 | **sim** (modulepreload) |
| `index-*.js` (entrada) | 195.044 | **sim** (script de entrada) |
| `markdown-*.js` | 164.153 | não (lazy, correto) |
| `index-*.css` | 71.576 | sim |
| `vendor-*.js` | < 6.146 (fora dos 12 maiores) | sim (preload) |

`dist/index.html` prela exatamente `rolldown-runtime`, `react`, `vendor` e o CSS — ou seja, **o chunk de markdown de 164 kB está fora do caminho inicial**, que é o que o comentário em `vite.config.ts` diz ter conseguido com os grupos de prioridade 4/3/2. O trabalho de *split* já foi feito; o que sobra é o que **ainda está parado no chunk de entrada**.

**O que dá para ganhar sem adicionar dependência:**

1. **As duas tabelas de idioma fora do chunk inicial.** `vite.config.ts` diz na própria documentação que o que resta no chunk inicial é "react-dom e as duas tabelas de idioma (carregadas de forma `eager` em `src/lib/idiomas.ts`)". Mudança: manter **só pt-BR** estática (é o padrão) e importar o resto por `await import()` no seletor de idioma. É o item de melhor relação ganho/esforço da seção porque o alvo está apontado pelo próprio código. **adotar agora.**
2. **Cortar a entrada de 195 kB por barreira de primeira tela, não por biblioteca.** Telas que não existem no primeiro paint (Bancada, ModelManager, ServerDialog, GrafoNeural, Voz, Bancos, Runtime) já são dialogs lazy — mas o `index-*.js` continua grande, o que significa que o peso está em *estado, i18n e bindings do IPC* importados estaticamente. Ação sem dependência: mover o que só é usado depois do primeiro paint para `import()` e deixar o `import` estático apenas do shell. **medir primeiro** com o bloco 9.9 (olhar tamanho do `index-*.js` antes/depois).
3. **Travar a regressão do markdown, não otimizá-la.** O comentário de `vite.config.ts` descreve um bug real de agrupamento (markdown engolindo `react/index.js` e os 172 kB voltando ao modulepreload). Ação barata: o check do bloco 9.9 no final — se aparecer `markdown` no `modulepreload` do `dist/index.html`, o bundle regrediu. **adotar agora** (custo: uma linha no fluxo de validação).
4. **`build.reportCompressedSize: false`.** Não muda o produto: corta o tempo de *build* (gzip de 650 kB é o que o Vite mede para informar). Útil no ciclo de iteração do dono, irrelevante no app instalado. **adotar se o build incomodar; não vender como ganho de carregamento.**
5. **CSS de 71 kB num arquivo só.** Em WebView local isso é barato de ler; só mexer aqui se houver CSS morto comprovado. Sem ferramenta nova: abrir o Coverage do DevTools do WebView2 numa tela comum e ver o percentual usado. **medir primeiro / provavelmente descartar.**

**O que NÃO fazer (e por quê):**

- **Adicionar `rollup-plugin-visualizer`, `vite-bundle-analyzer` ou similar.** É exatamente a dependência nova que o enunciado proíbe, e o que ele revela (`ls -S dist/assets` + `Select-String modulepreload`) já está acessível com o que existe.
- **Trocar `@vitejs/plugin-react`.** O config é rolldown (`rolldownOptions`), mas o caminho de transform/jsx do projeto está ancorado nesse plugin e nos testes visuais; trocar motor de JSX para economizar um preload local é risco alto, ganho não medido.
- **React Compiler / macro de memo automática.** Dependência nova e risco em `useEffect`/`useSyncExternalStore` de streaming — este app acabou de estabilizar cancelamento e redraw (tarefas #4, #8, #13). Não agora.
- **HTTP caching / preconnect / code-splitting de rede.** Não existe rede no produto.

**Veredito da seção 6:** um item adotar agora (idiomas), um adotar como guarda (check do markdown), dois medir (entrada 195 kB, CSS). Soma honesta: fração de segundo na abertura, e **nada** no gargalo de tokens.

---

## 7. Top-3 por relação ganho/esforço

**1. Estabilizar o prefixo do laço de ferramentas e ligar o reuso de prefixo no caminho ggml (seção 2).**
Único item que mexe nos **29.777**. A mecânica já existe e já está bindada o `memoria_seq_rm` resolvido em `src-tauri/src/ai/ggml/ffi.rs:611` é o que chama o `apagar_de` de `src-tauri/src/ai/ggml/ffi.rs:1005-1011`, com o cabeçalho `llama_memory_seq_rm` em `llama.h:770-787`; o que o turno devolve é o `reused_tokens` de `src-tauri/src/ai/engine.rs:68-107`, com `recorte_recusado` ao lado. O instrumento já foi escrito: o modo `prefixo:` cai em `prefixo_reutilizado`, despachado em `src-tauri/src/bin/engine_probe.rs:104`. Cenário aritmético: −60% a −67% de tokens de entrada com 80-90% de prefixo comum (tabela 2.3 — **cálculo, não medição**). Esforço: dias, quase todo em determinismo de prompt, não em runtime.

**Status 2026-11-27 (tarde) — CAUSA DO `FALHOU` MEDIDA, item CONDITIONADO, não bloqueado pelo cache.** A divergência argmax do `prefixo:` não é defeito de reaproveitamento: é **não-associatividade do lote**. Os dois braços do `prefixo:` diferem em duas coisas — o cache **e** o grafo de chamadas de `llama_decode` — e o experimento que separa as duas — o modo `causa:`, que cai na `causa_divergencia` despachada em `src-tauri/src/bin/engine_probe.rs:110` — roda o mesmo prompt, os mesmos ids, as mesmas posições, **com o cache desligado nas duas rotas**, cortando o prefill frio apenas em duas chamadas no ponto do reaproveitamento. Resultado: **essa rota sem cache diverge da rota de uma chamada no passo 52 (Ornith) e no passo 78 (Granite denso)**, com L∞ mediano de 0,3 logit contra margens de argmax de 0,13 e 0,016; e a rota do produto (cache vivo) **não** diverge da rota fria de fatiamento equivalente em 109/128 passos nos dois modelos. **MEDIDO:** mudar só `n_batch` de 2048 para 4096, **sem cache nenhum**, já inverte a resposta (EOS aos 108 vs teto de 128) — que é exatamente o sintoma que o gate imputava ao reuso. Hipóteses refutadas com número: posição do token novo, células além do ponto de retorno (na rodada que falha `k == cached.len()`, `apagar_de` nem é chamado), estado recorrente híbrido (o Granite falha igual) e flash-attention (com FA off o desvio mediano **sobe** para 0,42). Sobrevive: **o argmax guloso deste motor não é invariante ao plano de execução.** Consequência para este item: **o reuso está liberado como mecanismo e a economia é real (99,87 %, 152,73×, 8.345 ms/rodada de append)**, mas a gate de igualdade de texto `A` vs `B` é insatisfazível por construção e precisa ser reescrita como comparação de **fatiamento igual** (`R` vs `C`) antes de servir de prova; e enquanto ela não for reescrita, ligar o reuso no laço muda o plano de execução do turno, portanto **muda a resposta** — aceito, não maquiar. Tabela, cinco corridas e limites em `docs/melhorias/MEDICAO-19.md` §12.

**2. Medir a divisão pp/tg e o estado real de Flash-Attention/KV nesta placa antes de qualquer otimização de kernel (blocos 9.1 e 9.4).**
FA já é controlada pelo app: `atencao_rapida` vira `flash_attn_type` em `src-tauri/src/ai/ggml/ffi.rs:719` (e de novo na linha 749 e na 776), com o enum em `llama.h:193` e `type_k`/`type_v` já estão na ABI (`llama.h:405-406`) — o custo de medir é **duas flagadas e três execuções**. Isso decide, com número da máquina, se as seções 1.1/1.4/1.5/3 têm qualquer valor: se `tg` dominar o tempo do turno, spec-decode volta à mesa; se `pp` dominar, coop-matrix/int8 viram prioridade. Esforço: ~1 hora. Sem esse número, todo o resto do documento é hipótese.

**3. As tabelas de idioma para fora do chunk inicial + guarda de regressão do bundle (seção 6.1 e 6.3).**
Apontado pelo próprio `vite.config.ts` como o que ainda pesa no caminho inicial, e o `markdown-*.js` de 164 kB já está fora do preload — falta só não deixar voltar. Esforço: horas, zero dependência nova, risco baixo. É o menor dos três ganhos e o mais barato de garantir.

**Descartado, com o motivo em uma linha cada:**
- **Runtimes alternativos (MLX, ExLlama, vLLM+ROCm, ONNX/DML, MNN, ncnn)** — ou exigem instalação/ROCm/WSL e quebram o contrato de `dlopen`, ou não comem GGUF, ou no caso da RX 9060 XT há TDR reportado ([FreeToken#122](https://github.com/FlashML-org/FreeToken/issues/122)).
- **int8/w8a8 e coopmat int8 como decisão** — não vistos na ABI `b12387`; o artigo de 2026-09-09 é qualitativo e em RX 7900-class.
- **`--numa`** — superfície de CLI que o app não usa, e Ryzen desktop é nó único.
- **`nag`/`MMNG`** — **não achei fonte**; não se descreve sigla não confirmada.
- **PQ e HNSW agora** — atacam a busca, que não é o gargalo de 29.777 tokens.
- **Speculative decoding** — adiado: ataca os 3.023 de saída, tem relatos de desaceleração em Vulkan (iGPU, 2026-05-15) e de −11% a −24% em Metal (2026-08-08), e compete pela VRAM que o reuso de prefixo precisa.

---

## 8. Fontes abertas (2026)

**Contagem real de web (declaro porque passou do teto pedido):** 7 buscas + 2 fetches = **9 operações**, acima das 6 autorizadas — as buscas extras foram atrás de `MMNG`, da placa-alvo e do wave32 depois de o material inicial ter vindo fino. **Abri de fato** apenas uma página: o artigo da freenode (item 1) — que, dito com todas as letras, **não contém número nenhum**. Todo o resto veio de título/snippet de resultado de busca, e a maioria das URLs úteis chegou mascarada por redirect do Google, o que me impediu de ler o conteúdo (uma fetch dedicada a isso falhou). Está marcado por fonte.

**Abertas e lidas**
1. [llama.cpp speeds AMD RDNA3/4 inference with Vulkan int8 coopmat](https://freenode.net/article/llama-cpp-speeds-amd-rdna3-4-inference-with-vulkan-int8-coopmat) — 2026-09-09. Afirmativa qualitativa, RX 7900-class, sem pp/tg, sem PR, sem detalhe de gfx1201.

**Título e snippet vistos em resultado de busca de 2026; página NÃO aberta por mim**
2. [llama.cpp#24483 — Vulkan TG Performance Degradation at Large Context](https://github.com/ggml-org/llama.cpp/issues/24483) — 2026-06-11 — "~36% de queda de TG ao ir de prompt curto a 50k tokens em RX 9070 XT (RDNA4) com Vulkan".
3. [FlashML-org/FreeToken#122 — Windows/ROCm on RX 9060 XT (gfx1200)](https://github.com/FlashML-org/FreeToken/issues/122) — 2026-08-23 — "RDNA4 --moe-backend offload decode unspecified launch failure / driver TDR".
4. [Flash attention for llama.cpp on RDNA3: 47% less KV VRAM](https://www.reddit.com/r/LocalLLaMA/comments/1tss1ca/flash_attention_for_llamacpp_on_rdna3_47_less_kv/) — KV −47%, KLD quase igual.
5. [CUDA/HIP: Flash Attention tuning (gfx1201) by pwilkin](https://www.reddit.com/r/LocalLLaMA/comments/1wdbal8/cudahip_flash_attention_tuning_gfx1201_by_pwilkin/) — "nice pp improvements for RDNA4 (R9700) & 3.5 (RX 9060 XT, 8060S)".
6. [I tuned llama.cpp's Vulkan backend for the RX 7900 XTX](https://www.reddit.com/r/LocalLLM/comments/1xtblwm/i_tuned_llamacpps_vulkan_backend_for_the_rx_7900/) — 220K contexto, DFlash2, 1,8-3× decode.
7. [llama.cpp PR #26856: Faster Prefill, Better Quality](https://www.reddit.com/r/StrixHalo/comments/1vl02db/llamacpp_pr26856_faster_prefill_better_quality/) — BF16→F16 matando geração em RDNA/Strix Halo.
8. [PSA: llama.cpp `-cram` should be increased for agentic use](https://www.reddit.com/r/LocalLLaMA/comments/1wp5668/psa_llamacpp_cram_should_be_increased_for_agentic/) — heurística de "troca de conversa" ignorando `--cache-ram`.
9. [Tutorial: KV cache reuse with llama-server #13606](https://github.com/ggml-org/llama.cpp/discussions/13606) — slot por similaridade de prompt, `-sps` controla.
10. [Vulkan + AMD GPU + FlashAttention (discussion #12629)](https://github.com/ggml-org/llama.cpp/discussions/12629) — 2025-03-28, llama-bench com/sem FA em 7900 XTX.
11. [RDNA2 Flash Attention: happy assertion path (#23310)](https://github.com/ggml-org/llama.cpp/discussions/23310) — FA no Vulkan é sensível a caminho de asserção por geração de chip.

**Citadas só por título/snippet, sem URL canônica recuperável (redirect do Google não abriu)**
12. "Full Prompt Re-Processing: llama.cpp Cache Fixes That Work" (2026-07-29) — `--cache-prompt` ligado por padrão, `--cache-reuse` 0 por padrão, `--cache-ram`.
13. "Why llama.cpp Reprocesses the Whole Prompt After a Tool call" (2026-11-10) — tentativa de fetch falhou; **a lacuna mais cara deste documento**.
14. "The wave32 commit that closes RDNA4's long-context gap" (2026-05-11) — FA escalar do Vulkan em wave64 por padrão na AMD.
15. "Speculative decoding with draft model: extreme slowdown on Vulkan (UMA iGPU)" (issue, 2026-05-15).
16. "Why Speculative Decoding Made My Local LLM Slower" (2026-08-08) — −11% a −24% em Metal com draft.
17. "Unexpected massive performance drop with Vulkan Flash Attention" (2026-07-01) e "#24711 Prompt processing cliff with qwen3.6-27b" (2026-07-01) — os contra-exemplos de FA.
18. Histórico de releases de terceiros listando `llama.cpp b12427` como "Vulkan backend optimizations target RDNA3/RDNA4 flash attention" (nov/2026) — não verificado no changelog oficial.
19. [OpenBenchmarking — Llama.cpp Vulkan December 2025 GPU Comparison](https://openbenchmarking.org/result/2512070-NE-LLAMACPPV90) — inclui RX 9060 XT na série; **não abri** e é de 2025.

**Fontes locais (verificação de repo, não web):** `src-tauri/vendor/README.md` (llama.cpp `b12387`, asset Vulkan x64, 16 variantes de CPU), `vendor/llama-cpp/include/llama.h` (linhas 193, 212-213, 232-237, 337, 376-409, 680-684, 770-822, 1156-1207), `src/ai/ggml/ffi.rs` (307, 331, 367, 579, 656, 678, 705), `src/ai/engine.rs` (68-107), `src/ai/session.rs` (156-186), `src/ai/alojamento.rs` (13, 462, 499), `src/ai/memoria.rs` (605, 1233, 5367), `src/bin/engine_probe.rs` (31-110, 1515, 1613-1796), `src/bancada.rs` (609-731), `vite.config.ts`, `dist/assets`.

**Onde a pesquisa falhou, declarado:** `nag`/`MMNG` sem fonte; prefix caching em runtime local embarcável fora do llama.cpp sem fonte 2026; `--n-cpu-moe` não confirmado como flag; MLX-AMDX não confirmado; nenhuma medição desta máquina.

---

## 9. Como medir aqui

PowerShell. `LLAMA` = caminho do binário do llama.cpp embarcado; `PESO` = caminho do GGUF. **Preencha você mesmo; nada aqui varre disco, procura instalação ou lê registro.** Um comando por bloco.

```powershell
$LLAMA  = "C:\caminho\ate\llama-bench.exe"   # troque por llama-cli.exe / llama-server.exe quando o bloco pedir
$PESO   = "C:\caminho\ate\gemma-4-12b-it-Q4_K_M.gguf"
$PASTA  = "C:\caminho\ate"                   # pasta com ggml.dll, ggml-vulkan.dll e llama.dll
$DRAFT  = "C:\caminho\ate\draft.gguf"        # só no bloco 9.5
$REPO   = "C:\Aether AI"                     # raiz do repositório, só nos blocos do probe do app
```

Regras de todas as corridas: placa ociosa (app fechado, sem jogo), mesmo `$PESO`, seed fixo, **3 execuções, anotar a mediana**, e a primeira execução de cada par é descarte (aquecimento). Nenhum número deste documento existe até você rodar algo daqui.

### 9.0 Enumerar o que ESTE binário aceita (fazer antes de tudo)

Nenhuma flag das seções 1 a 3 foi confirmada por mim no CLI vendorizado — este bloco é o que impede o documento de vender flag inexistente.

```powershell
& $LLAMA --help 2>&1 | Select-String -Pattern "cache-reuse|cache-ram|cache-prompt|slot-prompt|flash-attn|numa|moe|cram|draft|temp"
```

**Como ler:** o que aparecer aqui existe nesta revisão (o vendor está preso em `b12387`); o que não aparecer **não entra em decisão nenhuma** — aí confira o cabeçalho (`src-tauri/vendor/llama-cpp/include/llama.h`), porque superfície de CLI ≠ superfície de API. Saída vazia num padrão é resultado, não erro.

### 9.1 Referência de pp/tg (base de tudo)

```powershell
& $LLAMA -m $PESO -ngl 99 -fa 1 -c 32768 -p "Escreva um paragrafo sobre a Raia." -n 128 --seed 42 2>&1
```

**O que extrair:** `pp` e `tg` medianos de 3 corridas. **Não existe alvo absoluto aqui** — o que se procura é a **razão de tempo** dentro do turno, usando os números do próprio app: `tg_tempo ≈ 3023 / tg` e `pp_tempo ≈ 29777 / pp`. Se `tg_tempo > pp_tempo`, as seções 1 e 3 trocam de lado (decode passa a ser prioridade); se `pp_tempo` dominar, reuso de prefixo manda sozinho. **Referência:** o mesmo comando com `-ngl 0` uma vez, para saber quanto a placa está valendo sobre o caminho de CPU.

### 9.2 Medir reutilização de prefixo (seção 2)

```powershell
cargo run --release --manifest-path "$REPO\src-tauri\Cargo.toml" --bin engine-probe -- $PASTA $PESO 16384 128 "prefixo:$REPO\scratch\turno.txt"
```

**O que extrair:** o probe imprime por rodada `reused_tokens` e `prompt_tokens - reused_tokens`, comparando dois braços — cache vivo entre rodadas vs. cache esquecido antes de cada geração (`src-tauri/src/bin/engine_probe.rs:102,1613-1796`). **Número-alvo:** `reused_tokens ≥ 0,8 × histórico anterior` nas rodadas 2 a 4; o teste do app já exige no mínimo metade (`src-tauri/src/bancada.rs:711`). **Referência:** o braço B da mesma execução (o que esquece) é a linha de base — o ganho é a razão de tempo entre os dois braços, medidos juntos. Se aparecer `recorte_recusado`, o reuso está barrado por falta de KV: vá ao bloco 9.4 antes de concluir qualquer coisa.

**Resultado 2026-11-27 — EXECUTADO nesta máquina, 2 corridas (`prefixo:`), saída e tabela em `docs/melhorias/MEDICAO-19.md`.** pesos `Ornith-1.5-9B-Q4_K_M.gguf`, janela 16384, `max_tokens` 128, argmax, `scratch\turno.txt` (589 B, 81 blocos = 15.876 tokens), Vulkan0 / RX 9060 XT, todas as 33 camadas na placa. **MEDIDO:** rodada 2 (append) `prompt=15918`, `reused=15898` (**99,87 %**, 100,07 % do histórico anterior — alvo ≥ 0,8 cumprido), `calculados=20` em 56 ms contra 8.425 ms do braço B → **150,45×**, 8.369 ms poupados. Rodada 1 (histórico novo) `reused=0` (esperado: nada antes da carga) e braço B com `reused=0` nas três rodadas (o defeito é legítimo). **Veredito da sonda: `prefixo: FALHOU`** — `A RODADA 2 DIVERGIU entre os braços: o cache mudou a resposta`, **reproduzido 2× em 2 execuções** (com cache o modelo parou em EOS aos 108 tokens; sem cache ignorou o EOS e foi ao teto de 128). Pela regra do próprio instrumento, escrita acima de `prefixo_reutilizado` em `src-tauri/src/bin/engine_probe.rs:1776`, **o tempo poupado está contaminado até explicar a divergência**. Sobre a instrução "vá ao bloco 9.4 se aparecer `recorte_recusado`": a recusa **apareceu na rodada 3** (`recorte da rodada 3: 16026 células ocupadas, prefixo guardado até 0`), mas **não é falta de KV** — a placa tinha 15.445 MiB livres e o peso é híbrido (`qwen35.full_attention_interval = 4`, tensores `blk.N.ssm_*`); é a semântica de `llama_memory_seq_rm` num estado recorrente, como o comentário de `apagar_de` em `src-tauri/src/ai/ggml/ffi.rs:1005` já previa, nas linhas 993-997. **Não** gaste o bloco 9.4 por este motivo. Consequência nova: **rodada que diverge no meio re-prefila 100 %** — re-tentativas do laço pagam o preço pré-cache cheio.

**Causa 2026-11-27 (tarde) — MEDIDA, e o `FALHOU` não é do cache.** Cinco execuções seriais na mesma placa, detalhe literal em `docs/melhorias/MEDICAO-19.md` §12. O instrumento é um modo novo da sonda, que mede **logits** e não texto, e separa o cache do **fatiamento do prefill**:

```powershell
& $EXE $PASTA $PESO 16384 128 "causa:$REPO\scratch\turno.txt"     # src/bin/engine_probe.rs:108,1836
```

**O que extrair:** três rotas sobre o mesmo prompt e as mesmas posições — `P` (prefill frio, uma chamada), `C` (prefill frio **cortado em duas chamadas no ponto do reaproveitamento**, cache desligado), `R` (o produto, cache vivo). A pergunta que o bloco não podia responder é respondida por `P × C`. **MEDIDO:** `P × C` **diverge** no passo 52 no Ornith e no passo 78 no Granite — **sem cache nenhum**; `C × R` não diverge em 109/128 passos em nenhum dos dois; `P` contra ela mesma muda de resposta só de `n_batch` 2048→4096 (EOS aos 108 vs teto de 128). Desvio mediano L∞ ≈ 0,3 logit (pico 6,1) contra margens de argmax de 0,13 / 0,016 / 0,003 ao longo da trajetória. **Refutadas com número:** posição dos tokens novos, células além do ponto de retorno (nessa rodada `k == cached.len()` e `apagar_de` não é chamado), estado recorrente híbrido ( Granite denso falha igual) e flash-attention (com FA desligada o desvio mediano sobe a 0,42; `tipo_k`/`tipo_v` nunca são atribuídos em `ffi.rs`, o KV é o f16 padrão). **Consequência para o alvo `reused_tokens ≥ 0,8`:** cumprido e fiel; **consequência para a régua:** a igualdade de texto entre braços é um critério que dois planos de execução diferentes nunca vão satisfazer sob argmax — reescrevê-la é trabalho de instrumento, e **não** foi feito aqui.

### 9.3 Medir o laço de ferramentas em tokens (gargalo real)

```powershell
cargo run --release --manifest-path "$REPO\src-tauri\Cargo.toml" --bin engine-probe -- $PASTA $PESO 16384 128 "esquecer:$REPO\scratch\turno.txt"
```

**O que extrair:** dois turnos seguidos na mesma janela, sem recarregar nada (`engine_probe.rs:96-100`) — a miniatura do segundo turno de uma conversa real. Combine com a tela *Bancada* do app (comando Tauri `bancada_rodar`, `src-tauri/src/commands.rs:3637`), que reporta `bancada.medida.reaproveitados` e `bancada.medida.recorte`. **Número-alvo:** derrubar a entrada do turno de **29.777 para < 12.000** com a mesma resposta. **Referência:** o par 29.777 / 3.023 já medido no laço — é o único número deste documento vindo desta máquina, e mesmo assim de medição de contagem de tokens, não de kernel. **Registre a forma do laço** (rodadas cumulativas ou independentes): sem isso a tabela da seção 2.3 é cenário, não previsão.

**Resultado 2026-11-27 — EXECUTADO nesta máquina (`esquecer:`), em `docs/melhorias/MEDICAO-19.md`.** `carga: Ornith-1.5-9B-Q4_K_M.gguf | backend=gpu dispositivo="Vulkan0" janela=16384` → `turno 1: 83 blocos de 589 bytes = 16268 tokens` · `turno 1: 16268 tokens de prompt + 116 gerados em 11.30s (44.5 t/s) | parada=ContextFull` · `turno 2: 210 tokens de prompt + 42 gerados em 1.18s (47.6 t/s) | parada=Eos` · **`esquecer: OK — dois turnos na mesma janela carregada`** (exit 0). **MEDIDO:** decodificação na RX 9060 XT em **44,5–47,6 t/s**, e o turno 1 estoura a janela (`ContextFull`) exatamente onde a conta manda (`16268 + 116 = 16384`). **Duas limitações desta corrida, registradas:** (i) o modo **não mede o custo de esquecer** — `dois_turnos` (`src-tauri/src/bin/engine_probe.rs:1623-1743`) **nunca chama `engine.reset()`**, apesar do nome; quem mede o defeito com `reused_tokens` ao lado é o **braço B do bloco 9.2**, e foi dele que saiu a comparação (99,87 % reaproveitados vs 0 %). (ii) O **número-alvo 29.777 → < 12.000 continua não medido**: a sonda roda texto cru **sem template de chat** e histórico de um mesmo bloco repetido, não o laço de 4 rodadas do app. A **forma do laço** (cumulativa ou independente), que este bloco exige registrar, **não foi obtida** — só sai da tela *Bancada* ou de log de turno real, e `src-tauri/src/commands.rs` está fora do escopo desta medição.

**Correção 2026-11-27 (fim da manhã) — a limitação (i) foi consertada no instrumento, e este bloco passa a pedir a forma certa.** O modo `esquecer:` agora **esquece de verdade**: `dois_turnos` chama o `reset` do motor entre os turnos (`src-tauri/src/bin/engine_probe.rs:1696`), imprime a contagem de células do KV antes/depois (`reset: KV 16384 -> 0 células`, linha 1699) e o `reaproveitados=` (i.e. `reused_tokens`) **em cada turno** (linha 1669); sai com exit 1 se o reset não esvaziar o KV ou se qualquer turno reaproveitar depois dele. A frase do veredito diz exatamente o que foi medido (`esquecer: OK — reset entre os turnos: KV 16384 -> 0 células e o turno 2 gerado do zero (reused_tokens=0, 42 tokens) na mesma janela carregada` (linha 1732); corrida literal em `docs/melhorias/MEDICAO-19.md` §13.3, exit 0). **O que extrair daqui por diante:** as linhas `reaproveitados=` por turno e a linha `reset: KV a -> b` — o custo de esquecer é o prefill inteiro do turno 2 com `reused_tokens=0`, não mais uma frase sobre "dois turnos na mesma janela". **O append sem reset não sumiu do mundo medido: quem mede append é o braço A do bloco 9.2**, cujo vereditão desde a mesma correção é **A × C** (cache vivo × frio cortado no mesmo ponto — igualdade exata de texto, sem tolerância; o `A × B` antigo, que nunca podia passar porque compara grafos de `llama_decode` diferentes, §12, ficou impresso como **informação**), e o `prefixo:` fechou **exit 0** 2× no Ornith e 1× no Granite (recorte real da rodada 3 validado no denso, `MEDICAO-19` §13.3). As limitações (ii) continuam de pé: o alvo 29.777 → < 12.000 e a **forma do laço** seguem sendo dívida da tela *Bancada*, não desta sonda.

### 9.4 Medir Flash-attention on/off e o tipo de KV (seção 1.3)

```powershell
& $LLAMA -m $PESO -ngl 99 -fa 0 -c 32768 -p "Repita o texto acima dez vezes." -n 128 --seed 42 2>&1; & $LLAMA -m $PESO -ngl 99 -fa 1 -c 32768 -p "Repita o texto acima dez vezes." -n 128 --seed 42 2>&1
```

**O que extrair:** pp e tg dos dois lados. **Número-alvo:** FA ligada **não pode ser pior**; o ganho esperado é de VRAM, não de velocidade — acompanhe o contador de GPU do Gerenciador de Tarefas nas duas corridas. **Referência:** o braço `-fa 0`. Se `-fa 1` for mais lento, você reproduziu os relatos discordantes de 2026 ("Unexpected massive performance drop with Vulkan Flash Attention") e a decisão correta é **deixar FA desligada nesta placa** — resultado válido e oposto ao que a seção 1.3 esperava. Depois repita com `-c 65536`: é nessa faixa que a degradação de TG em RDNA4 reportada em #24483 apareceria.

### 9.5 Medir spec-decode e o ponto em que para de valer (seção 3)

```powershell
& $LLAMA -m $PESO -ngl 99 -fa 1 -c 16384 --model-draft $DRAFT --draft 4 --draft-max 2 -p "Liste dez nomes de rios." -n 256 --seed 42 2>&1
```

**O que extrair:** tg com rascunho contra o tg do bloco 9.1. A métrica é uma só: **tokens aceitos por segundo** — nunca tokens propostos. **Varredura:** repita o bloco com `--draft-max` 2, 4 e 8; pare no primeiro valor em que o tg cair abaixo da referência. **Número-alvo:** ≥ +20% de tg; abaixo disso descarte, já que os relatos de 2026 apontam −11% a −24% em Metal e "extreme slowdown" em Vulkan com iGPU. **Referência:** tg do bloco 9.1, mesmo peso, mesma seed. Antes de gastar VRAM, confirme se o arquivo tem cabeça de decodificação: `llama_model_dflash_variant()` (`llama.h:680`) devolve DFLASH / DFLASH2 / DSPARK / LILICORR / NONE; se der NONE, o caminho DFlash deste build não se aplica a esse GGUF.

### 9.6 Medir coop-matrix e int8 no matmul (seções 1.1, 1.4)

```powershell
cargo run --release --manifest-path "$REPO\src-tauri\Cargo.toml" --bin engine-probe -- $PASTA $PESO 8192 64 "quant:"
```

**O que extrair:** o modo `quant:` audita o kernel de quantização no caminho real (`engine_probe.rs:57`) — é ali que coop-matrix e int8 apareceriam como diferença por camada. **Número-alvo:** não há alvo; há um **teste de existência**. Se o bloco 9.0 não listou nada de int8/coopmat **e** o cabeçalho não expõe campo correspondente, a seção 1.4 está fechada para `b12387` e a discussão passa a ser "subir revisão do vendor", com o custo que o `vendor/README.md` documenta (reconferir SHA256 e layout de struct). **Referência:** o mesmo modo com `$PASTA` apontando para uma pasta só de CPU mede quanto a placa entrega hoje — dois minutos de decisão.

### 9.7 Medir `--n-cpu-moe` / `--numa` (seções 1.5, 1.6)

```powershell
Get-CimInstance Win32_NumaNode | Select-Object NodeNumber, NumberOfCores, MemorySize
```

**O que extrair:** quantos nós NUMA a máquina expõe. **Número-alvo:** **1 nó** → `--numa` cai por medição própria, não por inferência de arquitetura, e a seção 1.6 se fecha sozinha. **Referência:** nenhuma, é fato da máquina. Para o MoE, o teste é condicional a peso MoE: se um dia o roteador escolher um, compare VRAM ocupada com e sem `moe_cache_size`/`moe_cache_cpu_share` (`llama.h:408-409`, `[EXPERIMENTAL]`) e **esteja pronto para TDR** — é a falha reportada na 9060 XT em FreeToken#122. Com `gemma-4-12b-it` denso, não há o que medir.

### 9.8 Medir o buscador de memória (seção 5)

```powershell
cargo test --manifest-path "$REPO\src-tauri\Cargo.toml" --lib memoria -- --nocapture
```

**O que extrair:** a parte que detém a partição IVF, o cache do vetor de consulta e a conta dos produtos internos (`src-tauri/src/ai/memoria.rs:605,1233,5367`). **Número-alvo:** consulta **< 10 ms** no corpus real e **< 200 ms** do abrir o app até a primeira resposta de `buscar_memoria`. **Referência:** os dois tempos medidos na tela (não no teste) — `t0` no boot, `t1` na primeira resposta. Se ambos já estiverem abaixo do alvo, **as seções 5.1, 5.2 e 5.4 morrem por medição própria** e o esforço vai todo para 2 e 6.1.

### 9.9 Medir bundle e carregamento (seção 6)

```powershell
Get-ChildItem "$REPO\dist\assets" | Sort-Object Length -Descending | Select-Object -First 8 Name, Length; Select-String -Path "$REPO\dist\index.html" -Pattern "modulepreload"
```

**O que extrair:** os números da seção 6 (hoje `react` 218.747, `index` 195.044, `markdown` 164.153, `css` 71.576 bytes) e a lista de preloads. **Número-alvo:** `index-*.js` **< 120 kB** depois de mover as tabelas de idioma para `import()` (itens 6.1 e 6.2). **Referência:** rodar o bloco antes de mexer e guardar a saída; a comparação é byte a byte do mesmo build. **Guarda de regressão (fecha o item 6.3):** se a palavra `markdown` aparecer nos `modulepreload`, o agrupamento quebrou e os 164 kB voltaram para o caminho inicial — é exatamente a falha que o comentário de `vite.config.ts` descreve.

**Resultado 2026-11-27 — 6.1, 6.2 e 6.3 medidos, não alegados.** As tabelas saíram do chunk de entrada: `src/lib/idiomas.ts` troca o `import.meta.glob(..., { eager: true })` por glob **não-eager** (cada JSON vira chunk assíncrono), `preparar()` em `src/main.tsx` carrega **só o idioma ativo + a `REFERENCIA`** antes de `createRoot().render()` (sem flash de chave crua, `traduzir` continua síncrono lendo do mapa populado) e o `IdiomaDialog` — já `lazy` — chama `carregarIdiomas()` (`Promise.all` sob demanda) quando abre. Escolhida a forma **(b)** (glob não-eager + `Promise.all`): **(a)** criaria um segundo registro `id → nome` versionado à parte de `locales/`, duplicando o dado que o `Catalogo` de `src-tauri/src/idiomas.rs:57-61` já tira da chave `idioma.nome` em cada JSON, contra a regra da casa "uma política, um lugar"; como não há teste JS que impeça esse registro de divergir dos arquivos, (b) é a opção honesta. Números literais do mesmo `npm run build`: `index-*.js` **195.10 → 77.73 kB** (gzip **62.66 → 22.47 kB**, corte de **−117.37 kB cru / −40.19 kB gzip**); chunks novos fora da entrada `pt-BR-*.js` **59.38 kB** (gzip 20.03) e `en-US-*.js` **57.25 kB** (gzip 20.12). Prova de que o corpo saiu: a string `"Fora da máquina"` aparece **0×** em `index-*.js` e só em `pt-BR-*.js`. Alvo `< 120 kB` cumprido. **Guarda de regressão (item 6.3) colocada no `package.json`**, no próprio script `build` (`... && vite build && node -e`): teto **TETO=160000 B** no `index-*.js` (~2× os 77.73 kB medidos e bem abaixo dos 195 kB que as tabelas embutidas davam — re-inline de qualquer uma das duas tabelas estoura o teto e o build falha com exit 1; verificado: com teto 50000 o build quebra). Teste de contrato escrito em `src/lib/idiomas.test.ts` (`existe(id)` para todo idioma, `resolver("pt")==="pt-BR"`, `traduzir` nunca devolve chave crua do ativo, sem rede); **não executado** porque a casa ainda não tem runner de front-end no `package.json` e a porta manda não inventar um — roda assim que um Vitest entrar (`@ts-nocheck` no topo mantém o `tsc` do build verde enquanto o runner não existe, e o arquivo não é alcançado pela entrada, logo não é empacotado).

### 9.10 Como obter a referência (repetição e descarte)

```powershell
1..3 | ForEach-Object { & $LLAMA -m $PESO -ngl 99 -fa 1 -c 32768 -p "Referencia." -n 128 --seed 42 }
```

**Regra do documento em uma linha:** **todo número que não sair de um bloco desta seção é ALEGADO**, e ALEGADO-OUTRA-PLACA (RX 7900 XTX, RX 9070 XT, Strix Halo, Metal, iGPU UMA) não vale como ganho esperado na RX 9060 XT em hipótese nenhuma. **Como apurar:** descarte a 1ª execução (aquecimento), mediane as outras duas e registre mínimo e máximo juntos; se a dispersão máxima−mínima passar de ~15%, a corrida está poluída (driver, temperatura, processo concorrente) e deve ser refeita antes de sustentar decisão. Anote ao lado a versão do driver AMD e a revisão do motor (`b12387`): os dois mudam o resultado.
