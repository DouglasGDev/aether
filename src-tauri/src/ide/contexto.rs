//! O que a IDE mostra agora, dito ao assistente.
//!
//! Sem isto a conversa e o editor são duas janelas lado a lado que não se
//! conhecem: «explica esta função» chega ao modelo sem arquivo, sem linha e sem
//! trecho, e ele chuta. O bloco é estado vivo do pedido — vai colado no último
//! pedido, como a memória, e nunca entra no histórico gravado.

use serde::Deserialize;

use crate::ai::segredo;
use crate::idiomas::tr;
use crate::local::pastas::Pastas;

/// Caracteres da seleção que entram no prompt. Uma seleção do arquivo inteiro
/// num gerado de dez mil linhas não pode empurrar a conversa para fora da
/// janela: o que passa disto o modelo lê com `ler_arquivo`, que tem depósito.
const TETO_SELECAO: usize = 6_000;

/// Abas citadas além da ativa. É o mapa do que a pessoa tem na frente, não uma
/// listagem do projeto.
const TETO_ABAS: usize = 12;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contexto {
    pub arquivo: String,
    pub linha: u32,
    pub coluna: u32,
    #[serde(default)]
    pub selecao: Option<Selecao>,
    #[serde(default)]
    pub abertas: Vec<String>,
    /// A aba tem texto que o disco ainda não tem.
    #[serde(default)]
    pub sujo: bool,
}

/// As linhas são as do editor, contadas de 1.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selecao {
    pub de: u32,
    pub ate: u32,
    pub texto: String,
}

/// O bloco do prompt, ou `None` quando o arquivo ativo não está numa pasta
/// liberada. É a mesma regra do bloco de pastas: apontar ao modelo um arquivo
/// que a contenção vai recusar é mandá-lo bater na parede.
pub fn bloco(contexto: &Contexto, pastas: &Pastas) -> Option<String> {
    let arquivo = pastas.resolver(&contexto.arquivo).ok().filter(|p| p.is_file())?;
    let mut bloco = tr(
        "conversa.ideAberta",
        &[
            ("arquivo", &arquivo.display().to_string()),
            ("linha", &contexto.linha.max(1).to_string()),
            ("coluna", &contexto.coluna.max(1).to_string()),
        ],
    );

    let abertas: Vec<String> = contexto
        .abertas
        .iter()
        .filter_map(|c| pastas.resolver(c).ok())
        .filter(|c| *c != arquivo)
        .take(TETO_ABAS)
        .map(|c| c.display().to_string())
        .collect();
    if !abertas.is_empty() {
        bloco.push(' ');
        bloco.push_str(&tr("conversa.ideAbas", &[("lista", &abertas.join(", "))]));
    }
    // `ler_arquivo` lê o disco: sem este aviso o modelo responderia sobre a
    // versão de antes do que a pessoa acabou de digitar, e editaria por cima.
    if contexto.sujo {
        bloco.push(' ');
        bloco.push_str(&tr("conversa.ideSujo", &[]));
    }

    if let Some(selecao) = contexto.selecao.as_ref().filter(|s| !s.texto.trim().is_empty()) {
        let de = selecao.de.min(selecao.ate).max(1);
        let ate = selecao.de.max(selecao.ate).max(1);
        // Um `.env` selecionado iria a um provedor remoto sem a pessoa ter
        // digitado nada: a rubrica é a mesma de qualquer texto que sai daqui.
        let limpo = segredo::redigir(&selecao.texto);
        let total = limpo.chars().count();
        let corpo: String = limpo.chars().take(TETO_SELECAO).collect();
        let cerca = cerca_para(&corpo);
        let linguagem = super::linguagem(&arquivo);
        bloco.push_str("\n\n");
        bloco.push_str(&tr(
            "conversa.ideSelecao",
            &[("de", &de.to_string()), ("ate", &ate.to_string())],
        ));
        bloco.push_str(&format!("\n{cerca}{linguagem}\n{corpo}\n{cerca}"));
        if total > TETO_SELECAO {
            bloco.push('\n');
            bloco.push_str(&tr(
                "conversa.ideSelecaoCortada",
                &[("mostrados", &TETO_SELECAO.to_string()), ("total", &total.to_string())],
            ));
        }
    }
    Some(bloco)
}

