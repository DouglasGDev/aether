//! Conversar com APIs de chat: o `/chat/completions` da forma OpenAI e o
//! `/v1/messages` da Anthropic.
//!
//! O laço do turno fala em texto: renderiza a conversa com um template e lê as
//! chamadas de ferramenta da resposta. Uma API de chat quer o contrário —
//! mensagens estruturadas na ida e chamadas nativas na volta. A ponte entre os
//! dois mundos é este módulo:
//!
//! - na ida, o template [`TEMPLATE_JSON`] renderiza a conversa como JSON
//!   (mensagens + ferramentas), e [`ler_prompt`] a lê de volta. Assim a régua da
//!   janela, a compactação e o laço continuam os mesmos para qualquer fonte;
//! - na volta, [`Acumulado`] junta o fluxo SSE e [`Acumulado::texto_final`]
//!   escreve cada chamada nativa na gramática que o laço já lê
//!   ([`super::chat::escrever_chamada`]).
//!
//! Tudo aqui é puro (sem rede), e por isso testável peça a peça; quem fala com o
//! servidor é o `Remoto` de `provedores.rs`.

use super::chat::{ChatMessage, escrever_chamada};
use super::engine::{SamplingParams, StopReason};
use super::provedores::Uso;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};

/// O template das APIs de chat: a conversa e as ferramentas como um objeto JSON.
/// O serviço do outro lado aplica o template do próprio modelo.
pub const TEMPLATE_JSON: &str = r#"{{ {"messages": messages, "tools": tools} | tojson }}"#;

/// ChatML para os servidores de prompt cru (llama.cpp, `/completions`) cadastrados
/// sem template próprio. As ferramentas vão descritas no sistema com a gramática
/// que o laço lê, e as chamadas do histórico voltam escritas nela.
///
/// O ambiente da casa liga `trim_blocks`/`lstrip_blocks`; por isso toda quebra de
/// linha que importa é a expressão `nl`, e não a quebra do arquivo.
pub const TEMPLATE_CHATML: &str = r#"{%- set nl = "
" -%}
{%- set tem_sistema = messages and messages[0].role == "system" -%}
{%- if tools or tem_sistema -%}
<|im_start|>system{{ nl }}
{%- if tem_sistema %}{{ messages[0].content }}{% endif %}
{%- if tools %}{{ nl }}{{ nl }}# Ferramentas{{ nl }}{{ nl }}Você pode chamar estas ferramentas:{{ nl }}<tools>{% for t in tools %}{{ nl }}{{ t | tojson }}{% endfor %}{{ nl }}</tools>{{ nl }}{{ nl }}Para chamar uma, escreva exatamente:{{ nl }}<tool_call>{{ nl }}<function=NOME>{{ nl }}<parameter=ARGUMENTO>{{ nl }}valor{{ nl }}</parameter>{{ nl }}</function>{{ nl }}</tool_call>{% endif %}
<|im_end|>{{ nl }}
{%- endif -%}
{%- for m in messages -%}
{%- if not (loop.first and m.role == "system") -%}
<|im_start|>{{ m.role }}{{ nl }}{{ m.content }}
{%- if m.tool_calls %}{% for c in m.tool_calls %}{{ nl }}<tool_call>{{ nl }}<function={{ c.name }}>{% for k, v in c.arguments | items %}{{ nl }}<parameter={{ k }}>{{ nl }}{% if v is string %}{{ v }}{% else %}{{ v | tojson }}{% endif %}{{ nl }}</parameter>{% endfor %}{{ nl }}</function>{{ nl }}</tool_call>{% endfor %}{% endif %}
<|im_end|>{{ nl }}
{%- endif -%}
{%- endfor -%}
{%- if add_generation_prompt %}<|im_start|>assistant{{ nl }}{% endif -%}"#;

/// Quanto a resposta pode ter, no mínimo, num serviço de nuvem. O teto da casa
/// (`max_tokens` do `geracao.json`) é pensado para a placa; um modelo de nuvem
/// que pensa antes de responder gasta parte do teto pensando, e com o teto da
/// placa entregaria a resposta cortada ou vazia.
pub const MINIMO_NUVEM: usize = 8192;

/// O prefixo do texto de um resultado de ferramenta que não tem chamada a quem
/// responder (histórico antigo, ou gravado por outra fonte).
const RESULTADO_SOLTO: &str = "[resultado de ferramenta]";

