//! A redação canônica de segredo: um único conjunto de formas, aplicado em todo
//! sumidouro.
//!
//! O texto que uma ferramenta devolve entra no prompt do modelo, no depósito de
//! resultados longos, no registro de ações e, no caso do servidor MCP publicado,
//! em log. Um conjunto de formas por sumidouro é a garantia de que um segredo que
//! o modelo nunca viu aparece no arquivo de log — que é exatamente como um segredo
//! é lido de volta por quem não devia. Este módulo é a porta única: [`redigir`]
//! para o que vai ser mostrado ou enviado, [`formas`] para o que vai ser
//! registrado.
//!
//! Uma escolha deliberada sobre o modelo de referência: as formas são reconhecidas
//! por varredura do próprio texto, sem `regex`. O motivo não é gosto — é que os
//! três testes de fronteira que separam uma chave de um identificador (o `:` do
//! token de bot, a palavra inteira antes de um rótulo, o limite de um número de
//! cartão) pedem inspeção de vizinhança, e a crate `regex` não tem look-around.
//! Fazer em mãos o que a expressão faria mal é o caminho mais curto para um falso
//! positivo que esconde um dado legítimo do modelo sem ninguém saber.
//!
//! O cofre ([`registrar_valor`]) cobre o que nenhuma forma sabe: o valor real das
//! chaves que *este* aplicativo guarda. Uma chave do dono não precisa ter formato
//! de chave do OpenAI para não sair da máquina.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// O que entra no lugar de um segredo. É terminal de propósito: não há tabela de
/// placeholders, nenhum caminho devolve o valor original, e por isso um modelo que
/// tentar usar o que vê não tem com o que voltar.
pub const MARCA: &str = "[redigido]";

/// A classe do que foi reconhecido. O registro de ações guarda isto, e nunca o
/// byte: saber que havia um cartão ali é uma coisa; guardar o cartão é outra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forma {
    ChaveProvedor,
    TokenJwt,
    ChavePrivada,
    TokenTelegram,
    SenhaRotulada,
    CodigoDescarte,
    CartaoBancario,
    ValorDoCofre,
}

impl Forma {
    /// Nome da máquina, estável, para o histórico. Não passa por tradução: o
    /// registro é lido por ferramenta, e uma forma que muda de nome a cada idioma
    /// não agrupa nada.
    pub const fn nome(&self) -> &'static str {
        match self {
            Forma::ChaveProvedor => "chave-provedor",
            Forma::TokenJwt => "token-jwt",
            Forma::ChavePrivada => "chave-privada",
            Forma::TokenTelegram => "token-telegram",
            Forma::SenhaRotulada => "senha-rotulada",
            Forma::CodigoDescarte => "codigo-descarte",
            Forma::CartaoBancario => "cartao-bancario",
            Forma::ValorDoCofre => "valor-do-cofre",
        }
    }
}

/// Onde a forma foi vista. `desde` é inclusivo e `ate` exclusivo, em índices de
/// byte do texto de entrada — os mesmos índices que o despejo já usa para cortar
/// corpo, e por isso sempre caem numa fronteira de caractere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marca {
    pub forma: Forma,
    pub desde: usize,
    pub ate: usize,
}

/// O cofre de valores conhecidos: as chaves que o próprio aplicativo carrega.
/// Fica num `HashSet` e não numa varredura de ambiente, porque o Aether tem cofre
/// DPAPI de verdade — os valores reais estão a uma chamada de distância, e o
/// ambiente de um processo grafado em janela é um lugar péssimo para procurar a
/// própria chave.
fn cofre() -> &'static Mutex<HashSet<String>> {
    static COFRE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    COFRE.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Quanto precisa ter um valor para valer a pena rubricá-lo em todo o texto.
/// Abaixo disto, uma "chave" de seis letras corta prosa legítima: o preço de
/// esconder demais é um modelo que responde torto e ninguém entende por quê.
const VALOR_MINIMO: usize = 8;

/// Registra um segredo conhecido. Chamado por quem abre o cofre (chave de
/// provedor remoto, senha de banco, token do servidor MCP) uma vez por valor.
/// Repetir é barato.
pub fn registrar_valor(valor: &str) {
    if valor.trim().len() < VALOR_MINIMO {
        return;
    }
    crate::state::trava_estado(cofre()).insert(valor.to_string());
}

/// Esquece um valor, para o caminho em que o dono apaga a chave. Sem isto, uma
/// chave revogada continuaria rubricada para sempre e o histórico deixaria de
/// mostrar o que mostrou.
pub fn esquecer_valor(valor: &str) {
    crate::state::trava_estado(cofre()).remove(valor);
}

/// O cofre inteiro, do mais longo ao mais curto. Ordenar por tamanho é o que faz
/// um valor que é parte de outro não abrir um buraco no meio da rubrica do
/// primeiro.
fn valores_cofre() -> Vec<String> {
    let mut lista: Vec<String> =
        crate::state::trava_estado(cofre()).iter().cloned().collect();
    lista.sort_by_key(|v| std::cmp::Reverse(v.len()));
    lista
}

// ---------------------------------------------------------------------------
// Primitivas de varredura
// ---------------------------------------------------------------------------

