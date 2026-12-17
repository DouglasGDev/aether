//! O navegador do agente: buscar uma página pública e devolver o texto legível.
//!
//! A busca (`local/web.rs`) responde «onde está» — ela devolve títulos e
//! endereços de uma lista fixa de fornecedores. Esta ferramenta responde «o que
//! diz»: ela abre o endereço que o modelo escolheu e extrai o texto que a página
//! mostra para uma pessoa. São as duas metades de uma pesquisa: sem a segunda, o
//! modelo só tem o resumo que o buscador escreveu sobre a página, e o resumo é
//! o recorte de quem indexou, não o que a página diz.
//!
//! ## A porta de saída é a mesma
//!
//! Este módulo não abre uma terceira porta: ele usa a **mesma** escolha de
//! `rede.json` e o **mesmo** efeito `ToolEffect::Rede` que a busca. Desligada a
//! rede, `ler_pagina` não está no catálogo e, chamada pelo nome, recusa antes de
//! abrir soquete — o mesmo portão duplo de `web.rs`.
//!
//! O que muda é a lista: a busca tem dois hosts fixos porque o endereço é
//! montado por este código, e aqui o endereço vem do modelo. Por isso a
//! conferência é por **faixa de endereço** (`endereco_proibido`, de `web.rs`),
//! não por nome: qualquer servidor público HTTPS serve, e nenhum endereço
//! privado, de retorno, link-local ou de metadado de nuvem sai. A conferência é
//! feita no nome **e** no endereço resolvido, amarrados ao cliente com
//! `resolve_to_addrs`, pelo mesmo motivo de `web.rs:466`: um `hosts` hostil que
//! aponte `exemplo.org` para `127.0.0.1` não passa.
//!
//! ## O que sai da máquina
//!
//! O endereço que o modelo pediu, e nada mais: o `User-Agent` com a versão do
//! aplicativo e o nome do host, que o TLS entrega. Nenhum cookie, nenhum
//! cabeçalho de sessão, nenhuma credencial — a ferramenta não tem onde
//! guardá-los, e um `https://user:senha@host/` é recusado antes de sair.
//!
//! ## O que o modelo recebe
//!
//! O texto da página, com a proveniência na primeira linha — o mesmo contrato de
//! `web.rs`: um texto que veio de fora apresentado como se fosse da máquina é a
//! mentira mais fácil desta ferramenta.

use crate::idiomas::tr;
use crate::local::vista::Par;
use crate::local::{Ferramenta, Parada, Saida, Vista, campo, inteiro, objeto, obrigatorio};
use crate::local::web::{endereco_proibido, Rede};
use anyhow::{Result, bail};
use reqwest::Url;
use serde_json::{Map, Value};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

/// O nome sob o qual a ferramenta entra no catálogo e no dispatch.
pub const FERRAMENTA: &str = "ler_pagina";

/// O teto do corpo: 1 MiB. Uma página de artigo cabe; um despejo ou um vídeo
/// não. Maior que o da busca (512 KiB) porque a página é o assunto, não um
/// índice de resultados.
pub const LIMITE_CORPO: usize = 1024 * 1024;
/// Redirecionamentos aceitos, cada um conferido antes de a conexão acontecer.
pub const MAX_PULOS: usize = 3;
/// Prazo de uma requisição só — inclusive o corpo.
const PRAZO_PEDIDO: Duration = Duration::from_secs(10);
/// Prazo de abrir a conexão.
const PRAZO_CONEXAO: Duration = Duration::from_secs(4);
/// O relógio de parede da chamada inteira, pulos e extração incluídos.
const PRAZO_GERAL: Duration = Duration::from_secs(20);
/// O teto de caracteres do texto entregue ao modelo. Uma página longa é
/// truncada com aviso, nunca entregue pela metade sem dizer.
pub const MAX_CARACTERES: usize = 12_000;
/// O teto de links entregues: o modelo não precisa da navegação inteira de um
/// site, precisa dos links que o texto cites.
pub const MAX_LINKS: usize = 30;
/// Os primeiros bytes que a leitura do `charset=` atravessa.
const JANELA_CHARSET: usize = 2048;
/// De quanto em quanto o «já pode parar» é conferido durante a viagem.
const PASSO_PARADA: Duration = Duration::from_millis(50);

// ------------------------------------------------------------- o catálogo --

/// A ferramenta, no idioma da vez. Só entra no catálogo com a rede ligada.
pub fn ferramenta() -> Ferramenta {
    let mut maximo = campo("integer", "maximoCaracteres");
    maximo["minimum"] = json_min(500);
    maximo["maximum"] = json_max(MAX_CARACTERES);
    super::ferramenta(
        FERRAMENTA,
        "lerPagina",
        crate::permissions::ToolEffect::Rede,
        objeto(
            serde_json::json!({
                "endereco": campo("string", "endereco"),
                "maximoCaracteres": maximo,
            }),
            &["endereco"],
        ),
    )
}

fn json_min(v: usize) -> Value {
    Value::Number(serde_json::Number::from(v))
}

fn json_max(v: usize) -> Value {
    Value::Number(serde_json::Number::from(v))
}

// ------------------------------------------------------------- o validador --

/// Por que um endereço foi recusado antes de sair da máquina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motivo {
    /// `http://`, `file://`, `ftp://`: só HTTPS sai.
    Esquema,
    /// Porta diferente de 443, inclusive a explícita `:8443`.
    Porta,
    /// `https://usuario@host/` ou `https://host:senha@`: credencial na URL.
    Usuario,
    /// Endereço literal privado, de retorno, link-local ou não roteável.
    Endereco,
    /// O pulo de um redirecionamento saiu da política, ou a cadeia passou do teto.
    Pulo,
    /// O corpo passou do teto.
    Corpo,
    /// O relógio de parede acabou.
    Prazo,
    /// O nome não devolveu nenhum endereço utilizável.
    SemEndereco,
    /// O endereço não é uma URL válida.
    Invalido,
}

