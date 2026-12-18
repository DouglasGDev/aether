//! A sessão de conversa do Aether: o modelo local decide, o gate de permissões
//! autoriza, o servidor MCP executa e o resultado volta ao modelo.
//!
//! Nada aqui é simulado. Sem modelo carregado não há resposta, e uma ferramenta
//! que o gate negou volta ao modelo como erro, nunca como sucesso inventado.

use super::chat::{
    CALL_OPEN, ChatMessage, ChatTemplate, ToolCall, ToolSpec, afirma_que_fez,
    chamada_pendente as chamada_pendente_bruta, corpo_de_codigo, inicio_de_chamada,
    parse_tool_calls as parse_tool_calls_bruto, promete_e_pede_licenca,
    strip_tool_calls as strip_tool_calls_bruto,
};
use super::compactacao::{self, Resumo};
use super::derrame;
use super::engine::{Emission, Gerador, Prompt, SamplingParams, StopReason};
use super::memoria::Achado;
use super::router::Choice;
use crate::idiomas::{self, tr};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, Ordering};

/// Medido no Granite 4.2 3B: system prompt curto e em português é o que o modelo
/// segue. Um prompt longo ou em inglês o faz ignorar a pergunta.
pub const SYSTEM_PROMPT: &str =
    "Você é Aether, um assistente local que roda no computador do usuário. \
     Responda em português, de forma breve e direta.";

/// O mesmo prompt curto, no idioma escolhido. A estrutura medida não muda: só o
/// nome do idioma, para o modelo responder na língua que o usuário lê.
pub fn system_prompt() -> String {
    let atual = idiomas::atual();
    let nome = idiomas::disponiveis()
        .into_iter()
        .find(|i| i.id == atual)
        .map(|i| i.nome)
        .unwrap_or(atual);
    tr("conversa.promptSistema", &[("idioma", &nome)])
}

/// O template fecha o turno com este marcador; gerar além dele é começar a
/// falar pelo usuário.
pub(crate) const TURN_MARKER: &str = concat!("<", "|im_start|>");
/// O bloco de raciocínio do Granite 4.2, lido do `chat_template.jinja` do
/// fabricante. Com o nome errado na frente, o pensamento nunca aparece na tela e
/// a resposta sai vazia: é ele que marca onde a resposta começa.
const THINK_OPEN: &str = concat!("<", "think>");
const THINK_CLOSE: &str = concat!("</", "think>");

/// Rede de segurança da retomada de chamada cortada. O limite real é o espaço
/// que sobra na janela, medido rodada a rodada, não este número: ele só impede
/// que um modelo faça o laço girar sem fim.
const CONTINUACOES_MAX: usize = 16;
/// Uma resposta em prosa também pode bater no teto de geração. Retoma em
/// blocos limitados, para uma resposta útil não parecer concluída no meio.
const CONTINUACOES_RESPOSTA_MAX: usize = 3;
/// Tokens que a última geração de um turno precisa ter para valer a pena. Sem
/// esta reserva, a retoma seguinte poderia entrar na janela e ser cortada em
/// zero tokens: o corpo não avançaria e o turno giraria até o teto de rodadas.
const RESERVA_MINIMA: usize = 32;

/// Cabe mais uma retoma do corpo cortado? A resposta é conta, não opinião: a
/// retoma prefila o prompt inteiro com o que já foi escrito, de modo que o
/// espaço consumido é `prompt + gerados` e o próximo corte ainda precisa de
/// `teto` células. `retoma_ate_a_janela_encher` confere a conta com os números
/// do turno real que escreveu a página de 8.447 bytes.
fn retomada_cabe(
    prompt: usize,
    gerados: usize,
    janela: usize,
    teto: usize,
    continuacoes: usize,
) -> bool {
    continuacoes < CONTINUACOES_MAX
        && janela.saturating_sub(prompt + gerados + teto) >= RESERVA_MINIMA
}

/// O que a sessão entrega a quem escuta. Todo evento é fato ocorrido e carrega
/// a identidade do turno e da conversa que o produziu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub turn_id: u64,
    pub conversation_id: String,
    #[serde(flatten)]
    pub kind: SessionEventKind,
}

impl SessionEvent {
    pub fn new(turn_id: u64, conversation_id: &str, kind: SessionEventKind) -> Self {
        Self { turn_id, conversation_id: conversation_id.to_string(), kind }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SessionEventKind {
    /// Primeiro evento do turno, emitido antes de qualquer saída do modelo.
    Started,
    /// Transparência obrigatória: modelo escolhido e motivo auditável.
    Choice { choice: Choice },
    Loading { model: String },
    /// Raciocínio do modelo, visível por exigência do produto.
    Thinking { text: String },
    Delta { text: String },
    Replace { text: String },
    /// O modelo dobrou turnos antigos no resumo para caber na janela. Não é
    /// recado de rodapé: é o assistente dizendo que parou de ler aquilo ao pé da
    /// letra, e o que ele escreveu no lugar. `mensagens` é o que ele leu, não o
    /// que saiu do prompt: o que saiu sem ser lido está em `descartadas`.
    Resumo { texto: String, mensagens: usize, descartadas: usize, tokens: usize },
    /// O turno atolou e o mesmo problema foi pedir a outra fonte. `quem` é o rótulo
    /// de quem respondeu, `motivo` é o que fez a escalada, `texto` é o parecer que
    /// entrou no prompt, `erro` é a frase quando a reserva também não devolveu nada
    /// (aí `texto` vem vazio), `ms` é o tempo wall-clock do pedido. O cartão existe
    /// porque a pessoa tem o direito de ver o assistente mudando de resposta depois
    /// de ter chamado ajuda — sem isto a mudança parece hallucinação.
    Escalada { quem: String, motivo: String, texto: String, erro: Option<String>, ms: u64 },
    ToolCall { name: String, arguments: serde_json::Value },
    /// O que a injeção automática pôs no prompt antes do primeiro token. Não é
    /// uma ferramenta que o modelo pediu: é memória que ele recebeu sem ter que
    /// querer, e o dono da máquina tem o direito de ver o que entrou.
    Memoria {
        /// O nome qualificado da sinapse que autorizou esta injeção, para o
        /// grafo pulsar o fio certo pelo mesmo caminho que a ferramenta pulsa.
        ferramenta: String,
        consulta: String,
        achados: Vec<Achado>,
        /// A palavra de máquina do modo que ordenou esta lista. O cartão traduz;
        /// assim a conversa diz por que aquela ordem é aquela.
        modo: &'static str,
        /// Quantos trechos entraram na ordem que produziu esta lista, quando o
        /// `k` cortou o resto.
        total: usize,
        ms: u64,
    },
    /// `vista` é o cartão visual da ferramenta, quando ela produziu um. Um
    /// servidor MCP qualquer não produz: aí a interface mostra o texto.
    /// `ms` é o tempo wall-clock da execução, medido aqui: é o que o fio do
    /// grafo mostra quando a sinapse dispara.
    ToolResult {
        name: String,
        ok: bool,
        text: String,
        vista: Option<serde_json::Value>,
        ms: u64,
    },
    Done {
        text: String,
        rounds: usize,
        medicao: Medicao,
    },
}

/// O que o turno mediu, somado sobre as rodadas. Está na interface porque é
/// número medido: tokens que entraram, tokens que saíram, o tempo de cada um.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Medicao {
    pub prompt_tokens: usize,
    /// Quantos tokens do prompt o KV cache já tinha e não foram calculados de
    /// novo. É o número que diz, em tokens, o que o reaproveitamento poupou.
    pub reused_tokens: usize,
    pub generated_tokens: usize,
    pub prompt_ms: u64,
    pub decode_ms: u64,
    /// Tokens por segundo na decodificação — o ritmo que a pessoa percebe.
    pub tokens_por_segundo: f64,
    /// Tokens por segundo no prefill, que é o custo de ler o histórico outra vez.
    pub prefill_tokens_por_segundo: f64,
    pub stop: StopReason,
    /// Quantas mensagens entraram no prompt como resumo em vez de como texto.
    /// Zero é a conversa inteira ao pé da letra; um número aqui é o modelo
    /// dizendo que leu o começo da conversa condensado — e mostrando que leu.
    pub dobradas: usize,
    /// Se a conta de tokens é estimada — o serviço que respondeu não conta. A
    /// tela escreve "≈" na frente, porque um número contado de longe não é a
    /// medida que ninguém fez.
    pub entrada_estimada: bool,
}

impl Medicao {
    /// A velocidade é da soma, não a média das velocidades: dez tokens num
    /// segundo e noventa em nove segundos fazem cem tokens em dez, e é isso que
    /// o usuário viu.
    fn novo(
        prompt_tokens: usize,
        reused_tokens: usize,
        generated_tokens: usize,
        prompt_ms: u64,
        decode_ms: u64,
        stop: StopReason,
        dobradas: usize,
        entrada_estimada: bool,
    ) -> Self {
        Self {
            prompt_tokens,
            reused_tokens,
            generated_tokens,
            prompt_ms,
            decode_ms,
            tokens_por_segundo: if decode_ms > 0 {
                generated_tokens as f64 * 1000.0 / decode_ms as f64
            } else {
                0.0
            },
            prefill_tokens_por_segundo: if prompt_ms > 0 {
                prompt_tokens.saturating_sub(reused_tokens) as f64 * 1000.0 / prompt_ms as f64
            } else {
                0.0
            },
            stop,
            dobradas,
            entrada_estimada,
        }
    }
}

/// O que uma ferramenta devolve ao turno: o texto que volta ao modelo e o
/// cartão que a interface desenha. Os dois saem do mesmo resultado real.
pub struct ToolOutcome {
    pub text: String,
    pub vista: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnOutcome {
    pub turn_id: u64,
    pub text: String,
    pub thinking: String,
    pub rounds: usize,
    pub medicao: Medicao,
    /// O resumo que o turno deixou para a conversa — o que ele escreveu agora,
    /// ou o que já estava guardado e continua cobrindo. Quem persiste a conversa
    /// grava isto junto: recompor o resumo a cada turno seria cobrar da placa o
    /// trabalho que ela já fez.
    pub resumo: Option<Resumo>,
}

pub struct TurnConfig<'a> {
    pub tools: &'a [ToolSpec],
    pub params: &'a SamplingParams,
    pub enable_thinking: bool,
    /// Teto de idas e voltas com ferramentas num pedido. Sem teto, um modelo
    /// que alucina a mesma chamada para sempre queima a placa e a paciência de
    /// quem espera. O valor vem de `geracao.json`.
    pub max_rounds: usize,
    /// O resumo dos turnos que já saíram do prompt, com o índice até onde ele
    /// cobre. `None` é a conversa lida inteira, que é o começo de tudo.
    pub resumo: Option<Resumo>,
    /// O que vai colado no último pedido: o bloco que a busca do RAG devolveu e,
    /// no pedido digitado com a IDE aberta, o arquivo, o cursor e a seleção de
    /// agora. Só existe na renderização: o histórico guardado continua sendo o
    /// que o usuário digitou.
    pub memoria: Option<String>,
    /// O objetivo do agente dono da conversa, quando o turno é de agente. Entra
    /// como bloco de sistema e nunca como mensagem: a primeira volta morria numa
    /// dobra de janela e o agente continuava rodando sem saber o que procurava.
    pub objetivo: Option<String>,
    /// As pastas concedidas agora, escritas no prompt de cada pedido. Sem isso o
    /// modelo não tem como saber onde ele pode mexer: ele inventa um caminho, a
    /// contenção recusa, e a pessoa vê o assistente esbarrar três vezes na mesma
    /// parede. É estado vivo, não memória — por isso entra na renderização e
    /// nunca no histórico guardado.
    pub pastas: Option<String>,
    /// A pasta do depósito de resultados longos. Um corpo grande não fica no
    /// histórico: cada rodada seguinte prefilaria aquilo de novo, e o laço de
    /// dez chamadas pagaria dez vezes um despejo que o modelo talvez nunca leia.
    /// `None` é o laço sem depósito: o turno manda o texto inteiro, como mandava
    /// antes de isto existir.
    pub derrame: Option<PathBuf>,
}

/// Onde começa a resposta dentro do texto bruto gerado. Com pensamento ligado o
/// modelo escreve primeiro o bloco de raciocínio; antes de fechá-lo não há
/// resposta nenhuma para mostrar.
fn answer_start(raw: &str, thinking: bool) -> usize {
    if !thinking {
        return 0;
    }
    match raw.find(THINK_CLOSE) {
        Some(i) => i + THINK_CLOSE.len(),
        None => raw.len(),
    }
}

/// Comprimento da maior cauda de `text` que é um prefixo próprio do marcador de
/// chamada. Segurar essa cauda evita mostrar um marcador partido ao usuário.
fn partial_marker(text: &str) -> usize {
    let bytes = text.as_bytes();
    let marker = CALL_OPEN.as_bytes();
    let max = (marker.len() - 1).min(bytes.len());
    for len in (1..=max).rev() {
        if bytes[bytes.len() - len..] == marker[..len] {
            return len;
        }
    }
    0
}

/// Fim da prosa visível: para na primeira chamada de ferramenta e recua a cauda
/// que pode ser um marcador partido.
fn visible_end(raw: &str, from: usize) -> usize {
    let region = &raw[from..];
    let end = match region.find(CALL_OPEN) {
        Some(i) => from + i,
        None => raw.len() - partial_marker(region),
    };
    end.max(from)
}

/// O histórico é compartilhado com a UI, que o lê durante a geração. O lock é
/// tomado só pelo tempo de um push, nunca segurado enquanto o modelo gera.
fn push(history: &Mutex<Vec<ChatMessage>>, message: ChatMessage) {
    trava_historico(history).push(message);
}

fn chamadas_unicas(calls: Vec<ToolCall>) -> Vec<ToolCall> {
    let mut unicas = Vec::with_capacity(calls.len());
    for call in calls {
        if !unicas.contains(&call) {
            unicas.push(call);
        }
    }
    unicas
}

/// Quantas voltas da mesma chamada exata o turno tolera antes de parar. Duas
/// ainda podem ser trabalho; a terceira, sem nada ter escrito no meio, devolve
/// os mesmos bytes que as duas anteriores — é o modelo batendo na mesma tecla.
const CHAMADAS_IGUAIS_TETO: usize = 3;

/// Um JSON com as chaves em ordem. `{a:1,b:2}` e `{b:2,a:1}` são o mesmo pedido
/// e têm de contar como um só; `serde_json` aqui preserva a ordem do texto (o
/// feature `preserve_order` está ligado), então a forma canônica é feita à mão.
fn valor_canonico(valor: &serde_json::Value) -> String {
    match valor {
        serde_json::Value::Object(campos) => {
            let mut nomes: Vec<&String> = campos.keys().collect();
            nomes.sort();
            let corpo = nomes
                .iter()
                .map(|nome| format!("{}:{}", nome, valor_canonico(&campos[*nome])))
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{corpo}}}")
        }
        serde_json::Value::Array(itens) => {
            format!("[{}]", itens.iter().map(valor_canonico).collect::<Vec<_>>().join(","))
        }
        outro => outro.to_string(),
    }
}

/// A identidade de uma chamada: o nome e os argumentos canônicos. É contra isto
/// que a repetição é contada, e não contra o nome sozinho — ler dois arquivos
/// diferentes com a mesma ferramenta não é laço.
fn assinatura(chamada: &ToolCall) -> String {
    format!("{}\u{1}{}", chamada.name, valor_canonico(&chamada.arguments))
}

/// O que o turno já pediu. Separado do contador de voltas porque as voltas são
/// custo e isto é repetição: um turno de doze chamadas distintas é trabalho
/// comprido, não laço, e quem confunde os dois corta o trabalho.
#[derive(Default)]
struct Repeticoes {
    vezes: HashMap<String, usize>,
    /// As assinaturas de leitura, que uma escrita no meio invalida: reler depois
    /// de editar é conferir, e contar isso como repetição acusaria um agente de
    /// estar preso justo quando ele está verificando o próprio serviço.
    leituras: HashSet<String>,
    mutou: bool,
}

impl Repeticoes {
    /// Marca as chamadas desta rodada e devolve `{ nome, vezes }` quando alguma
    /// chegou ao teto. `None` é "siga".
    fn marcar(
        &mut self,
        calls: &[ToolCall],
        somente_leitura: &HashSet<String>,
    ) -> Option<(String, usize)> {
        if self.mutou {
            for chave in self.leituras.drain() {
                self.vezes.remove(&chave);
            }
            self.mutou = false;
        }
        let mut recusa = None;
        for call in calls {
            let chave = assinatura(call);
            let vezes = self.vezes.entry(chave.clone()).or_insert(0);
            *vezes += 1;
            if *vezes >= CHAMADAS_IGUAIS_TETO && recusa.is_none() {
                recusa = Some((call.name.clone(), *vezes));
            }
            if somente_leitura.contains(&call.name) {
                self.leituras.insert(chave);
            } else {
                self.mutou = true;
            }
        }
        recusa
    }
}

/// Quantas chamadas que não rodaram, em fila, o turno tolera antes de pedir fora.
/// Medido no `acoes.sqlite` vivo (587 linhas, 2026-12-16): a fila mais longa de recusas
/// de card é 3, e ocorre duas vezes — as duas voltas em que isto disparou. Não é
/// calibração por frequência, é «a terceira vez sem nada mudar já é parede». Contar a
/// coluna `ok` daria 6, e são eixos diferentes: `ok = 0` inclui chamada que rodou e
/// errou, e erro com efeito novo é progresso, não parede.
const FALHAS_SEGUIDAS_TETO: usize = 3;

/// O quanto o laço sabe do próprio atolar. Separado de `Repeticoes` porque as duas
/// perguntas são diferentes: aquela mede se o modelo repete o gesto, esta mede se o
/// gesto falhou. Um turno pode repetir sem falhar — reler depois de editar é conferir
/// — e falhar sem repetir, que é o modelo chamando três ferramentas que não existem.
#[derive(Default)]
struct Atolar {
    /// Chamadas que não rodaram, em fila. Um sucesso zera: o que se procura é a
    /// parede, não o histórico do dia.
    seguidas: usize,
    /// As ferramentas que não rodaram, na ordem, com teto. O briefing cita nomes, e
    /// cem falhas não precisam de cem nomes no prompt de ninguém.
    nomes: Vec<String>,
    /// Quantas vezes este turno já bateu na porta de fora. Uma só, contada no
    /// instante da tentativa e não do sucesso: uma reserva caída não merece ser
    /// perguntada de novo a cada volta, e o turno não pode gastar a placa tentando.
    pedidas: usize,
}

/// O que a escada conta como «a chamada rodou». A ferramenta respondeu (`ok`) **e** a
/// carta não declara um comando sem fim.
///
/// O segundo pedaço é o que faltava: um processo morto pelo prazo devolve `Ok` com
/// `codigo: null` — a ferramenta fez o trabalho dela certinho, avisou que estourou, e o
/// `Execucao.ok` fica verdadeiro. Alimentar a fila só com `ok` fazia três comandos que
/// nunca terminaram zerarem a escada um a um, no exato turno que passou três voltas sem
/// concluir nada. Não é o caso do código diferente de zero, que é resultado e continua de
/// fora (`local/vista.rs:comando_sem_fim`, `ROTA.md` §14.8).
fn completou(ok: bool, vista: Option<&serde_json::Value>) -> bool {
    ok && !crate::local::vista::comando_sem_fim(vista)
}

impl Atolar {
    /// Registra o veredito de uma chamada executada. `cancelada` não conta: quem
    /// assistiu apertou Parar, e isso não é o modelo tendo atolado.
    fn marcar(&mut self, nome: &str, ok: bool, cancelada: bool) {
        if cancelada {
            return;
        }
        if ok {
            self.seguidas = 0;
            // A escada é a fila atual, não o catálogo do turno: guardar nomes de uma
            // escada que um sucesso encerrou faria o briefing culpar a reserva por
            // falhas que ela não viu.
            self.nomes.clear();
            return;
        }
        self.seguidas += 1;
        if self.nomes.len() < FALHAS_SEGUIDAS_TETO {
            self.nomes.push(nome.to_string());
        }
    }
}

/// O que a mão que conhece as outras fontes devolve ao laço quando ele atola.
#[derive(Debug)]
pub enum Escala {
    /// Outra fonte respondeu. `quem` é o rótulo dela — o par `provedor/modelo` ou o
    /// nome do serviço cadastrado — e `texto` é o parecer tal como ele saiu.
    Parecer { quem: String, texto: String },
    /// Não havia a quem pedir, ou quem foi pedido também não devolveu nada. A frase
    /// vai à tela: «a rota está parada» e «não há outro serviço cadastrado» são
    /// notícias diferentes para quem assistiu, e nenhuma delas é «não aconteceu nada».
    Vazio { por_que: String },
}

/// O que o laço entrega a quem conhece as fontes: o atolar dito em palavras que um
/// modelo de fora lê. As frases são do idioma da vez porque a mesma string é a que a
/// tela mostra no cartão — duas fontes de verdade para o mesmo fato seria a primeira
/// delas errada.
pub struct Atolamento<'a> {
    /// O que fez o laço pedir fora, em uma frase.
    pub motivo: String,
    /// As ferramentas que não rodaram, na ordem em que falharam.
    pub falhas: &'a [String],
    /// Quantas voltas de ferramenta o turno já tinha consumido.
    pub rodadas: usize,
}

/// O que uma rodada de chamadas decide sobre o turno: `None` é siga trabalhando,
/// `Some(frase)` é pare, e a frase diz qual dos dois cortes foi.
///
/// A decisão mora fora do laço porque é ela que o defeito atravessava: o corte de
/// 07:48 emendou quatro chamadas distintas — ler, editar, editar, buscar — e ouviu
/// "pediu ferramentas 5 vezes sem concluir; parei para não entrar em laço". Não
/// havia laço nenhum ali, havia um teto de custo baixo demais para o trabalho que
/// a própria máquina já tinha feito, e uma frase que acusava o modelo dele.
#[derive(Debug, PartialEq, Eq)]
enum VereditoRodada {
    Repeticao(String),
    Teto(String),
}

