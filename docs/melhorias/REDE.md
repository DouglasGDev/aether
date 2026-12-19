# REDE — a porta de saída do catálogo (tarefa 118)

Frente da ferramenta de busca. Lado do Rust, os arquivos tocados são
`src-tauri/src/local/web.rs` (novo nesta frente; media 1561 linhas quando o
dossiê foi escrito e mede 2688 na árvore de 2026-12-01 — `wc -l src-tauri/src/local/web.rs`),
`src-tauri/src/local/mod.rs`, `src-tauri/src/permissions/mod.rs`, `src-tauri/src/lib.rs`,
`src-tauri/src/state.rs` — mais o braço único em `mcp/servidor.rs` que o `match`
exaustivo obrigou (abaixo) — e este doc. Nenhuma dependência nova desta frente:
as duas linhas que a rede usa já estavam no manifesto —
`reqwest = { version = "0.13", features = ["stream"] }` (`Cargo.toml:55`) e
`tokio` com `full` (`Cargo.toml:32`). O `git diff --stat src-tauri/Cargo.toml` da
árvore de 2026-12-01 **não** sai vazio, e os 8 acréscimos que ele mostra são a
feature `oracle-real` (`Cargo.toml:20-21`) que a frente de bancos abriu para os
testes que só medem com um servidor na rede — nenhum crate novo para a busca. O outro lado da
mesma chave — os 31 textos em `locales/*.json` (a lista do item 8) e os quatro arquivos em `src/` que
dão cara ao efeito novo — está listado no item 8 e é do agente da frente de tela,
não deste arquivo.

Uma exceção à lista de posse, forçada pelo compilador: `ToolEffect` é um enum
exaustivo e `mcp/servidor.rs:375-383` faz `match` nele, então a variante nova
precisou de um braço lá. O braço é `ToolEffect::Rede => {}` — nenhuma anotação
MCP é afirmada, porque `read_only_hint` mentiria justamente sobre o egresso.
Nenhuma outra linha desse arquivo foi tocada.

Nada foi aberto: nenhum app, nenhuma GUI. A busca ao vivo **não foi medida** — o
item 11 lista o que ficou de fora.

## 1. O efeito novo e como `evaluate` o recusa

`ToolEffect::Rede` (`permissions/mod.rs:24-30`) não é um degrau acima de
`Destructive`: é outro eixo. O que um `Destructive` faz no disco admite
arrependimento; o texto que sai pela rede já está do outro lado antes de o
cartão aparecer, e não tem volta. Por isso ele não se graduou com os três de
sempre e por isso `evaluate` (`permissions/mod.rs:41-94`) o trata à parte em
cada braço:

| modo | `ReadOnly` | `Mutating` | `Destructive` | **`Rede`** |
| --- | --- | --- | --- | --- |
| `Plan` | Allow | Deny | Deny | **Deny** (`:48-54`) |
| `Default` | Ask/Allow por grant | Ask/Allow | Ask, sem grant | **Ask, mesmo com grant** (`:76-81`) |
| `AutoAccept` | Allow | Allow | Ask | **Ask** (`:69`) |
| `Auto` | Allow | Allow | Allow | **Ask** (`:60-66`) |
| `FullAccess` | Allow | Allow | Allow | **Ask** (`:60-66`) |

Duas regras importam e as duas têm teste:

- Nenhum modo devolve `Allow` para `Rede`, nem com comando composto, nem com a
  confiança da sessão. A régua percorre os cinco modos × composto × concedido
  (`nenhum_modo_aprova_a_rede`, `permissions/mod.rs:590-605`), então um modo novo
  que alguém acrescentar à lista de `AgentMode` cai dentro do teste no dia em
  que nascer.
- No `Default` o `Rede` é conferido **antes** do `session_granted` (`:77-83`),
  junto com o `Destructive`: um grant não pode tornar o modo padrão menos seguro
  do que o `AutoAccept`, que já pergunta.
  `a_confianca_da_sessao_nao_compra_a_porta_de_saida` (`:356-376`) confere isso pelo
  `PermissionGate` real e ainda
  exige que o `Mutating` do mesmo conector continue `Allow` — sem essa segunda
  metade o teste não provaria que foi a rede que mudou a resposta.

O efeito viaja para a interface como texto: `serde(rename_all = "kebab-case")`
devolve `"rede"` (`o_efeito_da_rede_serdeja_como_a_palavra_rede`, `:379-386`).

## 2. A ferramenta e o seu esquema

Uma ferramenta só, no catálogo: `buscar_na_web` (`web.rs:80`, `FERRAMENTA`). O
esquema (`web::ferramenta`, `web.rs:307-322`) tem exatamente duas propriedades e
nenhuma delas é um endereço:

```json
{
  "type": "object",
  "properties": {
    "consultaRede": { "type": "string" },
    "maximoResultados": { "type": "integer", "minimum": 1, "maximum": 5 }
  },
  "required": ["consultaRede"],
  "additionalProperties": false
}
```

`a_ferramenta_declara_o_efeito_de_rede_e_nao_aceita_endereco` (`web.rs:2024`)
pinha o nome, o efeito `Rede`, as duas chaves na ordem, a ausência de `url` e de
`endereco`, `additionalProperties: false` e o teto 5. O teto também é aplicado no
código, não só declarado: `pedido.unwrap_or(MAX_RESULTADOS).clamp(1, MAX_RESULTADOS)` (`web.rs:962`).

## 3. Os dois hosts, e por que estes

A allowlist é uma constante do arquivo (`FORNECEDORES`, `web.rs:157-180`) e é de
pares (host, prefixo de caminho) — não de hosts. Não há chave, não há conta, não
há endpoint configurável por arquivo: `rede.json` tem uma chave só, porque uma
allowlist que o usuário edita deixa de ser allowlist.

- `html.duckduckgo.com` / `/html/` — a página pública de resultados. É o que
  existe sem chave: o Instant Answer API foi desligado e a API de busca séria do
  DuckDuckGo é paga. Endpoint não versionado: pode mudar de marcação e o parser
  devolver lista vazia — devolve vazio e diz no cartão, não inventa.
- `pt.wikipedia.org` / `/w/api.php` — a API de ação do MediaWiki, documentada,
  sem chave, JSON com `canonicalurl` no corpo. É o fornecedor que segura o
  resultado quando o outro trocar a marcação.

Os dois são terceiros e nada aqui verifica o que eles respondem; por isso o
cartão diz de onde os bytes vieram (item 7). `a_lista_de_hosts_e_a_que_o_codigo_usa`
(`web.rs:2030`) amarra a lista exibida no cartão à lista usada no código, e
`o_limite_do_pedido_e_o_teto_da_ferramenta` (`web.rs:1858`) confere que o limite
pedido vira `gsrlimit` no pedido.

## 4. O validador: cada regra, o teste que a pinça

`validar` (`web.rs:464-505`) roda antes de qualquer soquete, e `montar`
(`web.rs:595`) a chama sobre a URL que o próprio arquivo
construiu (`validar(&url)?`, `web.rs:626`) — o modelo não
escolhe para onde ir, escolhe só o que procurar.