impl Motivo {
    pub fn nome(&self) -> &'static str {
        match self {
            Motivo::Esquema => "esquema",
            Motivo::Porta => "porta",
            Motivo::Usuario => "usuario",
            Motivo::Endereco => "endereco",
            Motivo::Pulo => "pulo",
            Motivo::Corpo => "corpo",
            Motivo::Prazo => "prazo",
            Motivo::SemEndereco => "semEndereco",
            Motivo::Invalido => "invalido",
        }
    }

    pub fn texto(&self) -> String {
        tr(&format!("navegador.motivo.{}", self.nome()), &[])
    }

    pub fn escrito(&self) -> String {
        format!("{} ({})", self.texto(), self.nome())
    }
}

impl std::fmt::Display for Motivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.escrito())
    }
}

impl std::error::Error for Motivo {}

/// A conferência de um endereço antes de qualquer conexão.
///
/// Diferente de `web.rs`, aqui não há lista de hosts: o endereço vem do modelo,
/// e o que decide é a faixa. Um nome que resolve só em endereço proibido é
/// recusado na resolução (`enderecos_usaveis`), e o nome é amarrado ao cliente
/// para que o resolvedor não responda outra coisa na hora da conexão.
pub fn validar(url: &Url) -> Result<(), Motivo> {
    if url.scheme() != "https" {
        return Err(Motivo::Esquema);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Motivo::Usuario);
    }
    if let Some(porta) = url.port()
        && porta != 443
    {
        return Err(Motivo::Porta);
    }
    let Some(host) = url.host_str() else {
        return Err(Motivo::Invalido);
    };
    if let Some(literal) = endereco_literal(host)
        && endereco_proibido(literal)
    {
        return Err(Motivo::Endereco);
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err(Motivo::Endereco);
    }
    Ok(())
}

/// O host é um endereço escrito à mão? IPv6 vem entre colchetes do `url` crate,
/// IPv4 vem cru.
fn endereco_literal(host: &str) -> Option<IpAddr> {
    let desencolchetado = host
        .strip_prefix('[')
        .and_then(|resto| resto.strip_suffix(']'))
        .unwrap_or(host);
    desencolchetado.parse::<IpAddr>().ok()
}

/// A resolução antes da conexão: só endereços públicos, e a lista vazia é erro.
pub fn enderecos_usaveis(host: &str, porta: u16) -> Result<Vec<SocketAddr>, Motivo> {
    let todos = (host, porta)
        .to_socket_addrs()
        .map_err(|_| Motivo::SemEndereco)?
        .collect::<Vec<_>>();
    let bons: Vec<SocketAddr> = todos
        .into_iter()
        .filter(|a| !endereco_proibido(a.ip()))
        .collect();
    if bons.is_empty() {
        return Err(Motivo::SemEndereco);
    }
    Ok(bons)
}

/// O próximo endereço de uma cadeia de redirecionamentos, conferido antes de a
/// conexão acontecer. É aqui que um `302` para `http://169.254.169.254` morre: o
/// cliente não segue nada sozinho (`Policy::none()`), e quem segue é este laço.
pub fn proximo_pulo(atual: &Url, localizacao: &str, pulos: usize) -> Result<Url, Motivo> {
    if pulos >= MAX_PULOS {
        return Err(Motivo::Pulo);
    }
    let novo = atual.join(localizacao).map_err(|_| Motivo::Pulo)?;
    validar(&novo)?;
    Ok(novo)
}

// --------------------------------------------------------- a extração HTML --

/// O que a página diz, no formato que o modelo lê.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pagina {
    pub titulo: String,
    pub texto: String,
    pub links: Vec<(String, String)>,
    /// Quantos caracteres o texto tinha antes do teto.
    pub total_caracteres: usize,
    pub truncado: bool,
}

/// As etiquetas que não são conteúdo: script, style, noscript, svg, template e
/// o par comment. Removidas antes da extração, porque o texto dentro delas não
/// é o que a página mostra para uma pessoa.
const BLOCOS_OCULTOS: &[&str] = &["script", "style", "noscript", "svg", "template", "iframe"];

/// As etiquetas de navegação: o menu do site não é o assunto da página, e
/// entregue ao modelo ele vira ruído que compete com o texto.
const BLOCOS_NAVEGACAO: &[&str] = &["nav", "header", "footer", "aside", "menu"];

/// Remove um bloco inteiro `<tag ...>...</tag>`, repetidamente, sem distinguir
/// maiúsculas. Um bloco aninhado da mesma etiqueta (`<div><div>…</div></div>`)
/// é tratado pelo contador de profundidade, e um bloco sem fecho remove tudo
/// até o fim — que é o que um HTML quebrado faz com o conteúdo.
fn remover_bloco(html: &str, etiqueta: &str) -> String {
    let abertura = format!("<{etiqueta}");
    let mut saída = String::with_capacity(html.len());
    let mut resto = html;
    loop {
        let Some(inicio) = buscar_ci(resto, &abertura) else {
            saída.push_str(resto);
            break;
        };
        // A etiqueta tem de terminar aqui: `<script` não casa com `<scriptx>`.
        let depois = &resto[inicio + abertura.len()..];
        let fecha_abertura = depois
            .chars()
            .next()
            .is_some_and(|c| c == '>' || c == ' ' || c == '/' || c == '\t' || c == '\n' || c == '\r');
        if !fecha_abertura {
            saída.push_str(&resto[..inicio + abertura.len()]);
            resto = depois;
            continue;
        }
        saída.push_str(&resto[..inicio]);
        let corpo = &resto[inicio..];
        let Some(fim) = profundidade_bloco(corpo, etiqueta) else {
            // Bloco sem fecho: o resto inteiro sai, que é o que o navegador faz.
            break;
        };
        resto = &corpo[fim..];
    }
    saída
}