fn corpo_valido(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

fn e_letra_ou_digito(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

/// Byte UTF-8 de continuação? Um texto com acento tem de atravessar as guardas de
/// fronteira como corpo, nunca como separador: os delimitadores que importam aqui
/// são todos ASCII, e um byte acima de 0x7F jamais será igual a um deles.
fn e_continuacao(c: u8) -> bool {
    c >= 0x80
}

/// O primeiro índice de `hoje`, a partir de `desde`, onde `agulha` aparece.
fn find(hoje: &[u8], agulha: &[u8], desde: usize) -> Option<usize> {
    if desde >= hoje.len() || agulha.is_empty() {
        return None;
    }
    hoje[desde..].windows(agulha.len()).position(|j| j == agulha).map(|p| p + desde)
}

/// Minúsculas que preservam o tamanho do texto. `to_lowercase` não preserva:
/// `İ` vira duas letras, e todos os índices de byte que a rubrica devolve
/// passariam a apontar para o lugar errado. Como todo rótulo reconhecido é ASCII,
/// basta descer o ASCII — o resto passa pelo mapa byte a byte, intacto.
fn ascii_minusculo(texto: &str) -> Vec<u8> {
    texto.bytes().map(|b| b.to_ascii_lowercase()).collect()
}

// ---------------------------------------------------------------------------
// Formas com prefixo conhecido
// ---------------------------------------------------------------------------

/// O prefixo que denuncia uma chave com forma conhecida, e o piso do corpo depois
/// dele. `gh` fica de fora de propósito: é raiz de palavra comum, e um corpo longo
/// atrás disso não é sinal de nada. As famílias de prefixo separadas por hífen e
/// por sublinhado são fabricantes diferentes — OpenAI e NVIDIA escrevem `sk-`,
/// Stripe escreve `sk_live_` — e nenhuma das duas formas implica a outra.
const PREFIXADOS: &[(&str, usize)] = &[
    ("sk-", 16),
    ("rk-", 16),
    ("pk-", 16),
    ("sk_live_", 16),
    ("sk_test_", 16),
    ("rk_live_", 16),
    ("rk_test_", 16),
    ("pk_live_", 16),
    ("pk_test_", 16),
    ("nvapi-", 20),
    ("rm-", 16),
    ("AIza", 30),
    ("AKIA", 16),
    ("xoxa-", 10),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("xoxr-", 10),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
];

/// O corpo de um token com prefixo: `minimo` é o piso que o fabricante impõe.
/// Não há teto: um corpo mais longo que o do exemplo do fabricante continua sendo
/// corpo de chave, e o teto é justamente o que uma expressão fixa erraria.
fn corpo_apos(b: &[u8], inicio: usize, minimo: usize) -> Option<usize> {
    let mut fim = inicio;
    while fim < b.len() && corpo_valido(b[fim]) {
        fim += 1;
    }
    (fim - inicio >= minimo).then_some(fim)
}

/// Todas as formas de chave com prefixo conhecido, incluindo o token do bot do
/// Telegram — o único caso em que o separador é um dois-pontos interno — e o JWT,
/// que é a única coisa que começa com os três bytes de `{"`.
fn procurar_prefixados(b: &[u8], out: &mut Vec<Marca>) {
    let mut i = 0usize;
    while i < b.len() {
        // Um prefixo no meio de uma palavra não é um prefixo: `osk-` não é `sk-`.
        if i > 0 && corpo_valido(b[i - 1]) {
            i += 1;
            continue;
        }
        for (prefixo, minimo) in PREFIXADOS {
            let pb = prefixo.as_bytes();
            if !b[i..].starts_with(pb) {
                continue;
            }
            if let Some(fim) = corpo_apos(b, i + pb.len(), *minimo) {
                out.push(Marca { forma: Forma::ChaveProvedor, desde: i, ate: fim });
            }
        }
        // O token do Telegram: `123456789:AAH...`. Os dois-pontos não são corpo
        // válido, então ele não sai do laço acima — e não existe outra forma
        // conhecida com dígitos, dois-pontos e um `AA` juntos.
        if b[i].is_ascii_digit() {
            let mut f = i;
            while f < b.len() && b[f].is_ascii_digit() {
                f += 1;
            }
            if (8..=10).contains(&(f - i))
                && f + 2 < b.len()
                && b[f] == b':'
                && b[f + 1] == b'A'
                && b[f + 2] == b'A'
            {
                if let Some(fim) = corpo_apos(b, f + 1, 32) {
                    out.push(Marca { forma: Forma::TokenTelegram, desde: i, ate: fim });
                }
            }
            // A corrida de dígitos inteira já foi julgada: pular até o fim dela é
            // o que impede um número de cem mil algarismos de custar cem mil
            // varreduras.
            i = f;
            continue;
        }
        if b[i..].starts_with(b"eyJ") {
            if let Some(fim) = tres_partes(b, i) {
                out.push(Marca { forma: Forma::TokenJwt, desde: i, ate: fim });
            }
        }
        i += 1;
    }
}

/// Três segmentos base64url separados por ponto, com pelo menos dez caracteres
/// cada. A assinatura costuma ter 43; exigir dez nos três tira o falso positivo de
/// um identificador pontuado que comece com `eyJ`.
fn tres_partes(b: &[u8], desde: usize) -> Option<usize> {
    let mut partes = 0usize;
    let mut i = desde;
    let mut inicio = i;
    while i <= b.len() {
        if i == b.len() || b[i] == b'.' {
            if i - inicio < 10 {
                return None;
            }
            partes += 1;
            if i == b.len() {
                break;
            }
            inicio = i + 1;
        } else if !(corpo_valido(b[i]) || e_continuacao(b[i])) {
            return None;
        }
        i += 1;
    }
    (partes == 3).then_some(i)
}

/// O bloco de uma chave privada: a forma mais larga que existe, corpo inteiro em
/// base64 linha após linha.
fn procurar_pem(b: &[u8], out: &mut Vec<Marca>) {
    let mut busca = 0usize;
    while let Some(posicao) = find(b, b"-----BEGIN ", busca) {
        // Só chaves privadas. Um certificado público aparece em todo log de TLS e
        // rubricá-lo tiraria do modelo a única coisa que explica a falha.
        let rotulo = &b[posicao + 11..(posicao + 43).min(b.len())];
        if find(rotulo, b"PRIVATE KEY", 0).is_none() {
            busca = posicao + 1;
            continue;
        }
        // O rodapé é `-----END <mesmo rotulo>-----`, e o `-----` que a busca
        // acabou de achar é o que ABRE o rodapé: o fechamento está depois do
        // nome, e parar no primeiro traço cortaria a rubrica no meio da palavra.
        let fim = find(b, b"-----END ", posicao)
            .and_then(|p| find(b, b"-----", p + 9))
            .map(|p| p + 5)
            // Sem rodapé o bloco foi truncado no meio da transcrição, e o corpo
            // que sobra é segredo tanto quanto o inteiro.
            .unwrap_or(b.len());
        out.push(Marca { forma: Forma::ChavePrivada, desde: posicao, ate: fim });
        busca = fim.max(posicao + 1);
    }
}

// ---------------------------------------------------------------------------
// Rótulos escritos à mão
// ---------------------------------------------------------------------------

/// Os rótulos que anunciam um segredo escrito à mão. `senha` e `password` vêm
/// antes de `pin` na lista porque um valor curto atrás de `pin` é mais
/// frequentemente uma nota de texto do que uma credencial — o piso de tamanho e a
/// lista de valores neutros fazem o resto.
///
/// As três grafias de chave de API (`api key`, `apikey`, `api_key`) estão aqui de
/// propósito: a primeira é como uma pessoa escreve num chat, a segunda como um
/// arquivo `.env` nomeia, e a terceira como um corpo JSON nomeia o campo. O redator
/// lê os três sumidouros — conversa, arquivo de configuração e argumento de
/// ferramenta — e um deles existir sem as outras duas é o campo passando limpo.
const ROTULOS: &[&str] = &[
    "senha",
    "password",
    "passwd",
    "passcode",
    "pwd",
    "cvv",
    "cvc",
    "segredo",
    "secret",
    "api key",
    "apikey",
    "api_key",
    "chave de api",
    "access token",
    "auth token",
    "token de acesso",
    "token",
    "pin",
];

/// O que aparece depois de um rótulo e não é credencial nenhuma: a mensagem de
/// erro de um formulário, o texto de um placeholder. Rubricar isto é o assistente
/// mentir que viu um segredo — e o custo da mentira é a tarefa legítima que para.
const NEUTROS: &[&str] = &[
    "required",
    "mandatory",
    "obrigatoria",
    "obrigatorio",
    "necessaria",
    "necessario",
    "invalid",
    "invalido",
    "invalida",
    "wrong",
    "incorreto",
    "incorreta",
    "incorrect",
    "esquecida",
    "esquecido",
    "esqueci",
    "reset",
    "redefinida",
    "redefinido",
    "changed",
    "mudou",
    "atualize",
    "atualizada",
    "alterada",
    "vazia",
    "vazio",
    "null",
    "none",
    "undefined",
    "true",
    "false",
    "exemplo",
    "example",
    "placeholder",
    "yourpassword",
    "password",
    "senha",
    "sua",
    "minha",
    "nova",
    "antiga",
];

/// O que pode se interpor entre o rótulo e o valor sem quebrar o campo: uma
/// cópula de uma palavra só. Duas cópulas seguidas ("a senha era a antiga") deixam
/// de ser um campo e voltam a ser prosa.
const COPULAS: &[&str] = &["is", "é", "e", "está", "esta", "for", "era", "seja"];

fn procurar_rotulados(b: &[u8], out: &mut Vec<Marca>) {
    for rotulo in ROTULOS {
        let rb = rotulo.as_bytes();
        let mut busca = 0usize;
        while let Some(posicao) = find(b, rb, busca) {
            busca = posicao + rb.len();
            // A palavra inteira: `pintura` não é `pin`, e `tokenizar` não é `token`.
            if posicao > 0 && e_letra_ou_digito(b[posicao - 1]) {
                continue;
            }
            // Um hífen colado antes do rótulo denuncia identificador kebab, não
            // frase: `Zk9x-senha-do-postgres` é um nome de variável, e rubricar o
            // rabo dele tiraria do modelo a string que ele precisava usar.
            if posicao > 0 && b[posicao - 1] == b'-' {
                continue;
            }
            let depois = posicao + rb.len();
            if depois < b.len() && e_letra_ou_digito(b[depois]) {
                continue;
            }
            let Some(inicio_valor) = separador_ate_valor(b, depois) else { continue };
            let Some(fim_valor) = valor_ate(b, inicio_valor) else { continue };
            let valor = &b[inicio_valor..fim_valor];
            // Rubrica só tem sentido se há campo do outro lado do separador: um
            // `senha:` em branco é formulário vazio, não segredo escondido.
            if valor.len() < 3 || valor_neutra(valor) {
                continue;
            }
            // Um valor que é só letras e curto é a próxima palavra da frase, não
            // uma credencial. O piso baixo demais aqui corta o texto que o modelo
            // precisava ler; o alto demais deixa a senha passar.
            if valor.len() < 8 && !valor_parece_campo(valor) {
                continue;
            }
            out.push(Marca { forma: Forma::SenhaRotulada, desde: inicio_valor, ate: fim_valor });
        }
    }
}

/// Dobra os acentos que existem em português e espanhol. A lista de valores
/// neutros é escrita sem eles, e o texto rubricado nunca é reescrito: só a chave
/// de comparação muda. Sem esta dobra, "senha é obrigatória" sobrevivia à lista
/// porque `ó` não é `o`.
fn sem_acento(texto: &str) -> String {
    texto
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            outro => outro,
        })
        .collect()
}

