# ECO — a resposta travada para de gravar e de fixar (tarefa #45)

Frente aberta pelo pedido do dono de saber por que o chat passou a responder
`ROTAGRATIS4` e de que aquilo não pode ficar assim. A palavra **não é do
aplicativo**: ela está no histórico como pedido dele — `Responda apenas a palavra:
ROTAGRATIS`, e a mesma com `2` (`conversas/1a2680a47ee-0.json`, idx 392 e 394). O
defeito é outro, e é do aplicativo: depois desses dois pedidos, um pedido sem nada
de repetido nele recebeu `ROTAGRATIS3`, e o mesmo pedido reenviado recebeu
`ROTAGRATIS4`. O modelo parou de ler o pedido e continuou o padrão que o histórico
mostrava, incrementando um dígito — e o app **gravou** cada um desses ecos, que é o
que faz a conversa deixar de travar e passar a fixar.

O censo do que a frente escreveu: `ai/session.rs` são **2.950 linhas**, com a
guarda em `:446-481` (os dois números em `:465-466`, `prefixo_comum` em `:469`,
`eco` em `:474`, a regra em `:479`) e a fiação no laço do turno em `:1383-1391`.
Os três testes novos estão em `:2647`, `:2667` e `:2788`, com as asserções em
`:2653` e `:2833`. Duas chaves novas, uma por língua: `erros.respostaEco`
(`locales/pt-BR.json:1359` e `locales/en-US.json:1359`). A suíte depois da frente
é **1.417 passaram, 0 falharam, 34 ignorados** — mais três que antes. A árvore
fechada tem md5 `73891bf32d245cbed2a4da2955fbbbf9`.

## 1. O defeito, medido no histórico do dono

A conversa ativa (`1a2680a47ee-0`, 400 mensagens, 285.252 B) tem, na cauda, esta
seqüência — papel e comprimento, sem o corpo:

| idx | papel | comprimento | o que é |
| --- | --- | --- | --- |
| 392 | user | 41 | o pedido de dizer `ROTAGRATIS` |
| 393 | assistant | 10 | `ROTAGRATIS` — obediente, é o que foi pedido |
| 394 | user | 42 | o pedido de dizer `ROTAGRATIS2` |
| 395 | assistant | 11 | `ROTAGRATIS2` |
| 396 | user | 61 | **um pedido de trabalho**, sem nada de repetido nele |
| 397 | assistant | 11 | `ROTAGRATIS3` — o dígito aparece sem ninguém ter pedido |
| 398 | user | 61 | o mesmo pedido, reenviado |
| 399 | assistant | 11 | `ROTAGRATIS4` |

Antes dessa cauda o turno era saudável: nas 40 mensagens anteriores há laços de
ferramenta com respostas de 54 a 349 caracteres. O defeito não é o modelo não
saber trabalhar — é ele ter entrado num atrator de repetição, e o app ter
empurrado cada elo para dentro do histórico que volta a ele.

O que o app já tinha contra repetição é contra **chamada de ferramenta**:
`Repeticoes` (`session.rs:364-403`), `CHAMADAS_IGUAIS_TETO = 3` (`:329`), o
veredito em `veredito_da_rodada` (`:419`) e a frase `erros.lacoRepetido`. Nada
disso olha a resposta em prosa: ela ia direto para o histórico e para o disco.

## 2. O que não era

Três hipóteses foram conferidas contra o código antes de escrever qualquer linha.

1. **A penalidade de repetição não estava sendo aplicada.** Estava. O motor
   constrói `all_tokens` com o prompt inteiro (`engine.rs:867`) e aplica
   `apply_repeat_penalty` sobre a cauda de `repeat_last_n` tokens a cada passo
   (`engine.rs:930-936`); `amostragem()` manda `penalidade` → `repeat_penalty` e
   `janela_repeticao` → `repeat_last_n` (`geracao.rs:146-156`). Com 1,1 sobre 128
   tokens o atrator vence — é ajuste, não bug.
2. **A ponte descartava o parâmetro.** Não. `ponte.rs:753-771` mantém
   `repeat_penalty`, `repeat_last_n` e `seed` do dono da placa; o que um pedido de
   fora não regride é a amostragem (`:577-580`).
3. **A resposta era hardcoded.** Não. A palavra veio dos pedidos dele (idx 392 e
   394), e a semente é sorteada por turno quando `semente: 0` (`geracao.rs:158-166`)
   — por isso `ROTAGRATIS3` e `ROTAGRATIS4` não saíram idênticos.

## 3. A guarda

`session.rs:446-481`. A regra é uma só, em `:479`:

```rust
novo.max(tam) <= ECO_TETO && comum >= ECO_PREFIXO && comum * 4 >= novo.max(tam) * 3
```