| regra | recusa | teste | mutação que provou o vermelho |
| --- | --- | --- | --- |
| só `https` | `Motivo::Esquema` | `um_esquema_que_nao_e_https_nao_sai` | aceitar `http` no `if` do esquema |
| host inteiro, sem sufixo mentiroso | `Motivo::Host` | `um_host_fora_da_lista_nao_sai` | trocar `f.host == normal` por `normal.contains(f.host)` |
| endereço literal proibido | `Motivo::Endereco` | `um_endereco_literal_proibido_nao_sai` | desligar o `&& endereco_proibido(literal)` |
| faixas: 127/8, 169.254/16, 10/8, 172.16/12, 192.168/16, 100.64/10, 198.18/15, 192.0.0/23, 192.0.2/24, 240/4, `::1`, `fc00::/7`, `fe80::/10`, `2001:db8::/32`, `::/96`, IPv4 mapeado em IPv6 | — | `as_faixas_proibidas_sao_as_faixas_de_casa` | tirar `v4.is_link_local()` (169.254.169.254 passou) |
| host da lista **com o caminho do endpoint** | `Motivo::Caminho` | `a_lista_e_de_pares_host_e_caminho` | `starts_with(fornecedor.prefixo)` → `starts_with("")` |
| credencial na URL, porta ≠ 443 | `Motivo::Usuario`, `Motivo::Porta` | `credencial_e_porta_na_url_sao_recusadas` | folgar as duas conferências de userinfo |
| `localhost` e `*.localhost` | `Motivo::Endereco` | `um_endereco_literal_proibido_nao_sai` | idem à linha do endereço literal |
| pulo para fora da lista ou para outro esquema | `Motivo::Pulo`/`Host`/`Esquema` | `um_pulo_para_fora_da_lista_e_recusado_antes_de_conectar`, `o_pulo_nunca_reinventa_a_lista` | tirar o `validar(&novo)?` de `proximo_pulo` |
| a cadeia para em 2 pulos **mesmo com destino bom** | `Motivo::Pulo` | `a_cadeia_para_no_segundo_pulo_mesmo_com_destino_bom` | desligar o `if pulos >= MAX_PULOS` |
| a consulta nunca abre rota | — | `a_consulta_nao_abre_rota` | montar a query por concatenação crua, sem o codificador |
| o nome conferido é o nome conectado | `Motivo::SemEndereco` | `um_nome_que_s6_resolve_em_endereco_proibido_e_recusado` | tirar o filtro de `escolher_enderecos` |

Escolha defendível, e ela está no doc-comment de `validar` (`web.rs:465-469`): o
cliente roda com `redirect::Policy::none()` (`web.rs:1217`) e **este laço** segue
cada pulo, conferindo antes de conectar; e a resolução é feita à mão
(`enderecos_usaveis`, `web.rs:519`) e amarrada ao cliente com
`resolve_to_addrs` (`web.rs:1232`). Conferir só o nome deixaria um `/etc/hosts`
hostil apontar `pt.wikipedia.org` para `127.0.0.1`; conferir só o endereço
deixaria o resolvedor responder outra coisa na hora da conexão. As duas metades
juntas fecham o vão do rebinding.

## 5. O teto, os prazos e o corpo

- `LIMITE_CORPO = 512 * 1024` (`web.rs:87`). O `Content-Length` é conferido, mas
  quem manda é o `Medidor` (`web.rs:561-582`), que conta peça a peça e recusa a
  resposta **inteira** ao passar do teto: HTML cortado no meio produziria um
  resultado pela metade, e resultado pela metade apresentado como resultado é a
  ferramenta mentindo duas vezes. Prova:
  `o_corpo_para_no_teto_e_nao_devolve_pela_metade` (`web.rs:1868`; mutação:
  `> self.teto` → `> self.teto * 2`).
- `PRAZO_PEDIDO = 8 s`, `PRAZO_CONEXAO = 4 s`, `PRAZO_GERAL = 15 s`
  (`web.rs:91-97`). O de parede é **menor** que a soma dos prazos por requisição
  de propósito: `os_prazos_declarados_sao_menores_que_a_soma_dos_pulos` (mutação:
  15 → 30 s) confere `PRAZO_GERAL < PRAZO_PEDIDO * (MAX_PULOS + 1)`, que é o que
  impede um host que silencia em cada pulo de somar oito segundos três vezes.
- `MAX_RESULTADOS = 5`, `MAX_PULOS = 2`.

## 6. `rede.json`: ativa por padrão, falha fechada ao quebrar

O struct é uma chave só (`Rede { ativa }`, `web.rs:190-194`) e o arquivo vive no
mesmo diretório de `pastas.json` (`lib.rs:49`), de `geracao.json` (`lib.rs:91`) e de
`adaptadores.json`: o `adaptadores_path` nasce em `lib.rs:92` e o `rede_path`, em `lib.rs:73-74`, na
mesma folha. `de()` (`web.rs:203`) lê;
`gravar()` (`web.rs:220`) escreve em `.json.tmp` e troca no fim, a política de
todos os outros arquivos do aplicativo.

- Arquivo ausente ou sem a chave `ativa` → `ativa: true`. É a capacidade web
  inicial, sem exigir que a pessoa abra as configurações. `{"ativa": false}`
  continua sendo a escolha explícita para desligá-la. Arquivo ilegível → `false`
  **com aviso no stderr**, sem converter corrupção em permissão. Provas:
  `sem_arquivo_a_rede_fica_ativa_por_padrao` (`web.rs:1969`),
  `um_rede_json_quebrado_devolve_desligado_e_o_motivo` (`:1969`),
  `a_escolha_do_arquivo_e_a_escolha_da_ferramenta` (`:1999`),
  `ligar_e_desligar_fica_no_disco` (`:1982`, que também confere que o `.tmp` não
  sobra).
- `carregar` roda uma vez na abertura (`lib.rs:44-45`), antes de
  `manager.connect(local::CONECTOR)`, porque é a escolha que decide se a
  ferramenta entra no catálogo que o gerente publica. O caminho fica no estado
  (`state.rs:63-68`) para a tela que um dia liga o botão escrever no mesmo
  arquivo que o catálogo leu.
- Três travas independentes: o arquivo, o catálogo (`catalogo()` →
  `catalogo_com_rede`, `local/mod.rs:117`) e a execução (`buscar_com` cai em
  `buscar_na`, que recusa antes de ler argumento — chamada em `web.rs:941`, a recusa nas `:958-960`).
  `a_rede_explicitamente_desligada_recusa_a_ferramenta` (`web.rs:2055`) e
  `chamar_a_rede_pelo_nome_com_a_porta_desligada_devolve_a_recusa`
  (`local/mod.rs:529`) conferem as duas últimas;
  `a_rede_ligada_e_a_unica_ferramenta_que_entre_e_saia_do_catalogo`
  (`local/mod.rs:481`) confere 24 → 26 e que a diferença são as duas ferramentas
  web.

## 7. O cartão diz de onde os bytes vieram

`saida()` (`web.rs:1564-1616`) abre a vista com a linha de proveniência
(`rede.origem` / `rede.foraDaMaquina` + a lista real de hosts, `linha_proveniencia` em
`web.rs:1621`) e o texto que o modelo recebe abre com `rede.aviso` (`web.rs:1570`,
aplicado em `web.rs:1593`). Cada linha do resultado carrega
o host junto do título. Um nome de host velho no cartão é impossível: a linha é
montada de `hosts_permitidos()`.