fn valor_neutra(valor: &[u8]) -> bool {
    let limpa: Vec<u8> = valor
        .iter()
        .copied()
        .filter(|c| !matches!(c, b'.' | b',' | b'!' | b'?' | b'"' | b'\'' | b'`'))
        .collect();
    let palavra = sem_acento(&String::from_utf8_lossy(&limpa)).to_lowercase();
    let palavra = palavra.trim();
    NEUTROS.iter().any(|n| *n == palavra)
}

/// Um campo de verdade tem dígito, sinal de chave gerada ou caixa misturada. Uma
/// palavra só de letras minúsculas é a próxima palavra da frase — "a senha fica no
/// cofre".
fn valor_parece_campo(valor: &[u8]) -> bool {
    let mut caixa_alta = false;
    for &c in valor {
        if c.is_ascii_digit()
            || matches!(c, b'-' | b'_' | b'@' | b'#' | b'$' | b'%' | b'*' | b'/' | b'+' | b'=' | b'!')
        {
            return true;
        }
        if c.is_ascii_uppercase() {
            caixa_alta = true;
        }
    }
    caixa_alta
}

/// Pula o separador (ou a cópula) entre o rótulo e o valor. Devolve `None` quando
/// os dois não estão colados o suficiente para serem um campo.
fn separador_ate_valor(b: &[u8], desde: usize) -> Option<usize> {
    // Uma aspas fecha a chave antes do separador, e é assim que o campo chega em JSON:
    // `"senha":"CaixaPostal123"`. Sem isto o redator reconhece a senha escrita à mão
    // num texto e deixa passar a que veio num argumento de ferramenta — que é justo
    // onde o registro de ações olha.
    let desde = match b.get(desde) {
        Some(b'"' | b'\'' | b'`') => desde + 1,
        _ => desde,
    };
    let com_espaco = pula_espacos(b, desde);
    let havia_espaco = com_espaco > desde;
    let i = com_espaco;
    if i >= b.len() {
        return None;
    }
    if matches!(b[i], b':' | b'=') {
        return Some(valor_apos_pular(b, pula_espacos(b, i + 1)));
    }
    if b[i] == b'-' {
        // O hífen é o separador ambíguo: `cvv-9182` e `token - abc123` são campos,
        // `senha-do-postgres` é uma palavra composta. O que decide é o espaço de
        // um lado ou o algarismo do outro, e nada mais.
        if !havia_espaco && !(i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            return None;
        }
        return Some(valor_apos_pular(b, pula_espacos(b, i + 1)));
    }
    // Travessão tipográfico — en dash (U+2013) e em dash (U+2014), três bytes cada.
    // Não cabe num literal de byte, que só aceita ASCII.
    for travessao in ["\u{2013}".as_bytes(), "\u{2014}".as_bytes()] {
        if b[i..].starts_with(travessao) {
            return Some(valor_apos_pular(b, pula_espacos(b, i + travessao.len())));
        }
    }
    for copula in COPULAS {
        let cb = copula.as_bytes();
        if !b[i..].starts_with(cb) {
            continue;
        }
        let depois = i + cb.len();
        if depois < b.len()
            && (e_letra_ou_digito(b[depois]) || b[depois] == b'-' || e_continuacao(b[depois]))
        {
            continue;
        }
        return Some(valor_apos_pular(b, pula_espacos(b, depois)));
    }
    None
}

