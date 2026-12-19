# CONC3 — A rodada que lê juntas, e o cache de fichas provado

Frente de 2026-11-27, dois assuntos do mesmo corpo: o laço de ferramentas deixou de
executar leitura em série, e o cache de fichas de alojamento ganhou a prova que
faltava. Nenhum dos dois tocou no motor: nada aqui foi medido na placa.

## 1. O que estava caro e por quê

`src-tauri/src/ai/session.rs` percorria as chamadas que o modelo pediu uma por vez. Um
turno que pede três leituras pagava a **soma** das três latências, e leitura não tem
dependência de leitura. A conta do laço não mudou: o que mudou é o muro entre o
primeiro e o último byte de uma rodada.

## 2. A forma do lote

- `lotes_de` (`ai/session.rs:1120`) recorta a rodada em `Lote::Serial(i)` e
  `Lote::Paralelo(indices)`. Corrida de uma chamada volta a ser serial — não há com
  quem se sobrepor, e o caminho dela é exatamente o de antes.
- `roda_uma` (`:1148`) é o que o laço já fazia, extraído: checa o `cancel` na entrada,
  cronometra, e devolve `Execucao` com `ok`, `texto`, `vista`, `ms` e `cancelada`. Um
  `Err` é resultado, não fim de turno.
- `roda_em_lote` (`:1179`) usa `std::thread::scope`, o que é a garantia de que o lote
  fecha com todas as threads mortas: sair daqui com uma thread solta seria escrever no
  histórico por fora do turno. Pânico de uma chamada vira resultado errado (`:1190-1200`)
  em vez de levar os cartões das irmãs que já terminaram.
- `run_turn` (`:1287`) passou a receber `somente_leitura: &HashSet<String>` (`:1294`) e o
  executor virou `impl Fn(&ToolCall) -> Result<ToolOutcome> + Sync` (`:1296`). O closure
  do chamador captura `Handle`, `&Arc<McpManager>` e `&CancellationToken` — os três
  `Sync`, e é isso que torna o `thread::scope` possível sem motor falso.

## 3. O que ficou de fora, lido no código

- **`Mutating` e `Destructive` seguem em série.** O modelo pôs as pedidas numa ordem, e
  "escreve X e depois lê X" é dependência real, não coincidência de lista.