## 8. As trinta e uma chaves publicadas da porta de saída

`CONTRIBUTING.md:42-45` exige paridade, e `idiomas.rs:385` (`chaves_pedidas`) varre o fonte atrás de
`tr("literal")`, e o teste `toda_chave_pedida_pelo_codigo_existe_em_todo_idioma`
(`idiomas.rs:250`) cobra texto em todo idioma. Toda frase visível desta frente sai
por `frase()` / `erro()` (`web.rs:247-255`), que montam a chave em tempo de
execução — a mesma saída que `campo()` e `ferramenta()` já usam para famílias
compostas — e as trinta e uma chaves abaixo foram publicadas nas duas pastas na mesma
roda em que o texto foi escrito. A tabela é o espelho do catálogo, não um dossiê
do que falta: `local/web.rs` tem a lista em `CHAVES` (`web.rs:2073`) e o teste
`toda_chave_de_rede_tem_texto_em_todo_idioma` (`web.rs:2116`) roda e confere,
chave por chave, que `idiomas::tem_texto` responde verdadeiro nos dois idiomas.
Uma chave montada por `format!` cai fora da varredura de `idiomas.rs:385`, então
`CHAVES` é o único censo que existe para esta família — e o teste é o que impede
o censo de ficar velho. A guarda anterior, que proibia chave literal no fonte,
foi retirada de propósito: publicada a tabela, uma chave literal é um pedido que
o varredor do catálogo já resolve, não um defeito.

`rede.*` (colunas: chave · pt-BR · en-US; placeholders iguais nos dois, como
cobra `idiomas.rs:188`):

| chave | pt-BR | en-US |
| --- | --- | --- |
| `rede.aviso` | Resultado obtido fora desta máquina, em servidor de terceiros. Nada aqui foi verificado localmente. | Result obtained outside this machine, from a third-party server. Nothing here was verified locally. |
| `rede.consulta` | Consulta enviada | Query sent |
| `rede.origem` | Origem dos bytes | Where the bytes came from |
| `rede.foraDaMaquina` | Fora da máquina | Outside this machine |
| `rede.vazio` | Nenhum resultado chegou | No result arrived |
| `rede.falha` | O fornecedor {fornecedor} não respondeu | Provider {fornecedor} did not answer |
| `rede.cache` | Consulta repetida: nada saiu da máquina agora, os resultados são do cache desta sessão | Repeated query: these results left this machine earlier, no request was made now |
| `rede.motivo.esquema` | Esquema recusado: só https sai desta máquina | Scheme refused: only https leaves this machine |
| `rede.motivo.host` | Host fora da lista permitida | Host outside the allowlist |
| `rede.motivo.porta` | Porta diferente de 443 | Port other than 443 |
| `rede.motivo.caminho` | Caminho fora do endpoint declarado para este host | Path outside the endpoint declared for this host |
| `rede.motivo.usuario` | Credencial na URL | Credential in the url |
| `rede.motivo.endereco` | Endereço de retorno, privado ou link-local | Loopback, private or link-local address |
| `rede.motivo.pulo` | Redirecionamento fora da lista, ou pulos demais | Redirect outside the allowlist, or too many hops |
| `rede.motivo.corpo` | Corpo acima de 512 KiB | Body above 512 KiB |
| `rede.motivo.prazo` | Prazo esgotado | Deadline exceeded |
| `rede.motivo.semEndereco` | O nome não resolveu em endereço público | The name did not resolve to a public address |
| `erros.redeDesligada` | A busca na web está desligada: ligue em Configurações › Rede | Web search is off: turn it on in Settings › Network |
| `erros.redeMotor` | Não foi possível abrir o motor de rede | Could not open the network engine |
| `erros.redeTodosFalharam` | Nenhum fornecedor respondeu: {detalhe} | No provider answered: {detalhe} |
| `erros.redeResposta` | O servidor respondeu com erro {codigo} | The server replied with error {codigo} |
| `erros.redeSemDestino` | Resposta {codigo} sem endereço para onde ir | Response {codigo} with no place to go |
| `erros.redeFalhou` | O pedido falhou: {detalhe} | The request failed: {detalhe} |
| `erros.redeArquivoQuebrado` | rede.json ilegível; a rede ficou desligada | rede.json unreadable; the network stayed off |
| `erros.redeGravar` | Não foi possível gravar rede.json: {detalhe} | Could not write rede.json: {detalhe} |
| `ferramentas.buscarNaWeb.titulo` | Pesquisar na internet | Search the web |
| `ferramentas.buscarNaWeb.descricao` | Procura em html.duckduckgo.com e pt.wikipedia.org e devolve título, endereço e resumo. Só existe com a rede ligada em rede.json, e cada saída pede aprovação da pessoa. O texto da consulta é o único dado que sai da máquina. | Searches html.duckduckgo.com and pt.wikipedia.org and returns title, url and snippet. It exists only when the network is on in rede.json, and every call needs the user's approval. The query text is the only data that leaves the machine. |
| `argumentos.consultaRede` | Consulta | Query |
| `argumentos.consultaRedeDescricao` | O texto a procurar. Ele entra como valor de um parâmetro de uma URL fixa: endereço, host e caminho não são escolha do modelo. | The text to look for. It goes in as the value of one parameter of a fixed url: address, host and path are not the model's choices. |
| `argumentos.maximoResultados` | Máximo de resultados | Maximum results |
| `argumentos.maximoResultadosDescricao` | Entre 1 e 5; mais que isto o código corta. | Between 1 and 5; the code cuts anything above that. |

Trinta e uma chaves — e a tabela esteve velha em uma: a conferência desta roda
pareou linha por linha com `CHAVES` (`web.rs:2073-2105`) e achou `rede.cache` no
censo do fonte sem linha no dossiê. Uma a mais, do lado da tela, e ela também está publicada:
`efeito.saiDaMaquina` · "Sai da máquina" · "Leaves the machine". A tela conhecia
três efeitos; hoje `src/lib/types.ts:49` declara `ToolEffect = "read-only" |
"mutating" | "destructive" | "rede"`, `src/lib/display.ts:28-39` aponta
`EFFECT_KEY.rede` para essa chave e `EFFECT_ICON.rede` para o globo, e
`src/components/GrafoNeural.tsx:371` dá ao fio a cor `--egress` (`src/styles.css:14`,
com `.lig-fio--rede` em `:3566` e `.lig-porta--rede` em `:3888`) em vez de deixá-lo
cair no cinza de pasta. Sem o membro novo o cartão chegava com
rótulo vazio; o `npm run build` desta roda é verde com ele.

## 9. As mutações, e o vermelho com nome

