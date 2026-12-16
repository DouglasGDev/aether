//! Os testes da porta de um canal.
//!
//! A régua da casa é que todo teste novo sai com a mutação que o faz falhar dita no
//! próprio comentário. Ela está aqui, uma linha do [`super`] por vez.
//!
//! O que **não** se prova neste arquivo é o turno em si: [`super::mensagem`] precisa
//! de `AppHandle`, `AiRuntime` e `McpManager`, e montar isso aqui seria fingir o
//! aplicativo. O que se prova é a fronteira dele — o caminho que abre uma porta, o
//! segredo que a abre, o cabeçalho que chega mal-formado e o corpo que a recusa
//! devolve. São as quatro decisões que impedem um processo qualquer do usuário de
//! falar com o modelo com as pastas concedidas, e nenhuma delas depende do motor.

use super::*;

/// A tabela de segredos como [`super::publicar`] a deixa: um token por canal, em
/// memória. Construída à mão porque a porta inteira não cabe num teste.
fn sigilos(pares: &[(&str, &str)]) -> Sigilos {
    Mutex::new(
        pares
            .iter()
            .map(|(canal, token)| (canal.to_string(), Arc::new(token.to_string())))
            .collect(),
    )
}

fn cabecalho(autorizacao: &str) -> HeaderMap {
    let mut mapas = HeaderMap::new();
    mapas.insert(
        AUTHORIZATION,
        HeaderValue::from_str(autorizacao).expect("cabeçalho de teste é ASCII"),
    );
    mapas
}

/// O corpo inteiro de uma resposta. [`Corpo`] é um `Full`, então não há fluxo a
/// esperar: o que chega é o JSON que a chamada de fora lê.
async fn corpo(resposta: Response<Corpo>) -> Value {
    let bruto = resposta
        .into_body()
        .collect()
        .await
        .expect("corpo de resposta de teste é sempre inteiro")
        .to_bytes();
    serde_json::from_slice(&bruto).expect("a resposta da porta é JSON")
}

/// O caminho é a URL que se cola numa plataforma de fora, e só a forma certa abre
/// uma porta: sem os três pedaços não há canal, e um id que engolisse a barra deixaria
/// `/canal/alfa/beta/mensagem` falar com `alfa`.
///
/// Mutação: tirar `|| id.is_empty()` de [`super::canal_do_caminho`] — `/canal//mensagem`
/// passa a devolver `Some("")`, e a porta responde a um canal sem id.
///
/// Mutação: tirar `cauda != CAUDA` de [`super::canal_do_caminho`] — `/canal/porta/outro`
/// passa a devolver `Some("porta")`, e qualquer caminho sob o prefixo vira porta.
#[test]
fn o_caminho_só_reconhece_a_porta_de_um_canal() {
    assert_eq!(
        canal_do_caminho("/canal/porta/mensagem").as_deref(),
        Some("porta"),
        "o caminho certo deixou de abrir a porta",
    );
    for mau in [
        "/canal//mensagem",
        "/canal/porta",
        "/canal/porta/outro",
        "/canal/porta/mensagem/",
        "/canal/alfa/beta/mensagem",
        "/mensagem",
        "canal/porta/mensagem",
        "",
    ] {
        assert_eq!(
            canal_do_caminho(mau),
            None,
            "«{mau}» abriu uma porta que não é de canal nenhum",
        );
    }
}

/// A URL que a porta publica é a URL que a porta abre. As duas metades saem de
/// constantes distintas — [`CAMINHO_MENSAGEM`] leva a barra porque é a cauda de um
/// endereço, e a cauda de um caminho é [`CAUDA`], sem barra — e foi essa diferença que
/// fez a porta devolver 404 para o próprio endereço que a tela mostra. O teste monta o
/// endereço do jeito que `url_do_canal` monta, tira o caminho do jeito que `atender`
/// tira, e exige que as duas metades se encontrem.
///
/// Mutação: comparar `cauda != CAMINHO_MENSAGEM` em [`super::canal_do_caminho`] — o
/// endereço publicado volta a cair no 404 e este teste fica vermelho.
#[test]
fn a_url_publicada_abre_a_porta_dela_mesma() {
    let base = format!("http://127.0.0.1:8080{PREFIXO}");
    for id in ["porta", "porta-1", "telegram_bot"] {
        let url = format!("{base}{id}{CAMINHO_MENSAGEM}");
        let uri = url.parse::<http::Uri>().expect("a URL publicada é uma URL");
        assert_eq!(
            canal_do_caminho(uri.path()).as_deref(),
            Some(id),
            "«{url}» é o endereço que a tela mostra e a porta o recusou",
        );
    }
}

/// Um segredo vale para o canal dele e só para o dele. É o que a tabela por canal
/// custa — um token único faria o vazamento da URL do Telegram abrir todas as outras.
///
/// Mutação: trocar `guard.get(canal_id)` por `guard.values().next().map(...)` em
/// [`super::autorizado`] — o token de `alfa` passa a abrir `bravo`, e este teste fica
/// vermelho no segundo `assert`.
#[test]
fn o_segredo_de_um_canal_nao_abre_a_porta_de_outro() {
    let sigilos = sigilos(&[("alfa", "segredo-alfa")]);

    assert!(
        autorizado(&sigilos, "alfa", &cabecalho("Bearer segredo-alfa")),
        "o dono do segredo foi recusado na própria porta",
    );
    assert!(
        !autorizado(&sigilos, "bravo", &cabecalho("Bearer segredo-alfa")),
        "o segredo de alfa abriu a porta de bravo",
    );
    assert!(
        !autorizado(&sigilos, "alfa", &cabecalho("Bearer segredo-bravo")),
        "um segredo que não é o deste canal abriu a porta",
    );
}

