//! O Aether não altera o projeto de onde ele mesmo roda.
//!
//! A raiz protegida é descoberta, não declarada: em desenvolvimento o binário
//! mora em `src-tauri/target/debug`, e o primeiro ancestral dele que tem um
//! `src-tauri/Cargo.toml` é o checkout. Numa instalação de pacote esse ancestral
//! não existe — `raiz()` devolve `None` e a guarda se desliga sozinha, em vez de
//! recusar uma pasta qualquer cujo nome se pareça com o de um projeto.
//!
//! A guarda é dupla, e as duas foram precisadas pela mesma janela: um dia ela
//! abriu no checkout do próprio Aether, cheia de abas que não editam nada.
//!
//! - Escrita no próprio fonte está fechada: o aplicativo vivo não reescreve o
//!   código que está executando agora — pela IDE ou pela mão do agente, a recusa
//!   é a mesma e a aba chega marcada como somente-leitura.
//! - O próprio fonte não é raiz de projeto. A IDE recusa abrir o checkout e o
//!   estado salvo que apontava para ele é podado na partida (`ide::podar_proprio`),
//!   porque a raiz da IDE é a pasta da conversa que está na tela.
//!
//! Ler o fonte continua livre: as ferramentas de arquivo, a busca e a memória não
//! pedem projeto aberto.

use crate::idiomas::tr;
use anyhow::{Result, bail};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::pastas::sem_verbatim;

/// O arquivo que só existe na raiz de um checkout deste repositório.
const MARCO: &str = "src-tauri/Cargo.toml";

/// Quantos pais o executável pode subir atrás do marco. Um `cargo tauri dev`
/// fica a três níveis da raiz; o teto existe para uma caminhada que subisse até
/// a unidade inteira e achasse o `Cargo.toml` de outra pessoa no caminho.
const TETO_DE_ANCESTRIS: usize = 6;

/// A raiz do checkout a partir de um caminho de executável. Função de forma:
/// consulta o disco pelo marco, mas não conhece o processo.
pub(crate) fn raiz_do_checkout(exe: &Path) -> Option<PathBuf> {
    let mut atual = exe.parent()?;
    for _ in 0..TETO_DE_ANCESTRIS {
        if atual.join(MARCO).is_file() {
            return Some(atual.to_path_buf());
        }
        atual = atual.parent()?;
    }
    None
}

/// A raiz protegida deste processo, calculada uma vez. O executável não troca
/// de lugar com a janela aberta, e cada escrita refazer a caminhada do disco por
/// nada custaria um `stat` por arquivo gravado.
pub fn raiz() -> Option<&'static Path> {
    static RAIZ: OnceLock<Option<PathBuf>> = OnceLock::new();
    RAIZ.get_or_init(|| {
        let exe = sem_verbatim(std::env::current_exe().ok()?);
        let achada = raiz_do_checkout(&exe)?;
        // Canônica pelo mesmo motivo de `Pastas::resolver`: é sobre o caminho
        // real que a contenção compara, não sobre o texto que alguém digitou.
        Some(std::fs::canonicalize(&achada).map(sem_verbatim).unwrap_or(achada))
    })
    .as_deref()
}

/// Contenção por componente, e não por prefixo de texto: `C:\Aether AI 2`
/// começa com as mesmas letras de `C:\Aether AI` e não está dentro dele. No
/// Windows a comparação não distingue maiúscula, porque é assim que o disco
/// trata o nome — `c:\aether ai` é o mesmo checkout.
///
/// `pub(crate)` porque a IDE aplica a mesma comparação contra uma raiz que não é
/// a deste processo: uma segunda leitura de "está dentro" feita à mão seria um
/// segundo veredito sobre o mesmo caminho.
pub(crate) fn contida(raiz: &Path, alvo: &Path) -> bool {
    let raiz = tracos(raiz);
    let alvo = tracos(alvo);
    raiz.len() <= alvo.len() && raiz.iter().zip(alvo.iter()).all(|(a, b)| mesmo_nome(a, b))
}

