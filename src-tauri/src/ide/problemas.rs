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
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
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
    /// `true` quando a corrida falou e nada do que ela falou virou diagnóstico.
    /// Sem esta plaquinha a tela teria de escolher entre «nenhum problema» e o
    /// rodapé cru, e as duas coisas não descrevem o mesmo turno.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sem_laudo: bool,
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

/// O que uma corrida extraiu do processo: o código de saída, o que a ferramenta
/// gritou no stderr e as linhas que ela falou no stdout sem que nada aqui
/// traduzisse.
struct Colhida {
    codigo: Option<i32>,
    stderr: String,
    nao_lidas: Vec<String>,
}

impl Colhida {
    /// O rodapé: primeiro o stderr, depois a fala crua do stdout. É de lá que
    /// sai um "command not found", e é lá que um impostor que falou sem compilar
    /// deixa de passar por laudo limpo.
    fn saida(&self) -> Option<String> {
        let eco = self.stderr.trim_end();
        let bruto = self.nao_lidas.join("\n");
        match (eco.is_empty(), bruto.is_empty()) {
            (true, true) => None,
            (true, false) => Some(bruto),
            (false, true) => Some(eco.to_string()),
            (false, false) => Some(format!("{eco}\n{bruto}")),
        }
    }

    /// A lista vazia desta corrida é um laudo ou é mudez de leitor? Nunca foi
    /// resposta «sem problemas» o portador que falou e ninguém traduziu — nem o que
    /// saiu gritando sem que nada virasse diagnóstico. Medido no `npx` sem o
    /// pacote instalado: stdout vazio, um grito no stderr, código 1. A régua da
    /// ondulina não viu nada, e a tela que diz «nenhum problema» sobre essa corrida
    /// é o impostor de sempre com outra roupa.
    fn sem_laudo(&self) -> bool {
        !self.nao_lidas.is_empty() || self.codigo != Some(0)
    }
}

/// Tira a pintura ANSI de uma linha do portador. O tubo não é terminal, e mesmo
/// assim as ferramentas colorem: medido em 2026-12-15, o banner impostor do
/// `npx tsc` trouxe seis das nove linhas do stdout com `ESC`, e
/// `CARGO_TERM_COLOR=always` colore as quatro linhas do stderr do cargo. Pintura
/// não é conteúdo — guardada crua, ela enche o rodapé de `^[[41m` no lugar da
/// frase que explicaria a corrida, e quebra a régua que olha o começo da linha.
/// Sai aqui, na entrada das duas pontas, antes de qualquer leitura: o que a
/// ondulina traduz e o que sobe como fala crua passam a ser a mesma mensagem que a
/// ferramenta quis dizer.
///
/// Quatro formas, e só quatro: a sequência de controle (`ESC [` até o byte final
/// `@`–`~`), a de ostentação (`ESC ]` até o BEL ou até `ESC \`), a de dois bytes
/// (`ESC` + `@`–`_`), e o `ESC` que não abre nada. O byte 0x1b nunca aparece
/// dentro de um caractere UTF-8 multi-byte, então cortar por ele não abre um
/// acento — a mesma régua que o `podar` respeita.
fn descorar(texto: &str) -> std::borrow::Cow<'_, str> {
    let bytes = texto.as_bytes();
    if !bytes.contains(&0x1b) {
        return std::borrow::Cow::Borrowed(texto);
    }
    let mut limpa = String::with_capacity(texto.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            let inicio = i;
            while i < bytes.len() && bytes[i] != 0x1b {
                i += 1;
            }
            limpa.push_str(&texto[inicio..i]);
            continue;
        }
        i += 1;
        match bytes.get(i) {
            Some(b'[') => {
                i += 1;
                while let Some(&fim) = bytes.get(i) {
                    i += 1;
                    if (0x40..=0x7e).contains(&fim) {
                        break;
                    }
                }
            }
            Some(b']') => {
                i += 1;
                while let Some(&atual) = bytes.get(i) {
                    if atual == 0x07 {
                        i += 1;
                        break;
                    }
                    if atual == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
            }
            // `ESC` mais um byte de estrutura é a sequência de dois bytes, e o
            // `ESC` é o próprio byte de controle — nenhum dos dois é mensagem.
            Some(&separador) if (0x40..=0x5f).contains(&separador) => i += 1,
            _ => {}
        }
    }
    std::borrow::Cow::Owned(limpa)
}