/// A conversa lida do prompt renderizado.
#[derive(Debug, Clone)]
pub struct Pedido {
    pub mensagens: Vec<ChatMessage>,
    /// Cada ferramenta como o `ToolSpec` serializa: `name`, `description`,
    /// `parameters`.
    pub ferramentas: Vec<Value>,
}

/// Lê o JSON que [`TEMPLATE_JSON`] renderizou. O que vier depois do objeto (o
/// laço pode acrescentar texto no fim do prompt) é ignorado: uma API de chat não
/// continua texto começado, e o gerador diz isso ao laço por `aceita_prefixo`.
pub fn ler_prompt(texto: &str) -> Result<Pedido> {
    let mut fluxo = serde_json::Deserializer::from_str(texto.trim_start()).into_iter::<Value>();
    let valor = fluxo
        .next()
        .context("o prompt da API de chat está vazio")?
        .context("o prompt da API de chat não é o JSON do template")?;
    let mensagens: Vec<ChatMessage> = serde_json::from_value(
        valor.get("messages").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
    )
    .context("as mensagens do prompt não abrem")?;
    let ferramentas = valor.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(Pedido { mensagens, ferramentas })
}

/// O nome que as APIs aceitam: `^[a-zA-Z0-9_-]{1,64}$`. As ferramentas da casa
/// já costumam caber; um servidor MCP de fora pode trazer ponto ou barra.
pub fn nome_seguro(nome: &str) -> String {
    let limpo: String = nome
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(64)
        .collect();
    if limpo.is_empty() { "ferramenta".to_string() } else { limpo }
}

/// O caminho de volta do nome seguro para o nome que o laço conhece.
pub fn nomes_de_volta(ferramentas: &[Value]) -> HashMap<String, String> {
    ferramentas
        .iter()
        .filter_map(|f| f.get("name").and_then(Value::as_str))
        .map(|nome| (nome_seguro(nome), nome.to_string()))
        .collect()
}

/// Um esquema que as APIs aceitam: objeto na raiz. O que não for vira o objeto
/// vazio — melhor a ferramenta sem argumento declarado do que o pedido inteiro
/// recusado por um esquema torto de um servidor de fora.
fn esquema(parametros: Option<&Value>) -> Value {
    match parametros {
        Some(v @ Value::Object(m)) if m.get("type").and_then(Value::as_str) == Some("object") => {
            v.clone()
        }
        _ => json!({ "type": "object", "properties": {} }),
    }
}

fn descricao(f: &Value) -> String {
    f.get("description").and_then(Value::as_str).unwrap_or("").to_string()
}

fn nome_da(f: &Value) -> String {
    nome_seguro(f.get("name").and_then(Value::as_str).unwrap_or(""))
}

fn argumentos_objeto(v: &Value) -> Value {
    if v.is_object() { v.clone() } else { json!({}) }
}

// ---------------------------------------------------------------------------
// OpenAI: /chat/completions
// ---------------------------------------------------------------------------

/// As mensagens na forma OpenAI. As chamadas do histórico ganham ids
/// determinísticos (`call_1`, `call_2`, …) e cada mensagem `tool` responde à
/// chamada pendente mais antiga — é a ordem em que o laço grava os resultados.
/// Chamada sem resultado recebe um resultado vazio antes da próxima mensagem,
/// porque a API recusa o histórico com uma chamada em aberto.
pub fn mensagens_openai(mensagens: &[ChatMessage]) -> Vec<Value> {
    let mut saida = Vec::with_capacity(mensagens.len());
    let mut pendentes: VecDeque<String> = VecDeque::new();
    let mut n = 0usize;
    for m in mensagens {
        if m.role != "tool" {
            while let Some(id) = pendentes.pop_front() {
                saida.push(json!({ "role": "tool", "tool_call_id": id, "content": "" }));
            }
        }
        match m.role.as_str() {
            "tool" => match pendentes.pop_front() {
                Some(id) => saida.push(json!({
                    "role": "tool", "tool_call_id": id, "content": m.content,
                })),
                None => saida.push(json!({
                    "role": "user", "content": format!("{RESULTADO_SOLTO}\n{}", m.content),
                })),
            },
            "assistant" => {
                let chamadas = m.tool_calls.as_deref().unwrap_or(&[]);
                let mut msg = json!({ "role": "assistant", "content": m.content });
                if !chamadas.is_empty() {
                    let mut lista = Vec::with_capacity(chamadas.len());
                    for c in chamadas {
                        n += 1;
                        let id = format!("call_{n}");
                        pendentes.push_back(id.clone());
                        lista.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {
                                "name": nome_seguro(&c.name),
                                "arguments": argumentos_objeto(&c.arguments).to_string(),
                            },
                        }));
                    }
                    msg["tool_calls"] = Value::Array(lista);
                    if m.content.trim().is_empty() {
                        msg["content"] = Value::Null;
                    }
                }
                saida.push(msg);
            }
            "system" => saida.push(json!({ "role": "system", "content": m.content })),
            _ => saida.push(json!({ "role": "user", "content": m.content })),
        }
    }
    while let Some(id) = pendentes.pop_front() {
        saida.push(json!({ "role": "tool", "tool_call_id": id, "content": "" }));
    }
    saida
}