com `ECO_TETO = 120` (`:465`) e `ECO_PREFIXO = 8` (`:466`). Um eco é a resposta
que a conversa já tem, com só alguns caracteres de diferença — o dígito que
incrementa, o ponto que sobra.

Os dois números foram **medidos**, não escolhidos. A amostragem é o próprio
histórico do dono: 400 mensagens, 91 respostas de assistente com texto,
**4.095 pares**. Com a regra acima ela dispara **6 vezes — e as seis são a cadeia
travada** (393↔395, 393↔397, 395↔397, 393↔399, 395↔399, 397↔399). Nos outros
4.089 pares ela não dispara uma vez.

A fração é contra o **maior** dos dois comprimentos, e isso foi também medição,
com um par que separa as duas variantes: `O arquivo foi criado` (20 caracteres)
contra `O arquivo foi criado em E:\teste` (31) têm prefixo comum 20. Contra o
menor comprimento, `20 × 4 = 80` against `20 × 3 = 60` — dispara, e acusaria de
eco uma resposta que só completou a anterior. Contra o maior, `80 >= 93` — não
dispara. A variante contra o menor dá os mesmos 6/0 no histórico do dono, então o
histórico sozinho não escolhe por ela; o par acima escolhe.

O teto de 120 caracteres é o que separa um eco de uma resposta longa que retoma o
assunto: `eco` devolve `false` para qualquer par cujo maior texto passe disso,
mesmo que os dois sejam idênticos.

## 4. Por que o veredito vem antes de gravar

A fiação está em `session.rs:1501-1509` — re-derivada em 2026-12-15, depois da
passagem que abriu cinco causas no `bail` de resposta vazia —, entre esse `bail` e
o `texto_historico`. Ela olha o histórico **da rodada** (`conversa`, clonado em
`:1238`), não o disco: o que trava é o que o modelo está lendo agora, e é de lá
que o eco tira exemplo.

```rust
let anteriores: Vec<String> = conversa
    .iter()
    .filter(|m| m.role == "assistant")
    .map(|m| m.content.trim().to_string())
    .filter(|t| !t.is_empty())
    .collect();
if eco(&text, &anteriores) {
    bail!(tr("erros.respostaEco", &[]));
}
```

Antes de qualquer linha entrar no histórico, pela mesma razão do veredito de
chamada repetida (`:426-427`): gravá-lo é dar ao turno seguinte um exemplo novo
do próprio laço. A frase (`locales/pt-BR.json:1359`) diz o que aconteceu e o que
fazer — conversa nova, ou temperatura nas Escalas — sem acusar o modelo de laço
de ferramenta, que não é o que houve.

## 5. Provas

### 5.1 Mutantes

| # | Mutante | Caiu | O que ele disse |
| --- | --- | --- | --- |
| M-P1 | `ECO_PREFIXO * 125` no lugar de `ECO_PREFIXO` (`session.rs:479`) | `a_cadeia_que_trava_o_modelo_e_um_eco` (`:2653`) **e** `o_turno_para_na_resposta_eco_e_nao_a_grava` (`:2833`) | `assertion failed: eco("ROTAGRATIS4", &anteriores)`; e `o turno tinha de parar no eco` |
| M-P2 | a fiação filtrando `role == "system"` no lugar de `"assistant"` (`:1385`) | só `o_turno_para_na_resposta_eco_e_nao_a_grava` (`:2833`) | `o turno tinha de parar no eco` — os dois unitários seguem verdes, porque eles chamam `eco` direto e não a fiação |

Os dois mutantes são substituições de uma linha, sem mudar a contagem de linhas:
os números da árvore mutante coincidem com os do puro nesta frente (ao contrário
de CASA, onde a deriva está marcada com ✱). A árvore foi revertida e o md5 de
`session.rs` conferido depois de cada mutante, contra a cópia guardada em
`/tmp/session-puro.rs`.

O terceiro teste, `o_limiar_separa_o_eco_da_resposta_que_so_completa_a_anterior`
(`:2667`), **sobreviveu aos dois mutantes de propósito**: ele defende o lado
negativo da regra e o teto, que nenhum dos dois mutantes toca.

### 5.2 Os três testes

- `a_cadeia_que_trava_o_modelo_e_um_eco` (`:2647`) — a cadeia real da §1: cada elo
  dispara, e sem nada anterior não há o que ecoar.
- `o_limiar_separa_o_eco_da_resposta_que_so_completa_a_anterior` (`:2667`) — o par
  que separa a fração contra o maior da fração contra o menor, e a resposta longa
  idêntica a si mesma que não é eco.
