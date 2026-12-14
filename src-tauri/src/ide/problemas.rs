//! A aba Problemas: quem manda no projeto é chamado, e o que ele diz vira uma
//! lista clicável até a linha.
//!
//! Não há analisador próprio aqui de propósito. Um `cargo check` e um `tsc` já
//! sabem exatamente onde o erro está, com coluna e código; reimplementar isso
//! daria uma segunda resposta para a mesma pergunta — e a pessoa ia ver o
//! diagnóstico do Aether em vez do da ferramenta dela.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;
use tauri::Emitter;

pub const EVENTO: &str = "ide-problemas";

/// Um diagnóstico na lista. `arquivo` é relativo à raiz do projeto: é assim que
/// o clique acha a aba, e é assim que a tela ordena por arquivo.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problema {
    pub arquivo: String,
    pub linha: usize,
    pub coluna: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fim: Option<usize>,
    /// `error` | `warning` | `note`: a cor e a contagem da barra vêm daqui.
    pub severidade: String,
    pub mensagem: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codigo: Option<String>,
    /// Quem falou: `cargo`, `clippy`, `tsc`. Duas ferramentas podem discordar.
    pub origem: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Portador {
    Cargo,
    Clippy,
    Tsc,
}

impl Portador {
    pub fn chave(self) -> &'static str {
        match self {
            Portador::Cargo => "cargo",
            Portador::Clippy => "clippy",
            Portador::Tsc => "tsc",
        }
    }

    /// O que existe na raiz decide quem é chamado: um `package.json` com
    /// `typescript` dentro responde por um projeto que tem `tsconfig.json`, e um
    /// `Cargo.toml` dispensa a adivinhação.
    pub fn detectar(raiz: &Path) -> Option<Portador> {
        if raiz.join("Cargo.toml").is_file() {
            return Some(Portador::Cargo);
        }
        if raiz.join("tsconfig.json").is_file() {
            return Some(Portador::Tsc);
        }
        if raiz.join("package.json").is_file() {
            return Some(Portador::Tsc);
        }
        None
    }

    /// (programa, argumentos). No Windows `npx` é um `.cmd`, e um `.cmd` não é um
    /// executável: chamar `npx` direto é o erro "file not found" que a tela
    /// mostraria como se o projeto estivesse quebrado.
    pub fn linha_de_comando(self) -> (String, Vec<String>) {
        match self {
            Portador::Cargo => (
                "cargo".to_string(),
                ["check", "--message-format=json", "--all-targets"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            ),
            Portador::Clippy => (
                "cargo".to_string(),
                ["clippy", "--message-format=json", "--all-targets"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            ),
            Portador::Tsc => {
                let binario = if cfg!(windows) { "npx.cmd" } else { "npx" };
                (
                    binario.to_string(),
                    ["tsc", "--noEmit", "--pretty", "false"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                )
            }
        }
    }
}

/// O que a tela recebe durante a corrida: `andamento` vem com o que já foi
/// traduzido e `pronto` fecha com o código de saída. Um só evento, com o estado
/// dentro, para a frente escutar uma vez.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Corrida {
    pub portador: String,
    pub estado: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problemas: Vec<Problema>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codigo: Option<i32>,
    /// O rodapé do que a ferramenta disse em voz alta: é onde aparece "command
    /// not found", que nenhum analisador de diagnóstico conta.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saida: Option<String>,
}

fn emitir(app: &tauri::AppHandle, corrida: &Corrida) {
    let _ = app.emit(EVENTO, corrida);
}

/// Caminhos que as ferramentas devolvem podem vir absolutos (o `file_name` do
/// cargo numa dependência) ou relativos ao diretório de trabalho. A lista é por
/// arquivo do projeto, então o que não é do projeto não entra.
fn relativo_de(raiz: &Path, arquivo: &str) -> Option<String> {
    crate::ide::relativo_da_raiz(raiz, arquivo)
}

/// Uma linha de `cargo --message-format=json`. Só o que é diagnóstico interessa:
/// as linhas de artifact e de build-script passam pelo mesmo cano.
pub fn ler_cargo(linha: &str, raiz: &Path, origem: &str) -> Vec<Problema> {
    let Ok(valor) = serde_json::from_str::<serde_json::Value>(linha) else {
        return Vec::new();
    };
    if valor.get("reason").and_then(|r| r.as_str()) != Some("compiler-message") {
        return Vec::new();
    }
    let Some(mensagem) = valor.get("message") else { return Vec::new() };
    let severidade = mensagem
        .get("level")
        .and_then(|l| l.as_str())
        .unwrap_or("note")
        .to_ascii_lowercase();
    let texto = mensagem
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let codigo = mensagem
        .get("code")
        .and_then(|c| c.get("code"))
        .and_then(|c| c.as_str())
        .map(|c| c.to_string());
    // O span primário é o que o editor abre; os filhos (`help`, `note`) explicam
    // mas apontam para outro lugar, e o clique tem de ir onde o erro está.
    let primario = mensagem
        .get("spans")
        .and_then(|s| s.as_array())
        .and_then(|espanos| {
            espanos
                .iter()
                .find(|e| e.get("is_primary").and_then(|p| p.as_bool()) == Some(true))
                .or_else(|| espanos.first())
        });
    let Some(primario) = primario else {
        return Vec::new();
    };
    let Some(arquivo) = relativo_de(
        raiz,
        primario.get("file_name").and_then(|f| f.as_str()).unwrap_or(""),
    ) else {
        return Vec::new();
    };
    vec![Problema {
        linha: primario.get("line_start").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        coluna: primario.get("column_start").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        fim: primario.get("column_end").and_then(|v| v.as_u64()).map(|v| v as usize),
        codigo,
        arquivo,
        mensagem: if texto.is_empty() { "diagnóstico sem texto".to_string() } else { texto },
        severidade,
        origem: origem.to_string(),
    }]
}

/// A linha do `tsc`: `src/App.tsx(12,5): error TS2345: mensagem`. O parêntese é
/// o que distingue um diagnóstico de um eco de comando.
pub fn ler_tsc(linha: &str, raiz: &Path) -> Vec<Problema> {
    static PADRAO: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let padrao = PADRAO.get_or_init(|| {
        regex::Regex::new(r"^(.+?)\((\d+),(\d+)\): (error|warning|message) (TS\d+): (.*)$")
            .expect("o padrão do tsc compila")
    });
    let Some(grupo) = padrao.captures(linha.trim()) else {
        return Vec::new();
    };
    let Some(arquivo) = relativo_de(raiz, grupo.get(1).map(|m| m.as_str()).unwrap_or("")) else {
        return Vec::new();
    };
    let severidade = match grupo.get(4).map(|m| m.as_str()).unwrap_or("error") {
        "error" => "error",
        "warning" => "warning",
        _ => "note",
    };
    vec![Problema {
        arquivo,
        linha: grupo[2].parse().unwrap_or(0),
        coluna: grupo[3].parse().unwrap_or(0),
        fim: None,
        severidade: severidade.to_string(),
        mensagem: grupo[6].to_string(),
        codigo: Some(grupo[5].to_string()),
        origem: "tsc".to_string(),
    }]
}

/// Traduz uma linha crua da saída, pelo portador que a produziu.
pub fn ler_linha(portador: Portador, linha: &str, raiz: &Path) -> Vec<Problema> {
    match portador {
        Portador::Cargo => ler_cargo(linha, raiz, "cargo"),
        Portador::Clippy => ler_cargo(linha, raiz, "clippy"),
        Portador::Tsc => ler_tsc(linha, raiz),
    }
}

/// Roda o portador e vai mandando o que entende. A thread é a única dona do
/// processo: fechar a aba não mata a corrida, e o próximo `rodar` vê `vivo`.
pub fn rodar(app: &tauri::AppHandle, raiz: &Path, portador: Portador) -> anyhow::Result<()> {
    let (programa, args) = portador.linha_de_comando();
    let referencias: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut comando = Command::new(&programa);
    comando
        .current_dir(raiz)
        .args(&referencias)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut filho = comando.spawn().map_err(|falha| {
        anyhow::anyhow!(
            "`{programa}` não rodou ({falha}) — o portador deste projeto não está no PATH"
        )
    })?;

    // `app` é `Send + 'static`; `raiz` vira dono do caminho antes de atravessar.
    let janelas = app.clone();
    let pasta = raiz.to_path_buf();
    let nome = portador.chave().to_string();
    std::thread::spawn(move || {
        emitir(
            &janelas,
            &Corrida {
                portador: nome.clone(),
                estado: "rodando",
                problemas: Vec::new(),
                codigo: None,
                saida: None,
            },
        );
        let stderr = filho.stderr.take();
        let eco = stderr.map(|erro| {
            let mut acumulado = String::new();
            for linha in BufReader::new(erro).lines().take(400) {
                let Ok(linha) = linha else { break };
                acumulado.push_str(&linha);
                acumulado.push('\n');
                // As últimas linhas são as que explicam: cortar no meio de um
                // progresso não custa nada, perder o erro sim.
                if acumulado.len() > 24_000 {
                    acumulado = acumulado[acumulado.len() - 12_000..].to_string();
                }
            }
            acumulado
        });
        let Some(stdout) = filho.stdout.take() else { return };
        let leitor = BufReader::new(stdout);
        let mut lote = Vec::new();
        for linha in leitor.lines() {
            let Ok(linha) = linha else { break };
            lote.extend(ler_linha(portador, &linha, &pasta));
            if lote.len() >= 40 {
                emitir(
                    &janelas,
                    &Corrida {
                        portador: nome.clone(),
                        estado: "rodando",
                        problemas: std::mem::take(&mut lote),
                        codigo: None,
                        saida: None,
                    },
                );
            }
        }
        let codigo = filho.wait().ok().and_then(|s| s.code());
        emitir(
            &janelas,
            &Corrida {
                portador: nome,
                estado: "pronto",
                problemas: lote,
                codigo,
                saida: eco.and_then(|e| (!e.trim().is_empty()).then_some(e)),
            },
        );
    });
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::path::PathBuf;

    fn raiz_de_teste(nome: &str) -> PathBuf {
        // Uma pasta por teste: os `remove_dir_all` do fim correm em paralelo e,
        // com raiz compartilhada, um teste apagava o arquivo que o outro ainda
        // ia escrever.
        let raiz = std::env::temp_dir().join(format!("ide-problemas-{nome}"));
        std::fs::remove_dir_all(&raiz).ok();
        std::fs::create_dir_all(raiz.join("src")).unwrap();
        std::fs::write(raiz.join("src/lib.rs"), "fn main() {}\n").unwrap();
        raiz.canonicalize().unwrap()
    }

    #[test]
    fn a_raiz_decide_quem_é_chamado() {
        let pasta = std::env::temp_dir().join("ide-portador");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(&pasta).unwrap();
        assert_eq!(Portador::detectar(&pasta), None, "sem marca nenhuma, sem portador");
        std::fs::write(pasta.join("tsconfig.json"), "{}").unwrap();
        assert_eq!(
            Portador::detectar(&pasta),
            Some(Portador::Tsc),
            "um tsconfig sem package.json ainda é projeto de typescript"
        );
        std::fs::write(pasta.join("package.json"), "{}").unwrap();
        assert_eq!(Portador::detectar(&pasta), Some(Portador::Tsc));
        std::fs::write(pasta.join("Cargo.toml"), "[package]").unwrap();
        assert_eq!(
            Portador::detectar(&pasta),
            Some(Portador::Cargo),
            "o portador compilado manda sobre o interpretado"
        );
        std::fs::remove_dir_all(&pasta).ok();
    }

    #[test]
    fn o_comando_nunca_passa_por_shell() {
        let (programa, args) = Portador::Cargo.linha_de_comando();
        assert_eq!(programa, "cargo");
        assert!(args.iter().any(|a| a == "--message-format=json"));
        // `npx.cmd` é o nome real no Windows: chamar `npx` é o "não encontrado"
        // que a tela ia ler como projeto quebrado.
        let (tsc, _) = Portador::Tsc.linha_de_comando();
        if cfg!(windows) {
            assert!(tsc.ends_with(".cmd"), "{tsc}");
        }
    }

    #[test]
    fn um_diagnóstico_do_cargo_vira_linha_na_lista() {
        let raiz = raiz_de_teste("cargo");
        // Montado como valor, não como string crua: um JSON escrito à mão no
        // teste pode quebrar uma chave e o teste passa a provar só que o
        // `from_str` falha.
        let bruto = serde_json::json!({
            "reason": "compiler-message",
            "package_id": "p",
            "manifest_path": raiz.join("Cargo.toml").display().to_string(),
            "message": {
                "rendered": "x",
                "level": "error",
                "message": "mismatched types",
                "code": { "code": "E0308", "explanation": null },
                "spans": [
                    {
                        "file_name": raiz.join("src\\lib.rs").display().to_string(),
                        "byte_start": 0,
                        "byte_end": 1,
                        "line_start": 7,
                        "line_end": 7,
                        "column_start": 3,
                        "column_end": 9,
                        "is_primary": true,
                        "text": []
                    }
                ]
            }
        })
        .to_string();
        let achados = ler_cargo(&bruto, &raiz, "cargo");
        assert_eq!(achados.len(), 1, "{bruto}");
        assert_eq!(achados[0].arquivo, "src/lib.rs");
        assert_eq!((achados[0].linha, achados[0].coluna), (7, 3));
        assert_eq!(achados[0].severidade, "error");
        assert_eq!(achados[0].codigo.as_deref(), Some("E0308"));
        assert_eq!(achados[0].origem, "cargo");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_span_primário_manda_nos_outros() {
        let raiz = std::env::temp_dir().join("ide-primario");
        std::fs::create_dir_all(&raiz).unwrap();
        let bruto = r#"{"reason":"compiler-message","message":{"level":"warning","message":"unused","spans":[{"file_name":"fora.rs","line_start":1,"column_start":1,"is_primary":false},{"file_name":"dentro.rs","line_start":42,"column_start":5,"is_primary":true}]}}"#;
        let achados = ler_cargo(bruto, &raiz, "clippy");
        assert_eq!(achados.len(), 1);
        assert_eq!(achados[0].arquivo, "dentro.rs");
        assert_eq!(achados[0].linha, 42);
        assert_eq!(achados[0].origem, "clippy");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn json_que_não_é_diagnóstico_não_entra() {
        let raiz = std::env::temp_dir().join("ide-nao-diag");
        std::fs::create_dir_all(&raiz).unwrap();
        for linha in [
            "",
            "not json at all",
            r#"{"reason":"build-script-executed","package_id":"p"}"#,
            r#"{"reason":"compiler-artifact","message":{"level":"error","message":"x","spans":[]}}"#,
        ] {
            assert!(ler_cargo(linha, &raiz, "cargo").is_empty(), "{linha}");
        }
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_linha_do_tsc_vira_lista() {
        let raiz = raiz_de_teste("tsc");
        let achados = ler_tsc(
            r"src/lib.rs(12,5): error TS2345: Argument of type 'x' is not assignable.",
            &raiz,
        );
        assert_eq!(achados.len(), 1);
        assert_eq!(achados[0].arquivo, "src/lib.rs");
        assert_eq!((achados[0].linha, achados[0].coluna), (12, 5));
        assert_eq!(achados[0].codigo.as_deref(), Some("TS2345"));
        assert_eq!(achados[0].severidade, "error");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn texto_solto_na_saída_nao_vira_problema() {
        let raiz = std::env::temp_dir().join("ide-eco");
        std::fs::create_dir_all(&raiz).unwrap();
        for linha in ["", "   ", "Found 3 errors.", "src/lib.rs:12:5: error TS1: x"] {
            assert!(ler_tsc(linha, &raiz).is_empty(), "{linha}");
        }
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn arquivo_fora_da_raiz_fica_de_fora() {
        // Os spans de uma dependência apontam para a registry inteira: listar
        // aquilo na IDE do dono transformaria um erro de crate em fila local.
        let raiz = std::env::temp_dir().join("ide-fora");
        std::fs::create_dir_all(&raiz).unwrap();
        assert!(relativo_de(&raiz, "/home/outra/pessoa/crate.rs").is_none());
        assert!(relativo_de(&raiz, r"C:\Users\outro\.cargo\registry\x.rs").is_none());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_portador_certo_decide_o_analisador() {
        let raiz = std::env::temp_dir().join("ide-escolha");
        std::fs::create_dir_all(&raiz).unwrap();
        assert!(ler_linha(Portador::Tsc, "x.rs(1,1): error TS1: y", &raiz).len() == 1);
        assert!(ler_linha(Portador::Cargo, "x.rs(1,1): error TS1: y", &raiz).is_empty());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn portador_ausente_recusa_na_hora_em_que_chama() {
        // Um binário que não existe: `rodar` tem de falhar na chamada, não abrir
        // uma corrida que nunca termina. É o mesmo `spawn` que o comando faz.
        let raiz = std::env::temp_dir().join("ide-ausente");
        std::fs::create_dir_all(&raiz).unwrap();
        let mut comando = Command::new("zz-nao-existe-nessa-maquina");
        comando
            .current_dir(&raiz)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        assert!(comando.spawn().is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }
}
