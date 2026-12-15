//! Editar com o assistente dentro do editor: a pessoa marca um trecho, diz o que
//! quer, e o motor devolve o trecho reescrito. Quem decide o que entra no arquivo é
//! a revisão bloco a bloco na tela — daqui sai só a proposta.
//!
//! Vai direto no motor local, mesmo com a rota do `opencode` escolhida: reescrever
//! um trecho é um pedido curto e sem ferramentas, e o laço de agente de fora custaria
//! dezenas de segundos para devolver o mesmo bloco de código.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::sync::atomic::AtomicBool;

use crate::ai::chat::{ChatMessage, ChatTemplate};
use crate::ai::engine::{Gerador, Prompt, SamplingParams, StopReason};
use crate::ai::session::TURN_MARKER;
use crate::idiomas::tr;

/// Linhas de contexto que vão ao modelo antes e depois do trecho, cada lado. É o
/// que ele precisa para acertar recuo, nomes e estilo sem ler o arquivo inteiro.
const CONTEXTO_EM_CARACTERES: usize = 3_000;

/// Teto de tokens da resposta. O `max_tokens` das Escalas é de conversa (900 hoje):
/// reescrever cem linhas passa disso, e cortar no meio devolveria código quebrado.
const TETO_DA_RESPOSTA: usize = 4_096;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoDeEdicao {
    pub caminho: String,
    pub linguagem: String,
    pub instrucao: String,
    /// O trecho marcado. Vazio é «escreva aqui»: o cursor sem seleção.
    pub trecho: String,
    /// O texto do arquivo antes e depois do trecho, como está na janela.
    pub antes: String,
    pub depois: String,
}

/// As duas mensagens do pedido. O contexto é cortado na ponta que encosta no trecho:
/// o que está colado nele é o que mais importa.
pub fn mensagens(pedido: &PedidoDeEdicao) -> Vec<ChatMessage> {
    let antes = cauda(&pedido.antes, CONTEXTO_EM_CARACTERES);
    let depois: String = pedido.depois.chars().take(CONTEXTO_EM_CARACTERES).collect();
    let linguagem = pedido.linguagem.trim();
    let usuario = tr(
        "conversa.ideEditarPedido",
        &[
            ("caminho", &pedido.caminho),
            ("instrucao", pedido.instrucao.trim()),
            ("antes", &antes),
            ("trecho", &pedido.trecho),
            ("depois", &depois),
            ("linguagem", linguagem),
        ],
    );
    vec![
        ChatMessage::new("system", tr("conversa.ideEditarSistema", &[])),
        ChatMessage::new("user", usuario),
    ]
}

fn cauda(texto: &str, teto: usize) -> String {
    let total = texto.chars().count();
    texto.chars().skip(total.saturating_sub(teto)).collect()
}

/// O código da resposta: o primeiro bloco cercado, ou o texto inteiro quando o
/// modelo não cercou. A quebra de linha final segue a do trecho original — sem isso
/// toda proposta acrescentaria ou comeria uma linha no ponto de emenda.
pub fn extrair(resposta: &str, original: &str) -> Result<String> {
    let resposta = match resposta.find(TURN_MARKER) {
        Some(i) => &resposta[..i],
        None => resposta,
    };
    let corpo = match bloco_cercado(resposta) {
        Some(bloco) => bloco,
        None => resposta.trim().to_string(),
    };
    if corpo.trim().is_empty() {
        bail!(tr("erros.ideEdicaoVazia", &[]));
    }
    let corpo = corpo.trim_end_matches(['\n', '\r']).to_string();
    Ok(if original.ends_with('\n') { format!("{corpo}\n") } else { corpo })
}

/// O conteúdo do primeiro bloco ``` … ```, sem a linha da cerca nem a etiqueta de
/// linguagem. Uma cerca aberta e nunca fechada vale até o fim — é o modelo cortado
/// pelo teto, e o que veio ainda é o código dele.
fn bloco_cercado(texto: &str) -> Option<String> {
    let inicio = texto.find("```")?;
    let depois_da_cerca = &texto[inicio..];
    let quebra = depois_da_cerca.find('\n')?;
    let crases = depois_da_cerca.chars().take_while(|c| *c == '`').count();
    let fecho = "`".repeat(crases);
    let corpo = &depois_da_cerca[quebra + 1..];
    let fim = corpo
        .match_indices(&fecho)
        .find(|(i, _)| *i == 0 || corpo[..*i].ends_with('\n'))
        .map(|(i, _)| i)
        .unwrap_or(corpo.len());
    Some(corpo[..fim].to_string())
}