/// Quantas linhas cruas do stdout cabem no rodapé, contando das últimas. Um
/// `cargo` que despeja dezenas de megabytes não precisa vir inteiro — e as
/// linhas que explicam são as do fim, as mesmas que a régua do stderr guarda.
const FALA_GUARDADA: usize = 40;

/// Guarda o fim de um stderr que não para de crescer. O corte anda para trás até
/// o limite de um caractere: fatiar no meio de um acento panicaria a thread da
/// colheita, e o preço do panic seria perder o rodapé inteiro — justamente a
/// parte que explica por que a corrida falhou.
fn podar(eco: &str) -> String {
    if eco.len() <= 24_000 {
        return eco.to_string();
    }
    let mut corte = eco.len() - 12_000;
    while corte > 0 && !eco.is_char_boundary(corte) {
        corte -= 1;
    }
    eco[corte..].to_string()
}

/// Linha que o portador pôs no stdout e que nada aqui traduz: nem como
/// diagnóstico, nem como contabilidade dele.
fn fala_nao_lida(portador: Portador, linha: &str) -> bool {
    let texto = linha.trim();
    if texto.is_empty() {
        return false;
    }
    match portador {
        // `--message-format=json` promete um objeto com `reason` em cada linha
        // sua. Artifact e build-script passam por aqui explicados; o que não é
        // JSON — banner de wrapper, conselho de shell — é outra coisa falando no
        // stdout do compilador.
        Portador::Cargo | Portador::Clippy => {
            match serde_json::from_str::<serde_json::Value>(texto) {
                Ok(valor) => valor.get("reason").and_then(|r| r.as_str()).is_none(),
                Err(_) => true,
            }
        }
        // O `tsc --pretty false` só fala em linhas de arquivo, e isto foi medido no
        // comando: projeto limpo não escreve nada no stdout, um erro de digitação no
        // `tsconfig` vem como `tsconfig.json(1,21): error TS5023: ...` e não existe
        // frase de soma (`Found N errors`) nessa forma de saída. Tudo que chegar
        // fora disso é outra coisa falando — o pacote impostor do `npx`, um wrapper,
        // o conselho do shell.
        Portador::Tsc => true,
    }
}