fn veredito_da_rodada(
    repeticoes: &mut Repeticoes,
    calls: &[ToolCall],
    somente_leitura: &HashSet<String>,
    rounds: usize,
    max_rounds: usize,
) -> Option<VereditoRodada> {
    // A repetição é conferida primeiro, e antes de qualquer linha entrar no
    // histórico: um pedido empurrado sem resposta deixaria a conversa torta.
    if let Some((nome, vezes)) = repeticoes.marcar(calls, somente_leitura) {
        return Some(VereditoRodada::Repeticao(tr(
            "erros.lacoRepetido",
            &[("nome", &nome), ("n", &vezes.to_string())],
        )));
    }
    if rounds >= max_rounds {
        return Some(VereditoRodada::Teto(tr(
            "erros.tetoDeRodadas",
            &[
                ("n", &(rounds + 1).to_string()),
                ("maximo", &max_rounds.to_string()),
            ],
        )));
    }
    None
}

/// Um eco de resposta: o modelo escreveu de novo, com só alguns caracteres de
/// diferença, algo que a conversa já tem. É a forma que o laço assume quando ele
/// para de ler o pedido e continua o padrão que o histórico mostrou — medido
/// numa conversa de 400 mensagens, em que `ROTAGRATIS`, `ROTAGRATIS2`,
/// `ROTAGRATIS3` e `ROTAGRATIS4` vieram depois de um pedido sem nada de repetido
/// nele.
///
/// A guarda existe por causa do que o eco **gravado** faz: cada repetição que
/// entra no histórico é um exemplo novo para o turno seguinte, e o turno seguinte
/// escreve mais uma. É por isso que a resposta travada não fica travada — ela
/// fixa. Por isso o veredito vem antes de qualquer linha entrar no histórico,
/// pela mesma razão do veredito de chamada repetida.
///
/// Os dois números foram medidos no histórico do dono da máquina: 4.095 pares de
/// respostas de assistente. Com o teto em 120 caracteres e o prefixo em 8, a
/// regra acerta os seis pares da cadeia travada e não dispara uma vez nos outros
/// 4.089. A fração é contra o **maior** dos dois porque só a comparação com o
/// menor acusaria de eco duas frases diferentes que começavam igual; o teto é
/// para não chamar de laço uma resposta longa que retoma o assunto.
const ECO_TETO: usize = 120;
const ECO_PREFIXO: usize = 8;

/// Quantos caracteres os dois textos têm em comum desde o começo.
fn prefixo_comum(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// `true` quando `texto` é um eco de alguma resposta que a conversa já tem.
pub(crate) fn eco(texto: &str, anteriores: &[String]) -> bool {
    let novo = texto.chars().count();
    anteriores.iter().any(|antiga| {
        let tam = antiga.chars().count();
        let comum = prefixo_comum(texto, antiga);
        novo.max(tam) <= ECO_TETO && comum >= ECO_PREFIXO && comum * 4 >= novo.max(tam) * 3
    })
}

/// Alguns modelos abrem o marcador XML e já respondem com um JSON completo.
/// Nessa forma híbrida, a leitura XML reivindica o bloco e impede o JSON de ser
/// lido. Só a abertura redundante é removida, e apenas quando o JSON contém uma
/// chamada conectada: bloco incompleto continua sem execução e sem aparecer cru.
fn normalizar_abertura_json<'a>(texto: &'a str, nomes: &[&str]) -> Cow<'a, str> {
    let mut saida: Option<String> = None;
    let mut de = 0usize;
    let mut busca = 0usize;
    while let Some(achado) = texto[busca..].find(CALL_OPEN) {
        let inicio = busca + achado;
        let depois = inicio + CALL_OPEN.len();
        let espaco = texto[depois..].len() - texto[depois..].trim_start().len();
        let json_inicio = depois + espaco;
        if !matches!(texto.as_bytes().get(json_inicio), Some(b'{' | b'[')) {
            busca = depois;
            continue;
        }
        let mut leitor =
            serde_json::Deserializer::from_str(&texto[json_inicio..]).into_iter::<serde_json::Value>();
        let Some(Ok(_)) = leitor.next() else {
            busca = depois;
            continue;
        };
        let json_fim = json_inicio + leitor.byte_offset();
        if parse_tool_calls_bruto(&texto[json_inicio..json_fim], nomes).is_empty() {
            busca = depois;
            continue;
        }
        let out = saida.get_or_insert_with(|| String::with_capacity(texto.len()));
        out.push_str(&texto[de..inicio]);
        out.push_str(&texto[depois..json_inicio]);
        out.push_str(&texto[json_inicio..json_fim]);
        de = json_fim;
        busca = json_fim;
    }
    match saida {
        Some(mut normalizado) => {
            normalizado.push_str(&texto[de..]);
            Cow::Owned(normalizado)
        }
        None => Cow::Borrowed(texto),
    }
}

/// Extração e remoção usam a mesma normalização para não divergirem sobre o
/// que é chamada e o que é prosa.
fn parse_tool_calls(texto: &str, nomes: &[&str]) -> Vec<ToolCall> {
    parse_tool_calls_bruto(&normalizar_abertura_json(texto, nomes), nomes)
}

fn strip_tool_calls(texto: &str, nomes: &[&str]) -> String {
    strip_tool_calls_bruto(&normalizar_abertura_json(texto, nomes), nomes)
}

fn chamada_pendente(texto: &str, nomes: &[&str]) -> Option<String> {
    let normalizado = normalizar_abertura_json(texto, nomes);
    // A continuação precisa do texto original exato, não da forma normalizada.
    chamada_pendente_bruta(&normalizado, nomes).map(|_| texto.to_string())
}

/// Emenda o pedaço de uma resposta cortada no limite de tokens.
///
/// A tira-final apara as pontas de cada pedaço, e o espaço que o modelo escreveu
/// antes da continuação é justamente o que separava «é» de «42»: sem ele as duas
/// metades chegam soldadas na tela. A emenda devolve o espaço quando o pedaço
/// cru começava em branco — e não devolve quando começava no meio de uma
/// palavra, que é o outro corte possível e ali espaço seria letra inventada.
fn emendar(anterior: &str, bruto: &str, texto: &str) -> String {
    let abre_espaco = bruto.chars().next().is_some_and(|c| c.is_whitespace());
    let solda = !anterior.is_empty() && abre_espaco && !anterior.ends_with(char::is_whitespace);
    format!("{anterior}{}{texto}", if solda { " " } else { "" })
}

fn assistente_da_chamada(answer: &str, calls: &[ToolCall], nomes: &[&str]) -> ChatMessage {
    let mut assistente = ChatMessage::new("assistant", strip_tool_calls(answer, nomes).trim());
    assistente.tool_calls = Some(calls.to_vec());
    assistente
}

/// Trava do histórico com a política de envenenamento do projeto (A8): devolve a
/// conversa, não um panic. Toda mutação feita sob esta trava é uma operação
/// **inteira** do vetor — `push`, `pop`, `clear`, atribuição — e nenhuma delas
/// deixa um `Vec<ChatMessage>` pela metade quando um panic passa por cima: ou o
/// elemento entra, ou não entra (e o que faz a alocação falhar aborta o processo
/// em vez de fazer unwind). O que um panic segurando esta trava pode deixar é a
/// conversa como ela estava.
///
/// E o panic cairia na thread errada: `ai_status` é um comando síncrono que lê
/// esta mesma trava sem `Result` na assinatura — recuperar é a única saída que
/// devolve alguma coisa à tela. Onde o estado **não** é
/// recuperável (o motor, com pesos que podem ter sido montados pela metade) a
/// política é outra, e está documentada em `state::AiRuntime::trava_motor`.
pub fn trava_historico(history: &Mutex<Vec<ChatMessage>>) -> MutexGuard<'_, Vec<ChatMessage>> {
    history.lock().unwrap_or_else(|envenenado| envenenado.into_inner())
}

/// Trava do resumo da conversa viva, com a mesma política e a mesma razão do
/// histórico acima: `Option<Resumo>` só muda por atribuição inteira.
pub fn trava_resumo(resumo: &Mutex<Option<Resumo>>) -> MutexGuard<'_, Option<Resumo>> {
    resumo.lock().unwrap_or_else(|envenenado| envenenado.into_inner())
}

/// O que um resultado de ferramenta deixa no histórico. O cartão da pessoa já
/// saiu com o corpo inteiro, então a pergunta aqui é outra: quanto deste corpo a
/// próxima rodada vai pagar para reler. Um despejo de duzentos mil bytes dentro
/// da conversa é o mesmo despejo prefilado pela placa a cada chamada que o
/// modelo ainda vai fazer, e o meio de um log raramente é o que ele procura.
///
/// O corpo não some: vai para o depósito e volta por `ler_resultado`, pedaço a
/// pedaço, quando o modelo pedir. Um erro é a resposta da ferramenta, não um
/// despejo — o motivo chega por inteiro.
fn texto_para_modelo(derrame: Option<&PathBuf>, ok: bool, texto: String) -> String {
    match derrame {
        Some(pasta) if ok => derrame::derramar(pasta, &texto).unwrap_or(texto),
        _ => texto,
    }
}

/// O histórico com os blocos de estado encaixados depois do prompt de sistema,
/// antes de qualquer turno: o objetivo de um agente de fundo, a memória que o RAG
/// recuperou para o pedido e as pastas concedidas agora. A ordem não é estética: o
/// prompt abre a conversa com o que o modelo sempre foi, o objetivo diz o que ele
/// tem de conseguir no fim, memória e pastas dizem o que ele sabe e onde pode
/// mexer, e só então vêm as mensagens. Sem bloco, a lista é a mesma que veio —
/// clonar um histórico inteiro por turno custaria tokens de cópia para não mudar
/// nada.
///
/// A memória é a exceção, e por desempenho: ela muda a cada pedido (é a busca do
/// RAG sobre o texto novo). Posta no topo, ela mudava os primeiros tokens do
/// prompt a cada turno, e o cache de prefixo da placa (`passo_com_prefixo`)
/// deixava de valer logo depois do prompt de sistema — o histórico inteiro era
/// prefilado de novo em cada mensagem, e o turno ficava mais lento quanto mais
/// longa a conversa. Por isso ela entra colada no último pedido do usuário: o que
/// vem antes dele é idêntico ao turno anterior e sai do cache. Colada no texto do
/// pedido, e não como `system` no meio da conversa, porque vários templates
/// (Gemma, alguns Qwen) recusam ou deslocam um `system` fora da primeira posição.
/// Isso é só o prompt renderizado: o histórico gravado não muda.
fn com_estado(
    history: &[ChatMessage],
    objetivo: Option<&str>,
    memoria: Option<&str>,
    pastas: Option<&str>,
) -> Vec<ChatMessage> {
    let blocos: Vec<&str> = [objetivo, pastas]
        .into_iter()
        .flatten()
        .filter(|b| !b.trim().is_empty())
        .collect();
    let memoria = memoria.filter(|m| !m.trim().is_empty());
    let ultimo_pedido = history.iter().rposition(|m| m.role == "user");
    // Sem pedido do usuário para colar, a memória volta para o topo: perder o
    // cache é melhor do que perder a lembrança.
    let memoria_no_topo = memoria.filter(|_| ultimo_pedido.is_none());
    if blocos.is_empty() && memoria.is_none() {
        return history.to_vec();
    }
    let depois_do_prompt = usize::from(history.first().map(|m| m.role == "system").unwrap_or(false));
    let mut prompt = Vec::with_capacity(history.len() + blocos.len() + 1);
    prompt.extend_from_slice(&history[..depois_do_prompt]);
    for bloco in objetivo
        .filter(|b| !b.trim().is_empty())
        .into_iter()
        .chain(memoria_no_topo)
        .chain(pastas.filter(|b| !b.trim().is_empty()))
    {
        prompt.push(ChatMessage::new("system", bloco.to_string()));
    }
    for (i, mensagem) in history.iter().enumerate().skip(depois_do_prompt) {
        match (memoria, ultimo_pedido) {
            (Some(lembranca), Some(alvo)) if i == alvo => {
                let mut pedido = mensagem.clone();
                pedido.content = format!("{lembranca}\n\n{}", mensagem.content);
                prompt.push(pedido);
            }
            _ => prompt.push(mensagem.clone()),
        }
    }
    prompt
}

/// A cabeça do recorte: a posição mais cedo da conversa que ainda deixa o
/// prompt caber. `medir` devolve quantos tokens tem o prompt cortando antes de
/// uma posição, e só encolhe conforme a posição avança — é por isso que a busca
/// é binária. `None` é honesto: nem sobrando só o último pedido cabe.
fn cabeca_que_cabe(
    cabecas: &[usize],
    limite: usize,
    medir: &dyn Fn(usize) -> Result<usize>,
) -> Result<Option<usize>> {
    let Some(&ultimo) = cabecas.last() else {
        return Ok(None);
    };
    if medir(ultimo)? > limite {
        return Ok(None);
    }
    let mut baixo = 0usize;
    let mut alto = cabecas.len() - 1;
    while baixo < alto {
        let meio = (baixo + alto) / 2;
        if medir(cabecas[meio])? <= limite {
            alto = meio;
        } else {
            baixo = meio + 1;
        }
    }
    Ok(Some(cabecas[baixo]))
}

/// A última fronteira cujo pedido de resumo ainda cabe. O pedido cresce com o
/// prefixo, então a busca é binária como a do recorte; `None` significa que nem
/// a primeira unidade completa pode ser lida pelo resumo.
fn ultima_fronteira_cabe(
    cabecas: &[usize],
    cabe: &dyn Fn(usize) -> Result<bool>,
) -> Result<Option<usize>> {
    let Some(&ultimo) = cabecas.last() else {
        return Ok(None);
    };
    if !cabe(ultimo)? {
        if !cabe(cabecas[0])? {
            return Ok(None);
        }
        let mut baixo = 0usize;
        let mut alto = cabecas.len() - 1;
        while baixo + 1 < alto {
            let meio = (baixo + alto) / 2;
            if cabe(cabecas[meio])? {
                baixo = meio;
            } else {
                alto = meio;
            }
        }
        return Ok(Some(cabecas[baixo]));
    }
    Ok(Some(ultimo))
}

/// Onde a conversa pode ser dobrada sem mentir para o modelo: o começo de um
/// pedido da pessoa ou o começo de uma rodada de ferramenta. Um resultado de
/// ferramenta nunca é fronteira — deixá-lo sozinho, sem a chamada que o produziu,
/// é o modelo lendo uma resposta órfã.
fn fronteiras(history: &[ChatMessage], desde: usize) -> Vec<usize> {
    (desde + 1..history.len())
        .filter(|&i| {
            let m = &history[i];
            m.role == "user" || (m.role == "assistant" && m.tool_calls.is_some())
        })
        .collect()
}

/// O que a janela decidiu sobre uma conversa. Três saídas, cada uma com um dono:
/// o turno escreve o resumo, o turno devolve o erro.
///
/// `pub(crate)` não é folga de visibilidade: é a bancada conferir a decisão
/// mesma que o turno obedece, caso a caso, com o motor real em placa.
pub(crate) enum Encaixe {
    /// Cabe. O prompt medido e quantas mensagens entraram como resumo.
    Cabe { prompt: Prompt, dobradas: usize },
    /// Não cabe. Dobre as mensagens de `desde` até `ate` no resumo e meça de
    /// novo; `ate` é fronteira de turno, nunca meio de resposta.
    Dobre { desde: usize, ate: usize },
    /// Nem sobrando só o pedido atual cabe. Os números são os que a interface
    /// precisa dizer: a janela, o prompt fixo (identidade mais ferramentas) e o
    /// que a pessoa escreveu.
    SemLugar { janela: usize, fixo: usize, pedido: usize },
}

/// O prompt cabe na janela por construção: quando não cabe, as mensagens mais
/// antigas não são derrubadas — elas viram resumo escrito pelo próprio modelo,
/// que entra no prompt no lugar delas. O histórico guardado fica inteiro, a
/// conversa na tela não perde linha nenhuma, e o que o modelo deixa de ler ao pé
/// da letra ele passa a ler condensado. O prompt de sistema nunca sai, porque é
/// ele que diz quem o modelo é.
///
/// A reserva é o que impede a compactação de correr atrás do próprio rabo: sem
/// espaço separado para o resumo, o corte escolhido caberia até o resumo nascer
/// — e aí nasceria sem onde ficar.
///
/// `cabecilha` é texto que entra depois do prompt de geração, na boca do
/// assistente. Ela conta na medida porque ocupa a janela igual a qualquer token
/// lido.
pub(crate) fn encaixe(
    gerador: &dyn Gerador,
    template: &ChatTemplate,
    history: &[ChatMessage],
    config: &TurnConfig,
    cabecilha: Option<&str>,
    resumo: Option<&Resumo>,
) -> Result<Encaixe> {
    let janela = gerador.janela();
    let limite = compactacao::limite(janela, config.params.max_tokens);
    let macio = compactacao::limite_macio(janela, config.params.max_tokens);
    let base = usize::from(history.first().map(|m| m.role == "system").unwrap_or(false));
    // Índice da primeira mensagem que ainda não está no resumo.
    let desde = resumo.map(|r| r.ate.max(base)).unwrap_or(base);
    // `com_resumo` é o que distingue "o que está de pé agora" de "o que sobra
    // depois de dobrar": na segunda conta o texto velho sai e o resumo novo —
    // ainda não escrito — entra mais adiante, com o teto dele reservado.
    let medir = |cabeca: usize, com_resumo: bool| -> Result<Prompt> {
        let mut recorte = Vec::with_capacity(base + 1 + history.len() - cabeca);
        recorte.extend_from_slice(&history[..base]);
        if com_resumo {
            if let Some(r) = resumo {
                recorte.push(r.mensagem());
            }
        }
        recorte.extend_from_slice(&history[cabeca..]);
        let conversa = com_estado(
            &recorte,
            config.objetivo.as_deref(),
            config.memoria.as_deref(),
            config.pastas.as_deref(),
        );
        let texto = template
            .render(&conversa, config.tools, config.enable_thinking)
            .context(tr("erros.renderizarConversa", &[]))?;
        let texto = match cabecilha {
            Some(cabeca) => format!("{texto}{cabeca}"),
            None => texto,
        };
        let ids = gerador.codificar(&texto)?;
        Ok(Prompt { texto, ids })
    };

    // Cortar em `desde` é não cortar nada agora: o que está de pé, com o resumo
    // que já existe.
    let prompt = medir(desde, true)?;
    if prompt.ids.len() <= macio {
        return Ok(Encaixe::Cabe { prompt, dobradas: desde - base });
    }

    let dobras = fronteiras(history, desde);
    let resumiveis = match ultima_fronteira_cabe(&dobras, &|ate| {
        compactacao::resumo_cabe(
            gerador,
            template,
            resumo.map(|r| r.texto.as_str()),
            &history[desde..ate],
        )
    })? {
        Some(ate) => {
            let posicao = dobras
                .iter()
                .position(|&i| i == ate)
                .expect("a fronteira devolvida pertence à lista");
            &dobras[..=posicao]
        }
        None => &[],
    };
    let teto_dobrado = limite.saturating_sub(compactacao::RESERVA);
    let Some(ate) = cabeca_que_cabe(resumiveis, teto_dobrado, &|i| Ok(medir(i, false)?.ids.len()))?
    else {
        // Nada a dobrar, ou o que sobra ainda não cabe — com a janela do modelo
        // inteiro dentro, o que não couber é maior que a conversa.
        if prompt.ids.len() <= limite {
            return Ok(Encaixe::Cabe { prompt, dobradas: desde - base });
        }
        let minima = dobras.last().copied().unwrap_or(desde);
        let pedido = medir(minima, true)?.ids.len();
        let fixo = medir(history.len(), false)?.ids.len();
        return Ok(Encaixe::SemLugar { janela, fixo, pedido });
    };
    Ok(Encaixe::Dobre { desde, ate })
}

/// O corte de uma dobra que a pessoa pediu, e não a janela. As réguas são as
/// mesmas do turno — fronteira de rodada, resumo cabendo no teto dele — porque
/// uma segunda maneira de dobrar é uma segunda maneira de errar. A diferença é o
/// quanto se dobra: o turno corta o mínimo para caber, o pedido comprime até a
/// última fronteira que o resumo ainda consegue carregar, que é o que "libera a
/// janela" quer dizer.
///
/// `None` é a verdade dita, não um zero inventado: ainda não há um turno inteiro
/// atrás do resumo atual para comprimir.
pub fn dobras_pedidas(
    gerador: &dyn Gerador,
    template: &ChatTemplate,
    history: &[ChatMessage],
    resumo: Option<&Resumo>,
) -> Result<Option<(usize, usize)>> {
    corte_pedido(history, resumo, &|trecho| {
        compactacao::resumo_cabe(gerador, template, resumo.map(|r| r.texto.as_str()), trecho)
    })
}

/// A mesma conta com a régua nas mãos de quem chama. Separada porque é ela que se
/// confere sem placa: onde a dobra começa, o que é fronteira e o que acontece
/// quando nenhum resumo cabe.
fn corte_pedido(
    history: &[ChatMessage],
    resumo: Option<&Resumo>,
    cabe: &dyn Fn(&[ChatMessage]) -> Result<bool>,
) -> Result<Option<(usize, usize)>> {
    let base = usize::from(history.first().map(|m| m.role == "system").unwrap_or(false));
    let desde = resumo.map(|r| r.ate.max(base)).unwrap_or(base);
    let dobras = fronteiras(history, desde);
    let Some(ate) = ultima_fronteira_cabe(&dobras, &|ate| cabe(&history[desde..ate]))? else {
        return Ok(None);
    };
    Ok(Some((desde, ate)))
}

