use crate::ai::catalog;
use anyhow::{Context, bail};
use base64::Engine as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static PROXIMA_PASTA_TEMPORARIA: AtomicU64 = AtomicU64::new(0);

struct PastaTemporaria(PathBuf);

impl Drop for PastaTemporaria {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Analisa imagens com o modelo visual local. A resposta é texto para o modelo
/// de conversa; os bytes da imagem nunca saem deste processo.
pub fn descrever(
    runtime_dirs: &[PathBuf],
    models_root: &Path,
    imagens: &[String],
    pergunta: &str,
) -> anyhow::Result<String> {
    if imagens.is_empty() {
        bail!("Nenhuma imagem foi enviada para análise");
    }

    let spec = catalog::find_visao();
    let model_dir = catalog::model_dir(models_root, spec);
    let model = model_dir.join(spec.weights_file);
    let mmproj = model_dir.join(spec.support_files[0]);
    if !model.is_file() || !mmproj.is_file() {
        bail!("O modelo visual local está incompleto");
    }

    let executable = runtime_dirs
        .iter()
        .map(|dir| dir.join("llama-mtmd-cli.exe"))
        .find(|path| path.is_file())
        .context("O runtime multimodal local não está instalado")?;
    let working_dir = executable
        .parent()
        .context("O executável do runtime não tem pasta pai")?;

    let temp_dir = std::env::temp_dir().join(format!(
        "aether-vision-{}-{}",
        std::process::id(),
        PROXIMA_PASTA_TEMPORARIA.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&temp_dir)
        .with_context(|| format!("Não foi possível criar {}", temp_dir.display()))?;
    let temp_dir = PastaTemporaria(temp_dir);
    let mut image_paths = Vec::with_capacity(imagens.len());
    for (indice, imagem) in imagens.iter().enumerate() {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(imagem)
            .with_context(|| format!("A imagem {indice} não contém base64 válido"))?;
        let path = temp_dir.0.join(format!("imagem-{indice}.png"));
        std::fs::write(&path, bytes)
            .with_context(|| format!("Não foi possível preparar a imagem {indice}"))?;
        image_paths.push(path);
    }
    let instrucao = format!(
        "Analise as imagens anexadas para responder ao pedido do usuário. \
         Descreva apenas o que é visível, diferencie observação de inferência e \
         transcreva texto legível quando relevante. Pedido: {pergunta}"
    );

    let mut command = Command::new(&executable);
    command
        .current_dir(working_dir)
        .arg("--model")
        .arg(model)
        .arg("--mmproj")
        .arg(mmproj)
        .arg("--prompt")
        .arg(instrucao)
        .arg("--system-prompt")
        .arg("Você interpreta imagens com precisão. Não invente detalhes ausentes.")
        .arg("--predict")
        .arg("384")
        .arg("--simple-io")
        .arg("--no-perf")
        .stdin(Stdio::null());
    for path in &image_paths {
        command.arg("--image").arg(path);
    }
    let output = command
        .output()
        .context("Não foi possível executar o modelo visual local")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "A análise visual local falhou ({}): {}",
            output.status,
            stderr.trim()
        );
    }
    let resposta = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if resposta.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "O modelo visual local não retornou uma descrição: {}",
            stderr.trim()
        );
    }
    Ok(resposta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falha_com_motivo_claro_quando_nao_ha_imagem() {
        let resultado = descrever(&[], Path::new("modelos"), &[], "descreva");
        assert!(
            resultado
                .unwrap_err()
                .to_string()
                .contains("Nenhuma imagem")
        );
    }
}