/// Se o host é a própria OpenAI: lá os modelos de raciocínio recusam
/// `temperature`/`top_p`, e o teto se chama `max_completion_tokens`.
pub fn e_openai_oficial(base: &str) -> bool {
    base.to_ascii_lowercase().contains("api.openai.com")
}

/// O corpo do `/chat/completions`.
pub fn corpo_openai(
    modelo: &str,
    pedido: &Pedido,
    params: &SamplingParams,
    oficial: bool,
    teto: usize,
) -> Value {
    let mut corpo = json!({
        "model": modelo,
        "messages": mensagens_openai(&pedido.mensagens),
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if !pedido.ferramentas.is_empty() {
        corpo["tools"] = Value::Array(
            pedido
                .ferramentas
                .iter()
                .map(|f| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": nome_da(f),
                            "description": descricao(f),
                            "parameters": esquema(f.get("parameters")),
                        },
                    })
                })
                .collect(),
        );
    }
    let m = modelo.to_ascii_lowercase();
    let raciocinio = oficial
        && (m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") || m.starts_with("gpt-5"));
    if oficial {
        corpo["max_completion_tokens"] = json!(teto);
    } else {
        corpo["max_tokens"] = json!(teto);
    }
    if !raciocinio {
        corpo["temperature"] = json!(params.temperature);
        if let Some(p) = params.top_p {
            corpo["top_p"] = json!(p);
        }
    }
    corpo
}

// ---------------------------------------------------------------------------
// Anthropic: /v1/messages
// ---------------------------------------------------------------------------

/// Os modelos que aceitam o `fallbacks: "default"` do servidor (beta
/// `server-side-fallback-2026-07-01`): quando o classificador de segurança
/// recusa, o próprio servidor refaz o pedido num modelo de reserva, em vez de a
/// conversa parar.
pub fn aceita_fallback(modelo: &str) -> bool {
    matches!(
        modelo,
        "claude-fable-5-2" | "claude-fable-5-1" | "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5"
    )
}

pub const BETA_FALLBACK: &str = "server-side-fallback-2026-07-01";