/// Uma cerca mais comprida que qualquer corrida de crases do trecho: um
/// markdown selecionado fecharia a cerca de três no meio e o resto do bloco
/// viraria texto solto.
fn cerca_para(texto: &str) -> String {
    let maior = texto.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(maior.max(2) + 1)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn cenario(nome: &str) -> (std::path::PathBuf, Pastas) {
        let raiz =
            std::env::temp_dir().join(format!("aether-contexto-{nome}-{}", super::super::agora_ms()));
        std::fs::create_dir_all(raiz.join("src")).unwrap();
        std::fs::write(raiz.join("src").join("lib.rs"), "fn main() {}\n").unwrap();
        std::fs::write(raiz.join("src").join("util.rs"), "pub fn x() {}\n").unwrap();
        let mut pastas = Pastas::default();
        pastas.conceder(&raiz.display().to_string()).unwrap();
        let raiz = pastas.raizes[0].clone();
        (raiz, pastas)
    }

    fn contexto(arquivo: &std::path::Path) -> Contexto {
        Contexto {
            arquivo: arquivo.display().to_string(),
            linha: 12,
            coluna: 5,
            selecao: None,
            abertas: Vec::new(),
            sujo: false,
        }
    }

    #[test]
    fn a_aba_suja_avisa_que_o_disco_esta_atras() {
        let (raiz, pastas) = cenario("sujo");
        let lib = raiz.join("src").join("lib.rs");
        let aviso = tr("conversa.ideSujo", &[]);
        let mut ctx = contexto(&lib);
        assert!(!bloco(&ctx, &pastas).unwrap().contains(&aviso));
        ctx.sujo = true;
        assert!(bloco(&ctx, &pastas).unwrap().contains(&aviso));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_bloco_diz_o_arquivo_a_linha_e_as_outras_abas() {
        let (raiz, pastas) = cenario("abas");
        let lib = raiz.join("src").join("lib.rs");
        let util = raiz.join("src").join("util.rs");
        let mut ctx = contexto(&lib);
        ctx.abertas = vec![lib.display().to_string(), util.display().to_string()];
        let bloco = bloco(&ctx, &pastas).expect("o arquivo está numa pasta liberada");
        let cabeca = tr(
            "conversa.ideAberta",
            &[("arquivo", &lib.display().to_string()), ("linha", "12"), ("coluna", "5")],
        );
        assert!(bloco.starts_with(&cabeca), "{bloco}");
        assert!(bloco.contains(&util.display().to_string()), "{bloco}");
        assert_eq!(
            bloco.matches(&lib.display().to_string()).count(),
            1,
            "a aba ativa não se repete na lista das outras: {bloco}"
        );
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn arquivo_fora_das_pastas_nao_entra_no_prompt() {
        let (raiz, pastas) = cenario("fora");
        let fora = std::env::temp_dir().join(format!("aether-contexto-alheio-{}", super::super::agora_ms()));
        std::fs::write(&fora, "segredo de outro lugar").unwrap();
        assert!(bloco(&contexto(&fora), &pastas).is_none());
        std::fs::remove_file(&fora).ok();
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_selecao_entra_rubricada_cercada_e_com_teto() {
        let (raiz, pastas) = cenario("selecao");
        let lib = raiz.join("src").join("lib.rs");
        let mut ctx = contexto(&lib);
        let chave = format!("sk-{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6");
        let longo = "§".repeat(TETO_SELECAO + 50);
        ctx.selecao = Some(Selecao {
            de: 9,
            ate: 3,
            texto: format!("let chave = \"{chave}\";\n```\n{longo}"),
        });
        let bloco = bloco(&ctx, &pastas).unwrap();
        assert!(!bloco.contains(&chave), "a chave passou crua: {bloco}");
        assert!(bloco.contains("````rs\n"), "a cerca não venceu a crase do trecho: {bloco}");
        let corpo = bloco.matches('§').count();
        assert!(corpo < TETO_SELECAO, "o teto não cortou: {corpo}");
        assert!(bloco.contains(&TETO_SELECAO.to_string()), "o corte não foi dito: {bloco}");
        let linhas = tr("conversa.ideSelecao", &[("de", "3"), ("ate", "9")]);
        assert!(bloco.contains(&linhas), "as linhas saíram fora de ordem: {bloco}");
        std::fs::remove_dir_all(&raiz).ok();
    }
}