/// A posição onde o valor começa, depois de pular o separador. Uma aspas abre o valor
/// dum campo escrito em JSON ou YAML — `"senha":"CaixaPostal123"` — e não é parte dele:
/// `valor_ate` já fecha o campo na aspas que o encerra, então deixá-la aqui fora faria o
/// valor ter zero bytes e o rótulo não rubricar nada. Uma aspas sem nada depois também
/// não inventa campo.
fn valor_apos_pular(b: &[u8], mut i: usize) -> usize {
    if matches!(b.get(i), Some(b'"' | b'\'' | b'`')) {
        i += 1;
    }
    i
}

fn pula_espacos(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

/// O valor de um campo: até o primeiro espaço, vírgula ou ponteiro que feche a
/// frase.
fn valor_ate(b: &[u8], desde: usize) -> Option<usize> {
    let mut i = desde;
    while i < b.len() {
        let c = b[i];
        if e_continuacao(c) {
            i += 1;
            continue;
        }
        if (c as char).is_ascii_whitespace()
            || matches!(c, b',' | b';' | b'"' | b'\'' | b')' | b']' | b'}')
        {
            break;
        }
        i += 1;
    }
    (i > desde).then_some(i)
}

// ---------------------------------------------------------------------------
// Códigos de uso único e números de cartão
// ---------------------------------------------------------------------------

/// As palavras que anunciam um código de uso único. O código em si é só dígitos:
/// sem uma destas por perto, um número de quatro algarismos é um ano, um preço, ou
/// o final de um telefone.
const CONTEXTOS_OTP: &[&str] = &[
    "otp",
    "one-time",
    "onetime",
    "verification",
    "verificação",
    "confirmacao",
    "confirmação",
    "confirmation",
    "code",
    "codigo",
    "código",
    "security",
    "seguranca",
    "segurança",
    "auth",
    "authorization",
    "login",
    "sign-in",
    "signin",
];

/// O que pode se interpor entre o contexto e os dígitos e não significa nada.
const COPLAS: &[&str] = &["is", "é", "e", "de", "do", "da", "to", "o", "a", "for", "the", "your", "seu", "sua"];

fn procurar_codigos(b: &[u8], out: &mut Vec<Marca>) {
    let mut i = 0usize;
    while i < b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && b[i - 1].is_ascii_digit()) {
            i += 1;
            continue;
        }
        let mut f = i;
        while f < b.len() && b[f].is_ascii_digit() {
            f += 1;
        }
        // Um número mais longo que oito dígitos é telefone, ID ou valor: o código
        // de uso único tem entre quatro e oito, e passar do teto é como o corte
        // silencioso de um pedido de compra vira `[redigido]` num log.
        let dentro_de_palavra = (i > 0 && e_letra_ou_digito(b[i - 1]))
            || (f < b.len() && b[f].is_ascii_alphabetic());
        if (4..=8).contains(&(f - i)) && !dentro_de_palavra && contexto_antes(b, i) {
            out.push(Marca { forma: Forma::CodigoDescarte, desde: i, ate: f });
        }
        i = f;
    }
}

/// A palavra que fecha a janela antes dos dígitos é um contexto de código?
fn contexto_antes(b: &[u8], desde: usize) -> bool {
    // A janela não atravessa linha: um contexto três linhas acima não é contexto,
    // é sorteio. A volta é limitada a sessenta e quatro bytes de propósito —
    // varrer a linha inteira para trás a cada corrida de dígitos é o que transforma
    // um log numerado em uma espera quadrática.
    let inicio = inicio_da_linha(b, desde);
    contexto_ultimo(ultima_palavra(&b[inicio..desde], JANELA))
}

const JANELA: usize = 60;

/// Onde começa a linha que contém `desde`, ou os últimos `JANELA` bytes quando a
/// linha é mais longa que isso.
fn inicio_da_linha(b: &[u8], desde: usize) -> usize {
    for (p, c) in b[..desde].iter().rev().take(JANELA + 4).enumerate() {
        if *c == b'\n' || *c == b'\r' {
            return desde - p;
        }
    }
    desde.saturating_sub(JANELA)
}