- **`buscar_na_web` não entra no lote.** Ela se declara `ToolEffect::Rede`
  (`local/web.rs:320`, provado no teste
  `a_ferramenta_de_rede_tem_o_efeito_que_o_gate_nao_deixa_passar` (`local/mod.rs:695`), e o
  conjunto paralelo só aceita `ReadOnly` (`commands.rs:2322-2326`). O gate Ask suspende numa
  aprovação por vez
  (`mcp/execucao.rs`), então paralelizar rede seria perguntar fora de ordem.
- **Servidor de terceiros não entra.** `mcp/tool::classify_effect` dá teto `Mutating` a
  o que não é do laço interno: um servidor que se anuncia leitura não ganha lote.
- **Sem mutex único no caminho.** O cache global de `local/arquivos.rs:381` é tomado em
  blocos curtos e nunca através do `fs::read` (`:410-452`), que é o que faria a
  concorrência virar fila.

## 4. Ordem é contrato

`ToolCall` sai inteiro **antes** do lote, na ordem pedida (`ai/session.rs:1787-1795`);
`ToolResult` e o `push` no histórico saem **depois do join**, indexados pela corrida
(`:1811-1823`). Uma thread que termina antes não troca de lugar com a irmã. Lote
cancelado não entra no histórico nem por metade: as execuções são descartadas juntas
(`:1803-1810`), igual ao caminho serial. O `join` espera o corte do token, não o resto
do lote — o executor corta por dentro (`mcp/execucao.rs:558-584`). Isso **não** é
parada instantânea de um processo já começado; é o mesmo teto que a via serial sempre
teve, e dizemos aqui em vez de prometer o que não medimos.

## 5. Cache de fichas: as provas, uma por uma

`ficha_do_caminho` (`state.rs:989`) existe desde o lote de 2026-11-27 sem teste próprio.
A política de poda saiu para uma função pura — `poda` (`state.rs:200`) — para poder ser
medida com teto pequeno **sem mudar o teto de produção** (`TETO_DE_FICHAS = 128`):

| Teste | O que segura |
|---|---|
| `a_poda_corta_a_mais_velha_e_poupa_a_ultima_chegada` (`:1741`) | a vítima é o carimbo menor |
| `o_cache_de_fichas_para_no_teto_de_producao` (`:1801`) | 130 GGUFs reais param em 128 |
| `a_assinatura_manda_na_ficha_guardada` (`:1847`) | tamanho novo = ficha nova; arquivo sumido = `None` |
| `a_ficha_tocada_depois_e_a_que_sobrevive_a_poda` (`:1925`) | acerto repõe o carimbo |
| `o_cinto_do_ponto_de_escrita_...` (`:1975`) | a chave batida por `descartar_ficha` é a que o roteador lê |
| `o_acerto_na_cache_nao_reabre_o_peso` (`:2025`, `#[cfg(windows)]`) | com `share_mode(0)` o `fichar` é impossível e a ficha ainda volta |

Invalidação se prova mudando **tamanho**, nunca só conteúdo: `Assinatura` é
`(mtime, size)` e reescrita de mesmo tamanho dentro do tique do relógio devolve a mesma
assinatura — o número que `ai/catalog.rs` publica e que proíbe cache de cabeçalho em
`ai/cabecalho.rs`.

**Removido:** `descartar_fichas` (o cinto largo, "a raiz inteira mudou"). Não tinha
escritor — `models_root` é fixado uma vez em `lib.rs:85` e nenhum comando o troca. Um
`pub fn` que só teste chama é API que promete uma coisa que o app não faz. Os cintos que
valem são os de `descartar_ficha` nos dois pontos de escrita reais: após
`download::fetch` (`commands.rs:1324`) e após `download::remove_weights` (`commands.rs:1379`).

## 6. Latência: o que a fixture mede e o que ela não mede

Na fixture de `duas_leituras_da_mesma_rodada_se_sobpoem`, medidas em microssegundos
reais do `Instant` da corrida (nenhum `sleep`, entrada e saída registradas pela própria
fixture): lote de duas leituras **serial = 3017 µs**, **parede = 2026 µs**, com soma das
chamadas de 3282 µs — a sobreposição é o que separa soma de máximo. Três leituras
equivalentes pagariam ~4,9 ms contra ~1,7 ms. **Nenhum número aqui é de ferramenta
real**: o ganho em produção depende do que o modelo pedir, e nada ao vivo foi cronometado
nesta máquina.

## 7. As portas desta roda, como saíram

```
$ cargo test --lib        # src-tauri, depois de tudo acima
test result: ok. 843 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.84s
$ npm run build
✓ built in 186ms
chunk de entrada 77733 B <= teto 160000 B
```

Rodada três vezes seguidas sem um único vermelho.

**O parágrafo que havia aqui estava errado e foi substituído por medição.** Ele apontava
como candidatos das duas falhas de um `cargo test --lib ficha` os testes
`local::terminal::o_prazo_interrompe_o_comando_e_diz_que_interrompeu` e
`ai::cabecalho::o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo`, e fechava o caso como
"flake não explicado". Os dois são impossíveis naquela corrida: `cargo test --lib ficha -- --list`
devolveu **22** testes naquela lista — re-consultada nesta árvore em 2026-12-19 ela devolve **25**,
e os três que entraram são `bancos::motor::mongo::tests::sem_a_parada_a_mesma_ficha_reclama_o_cadastro`,
`conversas::testes::a_ficha_promete_ao_disco_as_chaves_que_a_tela_ler` e
`registro::tests::um_veredicto_que_esta_ficha_nao_reconhece_mais_e_reportado`, nenhum deles um dos
dois nomes citados — a substring `ficha` não
ocorre neles, então foram filtrados fora. (Os nomes do doc também estavam trocados: as
chaves reais levam o módulo `tests::`; `--exact` com o nome como ele foi escrito casa
**0** testes — `test result: ok. 0 passed; 855 filtered out`.)

O que se rodou aqui, nesta máquina, em 2026-11-27:

```
$ cargo test --lib ficha -- --list
22 tests, 0 benchmarks                       # os dois candidatos não estão nele

$ cargo test --lib ficha        # 20 corridas em série, uma a uma, lidas pela linha final
test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 833 filtered out   × 20
```

Vinte verde. Mas série em processo único **não é** a régua que acha este vermelho, e a
auditoria ativa dos 22 (cada teste lido junto da função que ele exercita) mostra por quê:

- **Puros — 9**: `ai::engine::tests::ficha_ilegivel_tambem_chega_a_tela`,
  `ai::router::tests::{candidato_sem_ficha_nao_afirma_que_cabe, sem_ficha_a_escolha_acontece_e_diz_que_nao_mediu}`,
  `ai::memoria::testes::a_nota_que_sai_da_pasta_sai_do_indice_e_da_ficha`,
  `ai::alojamento::testes::um_tipo_sem_conta_recusa_a_ficha_em_vez_de_pesar_meio_arquivo`,
  `bancos::motor::postgres::tests::{a_ficha_nao_leva_prazo_para_o_servidor, a_flag_de_tls_escolhe_o_modo_ssl_da_ficha, a_flag_nao_troca_o_que_a_ficha_aponta}`,
  `bancos::motor::mssql::tests::a_flag_nao_troca_o_endereco_da_ficha`. Apesar do nome,
  `a_ficha_nao_leva_prazo_para_o_servidor` (`bancos/motor/postgres.rs:779`) não abre socket nem
  lê relógio: confere que, sem prazo no cadastro, nenhuma `-c statement_timeout` entra na
  abertura. Quem escreve o prazo é `ficha_de` (`bancos/motor/postgres.rs:172`, a string na
  linha 191) com o número que o dono digitou — não há `const` de quinze segundos no motor.
- **Disco de fixture próprio — 13**: os dois de `ai::adaptadores::tests` que o filtro pega,
  os cinco de disco de `ai::alojamento::testes`, os quatro de `state::tests`,
  `ai::memoria::testes::a_ficha_da_conversa_volta_do_disco_com_a_prova` e
  `mcp::instalador::testes::a_ficha_diz_o_que_esta_em_disco_agora`. Todos escrevem a própria
  pasta temporária e a apagam no fim; **nenhum** dos 22 toca nos GGUFs reais de
  `%LOCALAPPDATA%\ai.aether.core\models`.
- **Wall-clock — 0**: nenhum dos 22 decide asserção por hora. As idades que
  `a_ficha_tocada_depois_e_a_que_sobrevive_a_poda` compara com `<` estrito são o contador
  monótono `FICHA_CARIMBO` (`state.rs:175`), não `SystemTime` — empate é impossível por
  construção. `a_assinatura_manda_na_ficha_guardada` usa `mtime`, mas muda o **tamanho** de
  propósito e asserção explícita de que a assinatura mudou (`"o fixture mudou de tamanho e a
  assinatura continuou igual: o teste não vale"`), que é o único modo de sobreviver ao tique
  cacheado de ~16 ms do NTFS.
- **Ambiente — 0**: nenhum dos 22 pede `LOCALAPPDATA`, `AETHER_CASA`, rede ou servidor de
  banco ouvindo. À época eram quatro os que pediam ambiente e estavam `#[ignore]`d e
  nomeados; hoje o crate tem 37 atributos `#[ignore]` — os mesmos três são
  (`ai/engine.rs:1318`, `ai/engine.rs:1332`, `bancos/motor/mssql.rs:991`), e 19 dos 37
  são os servidores vivos de `bancos/motor/vivo.rs`.
- **Pulo silencioso — 0 nos 22**: nenhum tem `return` sem falha. Os que leem disco asserem
  sobre o disco (`o_cache_de_fichas_para_no_teto_de_producao` exige `is_some()` em cada um
  dos 130 pesos; `a_ficha_recusa_geometria_que_estoura_a_conta` usa `expect_err`), então
  fixture ilegível é vermelho, não verde mudo. O vício existe no crate, mas **fora** do
  filtro: `ai::cabecalho::tests::o_peso_lido_no_disco_bate_com_o_tamanho_do_arquivo`
  (`ai/cabecalho.rs:1219`) sai com `return` quando `LOCALAPPDATA` não existe e faz `continue`
  em cada arquivo cujo tamanho não bate com o publicado. Rodada 10× aqui, verde 10×, e a
  própria linha que ele imprime diz o alcance: **4 de 60** specs conferidos. O verde dele é
  evidência sobre 4 arquivos — com `LOCALAPPDATA` ausente, seria verde sobre zero, sem dizer
  nada. Deixaria de pegar qualquer cabeçalho cujo `inicio_dos_dados + Σ fichas` não feche o
  tamanho nos outros 56.

**O vermelho tem mecanismo, e ele está dentro dos 22.** `pasta_de_teste` em
`ai/adaptadores.rs:527` — número de hoje, porque a correção acrescentou linhas acima dela —
montava a raiz como `temp/aether-adaptadores-<rotulo>` — **sem o
pid**, ao contrário de `raiz_de_teste` (`ai/compactacao.rs:312`, `state.rs:1652`) e de
`pasta_temporaria` (`mcp/instalador.rs:572`), que são por processo. Nove testes do módulo
compartilhavam onze dessas pastas (`ficha`, `dora-alora`, `sem-tipo`, `descobrir`,
`importar-origem`, `importar-destino`, `recusas`, `recusas-origem`, `itens`, `dora-montagem`,
`config`) e cada um as apagava no teardown — duas delas, `ficha` e `dora-alora`, estão entre
os 22 do filtro. Dentro de um processo os
rótulos já diferem, por isso a suíte nunca esbarra em si mesma; entre **dois** processos
rodando o mesmo filtro, o `remove_dir_all` de um deletava o fixture que o outro ainda ia
ler. A condição que faltava é essa sobreposição: não há registro de mais nada rodando
naquele minuto, mas a casa tinha outra rodada de testes/build na mesma máquina, e foram
precisos dois processos para o vermelho aparecer — vinte corridas soltas nunca o produziram.

Prova dos dois lados, mesmo protocolo — 40 pares de processos simultâneos, cada lado
rodando o filtro inteiro (80 processos × 22 testes):

```
# antes da correção (helper recriado tal como estava, rebuild, mesmo binário):
PAR 7  ... test result: FAILED. 20 passed; 2 failed; ... 833 filtered out
PAR 11 ... test result: FAILED. 21 passed; 1 failed; ... 833 filtered out
  ai::adaptadores::tests::ficha_le_o_que_o_arquivo_declara
    panicked at src\ai\adaptadores.rs:564:41 -> "não li C:\Users\dougl\AppData\Local\Temp\
    aether-adaptadores-ficha\papel.gguf: O sistema não pode encontrar o caminho ... (os error 3)"
    panicked at src\ai\adaptadores.rs:570:61 -> Os { code: 3, kind: NotFound }   # metadata().unwrap()
  ai::adaptadores::tests::a_ficha_ve_magnitude_e_invocacao_onde_o_arquivo_escreve_elas
    panicked at src\ai\adaptadores.rs:599:41 -> "não li ...\aether-adaptadores-dora-alora\
    especialista.gguf: ... (os error 2)"
# depois da correção: 80 processos, 0 vermelhos; e mais 20 corridas em série, 0 vermelhos.
```

Os números de linha acima são os do arquivo original; no binário do baseline, recriado com o
helper voltado tal como estava e onze linhas a mais no módulo, o log literal marca
`adaptadores.rs:575`, `:581` e `:610` — os mesmos três chamados.

Repare na forma: **duas falhas, as duas fora de `state.rs`, as duas em `ai::adaptadores`**
— o retrato exato do que foi registrado sem explicação. Um processo isolado nunca acerta a
janela; só o entrelaçamento de dois.

**Corrigido na causa**, sem afrouxar nada: `ai/adaptadores.rs:527-532` passou a raiz a
`aether-adaptadores-<pid>-<rotulo>`, com `remove_dir_all` na **entrada** (resíduo de corrida
abortada também não engana mais as contagens de `descobrir`), no padrão da casa; e o arquivo
solto de `importar_recusa_o_que_nao_e_adaptador_e_apagar_recusa_o_que_nao_e_nosso`
(`ai/adaptadores.rs:708`) era o mesmo perigo com nome fixo — agora `aether-adaptadores-<pid>-fora.gguf`.
Nenhum `sleep` foi acrescentado, nenhuma régua de tempo ou de tamanho foi tocada, nenhum
`#[ignore]` foi posto, nenhum erro foi engolido, nenhuma asserção saiu: os 22 continuam os
22 e os pontos que panicavam continuam asserindo a mesma coisa, só que contra uma pasta que
só o processo deles usa. Gate final, suíte inteira depois da correção:

```
$ cargo test --lib        # src-tauri, com ai/adaptadores.rs corrigido
test result: ok. 843 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 6.97s
```

Nenhum teste foi acrescentado nem retirado por aquela correção, então a régua dela continua
843 / 0 / 12. Re-rodado nesta árvore em 2026-12-19, o `cargo test --lib` fecha em
**1547 passed; 0 failed; 35 ignored** — os 304 a mais são de outros cantos do crate, e o filtro
`ficha` dele devolve os 25 nomes ditos acima.

O log daquela corrida de 2026-11-27 não existe mais, então a atribuição dos dois vermelhos
históricos a este mecanismo é **reconstrução com o mecanismo demonstrado**, não registro. O
que é registro é o resto: os dois nomes citados no doc não estavam no filtro, e o
compartilhamento de pasta sem pid existia e reproduz falhas com a forma das que foram
anotadas.

## 8. O que o chunk de entrada ganhou (mesma roda, outro arquivo)

Corte related: as duas tabelas de idioma saíram do bundle de entrada — o glob de
`src/lib/idiomas.ts` passou a não-eager, `preparar()` baixa só o idioma ativo e a
referência antes de `createRoot().render()` (`src/main.tsx`), e o resto chega quando o
`IdiomaDialog` abre (`carregarIdiomas`, memoizado por sessão). `index-*.js`:
**195,10 kB → 77,73 kB** crus, **62,66 → 22,47 kB** gzip. A prova de que saíram é
literal: a string `"Fora da máquina"` aparece 0× no chunk de entrada e só em
`pt-BR-*.js`. Os números, os tetos e o resto do plano de medição estão em
`docs/melhorias/TEC.md` §9.9.