Na roda desta frente corriam trinta e quatro testes, contados na saída da suíte
inteira:
**28** em `local::web::testes` (`grep -c '^test local::web::.* \.\.\. ok$'` sobre o
log verde fecha 28, nenhum ignorado); na árvore de 2026-12-01 o mesmo corte fecha
**51** — `cargo test --lib local::web` → `51 passed; 0 failed; 0 ignored`, porque os
itens 12 e 13 cresceram o módulo sem tocar nestes números.
**3** novos em `permissions::tests`
(`nenhum_modo_aprova_a_rede`, `a_confianca_da_sessao_nao_compra_a_porta_de_saida`,
`o_efeito_da_rede_serdeja_como_a_palavra_rede`) e **3** novos em `local::tests`
(`a_rede_ligada_e_a_unica_ferramenta_que_entre_e_saia_do_catalogo`,
`a_ferramenta_de_rede_tem_o_efeito_que_o_gate_nao_deixa_passar`,
`chamar_a_rede_pelo_nome_com_a_porta_desligada_devolve_a_recusa`), mais três testes
existentes estendidos com uma asserção de `Rede` cada
(`plan_mode_is_read_only`, `auto_and_full_access_bypass_prompts`,
`auto_accept_still_asks_for_destructive`). Eles foram quebrados em dois lotes com
todas as mutações ativas de uma vez, e cada mutação tem o seu nome:

| mutação | vermelho nomeado |
| --- | --- |
| esquema aceita `http` | `um_esquema_que_nao_e_https_nao_sai` |
| host por `contains` | `um_host_fora_da_lista_nao_sai` |
| endereço literal sem conferência de faixa | `um_endereco_literal_proibido_nao_sai` |
| sem `is_link_local` | `as_faixas_proibidas_sao_as_faixas_de_casa` |
| caminho sem o prefixo do endpoint | `a_lista_e_de_pares_host_e_caminho` |
| userinfo folgada | `credencial_e_porta_na_url_sao_recusadas` |
| pulo sem `validar` | `um_pulo_para_fora_da_lista_e_recusado_antes_de_conectar`, `o_pulo_nunca_reinventa_a_lista` |
| contador de pulos desligado | `a_cadeia_para_no_segundo_pulo_mesmo_com_destino_bom` |
| query montada por concatenação crua | `a_consulta_nao_abre_rota` |
| `gsrlimit` fixo no teto | `o_limite_do_pedido_e_o_teto_da_ferramenta` |
| teto do corpo ×2 | `o_corpo_para_no_teto_e_nao_devolve_pela_metade` |
| `uddg` sem filtro de esquema | `o_involucro_javascript_nao_vira_link` |
| página sem `canonicalurl` aceita | `o_json_do_mediawiki_vem_na_ordem_que_o_servidor_disse` |
| JSON inválido devolve item inventado | `um_corpo_que_nao_e_o_esperado_devolve_nada_em_vez_de_inventar` |
| `&amp;` não desescapado | `as_entidades_de_um_servidor_sao_texto` |
| `texto_limpo` começando dentro de etiqueta | `as_etiquetas_do_servidor_nao_chegam_ao_modelo` |
| snippet sempareado | `o_html_do_duckduckgo_vira_titulo_endereco_e_resumo` |
| filtro de endereço resolvido removido | `um_nome_que_s6_resolve_em_endereco_proibido_e_recusado` |
| arquivo ausente ativa a rede | `sem_arquivo_a_rede_fica_ativa_por_padrao` |
| `rede.json` quebrado sem aviso | `um_rede_json_quebrado_devolve_desligado_e_o_motivo` |
| gravar sem o `rename` | `ligar_e_desligar_fica_no_disco` |
| chave serde trocada | `a_escolha_do_arquivo_e_a_escolha_da_ferramenta` |
| porta de execução explicitamente desligada | `a_rede_explicitamente_desligada_recusa_a_ferramenta` |
| efeito `ReadOnly` na ferramenta | `a_ferramenta_declara_o_efeito_de_rede_e_nao_aceita_endereco`, `a_ferramenta_de_rede_tem_o_efeito_que_o_gate_nao_deixa_passar` |
| `hosts_permitidos` pela metade | `a_lista_de_hosts_e_a_que_o_codigo_usa` |
| `PRAZO_GERAL = 30 s` | `os_prazos_declarados_sao_menores_que_a_soma_dos_pulos` |
| catálogo sempre com a rede | `o_catalogo_cobre_arquivos_memoria_base_resultados_terminal_e_sistema`, `a_rede_ligada_e_a_unica_ferramenta_que_entre_e_saia_do_catalogo` |
| despacho sem o braço `buscar_na_web` | `chamar_a_rede_pelo_nome_com_a_porta_desligada_devolve_a_recusa` |
| `Plan` liberando a rede | `plan_mode_is_read_only` |
| `Auto`/`FullAccess` liberando a rede | `auto_and_full_access_bypass_prompts`, `nenhum_modo_aprova_a_rede` |
| `AutoAccept` liberando a rede | `auto_accept_still_asks_for_destructive` |
| `Default` deixando o grant comprar a rede | `a_confianca_da_sessao_nao_compra_a_porta_de_saida` |
| `#[serde(rename = "network")]` em `Rede` | `o_efeito_da_rede_serdeja_como_a_palavra_rede` |
| `tr("rede.inexistente")` escrito no fonte | `idiomas::tests::toda_chave_pedida_pelo_codigo_existe_em_todo_idioma` |

O último par não foi uma mutação artificial: ele aconteceu de verdade durante a
frente, quando dois comentários deste arquivo continham a forma `tr("literal")`
e o varredor de `idiomas.rs:385` (`chaves_pedidas`) os leu como pedido de chave. A prova de que a
paridade alcança esta frente está no vermelho que ela já causou. Com a tabela
publicada, a guarda que existia para segurar a chave até o catálogo chegar foi
retirada — e o que a substitui é mais forte, não menos: o varredor do catálogo
continua cobrando toda chave literal, só que agora ele tem texto para cobrar.

A cobrança foi re-medida nesta roda, com a chave escrita de propósito dentro de
`linha_proveniencia` (`web.rs:1621`, ali mesmo onde o §7 aponta) — uma função de produção, não um teste:

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib idiomas
test idiomas::tests::toda_chave_pedida_pelo_codigo_existe_em_todo_idioma ... FAILED
thread 'idiomas::tests::toda_chave_pedida_pelo_codigo_existe_em_todo_idioma' (30928) panicked at src\idiomas.rs:277:9:
chaves pedidas pelo código sem texto em algum idioma:
C:\Aether AI\src-tauri\src\local\web.rs → rede.inexistente