/// Drena as duas pontas do filho e traduz o stdout em lotes.
///
/// O stderr vai para uma thread de propósito: os dois tubos têm dezenas de
/// quilobytes no Windows, e um `cargo check --message-format=json` grande passa
/// disso só de JSON. Ler uma ponta até o fim antes de começar a outra é a
/// corrida que nunca termina — o filho preso na escrita do stdout porque
/// ninguém lê, a mãe presa na leitura do stderr porque o filho não morreu.
fn colher(
    mut filho: std::process::Child,
    portador: Portador,
    raiz: &Path,
    mut ao_lote: impl FnMut(Vec<Problema>),
) -> Colhida {
    let eco = filho.stderr.take().map(|erro| {
        std::thread::spawn(move || {
            let mut acumulado = String::new();
            for linha in BufReader::new(erro).lines().take(400) {
                let Ok(linha) = linha else { break };
                acumulado.push_str(&descorar(&linha));
                acumulado.push('\n');
                acumulado = podar(&acumulado);
            }
            acumulado
        })
    });
    let mut nao_lidas = Vec::new();
    // O `--all-targets` checa a lib duas vezes (a lib e a lib de teste) e o cargo
    // repete o mesmo diagnóstico byte por byte — medido em 2026-12-15: um erro único
    // saiu duas vezes e a fila contou dois. A cópia sai daqui; a régua do «fala crua»
    // olha a linha crua antes, para não transformar um diagnóstico repetido em eco
    // sem tradução.
    let mut vistos = std::collections::HashSet::new();
    if let Some(stdout) = filho.stdout.take() {
        let mut lote = Vec::new();
        for linha in BufReader::new(stdout).lines() {
            let Ok(linha) = linha else { break };
            let linha = descorar(&linha);
            let novos = ler_linha(portador, &linha, raiz);
            if novos.is_empty() && fala_nao_lida(portador, &linha) {
                nao_lidas.push(linha.trim_end().to_string());
                if nao_lidas.len() > 2 * FALA_GUARDADA {
                    nao_lidas.drain(0..FALA_GUARDADA);
                }
            }
            for problema in novos {
                if vistos.insert(problema.clone()) {
                    lote.push(problema);
                }
            }
            if lote.len() >= 40 {
                ao_lote(std::mem::take(&mut lote));
            }
        }
        if !lote.is_empty() {
            ao_lote(lote);
        }
    }
    let codigo = filho.wait().ok().and_then(|s| s.code());
    Colhida {
        codigo,
        stderr: eco.map(|junta| junta.join().unwrap_or_default()).unwrap_or_default(),
        nao_lidas,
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
    let filho = comando.spawn().map_err(|falha| {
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
                sem_laudo: false,
            },
        );
        let colhida = colher(filho, portador, &pasta, |lote| {
            emitir(
                &janelas,
                &Corrida {
                    portador: nome.clone(),
                    estado: "rodando",
                    problemas: lote,
                    codigo: None,
                    saida: None,
                    sem_laudo: false,
                },
            );
        });
        emitir(
            &janelas,
            &Corrida {
                portador: nome,
                estado: "pronto",
                problemas: Vec::new(),
                codigo: colhida.codigo,
                saida: colhida.saida(),
                sem_laudo: colhida.sem_laudo(),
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

    #[test]
    fn a_fala_que_nenhum_leitor_entende_esta_medida_por_portador() {
        // O impostor do `tsc`: fala no stdout, sai com código 0 e não compila
        // nada. Se esta linha contasse como laudo, a tela diria «nenhum
        // problema» sobre uma ferramenta que nunca respondeu à pergunta.
        assert!(fala_nao_lida(Portador::Tsc, "This is not the tsc command you are looking for"));
        // Nada disso é saída do `tsc --noEmit --pretty false` desta máquina, e foi
        // medido no comando: projeto limpo não escreve linha nenhuma no stdout e
        // não existe frase de soma — «Found N errors» é o `tsc` bonito, do modo
        // interativo. Se aparecer aqui, quem falou foi outra coisa.
        assert!(fala_nao_lida(Portador::Tsc, "Found 0 errors."));
        assert!(fala_nao_lida(Portador::Tsc, "Found 3 errors in 2 files."));
        assert!(fala_nao_lida(Portador::Tsc, "Found the file, but could not read it"));
        // Erro que não nomeia arquivo: a régua da ondulina não o leu, então ele vai
        // cru para o rodapé em vez de sumir. O erro de digitação no `tsconfig`, ao
        // contrário, nomeia (`tsconfig.json(1,21): error TS5023: ...`) e vira linha.
        assert!(fala_nao_lida(Portador::Tsc, "error TS18003: No inputs were found in config file"));
        assert!(!fala_nao_lida(Portador::Tsc, ""));
        assert!(!fala_nao_lida(Portador::Tsc, "   "));
        // O cargo em JSON fala de si mesmo toda linha: artifact e build-script
        // são contabilidade, não fala crua.
        assert!(!fala_nao_lida(
            Portador::Cargo,
            r#"{"reason":"compiler-artifact","package_id":"p"}"#
        ));
        assert!(!fala_nao_lida(Portador::Clippy, r#"{"reason":"build-finished","success":true}"#));
        assert!(fala_nao_lida(Portador::Cargo, "Finished `dev` profile [unoptimized] target(s)"));
        assert!(fala_nao_lida(Portador::Cargo, r#"{"level":"error"}"#), "JSON sem `reason`");
        assert!(!fala_nao_lida(Portador::Cargo, ""));
    }

    #[test]
    fn a_pintura_do_portador_sai_antes_da_regua() {
        // A faixa vermelha do `npx` impostor, tal como medida no stdout de 2026-12-15:
        // o que importa para a tela é a frase, e ela sobrevive inteira.
        assert_eq!(
            descorar("\x1b[41m\x1b[37m                This is not the tsc command you are looking for                \x1b[0m"),
            "                This is not the tsc command you are looking for                "
        );
        // O começo da linha é onde as réguas olham. Com a tinta, o `error` deixa de
        // ser reconhecível; sem ela volta a ser a palavra que a ferramenta disse.
        assert_eq!(
            descorar("\x1b[91merror\x1b[0m\x1b[1m:\x1b[0m could not compile"),
            "error: could not compile"
        );
        // O acento ao lado da tinta não pode abrir: `ESC` nunca é parte de um
        // caractere UTF-8, então sobra caractere por caractere.
        assert_eq!(descorar("\x1b[1mcoração\x1b[0m quebrado"), "coração quebrado");
        // Ostentação: o link que algumas ferramentas pôem em volta do caminho,
        // fechado por BEL ou por `ESC \`.
        assert_eq!(descorar("\x1b]8;;file:///C:/a.tsx\x07src/a.tsx\x1b]8;;\x07"), "src/a.tsx");
        assert_eq!(descorar("\x1b]0;título\x1b\\src/a.tsx"), "src/a.tsx");
        // Ostentação sem terminador vai até o fim da linha — é o único estrago que
        // esta função aceita fazer, e fica contida numa linha.
        assert_eq!(descorar("\x1b]8;;http://a\x1b"), "");
        // A sequência de dois bytes e o `ESC` que não abre nada também caem.
        assert_eq!(descorar("fim\x1bM"), "fim");
        assert_eq!(descorar("fim\x1b"), "fim");
        assert_eq!(descorar("a\x1b[31;1mb"), "ab");
        // Apagar a linha é CSI como qualquer outra: o byte final `K` fica abaixo do
        // `m` das cores, e a régua de final não é só a de cor.
        assert_eq!(descorar("andamento\x1b[2Kpronto"), "andamentopronto");
        // Linha limpa volta como era, sem cópia: é o caminho de todo `cargo` sério,
        // que com tubo mede zero `ESC` no stdout mesmo com `CARGO_TERM_COLOR=always`.
        let limpa = r#"{"reason":"compiler-artifact","package_id":"p"}"#;
        assert!(matches!(descorar(limpa), std::borrow::Cow::Borrowed(_)));
        assert!(matches!(descorar(""), std::borrow::Cow::Borrowed(_)));
        assert!(matches!(
            descorar("src/a.tsx(1,2): error TS5023: opçao"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn saida_crua_anuncia_que_o_laudo_nao_existe() {
        let limpo = Colhida { codigo: Some(0), stderr: String::new(), nao_lidas: Vec::new() };
        assert_eq!(limpo.saida(), None, "rodada muda não enche rodapé");
        assert!(!limpo.sem_laudo(), "muda e sem fala: aí «nenhum problema» é verdade");

        let so_stderr = Colhida {
            codigo: Some(2),
            stderr: "command not found\n".to_string(),
            nao_lidas: Vec::new(),
        };
        assert_eq!(so_stderr.saida().as_deref(), Some("command not found"));
        assert!(
            so_stderr.sem_laudo(),
            "código que não é zero sem diagnóstico também é corrida sem laudo"
        );

        let impostor = Colhida {
            codigo: Some(0),
            stderr: String::new(),
            nao_lidas: vec!["This is not the tsc command".to_string()],
        };
        assert_eq!(impostor.saida().as_deref(), Some("This is not the tsc command"));
        assert!(impostor.sem_laudo(), "código 0 sobre fala crua não é laudo limpo");

        let duas_pontas = Colhida {
            codigo: Some(1),
            stderr: "o que ele gritou".to_string(),
            nao_lidas: vec!["o que ele falou".to_string()],
        };
        assert_eq!(
            duas_pontas.saida().as_deref(),
            Some("o que ele gritou\no que ele falou"),
            "o stderr vem primeiro: é a falha do portador, não o eco dele"
        );
        assert!(duas_pontas.sem_laudo());
    }

    /// O teto de espera da colheita. A corrida honesta termina em fração de
    /// segundo; os segundos abaixo são só o que separa «devagar» de «presa no
    /// tubo», que é o caso que este teste procura.
    const TETO_DE_COLHEITA: std::time::Duration = std::time::Duration::from_secs(15);

    #[test]
    #[cfg(windows)]
    fn o_stdout_que_enche_o_tubo_nao_prende_a_corrida() {
        use std::sync::mpsc;
        // Um `cargo check` de projeto grande passa dos dezenas de quilobytes só de
        // JSON. Se a corrida ler o stderr até o fim antes de abrir o stdout, o
        // filho trava na escrita, o stderr nunca fecha, e a placa fica em
        // «compilando» para sempre sem dizer nada. Aqui o filho fala alto só no
        // stdout: é a forma mais barata de exigir que as duas pontas sejam lidas
        // ao mesmo tempo.
        let pasta = std::env::temp_dir().join("ide-tubo-cheio");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("muito.txt");
        let bruto: String = (0..20_000)
            .map(|i| format!("linha {i} de saída que nenhum leitor traduz\n"))
            .collect();
        std::fs::write(&arquivo, &bruto).unwrap();
        assert!(bruto.len() > 512_000, "fixture pequena demais para encher tubo");

        let (tx, rx) = mpsc::channel();
        // A thread é dona do caminho enquanto o teste espera por ela; a limpeza
        // do disco fica para depois do `join`, com a cópia original.
        let raiz_da_colheita = pasta.clone();
        let colheita = std::thread::spawn(move || {
            let mut comando = Command::new("cmd");
            comando
                .current_dir(&raiz_da_colheita)
                .args(["/c", "type", "muito.txt"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let filho = comando.spawn().expect("o `cmd` existe");
            let colhida = colher(filho, Portador::Tsc, &raiz_da_colheita, |_| {});
            let _ = tx.send((colhida.codigo, colhida.nao_lidas.len()));
        });
        let esperado = match rx.recv_timeout(TETO_DE_COLHEITA) {
            Ok(colhida) => colhida,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("a colheita travou no tubo: o stdout encheu e ninguém leu")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("a colheita morreu antes de devolver a corrida")
            }
        };
        colheita.join().unwrap();

        assert_eq!(esperado.0, Some(0), "o `type` não terminou limpo: {:?}", esperado.0);
        assert!(esperado.1 > 0, "20.000 linhas e nenhuma fala guardada?");
        assert!(
            esperado.1 <= 2 * FALA_GUARDADA,
            "o rodapé cresceu sem régua: {} linhas cruas",
            esperado.1
        );
        std::fs::remove_dir_all(&pasta).ok();
    }

    #[test]
    #[cfg(windows)]
    fn a_linha_que_virou_problema_nao_volta_como_fala_crua() {
        // A fronteira do registro: o que a régua traduziu é laudo, o que ela não
        // leu é fala crua. Se as duas coisas valem para a mesma linha, um projeto
        // com dez erros manda os dez diagnósticos também para o rodapé — e pior,
        // `sem_laudo` passa a ser verdade justamente quando o laudo existe.
        let pasta = std::env::temp_dir().join("ide-mistura");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(pasta.join("src")).unwrap();
        std::fs::write(
            pasta.join("eco.txt"),
            "src/lib.rs(12,5): error TS2345: tipo errado\n\
             This is not the tsc command you are looking for\n",
        )
        .unwrap();

        let mut comando = Command::new("cmd");
        comando
            .current_dir(&pasta)
            .args(["/c", "type", "eco.txt"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let filho = comando.spawn().expect("o `cmd` existe");
        let mut lote = Vec::new();
        let colhida = colher(filho, Portador::Tsc, &pasta, |novos| lote.extend(novos));

        assert_eq!(lote.len(), 1, "a ondulina veio como {lote:?}");
        assert_eq!((lote[0].arquivo.as_str(), lote[0].linha), ("src/lib.rs", 12));
        assert_eq!(
            colhida.nao_lidas,
            vec!["This is not the tsc command you are looking for".to_string()],
            "só sobe para o rodapé o que nenhuma régua leu"
        );
        assert!(colhida.sem_laudo(), "impostor junto de laudo ainda é impostor");
        std::fs::remove_dir_all(&pasta).ok();
    }

    /// A tinta entra pela porta do `colher`, nas duas pontas. Medido em 2026-12-15:
    /// `npx.cmd tsc --noEmit --pretty false` num projeto sem `typescript` devolveu
    /// nove linhas de stdout (544 bytes), seis delas com `ESC` e a faixa vermelha,
    /// e o stderr do cargo com `CARGO_TERM_COLOR=always` pinta: quatro linhas com erro, duas sem.
    #[test]
    #[cfg(windows)]
    fn a_fala_pintada_chega_na_tela_sem_pintura() {
        let pasta = std::env::temp_dir().join("ide-pintura");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(pasta.join("src")).unwrap();
        let stdout_pintado = pasta.join("eco.txt");
        let stderr_pintado = pasta.join("grito.txt");
        std::fs::write(
            &stdout_pintado,
            "\x1b[41m\x1b[37m                This is not the tsc command you are looking for                \x1b[0m\n\
             \x1b[96msrc/lib.rs\x1b[0m(12,5): error TS2345: \x1b[1mtipo errado\x1b[0m\n",
        )
        .unwrap();
        std::fs::write(&stderr_pintado, "\x1b[1m\x1b[91merror\x1b[0m: could not compile `creta` (lib)\n").unwrap();
        assert!(
            std::fs::read_to_string(&stdout_pintado)
                .unwrap()
                .contains('\x1b')
                && std::fs::read_to_string(&stderr_pintado).unwrap().contains('\x1b'),
            "fixture sem tinta não prova nada"
        );
        // Um `.bat` para falar nas duas pontas: `type` não interpreta os bytes, e a
        // redireção para o stderr acontece dentro do arquivo, não na linha de comando.
        std::fs::write(&pasta.join("falar.bat"), "@echo off\r\ntype eco.txt\r\ntype grito.txt 1>&2\r\n").unwrap();

        let mut comando = Command::new("cmd");
        comando
            .current_dir(&pasta)
            .args(["/c", "falar.bat"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let filho = comando.spawn().expect("o `cmd` existe");
        let mut lote = Vec::new();
        let colhida = colher(filho, Portador::Tsc, &pasta, |novos| lote.extend(novos));

        // A tinta cai antes da régua, então o diagnóstico pintado é laudo: não
        // despeja no rodapé um eco que o editor já saberia mostrar.
        assert_eq!(lote.len(), 1, "o diagnóstico pintado não virou problema: {lote:?}");
        assert_eq!((lote[0].arquivo.as_str(), lote[0].linha), ("src/lib.rs", 12));
        assert_eq!(lote[0].mensagem, "tipo errado", "sobrou pintura na mensagem");
        // E o que sobe para o rodapé é a frase, sem byte de controle. O `trim_end`
        // da guarda come os espaços do fim da faixa, não os do começo.
        assert_eq!(
            colhida.nao_lidas,
            vec!["                This is not the tsc command you are looking for".to_string()],
            "a fala crua veio pintada"
        );
        let bruto = colhida.saida().expect("as duas pontas falaram");
        assert!(!bruto.contains('\x1b'), "a pintura chegou na tela: {bruto:?}");
        assert!(
            bruto.contains("could not compile `creta` (lib)"),
            "o grito pintado sumiu do rodapé: {bruto:?}"
        );
        assert!(colhida.sem_laudo(), "impostor pintado ainda é impostor");
        std::fs::remove_dir_all(&pasta).ok();
    }

    /// O `cargo` com `--all-targets` checa a lib duas vezes e repete o mesmo
    /// diagnóstico byte por byte. Medido em 2026-12-15 na janela real: um erro único
    /// saía duas vezes e a fila contava dois. Aqui a corrida é de verdade — um
    /// projetinho sem dependências, o mesmo comando do portador, o mesmo `colher`.
    #[test]
    fn o_diagnostico_repetido_do_cargo_vira_um_problema() {
        let pasta = std::env::temp_dir().join("ide-dedup");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(pasta.join("src")).unwrap();
        std::fs::write(
            pasta.join("Cargo.toml"),
            "[package]\nname = \"aether-dedup\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(
            pasta.join("src/lib.rs"),
            "pub fn eco(linha: &str) -> String {\n    let numero: i32 = linha;\n    let conta: u8 = \"duas\";\n    format!(\"{numero}{conta}\")\n}\n",
        )
        .unwrap();

        // Conta primeiro o que o portador diz, para a prova não virar vaca: se o
        // cargo um dia deixar de repetir o diagnóstico, este `assert` avisa em vez
        // de passar por cima do dedup que não está sendo exercitado.
        let dito = Command::new("cargo")
            .current_dir(&pasta)
            .args(["check", "--message-format=json", "--all-targets"])
            .output()
            .expect("o `cargo` existe: é o portador que este teste mede");
        let ditas = String::from_utf8_lossy(&dito.stdout)
            .matches("\"reason\":\"compiler-message\"")
            .count();
        assert!(
            ditas > 2,
            "o fixture disse {ditas} linhas de diagnóstico para dois erros: sem \
             repetição esta prova não mede o dedup"
        );

        let mut comando = Command::new("cargo");
        comando
            .current_dir(&pasta)
            .args(["check", "--message-format=json", "--all-targets"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let filho = comando
            .spawn()
            .expect("o `cargo` existe: é o portador que este teste mede");
        let mut lote = Vec::new();
        let colhida = colher(filho, Portador::Cargo, &pasta, |novos| lote.extend(novos));

        assert_eq!(
            lote.len(),
            2,
            "dois erros reais, cada um dito duas vezes pelo cargo: {lote:?}"
        );
        let mut linhas: Vec<usize> = lote.iter().map(|p| p.linha).collect();
        linhas.sort_unstable();
        assert_eq!(linhas, vec![2, 3], "o que sobrou são os dois diagnósticos distintos");
        assert!(
            colhida.nao_lidas.is_empty(),
            "JSON com `reason` é laudo, não fala crua: {:?}",
            colhida.nao_lidas
        );
        std::fs::remove_dir_all(&pasta).ok();
    }

    #[test]
    #[cfg(windows)]
    fn o_grito_do_portador_chega_na_colheita() {
        // O rodapé existe para a falha do portador, não só para o eco dele: um
        // `npx` que não achou o pacote explica-se no stderr. Se a colheita perder
        // essa ponta, a tela conta a história pela metade.
        let pasta = std::env::temp_dir().join("ide-grito");
        std::fs::remove_dir_all(&pasta).ok();
        std::fs::create_dir_all(&pasta).unwrap();
        let mut comando = Command::new("cmd");
        comando
            .current_dir(&pasta)
            .args(["/c", "echo nao achei o pacote 1>&2"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let filho = comando.spawn().expect("o `cmd` existe");
        let colhida = colher(filho, Portador::Tsc, &pasta, |_| {});
        assert!(colhida.stderr.contains("nao achei o pacote"), "{:?}", colhida.stderr);
        assert_eq!(colhida.saida().as_deref(), Some("nao achei o pacote"));
        assert!(!colhida.sem_laudo(), "grito sem fala crua não é impostor");
        std::fs::remove_dir_all(&pasta).ok();
    }

    #[test]
    fn o_corte_do_eco_nao_cai_no_meio_de_um_acento() {
        // Duas pontas do mesmo teto: ele existe para o rodapé não crescer sem fim,
        // e um corte em byte que não abre caractere panicaria a thread da colheita
        // — o preço seria perder o eco inteiro, o único texto que explica a falha.
        // A fixture é montada para o corte cair no MEIO do `€`: 12.000 bytes antes,
        // três do sinal, e o resto depois.
        let eco = format!("{}€{}", "x".repeat(12_000), "y".repeat(11_998));
        assert_eq!(eco.len(), 24_001, "a fixture precisa passar do teto");
        let podado = podar(&eco);
        assert!(podado.starts_with('€'), "o corte abriu o sinal: {:?}", &podado[..6]);
        assert!(eco.ends_with(&podado), "o que fica é o fim do eco");
        assert_eq!(podar("erro curto\n"), "erro curto\n", "corrida pequena sai inteira");
    }
}