/// O `system` e as mensagens na forma Anthropic.
///
/// O `system` são as mensagens de sistema do começo. Uma de sistema no meio (o
/// resumo da conversa, por exemplo) vira texto do usuário marcado, porque a API
/// só tem um lugar para o sistema. Mensagens seguidas do mesmo papel são unidas
/// num bloco só, e os `tool_result` sempre abrem a mensagem do usuário que segue
/// a chamada — é a ordem que a API exige. A conversa sempre abre e fecha com o
/// usuário: a API não aceita começar pelo assistente, e os modelos atuais
/// recusam terminar nele (prefill).
pub fn mensagens_anthropic(mensagens: &[ChatMessage]) -> (String, Vec<Value>) {
    let mut sistema: Vec<&str> = Vec::new();
    let mut corpo: Vec<(String, Vec<Value>)> = Vec::new();
    let mut pendentes: VecDeque<String> = VecDeque::new();
    let mut n = 0usize;
    let mut abriu = false;

    fn empurrar(corpo: &mut Vec<(String, Vec<Value>)>, papel: &str, blocos: Vec<Value>) {
        if blocos.is_empty() {
            return;
        }
        match corpo.last_mut() {
            Some((ultimo, existentes)) if ultimo == papel => existentes.extend(blocos),
            _ => corpo.push((papel.to_string(), blocos)),
        }
    }
    fn texto(t: &str) -> Vec<Value> {
        if t.trim().is_empty() { Vec::new() } else { vec![json!({ "type": "text", "text": t })] }
    }
    let fechar = |corpo: &mut Vec<(String, Vec<Value>)>, pendentes: &mut VecDeque<String>| {
        let blocos: Vec<Value> = pendentes
            .drain(..)
            .map(|id| json!({ "type": "tool_result", "tool_use_id": id, "content": "" }))
            .collect();
        empurrar(corpo, "user", blocos);
    };

    for m in mensagens {
        if m.role == "system" && !abriu {
            if !m.content.trim().is_empty() {
                sistema.push(&m.content);
            }
            continue;
        }
        abriu = true;
        if m.role != "tool" {
            fechar(&mut corpo, &mut pendentes);
        }
        match m.role.as_str() {
            "tool" => match pendentes.pop_front() {
                Some(id) => empurrar(
                    &mut corpo,
                    "user",
                    vec![json!({
                        "type": "tool_result",
                        "tool_use_id": id,
                        "content": if m.content.is_empty() { "(vazio)" } else { m.content.as_str() },
                    })],
                ),
                None => empurrar(&mut corpo, "user", texto(&format!("{RESULTADO_SOLTO}\n{}", m.content))),
            },
            "assistant" => {
                let mut blocos = texto(&m.content);
                for c in m.tool_calls.as_deref().unwrap_or(&[]) {
                    n += 1;
                    let id = format!("toolu_{n}");
                    pendentes.push_back(id.clone());
                    blocos.push(json!({
                        "type": "tool_use",
                        "id": id,
                        "name": nome_seguro(&c.name),
                        "input": argumentos_objeto(&c.arguments),
                    }));
                }
                empurrar(&mut corpo, "assistant", blocos);
            }
            "system" => empurrar(&mut corpo, "user", texto(&format!("[sistema]\n{}", m.content))),
            _ => {
                let blocos = texto(&m.content);
                let blocos = if blocos.is_empty() { texto("(vazio)") } else { blocos };
                empurrar(&mut corpo, "user", blocos);
            }
        }
    }
    fechar(&mut corpo, &mut pendentes);
    if corpo.first().is_none_or(|(papel, _)| papel != "user") {
        corpo.insert(0, ("user".to_string(), texto("(início da conversa)")));
    }
    if corpo.last().is_some_and(|(papel, _)| papel == "assistant") {
        corpo.push(("user".to_string(), texto("Continue.")));
    }
    let mensagens = corpo
        .into_iter()
        .map(|(papel, blocos)| json!({ "role": papel, "content": blocos }))
        .collect();
    (sistema.join("\n\n"), mensagens)
}

/// O corpo do `/v1/messages`. Sem `temperature`/`top_p`: os modelos atuais da
/// Anthropic recusam qualquer valor de amostragem. O pensamento fica no padrão
/// do modelo (adaptativo nos atuais), e a profundidade dele é do servidor.
pub fn corpo_anthropic(modelo: &str, pedido: &Pedido, teto: usize) -> Value {
    let (sistema, mensagens) = mensagens_anthropic(&pedido.mensagens);
    let mut corpo = json!({
        "model": modelo,
        "max_tokens": teto,
        "messages": mensagens,
        "stream": true,
    });
    if !sistema.is_empty() {
        corpo["system"] = json!(sistema);
    }
    if !pedido.ferramentas.is_empty() {
        corpo["tools"] = Value::Array(
            pedido
                .ferramentas
                .iter()
                .map(|f| {
                    json!({
                        "name": nome_da(f),
                        "description": descricao(f),
                        "input_schema": esquema(f.get("parameters")),
                    })
                })
                .collect(),
        );
    }
    if aceita_fallback(modelo) {
        corpo["fallbacks"] = json!("default");
    }
    corpo
}

// ---------------------------------------------------------------------------
// A volta: o fluxo SSE
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Chamada {
    nome: String,
    argumentos: String,
}

/// O que o fluxo trouxe até aqui.
#[derive(Debug, Default)]
pub struct Acumulado {
    pub texto: String,
    chamadas: Vec<Chamada>,
    /// Índice do fluxo (o `index` da OpenAI ou o bloco da Anthropic) → posição
    /// em `chamadas`.
    indices: HashMap<u64, usize>,
    pub motivo: Option<StopReason>,
    pub uso: Option<Uso>,
    /// O serviço recusou responder (filtro de conteúdo / classificador).
    pub recusa: bool,
    /// O erro que o servidor mandou dentro do fluxo.
    pub erro: Option<String>,
    pub fim: bool,
}