/// Roda o pedido no gerador e devolve o trecho proposto.
pub fn editar(
    gerador: &mut dyn Gerador,
    template: &ChatTemplate,
    params: &SamplingParams,
    pedido: &PedidoDeEdicao,
    cancel: &AtomicBool,
) -> Result<String> {
    if pedido.instrucao.trim().is_empty() {
        bail!(tr("erros.ideEdicaoSemInstrucao", &[]));
    }
    let texto = template
        .render(&mensagens(pedido), &[], false)
        .context(tr("erros.renderizarConversa", &[]))?;
    let ids = gerador.codificar(&texto)?;
    let sobra = gerador.janela().saturating_sub(ids.len());
    if sobra < 64 {
        bail!(tr("erros.ideEdicaoGrande", &[]));
    }
    let amostra = SamplingParams { max_tokens: TETO_DA_RESPOSTA.min(sobra), ..params.clone() };
    let mut paradas = gerador.paradas();
    if !paradas.iter().any(|p| p == TURN_MARKER) {
        paradas.push(TURN_MARKER.to_string());
    }
    let feito = gerador.gerar(&Prompt { texto, ids }, &amostra, &paradas, cancel, &mut |_| {})?;
    if feito.stop == StopReason::Cancelled {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    extrair(&feito.text, &pedido.trecho)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_codigo_sai_da_cerca_e_respeita_a_quebra_final_do_original() {
        let resposta = "Aqui está:\n```rust\nfn soma(a: i32) -> i32 {\n    a + 1\n}\n```\nPronto.";
        assert_eq!(
            extrair(resposta, "fn velha() {}\n").unwrap(),
            "fn soma(a: i32) -> i32 {\n    a + 1\n}\n"
        );
        assert_eq!(extrair(resposta, "fn velha() {}").unwrap(), "fn soma(a: i32) -> i32 {\n    a + 1\n}");
    }

    #[test]
    fn sem_cerca_vale_o_texto_e_cerca_aberta_vale_ate_o_fim() {
        assert_eq!(extrair("  x = 1\n", "y = 2").unwrap(), "x = 1");
        assert_eq!(extrair("```py\nx = 1\ny = 2", "").unwrap(), "x = 1\ny = 2");
        // Uma crase dentro do código não fecha a cerca: só a que abre linha.
        assert_eq!(extrair("```js\nconst s = `a`;\n```", "").unwrap(), "const s = `a`;");
        assert!(extrair("```\n```", "x").is_err(), "proposta vazia não é proposta");
    }

    #[test]
    fn o_marcador_de_turno_corta_a_resposta() {
        let resposta = format!("```\nnovo\n```{TURN_MARKER}lixo do outro lado");
        assert_eq!(extrair(&resposta, "").unwrap(), "novo");
    }

    struct GeradorFalso {
        resposta: String,
        pedidos: Vec<(String, usize, Vec<String>)>,
    }

    impl Gerador for GeradorFalso {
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
            params: &SamplingParams,
            paradas: &[String],
            _cancel: &AtomicBool,
            _emit: &mut dyn FnMut(crate::ai::engine::Emission),
        ) -> Result<crate::ai::engine::Generation> {
            self.pedidos.push((prompt.texto.clone(), params.max_tokens, paradas.to_vec()));
            Ok(crate::ai::engine::Generation {
                text: self.resposta.clone(),
                prompt_tokens: prompt.ids.len(),
                reused_tokens: 0,
                recorte_recusado: false,
                generated_tokens: 1,
                prompt_ms: 0,
                decode_ms: 0,
                stop: StopReason::Eos,
            })
        }
    }

    fn pedido(instrucao: &str) -> PedidoDeEdicao {
        PedidoDeEdicao {
            caminho: "src/lib.rs".into(),
            linguagem: "rs".into(),
            instrucao: instrucao.into(),
            trecho: "fn velha() {}\n".into(),
            antes: String::new(),
            depois: String::new(),
        }
    }

    #[test]
    fn a_edicao_passa_pelo_motor_com_teto_proprio_e_devolve_o_trecho() {
        let template = ChatTemplate::from_string(
            "{% for m in messages %}<{{ m.role }}>{{ m.content }}{% endfor %}",
            "teste",
        )
        .unwrap();
        let mut gerador = GeradorFalso { resposta: "```rust\nfn nova() {}\n```".into(), pedidos: Vec::new() };
        // As Escalas de conversa pedem 900: reescrever um trecho não pode herdar isso.
        let params = SamplingParams { max_tokens: 900, ..SamplingParams::default() };
        let saida = editar(&mut gerador, &template, &params, &pedido("renomeie"), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(saida, "fn nova() {}\n");
        let (texto, teto, paradas) = &gerador.pedidos[0];
        assert!(texto.contains("fn velha() {}") && texto.contains("renomeie"), "{texto}");
        assert_eq!(*teto, TETO_DA_RESPOSTA);
        assert!(paradas.iter().any(|p| p == TURN_MARKER));

        let sem = editar(&mut gerador, &template, &params, &pedido("   "), &AtomicBool::new(false));
        assert!(sem.is_err(), "pedido sem instrução foi ao motor");
        assert_eq!(gerador.pedidos.len(), 1);
    }

    #[test]
    fn o_pedido_leva_o_trecho_e_so_o_contexto_colado_nele() {
        let longe = "§".repeat(CONTEXTO_EM_CARACTERES);
        let pedido = PedidoDeEdicao {
            caminho: "src/lib.rs".into(),
            linguagem: "rs".into(),
            instrucao: "  troque por soma  ".into(),
            trecho: "TRECHO".into(),
            antes: format!("{longe}PERTO-ANTES"),
            depois: format!("PERTO-DEPOIS{longe}"),
        };
        let m = mensagens(&pedido);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].role, "system");
        let u = &m[1].content;
        assert!(u.contains("TRECHO") && u.contains("troque por soma"), "{u}");
        assert!(u.contains("PERTO-ANTES") && u.contains("PERTO-DEPOIS"), "o contexto colado sumiu");
        assert!(u.matches('§').count() < 2 * CONTEXTO_EM_CARACTERES, "o contexto não foi cortado");
    }
}