/// A última palavra significativa antes de `desde`, com separadores e cópulas
/// removidos. "seu código é 4821" precisa de duas voltas, e o teto de quatro é o
/// que impede um texto torto de andar em círculos.
fn ultima_palavra(mut janela: &[u8], limite: usize) -> &[u8] {
    if janela.len() > limite {
        janela = &janela[janela.len() - limite..];
    }
    for _ in 0..4 {
        let aparada = aparar_fim(janela);
        if aparada.is_empty() {
            return aparada;
        }
        let inicio = aparada
            .iter()
            .rposition(|c| *c == b' ' || *c == b'\t')
            .map(|p| p + 1)
            .unwrap_or(0);
        let ultima = &aparada[inicio..];
        if e_copula(ultima) {
            janela = &aparada[..inicio.saturating_sub(1)];
            continue;
        }
        return ultima;
    }
    &[]
}

fn aparar_fim(mut fatia: &[u8]) -> &[u8] {
    while let Some((&ultimo, resto)) = fatia.split_last() {
        if matches!(ultimo, b' ' | b'\t' | b':' | b'=' | b'-' | b'(' | b'[' | b'.' | b',') {
            fatia = resto;
        } else {
            break;
        }
    }
    fatia
}

fn e_copula(palavra: &[u8]) -> bool {
    let texto = String::from_utf8_lossy(palavra).to_lowercase();
    COPLAS.iter().any(|c| *c == texto)
}

fn contexto_ultimo(palavra: &[u8]) -> bool {
    let texto = String::from_utf8_lossy(palavra).to_lowercase();
    let texto = texto.trim_matches(&['"', '\'', '’', '`'][..]);
    CONTEXTOS_OTP.iter().any(|c| *c == texto)
}

/// As faixas de emissor que existem. Sem esta conferência, qualquer corrida de
/// dígitos que passe na soma de Luhn — cerca de uma em cada dez — desaparece do
/// texto que o modelo lê: número de pedido, de rastreio, de série.
fn emissor_plausivel(digitos: &[u8]) -> bool {
    let algarismos: Vec<u32> = digitos.iter().map(|c| u32::from(c - b'0')).collect();
    let primeiro = algarismos[0];
    let dois = if algarismos.len() > 1 { primeiro * 10 + algarismos[1] } else { 0 };
    let quatro = if algarismos.len() > 3 {
        primeiro * 1000 + algarismos[1] * 100 + algarismos[2] * 10 + algarismos[3]
    } else {
        0
    };
    match primeiro {
        4 => true,
        5 => (51..=55).contains(&dois) || (2221..=2720).contains(&quatro),
        // Amex e Diners têm quinze dígitos, e o tamanho é conferido antes daqui.
        3 => matches!(dois, 34 | 37 | 36 | 38) || (3528..=3589).contains(&quatro),
        6 => matches!(dois, 60 | 62 | 64 | 65) || quatro == 6011,
        _ => false,
    }
}

fn luhn(digitos: &[u8]) -> bool {
    let mut soma = 0u32;
    let mut dobre = false;
    for c in digitos.iter().rev() {
        let n = u32::from(c - b'0');
        let n = if dobre {
            let d = n * 2;
            if d > 9 { d - 9 } else { d }
        } else {
            n
        };
        soma += n;
        dobre = !dobre;
    }
    soma % 10 == 0
}

fn procurar_cartoes(b: &[u8], out: &mut Vec<Marca>) {
    let mut i = 0usize;
    while i < b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && e_letra_ou_digito(b[i - 1])) {
            i += 1;
            continue;
        }
        let mut f = i;
        let mut fim_digito = i;
        let mut digitos: Vec<u8> = Vec::with_capacity(20);
        while f < b.len() {
            let c = b[f];
            if c.is_ascii_digit() {
                digitos.push(c);
                f += 1;
                fim_digito = f;
            } else if matches!(c, b' ' | b'-') && f + 1 < b.len() && b[f + 1].is_ascii_digit() {
                f += 1;
            } else {
                break;
            }
        }
        // Um separador no fim do campo não é parte do cartão: `4111 1111 1111
        // 1111,` termina na vírgula, e a rubrica tem de parar no último algarismo
        // ou engole a pontuação de quem escreveu a frase.
        let dentro_de_palavra = fim_digito < b.len() && e_letra_ou_digito(b[fim_digito]);
        if (13..=19).contains(&digitos.len())
            && !dentro_de_palavra
            && luhn(&digitos)
            && emissor_plausivel(&digitos)
        {
            out.push(Marca { forma: Forma::CartaoBancario, desde: i, ate: fim_digito });
        }
        i = f.max(i + 1);
    }
}