/// O cabeçalho chega de fora, e fora quer dizer mal-formado: sem o esquema, com o
/// esquema em caixa baixa ou com um token que não é o dele. A recusa é a mesma para
/// todos — [`super::negado`] não diz qual dos pedaços falhou, porque dizer seria o
/// oracle que a comparação sem ramo tentou evitar.
///
/// Mutação: apagar `.or_else(|| valor.strip_prefix("bearer "))` de
/// [`super::autorizado`] — o `bearer` minúsculo passa a ser recusado e o primeiro
/// assert fica vermelho.
///
/// Mutação: trocar `.unwrap_or("")` por `.unwrap_or(valor)` — um token colado sem
/// `Bearer` passa a entrar, e o esquema deixa de ser obrigatório.
#[test]
fn o_cabeçalho_fora_da_forma_recusa() {
    let sigilos = sigilos(&[("alfa", "segredo-alfa")]);

    assert!(
        autorizado(&sigilos, "alfa", &cabecalho("bearer segredo-alfa")),
        "o esquema em caixa baixa foi recusado",
    );
    for mau in [
        "segredo-alfa",
        "Basic segredo-alfa",
        "Bearer ",
        "Bearer  segredo-alfa",
        "Bearer segredo-alfa ",
        "",
    ] {
        assert!(
            !autorizado(&sigilos, "alfa", &cabecalho(mau)),
            "«{mau}» entrou sem o esquema certo",
        );
    }
    assert!(
        !autorizado(&sigilos, "alfa", &HeaderMap::new()),
        "pedido sem cabeçalho algum entrou",
    );
}

/// Sem porta publicada não há segredo que autorize ninguém, e um canal cujo token
/// ainda não nasceu também não. É a mesma guarda do [`crate::mcp::servidor`], que
/// nega um esperado vazio — aqui ela é o que impede a tela de mostrar uma URL de uma
/// porta que recusa tudo.
///
/// Mutação: fazer o `None` de [`super::autorizado`] devolver `true` — a tabela vazia
/// passa a autorizar qualquer cabeçalho, e o primeiro `assert` fica vermelho.
#[test]
fn sem_porta_publicada_ninguém_entra() {
    let vazia = sigilos(&[]);
    assert!(
        !autorizado(&vazia, "alfa", &cabecalho("Bearer qualquer")),
        "a tabela vazia autorizou um pedido",
    );

    let sem_token = sigilos(&[("alfa", "")]);
    assert!(
        !autorizado(&sem_token, "alfa", &cabecalho("Bearer ")),
        "um canal sem segredo autorizou o pedido sem segredo",
    );
}

/// A recusa é nomeada em dois lugares: o status diz a classe e o corpo diz o código e
/// o motivo. O motivo não pode ser a chave do catálogo — `tr` devolve a própria chave
/// quando o texto não existe, e «deu erro» passa verde em qualquer comparação que só
/// olhe que houve resposta.
///
/// Mutação: trocar `"message": mensagem, "code": codigo` por
/// `"message": codigo, "code": mensagem` em [`super::erro`] — o código deixaria de ser
/// o que o cliente lê e o motivo deixaria de ser texto.
#[tokio::test]
async fn a_recusa_diz_o_código_e_o_motivo() {
    assert_eq!(negado().status(), StatusCode::UNAUTHORIZED);

    let escrito = corpo(negado()).await;
    let no_corpo = escrito.get("error").and_then(Value::as_object).expect("há um erro");
    assert_eq!(no_corpo.get("code").and_then(Value::as_str), Some("invalid_token"));
    let motivo = no_corpo.get("message").and_then(Value::as_str).expect("há um motivo");
    assert!(!motivo.starts_with("erros."), "o motivo é a chave do catálogo: {motivo}");

    let vazio = erro(StatusCode::BAD_REQUEST, tr("erros.canalMensagemVazia", &[]), "empty_text");
    assert_eq!(vazio.status(), StatusCode::BAD_REQUEST);
    let escrito = corpo(vazio).await;
    let no_corpo = escrito.get("error").and_then(Value::as_object).expect("há um erro");
    assert_eq!(no_corpo.get("code").and_then(Value::as_str), Some("empty_text"));
    let motivo = no_corpo.get("message").and_then(Value::as_str).expect("há um motivo");
    assert!(!motivo.starts_with("erros."), "o motivo é a chave do catálogo: {motivo}");
}

/// O corpo que vem de fora é conferido antes de tocar no registro: `chave` sem dono e
/// `texto` sem pedido são dois corpos que não viram mensagem. A recusa da chave vazia
/// não é daqui — é do registro, em `a_chave_da_sessao_e_conferida`; o que se prova aqui
/// é a forma, que é a única parte deste corpo que a porta decide sozinha.
///
/// Mutação: fazer `chave: String` em [`super::Pedido`] ser `chave: Option<String>` —
/// o corpo sem chave passa a desserializar e a mensagem sem dono chega ao registro.
#[test]
fn o_pedido_sem_chave_nem_texto_nao_vira_mensagem() {
    let inteiro: Pedido =
        serde_json::from_str(r#"{"chave":"pessoa-1","texto":"olá"}"#).expect("corpo certo");
    assert_eq!(inteiro.chave, "pessoa-1");
    assert_eq!(inteiro.texto, "olá");

    for mau in [r#"{"texto":"olá"}"#, r#"{"chave":"pessoa-1"}"#, "{}", "nonsense"] {
        assert!(
            serde_json::from_str::<Pedido>(mau).is_err(),
            "«{mau}» virou mensagem sem os dois campos",
        );
    }
}