use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Serialize)]
struct AjustesBiblioteca {
    raiz: PathBuf,
}

pub fn carregar(caminho: &Path, padrao: &Path) -> anyhow::Result<PathBuf> {
    if !caminho.exists() {
        return Ok(padrao.to_path_buf());
    }
    let texto = std::fs::read_to_string(caminho)
        .with_context(|| format!("Não foi possível ler {}", caminho.display()))?;
    let ajustes: AjustesBiblioteca = serde_json::from_str(&texto)
        .with_context(|| format!("Configuração inválida em {}", caminho.display()))?;
    if !ajustes.raiz.is_absolute() {
        bail!("A pasta da biblioteca precisa ser um caminho absoluto");
    }
    Ok(ajustes.raiz)
}

pub fn salvar(caminho: &Path, raiz: &Path) -> anyhow::Result<()> {
    if !raiz.is_absolute() {
        bail!("A pasta da biblioteca precisa ser um caminho absoluto");
    }
    if !raiz.is_dir() {
        bail!("A pasta selecionada não existe ou não é uma pasta");
    }
    let ajustes = AjustesBiblioteca {
        raiz: raiz
            .canonicalize()
            .with_context(|| format!("Não foi possível resolver {}", raiz.display()))?,
    };
    if let Some(pai) = caminho.parent() {
        std::fs::create_dir_all(pai)
            .with_context(|| format!("Não foi possível criar {}", pai.display()))?;
    }
    let texto = serde_json::to_string_pretty(&ajustes)?;
    let temporario = caminho.with_extension("json.part");
    std::fs::write(&temporario, texto)
        .with_context(|| format!("Não foi possível gravar {}", temporario.display()))?;
    std::fs::rename(&temporario, caminho)
        .with_context(|| format!("Não foi possível finalizar {}", caminho.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caminho_nao_configurado_preserva_a_pasta_padrao() {
        let config = std::env::temp_dir().join(format!(
            "aether-model-library-missing-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&config);
        let padrao = PathBuf::from("C:\\Aether\\models");
        assert_eq!(carregar(&config, &padrao).unwrap(), padrao);
    }

    #[test]
    fn seleciona_uma_pasta_existente_sem_mover_seu_conteudo() {
        let raiz =
            std::env::temp_dir().join(format!("aether-model-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).unwrap();
        let modelo = raiz.join("modelo.gguf");
        std::fs::write(&modelo, b"preservado").unwrap();
        let config = raiz.join("config.json");

        salvar(&config, &raiz).unwrap();
        salvar(&config, &raiz).unwrap();

        assert_eq!(
            carregar(&config, Path::new("C:\\outro")).unwrap(),
            raiz.canonicalize().unwrap()
        );
        assert_eq!(std::fs::read(modelo).unwrap(), b"preservado");
        let _ = std::fs::remove_dir_all(&raiz);
    }
}