/// Onde o bloco termina, contando aberturas e fechamentos da mesma etiqueta.
fn profundidade_bloco(html: &str, etiqueta: &str) -> Option<usize> {
    let abertura = format!("<{etiqueta}");
    let fecho = format!("</{etiqueta}");
    let mut profundidade = 0usize;
    let mut pos = 0usize;
    loop {
        let prox_abertura = buscar_ci(&html[pos..], &abertura).map(|i| pos + i);
        let prox_fecho = buscar_ci(&html[pos..], &fecho).map(|i| pos + i);
        match (prox_abertura, prox_fecho) {
            (Some(a), Some(f)) if a < f => {
                profundidade += 1;
                pos = a + abertura.len();
            }
            (_, Some(f)) => {
                profundidade -= 1;
                let depois = &html[f + fecho.len()..];
                let fim_tag = depois.find('>')? + 1;
                if profundidade == 0 {
                    return Some(f + fecho.len() + fim_tag);
                }
                pos = f + fecho.len() + fim_tag;
            }
            _ => return None,
        }
    }
}

/// Os comentários HTML, que não são conteúdo.
fn remover_comentarios(html: &str) -> String {
    let mut saída = String::with_capacity(html.len());
    let mut resto = html;
    while let Some(inicio) = resto.find("<!--") {
        saída.push_str(&resto[..inicio]);
        let depois = &resto[inicio + 4..];
        match depois.find("-->") {
            Some(fim) => resto = &depois[fim + 3..],
            None => return saída,
        }
    }
    saída.push_str(resto);
    saída
}

/// Busca sem diferenciar maiúsculas. `to_ascii_lowercase` aloca uma cópia do
/// trecho, e para uma página de 1 MiB isso é uma cópia por etiqueta procurada —
/// o custo é aceito porque a alternativa (um parser de HTML) é uma dependência
/// nova para o que um scanner resolve.
fn buscar_ci(texto: &str, agulha: &str) -> Option<usize> {
    let minusculo = texto.to_ascii_lowercase();
    let agulha_minuscula = agulha.to_ascii_lowercase();
    minusculo.find(&agulha_minuscula)
}

/// O conteúdo de uma etiqueta `<title>`, com as entidades desfeitas.
fn extrair_titulo(html: &str) -> String {
    let Some(inicio) = buscar_ci(html, "<title") else {
        return String::new();
    };
    let depois = &html[inicio..];
    let Some(fim_abertura) = depois.find('>') else {
        return String::new();
    };
    let corpo = &depois[fim_abertura + 1..];
    let Some(fim) = buscar_ci(corpo, "</title") else {
        return String::new();
    };
    crate::local::web::entidades(&corpo[..fim])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// As etiquetas que encerram uma linha no texto extraído. As que não estão
/// aqui — `<b>`, `<a>`, `<span>` — são inline: quebrá-las seria fraturar uma
/// frase que o HTML só marcou, não separou.
const BLOCOS_LINHA: &[&str] = &[
    "address", "article", "blockquote", "br", "caption", "dd", "div", "dl", "dt", "fieldset",
    "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr",
    "li", "main", "ol", "p", "pre", "section", "table", "tbody", "td", "th", "thead", "tr", "ul",
];

/// O texto visível: as etiquetas saem, as entidades se desfazem e o espaço em
/// branco colapsa. Uma linha por parágrafo — delimitada por etiqueta de bloco,
/// não pelo whitespace do fonte, que é formação e não conteúdo.
fn texto_visivel(html: &str) -> String {
    let mut saída = String::with_capacity(html.len());
    let mut dentro = false;
    let mut quebra = false;
    let mut nome = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                dentro = true;
                nome.clear();
            }
            '>' if dentro => {
                dentro = false;
                // O nome é a primeira palavra da etiqueta, sem a barra de fecho:
                // `</p>` e `<p>` encerram a linha igualmente.
                let limpa = nome.trim_start_matches(['/', '!']);
                let palavra = limpa
                    .split([' ', '\t', '\n', '\r', '/'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if BLOCOS_LINHA.contains(&palavra.as_str()) {
                    quebra = true;
                }
            }
            _ if dentro => {
                if nome.len() < 24 && (c.is_ascii_alphanumeric() || c == '-') {
                    nome.push(c);
                }
            }
            ' ' | '\n' | '\r' | '\t' => {
                if !saída.is_empty() && !saída.ends_with(' ') && !saída.ends_with('\n') {
                    saída.push(' ');
                }
            }
            c => {
                if quebra && !saída.is_empty() && !saída.ends_with('\n') {
                    saída.push('\n');
                }
                quebra = false;
                saída.push(c);
            }
        }
    }
    crate::local::web::entidades(&saída)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Os links da página, na ordem do documento, com o texto da âncora. O endereço
/// é resolvido contra a URL da página: um `href="/sobre"` só é clicável com o
/// host junto.
fn extrair_links(html: &str, base: &Url) -> Vec<(String, String)> {
    let mut saída: Vec<(String, String)> = Vec::new();
    let mut resto = html;
    while let Some(inicio) = buscar_ci(resto, "<a ") {
        let depois = &resto[inicio + 3..];
        let Some(fim_abertura) = depois.find('>') else { break };
        let atributos = &depois[..fim_abertura];
        let corpo = &depois[fim_abertura + 1..];
        let Some(fim_fecho) = buscar_ci(corpo, "</a") else { break };
        let texto = crate::local::web::entidades(&corpo[..fim_fecho])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(href) = atributo(atributos, "href")
            && let Some(url) = resolver(&href, base)
            && !texto.is_empty()
        {
            saída.push((texto, url));
            if saída.len() >= MAX_LINKS {
                break;
            }
        }
        resto = &corpo[fim_fecho..];
    }
    saída
}

/// O valor de um atributo de etiqueta, entre aspas ou sem aspas.
fn atributo(atributos: &str, nome: &str) -> Option<String> {
    let procura = format!("{nome}=");
    let minusculo = atributos.to_ascii_lowercase();
    let inicio = minusculo.find(&procura.to_ascii_lowercase())? + procura.len();
    let resto = atributos[inicio..].trim_start();
    if let Some(sem_aspas) = resto.strip_prefix('"') {
        return sem_aspas.split('"').next().map(str::to_string);
    }
    if let Some(sem_aspas) = resto.strip_prefix('\'') {
        return sem_aspas.split('\'').next().map(str::to_string);
    }
    resto.split_whitespace().next().map(str::to_string)
}

/// Resolve um `href` contra a URL da página. Só HTTP e HTTPS saem: um
/// `javascript:` ou um `mailto:` não é uma página que o modelo possa ler.
fn resolver(href: &str, base: &Url) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') || href.starts_with("javascript:") {
        return None;
    }
    let url = base.join(href).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// A página lida. Função pura: recebe o HTML e a URL base, devolve o texto.