fn mesmo_nome(a: &OsStr, b: &OsStr) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn tracos(caminho: &Path) -> Vec<OsString> {
    caminho.components().map(|c| c.as_os_str().to_os_string()).collect()
}

/// O alvo cai dentro do próprio projeto?
pub fn dentro(alvo: &Path) -> bool {
    raiz().is_some_and(|raiz| contida(raiz, alvo))
}

/// A recusa, pela boca da casa. `Ok` é o caminho livre: fora do checkout, ou
/// num pacote instalado, onde não há checkout algum.
pub fn recusar(alvo: &Path) -> Result<()> {
    if dentro(alvo) {
        bail!(tr("erros.raizDoAplicativo", &[("caminho", &alvo.display().to_string())]));
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::ide::agora_ms;

    /// Um checkout de verdade em pasta temporária: o marco é um arquivo que
    /// existe, não um caminho inventado que a função teria de aceitar por fé.
    fn checkout(nome: &str) -> PathBuf {
        let raiz = std::env::temp_dir().join(format!("aether-proprio-{nome}-{}", agora_ms()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(raiz.join("src-tauri/target/debug")).unwrap();
        std::fs::write(raiz.join("src-tauri/Cargo.toml"), "[package]\nname = \"aether\"\n").unwrap();
        std::fs::canonicalize(&raiz).map(sem_verbatim).unwrap()
    }

    fn apagar(raiz: &Path) {
        std::fs::remove_dir_all(raiz).ok();
    }

    #[test]
    fn a_raiz_e_o_ancestral_do_executavel_que_tem_o_marco() {
        let repo = checkout("achada");
        let exe = repo.join("src-tauri/target/debug/aether.exe");
        assert_eq!(raiz_do_checkout(&exe), Some(repo.clone()));
        // o `Cargo.toml` do crate interno não é o marco: a busca sobe até a raiz
        assert!(!raiz_do_checkout(&exe).unwrap().ends_with("src-tauri"));
        apagar(&repo);
    }

    #[test]
    fn um_executavel_sem_checkout_acima_devolve_nada() {
        let solto = std::env::temp_dir().join(format!("aether-proprio-solto-{}", agora_ms()));
        assert_eq!(raiz_do_checkout(&solto.join("aether.exe")), None);
    }

    #[test]
    fn a_contencao_e_por_componente_e_nao_por_texto() {
        let repo = checkout("contencao");
        assert!(contida(&repo, &repo.join("src/lib.rs")));
        assert!(contida(&repo, &repo));
        // irmã que começa com as mesmas letras do nome não está dentro
        let irma = std::env::temp_dir().join(format!("{}-2", repo.file_name().unwrap().to_string_lossy()));
        assert!(!contida(&repo, &irma.join("src/lib.rs")));
        apagar(&repo);
    }

    #[cfg(windows)]
    #[test]
    fn o_nome_do_caminho_nao_distingue_caixa_no_windows() {
        let repo = checkout("caixa");
        let torto = PathBuf::from(repo.to_string_lossy().to_lowercase());
        assert!(contida(&torto, &repo.join("src/main.rs")));
        apagar(&repo);
    }

    #[test]
    fn recusar_deixa_passar_o_que_nao_e_o_proprio_projeto() {
        let fora = std::env::temp_dir().join(format!("aether-proprio-nota-{}", agora_ms()));
        assert!(recusar(&fora).is_ok(), "o temporário nunca é o checkout");
    }

    #[test]
    fn a_raiz_vem_do_executavel_e_nao_da_pasta_onde_o_comando_rodou() {
        // É o executável que diz de qual projeto o aplicativo roda. Pela pasta
        // atual, um `cargo test` dentro de `src-tauri` procuraria um checkout
        // inexistente e um `cd` de quem chama mudaria a política.
        let exe = sem_verbatim(std::env::current_exe().expect("o processo sabe seu caminho"));
        let esperada =
            raiz_do_checkout(&exe).and_then(|r| std::fs::canonicalize(r).ok()).map(sem_verbatim);
        assert_eq!(raiz().map(|r| r.to_path_buf()), esperada);
    }
}