test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 685 filtered out; finished in 0.02s
```

O vermelho nomeia o arquivo e a chave, e a própria linha de resultado fecha o
censo por outro caminho: 11 + 1 + 685 = 697 casos anunciados, o número do item
11, obtido sem contar linhas. A injeção foi retirada antes das três portas
verdes, e nada dela sobrou no fonte.

Todos os parsedores foram conferidos contra corpo congelado — o `FIXTURE_DDG` de `web.rs:1636` e
o `FIXTURE_WIKIPEDIA` de `web.rs:1655` são `const &str` no módulo de teste,
com o involucro `l/?uddg=`, o `<b>` em volta do termo, a entidade escapada, o
`javascript:` no `uddg` e as páginas da Wikipédia fora de ordem de propósito.

## 10. O que NÃO foi medido

- **A busca ao vivo.** Nenhuma requisição real foi feita: nada mede latência, HTTP
  429 do DuckDuckGo, mudança de marcação, `Content-Length` mentiroso nem o que o
  MediaWiki devolve hoje. O que está provado é o parsedor contra corpo
  congelado e o validador contra URL — o transporte em si não foi exercido.
- **O `resolve_to_addrs` em produção.** A pinça de endereço é exercitada por
  `escolher_enderecos` (pura) e pelo validador; o efeito da amarração no cliente
  `reqwest` depende de DNS real e não foi medida.
- **Nenhuma tela aberta.** O app continua fechado por ordem do mantenedor. O
  interruptor que faltava chegou na roda de 2026-11-27 (§13): `rede_estado` e
  `rede_ajustar` gravam no mesmo `rede.json` que `web::carregar` lê na abertura, e
  a folha `Rede` abre do menu. O que continua sem prova é o pixel: nenhuma janela
  foi aberta para ver o cartão com o globo nem o botão apertado, e `npm run build`
  verde prova que o catálogo TypeScript fecha, não que a tela existe.
- **O `mcp/servidor.rs` anunciado.** O braço novo existe porque o `match` é
  exaustivo; o que um cliente MCP vê de um efeito sem hint não foi medido.

## 11. As portas de corrida

Rodadas depois da última edição de fonte desta frente — um comentário em
`web.rs:201-203` que dizia o contrário do §8 —, com a saída tal qual ela saiu. O
`cargo check` não precisou de `touch`: a própria edição do arquivo forçou a
re-leitura do alvo, e as corridas de mutação provam que o compilador imprime as
advertências quando existem (uma delas imprimiu `warning: unused variable:
maximo`). No item 12 está o que falhou nas janelas em que o vizinho recompilava.

```text
$ cd "C:/Aether AI/src-tauri" && cargo test --lib
test local::tests::a_rede_ligada_e_a_unica_ferramenta_que_entre_e_saia_do_catalogo ... ok
test local::web::testes::um_host_fora_da_lista_nao_sai ... ok
test permissions::tests::o_efeito_da_rede_serdeja_como_a_palavra_rede ... ok

test result: ok. 685 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.36s

$ cd "C:/Aether AI/src-tauri" && cargo check --all-targets
    Checking aether v0.1.0 (C:\Aether AI\src-tauri)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.59s