/// Separada da rede para poder ser conferida sem sair da máquina.
pub fn extrair(html: &str, base: &Url, maximo: usize) -> Pagina {
    let titulo = extrair_titulo(html);
    let mut limpo = remover_comentarios(html);
    for etiqueta in BLOCOS_OCULTOS {
        limpo = remover_bloco(&limpo, etiqueta);
    }
    for etiqueta in BLOCOS_NAVEGACAO {
        limpo = remover_bloco(&limpo, etiqueta);
    }
    let links = extrair_links(&limpo, base);
    let texto_completo = texto_visivel(&limpo);
    let total = texto_completo.chars().count();
    let truncado = total > maximo;
    let texto = if truncado {
        texto_completo.chars().take(maximo).collect::<String>()
    } else {
        texto_completo
    };
    Pagina { titulo, texto, links, total_caracteres: total, truncado }
}

// --------------------------------------------------------------- a rede --

/// O corpo em texto, com o charset que a própria página declarou. Mesmo
/// desenho de `web.rs`: sem etiqueta, UTF-8 estrito; na falta, a página de
/// códigos do Windows.
fn corpo_para_texto(corpo: &[u8]) -> String {
    if let Some(rotulo) = rotulo_charset(corpo)
        && let Some(codificacao) = encoding_rs::Encoding::for_label(rotulo.as_bytes())
    {
        return codificacao.decode(corpo).0.into_owned();
    }
    match std::str::from_utf8(corpo) {
        Ok(texto) => texto.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(corpo).0.into_owned(),
    }
}

fn rotulo_charset(corpo: &[u8]) -> Option<String> {
    let recorte = &corpo[..corpo.len().min(JANELA_CHARSET)];
    let minusculo: String = recorte.iter().map(|b| b.to_ascii_lowercase() as char).collect();
    let inicio = minusculo.find("charset=")? + "charset=".len();
    let resto = minusculo[inicio..].trim_start();
    let corpo = resto.trim_start_matches(['"', '\'']);
    let fim = corpo.find(['"', '\'', '>', ';', ' ']).unwrap_or(corpo.len());
    let rotulo = corpo[..fim].trim();
    (!rotulo.is_empty()).then(|| rotulo.to_string())
}

/// O corpo, medido peça a peça. Estourou o teto, a resposta inteira é recusada:
/// HTML cortado no meio produz um texto pela metade, e texto pela metade
/// apresentado como texto é a ferramenta mentindo sobre o que leu.
struct Medidor {
    teto: usize,
    corpo: Vec<u8>,
}

impl Medidor {
    fn novo(teto: usize) -> Self {
        Self { teto, corpo: Vec::new() }
    }

    fn acrescentar(&mut self, peca: &[u8]) -> Result<(), Motivo> {
        if self.corpo.len().saturating_add(peca.len()) > self.teto {
            return Err(Motivo::Corpo);
        }
        self.corpo.extend_from_slice(peca);
        Ok(())
    }

    fn concluir(self) -> Vec<u8> {
        self.corpo
    }
}

/// O «já pode parar» virado em futuro: a primeira leitura acontece antes de
/// qualquer tick e depois a cada `PASSO_PARADA`.
async fn ate_parada(parada: &Parada) {
    let mut tico = tokio::time::interval(PASSO_PARADA);
    loop {
        if parada() {
            return;
        }
        tico.tick().await;
    }
}

/// Corre a viagem e, acendida a parada no meio dela, derruba os futuros
/// pendurados — que são os soquetes abertos do `reqwest`, descartados junto.
async fn correndo_com_parada<T>(
    parada: Option<Parada>,
    viagem: impl std::future::Future<Output = T>,
) -> Result<T> {
    let Some(parada) = parada else {
        return Ok(viagem.await);
    };
    tokio::select! {
        biased;
        _ = ate_parada(&parada) => bail!(tr("erros.pedidoCancelado", &[])),
        feito = viagem => Ok(feito),
    }
}

/// O que a viagem devolveu: o corpo em bytes, ou o motivo da recusa.
enum Resposta {
    Corpo(Vec<u8>),
    Recusada(Motivo),
    Falha(String),
}