/// A cabeceira que fecha a prosa, quando a resposta é um arquivo cercado com
/// "eu criei". As duas metades juntas são o defeito: sem o corpo não há arquivo
/// sendo mostrado, sem a afirmação o corpo é só um exemplo que o usuário pediu.
///
/// Devolve `None` quando não há ferramenta de escrita conectada, quando o texto
/// não diz qual delas (mais de uma candidata e nenhuma citada), ou quando a
/// ferramenta não tem no esquema nem um caminho nem um corpo. O app não inventa
/// para onde escrever.
fn cabeca_de_chamada(resposta: &str, tools: &[ToolSpec]) -> Option<String> {
    // Ou ele diz que fez, ou diz que vai fazer e para pedindo licença. Os dois
    // deixam o disco como a resposta descreve, e os dois têm o corpo escrito por
    // ele mesmo abaixo, que é o que impede o app de inventar um arquivo.
    if !afirma_que_fez(resposta) && !promete_e_pede_licenca(resposta) {
        return None;
    }
    corpo_de_codigo(resposta)?;
    let candidatas: Vec<&ToolSpec> = tools.iter().filter(|t| t.alvo.escrita()).collect();
    let escolhida = match candidatas.len() {
        0 => return None,
        1 => candidatas[0],
        _ => {
            let citada: Vec<&ToolSpec> = candidatas
                .iter()
                .copied()
                .filter(|t| resposta.contains(&t.name))
                .collect();
            if citada.len() == 1 {
                citada[0]
            } else {
                return None;
            }
        }
    };
    Some(inicio_de_chamada(&escolhida.name))
}

/// O teto de tokens cortou o turno dentro de um pensamento que nunca fechou? É
/// o caso em que não existe resposta a mostrar: o `answer` fica vazio, e um
/// `Done` com ele seria o app jurando sucesso de uma resposta que a placa nunca
/// terminou de escrever. Uma chamada de ferramenta cortada tem continuação (o
/// `chamada_pendente` retoma o corpo); um bloco de pensamento aberto não tem —
/// a retoma dele é suprimida em `em_chamada` e não devolveria o texto à tela —,
/// então a saída honesta é dizer o motivo, não calar em vez de responder.
fn corte_em_pensamento_aberto(raw: &str, thinking_ligado: bool, stop: StopReason) -> bool {
    thinking_ligado
        && stop == StopReason::MaxTokens
        && raw.contains(THINK_OPEN)
        && !raw.contains(THINK_CLOSE)
}

/// O turno gastou o teto de tokens dentro de um pensamento que fechou, sem
/// sobrar palavra depois dele? É a outra metade do corte acima: ali o bloco nunca
/// terminou, aqui terminou e a resposta não veio. O `answer` é exatamente o texto
/// depois de `THINK_CLOSE`, então pensamento completo sem prosa é uma rodada
/// vazia com explicação: a placa escreveu texto que nunca foi resposta.
///
/// Só o teto ganha frase própria. Parado por EOS ou por marcador, o modelo
/// encerrou sozinho sem dizer nada — e aí «repita o pedido ou troque o modelo» é
/// de fato o que cabe; subir o limite não enche uma resposta que ele escolheu não
/// dar. O erro genérico neste caso manda o usuário procurar o problema na peça
/// errada: o que falta é espaço depois do pensamento, ou o pensamento nas Escalas.
fn pensamento_sem_resposta(raw: &str, thinking_ligado: bool, stop: StopReason) -> bool {
    if !thinking_ligado || stop != StopReason::MaxTokens {
        return false;
    }
    match raw.find(THINK_CLOSE) {
        Some(fecho) => raw[fecho + THINK_CLOSE.len()..].trim().is_empty(),
        None => false,
    }
}

/// A rodada abriu o pedido de uma ferramenta e nada dele virou execução? Esta
/// pergunta só é feita dentro de `calls.is_empty()`, então um marcador de chamada
/// no texto que sobrou é uma de duas formas: o corpo cortado pelo teto antes do
/// primeiro argumento inteiro, ou o nome de uma ferramenta que não está conectada.
/// Nas duas, `extrair` esconde o bloco da tela (`chat.rs:347`) e nada roda — com o
/// nome solto, `chamada_pendente` ainda recusa retomar, porque continuar uma
/// alucinação é só gastar a placa (`chat.rs:318`). A frase genérica conta «sem
/// texto nenhum e sem pedir ferramenta», e isso é mentira nas duas pontas: o pedido
/// existiu, e repetir o pedido não muda o que faltou. O corte não fica no nome da
/// ferramenta nem no tamanho do corpo: fica em dar espaço para a chamada inteira,
/// ou não pedir uma ferramenta que o app não tem.
fn chamada_descartada(answer: &str) -> bool {
    answer.contains(CALL_OPEN)
}

/// A placa gerou tokens e a pessoa não recebeu nenhum? O texto que a tela lê é o
/// `Emission::Delta` do stream visível, e esse stream esconde os tokens especiais
/// — é `TextStream::bruto`, o da vigia, que os vê. Um turno com `gerados > 0` e
/// `raw` em branco é o modelo devolvendo marcadores em vez de prosa, e não há
/// pedido do usuário que explique isso. A frase genérica («troque o modelo») deixa
/// o usuário procurando a resposta no lugar errado: o que está mudo aqui é o
/// encaixe entre o arquivo e o template do chat, não a vontade do modelo.
fn rodada_sem_texto_visivel(raw: &str, gerados: usize) -> bool {
    gerados > 0 && raw.trim().is_empty()
}

/// O que uma dobra de fato fez, dito pela rodada que a escreveu — não reconstruído
/// depois. `lidas` é o número da tela e do registro na `.aether`; `descartadas` é
/// a parte do trecho que não coube na régua do resumo e por isso não foi lida por
/// ninguém: esconder essa conta é a mesma falta de dizer que dobrou o que não
/// dobrou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeitoDeDobra {
    pub lidas: usize,
    pub descartadas: usize,
    pub tokens: usize,
}

/// O que uma chamada devolve ao laço, medida pela própria thread que a rodou.
/// `cancelada` diz que o trabalho não foi feito porque o turno caiu fora antes de
/// a thread começar — o lote devolve o buraco marcado em vez de um sucesso.
pub(crate) struct Execucao {
    pub ok: bool,
    pub texto: String,
    pub vista: Option<serde_json::Value>,
    pub ms: u64,
    pub cancelada: bool,
}

impl Execucao {
    fn falha(texto: String, ms: u64, cancelada: bool) -> Self {
        Self { ok: false, texto, vista: None, ms, cancelada }
    }
}

/// Como uma rodada executa um trecho das chamadas que o modelo pediu.
enum Lote {
    /// Uma chamada sozinha, na ordem pedida: é o caminho de sempre para quem
    /// escreve, apaga ou fala com o mundo.
    Serial(usize),
    /// Duas ou mais chamadas de leitura seguidas: podem rodar juntas porque
    /// nenhuma delas muda o que a outra lê.
    Paralelo(Vec<usize>),
}

/// O recorte de uma rodada em lotes. Só entram no paralelo as chamadas cujo nome
/// o chamador declarou como `ReadOnly` — o efeito é do cadastro da ferramenta
/// (`ToolInfo::effect`), não uma suposição daqui. Uma corrida de uma chamada só
/// volta a ser serial: não há com quem se sobrepor, e o caminho dela continua
/// exatamente o de antes. Uma chamada que escreve quebra a corrida: o modelo pôs
/// as pedidas numa ordem, e "escreve X e depois lê X" é uma dependência real.
fn lotes_de(calls: &[ToolCall], somente_leitura: &HashSet<String>) -> Vec<Lote> {
    let mut lotes: Vec<Lote> = Vec::new();
    for (i, call) in calls.iter().enumerate() {
        if !somente_leitura.contains(&call.name) {
            lotes.push(Lote::Serial(i));
            continue;
        }
        match lotes.last_mut() {
            Some(Lote::Paralelo(corrida)) => corrida.push(i),
            _ => lotes.push(Lote::Paralelo(vec![i])),
        }
    }
    lotes
        .into_iter()
        .map(|lote| match lote {
            Lote::Paralelo(corrida) if corrida.len() < 2 => Lote::Serial(corrida[0]),
            outro => outro,
        })
        .filter(|lote| match lote {
            Lote::Paralelo(corrida) => !corrida.is_empty(),
            Lote::Serial(_) => true,
        })
        .collect()
}

/// Roda uma chamada e cronometra do jeito que o cartão mostra. Um `Err` é
/// resultado, não fim de turno: o modelo precisa ler que a ferramenta não rodou
/// para não afirmar que rodou.
fn roda_uma(
    call: &ToolCall,
    run_tool: &(dyn Fn(&ToolCall) -> Result<ToolOutcome> + Sync),
    cancel: &AtomicBool,
) -> Execucao {
    if cancel.load(Ordering::Relaxed) {
        return Execucao::falha(tr("erros.pedidoCancelado", &[]), 0, true);
    }
    let inicio = std::time::Instant::now();
    let (ok, texto, vista) = match run_tool(call) {
        Ok(saida) => (true, saida.text, saida.vista),
        Err(error) => (false, format!("{error:#}"), None),
    };
    let ms = inicio.elapsed().as_millis() as u64;
    // O token pode ter caído enquanto a ferramenta trabalhava: o executor já corta
    // por dentro, e aqui o lote inteiro fica sabendo que aquele buraco é
    // cancelamento e não resposta.
    let cancelada = cancel.load(Ordering::Relaxed);
    Execucao { ok, texto, vista, ms, cancelada }
}

/// As chamadas de leitura de uma corrida, juntas. O resultado sai **na ordem
/// pedida**, não na ordem de término: o histórico e os cartões são numerados pelo
/// índice da corrida, e uma thread que termina antes não tem o direito de trocar
/// de lugar com a irmã.
///
/// `thread::scope` é o que garante que o lote fecha com todas as threads dele
/// mortas: sair daqui com uma thread solta seria escrever no histórico por fora
/// do turno. Uma chamada que entra em pânico vira resultado errado em vez de
/// derrubar as irmãs que já terminaram — no caminho serial o pânico sempre caiu
/// no chão do turno, e aqui ele não pode levar os cartões das outras.
fn roda_em_lote(
    calls: &[ToolCall],
    indices: &[usize],
    cancel: &AtomicBool,
    run_tool: &(dyn Fn(&ToolCall) -> Result<ToolOutcome> + Sync),
) -> Vec<Execucao> {
    std::thread::scope(|escopo| {
        let alças: Vec<(usize, _)> = indices
            .iter()
            .map(|&i| {
                let alça = escopo.spawn(move || {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        roda_uma(&calls[i], run_tool, cancel)
                    }))
                    .unwrap_or_else(|_| {
                        let ms = 0;
                        Execucao::falha(
                            format!("a ferramenta {} caiu antes de devolver resultado", calls[i].name),
                            ms,
                            cancel.load(Ordering::Relaxed),
                        )
                    })
                });
                (i, alça)
            })
            .collect();
        let mut saída = Vec::with_capacity(alças.len());
        for (i, alça) in alças {
            // `join` só devolve `Err` se o próprio `catch_unwind` tiver caído junto
            // com a thread; o buraco continua marcado como erro de ferramenta.
            saída.push(alça.join().unwrap_or_else(|_| {
                Execucao::falha(
                    format!("a ferramenta {} caiu antes de devolver resultado", calls[i].name),
                    0,
                    cancel.load(Ordering::Relaxed),
                )
            }));
        }
        saída
    })
}

/// Pede o problema a outra fonte e devolve `true` quando o turno passou a ter um
/// parecer na mesa. Uma tentativa por turno, contada **antes** da resposta chegar: uma
/// reserva caída não é re-perguntada a cada volta, e quem assiste não paga duas vezes
/// pelo mesmo silêncio. `false` deixa o laço onde ele já estava — o corte de repetição
/// corta, a escada de falhas continua sendo escada — e o cartão sai mesmo sem parecer,
/// dizendo por que não saiu.
fn pedir_fora(
    atolando: &mut Atolar,
    parecer: &mut Option<String>,
    motivo: String,
    rodadas: usize,
    mut escalar: impl FnMut(&Atolamento) -> Escala,
    mut emit: impl FnMut(SessionEventKind),
) -> bool {
    if parecer.is_some() || atolando.pedidas > 0 {
        return false;
    }
    atolando.pedidas += 1;
    let falhas = atolando.nomes.clone();
    let inicio = std::time::Instant::now();
    let escala = escalar(&Atolamento { motivo: motivo.clone(), falhas: &falhas, rodadas });
    let ms = inicio.elapsed().as_millis() as u64;
    match escala {
        Escala::Parecer { quem, texto } if !texto.trim().is_empty() => {
            // A fila e a escada zeram junto com o parecer: medir escada antiga contra
            // uma resposta que acabou de chegar acusaria de atolar um turno que tem
            // novidade na mesa.
            atolando.seguidas = 0;
            atolando.nomes.clear();
            *parecer =
                Some(tr("conversa.escaladaBloco", &[("quem", &quem), ("texto", &texto)]));
            emit(SessionEventKind::Escalada { quem, motivo, texto, erro: None, ms });
            return true;
        }
        Escala::Parecer { quem, .. } => emit(SessionEventKind::Escalada {
            quem,
            motivo,
            texto: String::new(),
            erro: Some(tr("conversa.escaladaVazia", &[])),
            ms,
        }),
        Escala::Vazio { por_que } => emit(SessionEventKind::Escalada {
            quem: String::new(),
            motivo,
            texto: String::new(),
            erro: Some(por_que),
            ms,
        }),
    }
    false
}

