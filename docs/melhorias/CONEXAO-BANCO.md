# Conexão com banco: só IP, e o TLS deixou de ser um interruptor quebrado

O que mudou no cadastro de conexões (`src-tauri/src/bancos`, `BancosDialog`).

## 1. O endereço é só IP (ou nome) — nada de domínio colado

O campo **Endereço** guarda o que o motor abre: um IPv4, um IPv6 ou um nome de
servidor. Esquema, porta, caminho e credencial não moram nele — a porta tem
campo próprio, o nome do banco tem campo próprio, o usuário também, e o esquema
é sempre o do motor. A régua está em `bancos::config::normalizar_host`
(`src-tauri/src/bancos/config.rs`) e é repetida na tela
(`enderecoLimpo`, `BancosDialog.tsx`) para o dono ver o resultado antes de salvar.

| o que se digita | o que se grava |
|---|---|
| `10.0.0.8` | `10.0.0.8` |
| ` 10.0.0.8 ` | `10.0.0.8` |
| `tcp://10.0.0.8` | `10.0.0.8` |
| `http://10.0.0.8:5432` | `10.0.0.8` |
| `postgres://usuario:senha@10.0.0.8:5432` | `10.0.0.8` |
| `10.0.0.8:5432` | `10.0.0.8` |
| `[::1]:5432` | `::1` |
| `MEU.Servidor.Local:5432` | `meu.servidor.local` |

O que não é endereço nenhum é **recusado com o texto na mão** (`erros.bancoHostInvalido`),
em vez de guardado como um nome que ninguém reconhece: `http://meu-servidor:5432/estoque`,
`10.0.0.8/estoque`, `meu servidor`, `servidor?ssl=true`, `a..b`.

Na tela, enquanto o dono digita algo que vai ser reduzido, aparece
**"será gravado como 10.0.0.8"** embaixo do campo.

## 2. O TLS deixou de ser uma promessa e virou um parâmetro de verdade

Antes: a marca **TLS verificado** nascia desligada, e o que ela fazia em cada
motor era irregular — o postgres falava em texto puro (`NoTls`), o mysql
**recusava a ligação inteira** com a marca posta, o sqlserver confiava em
qualquer certificado.

Agora:

- **Nasce ligado** (`tls_por_padrao`, `#[serde(default = "tls_por_padrao")]`).
  Cadastro antigo, sem a chave no `bancos.json`, abre com TLS ligado.
- **Postgres ganhou aperto de mão de verdade**, em Rust puro:
  `src-tauri/src/bancos/motor/tls.rs` liga `rustls` + `rustls-native-certs` ao
  traço `MakeTlsConnect` do driver. As raízes saem do repositório de
  certificados do Windows — o que o dono já confia. Com a marca: `SslMode::Require`
  (canal cifrado, certificado conferido, recusa em vez de cair para texto puro).
  Sem a marca: `SslMode::Prefer` (cifra quando o servidor sabe, texto puro quando não).
  Um erro de aperto de mão com a marca ligada chega com o texto
  `erros.bancoTls`, não como "o banco recusou a operação".
- **MySQL ganhou aperto de mão**: o driver saiu do `features = ["minimal"]` para
  `["default-rustls-ring", "derive"]`, ou seja, fala `rustls` com o provedor
  `ring` — o mesmo do postgres, nada de `native-tls` no meio. Com a marca ligada
  a ficha leva `SslOpts`, e a conferência do nome do servidor fica ligada.
  Uma ressalva dita na tela (`bancos.dicaTlsMysql`): as raízes são as embutidas
  no driver, porque a API pública dele não deixa trocar a lista de raízes — a
  tela diz, e desligar o TLS na conexão continua sendo a saída para quem usa CA
  da rede local.
- **SQL Server, Mongo, Oracle**: obedecem à marca como já obedeciam, e agora ela
  é o padrão.
- **SQLite**: é arquivo, não há canal; a marca nem aparece.

## 3. A tela diz o que está escolhido

- O interruptor passou a se chamar **"Exigir TLS"**, com a explicação ao lado:
  *"o canal tem de ser cifrado e o certificado conferido"* ou *"cifra quando o
  servidor souber; texto puro quando não"*.
- Na lista, cada conexão mostra **`TLS`** ou, em âmbar, **`sem TLS`** — antes o
  chip só aparecia quando estava ligado.
- Trocar a família do banco não rebaixa mais o canal para texto puro.

## 4. Dependências novas (`src-tauri/Cargo.toml`)

```toml
rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12", "logging"] }
tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "tls12", "logging"] }
rustls-native-certs = "0.8"
```

Nenhum cliente TLS nativo no meio — a mesma regra dos motores.

## 5. O que foi medido

- `cargo test --lib bancos` → **94 passaram, 0 falharam, 5 ignorados**.
- `cargo test --lib bancos -- --include-ignored` (todos, com servidor) →
  **98 passaram, 0 falharam**: o do Oracle passou a ficar **desligado** por
  `#[cfg(feature = "oracle-real")]`, porque o driver thin abre TCP antes de
  entregar a conexão e, sem Oracle na rede, morria no soquete — um teste que só
  sabe falhar não mede nada. Com Oracle na rede, `--ignored` o roda e vê o
  número do cadastro chegar ao driver.
- `cargo test --lib` (a suíte inteira) → **812 passaram, 0 falharam, 12 ignorados**.
- `npm run build` → **`✓ built`**, e `tsc --noEmit` sem erro.