fn procurar_cofre(b: &[u8], out: &mut Vec<Marca>) {
    for valor in valores_cofre() {
        let vb = valor.as_bytes();
        let mut busca = 0usize;
        while let Some(posicao) = find(b, vb, busca) {
            out.push(Marca { forma: Forma::ValorDoCofre, desde: posicao, ate: posicao + vb.len() });
            busca = posicao + 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Porta
// ---------------------------------------------------------------------------

/// Toda forma reconhecida no texto, sem sobreposição e na ordem em que aparecem.
/// É isto que o registro de ações guarda: a classe e a posição, nunca o byte.
pub fn formas(texto: &str) -> Vec<Marca> {
    let b = texto.as_bytes();
    let minusculo = ascii_minusculo(texto);
    let mut achados: Vec<Marca> = Vec::new();
    procurar_prefixados(b, &mut achados);
    procurar_pem(b, &mut achados);
    procurar_rotulados(&minusculo, &mut achados);
    procurar_codigos(b, &mut achados);
    procurar_cartoes(b, &mut achados);
    procurar_cofre(b, &mut achados);

    // Desempate: começa antes, e — começando no mesmo ponto — termina depois.
    // Assim um bloco de chave privada engole o JWT que mora dentro dele, e a
    // sobreposição que sobra é sempre a menor, que é a que se descarta sem abrir
    // buraco no meio de uma rubrica. Ordenar por byte e fatiar por char é o
    // mesmo cuidado que o despejo já tem: os índices caem sempre numa fronteira.
    achados.sort_by_key(|marca| (marca.desde, std::cmp::Reverse(marca.ate), marca.forma.nome()));
    let mut limpos: Vec<Marca> = Vec::with_capacity(achados.len());
    let mut borda = 0usize;
    for marca in achados {
        if marca.desde < borda {
            continue;
        }
        borda = marca.ate;
        limpos.push(marca);
    }
    limpos
}

/// O texto limpo, pronto para ir a um modelo, a um log ou a um disco.
pub fn redigir(texto: &str) -> String {
    let marcas = formas(texto);
    if marcas.is_empty() {
        return texto.to_string();
    }
    let mut saida = String::with_capacity(texto.len());
    let mut cursor = 0usize;
    for marca in &marcas {
        saida.push_str(&texto[cursor..marca.desde]);
        saida.push_str(MARCA);
        cursor = marca.ate;
    }
    saida.push_str(&texto[cursor..]);
    saida
}

/// Há segredo neste texto? Derivado de [`formas`] de propósito: uma segunda
/// resposta teria de ser mantida em dia com a primeira, e é assim que um
/// verificador discorda do que verifica.
pub fn parece_segredo(texto: &str) -> bool {
    !formas(texto).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classe(texto: &str) -> Vec<Forma> {
        formas(texto).into_iter().map(|m| m.forma).collect()
    }

    #[test]
    fn chave_com_forma_conhecida_sai_inteira() {
        for chave in [
            "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789",
            "nvapi-Abcdef1234567890Abcdef1234567890Abcdef12",
            "ghp_Ab3dEfGhIjKlMnOpQrStUvWxYz012345678901",
            "github_pat_11AABBB0CcDDdEeFfGgHhIiJjKkLlMmNnOoPpQqRrSsTt",
            "AKIAIOSFODNN7EXAMPLE",
            "AIzaSyD-1234567890abcdefghijklmnopqrstu",
        ] {
            let frase = format!("sua chave é {chave}");
            assert_eq!(classe(&frase), vec![Forma::ChaveProvedor], "{chave}");
            assert!(!redigir(&frase).contains(chave), "{chave}");
        }
    }

    /// A chave tem de sair inteira, não cortada no meio: metade de uma `sk-` num
    /// log ainda é uma metade utilizável por quem sabe a outra.
    #[test]
    fn a_rubrica_cobre_o_corpo_todo_e_nao_so_o_prefixo() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let marca = &formas(chave)[0];
        assert_eq!(&chave[marca.desde..marca.ate], chave);
    }

    #[test]
    fn prefixo_solto_no_meio_de_palavra_nao_e_chave() {
        // `osk-` é raiz de palavra, e um caminho de URL com `pk-` adentro não é
        // um cartão-presente do Stripe.
        assert_eq!(classe("a palavra osk-abcdefghijklmnopqrst passou"), Vec::<Forma>::new());
        assert_eq!(classe("/api/v1/tasks/pk-abcdef"), Vec::<Forma>::new());
    }

    #[test]
    fn token_de_bot_do_telegram_sai_junto() {
        let texto = "o bot 123456789:AAHfmakw7OnoYbDlbyQbPgLlZpqRStUvWxYz fala aqui";
        assert_eq!(classe(texto), vec![Forma::TokenTelegram]);
        assert!(redigir(texto).contains(MARCA));
    }

    #[test]
    fn jwt_de_tres_partes_sai_e_um_ponto_solto_fica() {
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.\
                   dqTz4dScBYpR95aH38I_4jXqC6x-1qYz0nZkL8pQw2E";
        assert_eq!(classe(jwt), vec![Forma::TokenJwt]);
        assert_eq!(classe("eyJabc.eyJdef"), Vec::<Forma>::new());
        assert_eq!(classe("eyJabc.eyJdefghijklmnop.qrt"), Vec::<Forma>::new());
    }

    #[test]
    fn bloco_de_chave_privada_e_a_unica_coisa_rubricada_dentro_dele() {
        let pem =
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA1234\n-----END RSA PRIVATE KEY-----";
        assert_eq!(classe(pem), vec![Forma::ChavePrivada]);
        assert_eq!(redigir(pem), MARCA);
        // Um certificado público não é segredo de ninguém.
        let crt = "-----BEGIN CERTIFICATE-----\nMIIBazCCAQo\n-----END CERTIFICATE-----";
        assert_eq!(classe(crt), Vec::<Forma>::new());
    }

    /// Um bloco truncado no meio da transcrição ainda é segredo: o corpo que
    /// sobra é a parte privada do chaveiro, e o rodapé é o que a formatação de um
    /// log costuma comer primeiro.
    #[test]
    fn bloco_sem_rodape_e_rubricado_ate_o_fim() {
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA";
        assert_eq!(classe(pem), vec![Forma::ChavePrivada]);
        assert_eq!(redigir(pem), MARCA);
    }

    #[test]
    fn rotulo_segue_o_valor_e_para_no_fim_do_campo() {
        for frase in [
            "a senha:hunter2!",
            "password is Sup3rS3creto",
            "minha api key = sk-abcd",
            "cvv-9182",
            "access token: abcdef123456",
            "a senha é caçadora!",
        ] {
            assert_eq!(classe(frase), vec![Forma::SenhaRotulada], "{frase}");
        }
    }

    /// O formato dum argumento de ferramenta. Aqui é onde o registro de ações lê, e
    /// antes desta guarda o redator reconhecia a senha escrita à mão num texto e
    /// deixava passar a que vinha entre aspas de um JSON — `"senha":"x"` tem a aspas
    /// da chave no lugar do separador.
    #[test]
    fn campo_json_e_mesmo_campo() {
        for texto in [
            r#"{"senha":"CaixaPostal123"}"#,
            r#"{"password": "CaixaPostal123"}"#,
            r#"{"api_key" : "abcdef123456"}"#,
            "{'senha':'CaixaPostal123'}",
            "`senha`: CaixaPostal123",
        ] {
            assert_eq!(classe(texto), vec![Forma::SenhaRotulada], "{texto}");
        }
        // O valor para na aspas que o fecha, não no fim do objeto.
        let saida = redigir(r#"{"senha":"CaixaPostal123","user":"joao"}"#);
        assert_eq!(saida, format!(r#"{{"senha":"{MARCA}","user":"joao"}}"#), "{saida}");
    }

    /// A mesma aspas abre a chave e fecha o valor, então o redator tem de continuar
    /// recusando o que não é campo: uma palavra citada numa frase não ganha valor só
    /// porque alguém a pôs entre aspas.
    #[test]
    fn aspas_nao_transformam_palavra_em_campo() {
        for texto in [
            r#"ele escreveu "senha" e saiu"#,
            r#"o campo "senha" é obrigatório"#,
            r#"{"senha":""}"#,
            r#"{"senha": " "}"#,
        ] {
            assert_eq!(classe(texto), Vec::<Forma>::new(), "{texto}");
        }
    }

    #[test]
    fn rotulo_vazio_nao_inventa_um_segredo() {
        // O formulário em branco é o caso que faz o assistente mentir. Sem o
        // valor, não há o que rubricar e não há o que dizer.
        assert_eq!(classe("senha:"), Vec::<Forma>::new());
        assert_eq!(classe("digite a senha no campo"), Vec::<Forma>::new());
        assert_eq!(classe("senha"), Vec::<Forma>::new());
    }

    /// O falso positivo mais frequente do conjunto de rótulos: a mensagem de erro
    /// de um formulário, que um verificador ingênuo trata como credencial.
    #[test]
    fn mensagem_de_formulario_nao_e_segredo() {
        for frase in [
            "Password is required",
            "senha é obrigatória",
            "api key invalida",
            "o token está vazio",
            "PIN é nulo",
        ] {
            assert_eq!(classe(frase), Vec::<Forma>::new(), "{frase}");
        }
    }

    #[test]
    fn palavra_que_contem_um_rotulo_nao_e_rotulo() {
        assert_eq!(classe("pinte a parede de azul"), Vec::<Forma>::new());
        assert_eq!(classe("o tokenizador quebrou"), Vec::<Forma>::new());
        assert_eq!(classe("as pinturas eram pequenas"), Vec::<Forma>::new());
    }

    /// O falso positivo que quebra o trabalho em silêncio: um identificador kebab
    /// que carrega a palavra de um rótulo não é campo nenhum, e rubricar o rabo
    /// dele tira do modelo a string exata que ele precisava copiar.
    #[test]
    fn identificador_kebab_com_palavra_de_rotulo_nao_e_campo() {
        for texto in [
            "export ZK9X-senha-do-postgres=1",
            "a variavel meu-token-de-acesso-antigo sumiu",
            "senha-do-aplicativo-v2 nao existe",
            // Só a guarda do hífen anterior vê este: aqui o traço depois do rótulo
            // emenda num algarismo, que é justamente o campo que a outra regra
            // aceita — sem ela, `ZK9X-token-9999` perdia o rabo que o modelo usa.
            "export ZK9X-token-9999=1",
        ] {
            assert_eq!(classe(texto), Vec::<Forma>::new(), "{texto}");
        }
        // O hífen com espaço, ou colado num número, continua sendo campo: a regra
        // é a palavra composta, não o traço.
        assert_eq!(classe("cvv-9182"), vec![Forma::SenhaRotulada]);
        assert_eq!(classe("token - abcdef123"), vec![Forma::SenhaRotulada]);
    }

    #[test]
    fn codigo_de_uso_unico_sai_e_o_ano_fica() {
        for frase in [
            "Your OTP is 482913",
            "seu código é 5521",
            "verification code: 99332211",
            "a confirmação 123456 expira",
        ] {
            assert_eq!(classe(frase), vec![Forma::CodigoDescarte], "{frase}");
        }
        for inofensivo in [
            "reunião às 10:30 de 2026",
            "o modelo Granite 4.2 tem 3B",
            "custou 1500 reais",
            "ligue para +55 66 99999-1234",
            "a porta 8080 do servidor",
        ] {
            assert_eq!(classe(inofensivo), Vec::<Forma>::new(), "{inofensivo}");
        }
    }

    #[test]
    fn cartao_precisa_de_luhn_e_de_emissor() {
        // Válido na soma e na faixa, e escrito com separadores.
        let visa = "4111 1111 1111 1111";
        assert_eq!(classe(&format!("paguei com {visa} ontem")), vec![Forma::CartaoBancario]);
        assert_eq!(classe("378282246310005"), vec![Forma::CartaoBancario]);
        assert_eq!(classe("5555-5555-5555-4444"), vec![Forma::CartaoBancario]);
        assert_eq!(classe("6011111111111117"), vec![Forma::CartaoBancario]);
        // Passa na soma, mas não tem emissor: um identificador de onze dígitos.
        assert_eq!(classe("pedido 79927398713 "), Vec::<Forma>::new());
        // Tem prefixo de Visa e não passa na soma: um número de série.
        assert_eq!(classe("serie 4111111111111112"), Vec::<Forma>::new());
    }

    /// A rubrica de um cartão com separadores não pode engolir a pontuação da
    /// frase: o índice final tem de cair no último algarismo.
    #[test]
    fn o_cartao_para_no_ultimo_algarismo() {
        let texto = "cartão 4111 1111 1111 1111, vencimento breve";
        let marca = &formas(texto)[0];
        assert_eq!(&texto[marca.desde..marca.ate], "4111 1111 1111 1111");
        assert_eq!(redigir(texto), format!("cartão {MARCA}, vencimento breve"));
    }

    #[test]
    fn numero_de_pedido_sobrevive_inteiro() {
        // Este é o falso positivo que quebra a tarefa legítima em silêncio: o
        // modelo recebe `[redigido]` no lugar do pedido e devolve uma resposta
        // educada sobre nada. A proteção é o par soma + faixa.
        let texto = "O pedido 1234567812345678 foi enviado ontem às 14h.";
        assert_eq!(classe(texto), Vec::<Forma>::new(), "{texto}");
        assert_eq!(redigir(texto), texto);
    }

    #[test]
    fn o_cofre_cobre_o_que_nenhuma_forma_conhece() {
        let chave = "Zk9x-valor-do-meu-servico";
        assert_eq!(classe(&format!("use {chave} agora")), Vec::<Forma>::new());
        registrar_valor(chave);
        assert_eq!(classe(&format!("use {chave} agora")), vec![Forma::ValorDoCofre]);
        esquecer_valor(chave);
        assert_eq!(classe(&format!("use {chave} agora")), Vec::<Forma>::new());
    }

    #[test]
    fn valor_curto_nunca_entra_no_cofre() {
        registrar_valor("abc");
        assert_eq!(classe("abc é um sufixo comum em muitos nomes"), Vec::<Forma>::new());
    }

    #[test]
    fn um_valor_do_cofre_que_e_parte_de_outro_nao_abre_buraco() {
        let curto = "ABCD1234";
        let longo = "ABCD1234EFGH5678";
        registrar_valor(curto);
        registrar_valor(longo);
        // Os dois começam no mesmo byte. Vencer o mais longo é o que faz a
        // rubrica sair como uma peça só em vez de duas metades desencontradas.
        let saida = redigir(&format!("chave {longo} fim"));
        assert_eq!(saida, format!("chave {MARCA} fim"));
        esquecer_valor(curto);
        esquecer_valor(longo);
    }

    #[test]
    fn formas_sobrepostas_nao_se_repetem_na_saida() {
        // Um JWT dentro de um bloco de chave privada: os dois caminhos acham, e a
        // lista final tem de ter uma entrada só — duas rubricariam o mesmo texto.
        let texto = "-----BEGIN PRIVATE KEY-----\n\
                     eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dqTz4dScBYpR95aH38I_4jXqC6x1qYz0nZkL8pQw2E\n\
                     -----END PRIVATE KEY-----";
        let marcas = formas(texto);
        assert_eq!(marcas.len(), 1, "{marcas:?}");
        assert_eq!(marcas[0].forma, Forma::ChavePrivada);
    }

    #[test]
    fn redigir_preserva_o_que_nao_e_segredo_e_a_ordem_dos_pedacos() {
        let texto = "ligue em 2026, a senha é abcdef123 e o OTP é 991122";
        let saida = redigir(texto);
        assert!(saida.starts_with("ligue em 2026, a senha é "), "{saida}");
        assert_eq!(saida.matches(MARCA).count(), 2, "{saida}");
        assert!(saida.ends_with(" e o OTP é [redigido]"), "{saida}");
    }

    #[test]
    fn parece_segredo_e_a_mesma_resposta_de_redigir() {
        assert!(parece_segredo("minha senha: abcd1234"));
        assert!(!parece_segredo("a janela mede 2048 pixels"));
        // A equivalência é o que impede as duas portas de divergirem: uma vez que
        // `parece_segredo` é derivado de `redigir`, não há segunda lista.
        for texto in ["nada aqui", "4111 1111 1111 1111", "reunião às 10:30"] {
            assert_eq!(parece_segredo(texto), redigir(texto) != texto, "{texto}");
        }
    }

    #[test]
    fn os_indices_das_marcas_batem_com_o_texto_de_entrada() {
        let texto = "chave=ghp_Ab3dEfGhIjKlMnOpQrStUvWxYz012345678901 fim";
        let marca = &formas(texto)[0];
        assert_eq!(&texto[marca.desde..marca.ate], "ghp_Ab3dEfGhIjKlMnOpQrStUvWxYz012345678901");
    }

    #[test]
    fn texto_com_acento_nao_desloca_a_rubrica() {
        // Índices de byte em texto com acento é onde um corte mal feito parte um
        // caractere no meio. A saída tem de continuar sendo UTF-8 válido.
        let texto = "a senha é caçador@123 e o OTP é 4455";
        let saida = redigir(texto);
        assert!(std::str::from_utf8(saida.as_bytes()).is_ok());
        assert_eq!(saida, format!("a senha é {MARCA} e o OTP é {MARCA}"), "{saida}");
    }

    #[test]
    fn nenhuma_forma_rubrica_texto_vazio_ou_longo_demais() {
        assert_eq!(redigir(""), String::new());
        assert_eq!(classe(&"9".repeat(4_000)), Vec::<Forma>::new());
        assert_eq!(classe(&"a".repeat(4_000)), Vec::<Forma>::new());
    }

    /// A varredura é linear por construção: as corridas de dígitos são julgadas
    /// uma vez, o cursor salta o trecho, e a volta que procura o contexto é limitada.
    /// Um laço que reinvestiga a linha inteira para cada número transforma um log
    /// grande em uma espera quadrática — e o marcador no fim prova que a varredura
    /// chegou até o último byte em vez de desistir cedo.
    #[test]
    fn um_texto_grande_de_digitos_e_varrido_em_tempo_linear() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let texto = format!("chave {} fim {chave}", "7".repeat(120_000));
        let inicio = std::time::Instant::now();
        let marcas = formas(&texto);
        let durou = inicio.elapsed();
        assert_eq!(marcas.len(), 1, "{marcas:?}");
        assert_eq!(marcas[0].forma, Forma::ChaveProvedor);
        assert!(durou < std::time::Duration::from_secs(2), "varreu em {durou:?}");
    }

    #[test]
    fn os_nomes_de_forma_sao_estaveis_entre_idiomas() {
        // O registro de ações agrupa por este nome, e um nome que mudasse com o
        // idioma do aplicativo quebraria o histórico de quem trocou de idioma.
        let nomes: Vec<&str> = [
            Forma::ChaveProvedor,
            Forma::TokenJwt,
            Forma::ChavePrivada,
            Forma::TokenTelegram,
            Forma::SenhaRotulada,
            Forma::CodigoDescarte,
            Forma::CartaoBancario,
            Forma::ValorDoCofre,
        ]
        .iter()
        .map(Forma::nome)
        .collect();
        assert_eq!(
            nomes,
            vec![
                "chave-provedor",
                "token-jwt",
                "chave-privada",
                "token-telegram",
                "senha-rotulada",
                "codigo-descarte",
                "cartao-bancario",
                "valor-do-cofre",
            ]
        );
        assert_eq!(nomes.iter().collect::<HashSet<_>>().len(), nomes.len());
    }
}