$ cd "C:/Aether AI" && npm run build
✓ 307 modules transformed.
✓ built in 171ms
```

Zero advertência nas três portas — `grep -c warning` sobre o log do `check`
devolve `0`. As linhas são o fim da saída, não a suíte inteira. A contagem, com
os dois comandos que a reproduzem no log:

```text
$ grep -cE '^test .* \.\.\. ok$' scratch/gates-test3.log
685
$ grep -cE '^test .* \.\.\. (ok|FAILED|ignored)' scratch/gates-test3.log
697
```

Seiscentas e noventa e sete casos anunciados — 685 verdes, 12 ignorados. Os doze,
nomes conferidos no mesmo log (o arquivo fica em `scratch/`, fora do repositório;
o que viaja é o comando, e cada bloco acima é a saída literal): 4 de `ai::download` (baixam do HuggingFace), 2 de
`ai::engine` (modelo real em disco; DLLs vendorizadas e placa), 4 de `bancos::motor`
(postgres, mssql, mongo e oracle com servidor verdadeiro), 1 de `runtime` (46 MB dos
releases oficiais) e 1 de `voz::testes` (Kokoro falando e Whisper ouvindo). Um `grep -c
"^test "` devolve 698, não 697: a linha `test result:` também começa com `test `, e
contar linhas por prefixo não é contar casos.

Referência: a linha de base citada na tarefa é 617 passed / 0 failed / 11 ignored,
e a corrida desta frente fechou **671 / 0 / 12** na janela em que ela terminou. O
`685` publicado acima é a árvore no commit, depois das frentes de CPU
(`ai::ggml::ffi::testes`, +2) e de leitura de bancos (`bancos/**`), que também
acrescentaram testes na mesma janela. O que esta frente prova continua sendo o
recorte dela: 34 casos, todos verdes, e o vermelho nomeado de cada mutação do §9.

## 12. O que cruzou a janela desta frente

- `src/bin/engine_probe.rs` — chegou a falhar desta frente com
  `error[E0308]: mismatched types` (`let Some([t, l, f]) = campo.as_slice()`
  sobre `&[&str]`), o que barrava `cargo check --all-targets`. Na janela em que o
  arquivo era de outro trabalho o defeito foi registrado, não tocado. O arquivo é
  agora desta sessão: a forma de quatro campos (`threads,threads_lote,lote,fa`)
  foi escrita aqui, e o braço `prefixo:` deixou de inferir que era ggml — ele lê
  `engine.usa_ggml()` e sai com código 2 dizendo que o candle prefila inteiro, em
  vez de medir o recorte de cache sobre um motor que não o tem.
- `src-tauri/src/bancos/**` — em duas janelas desta frente a suíte fallou com
  `bancos::motor::sqlite::tests::o_filtro_vai_na_mesma_viagem_com_o_valor_ligado`
  e `o_nulo_do_filtro_e_is_null_na_mesma_viagem`, e o lib não compilou com
  `cannot find value AGENDADORES_NASCIDOS` e com `unresolved import
  super::prazo_de_espera` (`bancos/motor/postgres.rs`). Nada disso foi corrigido
  por esta frente enquanto o vizinho escrevia; o trabalho de leitura passou para
  as mãos do maintainer depois, e o que ele prova está em
  `docs/melhorias/BANCOS.md`.

## 13. A roda de 2026-11-27: juntas, ranqueadas, com memória e com botão

Roda nova sobre a mesma porta, escrita pelo maintenedor depois de `8f5d4ab`. O
que mudou, com o arquivo lido:

- **As fontes correm juntas.** `coletar_em_paralelo` (`local/web.rs:884`) com
  `TETO_SIMULTANEOS = 4` (`:113`) e `PRAZO_FONTE = 12 s` por fonte (`:105`): a
  latência de uma busca deixa de ser a soma das latências, e uma fonte muda não
  segura as outras. Os três casos têm nome: `as_fontes_rodam_juntas_e_cada_uma_tem_o_prazo_dele`,
  `uma_fonte_sem_prazo_nao_segura_as_outras`, `uma_fonte_sem_endereco_nao_apaga_a_outra`.
- **A ordem de chegada deixou de ser a ordem apresentada.** `pontuacao` (`:1072`)
  mede cobertura da consulta, `escolher_resultados` (`:1121`) monta a lista e
  `chave_de_url` (`:1024`) corta a URL repetida — o teto deixa de ser lote de uma
  fonte só. Prova: `a_ordem_de_chegada_nao_e_a_ordem_apresentada`,
  `a_wikipedia_entra_na_lista_quando_o_duckduckgo_enche_o_teto`,
  `a_url_repetida_sai_uma_vez_e_ganha_o_resumo_que_faltava`.
- **A consulta repetida não sai da máquina.** Cache com `TETO_DO_CACHE = 32`
  (`:119`) e `VALIDADE_CACHE = 15 min` (`:124`), na mesma política assinada dos
  outros caches do app, e a chave é consulta + teto (`a_chave_do_cache_e_consulta_mais_teto`).
  Trocar a escolha esvazia (`mudar_a_escolha_esquece_o_que_o_cache_guardava`) e
  tudo-falhando não grava (`todas_as_fontes_falhando_recusa_e_nao_guarda_nada`).
- **O charset foi lido, não suposto.** `JANELA_CHARSET = 2048` (`:128`),
  `corpo_para_texto` (`:1311`) e `rotulo_charset` (`:1332`): a página sem etiqueta em
  latin-1 chega com os acentos inteiros, e o UTF-8 válido continua UTF-8.
- **Existe interruptor.** `rede_estado` (`commands.rs:3702`) e `rede_ajustar` (`commands.rs:3714`)
  gravam no mesmo `state.rede_path` que `web::carregar` lê na abertura —
  não há segunda cópia da escolha — e `rede_ajustar` chama
  `manager.recarregar_embutido()` porque a ferramenta `buscar_na_web` entra ou sai
  do catálogo que o modelo lê. A folha é `src/components/RedeDialog.tsx`, aberta
  do menu (`AppMenu.tsx`: `rede`), lazy em `App.tsx`, e mostra só estados: o
  botão, os hosts da allowlist e quantas consultas o cache desta sessão guarda
  (`consultas_guardadas`, `web.rs:751`). Nove chaves em `rede.*` nos dois idiomas,
  e `erros.redeDesligada` deixou de mandar a pessoa editar um arquivo.

As portas desta roda, rodadas depois de tudo acima:

```
$ cargo test --lib        # src-tauri
test result: ok. 832 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 7.71s
$ cargo test --lib local::web
test result: ok. 51 passed; 0 failed; 0 ignored; 0 measured; 793 filtered out; finished in 0.01s
$ npm run build
✓ built in 189ms
```

Os 51 testes em `0.01 s` são a prova de que nenhum deles atravessou a rede: o
transporte entra por `Coletor` (`web.rs:807`) e o cache por `PortaCache` (`:769`),
e o teste injeta os dois. O que continua sem medição é o §10: a busca ao vivo, o
pinning de endereço contra DNS real e o pixel desta folha nova.

## 14. A roda de 2026-12-01: os ponteiros re-derivados

Os itens 1-12 foram escritos contra a árvore da própria roda, e o §13 contra a de
2026-11-27. Nesta leitura cada `arquivo:NNN` do dossiê foi re-derivado contra a
árvore de hoje — o fonte aberto na linha citada, não a memória do autor. O que
estava velho:

| ponteiro à época | hoje | o que havia na linha velha |
| --- | --- | --- |
| `web.rs:460-497` (`validar`) | `web.rs:470-511` | o `Ok(())` e a chave do `Caminho` tinham ficado de fora do recorte |
| `web.rs:448-459` (doc-comment de `validar`) | `web.rs:462-469` | 448-450 caía no corpo de `endereco_proibido` |
| `web.rs:1484-1539` (`saida()`) | `web.rs:1564-1616` | 1618-1620 é o doc-comment de `linha_proveniencia` |
| `commands.rs:2192`, `:2204` | `commands.rs:2249`, `:2261` | 2192 caía dentro do comando da bancada daquela árvore |
| `mcp/servidor.rs:373-379` | `mcp/servidor.rs:380-388` | o `match` de `ferramenta.efeito` |
| `permissions/mod.rs:273-303` | `permissions/mod.rs:318-353` | `nenhum_modo_aprova_a_rede` |
| `permissions/mod.rs:305-323` | `permissions/mod.rs:356-376` | `a_confianca_da_sessao_nao_compra_a_porta_de_saida` |
| `permissions/mod.rs:325-333` | `permissions/mod.rs:379-386` | `o_efeito_da_rede_serdeja_como_a_palavra_rede` |
| `permissions/mod.rs:41-94`, `:48-54`, `:61-67`, `:68-71`, `:77-83` | cada um desceu uma linha | conferidos um a um contra a arvore desta roda: o `evaluate` comeca em `:41`, nao `:40` |
| `src/styles.css:3500`, `:3822` | `:3566`, `:3888` | `.lig-fio--rede`, `.lig-porta--rede.on .lig-ponto` |
| `Cargo.toml:47`, `:24` | `Cargo.toml:55`, `:32` | as linhas de `reqwest` e `tokio` |
| `lib.rs:38-46` | `lib.rs:38` + `:44-45` + `:59-60` | `pastas.json`, `rede_path`, `geracao.json`/`adaptadores.json` |
| `state.rs:62-67` | `state.rs:63-68` | o comentário e o campo `rede_path` |
| `web.rs` com 1561 linhas | 2688 linhas | `wc -l src-tauri/src/local/web.rs` |

Quatro nomes de teste estavam quebrados no meio com um `_` no fim da linha — o
markdown come a quebra e devolve o identificador com espaço, que é exatamente o
tipo de ponteiro que ninguém consegue colar de volta. Re-fluídos.

O «hoje» desta tabela é a árvore da manhã de 2026-12-01 — 2688 linhas em
`web.rs`, a última linha do censo acima. A mesma tarde escreveu 229 linhas novas
naquele arquivo, e o que o «hoje» de uma linha desta tabela passou a valer está
re-derivado linha por linha na §15; as linhas do corpo do dossiê (§1 a §13) já
foram reescadas contra a árvore nova. Esta tabela fica como foi medida, porque é
a conta de um dia, não um índice.

A frase `git diff --stat src-tauri/Cargo.toml` sai vazio deixou de ser verdade
com a feature `oracle-real` (`Cargo.toml:20-21`) da frente de bancos, e foi
reescrita: o que ela provava — nenhum crate novo para a busca — ainda é verdade,
e agora está provado pelas duas linhas do manifesto em vez de por um diff que hoje
imprime 8 acréscimos de outra frente.

O censo do §8 foi pareado linha por linha com `CHAVES` (`web.rs:2073-2105`) e com
as duas pastas de locale, e achou duas divergências:

- `rede.cache` estava no censo do fonte e não estava na tabela. A linha entrou, e
  o cabeçalho passou de trinta para trinta e uma chaves — com o §introdução
  (os 31 textos) junto.
- `erros.redeDesligada` tinha na tabela o texto velho ("ligue em rede.json"), que
  o §13 já declarara substituído. As duas colunas agora batem com o catálogo.

Depois do conserto, o pareamento mecânico das 31 linhas da tabela contra
`locales/pt-BR.json` e `locales/en-US.json` fecha em 31 conferidas, 0 divergentes.

## 15. A roda de 2026-12-01 (tarde): o Parar corta a busca em curso

A M6 de `docs/melhorias/MCP.md` levou o predicado do turno até `local::executar` e
parou no `cmd`. O outro ramo comprido do `match` — `buscar_na_web` — ficou de
fora, e o fonte dizia isso de si mesmo: o doc-comment de `Parada` tinha a frase
«cortar o soquete da busca é a mesma forma de defeito, registrada e não consertada
aqui». Foi consertado nesta roda, e a frase saiu (`local/mod.rs:43`).

### O defeito, medido

Com a parada acesa, a busca devolveu a lista inteira. O vermelho abaixo é o
mutante C — que é a linha de antes do conserto escrita à mão, `block_on(coletar_em_paralelo(...))`
sem a corrida — e a resposta veio da rede de verdade:

```text
thread 'local::web::testes::a_parada_acendida_depois_da_entrada_corta_antes_do_soquete' panicked at src\local\web.rs:2907:10:
a parada acendeu durante a viagem: Saida { texto: "Resultado obtido fora desta máquina,
em servidor de terceiros. Nada aqui foi verificado localmente.\n1. xyzzy on X: ... [html.duckduckgo.com]
... 5. JAX - ZYZZ ... [html.duckduckgo.com]\n", erro: false }
test result: FAILED. 56 passed; 1 failed; ... finished in 0.92s
```

Cinco resultados fora da máquina depois de o turno ter morrido. O que **não** foi
medido aqui é o teto: que os soquetes ficam abertos até `PRAZO_GERAL` de 15 s
(`web.rs:97`) é lido do `timeout(PRAZO_GERAL, ...)` de `coletar_em_paralelo`
(`web.rs:883`), não cronometrado contra um `Parar` apertado na tela.

Um efeito colateral honesto deste mutante: é a primeira vez que a porta de saída
responde nesta suíte com bytes reais — o §10 listava «a busca ao vivo» entre o que
não havia sido medido, e uma lista de cinco itens vindos de `html.duckduckgo.com`,
parseada e ranqueada, é uma resposta. Continua sem medição o resto do §10.

### A correção

- `PASSO_PARADA` = 50 ms (`web.rs:109`): o intervalo com que a espera pergunta de
  novo. Cinquenta milésimos porque o `Parar` tem de sumir do mapa num piscar, e o
  custo de perguntar é uma leitura atômica.
- `ate_parada` (`web.rs:821`) vira o «já pode parar» em futuro, e **lê antes do
  primeiro tick**. Essa ordem é a metade que ninguém vê: num `select!` enviesado o
  ramo que devolve `Ready` fecha os outros **sem polí-los**, e o primeiro `poll` da
  viagem é exatamente onde o `reqwest` abriria o soquete. Ler depois do tick — que
  foi o que este arquivo escreveu primeiro — deixa o pedido sair e só depois o
  derruba. O mutante A abaixo é esta linha fora do lugar.
- `correndo_com_parada` (`web.rs:837`) corre a viagem e a parada lado a lado, com
  `biased` para a parada ganhar o `poll` empatado. É o mesmo desenho de
  `bloqueante_cancelavel` (`mcp/execucao.rs:490`): o trabalho entra por parâmetro,
  então a corrida é conferível sem rede.
- `ColetorReal::coletar` (`web.rs:859`) passa a parada para dentro do
  `block_on` (`web.rs:875`), e o ramo sem runtime devolve `Ok` em vez de `Err` — a
  recusa por fonte é o caminho de sempre, não um erro da chamada.
- `buscar_na` confere a `parada` **antes** da escolha do disco (`web.rs:958`): um
  turno morto não precisa saber se a rede estava ligada, e a ordem dá o fio por
  onde o teste da porta entra sem mexer no estado global.
- A porta pública ganhou a forma com parada: `buscar` (`web.rs:922`) recebe
  `Option<Parada>`, `buscar_com` (`web.rs:929`) é a chamada de teste sem ela, e
  `buscar_com_parada` (`web.rs:936`) é a forma completa. O dispatch passa o
  predicado no mesmo braço do `cmd` (`local/mod.rs:454`).

### Os sete testes, e o que cada um segura

| teste | onde | o que não se prova sem ele |
| --- | --- | --- |
| `a_parada_acendida_no_meio_da_viagem_corta_a_viagem` | `web.rs:2875` | a leitura acontece mais de uma vez durante a espera, não só na entrada |
| `uma_parada_ja_acendida_nao_deixa_a_viagem_comecar` | `web.rs:2889` | a viagem não é polida nenhuma vez — é no primeiro `poll` que ela fala com o mundo |
| `a_parada_baixa_deixa_a_viagem_chegar` | `web.rs:2911` | a corrida não engole a resposta de quem não parou |
| `sem_parada_a_viagem_nao_e_disputada` | `web.rs:2927` | o ramo `None` de `correndo_com_parada` devolve o valor da viagem |
| `a_parada_do_turno_chega_ato_o_coletor` | `web.rs:2941` | o `Arc` do turno é o mesmo que o coletor recebe (`Arc::ptr_eq`), não um `None` trocado no caminho |
| `a_parada_acendida_depois_da_entrada_corta_antes_do_soquete` | `web.rs:2963` | o `ColetorReal` de verdade obedece: duas leituras, a viagem nem polida, `pedidoCancelado` |
| `o_parar_do_turno_chega_a_busca_web` | `local/mod.rs:778` | o fio atravessa o `match` de `local::executar`, que é por onde o turno chama |

A divisão é a mesma da M6: o coletor falso devolve na hora, então ele prova o
caminho do predicado (`ptr_eq`) mas não pode provar a espera; o coletor de
verdade, com a parada acendendo na segunda leitura, prova que a espera obedece sem
um único `poll` na viagem. Os dois juntos fecham o cano; nenhum dos dois fecha
sozinho.

### Os cinco mutantes

| mutante | a linha trocada | onde morreu |
| --- | --- | --- |
| A | `ate_parada` lê depois do primeiro tick | `uma_parada_ja_acendida_nao_deixa_a_viagem_comecar`: o `expect_err` de `web.rs:2902` devolvia "chegou"; `a_parada_baixa_deixa_a_viagem_chegar`: o `leu_a_parada` de `web.rs:2923` gritou «a parada nem foi olhada» |
| B | `buscar_na` chama `coletar(&alvos, maximo, None)` | `a_parada_do_turno_chega_ato_o_coletor` (`web.rs:2941`); hoje a chamada leva a `parada` (`web.rs:997`), com a rede respondendo em 1,16 s |
| C | `ColetorReal` sem `correndo_com_parada` | `a_parada_acendida_depois_da_entrada_corta_antes_do_soquete` — o transcript do defeito acima |
| D | `local/mod.rs:454` passa `None` | `o_parar_do_turno_chega_a_busca_web`: `left: "A busca na web está desligada: ligue em Configurações › Rede"`, `right: "pedido cancelado"` (`local/mod.rs:778-789`) |
| E | `ate_parada` lê uma vez e dorme para sempre | `a_parada_acendida_no_meio_da_viagem_corta_a_viagem`, depois de `finished in 60.01s` — o sono de 60 s inteiro, que é a medida de «não cortou» |

O mutante A é o que este arquivo errou ao escrever a correção, e ele sobreviveu ao
teste de porta: com o tick primeiro, a parada ainda acende na segunda leitura e o
`pedidoCancelado` ainda volta. O que o entregou foi a marca de `poll` da viagem,
não o texto do erro — lição que vale para as próximas duas portas.

### O ponteiro que a própria roda quebrou

Inserir 229 linhas em `web.rs` moveu os números que o §13 e o §14 derivaram na
manhã. Re-derivados um a um contra a árvore desta roda, e de novo na roda de 2026-12-18 — a coluna da manhã perdeu o prefixo `web.rs:` porque número de ontem não é ponteiro de hoje, e a da direita é o que resolve na árvore atual:

| ponteiro da manhã | hoje |
| --- | --- |
| `:829` (`coletar_em_paralelo`) | `web.rs:884` |
| `:109` (`TETO_SIMULTANEOS`) | `web.rs:112` — `:108` é `PASSO_PARADA` |
| `:105` (`PRAZO_FONTE`) | `web.rs:104` |
| `:956` (`chave_de_url`) | `web.rs:1036` |
| `:1004` (`pontuacao`) | `web.rs:1084` |
| `:1053` (`escolher_resultados`) | `web.rs:1133` |
| `:1484-1536` (`saida()`) | `web.rs:1564-1616` |
| `:460-501` (`validar`) | `web.rs:470-511` |
| `:797` / `:759` | o `Coletor` em `web.rs:807`, a `PortaCache` em `web.rs:769` |
| `:2005-2037` (`CHAVES`) | `web.rs:2081-2113` |
| `web.rs` com 2688 linhas | 2 991 linhas nesta roda |
| `mcp/execucao.rs:319` / `:758` (BANCOS, CONC3) | `:325` / `:764` — derivação da M6, já corrigida lá |

**Passada de 2026-12-17.** A tabela acima é o ledger do dia em que foi medida e não se
reescreve; os números do corpo do dossiê, sim. `local/web.rs` tem hoje **2991** linhas (eram
2917), `local/mod.rs` **1023**, `commands.rs` **5010**, `mcp/execucao.rs` **1351**, `idiomas.rs`
**577**. Batidos um a um e trocados no corpo, não na tabela: `ate_parada` `:821`,
`correndo_com_parada` `:837`, `ColetorReal::coletar` `:859`, a chamada de `block_on` `:875`,
`coletar_em_paralelo` `:884`, `buscar` `:922`, `buscar_com` `:929`, `buscar_com_parada` `:936`,
a conferência da parada dentro de `buscar_na` `:958` (a recusa em si, `:958-960`),
`chave_de_url` `:1036`, `escolher_resultados` `:1133`, `saida()` `:1564-1616`, o `aviso` lido
em `saida()` `:1570` e aplicado no texto `:1593`, `linha_proveniencia` `:1621`,
`chaves_pedidas` (`idiomas.rs`) `:385`, `bloqueante_cancelavel` (`mcp/execucao.rs`) `:490`,
`rede_estado` (`commands.rs`) `:3697` e `rede_ajustar` `:3709`. Os testes andaram juntos:
`a_ferramenta_declara_o_efeito_de_rede_e_nao_aceita_endereco` `:2024`,
`o_limite_do_pedido_e_o_teto_da_ferramenta` `:1858`, `o_corpo_para_no_teto_e_nao_devolve_pela_metade`
`:1868`, `sem_arquivo_a_rede_fica_ativa_por_padrao` `:1969`, `a_rede_explicitamente_desligada_recusa_a_ferramenta`
`:2055`, `toda_chave_de_rede_tem_texto_em_todo_idioma` `:2116`, e os sete da porta de parada
`2875`/`2889`/`2911`/`2927`/`2941`/`2963` com `o_parar_do_turno_chega_a_busca_web` em
`local/mod.rs:778`. Instrumento: `scratch/acerta-ponteiros.py` (nomes de teste, só quando o
símbolo mora num lugar só e a âncora está colada no nome) e `scratch/acerta-mapa.py` (ajuda,
lista à mão com o que cada ponteiro significa). O que sobrou de marcado no
`scratch/confere-ponteiros.py` são linhas de tabela — os mutantes de §14 e o ledger acima —,
que registram a medição daquele dia e por isso não foram tocadas.

As linhas do corpo (§1 a §13) foram reescadas contra a árvore nova por instrumento
(`scratch/rederivar_ponteiro.py`): o mapa de linhas sai de `difflib`, e só uma
citação que cai dentro de um bloco *igual* do diff é reescrita — as outras viram
«suspeitas» e são lidas à mão. Duas coisas o instrumento não alcança, e foram
conferidas com o arquivo aberto, linha por linha:

- **A citação solta**, que não repete o nome do arquivo — `(:1004)`, `(:759)`,
  `:887-889`. Sem o nome, não há chave para o mapa. As soltas de `web.rs` neste
  dossiê são dezesseis — `105`, `113`, `119`, `124`, `128`, `763`, `955-957`, `1024`,
  `1072`, `1121`, `1311`, `1332`, `1643`, `1969`, `1982`, `1999` — e quinze delas
  mudaram de número nesta roda (`105`, `PRAZO_FONTE`, foi conferida e não mexeu); mais
  três em `local/mod.rs` (`104`→`117` em `catalogo_com_rede`, `512`→`529` em
  `chamar_a_rede_pelo_nome...`, `464`→`481` em `a_rede_ligada_e_a_unica...`). As sete
  soltas de `permissions/mod.rs` (`47-53`, `60-66`, `69`, `76-81`, `76-83`, `356-376`,
  `379-386`) foram lidas na mesma passada e continuam certas: o arquivo não entrou
  nesta roda.
- **A tabela do §14**, que é a conta da manhã e ficou congelada nos dois lados,
  com uma linha no fim da seção dizendo que o «hoje» dela é a árvore de 2688
  linhas. Reescá-la teria apagado o número que a tabela acima usa como partida
  (`460-501`, `1484-1536`), e um dossiê que reescreve a medição anterior não pode
  mais ser conferido contra ela.

A primeira corrida do instrumento usou `git show HEAD` como base e saiu errada: o
`web.rs` do `HEAD` tem 1562 linhas porque nada desta onda de busca web foi
commitado, então o mapa tratou como «linha velha» o que era outra roda. O arquivo
voltou do backup, a base passou a ser argumento, e a corrida de verdade usou
`scratch/backup-20261201-antes-da-main/src-tauri/` — os 2688 linhas da manhã. Lição
para a próxima vez que um ponteiro for re-derivado em lote: a base é a árvore que o
dossiê descreveu, nunca o tip do commit.

Depois do conserto, a amostra conferida com o arquivo aberto: 50 ponteiros de
`web.rs` (`80`, `87`, `91`, `97`, `105`, `113`, `119`, `124`, `128`, `157`, `192`,
`204`, `217`, `241`, `456-463`, `464-505`, `519`, `561`, `595`, `626`, `751`,
`763`, `801`, `878`, `923`, `952`, `955-957`, `962`, `1024`, `1072`, `1121`,
`1217`, `1220`, `1311`, `1332`, `1552-1604`, `1609`, `1624`, `1643`, `1846`,
`1856`, `1957`, `1969`, `1982`, `1999`, `2011`, `2030`, `2042`, `2073-2105`,
`2108`), os de `permissions/mod.rs` (`40-93`, `318-353`, `356-376`, `379-386`), os
de `commands.rs` (`2249`, `2261`), `lib.rs` (`38`, `44-45`, `59-60`), `state.rs`
(`63-68`), `styles.css` (`3566`, `3888`) e `Cargo.toml` (`20-21`, `32`, `55`) —
todos dizem o que o texto diz que há na linha.

### Gates

- `cargo test --lib` → `874 passed; 0 failed; 12 ignored`, census 886 (7 novos).
- `cargo check --all-targets` → 0 avisos, com a linha `Checking aether` presente
  (a corrida anterior, em cache, não media nada).
- `cargo check --all-targets --features oracle-real` → 0 avisos, mesmo critério.
- `npm run build` → `✓ built in 222 ms`, chunk de entrada 77 747 B contra o teto de
  160 000 B.

**ALEGADO, não medido:** o `Parar` apertado na tela durante uma busca. A cadeia
está provada da porta de execução para baixo, com a rede de verdade respondendo ao
mutante, mas nenhum teste aperta o botão — e o card de aprovação da ferramenta
`Rede` fica acima desta porta, no laço de conversa, onde a M6 também não foi
medida.