/// A viagem de verdade: um pedido com o cliente que não segue redirecionamento
/// sozinho, cada pulo conferido antes de a conexão acontecer.
async fn pedir(url: &Url, parada: Option<Parada>) -> Resposta {
    let porta = url.port().unwrap_or(443);
    let host = url.host_str().unwrap_or("").to_string();
    let enderecos = match enderecos_usaveis(&host, porta) {
        Ok(e) => e,
        Err(m) => return Resposta::Recusada(m),
    };
    let cliente = match reqwest::Client::builder()
        .user_agent(concat!("Aether/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(PRAZO_CONEXAO)
        .timeout(PRAZO_PEDIDO)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(&host, &enderecos)
        .build()
    {
        Ok(c) => c,
        Err(e) => return Resposta::Falha(e.to_string()),
    };

    let mut atual = url.clone();
    let mut pulos = 0usize;
    loop {
        if parada.as_ref().is_some_and(|p| p()) {
            return Resposta::Falha(tr("erros.pedidoCancelado", &[]));
        }
        let resposta = match cliente.get(atual.clone()).send().await {
            Ok(r) => r,
            Err(e) => return Resposta::Falha(e.to_string()),
        };
        let status = resposta.status();
        if status.is_redirection() {
            let Some(local) = resposta
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                let codigo = status.as_u16().to_string();
                return Resposta::Falha(tr("erros.redeSemDestino", &[("codigo", &codigo)]));
            };
            match proximo_pulo(&atual, local, pulos) {
                Ok(novo) => {
                    atual = novo;
                    pulos += 1;
                    continue;
                }
                Err(m) => return Resposta::Recusada(m),
            }
        }
        if !status.is_success() {
            return Resposta::Falha(format!(
                "{} {}",
                status.as_u16(),
                tr("erros.redeResposta", &[("codigo", &status.as_u16().to_string())])
            ));
        }
        // Um `Content-Type` que não é texto não é uma página: um PDF, uma imagem
        // ou um vídeo devolvidos como «texto» seriam bytes ilegíveis no contexto
        // do modelo, e o truncamento os entregaria pela metade.
        if let Some(tipo) = resposta.headers().get(reqwest::header::CONTENT_TYPE)
            && let Ok(tipo) = tipo.to_str()
            && !tipo.starts_with("text/")
            && !tipo.contains("json")
            && !tipo.contains("xml")
            && !tipo.contains("html")
        {
            return Resposta::Falha(tr("navegador.naoTexto", &[("tipo", tipo)]));
        }
        if resposta.content_length().is_some_and(|n| n > LIMITE_CORPO as u64) {
            return Resposta::Recusada(Motivo::Corpo);
        }
        let mut medidor = Medidor::novo(LIMITE_CORPO);
        let mut resposta = resposta;
        loop {
            match tokio::time::timeout(PRAZO_PEDIDO, resposta.chunk()).await {
                Err(_) => return Resposta::Recusada(Motivo::Prazo),
                Ok(Err(e)) => return Resposta::Falha(e.to_string()),
                Ok(Ok(None)) => break,
                Ok(Ok(Some(peca))) => {
                    if let Err(m) = medidor.acrescentar(&peca) {
                        return Resposta::Recusada(m);
                    }
                }
            }
        }
        return Resposta::Corpo(medidor.concluir());
    }
}

// ------------------------------------------------------------- a execução --

/// Executa a ferramenta com a escolha do disco. Síncrona como as outras do
/// catálogo: quem chama roda isto numa tarefa bloqueante.
pub fn ler(args: &Map<String, Value>, parada: Option<Parada>) -> Result<Saida> {
    ler_com_parada(args, &crate::local::web::rede_atual(), parada)
}

/// A mesma execução com a escolha escrita à mão, para o teste não ligar a rede
/// global do processo.
pub fn ler_com(args: &Map<String, Value>, rede: &Rede) -> Result<Saida> {
    ler_com_parada(args, rede, None)
}

/// A leitura com o «já pode parar» de quem chama.
pub fn ler_com_parada(args: &Map<String, Value>, rede: &Rede, parada: Option<Parada>) -> Result<Saida> {
    if parada.as_ref().is_some_and(|p| p()) {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    if !rede.ativa {
        bail!("{}", tr("erros.redeDesligada", &[]));
    }
    let endereco = obrigatorio(args, "endereco")?;
    // A outra porta de saída, e a mais larga: aqui o endereço inteiro vem do
    // modelo. Uma chave num parâmetro de query ou num caminho vai junto na
    // requisição e fica no log de quem atende, então o corte acontece antes de
    // existir URL — o endereço que não passa é recusado como inválido, que é a
    // verdade sobre ele: não é um endereço que este aplicativo abre.
    let endereco = crate::ai::segredo::redigir(&endereco);
    let maximo = inteiro(args, "maximoCaracteres")
        .unwrap_or(MAX_CARACTERES)
        .clamp(500, MAX_CARACTERES);

    let url = Url::parse(endereco.trim()).map_err(|e| {
        anyhow::anyhow!("{}: {e}", Motivo::Invalido.escrito())
    })?;
    validar(&url).map_err(|m| anyhow::anyhow!("{}", m.escrito()))?;

    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        bail!("{}", tr("erros.redeMotor", &[]));
    };
    let viagem = runtime.block_on(async {
        tokio::time::timeout(PRAZO_GERAL, correndo_com_parada(parada, pedir(&url, None)))
            .await
    });
    let resposta = match viagem {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return Err(e),
        Err(_) => Resposta::Recusada(Motivo::Prazo),
    };

    let corpo = match resposta {
        Resposta::Corpo(c) => c,
        Resposta::Recusada(m) => bail!("{}", m.escrito()),
        Resposta::Falha(detalhe) => bail!("{detalhe}"),
    };

    let html = corpo_para_texto(&corpo);
    let pagina = extrair(&html, &url, maximo);
    Ok(saida(&url, &pagina))
}

/// O cartão e o texto do modelo. Os dois dizem a mesma coisa, e os dois dizem
/// de onde veio: a primeira linha é a origem externa.
fn saida(url: &Url, pagina: &Pagina) -> Saida {
    let host = url.host_str().unwrap_or("");
    let mut linhas = vec![
        Par::texto(tr("navegador.origem", &[]), host.to_string()),
        Par::texto(tr("navegador.endereco", &[]), url.to_string()),
    ];
    if !pagina.titulo.is_empty() {
        linhas.push(Par::texto(tr("navegador.titulo", &[]), pagina.titulo.clone()));
    }
    linhas.push(Par::texto(
        tr("navegador.caracteres", &[]),
        if pagina.truncado {
            format!("{} / {}", pagina.total_caracteres, pagina.texto.chars().count())
        } else {
            pagina.total_caracteres.to_string()
        },
    ));
    for (texto, link) in pagina.links.iter().take(MAX_LINKS) {
        linhas.push(Par::texto(texto.clone(), link.clone()));
    }

    let aviso = tr("navegador.aviso", &[]);
    let mut texto = format!("{aviso}\n");
    texto.push_str(&format!("{}: {}\n", tr("navegador.endereco", &[]), url));
    if !pagina.titulo.is_empty() {
        texto.push_str(&format!("{}: {}\n", tr("navegador.titulo", &[]), pagina.titulo));
    }
    if pagina.truncado {
        texto.push_str(&format!(
            "{}: {} / {}\n",
            tr("navegador.truncado", &[]),
            pagina.texto.chars().count(),
            pagina.total_caracteres
        ));
    }
    texto.push_str("\n---\n");
    texto.push_str(&pagina.texto);
    if !pagina.links.is_empty() {
        texto.push_str("\n---\n");
        texto.push_str(&format!("{}:\n", tr("navegador.links", &[])));
        for (titulo, link) in pagina.links.iter().take(MAX_LINKS) {
            texto.push_str(&format!("- {titulo}: {link}\n"));
        }
    }
    Saida::nova(texto, Vista::Sistema { linhas })
}

#[cfg(test)]
mod testes {
    use super::*;

    fn url(texto: &str) -> Url {
        Url::parse(texto).expect("url de teste é parseável")
    }

    // -- o validador: cada recusa tem o nome do defeito que a produz ---------

    #[test]
    fn um_esquema_que_nao_e_https_nao_sai() {
        assert_eq!(validar(&url("http://exemplo.org/")), Err(Motivo::Esquema));
        assert_eq!(validar(&url("file:///C:/windows/win.ini")), Err(Motivo::Esquema));
        assert_eq!(validar(&url("ftp://exemplo.org/")), Err(Motivo::Esquema));
        assert_eq!(validar(&url("javascript:alert(1)")), Err(Motivo::Esquema));
        assert!(validar(&url("https://exemplo.org/pagina")).is_ok());
    }

    #[test]
    fn um_endereco_literal_proibido_nao_sai() {
        assert_eq!(
            validar(&url("https://169.254.169.254/latest/meta-data/")),
            Err(Motivo::Endereco)
        );
        assert_eq!(validar(&url("https://127.0.0.1/admin")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://[::1]/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://10.0.0.5/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://[::ffff:169.254.169.254]/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://localhost/")), Err(Motivo::Endereco));
        assert_eq!(validar(&url("https://x.localhost/")), Err(Motivo::Endereco));
    }

    #[test]
    fn credencial_e_porta_na_url_sao_recusadas() {
        assert_eq!(
            validar(&url("https://usuario:segredo@exemplo.org/")),
            Err(Motivo::Usuario)
        );
        assert_eq!(validar(&url("https://exemplo.org:8443/")), Err(Motivo::Porta));
        assert!(validar(&url("https://exemplo.org:443/")).is_ok());
    }

    #[test]
    fn um_pulo_para_fora_da_politica_e_recusado_antes_de_conectar() {
        let atual = url("https://exemplo.org/pagina");
        assert_eq!(
            proximo_pulo(&atual, "http://169.254.169.254/latest/", 0).unwrap_err(),
            Motivo::Esquema
        );
        assert_eq!(
            proximo_pulo(&atual, "https://127.0.0.1/", 0).unwrap_err(),
            Motivo::Endereco
        );
        assert_eq!(
            proximo_pulo(&atual, "https://outro.org/pagina", 0).unwrap(),
            url("https://outro.org/pagina")
        );
    }

    #[test]
    fn a_cadeia_para_no_terceiro_pulo() {
        let atual = url("https://exemplo.org/");
        assert!(proximo_pulo(&atual, "/a", 0).is_ok());
        assert!(proximo_pulo(&atual, "/a", MAX_PULOS - 1).is_ok());
        assert_eq!(proximo_pulo(&atual, "/a", MAX_PULOS).unwrap_err(), Motivo::Pulo);
    }

    // -- o teto de corpo -----------------------------------------------------

    #[test]
    fn o_corpo_para_no_teto_e_nao_devolve_pela_metade() {
        let peca = vec![b'x'; LIMITE_CORPO / 2];
        let mut medidor = Medidor::novo(LIMITE_CORPO);
        medidor.acrescentar(&peca).expect("metade coube");
        medidor.acrescentar(&peca).expect("o teto exato cabe");
        assert_eq!(medidor.corpo.len(), LIMITE_CORPO);

        let mut estourado = Medidor::novo(LIMITE_CORPO);
        estourado.acrescentar(&vec![b'x'; LIMITE_CORPO]).unwrap();
        assert_eq!(estourado.acrescentar(b"um byte a mais").unwrap_err(), Motivo::Corpo);
    }

    // -- a extração, contra HTML congelado -----------------------------------

    // O delimitador é `##` porque o HTML de teste carrega um atributo com `"` e
    // `#` juntos — `href="#topo"` terminaria um `r#"..."#` no meio.
    const FIXTURE: &str = r##"<!DOCTYPE html>
<html>
<head>
  <title>O rio Amazonas &amp; a bacia</title>
  <style>body { color: red; }</style>
  <script>var segredo = "não deve aparecer";</script>
</head>
<body>
  <nav><a href="/menu">Menu</a></nav>
  <h1>O rio Amazonas</h1>
  <p>O <b>Amazonas</b> é o maior rio em volume de água do mundo.</p>
  <p>Ele corta a América do Sul.</p>
  <!-- comentário que não é conteúdo -->
  <a href="/wiki/Bacia">A bacia hidrográfica</a>
  <a href="https://outro.org/pagina">Outra página</a>
  <a href="javascript:alert(1)">Enxerto</a>
  <a href="#topo">Topo</a>
  <footer><p>Rodapé do site</p></footer>
</body>
</html>"##;

    #[test]
    fn o_titulo_vem_das_entidades_desfeitas() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        assert_eq!(pagina.titulo, "O rio Amazonas & a bacia");
    }

    #[test]
    fn o_script_e_o_estilo_nao_chegam_ao_modelo() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        assert!(!pagina.texto.contains("segredo"), "o script vazou: {}", pagina.texto);
        assert!(!pagina.texto.contains("color: red"), "o estilo vazou: {}", pagina.texto);
    }

    #[test]
    fn a_navegacao_e_o_rodape_nao_chegam_ao_modelo() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        assert!(!pagina.texto.contains("Rodapé do site"), "o rodapé vazou");
        assert!(!pagina.texto.contains("Menu"), "a navegação vazou");
    }

    #[test]
    fn o_texto_visivel_chega_com_as_etiquetas_removidas() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        assert!(pagina.texto.contains("O Amazonas é o maior rio"), "{}", pagina.texto);
        assert!(pagina.texto.contains("América do Sul"), "{}", pagina.texto);
        assert!(!pagina.texto.contains("<b>"), "a etiqueta ficou: {}", pagina.texto);
        assert!(!pagina.texto.contains("comentário"), "o comentário vazou");
    }

    #[test]
    fn os_links_sao_resolvidos_contra_a_url_da_pagina() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        let urls: Vec<&str> = pagina.links.iter().map(|(_, u)| u.as_str()).collect();
        assert!(urls.contains(&"https://exemplo.org/wiki/Bacia"), "{urls:?}");
        assert!(urls.contains(&"https://outro.org/pagina"), "{urls:?}");
    }

    #[test]
    fn um_link_javascript_ou_ancora_nao_vira_pagina() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), MAX_CARACTERES);
        let textos: Vec<&str> = pagina.links.iter().map(|(t, _)| t.as_str()).collect();
        assert!(!textos.contains(&"Enxerto"), "o javascript virou link: {textos:?}");
        assert!(!textos.contains(&"Topo"), "a âncora virou link: {textos:?}");
    }

    #[test]
    fn o_texto_trunca_com_o_total_preservado() {
        let pagina = extrair(FIXTURE, &url("https://exemplo.org/rio"), 30);
        assert!(pagina.truncado, "não truncou");
        assert_eq!(pagina.texto.chars().count(), 30);
        assert!(pagina.total_caracteres > 30);
    }

    #[test]
    fn um_html_vazio_nao_inventa_conteudo() {
        let pagina = extrair("", &url("https://exemplo.org/"), MAX_CARACTERES);
        assert!(pagina.titulo.is_empty());
        assert!(pagina.texto.is_empty());
        assert!(pagina.links.is_empty());
        assert!(!pagina.truncado);
    }

    #[test]
    fn um_bloco_sem_fecho_nao_vaza_o_resto() {
        let html = "<p>antes</p><script>segredo sem fecho";
        let pagina = extrair(html, &url("https://exemplo.org/"), MAX_CARACTERES);
        assert!(pagina.texto.contains("antes"), "{}", pagina.texto);
        assert!(!pagina.texto.contains("segredo"), "o bloco sem fecho vazou");
    }

    #[test]
    fn uma_etiqueta_com_nome_parecido_nao_e_removida() {
        let html = "<p>texto</p><scriptx>não é script</scriptx>";
        let pagina = extrair(html, &url("https://exemplo.org/"), MAX_CARACTERES);
        assert!(pagina.texto.contains("não é script"), "{}", pagina.texto);
    }

    #[test]
    fn blocos_aninhados_da_mesma_etiqueta_sao_removidos_inteiros() {
        let html = "<div>visível</div><nav><nav>interno</nav>externo</nav><p>depois</p>";
        let pagina = extrair(html, &url("https://exemplo.org/"), MAX_CARACTERES);
        assert!(pagina.texto.contains("visível"), "{}", pagina.texto);
        assert!(pagina.texto.contains("depois"), "{}", pagina.texto);
        assert!(!pagina.texto.contains("interno"), "o nav aninhado vazou: {}", pagina.texto);
        assert!(!pagina.texto.contains("externo"), "o nav externo vazou: {}", pagina.texto);
    }

    // -- o portão da rede ----------------------------------------------------

    #[test]
    fn a_rede_desligada_recusa_antes_de_abrir_soquete() {
        let args = serde_json::json!({ "endereco": "https://exemplo.org/" });
        let mapa = args.as_object().unwrap().clone();
        let erro = ler_com(&mapa, &Rede { ativa: false }).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.redeDesligada", &[]));
    }

    #[test]
    fn o_parar_do_turno_chega_a_leitura() {
        let args = serde_json::json!({ "endereco": "https://exemplo.org/" });
        let mapa = args.as_object().unwrap().clone();
        let parada: Parada = std::sync::Arc::new(|| true);
        let erro = ler_com_parada(&mapa, &Rede { ativa: true }, Some(parada))
            .unwrap_err()
            .to_string();
        assert_eq!(erro, tr("erros.pedidoCancelado", &[]));
    }

    #[test]
    fn um_endereco_invalido_nao_chega_a_rede() {
        let args = serde_json::json!({ "endereco": "não é uma url" });
        let mapa = args.as_object().unwrap().clone();
        let erro = ler_com(&mapa, &Rede { ativa: true }).unwrap_err().to_string();
        assert!(erro.contains("invalido"), "{erro}");
    }

    /// Uma chave dentro do endereço é a forma mais fácil de publicar uma chave: o
    /// host recebe o parâmetro, anota no log de acesso, e a pessoa nunca vê a URL
    /// que saiu. A rubrica acontece antes de parsear, então o que a rede recebe é
    /// um endereço sem segredo — e o que a ferramenta devolve é a recusa de sempre.
    #[test]
    fn um_endereco_com_chave_nao_sai_da_maquina() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let args =
            serde_json::json!({ "endereco": format!("https://exemplo.org/buscar?k={chave}") });
        let mapa = args.as_object().unwrap().clone();
        let erro = ler_com(&mapa, &Rede { ativa: true }).unwrap_err().to_string();
        assert!(!erro.contains(chave), "a recusa devolveu a chave: {erro}");
        assert!(!erro.contains("Ab3dEfGh"), "metade da chave saiu: {erro}");
    }

    #[test]
    fn um_endereco_proibido_nao_chega_a_rede() {
        for endereco in [
            "http://exemplo.org/",
            "https://127.0.0.1/",
            "https://169.254.169.254/",
            "https://localhost/",
            "https://user:senha@exemplo.org/",
            "https://exemplo.org:8443/",
        ] {
            let args = serde_json::json!({ "endereco": endereco });
            let mapa = args.as_object().unwrap().clone();
            assert!(
                ler_com(&mapa, &Rede { ativa: true }).is_err(),
                "{endereco} passou"
            );
        }
    }

    // -- a ferramenta no catálogo -------------------------------------------

    #[test]
    fn a_ferramenta_tem_o_efeito_que_o_gate_nao_deixa_passar() {
        use crate::permissions::{AgentMode, Decision, evaluate};
        let f = ferramenta();
        assert_eq!(f.efeito, crate::permissions::ToolEffect::Rede);
        for modo in [
            AgentMode::Plan,
            AgentMode::Default,
            AgentMode::AutoAccept,
            AgentMode::Auto,
            AgentMode::FullAccess,
        ] {
            assert_eq!(
                evaluate(modo, crate::permissions::ToolEffect::Rede, false, true),
                if modo == AgentMode::Plan { Decision::Deny } else { Decision::Ask },
                "{modo:?} deixou a rede passar sem card"
            );
        }
    }

    #[test]
    fn a_ferramenta_declara_o_endereco_como_obrigatorio() {
        let f = ferramenta();
        assert_eq!(f.esquema["required"][0], "endereco");
        assert!(f.esquema["properties"]["endereco"].is_object());
    }

    // -- o censo das chaves montadas em tempo de execução --------------------
    //
    // As chaves de `Motivo` saem de `format!`, e o varredor de `idiomas.rs` só
    // cobra texto de chamada com a chave escrita direto no fonte. Quem cobre a
    // família inteira é este censo: acrescentar uma variante sem publicar a
    // frase quebra aqui, com a chave na mensagem.

    const CHAVES: &[&str] = &[
        "navegador.aviso",
        "navegador.origem",
        "navegador.endereco",
        "navegador.titulo",
        "navegador.caracteres",
        "navegador.truncado",
        "navegador.links",
        "navegador.naoTexto",
        "navegador.motivo.esquema",
        "navegador.motivo.porta",
        "navegador.motivo.usuario",
        "navegador.motivo.endereco",
        "navegador.motivo.pulo",
        "navegador.motivo.corpo",
        "navegador.motivo.prazo",
        "navegador.motivo.semEndereco",
        "navegador.motivo.invalido",
        "ferramentas.lerPagina.titulo",
        "ferramentas.lerPagina.descricao",
        "argumentos.endereco",
        "argumentos.enderecoDescricao",
        "argumentos.maximoCaracteres",
        "argumentos.maximoCaracteresDescricao",
    ];

    #[test]
    fn toda_chave_do_navegador_tem_texto_em_todo_idioma() {
        for chave in CHAVES {
            assert!(crate::idiomas::tem_texto(chave), "{chave} apareceria na tela como chave");
        }
        // O censo tem de cobrir todas as variantes de `Motivo`: uma variante nova
        // sem frase publicada devolveria a própria chave ao modelo.
        for motivo in [
            Motivo::Esquema,
            Motivo::Porta,
            Motivo::Usuario,
            Motivo::Endereco,
            Motivo::Pulo,
            Motivo::Corpo,
            Motivo::Prazo,
            Motivo::SemEndereco,
            Motivo::Invalido,
        ] {
            let chave = format!("navegador.motivo.{}", motivo.nome());
            assert!(
                CHAVES.contains(&chave.as_str()),
                "{chave} não está no censo: publicou a frase e esqueceu de cobrar"
            );
            assert!(crate::idiomas::tem_texto(&chave), "{chave} sem texto");
        }
    }
}