/// Um turno completo: gera, executa as ferramentas que o modelo pediu e volta a
/// gerar com os resultados, até responder em prosa ou atingir o teto de rodadas.
///
/// `somente_leitura` são os nomes qualificados das ferramentas cujo efeito
/// declarado é `ReadOnly`: só estes se sobrepem dentro de uma rodada. Quem
/// escreve, apaga ou sai pela rede continua uma por vez, porque o gate Ask é uma
/// fila de uma resposta por vez e porque o efeito de uma chamada pode ser justamente
/// o que a próxima ia ler.
///
/// `escalar` é a mão que conhece as outras fontes, e o laço não sabe o que ela sabe:
/// quem pergunta é daqui (uma escada de chamadas que não rodaram, ou a mesma chamada
/// pedida pela terceira vez), quem responde é de fora, e o parecer entra no prompt como
/// bloco de sistema no topo — nunca como mensagem no meio da conversa, pelo mesmo
/// motivo do `memoria` em `com_estado`. Um turno sem reserva termina como terminava.
pub fn run_turn(
    gerador: &mut dyn Gerador,
    template: &ChatTemplate,
    history: &Mutex<Vec<ChatMessage>>,
    config: &TurnConfig<'_>,
    turn_id: u64,
    cancel: &AtomicBool,
    somente_leitura: &HashSet<String>,
    mut emit: impl FnMut(SessionEventKind),
    run_tool: impl Fn(&ToolCall) -> Result<ToolOutcome> + Sync,
    mut persistir_resumo: impl FnMut(&Resumo, &FeitoDeDobra) -> Result<()>,
    mut escalar: impl FnMut(&Atolamento) -> Escala,
) -> Result<TurnOutcome> {
    // O que fecha um turno é o vocabulário do modelo que está em memória, e não
    // um marcador suposto: um arquivo cujo EOS é outro token pararia sempre no
    // limite de tokens. O marcador de turno continua na lista porque um modelo
    // que desanda a repetir ChatML precisa de onde cair.
    let mut stop: Vec<String> = gerador.paradas();
    if !stop.iter().any(|s| s == TURN_MARKER) {
        stop.push(TURN_MARKER.to_string());
    }
    // Os nomes das ferramentas conectadas é que dizem onde termina uma chamada:
    // um objeto JSON com um `name` que não está aqui é prosa, não execução.
    let nomes: Vec<&str> = config.tools.iter().map(|t| t.name.as_str()).collect();
    let mut rounds = 0usize;
    // As chamadas repetidas do turno. O `rounds` acima mede quanto o turno custa;
    // isto mede se ele anda.
    let mut repeticoes = Repeticoes::default();
    // As chamadas que não rodaram do turno. `rounds` mede o custo, `repeticoes` mede
    // se o turno anda, isto mede se o turno esbarra: três paredes seguidas são outra
    // notícia, e a resposta para ela não é mais uma volta da mesma placa.
    let mut atolando = Atolar::default();
    // O parecer de fora, uma vez pedido. Entra em toda rodada seguinte como bloco de
    // sistema no topo do prompt: o histórico gravado continua sendo o que a pessoa
    // pediu e o que o modelo respondeu.
    let mut parecer: Option<String> = None;
    // Continuações de uma mesma chamada cortada no teto. Não é rodada de
    // ferramenta — nada foi executado —, mas também não é para ir até o modelo
    // cansar: o teto é o espaço que sobra na janela, e o `CONTINUACOES_MAX` é a
    // rede de segurança. Sem teto nenhum, a ferramenta diria o que faltou.
    let mut continuacoes = 0usize;
    let mut prompt_tokens = 0usize;
    let mut reused_tokens = 0usize;
    let mut generated_tokens = 0usize;
    let mut prompt_ms = 0u64;
    let mut decode_ms = 0u64;
    let mut thinking = String::new();
    // A cabeceira que fecha a saída em prosa, quando o modelo mostrou um arquivo
    // em vez de escrevê-lo. Uma vez só: insistir duas vezes seria o app falando
    // pelo modelo.
    let mut cabecilha: Option<String> = None;
    // `cabecilha` volta a `None` a cada rodada consumida, então ela sozinha não
    // guarda a promessa de "uma vez": sem este bool o turno pode reinvestir a
    // cabeceira indefinidamente enquanto o modelo responder em prosa.
    let mut cabeceira_usada = false;
    // O que a conversa já tem de resumo, e o que este turno pode acrescentar a
    // ele. É aqui dentro e não no `config` porque um turno com ferramentas pode
    // dobrar mais de uma vez antes de responder.
    let mut resumo = config.resumo.clone();
    let mut sintese_sem_ferramentas = false;
    // Uma só retomada da síntese, para o caso de o modelo imitar a chamada outra
    // vez sem escrever prosa nenhuma. Sem o bool o turno reinvestiria a instrução
    // indefinidamente.
    let mut sintese_repedida = false;
    let mut resposta_parcial = String::new();
    let mut continuacoes_resposta = 0usize;

    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!(tr("erros.pedidoCancelado", &[]));
        }
        let mut objetivo = if sintese_sem_ferramentas {
            let mut instrucao = tr("conversa.finalizacaoSemFerramentas", &[]);
            if sintese_repedida {
                instrucao.push('\n');
                instrucao.push_str(&tr("conversa.finalizacaoSoEmProsa", &[]));
            }
            Some(match config.objetivo.as_deref() {
                Some(objetivo) => format!("{objetivo}\n\n{instrucao}"),
                None => instrucao,
            })
        } else {
            config.objetivo.clone()
        };
        if let Some(bloco) = parecer.as_deref() {
            objetivo = Some(match objetivo.take() {
                Some(objetivo) => format!("{objetivo}\n\n{bloco}"),
                None => bloco.to_string(),
            });
        }
        if !resposta_parcial.is_empty() {
            let instrucao = tr(
                "conversa.continuarResposta",
                &[("texto", resposta_parcial.as_str())],
            );
            objetivo = Some(match objetivo {
                Some(objetivo) => format!("{objetivo}\n\n{instrucao}"),
                None => instrucao,
            });
        }
        let config_rodada = TurnConfig {
            tools: if sintese_sem_ferramentas {
                &[]
            } else {
                config.tools
            },
            params: config.params,
            enable_thinking: config.enable_thinking,
            max_rounds: config.max_rounds,
            resumo: resumo.clone(),
            memoria: config.memoria.clone(),
            objetivo,
            pastas: config.pastas.clone(),
            derrame: config.derrame.clone(),
        };
        // A conversa viva, fora do lock: dobrar é um turno de geração, e segurar
        // o histórico enquanto o modelo escreve é prender a tela que o lê.
        let conversa = trava_historico(history).to_vec();
        let (prompt, dobradas) = loop {
            let decidido = encaixe(
                gerador,
                template,
                &conversa,
                &config_rodada,
                cabecilha.as_deref(),
                resumo.as_ref(),
            )?;
            match decidido {
                Encaixe::Cabe { prompt, dobradas } => break (prompt, dobradas),
                Encaixe::Dobre { desde, ate } => {
                    if cancel.load(Ordering::Relaxed) {
                        bail!(tr("erros.pedidoCancelado", &[]));
                    }
                    let (texto, gasto, lidas) = compactacao::dobrar(
                        gerador,
                        template,
                        config.params,
                        resumo.as_ref().map(|r| r.texto.as_str()),
                        &conversa[desde..ate],
                        cancel,
                    )?;
                    // O resumo é um turno de verdade: leu tokens e escreveu
                    // tokens, na placa. Contá-lo no turno é o que faz a medida
                    // dizer quanto o pedido custou, e não quanto custou ignorando
                    // o que foi preciso para caber.
                    prompt_tokens += gasto.prompt_tokens;
                    reused_tokens += gasto.reused_tokens;
                    generated_tokens += gasto.generated_tokens;
                    prompt_ms += gasto.prompt_ms;
                    decode_ms += gasto.decode_ms;
                    let feito = FeitoDeDobra {
                        lidas,
                        descartadas: (ate - desde).saturating_sub(lidas),
                        tokens: gasto.generated_tokens,
                    };
                    emit(SessionEventKind::Resumo {
                        texto: texto.clone(),
                        mensagens: feito.lidas,
                        // O trecho saiu do prompt inteiro; o que não coube na
                        // régua do resumo não foi lido nem condensado. Esconder
                        // essa conta é a mesma falta de dizer que dobrou o que
                        // não dobrou — com um número a menos na tela.
                        descartadas: feito.descartadas,
                        tokens: feito.tokens,
                    });
                    resumo = Some(Resumo { texto, ate: desde + lidas });
                    persistir_resumo(
                        resumo.as_ref().expect("resumo recém-escrito"),
                        &feito,
                    )?;
                }
                Encaixe::SemLugar { janela, fixo, pedido } => {
                    // A última saída, e só depois de dobrar o que dava para
                    // dobrar: o que não cabe aqui não cabe nem sem conversa.
                    bail!(tr(
                        "erros.janelaSemLugar",
                        &[
                            ("janela", &janela.to_string()),
                            ("fixo", &fixo.to_string()),
                            ("pedido", &pedido.to_string()),
                        ]
                    ));
                }
            }
        };

        let mut raw = String::new();
        let mut shown = 0usize;
        let mut thought = 0usize;
        // A cabeceira já é o começo da chamada: o que vem dela em diante não é
        // prosa para mostrar, são o caminho e o corpo do arquivo.
        let em_chamada = cabecilha.is_some();
        // O escopo existe pelo empréstimo: `ao_emitir` segura `raw` e `emit` por
        // mutável, e os dois continuam sendo lidos logo abaixo, depois da geração.
        let generation = {
            let mut ao_emitir = |emission: Emission| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let replaced = match emission {
                    Emission::Delta(piece) => {
                        raw.push_str(&piece);
                        false
                    }
                    Emission::Replace(text) => {
                        raw = text;
                        true
                    }
                };
                if em_chamada {
                    return;
                }
                let start = answer_start(&raw, config.enable_thinking);
                if config.enable_thinking {
                    let close = raw.find(THINK_CLOSE).unwrap_or(raw.len());
                    let open = raw.find(THINK_OPEN).map(|i| i + THINK_OPEN.len()).unwrap_or(0);
                    if close > open && close > thought {
                        emit(SessionEventKind::Thinking { text: raw[open..close].to_string() });
                        thought = close;
                    }
                }
                let end = visible_end(&raw, start);
                if replaced {
                    emit(SessionEventKind::Replace { text: raw[start..end].to_string() });
                } else if end > shown {
                    emit(SessionEventKind::Delta { text: raw[shown..end].to_string() });
                }
                shown = end;
            };
            gerador.gerar(&prompt, config.params, &stop, cancel, &mut ao_emitir)?
        };
        let cabecilha_usada = cabecilha.take();
        // O texto do assistente é a chamada inteira, não o pedaço que saiu
        // depois da cabeceira: é assim que o histórico renderiza o mesmo prompt.
        let raw = match &cabecilha_usada {
            Some(p) => format!("{p}{}", generation.text),
            None => generation.text,
        };

        prompt_tokens += generation.prompt_tokens;
        reused_tokens += generation.reused_tokens;
        generated_tokens += generation.generated_tokens;
        prompt_ms += generation.prompt_ms;
        decode_ms += generation.decode_ms;
        if generation.stop == StopReason::Cancelled {
            bail!(tr("erros.pedidoCancelado", &[]));
        }

        // O teto de tokens cortou o corpo de um arquivo no meio. Rodar a chamada
        // pela metade é o que cria um arquivo vazio com a cara de sucesso: o
        // `caminho` já fechou, o corpo não. O que fecha o serviço é continuar de
        // onde o modelo parou — o texto dele vira prefilo e a rodada seguinte só
        // escreve o resto, sem uma linha inventada pelo app. Com teto próprio,
        // porque insistir sem fim seria queimar a placa numa resposta que não
        // termina: aí a chamada roda com o que tem e a ferramenta diz o que
        // faltou, em vez de calar.
        // O teto de três retomas foi medido e perdido: o corpo de uma página de
        // 3,6 KB em HTML passa de 1.200 tokens, e 3 × 400 do usuário não chegam
        // lá. A chamada fechava cortada, a ferramenta devolvia "falta o
        // argumento", e o modelo recomeçava o arquivo inteiro a cada rodada até
        // estourar o limite de rodadas. O que limita a retoma é o espaço que
        // sobra na janela — cada retoma prefila o prompt com o corpo já escrito.
        // Cabe, continua; não cabe, roda com o que tem e a ferramenta diz o que
        // faltou, em vez de calar.
        if !sintese_sem_ferramentas
            && gerador.aceita_prefixo()
            && generation.stop == StopReason::MaxTokens
            && retomada_cabe(
                generation.prompt_tokens,
                generation.generated_tokens,
                gerador.janela(),
                config.params.max_tokens,
                continuacoes,
            )
        {
            if let Some(aberta) = chamada_pendente(&raw, &nomes) {
                continuacoes += 1;
                emit(SessionEventKind::Replace { text: String::new() });
                cabecilha = Some(aberta);
                continue;
            }
        }

        let answer = if config.enable_thinking {
            match raw.find(THINK_CLOSE) {
                Some(i) => {
                    let open = raw.find(THINK_OPEN).map(|j| j + THINK_OPEN.len()).unwrap_or(0);
                    if i > open {
                        thinking = raw[open..i].trim().to_string();
                    }
                    raw[i + THINK_CLOSE.len()..].to_string()
                }
                None => String::new(),
            }
        } else {
            raw.clone()
        };

        // O pensamento foi cortado antes de fechar: `answer` está vazio, mas o
        // modelo não terminou — é falha, não uma resposta em branco de sucesso.
        if corte_em_pensamento_aberto(&raw, config.enable_thinking, generation.stop) {
            bail!(tr("erros.pensamentoTruncado", &[]));
        }

        let chamadas_detectadas = chamadas_unicas(parse_tool_calls(&answer, &nomes));
        // A rodada de síntese vai sem ferramentas no prompt, mas um modelo que
        // passou doze voltas chamando imita a chamada outra vez — é o ritmo que a
        // conversa inteira tem diante dele. Errar o turno nesse caso era o absurdo:
        // o trabalho das voltas anteriores é real, e a prosa escrita junto da
        // chamada respondia ao pedido. Fica a prosa; a chamada imitada não executa,
        // e o histórico recebe o texto limpo (`texto_historico` abaixo) para não
        // aprender o padrão de novo. Sem prosa nenhuma, a instrução sobe de tom uma
        // vez; na segunda vez sem prosa também, não há o que dizer.
        if sintese_sem_ferramentas && !chamadas_detectadas.is_empty() {
            let prosa = strip_tool_calls(&answer, &nomes).trim().to_string();
            if prosa.is_empty() && !sintese_repedida {
                sintese_repedida = true;
                emit(SessionEventKind::Replace { text: String::new() });
                continue;
            }
            if prosa.is_empty() {
                bail!(tr("erros.respostaFinalVazia", &[]));
            }
        }
        let calls = if sintese_sem_ferramentas { Vec::new() } else { chamadas_detectadas };
        if calls.is_empty() {
            // O modelo pôs o arquivo na tela e disse que criou. Enquanto a
            // resposta for prosa, nada aconteceu: quem lê vê "criei" e o disco
            // continua vazio. Uma vez, e só uma, a saída em prosa é fechada e
            // ele recomeça de dentro da chamada — o caminho e o corpo continuam
            // sendo os dele, e a aprovação continua sendo de quem assiste.
            if !cabeceira_usada && rounds == 0 && gerador.aceita_prefixo() {
                if let Some(cabeca) = cabeca_de_chamada(&answer, config.tools) {
                    cabeceira_usada = true;
                    emit(SessionEventKind::Replace { text: String::new() });
                    cabecilha = Some(cabeca);
                    continue;
                }
            }
            let trecho = strip_tool_calls(&answer, &nomes);
            if generation.stop == StopReason::MaxTokens
                && continuacoes_resposta < CONTINUACOES_RESPOSTA_MAX
                && retomada_cabe(
                    generation.prompt_tokens,
                    generation.generated_tokens,
                    gerador.janela(),
                    config.params.max_tokens,
                    continuacoes_resposta,
                )
                && chamada_pendente(&raw, &nomes).is_none()
                && !trecho.trim().is_empty()
            {
                resposta_parcial = emendar(&resposta_parcial, &answer, &trecho);
                continuacoes_resposta += 1;
                continue;
            }
            let text = emendar(&resposta_parcial, &answer, &trecho).trim().to_string();
            if text.is_empty() {
                // Cinco histórias, cinco frases: falar de «limite de ferramentas»
                // num turno que não chegou perto do teto seria mentir sobre o que
                // houve, e cada ponta restante tem um remédio que a frase genérica
                // não dá — mais limite para o pensamento que comeu o teto, mais
                // limite ainda para a chamada cortada no meio, outro arquivo para a
                // rodada que só devolveu marcadores.
                let chave = if sintese_sem_ferramentas {
                    "erros.respostaFinalVazia"
                } else if pensamento_sem_resposta(&raw, config.enable_thinking, generation.stop) {
                    "erros.respostaSoPensamento"
                } else if chamada_descartada(&answer) {
                    "erros.respostaChamadaDescartada"
                } else if rodada_sem_texto_visivel(&raw, generation.generated_tokens) {
                    "erros.respostaSemTextoVisivel"
                } else {
                    "erros.respostaEmBranco"
                };
                let gerados = generation.generated_tokens.to_string();
                bail!(tr(chave, &[("tokens", &gerados)]));
            }
            // Contra o histórico da rodada, não contra o disco: o que trava é o
            // que o modelo está lendo agora, e é de lá que o eco tira exemplo.
            let anteriores: Vec<String> = conversa
                .iter()
                .filter(|m| m.role == "assistant")
                .map(|m| m.content.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            if eco(&text, &anteriores) {
                bail!(tr("erros.respostaEco", &[]));
            }
            let texto_historico = if sintese_sem_ferramentas || !resposta_parcial.is_empty() {
                text.clone()
            } else {
                raw.clone()
            };
            push(history, ChatMessage::new("assistant", texto_historico));
            let medicao = Medicao::novo(
                prompt_tokens,
                reused_tokens,
                generated_tokens,
                prompt_ms,
                decode_ms,
                generation.stop,
                dobradas,
                gerador.conta_estimada(),
            );
            emit(SessionEventKind::Done {
                text: text.clone(),
                rounds,
                medicao,
            });
            return Ok(TurnOutcome {
                turn_id,
                text,
                thinking,
                rounds,
                medicao,
                resumo,
            });
        }

        // O teto é custo, não diagnóstico. Cair aqui não quer dizer que o modelo
        // se repetiu — quer dizer que ele emendou voltas demais para o limite
        // ajustado, e a frase tem de dizer isso em vez de acusá-lo de laço.
        if let Some(veredito) = veredito_da_rodada(
            &mut repeticoes,
            &calls,
            somente_leitura,
            rounds,
            config.max_rounds,
        ) {
            match veredito {
                VereditoRodada::Repeticao(motivo) => {
                    // A mesma chamada pela terceira vez é o modelo batendo na mesma
                    // tecla. Antes de derrubar o turno, uma vez, pergunta-se a outra
                    // fonte o que fazer: se ela responder, o laço dá mais uma volta com
                    // o parecer no topo. Sem parecer, o corte é o de sempre, com a
                    // frase de sempre — a guarda não perdeu o dente, só teve uma
                    // chance de se corrigir antes de morder.
                    if pedir_fora(
                        &mut atolando,
                        &mut parecer,
                        motivo.clone(),
                        rounds,
                        &mut escalar,
                        &mut emit,
                    ) {
                        emit(SessionEventKind::Replace { text: String::new() });
                        continue;
                    }
                    bail!("{motivo}")
                }
                VereditoRodada::Teto(_) if !sintese_sem_ferramentas => {
                    sintese_sem_ferramentas = true;
                    emit(SessionEventKind::Replace {
                        text: String::new(),
                    });
                    continue;
                }
                VereditoRodada::Teto(motivo) => bail!("{motivo}"),
            }
        }
        rounds += 1;

        push(history, assistente_da_chamada(&answer, &calls, &nomes));

        for lote in lotes_de(&calls, somente_leitura) {
            match lote {
                Lote::Serial(i) => {
                    if cancel.load(Ordering::Relaxed) {
                        bail!(tr("erros.pedidoCancelado", &[]));
                    }
                    let call = &calls[i];
                    emit(SessionEventKind::ToolCall {
                        name: call.name.clone(),
                        arguments: call.arguments.clone(),
                    });
                    let execução = roda_uma(call, &run_tool, cancel);
                    if cancel.load(Ordering::Relaxed) || execução.cancelada {
                        // Interrompido no meio do lote: nada desta chamada entra no
                        // histórico, como entrava antes.
                        bail!(tr("erros.pedidoCancelado", &[]));
                    }
                    let Execucao { ok, texto, vista, ms, cancelada } = execução;
                    atolando.marcar(&call.name, completou(ok, vista.as_ref()), cancelada);
                    emit(SessionEventKind::ToolResult {
                        name: call.name.clone(),
                        ok,
                        text: texto.clone(),
                        vista,
                        ms,
                    });
                    // A pessoa vê o resultado inteiro; o histórico recebe uma janela
                    // declarada como janela, com o corpo guardado atrás do id.
                    let para_modelo = texto_para_modelo(config.derrame.as_ref(), ok, texto);
                    push(history, ChatMessage::new("tool", para_modelo));
                }
                Lote::Paralelo(indices) => {
                    if cancel.load(Ordering::Relaxed) {
                        bail!(tr("erros.pedidoCancelado", &[]));
                    }
                    // Os cartões abrem na ordem pedida, antes de qualquer resultado:
                    // um cartão fora de ordem é o defeito que a frente de identidade
                    // passou dias fechando, e aqui ele nasceria do término.
                    for &i in &indices {
                        emit(SessionEventKind::ToolCall {
                            name: calls[i].name.clone(),
                            arguments: calls[i].arguments.clone(),
                        });
                    }
                    let execuções = roda_em_lote(&calls, &indices, cancel, &run_tool);
                    // A espera aqui é pelo `join` de cada thread, não pelo resto do
                    // lote: o `CancellationToken` do turno corta por dentro do
                    // executor, então uma chamada em voo devolve erro de cancelamento
                    // em vez de terminarmos o trabalho. Não é parada instantânea de
                    // um processo já começado — é o mesmo teto que o caminho serial
                    // sempre teve.
                    if cancel.load(Ordering::Relaxed)
                        || execuções.iter().any(|e| e.cancelada)
                    {
                        // Lote cancelado não entra no histórico nem por metade: as
                        // linhas `tool` desta rodada são todas escritas depois do
                        // join, e aqui elas são descartadas juntas.
                        bail!(tr("erros.pedidoCancelado", &[]));
                    }
                    for (i, execução) in indices.iter().zip(execuções) {
                        let call = &calls[*i];
                        let Execucao { ok, texto, vista, ms, cancelada } = execução;
                        atolando.marcar(&call.name, completou(ok, vista.as_ref()), cancelada);
                        emit(SessionEventKind::ToolResult {
                            name: call.name.clone(),
                            ok,
                            text: texto.clone(),
                            vista,
                            ms,
                        });
                        let para_modelo = texto_para_modelo(config.derrame.as_ref(), ok, texto);
                        push(history, ChatMessage::new("tool", para_modelo));
                    }
                }
            }
        }
        // A escada de chamadas que não rodaram é outra notícia que a repetição: aqui o
        // modelo até muda o que pede, e quem não roda é a ferramenta — negar a parede
        // porque as chamadas eram diferentes é o erro de 07:48 ao contrário. Uma vez
        // só: se o parecer vier, a volta seguinte trabalha com ele; se não vier, o
        // turno segue exatamente o caminho de antes, com o cartão dizendo por quê.
        if atolando.seguidas >= FALHAS_SEGUIDAS_TETO {
            let escada = atolando.nomes.join(", ");
            let motivo = tr(
                "conversa.escaladaEscada",
                &[("n", &atolando.seguidas.to_string()), ("ferramentas", &escada)],
            );
            if pedir_fora(
                &mut atolando,
                &mut parecer,
                motivo,
                rounds,
                &mut escalar,
                &mut emit,
            ) {
                emit(SessionEventKind::Replace { text: String::new() });
                continue;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::engine::Generation;
    use super::*;

    #[test]
    fn started_serializa_como_evento_sem_campos_extras() {
        assert_eq!(
            serde_json::to_value(SessionEventKind::Started).unwrap(),
            serde_json::json!({ "type": "started" })
        );
        assert_eq!(
            serde_json::to_value(SessionEvent::new(7, "conversa", SessionEventKind::Started)).unwrap(),
            serde_json::json!({
                "turnId": 7,
                "conversationId": "conversa",
                "type": "started"
            })
        );
    }

    /// Vermelho-primeiro (A8): `push` fazia `expect("histórico envenenado")` e
    /// derrubava a thread. O histórico é `Vec<ChatMessage>` e toda mutação feita
    /// sob esta trava é uma operação **inteira** do vetor (`push`, `pop`,
    /// `clear`, atribuição): um panic segurando-a não deixa lista pela metade,
    /// deixa a conversa. E o panic cairia na thread errada — `ai_status` é um
    /// comando síncrono que lê esta mesma trava sem `Result` na assinatura, então
    /// não há motivo real a devolver: o que há é a conversa, e é ela que tem de
    /// voltar.
    #[test]
    fn o_historico_envenenado_devolve_a_conversa_em_vez_de_panicar() {
        let historia = std::sync::Arc::new(Mutex::new(vec![ChatMessage::new(
            "user",
            "a primeira fala",
        )]));
        let dentro = std::sync::Arc::clone(&historia);
        let envenenador = std::thread::spawn(move || {
            let _guard = dentro.lock().expect("histórico envenenado");
            panic!("um panic segurando o histórico");
        });
        let _ = envenenador.join();
        assert!(historia.is_poisoned(), "o teste não envenenou a trava do histórico");

        push(&historia, ChatMessage::new("assistant", "a resposta"));

        // Lido com a política explícita do teste, não com a do código: o que se
        // confere aqui é que `push` escreveu na conversa recuperada.
        let viva = historia.lock().unwrap_or_else(|envenenado| envenenado.into_inner());
        assert_eq!(viva.len(), 2, "a conversa envenenada perdeu linhas");
        assert_eq!(viva[0].content, "a primeira fala");
        assert_eq!(viva[1].content, "a resposta");
    }

    fn call_block(name: &str) -> String {
        format!(
            "{c}\n{f}{name}{gt}\n{p}message{gt}\noi\n{pc}\n{fc}\n{cc}",
            c = CALL_OPEN,
            f = concat!("<", "function="),
            gt = ">",
            p = concat!("<", "parameter="),
            pc = concat!("</", "parameter>"),
            fc = concat!("</", "function>"),
            cc = concat!("</", "tool_call>"),
        )
    }

    #[test]
    fn partial_marker_holds_back_only_a_real_prefix() {
        assert_eq!(partial_marker("olá <tool_ca"), 8);
        assert_eq!(partial_marker("olá <"), 1);
        assert_eq!(partial_marker("olá mundo"), 0);
        // O marcador completo já é visível como fronteira, não como cauda.
        assert_eq!(partial_marker(CALL_OPEN), 0);
    }

    #[test]
    fn visible_prose_stops_at_the_call() {
        let raw = format!("Vou verificar.{}", call_block("srv__echo"));
        assert_eq!(visible_end(&raw, 0), "Vou verificar.".len());
    }

    #[test]
    fn visible_prose_hides_a_split_marker() {
        let raw = "Vou verificar.<tool_ca";
        assert_eq!(visible_end(raw, 0), "Vou verificar.".len());
    }

    #[test]
    fn multibyte_prose_is_not_cut_mid_character() {
        let raw = "A capital da França é Paris.<tool_ca";
        let end = visible_end(raw, 0);
        assert!(raw.is_char_boundary(end));
        assert_eq!(&raw[..end], "A capital da França é Paris.");
    }

    #[test]
    fn thinking_block_is_not_shown_as_answer() {
        let raw = format!("{THINK_OPEN}\npreciso checar\n{THINK_CLOSE}Paris.");
        let start = answer_start(&raw, true);
        assert_eq!(&raw[start..], "Paris.");
        // Sem pensamento ligado o texto inteiro é resposta.
        assert_eq!(answer_start(&raw, false), 0);
    }

    #[test]
    fn unfinished_thinking_shows_no_answer_yet() {
        let raw = format!("{THINK_OPEN}\npreciso checar");
        assert_eq!(answer_start(&raw, true), raw.len());
    }

    #[test]
    fn corte_em_pensamento_aberto_e_falha_e_nao_sucesso_vazio() {
        let aberto = format!("{THINK_OPEN}\npreciso checar");
        // Pensamento ligado, teto atingido, bloco aberto: é aqui que o turno
        // calava como se tivesse respondido. A recusa é o motivo honesto.
        assert!(corte_em_pensamento_aberto(&aberto, true, StopReason::MaxTokens));
        // O bloco fechou: a resposta existe, o turno termina normal.
        let fechado = format!("{THINK_OPEN}\npensei{THINK_CLOSE}Paris.");
        assert!(!corte_em_pensamento_aberto(&fechado, true, StopReason::MaxTokens));
        // Sem teto (o modelo terminou sozinho) não é corte: é resposta.
        assert!(!corte_em_pensamento_aberto(&aberto, true, StopReason::Eos));
        // Pensamento desligado: prosa truncada é resposta parcial legítima.
        assert!(!corte_em_pensamento_aberto(&aberto, false, StopReason::MaxTokens));
    }

    #[test]
    fn pensamento_que_gastou_o_teto_sem_resposta_tem_outro_motivo() {
        let pensado = format!("{THINK_OPEN}\ngastei o limite aqui{THINK_CLOSE}");
        // O bloco fechou e não sobrou palavra: a rodada não foi muda, foi cara.
        // A frase genérica mandaria trocar de modelo onde falta limite.
        assert!(pensamento_sem_resposta(&pensado, true, StopReason::MaxTokens));
        // Espaço depois do bloco continua sendo nenhum texto — é o `text.trim()`
        // do laço que decide, e é contra ele que esta ponta é medida.
        assert!(pensamento_sem_resposta(&format!("{pensado}  \n"), true, StopReason::MaxTokens));
        // Sobrou resposta: o turno termina nela, não há falha a nomear.
        let com_resposta = format!("{THINK_OPEN}\npensei{THINK_CLOSE}Paris.");
        assert!(!pensamento_sem_resposta(&com_resposta, true, StopReason::MaxTokens));
        // Bloco aberto pertence a `corte_em_pensamento_aberto`: as duas frases não
        // podem reivindicar o mesmo turno.
        assert!(!pensamento_sem_resposta(
            &format!("{THINK_OPEN}\nsem fim"),
            true,
            StopReason::MaxTokens
        ));
        // Parado por EOS o modelo encerrou sozinho sem responder: aí o conselho
        // genérico é de fato o certo, e a frase nova não lhe rouba o caso.
        assert!(!pensamento_sem_resposta(&pensado, true, StopReason::Eos));
        // Pensamento desligado: não existe bloco a culpar.
        assert!(!pensamento_sem_resposta(&pensado, false, StopReason::MaxTokens));
    }

    #[test]
    fn rodada_so_com_marcadores_nao_e_o_mesmo_que_modelo_mudo() {
        // O stream da pessoa esconde os tokens especiais e a placa os conta: é
        // assim que um turno que trabalhou sem responder deixa de ser confundido
        // com um modelo que não teve nada a dizer.
        assert!(rodada_sem_texto_visivel("", 1));
        assert!(rodada_sem_texto_visivel(" \n", 40));
        // Nada gerado não é marcador invisível: é a rodada em branco de sempre, e
        // a frase nova não tem número nenhum para afirmar.
        assert!(!rodada_sem_texto_visivel("", 0));
        // Um caractere que chegou já é resposta — não é este o caso.
        assert!(!rodada_sem_texto_visivel("olá", 3));
    }

    #[test]
    fn a_chamada_que_nao_rodou_nao_e_rodada_em_branco() {
        // Corpo cortado pelo teto logo depois do nome: `chat.rs:347` esconde o
        // bloco e nada executa — com a ferramenta conectada ou não.
        let inventada =
            format!("{CALL_OPEN}\n<function=computador__editar_tudo>\n<parameter=caminho>");
        let minha = format!("{CALL_OPEN}\n<function=test__echo>\n<parameter=message>");
        assert!(chamada_descartada(&inventada));
        assert!(chamada_descartada(&minha), "a retoma que não coube virou mudez");
        // Nome partido antes do `>` que fecha a etiqueta: continua sendo o marcador
        // de uma chamada que o app não conseguiu retomar.
        assert!(chamada_descartada(&format!("{CALL_OPEN}\n<function=computador__editar")));
        // JSON que não vira chamada: ali o nome está inteiro e não foi o teto — é a
        // outra ponta, e a frase tem de servir para as duas.
        assert!(chamada_descartada(&format!(
            "Vou ler.{CALL_OPEN}{{\"name\":\"desconhecida\",\"arguments\":{{}}}}"
        )));
        // Prosa sem marcador é a rodada em branco de sempre.
        assert!(!chamada_descartada("Paris fica na França."));
        assert!(!chamada_descartada(""));
        // Marcador incompleto no fim do texto é o que `partial_marker` segura na
        // tela, não uma chamada que o app tenha jogado fora.
        assert!(!chamada_descartada("<tool_ca"));
    }

    /// O que a injeção produz, visto de fora: a sequência de papéis e textos,
    /// sem depender de `PartialEq` em `ChatMessage`.
    fn papel_e_texto(messages: &[ChatMessage]) -> Vec<(&str, &str)> {
        messages.iter().map(|m| (m.role.as_str(), m.content.as_str())).collect()
    }

    /// A memória vai colada no último pedido, e o que vem antes dele fica igual ao
    /// turno anterior: é isso que deixa o cache de prefixo da placa valer.
    #[test]
    fn memoria_entra_no_ultimo_pedido_e_preserva_o_prefixo() {
        let history = vec![
            ChatMessage::new("system", "prompt"),
            ChatMessage::new("user", "antiga"),
            ChatMessage::new("assistant", "resposta"),
            ChatMessage::new("user", "pergunta"),
        ];
        let com = com_estado(&history, None, Some("trechos recuperados"), None);
        assert_eq!(
            papel_e_texto(&com),
            vec![
                ("system", "prompt"),
                ("user", "antiga"),
                ("assistant", "resposta"),
                ("user", "trechos recuperados\n\npergunta"),
            ]
        );
        // Outra memória no turno seguinte não muda nada antes do pedido novo.
        let outra = com_estado(&history, None, Some("outros trechos"), None);
        assert_eq!(papel_e_texto(&com)[..3], papel_e_texto(&outra)[..3]);
    }

    /// O caso que a medição do app real pegou: sem as pastas no prompt, o modelo
    /// inventa o caminho e a contenção recusa. As pastas são estáveis e ficam no
    /// topo; a memória, que muda por pedido, vai no pedido.
    #[test]
    fn pastas_concedidas_entram_junto_da_memoria() {
        let history = vec![
            ChatMessage::new("system", "prompt"),
            ChatMessage::new("user", "crie um arquivo"),
        ];
        let com = com_estado(&history, None, Some("trechos"), Some("E:\\teste"));
        assert_eq!(
            papel_e_texto(&com),
            vec![
                ("system", "prompt"),
                ("system", "E:\\teste"),
                ("user", "trechos\n\ncrie um arquivo"),
            ]
        );
    }

    #[test]
    fn sem_bloco_nada_muda_e_bloco_vazio_nao_entra() {
        let history = vec![ChatMessage::new("system", "prompt"), ChatMessage::new("user", "oi")];
        let esperado = papel_e_texto(&history);
        assert_eq!(papel_e_texto(&com_estado(&history, None, None, None)), esperado);
        assert_eq!(
            papel_e_texto(&com_estado(&history, None, Some("   "), Some("  "))),
            esperado
        );
    }

    #[test]
    fn sem_prompt_na_historia_o_bloco_abre_a_conversa() {
        let history = vec![ChatMessage::new("user", "oi")];
        assert_eq!(
            papel_e_texto(&com_estado(&history, None, Some("trechos"), None)),
            vec![("user", "trechos\n\noi")]
        );
        // Sem pedido nenhum, a memória ainda entra — no topo.
        let so_resposta = vec![ChatMessage::new("assistant", "oi")];
        assert_eq!(
            papel_e_texto(&com_estado(&so_resposta, None, Some("trechos"), None)),
            vec![("system", "trechos"), ("assistant", "oi")]
        );
    }

    /// O objetivo do agente vem antes da memória: é ele que diz o que o turno tem
    /// de conseguir, e uma lembrança recuperada não pode ser a primeira coisa que
    /// o modelo lê sobre o papel dele nesta conversa.
    #[test]
    fn o_objetivo_do_agente_abre_os_blocos() {
        let history = vec![
            ChatMessage::new("system", "prompt"),
            ChatMessage::new("user", "continue"),
        ];
        let com = com_estado(
            &history,
            Some("objetivo: varrer os logs"),
            Some("trechos"),
            Some("E:\\logs"),
        );
        assert_eq!(
            papel_e_texto(&com),
            vec![
                ("system", "prompt"),
                ("system", "objetivo: varrer os logs"),
                ("system", "E:\\logs"),
                ("user", "trechos\n\ncontinue"),
            ]
        );
    }

    /// O depósito montado numa pasta de teste, com o corpo que o laço acabou de
    /// receber devolvido de volta por ele.
    fn deposito(nome: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("aether-session-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn um_resultado_curto_entra_inteiro_no_historico() {
        let p = deposito("curto");
        let texto = "as três primeiras linhas do arquivo".repeat(20);
        assert_eq!(
            texto_para_modelo(Some(&p), true, texto.clone()),
            texto,
            "abaixo do limiar não se guarda nada"
        );
        assert!(!p.exists(), "o depósito ficou de fora");
    }

    #[test]
    fn um_resultado_largo_deixa_a_janela_no_historico_e_o_corpo_no_deposito() {
        let p = deposito("largo");
        let corpo = "linha do meio do despejo\n".repeat(4_000);
        let janela = texto_para_modelo(Some(&p), true, corpo.clone());
        assert!(janela.chars().count() < corpo.chars().count() / 4);
        assert!(janela.contains("ler_resultado"), "{janela}");
        // O corpo está guardado inteiro, e é o corpo que a ferramenta devolveu.
        let guardados: Vec<_> = std::fs::read_dir(&p)
            .expect("depósito")
            .filter_map(|i| i.ok())
            .map(|i| i.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(guardados.len(), 1, "{guardados:?}");
        assert_eq!(
            std::fs::read_to_string(p.join(&guardados[0])).expect("lido"),
            corpo
        );
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn um_erro_de_ferramenta_nunca_chega_cortado_ao_modelo() {
        // O motivo da recusa é a resposta: cortá-lo na metade deixaria o modelo
        // afirmando que a ferramenta rodou.
        let p = deposito("erro");
        let erro = "a ferramenta falhou: ".to_string() + &"detalhe do erro ".repeat(1_000);
        assert_eq!(texto_para_modelo(Some(&p), false, erro.clone()), erro);
        assert!(!p.exists());
    }

    #[test]
    fn sem_deposito_o_laco_continua_despejando() {
        let corpo = "x".repeat(derrame::LIMIAR * 4);
        assert_eq!(texto_para_modelo(None, true, corpo.clone()), corpo);
    }

    #[test]
    fn recorte_para_na_cabeca_mais_antiga_que_cabe() {
        let cabecas = [1usize, 3, 5, 8];
        let tamanhos = [900usize, 700, 400, 200];
        let medidas = std::cell::Cell::new(0usize);
        let achada = cabeca_que_cabe(&cabecas, 500, &|i| {
            medidas.set(medidas.get() + 1);
            Ok(tamanhos[cabecas.iter().position(|&c| c == i).unwrap()])
        })
        .unwrap();
        assert_eq!(achada, Some(5));
        // Busca binária, não varredura: quatro cabeças custam no máximo três
        // medidas, e medir é tokenizar o histórico inteiro.
        assert!(medidas.get() <= 3, "medidas = {}", medidas.get());
    }

    #[test]
    fn a_primeira_cabeca_ja_cabe_e_a_conversa_inteira_fica() {
        let cabecas = [2usize, 4, 6];
        let achada = cabeca_que_cabe(&cabecas, 500, &|_| Ok(300)).unwrap();
        assert_eq!(achada, Some(2));
    }

    #[test]
    fn sem_turno_anterior_nao_ha_o_cortar() {
        assert_eq!(cabeca_que_cabe(&[], 500, &|_| Ok(100)).unwrap(), None);
        assert_eq!(ultima_fronteira_cabe(&[], &|_| Ok(true)).unwrap(), None);
    }

    #[test]
    fn o_resumo_usa_a_maior_fronteira_que_cabe_inteira() {
        let cabecas = [2usize, 4, 6, 8];
        let achada = ultima_fronteira_cabe(&cabecas, &|i| Ok(i <= 6)).unwrap();
        assert_eq!(achada, Some(6));
        assert_eq!(
            ultima_fronteira_cabe(&cabecas, &|_| Ok(true)).unwrap(),
            Some(8)
        );
        assert_eq!(
            ultima_fronteira_cabe(&cabecas, &|_| Ok(false)).unwrap(),
            None
        );
    }

    #[test]
    fn quando_o_minimo_tambem_estoura_nao_ha_cabeca() {
        let cabecas = [2usize, 4];
        let achada =
            cabeca_que_cabe(&cabecas, 500, &|i| Ok(if i == 2 { 800 } else { 640 })).unwrap();
        assert_eq!(achada, None);
    }

    /// A fronteira é onde o modelo pode parar de ler sem ler uma resposta órfã:
    /// o pedido da pessoa e a chamada de ferramenta. Um resultado de ferramenta
    /// sozinho, sem a chamada que o gerou, não é começo de nada.
    #[test]
    fn dobrar_para_na_frenteira_de_turno_nunca_no_meio_de_uma_rodada() {
        let chamada = ChatMessage {
            role: "assistant".to_string(),
            content: String::new(),
            tool_calls: Some(vec![ToolCall {
                name: "local__ler_arquivo".to_string(),
                arguments: serde_json::json!({}),
            }]),
        };
        let history = vec![
            ChatMessage::new("system", "prompt"),
            ChatMessage::new("user", "leia"),
            chamada.clone(),
            ChatMessage::new("tool", "146 linhas"),
            ChatMessage::new("assistant", "são 146 linhas"),
            ChatMessage::new("user", "e agora"),
        ];
        assert_eq!(fronteiras(&history, 1), vec![2, 5]);
        // Dobrar a partir da última fronteira não tem o que dobrar depois dela.
        assert_eq!(fronteiras(&history, 5), Vec::<usize>::new());
        // Uma resposta em prosa não é fronteira: ela é o fim de um turno, e
        // cortá-la do pedido que a provocou deixaria o texto falando sozinho.
        assert!(!fronteiras(&history, 1).contains(&4));
    }

    fn turnos(qtd: usize) -> Vec<ChatMessage> {
        let mut history = vec![ChatMessage::new("system", "prompt")];
        for _ in 0..qtd {
            history.push(ChatMessage::new("user", "pergunta"));
            history.push(ChatMessage::new("assistant", "resposta"));
        }
        history
    }

    /// O `/compactar` não pede "cabe": pede "comprime". Por isso ele vai até a
    /// última fronteira que o resumo aguenta, e não até a primeira.
    #[test]
    fn a_dobra_pedida_vai_ate_a_ultima_frenteira_que_o_resumo_carrega() {
        let history = turnos(3);
        let corte = corte_pedido(&history, None, &|_| Ok(true)).unwrap();
        assert_eq!(corte, Some((1, 5)));
    }

    /// O que não cabe no teto do resumo fica na conversa inteira: dobrar um trecho
    /// que o modelo não consegue ler seria apagar sem guardar nada no lugar.
    #[test]
    fn a_dobra_pedida_para_na_ultima_frenteira_que_cabe() {
        let history = turnos(3);
        let ate_a_primeira = corte_pedido(&history, None, &|t| Ok(t.len() <= 2)).unwrap();
        assert_eq!(ate_a_primeira, Some((1, 3)));
        let nenhuma = corte_pedido(&history, None, &|_| Ok(false)).unwrap();
        assert_eq!(nenhuma, None);
    }

    /// Um turno só não tem o que comprimir: não existe rodada inteira atrás de
    /// outro turno. `None` aqui é a resposta honesta, não um zero.
    #[test]
    fn a_dobra_pedida_recusa_o_que_ainda_nao_e_conversa() {
        let um_turno = corte_pedido(&turnos(1), None, &|_| Ok(true)).unwrap();
        assert_eq!(um_turno, None);
        let so_pedido = corte_pedido(&[ChatMessage::new("user", "oi")], None, &|_| Ok(true)).unwrap();
        assert_eq!(so_pedido, None);
    }

    /// O resumo que já existe manda onde a dobra começa: o que ele já cobre não
    /// entra de novo no trecho, e a placa não resume duas vezes o mesmo texto.
    #[test]
    fn a_dobra_pedida_comeca_depois_do_resumo_que_ja_esta_de_pe() {
        let history = turnos(4);
        let anterior = Resumo { texto: "resumo antigo".to_string(), ate: 4 };
        let (desde, ate) =
            corte_pedido(&history, Some(&anterior), &|_| Ok(true)).unwrap().expect("há o que dobrar");
        assert_eq!((desde, ate), (4, 7));
        // O trecho começa onde o resumo antigo parou e termina antes do último
        // pedido, que continua de pé ao pé da letra.
        assert_eq!(history[desde..ate].len(), 3);
    }

    fn escrita(nome: &str) -> ToolSpec {
        ToolSpec {
            name: nome.to_string(),
            description: String::new(),
            parameters: serde_json::json!({
                "properties": { "caminho": { "type": "string" }, "conteudo": { "type": "string" } }
            }),
            alvo: crate::ai::Alvo::do_esquema(
                &serde_json::json!({
                    "properties": { "caminho": { "type": "string" }, "conteudo": { "type": "string" } }
                }),
            ),
        }
    }

    fn so_leitura(nome: &str) -> ToolSpec {
        ToolSpec {
            name: nome.to_string(),
            description: String::new(),
            parameters: serde_json::json!({ "properties": { "caminho": { "type": "string" } } }),
            alvo: crate::ai::Alvo::do_esquema(
                &serde_json::json!({ "properties": { "caminho": { "type": "string" } } }),
            ),
        }
    }

    /// A resposta medida no Granite 4.2 3B: afirma que criou e mostra o corpo. É
    /// o turno que termina sem arquivo nenhum no disco.
    fn resposta_que_nao_escreveu() -> String {
        "Criei um arquivo HTML de landing page.\n\n```html\n<!DOCTYPE html>\n<body>oi</body>\n```\n"
            .to_string()
    }

    #[test]
    fn corpo_cercado_com_afirmacao_abre_a_chamada_da_escrita() {
        let ferramentas = [escrita("computador__escrever_arquivo")];
        let cabeca = cabeca_de_chamada(&resposta_que_nao_escreveu(), &ferramentas).unwrap();
        assert!(cabeca.starts_with(CALL_OPEN));
        assert!(cabeca.contains("computador__escrever_arquivo"));
        // A cabeceira é lida pelo parser como o que ela é: o começo de uma
        // chamada, ainda sem argumento nenhum fechado.
        let nomes = ["computador__escrever_arquivo"];
        assert!(parse_tool_calls(&cabeca, &nomes).is_empty());
    }

    #[test]
    fn sem_ferramenta_de_escrita_o_app_nao_inventa_para_onde_escrever() {
        let resposta = resposta_que_nao_escreveu();
        assert_eq!(cabeca_de_chamada(&resposta, &[]), None);
        assert_eq!(cabeca_de_chamada(&resposta, &[so_leitura("computador__ler_arquivo")]), None);
        // Duas escritas e o texto não diz qual: escolher uma seria chute.
        let duas = [escrita("a__escrever"), escrita("b__escrever")];
        assert_eq!(cabeca_de_chamada(&resposta, &duas), None);
        // Citada pelo nome, porém, não há mais ambiguidade.
        let citada = format!("Criei com a ferramenta b__escrever.\n\n```html\n<p>x</p>\n```");
        assert!(cabeca_de_chamada(&citada, &duas).is_some());
    }

    #[test]
    fn prosa_sem_arquivo_nao_e_forcada_a_chamar_nada() {
        let ferramentas = [escrita("computador__escrever_arquivo")];
        // Resposta de fato, sem corpo e sem afirmação de feito.
        assert_eq!(cabeca_de_chamada("A capital do Brasil é Brasília.", &ferramentas), None);
        // Pergunta de como prosseguir: é o usuário quem responde, não o app.
        assert_eq!(
            cabeca_de_chamada("Vou criar o arquivo. Quer que eu proceda?", &ferramentas),
            None
        );
        // Corpo cercado sem afirmação de feito: o usuário pediu para ver o código.
        assert_eq!(
            cabeca_de_chamada("Aqui está o HTML:\n\n```html\n<p>x</p>\n```", &ferramentas),
            None
        );
    }

    /// O turno medido na conversa real que motivou isto: o modelo escreve o
    /// arquivo inteiro, diz "vou atualizar agora" e para pedindo "sim". Com o
    /// corpo na resposta, a cabeceira fecha a prosa e a escrita acontece — com a
    /// aprovação na tela, que é onde ela sempre esteve.
    #[test]
    fn promessa_de_escrita_com_corpo_abre_a_chamada() {
        let ferramentas = [escrita("computador__escrever_arquivo")];
        let resposta = concat!(
            "Vou atualizar o arquivo agora com essas melhorias.\n\n",
            "```html\n<!DOCTYPE html>\n<body>oi</body>\n```\n\n",
            "Confirme se esse é exatamente o que você quer (sim/não)."
        );
        assert!(cabeca_de_chamada(resposta, &ferramentas).is_some());
    }

    #[test]
    fn chamadas_identicas_nao_sao_executadas_duas_vezes() {
        let chamada = ToolCall { name: "local__ler".into(), arguments: serde_json::json!({"caminho": "x"}) };
        let outra = ToolCall { name: "local__ler".into(), arguments: serde_json::json!({"caminho": "y"}) };
        let unicas = chamadas_unicas(vec![chamada.clone(), chamada.clone(), outra.clone()]);
        assert_eq!(unicas, vec![chamada, outra]);
    }

    #[test]
    fn a_chamada_estruturada_nao_fica_duplicada_no_texto_do_assistente() {
        let nomes = ["local__ler"];
        let resposta = format!(
            "Vou ler.{CALL_OPEN}{{\"name\":\"local__ler\",\"arguments\":{{}}}}"
        );
        let chamadas = parse_tool_calls(&resposta, &nomes);
        assert_eq!(chamadas.len(), 1);
        let mensagem = assistente_da_chamada(&resposta, &chamadas, &nomes);
        assert_eq!(mensagem.content, "Vou ler.");
        assert_eq!(mensagem.tool_calls, Some(chamadas));
    }

    #[test]
    fn a_chamada_estruturada_preserva_a_prosa_antes_e_depois() {
        let nomes = ["local__ler"];
        let respostas = [
            format!(
                "Vou ler.{CALL_OPEN}{{\"name\":\"local__ler\",\"arguments\":{{}}}} Depois."
            ),
            format!("Vou ler.{} Depois.", call_block("local__ler")),
        ];
        for resposta in respostas {
            let chamadas = parse_tool_calls(&resposta, &nomes);
            assert_eq!(chamadas.len(), 1);
            let mensagem = assistente_da_chamada(&resposta, &chamadas, &nomes);
            assert_eq!(mensagem.content, "Vou ler. Depois.");
            assert_eq!(mensagem.tool_calls, Some(chamadas));
        }
    }

    #[test]
    fn chamada_pendente_xml_continua_do_texto_original_mesmo_com_hibrida_antes() {
        let nomes = ["local__ler"];
        let resposta = format!(
            "Vou ler.{CALL_OPEN}{{\"name\":\"local__ler\",\"arguments\":{{}}}}{}relatorio",
            inicio_de_chamada("local__ler")
        );
        assert_eq!(parse_tool_calls(&resposta, &nomes).len(), 1);
        assert_eq!(chamada_pendente(&resposta, &nomes).as_deref(), Some(resposta.as_str()));
        assert_eq!(strip_tool_calls(&resposta, &nomes), "Vou ler.");
    }

    /// Os pares abaixo foram lidos do turno real no aplicativo nativo, com
    /// Ornith 1.5 9B, janela 8192 e teto 400 (traço `[corte]` de 16/11): a conta
    /// dizia não em `prompt=3654` enquanto havia 3.738 tokens livres, e o
    /// arquivo não nascia. Com a conta do espaço, a mesma chamada fechou em
    /// sete gerações e a ferramenta escreveu 8.447 bytes.
    #[test]
    fn retoma_ate_a_janela_encher() {
        // A linha em que o teto antigo de três desistiu: ainda cabia.
        assert!(retomada_cabe(3654, 400, 8192, 400, 3));
        // As retomas que de fato rodaram naquele turno.
        for (prompt, continuacoes) in [(1988, 0), (2388, 1), (3188, 3), (3988, 5)] {
            assert!(retomada_cabe(prompt, 400, 8192, 400, continuacoes), "prompt {prompt}");
        }
        // A última geração do mesmo turno: sobrou 30 de espaço, e aí insistir
        // seria girar sem escrever nada.
        assert!(!retomada_cabe(7461, 301, 8192, 400, 6));
        // Janela que não comporta nem uma geração inteira.
        assert!(!retomada_cabe(7500, 400, 4096, 400, 0));
        // A rede de segurança continua valendo com espaço de sobra.
        assert!(!retomada_cabe(1988, 400, 8192, 400, CONTINUACOES_MAX));
    }

    // ---- O lote paralelo de uma rodada -------------------------------------
    //
    // Nenhuma destas provas dorme. Onde a fixture precisa ter certeza de que a
    // irmã está de pé, ela espera um contador compartilhado até um teto declared
    // (`TETO_DE_ESPERA`), que só é alcançado no caso quebrado — e aí o teste falha
    // em vez de pendurar a suíte.

    const TETO_DE_ESPERA: std::time::Duration = std::time::Duration::from_millis(4_000);

    use std::sync::atomic::AtomicUsize;

    fn chamada(nome: &str) -> ToolCall {
        ToolCall { name: nome.to_string(), arguments: serde_json::Value::Object(serde_json::Map::new()) }
    }

    /// Trabalho de verdade, com largura medível: não é `sleep`, é aritmética que o
    /// otimizador não apaga (`black_box` na entrada e na saída).
    fn ofega(volts: u64) -> u64 {
        let mut acc = std::hint::black_box(volts);
        for i in 0..volts {
            acc = std::hint::black_box(acc.wrapping_mul(31).wrapping_add(i));
        }
        acc
    }

    /// Espera até `cond` ou o teto. Devolve `true` se a condição pegou.
    fn espere(cond: impl Fn() -> bool) -> bool {
        let prazo = std::time::Instant::now() + TETO_DE_ESPERA;
        while !cond() {
            if std::time::Instant::now() >= prazo {
                return false;
            }
            std::thread::yield_now();
        }
        true
    }

    /// (a) Duas chamadas de leitura de uma mesma rodada se sobrepõem de fato: cada
    /// uma registra o instante em que entrou e saiu. A fixture só devolve o
    /// resultado depois de ver as duas dentro — o que é impossível no laço série,
    /// onde a segunda chamada só começa quando a primeira já saiu.
    #[test]
    fn duas_leituras_da_mesma_rodada_se_sobpoem() {
        let chamadas = vec![chamada("a"), chamada("b")];
        let indices = vec![0usize, 1usize];
        let cancel = AtomicBool::new(false);
        let dentro = AtomicUsize::new(0);
        let linhas = Mutex::new(Vec::<(String, std::time::Instant, std::time::Instant)>::new());

        let executora = |call: &ToolCall| -> Result<ToolOutcome> {
            let entrada = std::time::Instant::now();
            dentro.fetch_add(1, Ordering::SeqCst);
            let viu_as_duas = espere(|| dentro.load(Ordering::SeqCst) >= chamadas.len());
            let largura = ofega(200_000);
            linhas.lock().unwrap().push((call.name.clone(), entrada, std::time::Instant::now()));
            Ok(ToolOutcome { text: format!("{}:{largura}:{viu_as_duas}", call.name), vista: None })
        };

        let saídas = roda_em_lote(&chamadas, &indices, &cancel, &executora);

        assert_eq!(saídas.len(), 2);
        assert!(saídas.iter().all(|e| e.ok), "o lote devolveu erro: {:?}", saídas.iter().map(|e| &e.texto).collect::<Vec<_>>());
        // A prova da sobreposição, sem depender de sorte de agendador: a última a
        // entrar tem de ter entrado antes da primeira a sair.
        let marcadas = linhas.lock().unwrap();
        let mais_tardia = marcadas.iter().map(|(_, e, _)| *e).max().expect("duas linhas");
        let mais_cedo = marcadas.iter().map(|(_, _, s)| *s).min().expect("duas linhas");
        assert!(
            mais_tardia < mais_cedo,
            "as duas leituras não se sobrepuseram: entradas e saídas {:?}",
            marcadas
                .iter()
                .map(|(n, e, s)| (n.clone(), e.elapsed().as_micros(), s.elapsed().as_micros()))
                .collect::<Vec<_>>()
        );
        // E cada uma realmente esperou a irmã: no laço série isto seria `false`.
        assert!(
            saídas.iter().all(|e| e.texto.ends_with(":true")),
            "uma das chamadas terminou sem ver a irmã dentro: {:?}",
            saídas.iter().map(|e| &e.texto).collect::<Vec<_>>()
        );
    }

    /// (b) A ordem no histórico é a ordem em que o modelo pediu, e não a de
    /// término. A fixture inverte o término de caso pensado: a primeira chamada
    /// pedida é a última a acabar, porque espera as duas irmãs concluírem.
    #[test]
    fn a_ordem_devolvida_e_a_pedida_mesmo_com_o_termino_invertido() {
        let chamadas = vec![chamada("a"), chamada("b"), chamada("c")];
        let indices = vec![0usize, 1usize, 2usize];
        let cancel = AtomicBool::new(false);
        let concluidas = AtomicUsize::new(0);
        // A ordem de término é contada, não cronometrada. O carimbo de `Instant`
        // empata quando as três threads fecham no mesmo tick do relógio, e ordenar
        // por um empate devolve a ordem em que o vetor foi preenchido — que é a
        // ordem do pedido, e é ela que a asserção queria invertida. Registrar antes
        // de avisar é a outra metade: sem isso, a thread de «a» vê o sinal de uma
        // chamada que ainda não escreveu onde terminou.
        let fins = Mutex::new(Vec::<(String, usize)>::new());
        let marcas = AtomicUsize::new(0);

        let executora = |call: &ToolCall| -> Result<ToolOutcome> {
            if call.name == "a" {
                // "a" foi pedida primeiro e termina por último, por construção.
                let esperou = espere(|| concluidas.load(Ordering::SeqCst) >= 2);
                assert!(esperou, "a fixture não inverteu o término: b e c não concluíram antes de a");
            } else {
                let largura = ofega(120_000);
                std::hint::black_box(largura);
            }
            let marca = marcas.fetch_add(1, Ordering::SeqCst);
            fins.lock().unwrap().push((call.name.clone(), marca));
            if call.name != "a" {
                concluidas.fetch_add(1, Ordering::SeqCst);
            }
            Ok(ToolOutcome { text: call.name.clone(), vista: None })
        };

        let saídas = roda_em_lote(&chamadas, &indices, &cancel, &executora);

        // O que o laço vai empurrar no histórico, linha a linha: índice 0 é "a".
        assert_eq!(
            saídas.iter().map(|e| e.texto.clone()).collect::<Vec<_>>(),
            vec!["a".to_string(), "b".to_string(), "c".to_string()],
            "o lote devolveu os resultados na ordem de término"
        );
        // E a inversão aconteceu mesmo, senão o teste de cima não provou nada.
        let ordem_de_fim = {
            let mut marcadas = fins.lock().unwrap().clone();
            marcadas.sort_by_key(|(_, marca)| *marca);
            marcadas.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            ordem_de_fim.last().map(String::as_str),
            Some("a"),
            "a primeira chamada pedida não foi a última a terminar: {ordem_de_fim:?}"
        );
    }

    /// (c) O que escreve, apaga ou sai pela rede nunca entra no lote paralelo: o
    /// recorte só conhece o efeito declarado pelo chamador. E a corrida de uma
    /// chamada só volta a ser serial, porque não há com quem se sobrepor.
    #[test]
    fn quem_tem_efeito_nao_e_leitura_nunca_entra_no_lote_paralelo() {
        let somente_leitura: HashSet<String> = ["computador__ler_arquivo", "computador__listar_pasta"]
            .iter()
            .map(|n| n.to_string())
            .collect();
        let chamadas = vec![
            chamada("computador__ler_arquivo"),
            chamada("computador__escrever_arquivo"), // Mutating
            chamada("computador__ler_arquivo"),
            chamada("computador__listar_pasta"),
            chamada("computador__apagar"), // Destructive
            chamada("computador__buscar_na_web"), // Rede
            chamada("computador__listar_pasta"),
            chamada("servidor_terceiro__ler"), // sem declaração: não é leitura
        ];

        let lotes = lotes_de(&chamadas, &somente_leitura);

        // Cobertura exata: todo índice aparece uma vez, na ordem pedida.
        let planos = lotes
            .iter()
            .flat_map(|lote| match lote {
                Lote::Serial(i) => vec![*i],
                Lote::Paralelo(corrida) => corrida.clone(),
            })
            .collect::<Vec<_>>();
        assert_eq!(planos, (0..chamadas.len()).collect::<Vec<_>>(), "o recorte perdeu ou duplicou chamada");

        for lote in &lotes {
            match lote {
                Lote::Paralelo(corrida) => {
                    assert!(corrida.len() >= 2, "corrida paralela de uma chamada: {corrida:?}");
                    for i in corrida {
                        assert!(
                            somente_leitura.contains(&chamadas[*i].name),
                            "{} entrou no lote paralelo",
                            chamadas[*i].name
                        );
                    }
                }
                Lote::Serial(i) => {
                    // Uma leitura sozinha pode cair aqui (corrida de uma); o que
                    // não é leitura jamais foi para o outro lado.
                    let _ = i;
                }
            }
        }
        // A forma exata do recorte: [0] série, [1] série, [2,3] juntos, [4] série,
        // [5] série, [6] série (a leitura depois do `apagar` não tem irmã), [7] série.
        let formatos = lotes
            .iter()
            .map(|lote| match lote {
                Lote::Serial(i) => format!("s{i}"),
                Lote::Paralelo(c) => {
                    let corrida = c.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("+");
                    format!("p{corrida}")
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(formatos, "s0,s1,p2+3,s4,s5,s6,s7");
    }

    /// (d) Cancelamento no meio do lote: o `join` espera as threads do lote
    /// acabarem (nenhuma fica solta escrevendo depois do turno), todas as
    /// chamadas voltam marcadas como canceladas — o laço não escreve metade das
    /// linhas `tool` daquela rodada — e nenhum resultado é contado como sucesso.
    #[test]
    fn cancelar_no_meio_do_lote_devolve_tudo_marcado_e_nenhuma_thread_solta() {
        let chamadas = vec![chamada("a"), chamada("b")];
        let indices = vec![0usize, 1usize];
        let cancel = AtomicBool::new(false);
        let rodadas = AtomicUsize::new(0);
        let ultimo_fim = Mutex::new(None::<std::time::Instant>);

        let executora = |call: &ToolCall| -> Result<ToolOutcome> {
            if call.name == "a" {
                // O dono da máquina apertou parar enquanto "a" rodava.
                cancel.store(true, Ordering::SeqCst);
                std::hint::black_box(ofega(50_000));
            } else {
                // "b" pode já ter entrado ou não: ou corta na chegada — sem chegar
                // a tocar na ferramenta — ou espera o token que já caiu. Os dois
                // caminhos têm de voltar cancelados.
                let viu = espere(|| cancel.load(Ordering::SeqCst));
                assert!(viu, "a fixture não viu o cancelamento chegar");
            }
            rodadas.fetch_add(1, Ordering::SeqCst);
            *ultimo_fim.lock().unwrap() = Some(std::time::Instant::now());
            Ok(ToolOutcome { text: call.name.clone(), vista: None })
        };

        let saídas = roda_em_lote(&chamadas, &indices, &cancel, &executora);
        let devolveu = std::time::Instant::now();

        assert!(rodadas.load(Ordering::SeqCst) >= 1, "a chamada que cortou o turno não rodou");
        // A thread do lote que estava de fato trabalhando terminou **antes** de o
        // lote devolver: é o `join` do `thread::scope`, não a espera do resto da
        // rodada. Uma thread solta escreveria aqui depois do turno ter caído fora.
        let gravado = ultimo_fim.lock().unwrap().take();
        let fim = gravado.expect("nenhuma ferramenta do lote devolveu antes do lote devolver");
        assert!(fim <= devolveu, "o lote devolveu com a thread da ferramenta dentro");
        assert_eq!(saídas.len(), 2);
        assert!(
            saídas.iter().all(|e| e.cancelada),
            "havia resultado não cancelado num lote cancelado: {:?}",
            saídas.iter().map(|e| (e.texto.clone(), e.ok, e.cancelada)).collect::<Vec<_>>()
        );
        // É isto que o laço confere antes de empurrar qualquer linha no
        // histórico: um lote cancelado não entra nem por metade.
        assert!(saídas.iter().any(|e| e.cancelada));
    }

    /// O recorte sem nada declarado como leitura é o laço de antes, chamada por
    /// chamada: a concorrência é um acréscimo, não uma troca de caminho.
    #[test]
    fn sem_leituras_declaradas_a_rodada_continua_serie() {
        let chamadas = vec![chamada("x"), chamada("y")];
        let lotes = lotes_de(&chamadas, &HashSet::new());
        assert!(matches!(lotes[0], Lote::Serial(0)));
        assert!(matches!(lotes[1], Lote::Serial(1)));
    }

    fn pedida(nome: &str, corpo: serde_json::Value) -> ToolCall {
        ToolCall { name: nome.to_string(), arguments: corpo }
    }

    fn duas_chaves_invertidas() -> [serde_json::Value; 2] {
        [
            serde_json::json!({ "caminho": "E:/a.ts", "busca": "x" }),
            serde_json::json!({ "busca": "x", "caminho": "E:/a.ts" }),
        ]
    }

    /// O laço de verdade: a mesma chamada, os mesmos argumentos, nada escrito no
    /// meio. As duas primeiras voltas ainda são o modelo relendo o resultado; a
    /// terceira devolve os mesmos bytes e não leva a lugar nenhum.
    #[test]
    fn a_terceira_leitura_igual_sem_nada_ter_mudado_e_parada() {
        let leituras: HashSet<String> = ["computador__ler_arquivo".to_string()].into();
        let pedir = || vec![pedida(
            "computador__ler_arquivo",
            serde_json::json!({ "caminho": "E:/a.ts" }),
        )];
        let mut guard = Repeticoes::default();

        assert_eq!(guard.marcar(&pedir(), &leituras), None, "a primeira volta é trabalho");
        assert_eq!(guard.marcar(&pedir(), &leituras), None, "a segunda ainda pode ser conferir");
        let (nome, vezes) = guard.marcar(&pedir(), &leituras).expect("a terceira é laço");
        assert_eq!(nome, "computador__ler_arquivo");
        assert_eq!(vezes, 3);
    }

    /// O padrão que o corte antigo matava: ler, mexer, ler de novo para conferir.
    /// Cada escrita invalida a conta das leituras — reler um arquivo editado não é
    /// bater na mesma tecla, é o agente olhando o que fez. As edições são sempre
    /// diferentes (é o que um trabalho real faz); a leitura é a mesma sempre.
    #[test]
    fn reler_depois_de_escrever_e_conferir_e_nao_laco() {
        let leituras: HashSet<String> = ["computador__ler_arquivo".to_string()].into();
        let ler = || {
            vec![pedida(
                "computador__ler_arquivo",
                serde_json::json!({ "caminho": "E:/a.ts" }),
            )]
        };
        let escrever = |n: usize| {
            vec![pedida(
                "computador__editar_arquivo",
                serde_json::json!({ "caminho": "E:/a.ts", "busca": format!("x{n}"), "troca": format!("y{n}") }),
            )]
        };
        let mut guard = Repeticoes::default();

        for volta in 0..4 {
            assert_eq!(
                guard.marcar(&ler(), &leituras),
                None,
                "a leitura da volta {volta} foi chamada de laço antes de qualquer escrita"
            );
            assert_eq!(guard.marcar(&escrever(volta), &leituras), None);
        }
        // A quinta leitura da mesma linha de sempre, logo depois da quarta escrita:
        // sem a invalidação a conta teria chegado a 5 e cortado na terceira volta.
        assert_eq!(guard.marcar(&ler(), &leituras), None, "releu depois de escrever e chamou de laço");
    }

    /// Uma chamada que escreve repetida é tecla batida mesmo com leitura no meio:
    /// ela não está no conjunto que a escrita invalida, senão o modelo que refaz o
    /// mesmo `editar_arquivo` dez vezes giraria até o teto de custo.
    #[test]
    fn repetir_a_chamada_que_escreve_e_laco_mesmo_com_leituras_no_meio() {
        let leituras: HashSet<String> = ["computador__ler_arquivo".to_string()].into();
        let escrever = || vec![pedida(
            "computador__editar_arquivo",
            serde_json::json!({ "caminho": "E:/a.ts", "busca": "x", "troca": "y" }),
        )];
        let ler = || vec![pedida(
            "computador__ler_arquivo",
            serde_json::json!({ "caminho": "E:/a.ts" }),
        )];
        let mut guard = Repeticoes::default();

        assert_eq!(guard.marcar(&escrever(), &leituras), None);
        assert_eq!(guard.marcar(&ler(), &leituras), None);
        assert_eq!(guard.marcar(&escrever(), &leituras), None);
        assert_eq!(guard.marcar(&ler(), &leituras), None);
        let (nome, vezes) = guard.marcar(&escrever(), &leituras).expect("repetição de escrita");
        assert_eq!((nome.as_str(), vezes), ("computador__editar_arquivo", 3));
    }

    /// O turno que ele viu cortado: quatro chamadas distintas e a quinta pedida,
    /// com `rodadas: 4` no arquivo. Nenhuma delas é repetida, então a guarda de
    /// laço não tem nada a dizer aqui.
    #[test]
    fn um_turno_largo_de_chamadas_distintas_nao_e_laco() {
        let leituras: HashSet<String> = [
            "computador__ler_arquivo".to_string(),
            "computador__buscar_texto".to_string(),
        ]
        .into();
        let mut guard = Repeticoes::default();

        for volta in 0..12 {
            let rodada = if volta % 3 == 0 {
                vec![pedida("computador__ler_arquivo", serde_json::json!({ "caminho": format!("E:/{}.ts", volta) }))]
            } else if volta % 3 == 1 {
                vec![pedida("computador__editar_arquivo", serde_json::json!({ "caminho": format!("E:/{}.ts", volta) }))]
            } else {
                vec![pedida("computador__buscar_texto", serde_json::json!({ "termo": format!("volta{}", volta) }))]
            };
            assert_eq!(
                guard.marcar(&rodada, &leituras),
                None,
                "doze voltas de trabalho distinto foram chamadas de laço na volta {volta}"
            );
        }
    }

    /// `{caminho,busca}` e `{busca,caminho}` é o mesmo pedido. Sem a forma canônica,
    /// o `preserve_order` do `serde_json` ver duas strings diferentes e o laço passa.
    #[test]
    fn os_mesmos_argumentos_em_ordem_inversa_sao_a_mesma_chamada() {
        let leituras: HashSet<String> = ["computador__buscar_texto".to_string()].into();
        let [direita, invertida] = duas_chaves_invertidas();
        assert_ne!(direita.to_string(), invertida.to_string(), "a fixture não prova ordem");
        let mut guard = Repeticoes::default();

        let chamar = |argumentos: serde_json::Value| {
            vec![pedida("computador__buscar_texto", argumentos)]
        };
        assert_eq!(guard.marcar(&chamar(direita.clone()), &leituras), None);
        assert_eq!(guard.marcar(&chamar(invertida.clone()), &leituras), None);
        let (nome, vezes) = guard
            .marcar(&chamar(direita), &leituras)
            .expect("a ordem dos argumentos escondeu o laço");
        assert_eq!((nome.as_str(), vezes), ("computador__buscar_texto", 3));
    }

    /// A assinatura é o nome **e** os argumentos: varrer doze arquivos com a mesma
    /// ferramenta é doze chamadas, não doze repetições de uma.
    #[test]
    fn caminhos_diferentes_na_mesma_ferramenta_nao_sao_a_mesma_chamada() {
        let leituras: HashSet<String> = ["computador__ler_arquivo".to_string()].into();
        let mut guard = Repeticoes::default();

        for arquivo in 0..6 {
            let rodada = vec![pedida(
                "computador__ler_arquivo",
                serde_json::json!({ "caminho": format!("E:/{}.ts", arquivo) }),
            )];
            assert_eq!(guard.marcar(&rodada, &leituras), None, "arquivos distintos viraram laço");
        }
    }

    /// O teto de voltas não é diagnóstico de laço: a frase velha chamava qualquer
    /// turno comprido de "pediu ferramentas sem concluir", e era mentira — o corte
    /// de 07:48 tinha quatro chamadas distintas. Quem lê tem de saber que foi o
    /// limite ajustado, e qual limite.
    #[test]
    fn os_dois_cortes_tem_texto_e_a_frase_que_acusava_saiu() {
        // O teto é custo, não diagnóstico. Um turno pode bater no limite sem nunca
        // ter repetido nada, e a frase velha chamava isso de laço.
        let texto = tr("erros.tetoDeRodadas", &[("n", "13"), ("maximo", "12")]);
        assert!(texto.contains("12") && texto.contains("13"), "sem os números: {texto}");
        assert!(!texto.to_lowercase().contains("laço"), "o custo chamou de laço: {texto}");
        let repetida = tr(
            "erros.lacoRepetido",
            &[("nome", "computador__ler_arquivo"), ("n", "3")],
        );
        assert!(repetida.contains("computador__ler_arquivo"), "sem o nome: {repetida}");
        // A chave antiga saiu dos dois catálogos. `tem_texto` é a guarda que vê o
        // ausência: chamar `tr` dela cairia na varredura do código, que cobra
        // texto em todo idioma publicado — e a frase que mentia voltaria verde.
        assert!(!idiomas::tem_texto("erros.lacoDeFerramentas"), "a frase que mentia voltou");
        assert!(idiomas::tem_texto("erros.tetoDeRodadas"));
        assert!(idiomas::tem_texto("erros.lacoRepetido"));
    }

    /// O turno de 07:48, reconstruído chamada por chamada: ler o arquivo, editar
    /// duas vezes, buscar o texto, e a quinta pedida. Quatro chamadas distintas,
    /// nenhuma repetida. Contra o `rodadas: 4` do arquivo dele aquilo foi cortado
    /// com "sem concluir; parei para não entrar em laço" — aqui o veredito é
    /// nenhum, porque o teto novo é o custo e não o sintoma.
    #[test]
    fn o_turno_cortado_em_0748_nao_repetiu_nada() {
        let leituras: HashSet<String> = [
            "computador__ler_arquivo".to_string(),
            "computador__buscar_texto".to_string(),
        ]
        .into();
        let leitura = |caminho: &str| {
            pedida("computador__ler_arquivo", serde_json::json!({ "caminho": caminho }))
        };
        let edição = |busca: &str, troca: &str| {
            pedida(
                "computador__editar_arquivo",
                serde_json::json!({ "caminho": "E:/site/index.html", "busca": busca, "troca": troca }),
            )
        };
        let busca = || pedida("computador__buscar_texto", serde_json::json!({ "termo": "hero" }));

        let mut guard = Repeticoes::default();
        for (volta, rodada) in [
            vec![leitura("E:/site/index.html")],
            vec![edição("class=\"hero\"", "class=\"hero glass\"")],
            vec![edição("<h1>", "<h1 class=\"tilt\">")],
            vec![busca()],
            // A quinta chamada, a que ele viu cortada.
            vec![leitura("E:/site/style.css")],
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                veredito_da_rodada(&mut guard, &rodada, &leituras, volta, 12),
                None,
                "a volta {volta} de um turno de chamadas distintas foi cortada"
            );
        }
    }

    /// A mesma chamada três vezes: o veredito tem de vir com a frase de repetição,
    /// não com a de teto — quem lê precisa saber qual dos dois cortes aconteceu.
    #[test]
    fn o_veredito_de_repeticao_nao_e_o_veredito_de_teto() {
        let leituras: HashSet<String> = ["computador__ler_arquivo".to_string()].into();
        let rodada = || {
            vec![pedida(
                "computador__ler_arquivo",
                serde_json::json!({ "caminho": "E:/a.ts" }),
            )]
        };
        let mut guard = Repeticoes::default();
        assert_eq!(
            veredito_da_rodada(&mut guard, &rodada(), &leituras, 0, 12),
            None
        );
        assert_eq!(
            veredito_da_rodada(&mut guard, &rodada(), &leituras, 1, 12),
            None
        );
        let frase = match veredito_da_rodada(&mut guard, &rodada(), &leituras, 2, 12)
            .expect("a terceira é laço")
        {
            VereditoRodada::Repeticao(frase) => frase,
            VereditoRodada::Teto(_) => panic!("a repetição foi confundida com o teto"),
        };
        assert!(
            frase.contains("computador__ler_arquivo"),
            "sem o nome: {frase}"
        );
        assert!(frase.contains("mesmos argumentos"), "sem o motivo: {frase}");
    }

    /// O corte por custo devolve o número que o dono da máquina ajusta, e não a
    /// palavra laço: um turno pode bater no teto sem nunca ter repetido nada.
    #[test]
    fn o_veredito_de_teto_aponta_o_ajuste_sem_acusar() {
        let leituras: HashSet<String> = HashSet::new();
        let mut guard = Repeticoes::default();
        let rodada = || {
            vec![pedida(
                "computador__executar_comando",
                serde_json::json!({ "comando": "pnpm build" }),
            )]
        };
        // Cada volta chama um comando diferente — nada se repetiu.
        for volta in 0..12 {
            let chamada = pedida(
                "computador__executar_comando",
                serde_json::json!({ "comando": format!("pnpm build --pass {volta}") }),
            );
            assert_eq!(
                veredito_da_rodada(&mut guard, &[chamada], &leituras, volta, 12),
                None
            );
        }
        let frase = match veredito_da_rodada(&mut guard, &[rodada()[0].clone()], &leituras, 12, 12)
            .expect("o teto tinha de cortar a décima terceira volta")
        {
            VereditoRodada::Teto(frase) => frase,
            VereditoRodada::Repeticao(_) => panic!("o teto foi confundido com repetição"),
        };
        assert!(frase.contains("12"), "sem o teto na frase: {frase}");
        assert!(frase.contains("13"), "sem a volta pedida na frase: {frase}");
        assert!(
            !frase.to_lowercase().contains("laço"),
            "o custo chamou de laço: {frase}"
        );
    }

    /// A cadeia medida no histórico do dono: cada elo da resposta travada é um
    /// eco do anterior. É o que o turno vê quando o modelo volta com um dígito a
    /// mais do que já disse, depois de um pedido em que não havia nada de repetido.
    #[test]
    fn a_cadeia_que_trava_o_modelo_e_um_eco() {
        let anteriores = vec![
            "ROTAGRATIS".to_string(),
            "ROTAGRATIS2".to_string(),
            "ROTAGRATIS3".to_string(),
        ];
        assert!(eco("ROTAGRATIS4", &anteriores));
        assert!(eco("ROTAGRATIS3", &anteriores));
        assert!(!eco("ROTAGRATIS", &[]), "sem nada anterior não há o que ecoar");
    }

    /// Os dois lados do limiar, e o par da primeira asserção é o que prova a
    /// escolha da fração. "O arquivo foi criado" (20) contra "O arquivo foi criado
    /// em E:\teste" (31) têm prefixo comum 20: contra o **menor** comprimento,
    /// `20 × 4 = 80` contra `20 × 3 = 60` acusaria de eco uma resposta que só
    /// completou a anterior; contra o **maior**, `80 >= 93` não acusa. O teto é o
    /// que separa um eco de uma resposta longa que retoma o assunto — idêntica a
    /// si mesma e acima dele, não é eco. Nos 4.095 pares do histórico do dono é
    /// assim que os seis ecos saem e os outros 4.089 ficam de fora.
    #[test]
    fn o_limiar_separa_o_eco_da_resposta_que_so_completa_a_anterior() {
        assert!(
            !eco(
                "O arquivo foi criado",
                &["O arquivo foi criado em E:\\teste".to_string()]
            ),
            "a resposta que completou a anterior não é eco"
        );
        let longa = "O menu do mobile ainda não foi resolvido. ".repeat(5);
        assert!(!eco(&longa, &[longa.clone()]), "resposta longa não é eco");
    }

    struct GeradorDeTeste {
        saidas: std::collections::VecDeque<String>,
        paradas: std::collections::VecDeque<StopReason>,
        /// Tokens que a placa contou, saída por saída. Vazio = a conta honesta do
        /// falso, que não tem tokens especiais nenhum: um texto que chegou à tela
        /// vale um token, um texto vazio vale zero — o modelo devolvendo EOS na
        /// primeira peça. A fila existe para o teste mentir de propósito quando é
        /// disso que o laço precisa: `gerado: 40` com texto vazio é a rodada que
        /// escreveu só especiais, e é outra frase na tela.
        gerados: std::collections::VecDeque<usize>,
        prompts: Vec<String>,
    }

    impl GeradorDeTeste {
        /// Só as saídas, com a parada e a conta da placa vindo depois no deque.
        fn de(saidas: &[&str]) -> Self {
            Self {
                saidas: saidas.iter().map(|s| s.to_string()).collect(),
                paradas: std::collections::VecDeque::new(),
                gerados: std::collections::VecDeque::new(),
                prompts: Vec::new(),
            }
        }
    }

    impl Gerador for GeradorDeTeste {
        fn janela(&self) -> usize {
            32_768
        }

        fn paradas(&self) -> Vec<String> {
            Vec::new()
        }

        fn codificar(&self, texto: &str) -> Result<Vec<u32>> {
            Ok(texto.bytes().map(u32::from).collect())
        }

        fn conta_estimada(&self) -> bool {
            true
        }

        fn gerar(
            &mut self,
            prompt: &Prompt,
            _params: &SamplingParams,
            _stop_sequences: &[String],
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(Emission),
        ) -> Result<Generation> {
            self.prompts.push(prompt.texto.clone());
            let text = self
                .saidas
                .pop_front()
                .expect("o teste ficou sem saída programada");
            let stop = self.paradas.pop_front().unwrap_or(StopReason::Eos);
            let gerado = self.gerados.pop_front().unwrap_or(if text.is_empty() { 0 } else { 1 });
            emit(Emission::Delta(text.clone()));
            Ok(Generation {
                text,
                prompt_tokens: prompt.ids.len(),
                reused_tokens: 0,
                recorte_recusado: false,
                generated_tokens: gerado,
                prompt_ms: 0,
                decode_ms: 0,
                stop,
            })
        }
    }

    #[test]
    fn resposta_cortada_por_tokens_continua_no_mesmo_turno() {
        let mut gerador = GeradorDeTeste {
            saidas: ["O resultado é", " 42."]
                .into_iter()
                .map(str::to_string)
                .collect(),
            paradas: [StopReason::MaxTokens, StopReason::Eos].into_iter().collect(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let template = ChatTemplate::from_string(
            "{{ messages | tojson }}\nTOOLS={{ tools | tojson }}{% if add_generation_prompt %}assistant{% endif %}",
            "teste",
        )
        .unwrap();
        let history = Mutex::new(vec![ChatMessage::new("user", "Qual é a resposta?")]);
        let params = SamplingParams::default();
        let config = TurnConfig {
            tools: &[],
            params: &params,
            enable_thinking: false,
            max_rounds: 12,
            resumo: None,
            memoria: None,
            objetivo: None,
            pastas: None,
            derrame: None,
        };

        let outcome = run_turn(
            &mut gerador,
            &template,
            &history,
            &config,
            1,
            &AtomicBool::new(false),
            &HashSet::new(),
            |_| {},
            |_| unreachable!("não havia ferramentas"),
            |_, _| Ok(()),
            sem_fora,
        )
        .unwrap();

        assert_eq!(outcome.text, "O resultado é 42.");
        assert_eq!(gerador.prompts.len(), 2);
        assert!(gerador.prompts[1].contains("O resultado é"));
        assert!(gerador.prompts[1].contains(&tr(
            "conversa.continuarResposta",
            &[("texto", "O resultado é")],
        )));
        assert_eq!(history.lock().unwrap().last().unwrap().content, outcome.text);
    }

    /// A resposta travada medida no histórico do dono, atravessando o turno
    /// inteiro: o pedido é novo, o modelo devolve o que a conversa já disse com um
    /// dígito a mais. O turno para com a frase do eco, e o eco **não** entra no
    /// histórico — gravá-lo é o que faz a conversa fixar em vez de travar.
    #[test]
    fn o_turno_para_na_resposta_eco_e_nao_a_grava() {
        let mut gerador = GeradorDeTeste {
            saidas: ["ROTAGRATIS4".to_string()].into_iter().collect(),
            paradas: [StopReason::Eos].into_iter().collect(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let template = ChatTemplate::from_string(
            "{{ messages | tojson }}\nTOOLS={{ tools | tojson }}{% if add_generation_prompt %}assistant{% endif %}",
            "teste",
        )
        .unwrap();
        let history = Mutex::new(vec![
            ChatMessage::new("user", "Responda apenas a palavra: ROTAGRATIS"),
            ChatMessage::new("assistant", "ROTAGRATIS"),
            ChatMessage::new("user", "Responda apenas a palavra: ROTAGRATIS2"),
            ChatMessage::new("assistant", "ROTAGRATIS2"),
            ChatMessage::new("user", "no k perdeu efeito. e o menu do mobile"),
        ]);
        let params = SamplingParams::default();
        let config = TurnConfig {
            tools: &[],
            params: &params,
            enable_thinking: false,
            max_rounds: 12,
            resumo: None,
            memoria: None,
            objetivo: None,
            pastas: None,
            derrame: None,
        };

        let erro = run_turn(
            &mut gerador,
            &template,
            &history,
            &config,
            1,
            &AtomicBool::new(false),
            &HashSet::new(),
            |_| {},
            |_| unreachable!("não havia ferramentas"),
            |_, _| Ok(()),
            sem_fora,
        )
        .err()
        .map(|e| e.to_string())
        .expect("o turno tinha de parar no eco");

        let esperado = tr("erros.respostaEco", &[]);
        assert!(
            erro.contains(&esperado),
            "a frase do turno não é a do eco: {erro}"
        );
        let gravado = history.lock().unwrap();
        assert_eq!(
            gravado.len(),
            5,
            "o eco entrou no histórico: {:?}",
            gravado.iter().map(|m| m.content.clone()).collect::<Vec<_>>()
        );
    }

    /// O outro lado da emenda: cortado no meio de uma palavra, o pedaço cru não
    /// abre em branco, e um espaço ali seria letra inventada pelo aplicativo.
    #[test]
    fn a_emenda_soe_devolve_o_espaco_que_o_modelo_escreveu() {
        assert_eq!(emendar("O resultado é", " 42.", "42."), "O resultado é 42.");
        assert_eq!(emendar("O result", "ado é 42.", "ado é 42."), "O resultado é 42.");
        assert_eq!(emendar("O resultado é ", " 42.", "42."), "O resultado é 42.");
        assert_eq!(emendar("", "O resultado", "O resultado"), "O resultado");
    }

    fn chamada_de_teste(valor: usize) -> String {
        format!(
            "{CALL_OPEN}\n<function=test__echo>\n<parameter=message>\nvalor {valor}\n</parameter>\n</function>\n</tool_call>"
        )
    }

    #[test]
    fn teto_gera_sintese_sem_executar_a_chamada_recusada() {
        let mut saidas: std::collections::VecDeque<String> =
            (0..13).map(chamada_de_teste).collect();
        saidas.push_back("Concluí as etapas realizadas; falta a última verificação.".into());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let template = ChatTemplate::from_string(
            "{{ messages | tojson }}\nTOOLS={{ tools | tojson }}{% if add_generation_prompt %}assistant{% endif %}",
            "teste",
        )
        .unwrap();
        let history = Mutex::new(vec![ChatMessage::new("user", "Faça o trabalho.")]);
        let eventos = Mutex::new(Vec::new());
        let params = SamplingParams::default();
        let tools = vec![ToolSpec {
            name: "test__echo".into(),
            description: "eco".into(),
            parameters: serde_json::json!({ "type": "object" }),
            alvo: super::super::chat::Alvo::default(),
        }];
        let config = TurnConfig {
            tools: &tools,
            params: &params,
            enable_thinking: false,
            max_rounds: 12,
            resumo: None,
            memoria: None,
            objetivo: None,
            pastas: None,
            derrame: None,
        };
        let executadas = std::sync::atomic::AtomicUsize::new(0);
        let outcome = run_turn(
            &mut gerador,
            &template,
            &history,
            &config,
            1,
            &AtomicBool::new(false),
            &HashSet::new(),
            |evento| eventos.lock().unwrap().push(evento),
            |_| {
                executadas.fetch_add(1, Ordering::Relaxed);
                Ok(ToolOutcome {
                    text: "resultado concluído".into(),
                    vista: None,
                })
            },
            |_, _| Ok(()),
            sem_fora,
        )
        .unwrap();

        assert_eq!(outcome.rounds, 12);
        assert_eq!(
            outcome.text,
            "Concluí as etapas realizadas; falta a última verificação."
        );
        assert_eq!(executadas.load(Ordering::Relaxed), 12);
        assert_eq!(gerador.prompts.len(), 14);
        assert!(
            eventos
                .lock()
                .unwrap()
                .iter()
                .any(|evento| matches!(evento, SessionEventKind::Replace { text } if text.is_empty())),
            "a prosa antes da chamada recusada não foi removida da tela"
        );
        let prompt_final = gerador.prompts.last().unwrap();
        assert!(
            prompt_final.contains("TOOLS=[]"),
            "as ferramentas ainda estavam disponíveis"
        );
        assert!(
            prompt_final.contains(&tr("conversa.finalizacaoSemFerramentas", &[])),
            "faltou a instrução de síntese sem ferramentas"
        );
        assert!(gerador.saidas.is_empty());
        let historia = history.lock().unwrap();
        assert_eq!(historia.last().unwrap().content, outcome.text);
        assert!(!historia.last().unwrap().content.contains(CALL_OPEN));
    }

    /// A reserva muda de teste para teste, então «não há fora» é dito à mão. Um padrão
    /// silencioso deixaria os testes de escalada provando que nada aconteceu.
    fn sem_fora(_: &Atolamento) -> Escala {
        Escala::Vazio { por_que: "sem fora".into() }
    }

    /// A carta de um comando, montada na `Vista` de verdade e serializada — para o teste
    /// cobrar o nome real da chave, não o que quem escreveu o teste imaginou.
    /// `codigo: None` é o processo que o prazo derrubou (o `estourou` acompanha);
    /// `Some(n)` é um comando que rodou e saiu com `n`.
    fn cartao_de_comando(codigo: Option<i32>) -> serde_json::Value {
        crate::local::vista::Vista::Comando {
            comando: "npm run build".into(),
            pasta: "C:/projeto".into(),
            codigo,
            saida: String::new(),
            erro: String::new(),
            duracao_ms: 1_500,
            estourou: codigo.is_none(),
            truncado: false,
        }
        .para_json()
    }

    /// O cano de um turno sobre `GeradorDeTeste`: o mesmo template, a mesma
    /// `test__echo` conectada, o mesmo histórico de um pedido só e nenhuma fonte de
    /// fora. Devolve os prompts na ordem, quantas chamadas executaram, o histórico
    /// final e o desfecho — o que muda entre um teste e outro é só o que o gerador ia
    /// dizer.
    fn um_turno(
        gerador: &mut GeradorDeTeste,
        teto: usize,
        thinking: bool,
    ) -> (Vec<String>, usize, Vec<ChatMessage>, Result<TurnOutcome>) {
        um_turno_de(gerador, teto, thinking, None, &[], sem_fora)
    }

    /// O mesmo turno com as duas mãos que os testes de escalada precisam: `falhas` são
    /// os números de chamada que não rodam (1-based — o resto executa), e `reserva` é o
    /// que a fonte de fora devolve quando o laço bate na porta.
    ///
    /// `cartas` é o terceiro jeito de uma chamada não terminar bem: ela responde `Ok`
    /// — a ferramenta fez o trabalho dela — e traz uma carta de comando com este código
    /// de saída. `None` é o processo que nunca chegou a fim (prazo, `try_wait` ruim);
    /// `Some(n)` é um comando que rodou e saiu com `n`. A distinção é toda o ponto dos
    /// testes que usam isto.
    fn um_turno_de(
        gerador: &mut GeradorDeTeste,
        teto: usize,
        thinking: bool,
        falhas: Option<&[usize]>,
        cartas: &[(usize, Option<i32>)],
        mut reserva: impl FnMut(&Atolamento) -> Escala,
    ) -> (Vec<String>, usize, Vec<ChatMessage>, Result<TurnOutcome>) {
        let template = ChatTemplate::from_string(
            "{{ messages | tojson }}\nTOOLS={{ tools | tojson }}{% if add_generation_prompt %}assistant{% endif %}",
            "teste",
        )
        .unwrap();
        let tools = vec![ToolSpec {
            name: "test__echo".into(),
            description: "eco".into(),
            parameters: serde_json::json!({ "type": "object" }),
            alvo: super::super::chat::Alvo::default(),
        }];
        let params = SamplingParams::default();
        let config = TurnConfig {
            tools: &tools,
            params: &params,
            enable_thinking: thinking,
            max_rounds: teto,
            resumo: None,
            memoria: None,
            objetivo: None,
            pastas: None,
            derrame: None,
        };
        let history = Mutex::new(vec![ChatMessage::new("user", "Faça o trabalho.")]);
        let executadas = std::sync::atomic::AtomicUsize::new(0);
        let outcome = run_turn(
            gerador,
            &template,
            &history,
            &config,
            1,
            &AtomicBool::new(false),
            &HashSet::new(),
            |_| {},
            |_| {
                let n = executadas.fetch_add(1, Ordering::Relaxed) + 1;
                if falhas.is_some_and(|escada| escada.contains(&n)) {
                    return Err(anyhow::anyhow!("a ferramenta não rodou"));
                }
                let codigo = cartas.iter().find(|(i, _)| *i == n).map(|(_, c)| *c);
                let vista = match codigo {
                    Some(Some(n)) => Some(cartao_de_comando(Some(n))),
                    Some(None) => Some(cartao_de_comando(None)),
                    None => None,
                };
                Ok(ToolOutcome { text: "resultado concluído".into(), vista })
            },
            |_, _| Ok(()),
            &mut reserva,
        );
        (
            std::mem::take(&mut gerador.prompts),
            executadas.load(Ordering::Relaxed),
            history.into_inner().unwrap(),
            outcome,
        )
    }

    /// Leva um turno até `voltas` chamadas de `test__echo` — distintas, então o que
    /// corta é o teto, não a guarda de laço — e entrega o que sobrou para as
    /// asserções: os prompts na ordem, quantas chamadas executaram, o histórico
    /// final e o desfecho.
    fn ate_a_sintese(
        teto: usize,
        voltas: usize,
        ditas: &[&str],
    ) -> (Vec<String>, usize, Vec<ChatMessage>, Result<TurnOutcome>) {
        let mut saidas: std::collections::VecDeque<String> =
            (0..voltas).map(|i| chamada_de_teste(i)).collect();
        for dita in ditas {
            saidas.push_back((*dita).to_string());
        }
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        um_turno(&mut gerador, teto, false)
    }

    /// A escada medida no registro de ações do dono da máquina: três chamadas que não
    /// rodam, e o laço leva o problema a outra fonte — uma vez só, dizendo o que não
    /// rodou. O parecer entra no prompt da volta seguinte, que continua com as
    /// ferramentas, e nunca entra no histórico: o que a conversa guarda é o que a pessoa
    /// pediu e o que o próprio modelo respondeu.
    #[test]
    fn tres_chamadas_que_nao_rodam_pedem_fora_uma_vez() {
        let mut saidas: std::collections::VecDeque<String> =
            (0..3).map(chamada_de_teste).collect();
        saidas.push_back("Então era isso: o caminho era outro.".to_string());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let (prompts, executadas, historia, outcome) = um_turno_de(
            &mut gerador,
            12,
            false,
            Some(&[1, 2, 3]),
            &[],
            move |atolamento| {
                contador.set(contador.get() + 1);
                assert_eq!(atolamento.rodadas, 3);
                assert!(
                    atolamento.falhas.iter().all(|f| f == "test__echo"),
                    "o briefing tem de dizer o que não rodou"
                );
                Escala::Parecer { quem: "openrouter/auto".into(), texto: "PARECER-EXTERNO".into() }
            },
        );
        assert_eq!(batidas.get(), 1, "pedir fora é uma vez por turno");
        assert_eq!(executadas, 3);
        assert_eq!(prompts.len(), 4);
        assert!(
            prompts[..3].iter().all(|p| !p.contains("PARECER-EXTERNO")),
            "o parecer entrou num prompt antes de existir"
        );
        assert!(prompts[3].contains("PARECER-EXTERNO"));
        assert!(
            !prompts[3].contains("TOOLS=[]"),
            "a volta depois do parecer perdeu as ferramentas"
        );
        let outcome = outcome.expect("com o parecer na mesa o turno conclui");
        assert_eq!(outcome.rounds, 3);
        assert_eq!(outcome.text, "Então era isso: o caminho era outro.");
        assert!(
            historia.iter().all(|m| !m.content.contains("PARECER-EXTERNO")),
            "o parecer de fora virou linha da conversa"
        );
    }

    /// Um comando que o prazo derrubou **não rodou** no sentido que a escada pergunta: a
    /// ferramenta respondeu certinho, devolveu `Ok` e a carta diz `codigo: null`, mas o
    /// processo nunca chegou a fim. Contar isto como sucesso era zerar a fila três vezes
    /// seguidas num turno que passou três voltas sem terminar nada — o buraco que a
    /// frente fechou, porque `Execucao.ok` sozinho não vê a carta.
    #[test]
    fn tres_comandos_que_o_prazo_derruba_pedem_fora_uma_vez() {
        let mut saidas: std::collections::VecDeque<String> =
            (0..3).map(chamada_de_teste).collect();
        saidas.push_back("Era prazo, não caminho.".to_string());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let (prompts, executadas, _, outcome) = um_turno_de(
            &mut gerador,
            12,
            false,
            None,
            &[(1, None), (2, None), (3, None)],
            move |atolamento| {
                contador.set(contador.get() + 1);
                assert!(
                    atolamento.falhas.iter().all(|f| f == "test__echo"),
                    "a carta sem fim tinha de entrar na escada"
                );
                Escala::Parecer { quem: "fora".into(), texto: "PARECER-EXTERNO".into() }
            },
        );
        assert_eq!(batidas.get(), 1, "três comandos sem fim pedem fora, uma vez");
        assert_eq!(executadas, 3);
        assert!(
            prompts[..3].iter().all(|p| !p.contains("PARECER-EXTERNO")),
            "o parecer entrou num prompt antes de existir"
        );
        assert!(prompts[3].contains("PARECER-EXTERNO"));
        outcome.expect("com o parecer na mesa o turno conclui");
    }

    /// O outro lado da mesma linha, escrito para não ser mudado por engano: **código
    /// diferente de zero é resultado**, e não fecha a escada. Um `grep` sem correspondência
    /// é um `1` legítimo, e três buscas que não acharam nada são um turno saudável de
    /// exploração — fechar a escada ali mandaria o problema para fora no meio do trabalho
    /// certo. Contar saída não-nula é decisão do dono (`ROTA.md` §14.8), não remendo.
    #[test]
    fn um_codigo_diferente_de_zero_nao_deixa_a_escada_fechar() {
        let mut saidas: std::collections::VecDeque<String> =
            (0..3).map(chamada_de_teste).collect();
        saidas.push_back("Achei na quarta busca.".to_string());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let (prompts, executadas, _, outcome) = um_turno_de(
            &mut gerador,
            12,
            false,
            None,
            &[(1, Some(1)), (2, Some(1)), (3, Some(1))],
            move |_| {
                contador.set(contador.get() + 1);
                Escala::Parecer { quem: "fora".into(), texto: "PARECER-EXTERNO".into() }
            },
        );
        assert_eq!(batidas.get(), 0, "grep sem correspondência não é parede");
        assert_eq!(executadas, 3);
        assert!(
            prompts.iter().all(|p| !p.contains("PARECER-EXTERNO")),
            "a escada fechou sobre código não-nulo"
        );
        let outcome = outcome.expect("o turno de busca legítima conclui sozinho");
        assert_eq!(outcome.text, "Achei na quarta busca.");
    }

    /// Guarda de fonte, não de comportamento. A escada tem duas bocas — o lote serial e o
    /// lote paralelo — e a série é coberta por `tres_comandos_que_o_prazo_derruba_pedem_fora_uma_vez`.
    /// A paralela **não pode** ser coberta assim: `lotes_de` (`:1120`) só sobrepõe ferramenta
    /// listada em `somente_leitura`, e `executar_comando` é `Mutating` (`local/mod.rs:278`),
    /// então nenhuma carta de comando entra num lote paralelo de verdade. Foi medido, não
    /// suposto: trocar o segundo sitio de volta para o `ok` cru deixou a suíte inteira
    /// verde. O que segura a fiação é ler o fonte, do mesmo jeito que
    /// `o_filho_do_serve_deixa_os_dois_tubos_para_serem_lidos` (`opencode.rs:4627`) segura
    /// os tubos do `serve` — recorte para, o que vem depois de `#[cfg(test)]` é o próprio
    /// teste e não pode contar como evidência dele.
    ///
    /// Mutações que vestem o guarda de vermelho: (a) trocar um dos dois `completou(ok,
    /// vista.as_ref())` de volta para `ok`; (b) comentar uma das duas linhas de `marcar`;
    /// (c) acrescentar uma terceira boca da escada que não consulte a carta.
    #[test]
    fn as_duas_bocas_da_escada_consultam_a_carta() {
        let fonte = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai/session.rs"),
        )
        .expect("li src/ai/session.rs");
        let abre = fonte.find("pub fn run_turn(").expect("o `run_turn` está no arquivo");
        let fecha = fonte[abre..]
            .find("#[cfg(test)]")
            .expect("a suíte de testes fecha o recorte do `run_turn`");
        // Linha comentada não conta — comentar um `marcar` é a mutação mais barata que
        // existe, e sem o filtro o texto continuaria no arquivo e a contagem ficaria verde.
        let corpo = fonte[abre..abre + fecha]
            .lines()
            .filter(|linha| !linha.trim_start().starts_with("//"))
            .collect::<Vec<&str>>()
            .join("\n");
        assert!(
            corpo.matches('\n').count() > 300,
            "o recorte do `run_turn` é pequeno demais para ser o corpo: {} linhas",
            corpo.matches('\n').count()
        );
        assert_eq!(
            corpo.matches("atolando.marcar(").count(),
            2,
            "a escada mudou de bocas: o recorte tem outra conta de `marcar`"
        );
        assert_eq!(
            corpo.matches("atolando.marcar(&call.name, completou(ok, vista.as_ref()), cancelada)")
                .count(),
            2,
            "uma das bocas voltou a alimentar a escada com o `ok` cru"
        );
        assert_eq!(
            corpo.matches("atolando.marcar(&call.name, ok,").count(),
            0,
            "tem um `marcar` de `ok` cru no `run_turn`"
        );
    }

    /// Falha alternada com trabalho que anda não é parede: a escada zera a cada sucesso,
    /// e um turno que troca de ferramenta e consegue rodar não gasta a reserva — do
    /// contrário cada erro isolado de um turno longo mandaria o problema para fora.
    #[test]
    fn um_sucesso_no_meio_nao_deixa_a_escada_fechar() {
        let mut saidas: std::collections::VecDeque<String> = (0..6).map(chamada_de_teste).collect();
        saidas.push_back("Pronto.".to_string());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let (prompts, executadas, _, outcome) = um_turno_de(
            &mut gerador,
            12,
            false,
            Some(&[1, 2, 4, 5]),
            &[],
            move |_| {
                contador.set(contador.get() + 1);
                Escala::Parecer { quem: "fora".into(), texto: "PARECER-EXTERNO".into() }
            },
        );
        assert_eq!(batidas.get(), 0, "duas falhas e um sucesso no meio não são atolar");
        assert_eq!(executadas, 6);
        assert_eq!(prompts.len(), 7);
        assert_eq!(outcome.unwrap().text, "Pronto.");
    }

    /// O cartão existe para os dois lados: quando a reserva responde e quando ela não
    /// responde. Um turno que pediu fora e ouviu «a rota está parada» tem de dizer isso
    /// na tela — o contrário é o assistente mudando de humor sem explicação — e o
    /// turno continua o de sempre, sem parecer no prompt.
    #[test]
    fn a_reserva_que_nao_responde_sai_no_cartao_e_nao_muda_o_turno() {
        let mut saidas: std::collections::VecDeque<String> = (0..3).map(chamada_de_teste).collect();
        saidas.push_back("Terminei assim mesmo.".to_string());
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let template = ChatTemplate::from_string(
            "{{ messages | tojson }}\nTOOLS={{ tools | tojson }}{% if add_generation_prompt %}assistant{% endif %}",
            "teste",
        )
        .unwrap();
        let tools = vec![ToolSpec {
            name: "test__echo".into(),
            description: "eco".into(),
            parameters: serde_json::json!({ "type": "object" }),
            alvo: super::super::chat::Alvo::default(),
        }];
        let params = SamplingParams::default();
        let config = TurnConfig {
            tools: &tools,
            params: &params,
            enable_thinking: false,
            max_rounds: 12,
            resumo: None,
            memoria: None,
            objetivo: None,
            pastas: None,
            derrame: None,
        };
        let history = Mutex::new(vec![ChatMessage::new("user", "Faça o trabalho.")]);
        let eventos = Mutex::new(Vec::new());
        let executadas = std::sync::atomic::AtomicUsize::new(0);
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let outcome = run_turn(
            &mut gerador,
            &template,
            &history,
            &config,
            1,
            &AtomicBool::new(false),
            &HashSet::new(),
            |evento| eventos.lock().unwrap().push(evento),
            |_| {
                executadas.fetch_add(1, Ordering::Relaxed);
                Err(anyhow::anyhow!("a ferramenta não rodou"))
            },
            |_, _| Ok(()),
            move |_| {
                contador.set(contador.get() + 1);
                Escala::Vazio { por_que: "a rota está parada".into() }
            },
        )
        .unwrap();
        assert_eq!(batidas.get(), 1, "uma tentativa de reserva por turno");
        assert_eq!(executadas.load(Ordering::Relaxed), 3);
        assert_eq!(outcome.text, "Terminei assim mesmo.");
        assert!(
            gerador.prompts.iter().all(|p| !p.contains("a rota está parada")),
            "a frase do cartão não é prompt do modelo"
        );
        let cartoes: Vec<_> = eventos
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                SessionEventKind::Escalada { quem, texto, erro, ms, .. } => {
                    Some((quem.clone(), texto.clone(), erro.clone(), *ms))
                }
                _ => None,
            })
            .collect();
        assert_eq!(cartoes.len(), 1);
        let (quem, texto, erro, _) = &cartoes[0];
        assert!(quem.is_empty() && texto.is_empty(), "sem parecer não há o que mostrar");
        assert_eq!(erro.as_deref(), Some("a rota está parada"));
    }

    /// A mesma chamada pela terceira vez tinha um único desfecho: o corte. Agora o laço
    /// pede fora uma vez, e se o modelo bater na mesma tecla depois do parecer corta com
    /// a frase de sempre. A guarda não perdeu o dente — teve uma chance de se corrigir
    /// antes de morder, que é o que o registro de ações pedia.
    #[test]
    fn a_repeticao_pede_fora_antes_de_cortar_e_corta_na_segunda() {
        let mesma = chamada_de_teste(7);
        let saidas: std::collections::VecDeque<String> =
            (0..4).map(|_| mesma.clone()).collect();
        let mut gerador = GeradorDeTeste {
            saidas,
            paradas: std::collections::VecDeque::new(),
            gerados: std::collections::VecDeque::new(),
            prompts: Vec::new(),
        };
        let batidas = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let contador = batidas.clone();
        let (prompts, executadas, _, outcome) = um_turno_de(
            &mut gerador,
            12,
            false,
            None,
            &[],
            move |_| {
                contador.set(contador.get() + 1);
                Escala::Parecer { quem: "fora".into(), texto: "PARECER-EXTERNO".into() }
            },
        );
        let erro = outcome
            .err()
            .map(|e| e.to_string())
            .expect("o laço repetido tem de cortar");
        assert_eq!(batidas.get(), 1, "a escalada é uma vez, mesmo cortando depois");
        assert_eq!(executadas, 2, "a terceira chamada não executa antes do veredito");
        assert_eq!(prompts.len(), 4);
        assert!(
            prompts[3].contains("PARECER-EXTERNO"),
            "o modelo repetiu sem ler o parecer que tinha na mesa"
        );
        let esperado = tr("erros.lacoRepetido", &[("nome", "test__echo"), ("n", "4")]);
        assert!(erro.contains(&esperado), "a frase do corte não é a da repetição: {erro}");
    }

    /// A rodada de síntese sem uma vírgula de prosa: o modelo imitou a chamada de
    /// novo. Ele tem uma segunda chance, com a instrução dita em voz alta, e nada
    /// executa durante ela — o que estava recusado continua recusado.
    #[test]
    fn a_sintese_sem_prosa_tenta_de_novo_em_voz_alta_e_nao_executa() {
        let (prompts, executadas, historia, outcome) = ate_a_sintese(
            12,
            13,
            &[
                chamada_de_teste(99).as_str(),
                "Fiz as etapas até a gravação; a verificação final ficou pendente.",
            ],
        );
        let saida = outcome.unwrap();
        assert_eq!(saida.text, "Fiz as etapas até a gravação; a verificação final ficou pendente.");
        assert_eq!(executadas, 12, "a chamada imitada na síntese executou");
        assert_eq!(prompts.len(), 15, "faltou a segunda rodada de síntese");
        assert_eq!(prompts[13].matches("TOOLS=[]").count(), 1, "a primeira síntese não estava sem ferramentas");
        assert!(prompts[13].contains(&tr("conversa.finalizacaoSemFerramentas", &[])));
        assert!(prompts[14].contains("TOOLS=[]"), "a retomada devolveu as ferramentas");
        assert!(
            prompts[14].contains(&tr("conversa.finalizacaoSoEmProsa", &[])),
            "a retomada não subiu o tom da instrução"
        );
        let ultima = historia.last().unwrap();
        assert_eq!(ultima.role, "assistant");
        assert_eq!(ultima.content, saida.text);
        assert!(!ultima.content.contains(CALL_OPEN), "a chamada imitada ficou no histórico");
    }

    /// A mesma rodada com prosa junto da chamada: a prosa é a resposta. O trabalho
    /// das voltas anteriores é real e o que ele escreveu responde ao pedido — jogar
    /// isso fora em erro perdia o turno inteiro por uma linha de sintaxe.
    #[test]
    fn a_sintese_com_prosa_devolve_a_prosa_e_para_ali() {
        let com_chamada = format!(
            "Concluí as duas etapas de leitura.\n{}",
            chamada_de_teste(99)
        );
        let (prompts, executadas, historia, outcome) =
            ate_a_sintese(12, 13, &[com_chamada.as_str(), "não deveria chegar aqui"]);
        let saida = outcome.unwrap();
        assert_eq!(saida.text, "Concluí as duas etapas de leitura.");
        assert_eq!(executadas, 12, "a chamada imitada na síntese executou");
        assert_eq!(prompts.len(), 14, "pediu de novo o que já tinha prosa");
        assert!(
            !prompts.iter().any(|p| p.contains(&tr("conversa.finalizacaoSoEmProsa", &[]))),
            "subiu o tom quando a prosa já estava lá"
        );
        let ultima = historia.last().unwrap();
        assert_eq!(ultima.content, saida.text);
        assert!(!ultima.content.contains(CALL_OPEN), "a chamada imitada ficou no histórico");
    }

    /// Num turno que nunca chegou perto do teto, a frase não pode acusar o limite
    /// de ferramentas: o que houve foi uma rodada em branco.
    #[test]
    fn a_rodada_em_branco_nao_culpa_o_limite_de_ferramentas() {
        let (_, executadas, historia, outcome) = ate_a_sintese(12, 0, &[""]);
        let erro = format!("{}", outcome.unwrap_err());
        assert_eq!(erro, tr("erros.respostaEmBranco", &[]));
        assert_ne!(erro, tr("erros.respostaFinalVazia", &[]));
        assert_eq!(executadas, 0);
        assert_eq!(historia.len(), 1, "gravou uma resposta vazia na conversa");
    }

    /// A placa conta o token especial que o texto da pessoa nunca viu: a rodada
    /// trabalhou e não respondeu. Confundir isso com o modelo mudo de cima manda o
    /// dono repetir um pedido que já foi respondido — o que está quebrado ali é o
    /// encaixe entre o arquivo e o template, e o número na tela é a prova.
    #[test]
    fn a_rodada_so_com_marcadores_chega_com_numero() {
        let mut gerador = GeradorDeTeste::de(&[""]);
        gerador.gerados.push_back(40);
        let (prompts, executadas, historia, outcome) = um_turno(&mut gerador, 12, false);
        let erro = format!("{}", outcome.unwrap_err());
        assert_eq!(prompts.len(), 1, "reinvestiu a rodada em branco");
        assert_eq!(executadas, 0);
        assert_eq!(erro, tr("erros.respostaSemTextoVisivel", &[("tokens", "40")]));
        assert!(erro.contains("40"), "perdeu a conta da placa: {erro}");
        assert!(!erro.contains("limite de ferramentas"), "culpou o teto de rodadas: {erro}");
        assert_eq!(historia.len(), 1, "gravou a rodada vazia na conversa");
    }

    /// Pensamento ligado, bloco fechado e teto estourado sem sobrar palavra: a
    /// placa não esteve muda, esteve sem espaço depois do raciocínio. Dizer
    /// «troque o modelo» aqui é apontar para a peça errada — o remédio é o limite
    /// ou o próprio pensamento nas Escalas.
    #[test]
    fn o_pensamento_que_gastou_o_teto_nao_e_modelo_mudo() {
        let pensado = format!("{THINK_OPEN}\npreciso revisar cada arquivo antes{THINK_CLOSE}");
        let mut gerador = GeradorDeTeste::de(&[pensado.as_str()]);
        gerador.paradas.push_back(StopReason::MaxTokens);
        let (_, executadas, historia, outcome) = um_turno(&mut gerador, 12, true);
        let erro = format!("{}", outcome.unwrap_err());
        assert_eq!(erro, tr("erros.respostaSoPensamento", &[]));
        assert_ne!(erro, tr("erros.respostaEmBranco", &[]), "deu o conselho do modelo mudo");
        assert_eq!(executadas, 0);
        assert_eq!(historia.len(), 1, "gravou o pensamento como resposta");
    }

    /// A volta que abriu uma ferramenta e teve o corpo cortado pelo teto some da
    /// tela com o bloco: nada roda, nada aparece, e a frase genérica jura que o
    /// modelo não pediu nada. Repetir o pedido não conserta o que faltou — a frase
    /// tem de dizer que houve um pedido descartado.
    #[test]
    fn a_chamada_cortada_chega_com_a_frase_de_pedido_descartado() {
        let cortada =
            format!("{CALL_OPEN}\n<function=computador__editar_tudo>\n<parameter=caminho>");
        let mut gerador = GeradorDeTeste::de(&[cortada.as_str()]);
        gerador.paradas.push_back(StopReason::MaxTokens);
        let (prompts, executadas, historia, outcome) = um_turno(&mut gerador, 12, false);
        let erro = format!("{}", outcome.unwrap_err());
        assert_eq!(erro, tr("erros.respostaChamadaDescartada", &[]));
        assert_ne!(erro, tr("erros.respostaEmBranco", &[]), "disse que não pediu nada");
        assert_eq!(executadas, 0, "rodou a ferramenta que não existe");
        assert_eq!(prompts.len(), 1, "reinvestiu a rodada que pediu o que não tem");
        assert_eq!(historia.len(), 1, "gravou a chamada cortada na conversa");
    }
}