- `o_turno_para_na_resposta_eco_e_nao_a_grava` (`:2788`) — ponta a ponta com o
  `GeradorDeTeste` do módulo: o histórico já tem os dois ecos, o pedido é novo, o
  gerador devolve `ROTAGRATIS4`. O turno devolve erro com a frase
  `erros.respostaEco` **e o histórico continua com as cinco mensagens que já
  estavam lá** — o eco não é gravado. É este teste que prova a fiação, não só a
  regra.

### 5.3 Gates

Medidos nesta árvore, com o log lido e não o exit do wrapper:

- `cargo test --lib` → **1.417 passaram, 0 falharam, 34 ignorados**, 11,16 s.
  `grep -c "^warning"` no log → **0**. A primeira rodada desta frente imprimiu
  `Compiling aether v0.1.0` (22,42 s) e não `Checking` — a roda anterior tinha
  compilado o mutante, então ela recompilou o puro de verdade.
- `npm run build` → `✓ built in 955ms`, chunk de entrada **116.481 B** contra o
  teto de 160.000 B. Os catálogos de idioma foram para 96,91 kB (en-US) e
  100,03 kB (pt-BR), fora do bundle de entrada.
- `cargo build` → `Finished dev profile … in 1m 22s`, **0** avisos.
- Paridade de i18n: **1.756 chaves em cada língua**, zero de um lado só, zero
  placeholders divergentes, `erros.respostaEco` presente nas duas.

### 5.4 A janela

O aplicativo foi fechado, recompilado e reaberto com a correção: processo 40576,
janela `Aether` respondendo, e o WebView (42556, aberto às 12:51:41) com conexão
estabelecida com o Vite (node 41880, porta 5173) — ou seja, a tela que está aberta
é a que tem a guarda.

O executável em uso é o de 12:51:41 (`target/debug/aether.exe`, 76.702.208 B), que
é anterior à renomeação de um dos testes. A renomeação é `#[cfg(test)]`, então não
entra no binário — e isto foi medido, não suposto: `grep -c "erros.respostaEco"` no
exe devolve **1** e `grep -c "ROTAGRATIS"` devolve **0**. A chave da guarda está no
binário que está rodando; o nome do teste não está.

**Aleogado, não medido.** Ninguém viu a frase do eco aparecer na janela: a prova
dela é a de teste, e uma medição na tela exigiria digitar no aplicativo, o que não
se faz aqui — teclado sintético iria para o que estiver com o foco. O que está
provado é a regra (`:479`), a fiação (`:1389`) e a calibração sobre 4.095 pares do
histórico dele. Ver é o teste dele.

## 6. O que ficou de fora, e por quê

1. **A conversa contaminada continua contaminada.** Os quatro ecos (idx 393, 395,
   397, 399) estão no arquivo e voltam ao modelo. A guarda impede que a conversa
   piore — o próximo `ROTAGRATIS5` para o turno com a frase — mas não descontamina
   o que já está lá. Apagar parte do histórico dele não é decisão desta frente. O
   caminho que existe hoje é conversa nova, ou temperatura mais alta nas Escalas.
2. **Laço dentro da própria resposta não é coberto.** Um modelo que repete o mesmo
   trecho dentro de uma resposta longa não é eco de nada que a conversa já tem, e
   esta regra não o vê. É outro sintoma, não medido nesta frente.
3. **A calibração é de um histórico.** Os 4.095 pares são da conversa do dono nesta
   máquina. Outro modelo, outro idioma ou outro assunto podem pedir outro limiar;
   os dois números estão nomeados em `:465-466` para poderem ser revistos com a
   mesma conta.
4. **O pedido de trabalho dele continua sem resposta.** `no k perdeu efeito. e o
   menu do mobile, ainda nao resolveu…` recebeu `ROTAGRATIS3` em vez de trabalho.
   Isto é frente de editor de código, não desta.

## 7. O plano e o que falta

Estado lido da lista de trabalho, não de memória:

| # | Frente | Estado |
| --- | --- | --- |
| 29 | Congelamento: janela em tela cheia coberta por outra e ao voltar não responde | **em andamento**, sem código escrito nesta sessão |
| 34 | Editor: vigia do disco, diagnóstico inline e formatar ao salvar | não começou |
| 35 | Editor: paleta do IDE e preview de todo tipo de arquivo | não começou |
| 36 | Editor: IntelliSense por language server | não começou |
| 37 | Paleta do IDE: os comandos da tela na paleta | não começou |
| 38 | Preview de arquivo: imagem, md, csv, sqlite, pdf | não começou |
| 40–44 | A conversa ganha pasta própria (IDE segue, prompt diz, tela mostra) | **fechada** — dossiê em `CASA.md` |
| 45 | A resposta travada para de gravar e de fixar | **fechada** — este documento |

O que falta para a frente 45 estar fechada na tela dele: abrir o chat, pedir uma
palavra já dita na conversa e ver a frase do eco no lugar da resposta.