/// O conteúdo de uma linha `data:` do SSE, se for uma.
pub fn dado_sse(linha: &str) -> Option<&str> {
    let linha = linha.trim_end_matches(['\r', '\n']);
    let resto = linha.strip_prefix("data:")?;
    Some(resto.strip_prefix(' ').unwrap_or(resto))
}

fn usize_em(v: &Value, ponteiro: &str) -> usize {
    v.pointer(ponteiro).and_then(Value::as_u64).unwrap_or(0) as usize
}

impl Acumulado {
    pub fn tem_chamadas(&self) -> bool {
        !self.chamadas.is_empty()
    }

    /// Absorve um evento da forma OpenAI. Devolve o texto novo, para a tela.
    pub fn openai(&mut self, dado: &str) -> Option<String> {
        if dado.trim() == "[DONE]" {
            self.fim = true;
            return None;
        }
        let ev: Value = serde_json::from_str(dado).ok()?;
        if let Some(erro) = ev.get("error") {
            self.erro = Some(
                erro.get("message").and_then(Value::as_str).map_or_else(|| erro.to_string(), str::to_string),
            );
            return None;
        }
        if let Some(u) = ev.get("usage").filter(|u| u.is_object()) {
            self.uso = Some(Uso {
                entrada: usize_em(u, "/prompt_tokens"),
                saida: usize_em(u, "/completion_tokens"),
                em_cache: usize_em(u, "/prompt_tokens_details/cached_tokens"),
            });
        }
        let escolha = ev.pointer("/choices/0")?;
        let mut novo = None;
        if let Some(delta) = escolha.get("delta").or_else(|| escolha.get("message")) {
            if let Some(t) = delta.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                self.texto.push_str(t);
                novo = Some(t.to_string());
            }
            if let Some(lista) = delta.get("tool_calls").and_then(Value::as_array) {
                for tc in lista {
                    let nome = tc.pointer("/function/name").and_then(Value::as_str).unwrap_or("");
                    let pedaco = match tc.pointer("/function/arguments") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Null) | None => String::new(),
                        Some(outro) => outro.to_string(),
                    };
                    let posicao = match tc.get("index").and_then(Value::as_u64) {
                        Some(i) => *self.indices.entry(i).or_insert_with(|| {
                            self.chamadas.push(Chamada::default());
                            self.chamadas.len() - 1
                        }),
                        // Sem índice (alguns compatíveis mandam a chamada inteira
                        // de uma vez): nome novo é chamada nova.
                        None if !nome.is_empty() || self.chamadas.is_empty() => {
                            self.chamadas.push(Chamada::default());
                            self.chamadas.len() - 1
                        }
                        None => self.chamadas.len() - 1,
                    };
                    let chamada = &mut self.chamadas[posicao];
                    if !nome.is_empty() {
                        chamada.nome.push_str(nome);
                    }
                    chamada.argumentos.push_str(&pedaco);
                }
            }
        }
        if let Some(f) = escolha.get("finish_reason").and_then(Value::as_str) {
            self.motivo = Some(match f {
                "length" => StopReason::MaxTokens,
                "content_filter" => {
                    self.recusa = true;
                    StopReason::Eos
                }
                _ => StopReason::Eos,
            });
        }
        novo
    }

    /// Absorve um evento da forma Anthropic. Devolve o texto novo, para a tela.
    pub fn anthropic(&mut self, dado: &str) -> Option<String> {
        let ev: Value = serde_json::from_str(dado).ok()?;
        match ev.get("type").and_then(Value::as_str)? {
            "message_start" => {
                let u = ev.pointer("/message/usage")?;
                let lida = usize_em(u, "/cache_read_input_tokens");
                let escrita = usize_em(u, "/cache_creation_input_tokens");
                self.uso = Some(Uso {
                    entrada: usize_em(u, "/input_tokens") + lida + escrita,
                    saida: usize_em(u, "/output_tokens"),
                    em_cache: lida,
                });
                None
            }
            "content_block_start" => {
                let bloco = ev.get("content_block")?;
                if bloco.get("type").and_then(Value::as_str) == Some("tool_use") {
                    let indice = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                    self.chamadas.push(Chamada {
                        nome: bloco.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                        argumentos: String::new(),
                    });
                    self.indices.insert(indice, self.chamadas.len() - 1);
                }
                None
            }
            "content_block_delta" => {
                let delta = ev.get("delta")?;
                match delta.get("type").and_then(Value::as_str)? {
                    "text_delta" => {
                        let t = delta.get("text").and_then(Value::as_str)?;
                        self.texto.push_str(t);
                        Some(t.to_string())
                    }
                    "input_json_delta" => {
                        let indice = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                        let posicao = *self.indices.get(&indice)?;
                        let parte = delta.get("partial_json").and_then(Value::as_str).unwrap_or("");
                        self.chamadas[posicao].argumentos.push_str(parte);
                        None
                    }
                    _ => None,
                }
            }
            "message_delta" => {
                if let Some(motivo) = ev.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.motivo = Some(match motivo {
                        "max_tokens" => StopReason::MaxTokens,
                        "refusal" => {
                            self.recusa = true;
                            StopReason::Eos
                        }
                        _ => StopReason::Eos,
                    });
                }
                if let Some(saida) = ev.pointer("/usage/output_tokens").and_then(Value::as_u64) {
                    let mut uso = self.uso.unwrap_or(Uso { entrada: 0, saida: 0, em_cache: 0 });
                    uso.saida = saida as usize;
                    self.uso = Some(uso);
                }
                None
            }
            "message_stop" => {
                self.fim = true;
                None
            }
            "error" => {
                self.erro = Some(
                    ev.pointer("/error/message")
                        .and_then(Value::as_str)
                        .unwrap_or("erro no fluxo")
                        .to_string(),
                );
                None
            }
            _ => None,
        }
    }

    /// O texto que o laço lê: a prosa, e cada chamada inteira na gramática da
    /// casa. Uma chamada com argumentos que não abrem (o teto de tokens cortou
    /// o JSON) fica de fora — rodar meio pedido é pior do que não rodar.
    pub fn texto_final(&self, de_volta: &HashMap<String, String>) -> String {
        let mut texto = self.texto.clone();
        for c in &self.chamadas {
            if c.nome.is_empty() {
                continue;
            }
            let argumentos = if c.argumentos.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str::<Value>(&c.argumentos) {
                    Ok(v) => argumentos_objeto(&v),
                    Err(_) => continue,
                }
            };
            let nome = de_volta.get(&c.nome).cloned().unwrap_or_else(|| c.nome.clone());
            if !texto.is_empty() && !texto.ends_with('\n') {
                texto.push('\n');
            }
            texto.push_str(&escrever_chamada(&nome, &argumentos));
        }
        texto
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::chat::{ChatTemplate, ToolCall, ToolSpec, parse_tool_calls};

    fn conversa() -> Vec<ChatMessage> {
        let mut chamou = ChatMessage::new("assistant", "Vou ler.");
        chamou.tool_calls = Some(vec![ToolCall {
            name: "computador__ler_arquivo".into(),
            arguments: json!({ "caminho": "E:\\a.txt" }),
        }]);
        vec![
            ChatMessage::new("system", "prompt"),
            ChatMessage::new("system", "pastas"),
            ChatMessage::new("user", "leia a.txt"),
            chamou,
            ChatMessage::new("tool", "conteúdo"),
            ChatMessage::new("assistant", "O arquivo diz: conteúdo."),
            ChatMessage::new("system", "resumo no meio"),
            ChatMessage::new("user", "obrigado"),
        ]
    }

    fn ferramenta() -> ToolSpec {
        ToolSpec {
            name: "computador__ler_arquivo".into(),
            description: "Lê um arquivo".into(),
            parameters: json!({ "type": "object", "properties": { "caminho": { "type": "string" } } }),
            alvo: Default::default(),
        }
    }

    /// O template da casa renderiza e `ler_prompt` lê de volta a mesma conversa,
    /// mesmo com texto acrescentado depois do JSON.
    #[test]
    fn o_template_json_vai_e_volta() {
        let template = ChatTemplate::from_string(TEMPLATE_JSON, "api").expect("compila");
        let texto = template.render(&conversa(), &[ferramenta()], false).expect("renderiza");
        let pedido = ler_prompt(&format!("{texto}<tool_call>\n")).expect("lê");
        assert_eq!(pedido.mensagens.len(), conversa().len());
        assert_eq!(pedido.mensagens[3].tool_calls.as_ref().unwrap()[0].name, "computador__ler_arquivo");
        assert_eq!(pedido.ferramentas[0]["name"], "computador__ler_arquivo");
        assert_eq!(pedido.ferramentas[0]["parameters"]["type"], "object");
    }

    /// O ChatML renderiza os turnos e as ferramentas, e a chamada do histórico
    /// volta escrita na gramática que o laço lê.
    #[test]
    fn o_chatml_renderiza_turnos_ferramentas_e_chamadas() {
        let template = ChatTemplate::from_string(TEMPLATE_CHATML, "chatml").expect("compila");
        let texto = template.render(&conversa(), &[ferramenta()], false).expect("renderiza");
        assert!(texto.starts_with("<|im_start|>system\nprompt\n\n# Ferramentas"), "{texto}");
        assert!(texto.contains("<|im_start|>user\nleia a.txt<|im_end|>\n"), "{texto}");
        assert!(texto.ends_with("<|im_start|>assistant\n"), "{texto}");
        let calls = parse_tool_calls(&texto, &["computador__ler_arquivo"]);
        assert!(
            calls.iter().any(|c| c.arguments == json!({ "caminho": "E:\\a.txt" })),
            "{texto}"
        );
        let sem_nada = template.render(&[ChatMessage::new("user", "oi")], &[], false).expect("renderiza");
        assert_eq!(sem_nada, "<|im_start|>user\noi<|im_end|>\n<|im_start|>assistant\n");
    }

    #[test]
    fn openai_liga_cada_resultado_a_sua_chamada() {
        let m = mensagens_openai(&conversa());
        assert_eq!(m[3]["tool_calls"][0]["id"], "call_1");
        assert_eq!(m[3]["tool_calls"][0]["function"]["arguments"], r#"{"caminho":"E:\\a.txt"}"#);
        assert_eq!(m[4]["role"], "tool");
        assert_eq!(m[4]["tool_call_id"], "call_1");
        assert_eq!(m[6]["role"], "system");
    }

    #[test]
    fn openai_fecha_chamada_sem_resultado_e_solta_resultado_sem_chamada() {
        let mut chamou = ChatMessage::new("assistant", "");
        chamou.tool_calls = Some(vec![ToolCall { name: "a.b".into(), arguments: json!("x") }]);
        let m = mensagens_openai(&[
            ChatMessage::new("user", "oi"),
            chamou,
            ChatMessage::new("user", "e aí"),
            ChatMessage::new("tool", "órfão"),
        ]);
        assert_eq!(m[1]["content"], Value::Null);
        assert_eq!(m[1]["tool_calls"][0]["function"]["name"], "a_b");
        assert_eq!(m[1]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(m[2]["role"], "tool", "a chamada aberta ganha resultado vazio");
        assert_eq!(m[3]["role"], "user");
        assert_eq!(m[4]["role"], "user");
        assert!(m[4]["content"].as_str().unwrap().contains("órfão"));
    }

    #[test]
    fn anthropic_separa_o_sistema_e_alterna_os_papeis() {
        let (sistema, m) = mensagens_anthropic(&conversa());
        assert_eq!(sistema, "prompt\n\npastas");
        let papeis: Vec<&str> = m.iter().map(|x| x["role"].as_str().unwrap()).collect();
        assert_eq!(papeis, ["user", "assistant", "user", "assistant", "user"]);
        assert_eq!(m[1]["content"][1]["type"], "tool_use");
        assert_eq!(m[1]["content"][1]["id"], "toolu_1");
        assert_eq!(m[2]["content"][0]["type"], "tool_result");
        assert_eq!(m[2]["content"][0]["tool_use_id"], "toolu_1");
        // O resumo do meio e o pedido seguinte entram juntos na última do usuário.
        assert!(m[4]["content"][0]["text"].as_str().unwrap().contains("resumo no meio"));
        assert_eq!(m[4]["content"][1]["text"], "obrigado");
    }

    #[test]
    fn anthropic_nunca_abre_nem_fecha_no_assistente() {
        let (_, m) = mensagens_anthropic(&[ChatMessage::new("assistant", "olá")]);
        let papeis: Vec<&str> = m.iter().map(|x| x["role"].as_str().unwrap()).collect();
        assert_eq!(papeis, ["user", "assistant", "user"]);
    }

    #[test]
    fn corpo_anthropic_sem_amostragem_e_com_reserva_nos_modelos_que_aceitam() {
        let pedido = Pedido { mensagens: conversa(), ferramentas: vec![serde_json::to_value(ferramenta()).unwrap()] };
        let c = corpo_anthropic("claude-opus-5-5", &pedido, 16000);
        assert!(c.get("temperature").is_none());
        assert_eq!(c["fallbacks"], "default");
        assert_eq!(c["tools"][0]["input_schema"]["type"], "object");
        assert!(corpo_anthropic("claude-haiku-4-5", &pedido, 16000).get("fallbacks").is_none());
    }

    #[test]
    fn corpo_openai_respeita_o_modelo_de_raciocinio_da_openai() {
        let pedido = Pedido { mensagens: conversa(), ferramentas: Vec::new() };
        let params = SamplingParams::default();
        let r = corpo_openai("gpt-5", &pedido, &params, true, 9000);
        assert!(r.get("temperature").is_none());
        assert_eq!(r["max_completion_tokens"], 9000);
        let g = corpo_openai("gemini-2.5-flash", &pedido, &params, false, 9000);
        assert_eq!(g["max_tokens"], 9000);
        assert!(g.get("temperature").is_some());
        assert!(g.get("tools").is_none(), "sem ferramenta, sem campo vazio");
    }

    /// O fluxo da OpenAI com texto, uma chamada partida em pedaços e a conta —
    /// e o texto final é lido pelo laço como a mesma chamada.
    #[test]
    fn o_fluxo_openai_vira_texto_que_o_laco_le() {
        let mut a = Acumulado::default();
        for linha in [
            r#"data: {"choices":[{"delta":{"content":"Vou ler."}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"computador__ler_arquivo","arguments":""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"caminho\":"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"E:\\\\a.txt\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":30,"prompt_tokens_details":{"cached_tokens":100}}}"#,
            "data: [DONE]",
        ] {
            a.openai(dado_sse(linha).unwrap());
        }
        assert!(a.fim);
        assert_eq!(a.uso, Some(Uso { entrada: 120, saida: 30, em_cache: 100 }));
        let texto = a.texto_final(&nomes_de_volta(&[json!({ "name": "computador__ler_arquivo" })]));
        let calls = parse_tool_calls(&texto, &["computador__ler_arquivo"]);
        assert_eq!(calls.len(), 1, "{texto}");
        assert_eq!(calls[0].arguments, json!({ "caminho": "E:\\a.txt" }));
        assert!(texto.starts_with("Vou ler."));
    }

    #[test]
    fn o_fluxo_anthropic_vira_texto_que_o_laco_le() {
        let mut a = Acumulado::default();
        for dado in [
            r#"{"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":90,"output_tokens":1}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Lendo."}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_x","name":"srv_run","input":{}}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"n\": 3"}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"}"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":40}}"#,
            r#"{"type":"message_stop"}"#,
        ] {
            a.anthropic(dado);
        }
        assert!(a.fim);
        assert_eq!(a.uso, Some(Uso { entrada: 100, saida: 40, em_cache: 90 }));
        let de_volta = nomes_de_volta(&[json!({ "name": "srv.run" })]);
        let texto = a.texto_final(&de_volta);
        let calls = parse_tool_calls(&texto, &["srv.run"]);
        assert_eq!(calls.len(), 1, "{texto}");
        assert_eq!(calls[0].arguments, json!({ "n": 3 }));
    }

    #[test]
    fn recusa_e_corte_sao_ditos() {
        let mut a = Acumulado::default();
        a.anthropic(r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#);
        assert!(a.recusa);
        let mut b = Acumulado::default();
        b.openai(r#"{"choices":[{"delta":{"content":"x"},"finish_reason":"length"}]}"#);
        assert_eq!(b.motivo, Some(StopReason::MaxTokens));
        let mut c = Acumulado::default();
        c.openai(r#"{"error":{"message":"chave inválida"}}"#);
        assert_eq!(c.erro.as_deref(), Some("chave inválida"));
    }

    #[test]
    fn chamada_com_json_cortado_nao_roda() {
        let mut a = Acumulado::default();
        a.openai(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"x","arguments":"{\"a\":"}}]},"finish_reason":"length"}]}"#);
        assert!(a.texto_final(&HashMap::new()).is_empty());
    }
}