Três testes que já estavam vermelhos na árvore e não tinham nada a ver com bancos
foram corrigidos no caminho, porque teste vermelho esconde regressão nova:
`mcp::manager` (a raiz de teste era montada à mão e não passava pelo `conceder`,
então no Windows o nome curto `DOUGLA~1.GRO` do temp nunca casava com o caminho
canonizado e toda escrita era recusada como "fora das pastas concedidas"),
`local::sistema` (a mesma comparação entre nome curto e longo) e
`ai::ggml::ffi` (exigia divisão exata entre fios e núcleos, que uma CPU híbrida
ou com núcleos desligados na BIOS não dá — 12 fios em 8 núcleos é topologia
legítima).

### O teste de ponta a ponta, contra um Postgres público de verdade

`bancos::config::tests::o_caminho_inteiro_contra_o_postgres_publico` — base
pública da RNAcentral (`hh-pgsql-public.ebi.ac.uk`, banco `pfmegrnargs`,
usuário `reader`; credenciais publicadas em docs.rnacentral.org/database). Ele
percorre o caminho inteiro do aplicativo:

1. cadastra com a URL colada (`postgres://reader:…@hh-pgsql-public.ebi.ac.uk:5432`)
   e o cadastro grava **só o nome** `hh-pgsql-public.ebi.ac.uk`;
2. a senha vira **cifra DPAPI** no `bancos.json` e a leitura a abre de volta;
3. o motor abre o banco **sem TLS** (marca desligada), descobre as tabelas
   (`rna` está lá) e consulta `rnc_database`;
4. com a marca **ligada**, o mesmo servidor é recusado, e a frase diz o que a
   rede respondeu: **`o canal TLS desta conexão não fechou: error performing TLS
   handshake: server does not support TLS`**.

Esse servidor responde `N` ao pedido de TLS: é o caso real da marca desligada,
e é o que prova que o aperto de mão do postgres agora fala de verdade — antes,
com `NoTls`, a marca ligada falhava sem saber dizer por quê.

### Duas correções que o teste real descobriu

- **Mongo**: `Client::with_options` monta a tarefa do driver na construção e
  pania fora de um agendador («there is no reactor running»). A abertura passou
  a ser feita dentro do agendador do processo.
- **Mensagem de erro do canal**: o driver embrulha a causa do rustls, e só
  «error performing TLS handshake» não diz o que consertar. Agora a cadeia
  inteira de causas vai junto, no postgres e no adaptador.

## 5b. Sem prazo fixo: o prazo é do dono, conexão por conexão

O prazo fixo de **15 segundos** em cada ida ao banco foi **removido**. Ele
cortava a consulta legítima — a de um banco público, a de um relatório de
verdade — antes de o servidor responder, e o dono recebia um erro no lugar do
resultado.

No lugar dele, um campo **opcional** no cadastro de cada conexão
(`Conexao::prazo_segundos`, tela: **Prazo (s)**):

- **vazio** (o padrão) → **sem prazo**: a consulta vai até o fim, e quem desiste
  é o dono, no Parar do turno, que cancela a tarefa;
- **com número** → o motor obedece àquele prazo, e o erro diz o número do dono,
  não um número do aplicativo. Zero vira 1 s, e o teto é um dia (86 400 s).

O que cada motor faz com ele:

| motor | prazo do dono escrito em | sem número |
|---|---|---|
| postgres | `-c statement_timeout=<ms>` na abertura + relógio do cliente | sem `statement_timeout`, sem relógio |
| mysql | relógio do cliente | sem relógio |
| sqlserver | relógio do cliente | sem relógio |
| mongo | relógio do cliente | sem relógio |
| oracle | `call_timeout` do driver | `None` (o padrão do driver) |

A espera do cliente fica **um segundo acima** do prazo do servidor, quando ele
existe, para o erro que chega primeiro ser o do banco (`prazo_de_espera`). O que
continua protegendo a conversa, com ou sem prazo, é o **teto de linhas**
(`teto_de_leitura`).

Testes que medem isso: `o_prazo_e_o_do_cadastro_e_nunca_um_numero_fixo`
(`motor/mod.rs`), `o_prazo_da_conexao_e_opcional_e_tem_teto` (`config.rs`),
`a_espera_obedece_ao_prazo_do_cadastro` (postgres),
`sem_prazo_a_ida_longa_volta_e_com_prazo_o_relogio_e_o_do_dono` (mongo),
`a_ficha_nao_leva_prazo_para_o_servidor` (postgres) e
`o_prazo_da_conexao_e_o_do_cadastro` (oracle).

## 6. O que falta, dito sem rodeio

- **MySQL com raízes do sistema**: o canal existe, mas as raízes são as do
  pacote embutido no driver. `SslOpts::with_root_certs` pede um `PathOrBuf` que
  o `mysql_async` não reexporta e cujo módulo é privado; o único ponto público
  é `disable_built_in_roots`, e ele só escolhe entre o pacote Mozilla e uma
  lista vazia. Quem precisa da CA da rede local desliga o TLS nesta conexão.
- **SQL Server, Mongo e Oracle com servidor real**: não há nenhum deles nesta
  rede, então o aperto de mão deles continua medido só pela postura que a ficha
  recebe. O postgres é o único medido ponta a ponta.
