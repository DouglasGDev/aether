//! A rota que põe o `opencode` de fora trabalhar com a placa do Aether.
//!
//! O pedido foi duplo, e os dois lados têm de existir para a frase fazer sentido.
//! Um lado é esta rota: escolher `opencode` numa conversa faz o turno atravessar o
//! servidor do `opencode`, que traz o próprio laço de agente — as ferramentas dele,
//! os sessões filhas, o plano dele. O outro lado é a ponte
//! ([`crate::ai::ponte`]): o `opencode` não tem modelo próprio, e o provedor que
//! esta rota injeta na config dele é o motor local do Aether, publicado na forma da
//! OpenAI. Sem a ponte, a rota seria um agente sem placa; sem a rota, a ponte seria
//! uma porta que ninguém bate.
//!
//! # O que é instalado, e onde
//!
//! A regra da casa é a do instalador MCP: um `node_modules` do aplicativo, nunca
//! global e nunca no disco do usuário. A rota, portanto, só escreve na pasta que o
//! aplicativo ganhou na abertura (`<dados locais>/opencode`).
//!
//! Antes de instalar qualquer coisa ela procura, e a procura é por caminhos fixos —
//! a raiz do aplicativo, o `PATH` e as pastas onde os instaladores conhecidos deixam
//! o binário (`casas_conhecidas`). Varredura de disco atrás de um executável não é
//! descoberta, é bisbilhotice. Não achando, ela instala sozinha na abertura
//! (`Maquina::garantir`): pelo npm, ou sem Node pelo release oficial.
//!
//! # O conserto que a rota faz de fato
//!
//! Medido nesta máquina: `%AppData%/npm/opencode` existe e responde com um erro em
//! vez de um número — o pacote `opencode-ai` traz um `bin/opencode.exe` de 479 bytes
//! que o próprio postinstall substitui pelo binário real, e quando o postinstall não
//! roda o shim fica sendo o placeholder. O binário verdadeiro já está no disco, um
//! andar abaixo: `node_modules/opencode-<so>-<arco>/bin/opencode.exe`.
//!
//! Então «reparar» aqui não é escrever em pasta de ninguém: é achar o binário que já
//! existe e usá-lo pelo caminho, em vez do shim que aponta para o placeholder. A
//! rota faz isto sozinha e diz o que achou — Copiar por cima do `npm` global seria
//! mexer na instalação de fora sem necessidade.
//!
//! # O servidor filho
//!
//! `opencode serve` é um processo que escuta e tem a chave de uma conversa que
//! ninguém mais tem. Ele nasce com `kill_on_drop`, com senha sorteada, com
//! atualizações automáticas desligadas e com a config injetada por variável de
//! ambiente — `OPENCODE_CONFIG_CONTENT` se soma à config do usuário sem tocar no
//! arquivo dele, que é o único jeito de apontar o provedor para a ponte sem editar
//! o `opencode.jsonc` de fora.

use crate::ai::engine::{Emission, Gerador, Generation, Prompt, SamplingParams, StopReason};
use crate::ai::ponte;
use crate::ai::provedores::{Chegada, aguardar};
use crate::idiomas::tr;
use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use crate::state::trava_estado;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

/// O pacote npm que traz o `opencode`.
pub const PACOTE: &str = "opencode-ai";

/// A versão que a rota instala. É a medida: as variáveis de ambiente, o `serve` e a
/// config injetada foram lidos na superfície desta, e é também o `latest` do npm em
/// 2026-12-14. O GitHub já publica uma linha 2.x; instalar sem número traria o que
/// ninguém mediu.
pub const VERSAO: &str = "1.19.6";

/// A pasta do aplicativo onde a rota instala, quando instala.
pub const PASTA: &str = "opencode";

/// Quanto esperar um `--version` responder. Um binário que não fala em três
/// segundos não está instalado de um jeito que a rota possa usar.
const PRAZO_VERSAO: Duration = Duration::from_secs(3);

/// Quanto esperar o `models --verbose` responder. É o binário sozinho despejando o
/// catálogo que ele carrega — medido nesta máquina, 439 modelos em pouco mais de um
/// segundo. Vinte segundos é o dobro do que ele levou, e um catálogo que não vem nesse
/// prazo não é um catálogo atrasado: é o processo errado.
const PRAZO_CATALOGO: Duration = Duration::from_secs(20);

/// Quantos candidatos gratuitos a sonda chega a tentar num clique. Cada um é um turno
/// de verdade, pago em segundos de rede, e um teto é o que separa «procurar o que
/// responde» de varrer o catálogo inteiro sem ninguém pedir.
const SONDAS: usize = 3;

/// Quanto esperar um candidato responder a sonda. Um modelo gratuito que precisa de mais
/// que isto para dizer uma palavra não é uma resposta para a pessoa estar esperando.
const PRAZO_SONDA: Duration = Duration::from_secs(45);

/// O pedido que a sonda faz. Não passa por `tr` porque não é texto de tela: é a frase
/// endereçada ao modelo, e o que ela tem de produzir é uma resposta qualquer — a sonda
/// prova que o par `provedor/modelo` responde por aquela chave, não que ele sabe algo.
const SONDA: &str = "Reply with exactly one word.";

/// Quanto esperar o servidor aceitar a primeira conexão. Ele sobe o servidor HTTP
/// depois de ler a config, e um número grande aqui só faria a tela esperar.
const PRAZO_SERVIDOR: Duration = Duration::from_secs(20);

/// Quanto esperar um filho que já estava de pé responder o teste de vida. Errar aqui
/// tem dois custos desiguais: cortar cedo demais derruba um servidor são — e com ele a
/// sessão que o `opencode` vinha mantendo —, enquanto esperar demais só atrasa o turno
/// em que a porta já estava morta. Cinco segundos é o teto de um pedido local que não
/// precisa subir servidor: o `/config` de um filho são responde antes disso.
const PRAZO_VIDA: Duration = Duration::from_secs(5);

/// Quanto esperar um pedido de *controle* do filho: o abort que manda parar a sessão
/// e o corpo do `POST /message` quando o fluxo já disse o que tinha. Nenhum deles
/// muda a resposta que a pessoa lê, e esperar por um filho travado é prender a janela
/// do aplicativo por educação.
const PRAZO_CONTROLE: Duration = Duration::from_secs(5);

/// Quantas linhas da saída do filho a máquina guarda. Um processo que escreve num
/// tubo cheio trava, então as linhas têm de ser lidas sempre — e um teto é o que
/// permite lê-las sem que a rota vire um arquivo de log.
const LINHAS_DA_SAIDA: usize = 40;

/// A variável onde a config injetada entra. Nome oficial do `opencode`, lido na
/// superfície medida do binário 1.19.6.
const VAR_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";
const VAR_SENHA: &str = "OPENCODE_SERVER_PASSWORD";
const VAR_ATUALIZAR: &str = "OPENCODE_DISABLE_AUTOUPDATE";

/// Onde a rota está, ditado pelo estado do binário. Uma palavra de máquina, não
/// frase: a frase sai do idioma na hora de mostrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Situacao {
    /// Nenhum executável encontrado nos caminhos que a rota olha.
    Ausente,
    /// Existe um, mas ele não serve: é o shim sem postinstall, ou não responde.
    Quebrado,
    /// Existe um que responde um número de versão, e é ele que a rota usa.
    Pronto,
}

/// Por que o que existe não serve. Caso, não frase, pelo mesmo motivo do enum
/// acima: o teste compara o caso e a tela monta a frase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quebra {
    /// O processo não abriu (falta uma DLL, é texto em vez de PE, permissão).
    NaoRoda,
    /// O binário respondeu a reclamação do postinstall não executado.
    PosInstalacao,
    /// Respondeu qualquer coisa que não é um número de versão.
    SemVersao,
}

/// O que a tela lê: onde a rota está e o que ela faria a seguir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Descoberta {
    pub situacao: Situacao,
    /// O binário que a rota usaria — o real, não o shim que está no `PATH`.
    pub caminho: Option<String>,
    pub versao: Option<String>,
    /// O motivo da recusa, quando há.
    pub quebra: Option<Quebra>,
    /// A pasta onde `instalar` escreveria, sempre dita: a tela precisa dizer onde
    /// vai mexer antes de a pessoa autorizar mexer.
    pub raiz: String,
}

/// A pasta do pacote para esta plataforma, no nome que o npm usa.
///
/// É o nome que o `opencode-ai` declara em `optionalDependencies`; a rota não
/// adivinha um architecture table nova, ela repete o que o próprio pacote nomeia.
fn pacote_da_plataforma() -> &'static str {
    if cfg!(target_os = "windows") {
        if cfg!(target_arch = "aarch64") {
            return "opencode-windows-arm64";
        }
        return "opencode-windows-x64";
    }
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            return "opencode-darwin-arm64";
        }
        return "opencode-darwin-x64";
    }
    if cfg!(target_arch = "aarch64") {
        return "opencode-linux-arm64";
    }
    "opencode-linux-x64"
}

/// O nome do arquivo executável nesta plataforma.
fn nome_do_binario() -> &'static str {
    if cfg!(target_os = "windows") { "opencode.exe" } else { "opencode" }
}

/// Os caminhos onde a rota procura, na ordem em que eles vencem.
///
/// A raiz do aplicativo vem antes do `PATH` por um motivo prático: o que o Aether
/// instalou é conhecido, pequeno e não compete com a instalação global de alguém.
/// Depois vêm os candidatos de fora, e cada um deles arrasta o irmão da plataforma
/// — é dele que o conserto sai.
///
/// Um caminho apontado pela pessoa vence todos eles, e por um motivo que não é de
/// gosto: medir nesta máquina mostrou o binário verdadeiro a 213 megabytes já instalado
/// num `node_modules` de fora. Quem aponta um executável que responde versão não tem
/// de baixá-lo de novo, e a procura continua depois dele justamente para o apontamento
/// velho não esconder o que funciona.
fn candidatos(raiz: &Path, apontado: &str) -> Vec<PathBuf> {
    let mut lista = Vec::new();
    let mut empurra = |p: PathBuf| {
        if !lista.iter().any(|ja: &PathBuf| ja == &p) {
            lista.push(p);
        }
    };
    let apontado = apontado.trim();
    if !apontado.is_empty() {
        empurra(PathBuf::from(apontado));
    }
    // Os quatro lugares onde um `opencode` mora, na ordem em que eles são mais
    // nossos e menos de fora.
    //
    // O terceiro não é decoração: medido nesta máquina, o npm aninhou o pacote de
    // plataforma dentro do próprio `opencode-ai` — `node_modules/opencode-ai/
    // node_modules/opencode-windows-x64/bin/opencode.exe` — e é exatamente ali que o
    // binário de 213 megabytes está enquanto o shim do pacote-mãe responde o erro do
    // postinstall. Uma lista de dois caminhos acharia o placeholder e chamaria aquilo
    // de «não instalado».
    let binarios = |no: &Path| -> [PathBuf; 4] {
        let pacote = no.join("node_modules").join(PACOTE);
        [
            no.join("bin").join(nome_do_binario()),
            pacote.join("bin").join(nome_do_binario()),
            pacote
                .join("node_modules")
                .join(pacote_da_plataforma())
                .join("bin")
                .join(nome_do_binario()),
            no.join("node_modules")
                .join(pacote_da_plataforma())
                .join("bin")
                .join(nome_do_binario()),
        ]
    };
    for caminho in binarios(raiz) {
        empurra(caminho);
    }
    // O `PATH`, lido como o sistema o lê. `split_paths` cuida do separador, que é
    // ponto-e-vírgula aqui e dois-pontos em todo o resto.
    if let Some(p) = std::env::var_os("PATH") {
        for pasta in std::env::split_paths(&p) {
            if pasta.as_os_str().is_empty() {
                continue;
            }
            empurra(pasta.join(nome_do_binario()));
            // O shim do npm no Windows é um `.cmd` ao lado do `node_modules` do
            // prefixo: é o mesmo quarteto acima, relativo à pasta do `PATH`.
            for caminho in binarios(&pasta) {
                empurra(caminho);
            }
        }
    }
    // Os lugares onde os instaladores conhecidos deixam o binário e que não precisam
    // estar no `PATH` de quem abriu o aplicativo por um atalho. Medido nesta máquina:
    // `~/.opencode/bin`, do instalador oficial, fora do `PATH` do usuário.
    let casa = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    for pasta in casas_conhecidas(casa.as_deref(), roaming.as_deref()) {
        empurra(pasta.join(nome_do_binario()));
        for caminho in binarios(&pasta) {
            empurra(caminho);
        }
    }
    lista
}

/// As pastas de instalação conhecidas, a partir da casa do usuário. Lista fixa, não
/// procura: o instalador oficial, o global do npm, bun, scoop e os `bin` de usuário
/// de Linux e macOS.
fn casas_conhecidas(casa: Option<&Path>, roaming: Option<&Path>) -> Vec<PathBuf> {
    let mut lista = Vec::new();
    if let Some(casa) = casa {
        lista.push(casa.join(".opencode").join("bin"));
        lista.push(casa.join(".bun").join("bin"));
        if cfg!(windows) {
            lista.push(casa.join("scoop").join("shims"));
        } else {
            lista.push(casa.join(".local").join("bin"));
            lista.push(casa.join(".npm-global").join("bin"));
        }
    }
    if cfg!(windows) {
        if let Some(roaming) = roaming {
            lista.push(roaming.join("npm"));
        }
    } else {
        lista.push(PathBuf::from("/usr/local/bin"));
        lista.push(PathBuf::from("/opt/homebrew/bin"));
    }
    lista
}

/// O número de versão que a saída de `--version` devolve, se ela devolve algum.
///
/// Sem regex e sem depender de frase nenhuma: versão é uma palavra feita de dígitos
/// e pontos, com ponto no meio e pelo menos dois dígitos. Um rótulo antes dela
/// (`opencode 1.20.0`) é tolerado; um número solto (`3`) não é versão, é contador de
/// qualquer coisa — e um binário que não disse nada não pode ser dado por pronto.
fn versao_na_saida(saida: &str) -> Option<String> {
    for linha in saida.lines() {
        for palavra in linha.split_whitespace() {
            let texto = palavra.trim_start_matches('v');
            let digitos = texto.chars().filter(|c| c.is_ascii_digit()).count();
            let valida = digitos >= 2
                && texto.contains('.')
                && texto.chars().all(|c| c.is_ascii_digit() || c == '.')
                && !texto.starts_with('.')
                && !texto.ends_with('.');
            if valida {
                return Some(texto.to_string());
            }
        }
    }
    None
}

/// O veredito de um candidato: rodou e disse a versão, ou disse por que não.
enum Ensaio {
    Pronta(String),
    Quebrada(Quebra),
}

/// Tenta o candidato e diz o que saiu.
///
/// Os três modos de fracasso são separados de propósito. `NaoRoda` é um arquivo que
/// o sistema não consegue executar; `PosInstalacao` é o placeholder do pacote — e é
/// o único caso em que o binário verdadeiro costuma estar a um andar de distância, o
/// que faz da recusa um caminho para o conserto e não um beco.
async fn ensaiar(caminho: &Path) -> Ensaio {
    let mut cmd = Command::new(caminho);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.

    // O `spawn` é síncrono: o que tem prazo aqui é a resposta do processo, não a
    // criação dele. Um filho que não responde ao prazo é morto pelo `kill_on_drop`
    // quando a espera cai — que é o que evita um `opencode.exe` de 213 megabytes
    // dono de uma porta depois que a janela fechou.
    let Ok(filho) = cmd.kill_on_drop(true).spawn() else {
        return Ensaio::Quebrada(Quebra::NaoRoda);
    };
    let Ok(Ok(saida)) = tokio::time::timeout(PRAZO_VERSAO, filho.wait_with_output()).await
    else {
        return Ensaio::Quebrada(Quebra::NaoRoda);
    };
    let stdout = String::from_utf8_lossy(&saida.stdout).to_string();
    if let Some(numero) = versao_na_saida(&stdout) {
        return Ensaio::Pronta(numero);
    }
    if !saida.status.success() {
        let stderr = String::from_utf8_lossy(&saida.stderr).to_lowercase();
        // A palavra vem do texto do próprio pacote, e é a única parte estável da
        // frase: o resto é explicação para gente, que muda entre versões.
        if stderr.contains("postinstall") {
            return Ensaio::Quebrada(Quebra::PosInstalacao);
        }
        return Ensaio::Quebrada(Quebra::NaoRoda);
    }
    Ensaio::Quebrada(Quebra::SemVersao)
}

/// Onde a rota está nesta máquina.
///
/// Percorre os candidatos na ordem e para no primeiro que responde um número. Um
/// candidato quebrado não encerra a procura — é justamente o caso medido: o shim do
/// `PATH` responde o erro e o binário da plataforma, logo abaixo, responde a versão.
/// A primeira quebra encontrada volta como evidência quando nenhum serve.
pub async fn descobrir(raiz: &Path, apontado: &str) -> Descoberta {
    let mut primeira: Option<(PathBuf, Quebra)> = None;
    for caminho in candidatos(raiz, apontado) {
        if !caminho.exists() {
            continue;
        }
        match ensaiar(&caminho).await {
            Ensaio::Pronta(versao) => {
                return Descoberta {
                    situacao: Situacao::Pronto,
                    caminho: Some(caminho.display().to_string()),
                    versao: Some(versao),
                    quebra: None,
                    raiz: raiz.display().to_string(),
                };
            }
            Ensaio::Quebrada(q) => {
                if primeira.is_none() {
                    primeira = Some((caminho, q));
                }
            }
        }
    }
    match primeira {
        Some((caminho, quebra)) => Descoberta {
            situacao: Situacao::Quebrado,
            caminho: Some(caminho.display().to_string()),
            versao: None,
            quebra: Some(quebra),
            raiz: raiz.display().to_string(),
        },
        None => Descoberta {
            situacao: Situacao::Ausente,
            caminho: None,
            versao: None,
            quebra: None,
            raiz: raiz.display().to_string(),
        },
    }
}

/// O arquivo do release oficial para esta plataforma: o mesmo nome do pacote npm de
/// plataforma, com a extensão que o release usa (zip no Windows e macOS, tar.gz no
/// Linux).
fn arquivo_do_release() -> String {
    let extensao = if cfg!(target_os = "linux") { "tar.gz" } else { "zip" };
    format!("{}.{extensao}", pacote_da_plataforma())
}

/// `a` vem antes de `b`, número a número. Um pedaço que não é número conta zero.
fn mais_velha(a: &str, b: &str) -> bool {
    let numeros = |v: &str| -> Vec<u64> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    numeros(a) < numeros(b)
}

/// Não é `--global`, e a versão vai escrita: ver [`VERSAO`].
fn argumentos_do_npm(raiz: &Path) -> Vec<String> {
    vec![
        "install".to_string(),
        "--prefix".to_string(),
        raiz.display().to_string(),
        "--no-audit".to_string(),
        "--no-fund".to_string(),
        format!("{PACOTE}@{VERSAO}"),
    ]
}

fn url_do_release() -> String {
    format!(
        "https://github.com/anomalyco/opencode/releases/download/v{VERSAO}/{}",
        arquivo_do_release()
    )
}

/// O `tar` do sistema. No Windows é o bsdtar de `System32`, que abre zip — chamado
/// pelo caminho, nunca pelo `PATH`, onde o `tar` do Git Bash não abre zip.
fn tar_do_sistema() -> PathBuf {
    if cfg!(windows) {
        let sistema = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        return PathBuf::from(sistema).join("System32").join("tar.exe");
    }
    PathBuf::from("tar")
}

/// Baixa o binário do release oficial para `<raiz>/bin`, o primeiro lugar que a
/// procura olha. O arquivo baixado sai do disco ao fim, dê certo ou não.
async fn baixar_release(raiz: &Path, cancel: &AtomicBool, on_line: &mut impl FnMut(&str)) -> Result<()> {
    let destino = raiz.join("bin");
    std::fs::create_dir_all(&destino).with_context(|| {
        tr("erros.opencodePasta", &[("caminho", &destino.display().to_string())])
    })?;
    let pacote = raiz.join(arquivo_do_release());
    let resultado = async {
        let falha = |e: &dyn std::fmt::Display| {
            anyhow!(tr("erros.opencodeBaixar", &[("url", &url_do_release()), ("detalhe", &e.to_string())]))
        };
        let cliente = reqwest::Client::builder()
            .user_agent(concat!("Aether/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| falha(&e))?;
        let resposta = cliente
            .get(url_do_release())
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| falha(&e))?;
        let total = resposta.content_length().unwrap_or(0);
        let mut arquivo = std::fs::File::create(&pacote).map_err(|e| falha(&e))?;
        let mut fluxo = resposta.bytes_stream();
        let mut feito = 0u64;
        let mut ultimo = Instant::now();
        while let Some(pedaco) = fluxo.next().await {
            if cancel.load(Ordering::SeqCst) {
                bail!(tr("erros.pedidoCancelado", &[]));
            }
            let pedaco = pedaco.map_err(|e| falha(&e))?;
            std::io::Write::write_all(&mut arquivo, &pedaco).map_err(|e| falha(&e))?;
            feito += pedaco.len() as u64;
            if ultimo.elapsed() >= Duration::from_millis(500) || feito == total {
                ultimo = Instant::now();
                on_line(&tr(
                    "opencode.baixando",
                    &[
                        ("feito", &(feito / 1_048_576).to_string()),
                        ("total", &(total / 1_048_576).to_string()),
                    ],
                ));
            }
        }
        drop(arquivo);
        on_line(&tr("opencode.extraindo", &[]));
        let mut tar = Command::new(tar_do_sistema());
        tar.arg("-xf").arg(&pacote).arg("-C").arg(&destino).stdin(Stdio::null());
        #[cfg(windows)]
        tar.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.
        let saida = tar.output().await.map_err(|e| falha(&e))?;
        if !saida.status.success() {
            return Err(falha(&String::from_utf8_lossy(&saida.stderr)));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let binario = destino.join(nome_do_binario());
            std::fs::set_permissions(&binario, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| falha(&e))?;
        }
        Ok(())
    }
    .await;
    std::fs::remove_file(&pacote).ok();
    resultado
}

/// Instala o pacote na raiz do aplicativo e devolve o que a procura achou depois.
///
/// Não é `--global`: a mesma regra do `node_modules` do aplicativo que o instalador
/// MCP obedece. O `--ignore-scripts` não é passado, que é justamente o que deixa o
/// postinstall do próprio pacote trazer o binário da plataforma; se ainda assim o
/// pacote vier pelo irmão de plataforma, `descobrir` encontra o binário dele.
pub async fn instalar(
    raiz: &Path,
    apontado: &str,
    cancel: &AtomicBool,
    mut on_line: impl FnMut(&str),
) -> Result<Descoberta> {
    std::fs::create_dir_all(raiz).with_context(|| {
        tr("erros.opencodePasta", &[("caminho", &raiz.display().to_string())])
    })?;
    // O npm primeiro, porque é o caminho que já tem conserto conhecido; sem Node, ou
    // com o npm recusando, o binário do release oficial. Quem não tem Node não pode
    // ficar sem a rota por causa de uma ferramenta que ele nunca pediu.
    let pelo_npm = async {
        let node = crate::mcp::instalador::localizar_node()?;
        let cli = crate::mcp::instalador::npm_cli(&node)?;
        let argumentos = argumentos_do_npm(raiz);
        crate::mcp::instalador::rodar_npm(&node, &cli, &argumentos, cancel, &mut on_line).await
    }
    .await;
    if let Err(erro) = pelo_npm {
        if cancel.load(Ordering::SeqCst) {
            return Err(erro);
        }
        on_line(&tr("opencode.semNpm", &[("detalhe", &erro.to_string())]));
        baixar_release(raiz, cancel, &mut on_line).await?;
    }
    let obtida = descobrir(raiz, apontado).await;
    if obtida.situacao != Situacao::Pronto {
        return Err(anyhow!(tr(
            "erros.opencodeInstalouQuebrado",
            &[("caminho", &obtida.raiz)]
        )));
    }
    Ok(obtida)
}

// ---------------------------------------------------------------------------
// A config que a rota injeta
// ---------------------------------------------------------------------------

/// O id do modelo dentro do provedor injetado. A dupla que o `opencode` endereça é
/// `aether/local`: o provedor é a ponte, o modelo é a placa do Aether.
pub const MODELO: &str = "local";
pub const PROVEDOR: &str = ponte::PROVEDOR;

/// O pacote que o `opencode` usa para falar com um servidor no formato da OpenAI.
const PACOTE_DO_MODELO: &str = "@ai-sdk/openai-compatible";

// ---------------------------------------------------------------------------
// Os dois braços
// ---------------------------------------------------------------------------

/// O arquivo onde a rota guarda as escolhas dela própria.
///
/// Não é o cadastro de provedores de propósito: `visao.json` responde «quem responde ao
/// turno», e este responde «o que essa resposta usa». A mesma decisão escrita em dois
/// arquivos é a tela mostrando um braço e o turno obedecendo ao outro.
pub const ARQUIVO: &str = "opencode.json";

/// De onde vem a resposta quando o turno escolhe o `opencode`.
///
/// Os dois braços aparecem na tela e nenhum cai no outro por conta própria. Um pedido no
/// braço grátis que o provedor de fora recusa devolve a recusa — o que faria sentido como
/// conveniência e faria a pessoa acreditar que respondeu a placa dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Braco {
    /// `aether/local`: o agente de fora pergunta à ponte e os pesos desta máquina
    /// respondem. Nada sai pela rede.
    #[default]
    Placa,
    /// O melhor modelo gratuito que o próprio binário anuncia, respondendo de fora.
    /// Tráfego para fora, escolhido explicitamente.
    Gratis,
}

impl Braco {
    /// A palavra que o arquivo guarda e que o teste compara. Frase é do idioma, na tela.
    pub fn em_palavra(self) -> &'static str {
        match self {
            Braco::Placa => "placa",
            Braco::Gratis => "gratis",
        }
    }

    /// Aceita só as duas palavras da casa. Uma escolha escrita torto volta como recusa
    /// dita, e não como o outro braço — errar o braço por um caractere é a pior das
    /// quedas silenciosas, porque a resposta continua chegando.
    pub fn de_palavra(texto: &str) -> Option<Self> {
        match texto.trim().to_ascii_lowercase().as_str() {
            "placa" => Some(Self::Placa),
            "gratis" => Some(Self::Gratis),
            _ => None,
        }
    }
}

/// A dupla que um pedido nomeia: `providerID` e o id do modelo dentro dele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alvo {
    pub provedor: String,
    pub modelo: String,
}

impl Alvo {
    /// A placa: o provedor é a ponte, o modelo é o motor local. É o par que a config
    /// injetada declara, e por existir sempre é o único que não precisa de censo.
    pub fn placa() -> Self {
        Self { provedor: PROVEDOR.to_string(), modelo: MODELO.to_string() }
    }

    /// Um id no formato que o censo escreve: `provedor/modelo`.
    ///
    /// A divisão é no **primeiro** diagonal porque o `modelID` de fora tem diagonais
    /// dentro — medido nesta máquina, o cabeçalho `openrouter/nvidia/nemotron-3.5-lightning:free`
    /// é o par `openrouter` + `nvidia/nemotron-3.5-lightning:free`. Cortar no último
    /// diagonal daria o provedor `nvidia`, que não existe em lugar nenhum.
    pub fn de_id(id: &str) -> Option<Self> {
        let (provedor, modelo) = id.trim().split_once('/')?;
        if provedor.is_empty() || modelo.is_empty() {
            return None;
        }
        Some(Self { provedor: provedor.to_string(), modelo: modelo.to_string() })
    }

    /// O par que o braço nomeia. No braço grátis sem id resolvido a resposta é a recusa,
    /// e não o par da placa: pedir de fora e obter da GPU é exatamente a troca muda que
    /// o dono proibiu.
    pub fn do_braco(braco: Braco, id: &str) -> Result<Self> {
        match braco {
            Braco::Placa => Ok(Self::placa()),
            Braco::Gratis => {
                Self::de_id(id).ok_or_else(|| anyhow!(tr("erros.opencodeSemModeloGratis", &[])))
            }
        }
    }
}

/// As escolhas da rota: qual braço responde, qual modelo grátis o censo elegeu e o
/// executável apontado pela pessoa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferencias {
    pub braco: Braco,
    /// `provedor/modelo` escolhido no censo e provado pela sonda. Vazio até alguém
    /// procurar — ou até um binário responder o catálogo.
    pub modelo: String,
    /// Caminho de um `opencode` que já existe na máquina. Vazio é a procura de casa.
    pub binario: String,
}

impl Default for Preferencias {
    fn default() -> Self {
        // A placa é a escolha de casa: um arquivo ausente não pode mandar tráfego para
        // fora sem alguém ter pedido.
        Self { braco: Braco::Placa, modelo: String::new(), binario: String::new() }
    }
}

/// Lê as escolhas. Ausente, ilegível ou torto é o padrão da casa — a mesma regra do
/// cadastro: um JSON quebrado não apaga a escolha de ninguém, só volta para onde nada
/// sai pela rede.
pub fn carregar_preferencias(caminho: &Path) -> Preferencias {
    let Ok(texto) = std::fs::read_to_string(caminho) else {
        return Preferencias::default();
    };
    let Ok(bruto) = serde_json::from_str::<Value>(&texto) else {
        return Preferencias::default();
    };
    let braco = match bruto.get("braco").and_then(Value::as_str) {
        Some(palavra) => Braco::de_palavra(palavra).unwrap_or_default(),
        None => Braco::default(),
    };
    let texto_de = |campo: &str| -> String {
        bruto
            .get(campo)
            .and_then(Value::as_str)
            .map(|t| t.trim().to_string())
            .unwrap_or_default()
    };
    // Um braço grátis sem modelo é a recusa honesta no turno, mas o arquivo pode estar
    // no meio de um censo interrompido; o modelo então é lido do que ele diz, e a
    // escolha de braço continua valendo.
    Preferencias { braco, modelo: texto_de("modelo"), binario: texto_de("binario") }
}

/// Escrita atômica: ou o JSON inteiro está no disco, ou fica o anterior.
pub fn salvar_preferencias(caminho: &Path, preferencias: &Preferencias) -> Result<()> {
    if let Some(pai) = caminho.parent() {
        std::fs::create_dir_all(pai).map_err(|e| {
            anyhow::anyhow!(tr(
                "erros.falhaCriarPasta",
                &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
    }
    let texto = serde_json::to_string_pretty(preferencias)
        .context(tr("erros.falhaSalvarConfig", &[]))?;
    let temporario = caminho.with_extension("json.tmp");
    std::fs::write(&temporario, &texto).with_context(|| {
        tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
    })?;
    std::fs::rename(&temporario, caminho).with_context(|| {
        tr("erros.falhaSubstituirConfig", &[("caminho", &caminho.display().to_string())])
    })?;
    Ok(())
}

/// A config injetada, como objeto.
///
/// A chave não aparece aqui: o valor é `{env:AETHER_PONTE_TOKEN}` e o `opencode` lê
/// a variável que o filho recebeu no ambiente. É o mesmo acordo do `mcp.json`, que
/// guarda `${AETHER_MCP_TOKEN}` em vez da chave — um segredo escrito num JSON que a
/// folha de ações, um log ou uma tela copiariam deixa de ser segredo.
///
/// O `baseURL` já vem com `/v1`: a ponte publica o endereço com o caminho, e um
/// provedor que somasse outro `/v1` bateria em `/v1/v1`.
fn config_injetada(base: &str, contexto: usize, saida: usize) -> Value {
    json!({
        "provider": {
            PROVEDOR: {
                "npm": PACOTE_DO_MODELO,
                "name": "Aether",
                "options": {
                    "baseURL": base,
                    "apiKey": format!("{{env:{}}}", ponte::VARIAVEL_TOKEN),
                },
                "models": {
                    MODELO: {
                        "name": "Aether (placa local)",
                        "limit": { "context": contexto, "output": saida },
                    }
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// O catálogo que o próprio binário anuncia
// ---------------------------------------------------------------------------

/// Um modelo anunciado por `opencode models --verbose`.
///
/// Só os campos que decidem a escolha: o censo medido nesta máquina devolve 439 modelos
/// com mais de uma dezena de chaves cada, e nada das outras muda o que o pedido manda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modelo {
    /// `provedor/modelo` — a forma que o censo escreve e a que o pedido endereça.
    pub id: String,
    pub contexto: usize,
    pub saida: usize,
    /// Se o modelo declara chamada de ferramenta. Sem isto o laço do aplicativo não
    /// laça: um modelo que só escreve texto *descreveria* a ferramenta em vez de chamar,
    /// e a conversa pareceria viva enquanto nada acontece.
    pub ferramentas: bool,
    /// `status == "active"`. Um `beta` não é cortado — medido nesta máquina, o maior dos
    /// gratuitos disponíveis é justamente um `beta` —, mas ele entra depois dos ativos.
    pub ativo: bool,
    /// Custo anunciado zero nas duas pontas. Preço não dito não é preço zero: um modelo
    /// sem bloco `cost` não pode ser escolhido como o gratuito.
    pub gratis: bool,
}

/// A conta que a tela mostra depois de um censo. Um número sem censo seria a tela
/// escolhendo um modelo que ninguém contou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Censo {
    /// O que o binário anunciou, pagos incluídos.
    pub vistos: usize,
    pub gratis: usize,
    /// Gratuitos que servem ao laço: grátis **e** com ferramentas.
    pub uteis: usize,
    /// O escolhido pelo ranking. `None` é o censo dizendo em voz alta que não há o que
    /// escolher, e não uma escolha inventada.
    pub escolha: Option<String>,
}

/// O que um candidato respondeu à sonda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tentativa {
    pub id: String,
    /// Se o modelo devolveu texto. `false` é o que a tela mostra como recusa, com o
    /// motivo do lado — uma sonda que falha calada seria a pessoa escolhendo um braço que
    /// não responde sem saber qual deles não respondeu.
    pub ok: bool,
    pub motivo: Option<String>,
}

/// O veredito de sondar os gratuitos: qual ficou e o que foi tentado até lá.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prova {
    pub modelo: Option<String>,
    pub tentativas: Vec<Tentativa>,
}

/// O preço anunciado de uma ponta, dito como zero. Ausente ou não-numérico é falso: só
/// o que o catálogo afirma de graça entra como graça.
fn preço_zero(custo: Option<&Value>, campo: &str) -> bool {
    matches!(custo.and_then(|c| c.get(campo)).and_then(Value::as_f64), Some(n) if n == 0.0)
}

/// Um bloco do censo, já parseado. A dupla `providerID` + `id` vem dentro do JSON, então
/// um modelo sem qualquer das duas não é um modelo — é um aviso formatado como bloco.
fn modelo_do_objeto(valor: &Value) -> Option<Modelo> {
    let provedor = valor.get("providerID").and_then(Value::as_str).filter(|t| !t.is_empty())?;
    let id = valor.get("id").and_then(Value::as_str).filter(|t| !t.is_empty())?;
    let custo = valor.get("cost")?;
    // Um modelo sem `limit` fica com janela zero e cai no fim da fila — ler `output` do
    // bloco de preço no lugar dele daria uma janela que é um valor em dólar.
    let vazio = Value::Null;
    let limite = valor.get("limit").unwrap_or(&vazio);
    Some(Modelo {
        id: format!("{provedor}/{id}"),
        contexto: número(Some(limite), "context"),
        saida: número(Some(limite), "output"),
        ferramentas: valor
            .get("capabilities")
            .and_then(|c| c.get("toolcall"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ativo: valor.get("status").and_then(Value::as_str) == Some("active"),
        gratis: preço_zero(Some(custo), "input") && preço_zero(Some(custo), "output"),
    })
}

/// Os modelos que a saída do censo carrega.
///
/// O recorte é pelo par de chaves na coluna zero e não pela linha de cabeçalho: o
/// `opencode` imprime `provedor/modelo` antes de cada bloco, mas o JSON do bloco já tem
/// as duas pontas nomeadas, e um aviso do próprio binário solto entre blocos não pode
/// virar modelo. Medido nesta máquina: 439 blocos, 439 modelos lidos.
pub fn modelos_na_saida(texto: &str) -> Vec<Modelo> {
    let mut lista = Vec::new();
    let mut corpo: Option<Vec<String>> = None;
    for linha in texto.lines() {
        match &mut corpo {
            None => {
                if linha == "{" {
                    corpo = Some(vec![linha.to_string()]);
                }
            }
            Some(bloco) => {
                bloco.push(linha.to_string());
                if linha == "}" {
                    let texto = corpo.take().unwrap_or_default().join("\n");
                    if let Ok(valor) = serde_json::from_str::<Value>(&texto) {
                        if let Some(modelo) = modelo_do_objeto(&valor) {
                            lista.push(modelo);
                        }
                    }
                }
            }
        }
    }
    lista
}

/// A chave de ranking de um gratuito: ativo antes de beta, e dentro de cada grupo a
/// janela maior — que é o que decide quantas voltas de ferramenta o laço aguenta.
fn altura(modelo: &Modelo) -> (u8, usize, usize) {
    (u8::from(modelo.ativo), modelo.contexto, modelo.saida)
}

/// Os gratuitos que servem ao laço, do melhor para o pior.
pub fn gratis_na_ordem(lista: &[Modelo]) -> Vec<&Modelo> {
    let mut ordem: Vec<&Modelo> =
        lista.iter().filter(|m| m.gratis && m.ferramentas).collect();
    ordem.sort_by(|a, b| altura(b).cmp(&altura(a)));
    ordem
}

/// O melhor gratuito anunciado, ou nada.
pub fn melhor_gratis(lista: &[Modelo]) -> Option<&Modelo> {
    gratis_na_ordem(lista).into_iter().next()
}

/// A saída crua de `opencode models --verbose`, com prazo e com console escondido.
///
/// Separada da conta porque a sonda precisa da ordem inteira dos candidatos e o censo
/// precisa só dos totais: os dois leem o mesmo processo, e rodá-lo duas vezes para
/// responder um clique seria fazer a pessoa esperar o dobro por metade da resposta.
async fn saida_do_catalogo(binario: &Path) -> Result<String> {
    let mut cmd = Command::new(binario);
    cmd.arg("models")
        .arg("--verbose")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let filho = cmd.kill_on_drop(true).spawn().map_err(|e| {
        anyhow!(tr("erros.opencodeCatalogo", &[("detalhe", &e.to_string())]))
    })?;
    let Ok(Ok(saida)) = tokio::time::timeout(PRAZO_CATALOGO, filho.wait_with_output()).await
    else {
        return Err(anyhow!(tr("erros.opencodeCatalogo", &[("detalhe", "prazo")])));
    };
    Ok(String::from_utf8_lossy(&saida.stdout).to_string())
}

/// Roda o censo no binário e conta.
///
/// Medido nesta máquina em 13/12/2026: o `opencode.exe` do censo abriu uma conexão
/// `Established` para `104.18.11.66:443` nos 2,1 s do pedido, e devolveu 564 131 bytes /
/// 30 375 linhas. O catálogo vem do registro de modelos, não do pacote — é mais um motivo
/// para o censo rodar só no braço grátis (`opencode.rs:2604`), que já autorizou tráfego de
/// fora: chamá-lo na placa mandaria um pedido para fora num braço que promete o contrário.
pub async fn catalogar(binario: &Path) -> Result<Censo> {
    Ok(censo_da_saida(&saida_do_catalogo(binario).await?))
}

/// A eleição que o censo pode fazer: só no vazio. Devolve o id a gravar, ou `None`
/// quando não há o que gravar.
///
/// O censo ranqueia o que a conta anuncia hoje, e a `escolha` dele é o topo desse
/// ranking — não uma resposta sobre o modelo que a pessoa escolheu. Fixá-lo em cima de
/// uma escolha gravada seria a máquina trocando o par da rota por um que ninguém pediu,
/// e era para evitar isso que `erguer` nem corria o censo com o campo cheio: a fuga
/// escolheu o silêncio em vez do atropelo, e o custo é a tela ficar sem censo nem prova
/// justamente no caso em que alguém já escolheu algo (`ROTA.md` §14.7).
///
/// A resposta correta não é medir menos, é medir sem eleger: o censo continua contando,
/// e só escreve na preferência quando não havia nada escrito.
fn eleger_no_vazio(gravado: &str, escolha: Option<&str>) -> Option<String> {
    if gravado.trim().is_empty() {
        escolha.map(str::to_string)
    } else {
        None
    }
}

/// A conta sobre uma saída já lida. Pura para o censo ter teste sem binário nenhum.
pub fn censo_da_saida(texto: &str) -> Censo {
    let lista = modelos_na_saida(texto);
    let ordem = gratis_na_ordem(&lista);
    Censo {
        vistos: lista.len(),
        gratis: lista.iter().filter(|m| m.gratis).count(),
        uteis: ordem.len(),
        escolha: ordem.first().map(|m| m.id.clone()),
    }
}

// ---------------------------------------------------------------------------
// O servidor filho
// ---------------------------------------------------------------------------

/// O `opencode serve` que a rota levantou.
///
/// Morre junto com este valor: `kill_on_drop` é o que impede um processo de fora
/// continuando escuta numa porta com uma senha que ninguém mais conhece — o mesmo
/// resto que o encerramento do aplicativo varre nos servidores MCP.
pub struct Servidor {
    filho: Child,
    pub url: String,
    pub porta: u16,
    senha: String,
    /// O sigilo da ponte que este filho recebeu no ambiente. É ele que a volta
    /// precisa apresentar, e guardar aqui é o que faz o turno saber qual ponte a rota
    /// espera — uma ponte republicada depois não tem nada a ver com este filho.
    ponte: String,
    cliente: reqwest::Client,
}

/// Uma porta livre na placa de retorno, escolhida pelo sistema e devolvida antes de
/// o filho nascer. É o truque padrão por um motivo: perguntar ao `opencode` qual
/// porta ele pegou exigiria ler o log dele, e log é a coisa mais fácil de mudar.
async fn porta_livre() -> Result<u16> {
    let ouvinte = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| anyhow!(tr("erros.opencodePorta", &[("detalhe", &e.to_string())])))?;
    let porta = ouvinte
        .local_addr()
        .map_err(|e| anyhow!(tr("erros.opencodePorta", &[("detalhe", &e.to_string())])))?
        .port();
    drop(ouvinte);
    Ok(porta)
}

/// Bebe o tubo de um filho até ele fechar, linha por linha, no anel da máquina.
///
/// Ler não é opcional: um tubo cheio trava o processo do outro lado, e um servidor
/// bloqueado no próprio `print` continua de pé para o `try_wait` enquanto para de
/// responder. É por isso que a leitura começa no nascimento do filho e corre sozinha.
fn regar<R>(leitura: R, eco: Arc<Mutex<VecDeque<String>>>) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Send + Unpin + 'static,
{
    tokio::spawn(async move {
        let mut linhas = BufReader::new(leitura).lines();
        while let Ok(Some(linha)) = linhas.next_line().await {
            ecoa(&eco, linha);
        }
    })
}

/// Guarda uma linha do filho no anel, derrubando a mais antiga quando estoura.
///
/// O teto é o que permite ler a saída inteira sem que a rota vire um arquivo de log.
fn ecoa(eco: &Mutex<VecDeque<String>>, linha: String) {
    let mut guarda = trava_estado(eco);
    if guarda.len() >= LINHAS_DA_SAIDA {
        guarda.pop_front();
    }
    guarda.push_back(linha);
}

impl Servidor {
    /// Levanta o servidor e espera ele responder HTTP.
    ///
    /// A config vai pela variável, nunca por arquivo: somar à config do usuário é o
    /// que permite apontar o provedor para a ponte sem editar nada que seja dele.
    ///
    /// O `eco` recebe os dois tubos do filho, não só o de erro: o `serve` fala no de
    /// dentro — medido no 1.19.6, 52 bytes de banner no `stdout`, zero no `stderr`.
    pub async fn abrir(
        binario: &Path,
        ponte_base: &str,
        ponte_token: &str,
        contexto: usize,
        saida: usize,
        eco: &Arc<Mutex<VecDeque<String>>>,
    ) -> Result<Self> {
        let porta = porta_livre().await?;
        let senha = ponte::sigilo_novo()?;
        let config = config_injetada(ponte_base, contexto, saida).to_string();
        let mut cmd = Command::new(binario);
        cmd.arg("serve")
            .arg("--port")
            .arg(porta.to_string())
            .arg("--hostname")
            .arg("127.0.0.1")
            .env(VAR_SENHA, &senha)
            .env(VAR_ATUALIZAR, "1")
            .env(VAR_CONFIG, &config)
            .env(ponte::VARIAVEL_TOKEN, ponte_token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.
        let mut filho = cmd.kill_on_drop(true).spawn().map_err(|e| {
            anyhow!(tr(
                "erros.opencodeLevantar",
                &[("caminho", &binario.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
        // Um tipo por tubo, então duas chamadas: `regar` é genérico no leitor.
        if let Some(dentro) = filho.stdout.take() { regar(dentro, Arc::clone(eco)); }
        if let Some(fora) = filho.stderr.take() { regar(fora, Arc::clone(eco)); }
        let url = format!("http://127.0.0.1:{porta}");
        let mut servidor = Self {
            filho,
            url,
            porta,
            senha,
            ponte: ponte_token.to_string(),
            cliente: reqwest::Client::builder()
                .timeout(PRAZO_SERVIDOR)
                .build()
                .map_err(|e| anyhow!(tr("erros.opencodeCliente", &[("detalhe", &e.to_string())])))?,
        };
        servidor.esperar().await?;
        Ok(servidor)
    }

    /// O cabeçalho que o servidor cobra: basic auth com o usuário fixo dele.
    fn pedido(&self, metodo: reqwest::Method, caminho: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{}", self.url, caminho);
        self.cliente
            .request(metodo, url)
            .basic_auth("opencode", Some(self.senha.clone()))
    }

    /// Espera o filho responder. Uma resposta HTTP — qualquer uma — é o sinal de que
    /// o servidor está de pé: o que se quer saber aqui é «ele escuta», não «ele
    /// gostou do meu pedido».
    async fn esperar(&mut self) -> Result<()> {
        let prazo = Instant::now() + PRAZO_SERVIDOR;
        loop {
            if let Ok(Some(status)) = self.filho.try_wait() {
                return Err(anyhow!(tr(
                    "erros.opencodeCaiu",
                    &[("codigo", &status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()))]
                )));
            }
            let teste = tokio::time::timeout(
                Duration::from_secs(2),
                self.pedido(reqwest::Method::GET, "/config").send(),
            )
            .await;
            if let Ok(Ok(_)) = teste {
                return Ok(());
            }
            if Instant::now() >= prazo {
                return Err(anyhow!(tr("erros.opencodePronto", &[("url", &self.url)])));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// O filho ainda atende na porta onde nasceu?
    ///
    /// Os dois testes andam juntos porque cada um vê uma morte diferente: o
    /// `try_wait` vê o processo que já saiu, e o pedido curto vê o processo vivo que
    /// parou de responder — o Zombie que segura a porta é exatamente o caso que um
    /// turno não pode herdar. Qualquer resposta HTTP vale, a mesma regra de `esperar`:
    /// o que se quer saber é «ele escuta», não «ele gostou do meu pedido».
    pub async fn vivo(&mut self) -> bool {
        if self.filho.try_wait().ok().flatten().is_some() {
            return false;
        }
        matches!(
            tokio::time::timeout(PRAZO_VIDA, self.pedido(reqwest::Method::GET, "/config").send())
                .await,
            Ok(Ok(_))
        )
    }

    /// Derruba o filho e espera ele sair. Sem `await` no `wait` restaria um
    /// `opencode.exe` de 213 megabytes dono de uma porta.
    pub async fn fechar(mut self) -> Result<()> {
        let _ = self.filho.start_kill();
        let espera = tokio::time::timeout(Duration::from_secs(5), self.filho.wait()).await;
        let status = espera.map_err(|_atraso| anyhow!(tr("erros.opencodePararPrazo", &[])))?;
        status.map_err(|e| anyhow!(tr("erros.opencodeParar", &[("detalhe", &e.to_string())])))?;
        Ok(())
    }

    /// O que a rota precisa para falar com o filho e para reconhecê-lo na volta.
    ///
    /// Os três campos andam juntos de propósito: a volta pela ponte só é aceita para
    /// o turno que levanta o sigilo com que este filho nasceu, e um sigilo lido da
    /// ponte de agora seria outro depois de uma republicação.
    pub fn acesso(&self) -> Acesso {
        Acesso { url: self.url.clone(), senha: self.senha.clone(), ponte: self.ponte.clone() }
    }

    /// O que a tela pode saber do filho sem a senha dele. O braço que responde é uma
    /// decisão da máquina, não do processo: o mesmo filho serve os dois, e é por isto
    /// que `Servidor` não sabe dele.
    fn base(&self) -> Servindo {
        Servindo {
            url: self.url.clone(),
            porta: self.porta,
            braco: Braco::Placa,
            provedor: PROVEDOR.to_string(),
            modelo: MODELO.to_string(),
        }
    }
}

/// O endereço de um `opencode serve` filho com as duas credenciais que ele conhece.
pub struct Acesso {
    pub url: String,
    /// A senha que o filho cobra de quem chama.
    pub senha: String,
    /// O sigilo que o filho carrega para chamar a ponte de volta.
    pub ponte: String,
}

// ---------------------------------------------------------------------------
// O que o fluxo do servidor diz
// ---------------------------------------------------------------------------

/// Um pedido de permissão que o servidor fez durante o turno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pedida {
    /// O id que a linha de resposta cita (`^per`).
    pub id: String,
    /// A ferramenta pedida, na palavra do servidor.
    pub permission: String,
    /// Os padrões contra os quais ela pediria — o caminho, o comando.
    pub padroes: Vec<String>,
}

/// O que o fluxo do servidor contou sobre o turno até agora.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Andamento {
    pub texto: String,
    pub entrada: usize,
    pub saida: usize,
    pub em_cache: usize,
    pub encerrado: bool,
    pub pedida: Option<Pedida>,
    /// A classe do erro que o servidor devolveu, no nome dele. A frase sai do
    /// idioma; o nome é o que o teste compara.
    pub falha: Option<String>,
}

/// As famílias de evento que a rota lê, no nome exato que o servidor escreve.
///
/// Nomes conferidos no `OpenAPI 3.1` que o próprio binário 1.19.6 serve em `/doc`:
/// `message.part.delta` com `{sessionID, messageID, partID, field, delta}`,
/// `session.next.text.delta` com `{sessionID, assistantMessageID, textID, delta}`,
/// `session.next.step.ended` com `tokens{input, output, reasoning, cache{read, write}}`,
/// `session.idle` com `{sessionID}`, `permission.asked` com
/// `{id, sessionID, permission, patterns, metadata, always, tool}` e `session.error`.
///
/// O censo das duas voltas medidas (`scratch/probe-tokens.log`, `scratch/probe-cache.log`)
/// acrescenta o que o schema não diz: chegaram treze famílias no `/event` do 1.19.6, e a
/// rota lê três delas — `message.part.delta` (2), `message.updated` (6), `session.idle` (1) —
/// enquanto `message.part.updated` (5) e `session.updated` (4) chegam sem régua. As outras seis
/// são ruído do servidor, o maior deles `plugin.added` (45); o histograma inteiro está no log.
/// Nenhum `session.next.*`, `permission.asked` nem `session.error` chegou, e a conta do turno
/// vem de `message.updated`: as réguas de `session.next` ficam porque os nomes são do servidor.
const DELTA_LEGADO: &str = "message.part.delta";
const DELTA_NOVO: &str = "session.next.text.delta";
const FIM_DE_PASSO: &str = "session.next.step.ended";
const FIM_DE_MENSAGEM: &str = "message.updated";
const OCIOSA: &str = "session.idle";
const PERMISSAO: &str = "permission.asked";
const ERRO: &str = "session.error";

/// Quantos caracteres da frase do provedor cabem na causa de um erro.
///
/// O corpo que um gateway devolve pode ser uma página. A causa vai para o cartão e para a
/// folha do turno, e um cartão de três telas não é diagnóstico: é outro problema.
const CAUSA_MAX: usize = 400;

/// A causa de um `session.error`, dita com as palavras que o filho recebeu.
///
/// O `name` sozinho não conta nada: medido no 1.19.6 (cartão vivo de 2026-12-16,
/// `scratch/escalada-viva.log`), um provedor de fora que recusou o pedido escreveu
/// `name: "APIError"` e a resposta inteira em `data.message` — «Status code: 400, body:
/// {…}». Um cartão com a palavra «APIError» manda a pessoa procurar sozinha o que o
/// provedor disse, que é justamente o que o cartão existe para evitar.
///
/// O nome vem primeiro, e depois a frase: o nome é a classe que uma régua de contagem
/// agrupa, a frase é a causa que a pessoa lê para saber o que fazer.
fn causa_do_erro(error: &Value) -> String {
    // Duas formas chegam do filho: o objeto `{name, data{message}}` e a string solta que o
    // schema também admite. Na string não há nome separável, então ela é a causa inteira.
    if let Some(solta) = error.as_str() {
        return recortar(solta);
    }
    let nome = error.get("name").and_then(Value::as_str).unwrap_or("desconhecido");
    let frase = error
        .get("data")
        .and_then(|d| d.get("message"))
        .and_then(Value::as_str)
        .or_else(|| error.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|f| !f.is_empty());
    match frase {
        Some(frase) => format!("{nome}: {}", recortar(frase)),
        None => nome.to_string(),
    }
}

/// Colapsa o espaço e corta a frase do provedor no que cabe no cartão, sem partir
/// caractere acentuado ao meio.
fn recortar(frase: &str) -> String {
    let limpa = frase.split_whitespace().collect::<Vec<_>>().join(" ");
    let corte = limpa
        .char_indices()
        .nth(CAUSA_MAX)
        .map(|(i, _)| i)
        .unwrap_or(limpa.len());
    limpa[..corte].to_string()
}

/// Aplica um evento do `/event` ao andamento e devolve o texto novo, se houve.
///
/// O filtro por sessão é obrigatório e não é decoração: o `/event` global conta o que
/// qualquer sessão do servidor está fazendo, inclusive as que o próprio `opencode`
/// abriu por fora. Ler sem filtrar emendaria a resposta de outra conversa na nossa.
///
/// `field` só deixa passar texto: o mesmo evento serve para o raciocínio e para a
/// entrada de ferramenta, e nenhuma das duas é a resposta que a pessoa lê.
pub fn absorver(valor: &Value, sessao: &str, andamento: &mut Andamento) -> Option<String> {
    let tipo = valor.get("type").and_then(Value::as_str)?;
    let props = valor.get("properties")?;
    let desta = props.get("sessionID").and_then(Value::as_str) == Some(sessao);
    if !desta {
        return None;
    }
    match tipo {
        DELTA_LEGADO => {
            if props.get("field").and_then(Value::as_str) != Some("text") {
                return None;
            }
            let delta = props.get("delta").and_then(Value::as_str)?;
            andamento.texto.push_str(delta);
            Some(delta.to_string())
        }
        DELTA_NOVO => {
            let delta = props.get("delta").and_then(Value::as_str)?;
            andamento.texto.push_str(delta);
            Some(delta.to_string())
        }
        FIM_DE_PASSO => {
            registrar_conta(andamento, props.get("tokens"));
            None
        }
        FIM_DE_MENSAGEM => {
            // A conta que o 1.19.6 escreve de verdade: `info.tokens` da mensagem do
            // assistente, acumulada no passo dela. O `message.updated` do pedido não tem
            // campo `tokens` no censo, e o do assistente vem primeiro todo zero e depois
            // com o número — por isso a régua do papel antes do número.
            let info = props.get("info");
            if info.and_then(|i| i.get("role")).and_then(Value::as_str) != Some("assistant") {
                return None;
            }
            registrar_conta(andamento, info.and_then(|i| i.get("tokens")));
            None
        }
        OCIOSA => {
            andamento.encerrado = true;
            None
        }
        PERMISSAO => {
            let id = props.get("id").and_then(Value::as_str).unwrap_or_default();
            andamento.pedida = Some(Pedida {
                id: id.to_string(),
                permission: props
                    .get("permission")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                padroes: props
                    .get("patterns")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter().filter_map(Value::as_str).map(str::to_string).collect()
                    })
                    .unwrap_or_default(),
            });
            None
        }
        ERRO => {
            andamento.falha = props
                .get("error")
                .map(causa_do_erro)
                .or_else(|| Some("desconhecido".to_string()));
            None
        }
        _ => None,
    }
}

/// Um número de um objeto JSON, zero quando o campo não está lá. Um servidor que não
/// contou não pode virar `None` em cinco lugares da tela: zero é o que a régua lê.
fn número(objeto: Option<&Value>, campo: &str) -> usize {
    objeto
        .and_then(|o| o.get(campo))
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(0)
}

/// Aplica ao andamento a conta de tokens de um evento do servidor, nos números cheios
/// que a folha mostra. Medido em 2026-12-15 contra o 1.19.6 com um provedor de sonda que
/// devolveu `prompt_tokens: 4242` dos quais `cached_tokens: 1000`, e `completion_tokens:
/// 1717` dos quais `reasoning_tokens: 7`: o servidor escreve `input: 3242`, `output:
/// 1710`, `reasoning: 7`, `cache.read: 1000`, `total: 5959`. O `input` dele é o que ele
/// recalculou, não o pedido inteiro, e o `output` dele exclui o raciocínio. Somar as
/// metades é o que faz a folha bater com o que o provedor cobrou — sem isso, um turno
/// com cache mostra menos entrada do que entrou no modelo.
///
/// O `max`, e não a atribuição: o servidor repete o mesmo número (medido: dois
/// `message.updated` idênticos no fim da volta) e um evento atrasado com zero não pode
/// apagar a conta que já chegou.
fn registrar_conta(andamento: &mut Andamento, tokens: Option<&Value>) {
    let lidos = tokens
        .and_then(|t| t.get("cache"))
        .map(|c| número(Some(c), "read"))
        .unwrap_or(0);
    andamento.entrada = andamento.entrada.max(número(tokens, "input") + lidos);
    andamento.saida = andamento.saida.max(número(tokens, "output") + número(tokens, "reasoning"));
    andamento.em_cache = andamento.em_cache.max(lidos);
}

/// O ruleset de permissão que a rota manda ao criar a sessão.
///
/// O padrão do `opencode` no agente `build` é liberar tudo — medido na config que ele
/// mesmo escreve. Uma sessão aberta pelo Aether com aquele padrão faria o modelo
/// rodar `bash` e escrever arquivos fora do gate do aplicativo, e o laço de conversa
/// do Aether não tem como parar isso no meio de um `gerar`.
///
/// Por isso o ruleset é fechado e só apertado: tudo vira `ask`, e o `ask` é decidido
/// aqui mesmo, com linha na folha. O que a pessoa aprova ou nega continua sendo
/// registrado pela porta do aplicativo.
fn ruleset() -> Vec<Value> {
    vec![json!({ "permission": "*", "pattern": "*", "action": "ask" })]
}

/// A resposta que a rota dá a um pedido de permissão que não passa na concessão.
const RECUSA: &str = "reject";

/// A resposta que a rota dá a uma leitura que cai dentro de uma pasta concedida.
/// `once`, e não `always`: cada pedido continua passando por esta régua.
const UMA_VEZ: &str = "once";

/// As ferramentas do `opencode` que só leem: os padrões delas são caminhos, e
/// abrir uma dentro da concessão não dá mão a nenhuma escrita.
const LEITURA: &[&str] = &["read", "list", "glob", "grep"];

/// O portão de escopo do `opencode`: ele se abre quando qualquer ferramenta quer
/// um caminho fora do diretório da sessão, com padrão `<pasta>\*`. Não é efeito
/// nenhum — quem escreve (`edit`, `write`, `patch`, `bash`) pergunta a própria
/// permissão, e esta régua continua recusando.
///
/// É este portão, e não o `read`, que barredava as pastas concedidas: o
/// livro-razão do aplicativo tem quatro linhas de `external_directory` pedindo
/// `E:\teste\*` — e uma quinta, para um diretório temporário sem concessão — e
/// nenhuma linha de `read`, porque o portão caía antes da pergunta da leitura.
/// Com o portão aberto, o turno medido em 2026-12-19 deixou as duas linhas
/// `permitida`: `external_directory` em `E:\teste\*` e `read` em
/// `E:\teste\landing_page.html`, e a resposta trouxe o `<title>` do arquivo.
const ESCOPO: &str = "external_directory";

/// A resposta a um `permission.asked`: `once` quando a ferramenta é de leitura e
/// cada padrão cai dentro de uma pasta concedida, `reject` no resto.
///
/// A régua é a mesma do aplicativo inteiro — [`crate::local::pastas::Pastas::resolver`]
/// —, então `..` no meio, link simbólico para fora e caminho sem concessão saem
/// recusados do mesmo jeito que sairiam de uma ferramenta local.
fn resposta_para(pedida: &Pedida, pastas: &crate::local::pastas::Pastas) -> &'static str {
    if pedida.padroes.is_empty() {
        return RECUSA;
    }
    if pedida.permission != ESCOPO && !LEITURA.contains(&pedida.permission.as_str()) {
        return RECUSA;
    }
    if pedida.padroes.iter().all(|padrao| pastas.resolver(padrao).is_ok()) {
        return UMA_VEZ;
    }
    RECUSA
}

/// Uma concessão de teste: a pasta existe de verdade e é a única raiz.
#[cfg(test)]
fn pastas_com(raiz: &std::path::Path) -> Arc<std::sync::RwLock<crate::local::pastas::Pastas>> {
    let mut pastas = crate::local::pastas::Pastas::default();
    pastas.conceder(&raiz.to_string_lossy()).expect("concedi a raiz do teste");
    Arc::new(std::sync::RwLock::new(pastas))
}

/// Pastas vazias: quem só precisa de uma rota viva, sem concessão nenhuma.
#[cfg(test)]
fn pastas_de_teste() -> Arc<std::sync::RwLock<crate::local::pastas::Pastas>> {
    Arc::new(std::sync::RwLock::new(crate::local::pastas::Pastas::default()))
}

/// O runtime de uma rota, guardado para poder morrer em qualquer lugar.
///
/// Soltar um `Runtime` numa thread onde já existe outro runtime é o que o tokio não
/// faz: ele pânico em vez de esperar. E a rota morre dentro de pedido async — a sonda
/// percorre candidatos e larga cada um no fim da volta —, então o `Drop` dela cairia
/// exatamente aí. O adeus vai para uma thread que não conhece runtime nenhum, que é o
/// único contexto onde esperá-lo acabar é permitido.
struct Adeus(Option<tokio::runtime::Runtime>);

impl Adeus {
    fn novo(runtime: tokio::runtime::Runtime) -> Self {
        Self(Some(runtime))
    }

    /// O `block_on` da rota, com o nome de sempre.
    ///
    /// O campo só se esvazia no `Drop` da própria rota, e nada aqui corre depois dele:
    /// este `expect` nomeia o impossível, não uma falha esperada.
    fn block_on<F: std::future::Future>(&self, futuro: F) -> F::Output {
        self.0
            .as_ref()
            .expect("a rota já se despediu do runtime")
            .block_on(futuro)
    }
}

impl Drop for Adeus {
    fn drop(&mut self) {
        let Some(runtime) = self.0.take() else {
            return;
        };
        // Uma thread que não é de runtime nenhum: ali o tokio pode esperar os pedidos
        // em voo acabarem, que é o que um adeus honesto faz.
        let _ = std::thread::Builder::new()
            .name("aether-opencode-adeus".into())
            .spawn(move || drop(runtime));
    }
}

// ---------------------------------------------------------------------------
// A rota
// ---------------------------------------------------------------------------

/// O turno que passa pelo `opencode`.
///
/// É um `Gerador` como os outros dois, e é isso que faz a rota ser de verdade: o laço
/// de conversa, a régua de janela e o botão Parar continuam sendo os do aplicativo, e
/// o que muda é só quem responde.
///
/// O servidor filho não mora aqui — mora no estado do aplicativo, que é onde ele
/// nasce e onde o encerramento o derruba. Um `Child` criado num runtime e esperada em
/// outro é a receita para um processo que ninguém recolhe.
pub struct Rota {
    url: String,
    senha: String,
    /// A ponte que este filho carrega no ambiente. O turno anota a rota viva com
    /// ele, e é assim que a volta é reconhecida como sendo do próprio turno.
    ponte: String,
    /// O par `provedor/modelo` que cada pedido nomeia. É um campo e não uma constante por
    /// causa dos dois braços: o da placa é `aether/local` e aponta para dentro, o grátis é
    /// o que o censo elegeu e aponta para fora. Um turno caindo do braço escolhido para o
    /// outro seria a resposta vindo de um lugar que ninguém escolheu.
    alvo: Alvo,
    runtime: Adeus,
    /// O cliente dos pedidos de controle: abrir a sessão, recusar a permissão, mandar
    /// abortar. Estes têm de responder em segundos ou não respondem nada, e o prazo é
    /// o que impede um filho travado de segurar a tela.
    controle: reqwest::Client,
    /// O cliente dos dois pedidos que duram o turno inteiro: o
    /// `POST /session/{id}/message` e o `GET /event`. Sem prazo total — no reqwest o
    /// `timeout` cobre o corpo, e o corpo destes dois é o turno. Uma volta pela ponte
    /// foi medida na folha em 60 a 119 segundos; com o prazo de 20 do cliente de
    /// controle a resposta caía no meio, e o reqwest devolve para isso a mesma frase de
    /// uma conexão recusada. O que corta é o silêncio do fluxo, como no remoto.
    turno: reqwest::Client,
    /// O maior intervalo sem um byte do `/event`. Herdado do remoto
    /// (`SILENCIO_SEGUNDOS`) e campo, não constante, pelo mesmo motivo de lá: um teste
    /// não pode esperar dois minutos para provar que o corte existe.
    silencio: Duration,
    janela: usize,
    registro: Arc<crate::registro::Registro>,
    /// As pastas concedidas, o mesmo estado que o aplicativo inteiro lê. A rota
    /// responde a um `permission.asked` contra elas, e não contra uma cópia: uma
    /// revogação no meio do turno tem de valer na próxima pergunta.
    pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
    /// A conversa do Aether que este turno continua, com o mapa de sessões do filho.
    /// `None` é a sonda: sessão nova e o prompt inteiro, como sempre foi.
    continuidade: Option<(Sessoes, Continuidade)>,
    /// Quanto de `prompt.texto` já foi entregue nesta rota. Uma segunda volta no mesmo
    /// turno manda só o que o laço acrescentou depois disso.
    enviado: Option<usize>,
}

/// `url do filho|conversa` → sessão do `opencode`. A url entra na chave porque um
/// filho novo não conhece as sessões do anterior.
type Sessoes = Arc<Mutex<std::collections::HashMap<String, String>>>;

/// O que faz o turno de uma conversa continuar a mesma sessão do `opencode`.
///
/// Medido no registro de 2026-12-14: mandar o prompt renderizado inteiro, numa sessão
/// nova a cada pedido, custava 55 a 65 mil tokens de entrada por pergunta (217 a
/// 268 KB), 40 a 60 s antes da primeira palavra, e às 14:17 nem coube na janela. A
/// sessão é do `opencode`, que guarda o histórico dela e o resume quando enche; o
/// Aether manda a cada turno só o que é novo.
pub struct Continuidade {
    pub conversa: String,
    /// O pedido desta volta, com os blocos vivos colados (memória, IDE).
    pub pedido: String,
    /// O que uma sessão nova recebe antes do pedido: pastas, resumo e as últimas
    /// trocas — o bastante para a conversa não recomeçar do zero depois de o filho
    /// cair, sem reenviar o histórico inteiro.
    pub abertura: String,
}

impl Continuidade {
    /// O texto da primeira mensagem de uma sessão nova.
    fn primeira(&self) -> String {
        if self.abertura.trim().is_empty() {
            self.pedido.clone()
        } else {
            format!("{}\n\n{}", self.abertura, self.pedido)
        }
    }
}

impl Rota {
    pub fn novo(
        acesso: Acesso,
        alvo: Alvo,
        janela: usize,
        registro: Arc<crate::registro::Registro>,
        pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
    ) -> Result<Self> {
        Self::com_prazos(
            acesso,
            alvo,
            janela,
            registro,
            pastas,
            PRAZO_SERVIDOR,
            Duration::from_secs(crate::ai::provedores::SILENCIO_SEGUNDOS),
        )
    }

    /// A rota com os relógios ditos por fora. `novo` passa os de casa; o teste passa um
    /// controle curto para ver de perto o que a folha mede de longe — um turno que dura
    /// mais que o prazo dos pedidos de controle e continua respondendo.
    fn com_prazos(
        acesso: Acesso,
        alvo: Alvo,
        janela: usize,
        registro: Arc<crate::registro::Registro>,
        pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
        prazo_de_controle: Duration,
        silencio: Duration,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("aether-opencode")
            .enable_all()
            .build()
            .map_err(|e| anyhow!(tr("erros.opencodeRuntime", &[("detalhe", &e.to_string())])))?;
        let controle = reqwest::Client::builder()
            .timeout(prazo_de_controle)
            .build()
            .map_err(|e| anyhow!(tr("erros.opencodeRuntime", &[("detalhe", &e.to_string())])))?;
        // Sem prazo total aqui: `timeout` no reqwest cobre o corpo inteiro de uma
        // resposta, e o corpo destes dois pedidos é o turno.
        let turno = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(crate::ai::provedores::CONEXAO_SEGUNDOS))
            .build()
            .map_err(|e| anyhow!(tr("erros.opencodeRuntime", &[("detalhe", &e.to_string())])))?;
        Ok(Self {
            url: acesso.url,
            senha: acesso.senha,
            ponte: acesso.ponte,
            alvo,
            runtime: Adeus::novo(runtime),
            controle,
            turno,
            silencio,
            continuidade: None,
            enviado: None,
            janela,
            registro,
            pastas,
        })
    }

    /// O par que os pedidos desta rota nomeiam. A tela mostra o mesmo valor que o
    /// `Servindo`: o que a pessoa lê é o que a rota manda.
    pub fn alvo(&self) -> &Alvo {
        &self.alvo
    }

    /// O sigilo que o filho apresenta quando a ponte for chamar de volta.
    pub fn sigilo_da_ponte(&self) -> &str {
        &self.ponte
    }

    /// O pedido com o basic auth que o filho cobra. O cliente vem de fora porque os
    /// dois têm relógios diferentes de propósito: o de controle morre em segundos, o
    /// do turno não morre por relógio nenhum — morre de silêncio.
    fn pedido(
        &self,
        cliente: &reqwest::Client,
        metodo: reqwest::Method,
        caminho: &str,
        corpo: Option<Value>,
    ) -> reqwest::RequestBuilder {
        let mut p = cliente
            .request(metodo, format!("{}{}", self.url, caminho))
            .basic_auth("opencode", Some(self.senha.clone()));
        if let Some(corpo) = corpo {
            p = p.json(&corpo);
        }
        p
    }

    /// Abre a sessão do turno. O ruleset fechado vai aqui, no pedido: depois de a
    /// sessão existir, o agente dela já tem permissões resolvidas.
    async fn sessao(&self) -> Result<String> {
        let corpo = json!({
            "title": "Aether",
            "permission": ruleset(),
            "model": { "id": self.alvo.modelo.clone(), "providerID": self.alvo.provedor.clone() },
        });
        let resposta = self
            .pedido(&self.controle, reqwest::Method::POST, "/session", Some(corpo))
            .send()
            .await
            .map_err(|e| anyhow!(tr("erros.opencodeSessao", &[("detalhe", &e.to_string())])))?;
        let status = resposta.status();
        if !status.is_success() {
            return Err(anyhow!(tr(
                "erros.opencodeRespondeu",
                &[("status", &status.as_str()), ("caminho", "/session")]
            )));
        }
        let valor: Value = resposta
            .json()
            .await
            .map_err(|e| anyhow!(tr("erros.opencodeSessao", &[("detalhe", &e.to_string())])))?;
        valor
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow!(tr("erros.opencodeSessao", &[("detalhe", "sem id")])))
    }

    /// O filho ainda conhece esta sessão? Um `GET` curto no cliente de controle: o que
    /// não responde 2xx — apagada, ou um filho que não guardou — recomeça em sessão nova.
    async fn sessao_existe(&self, sessao: &str) -> bool {
        let caminho = format!("/session/{sessao}");
        self.pedido(&self.controle, reqwest::Method::GET, &caminho, None)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

    /// O texto e a sessão desta volta, numa conversa contínua. Sessão conhecida e viva:
    /// só o pedido (ou, numa segunda volta do mesmo turno, o que o laço acrescentou).
    /// Senão: sessão nova com a abertura antes do pedido, e o mapa passa a lembrá-la.
    async fn sessao_da_conversa(
        &self,
        sessoes: &Sessoes,
        continuidade: &Continuidade,
        prompt: &str,
    ) -> Result<(String, String)> {
        let chave = format!("{}|{}", self.url, continuidade.conversa);
        let conhecida = trava_estado(sessoes).get(&chave).cloned();
        if let Some(sessao) = conhecida {
            if self.sessao_existe(&sessao).await {
                let texto = match self.enviado {
                    None => continuidade.pedido.clone(),
                    Some(n) => prompt.get(n..).unwrap_or_default().to_string(),
                };
                return Ok((sessao, texto));
            }
        }
        let sessao = self.sessao().await?;
        trava_estado(sessoes).insert(chave, sessao.clone());
        Ok((sessao, continuidade.primeira()))
    }

    /// O corpo do pedido de turno: o prompt renderizado entra como uma parte de texto.
    ///
    /// É o texto pronto do aplicativo, com a gramática do template do modelo — não a
    /// conversa desmontada. Um `opencode` que reempacotasse o turno perderia o
    /// template que os pesos foram treinados para ler, e o Aether é quem sabe qual é.
    fn corpo_do_pedido(&self, texto: &str) -> Value {
        json!({
            "model": { "providerID": self.alvo.provedor.clone(), "modelID": self.alvo.modelo.clone() },
            "parts": [{ "type": "text", "text": texto }],
        })
    }

    /// Manda o turno e lê o fluxo até a sessão ficar ociosa.
    ///
    /// Os dois pedidos andam juntos, e cada um tem o relógio do que ele é: o `opencode`
    /// só começa a trabalhar quando o `POST` chega, e só conta o que fez no `/event`.
    /// Nenhum dos dois tem prazo total — o que os derruba é o fim do turno, o silêncio
    /// do fluxo, ou o botão Parar.
    ///
    /// O emissor é genérico e não `dyn`: uma `&mut dyn FnMut` atravessando um `await` tira
    /// o `Send` do futuro inteiro, e a sonda precisa ser esperada dentro do runtime do
    /// aplicativo. O laço de conversa, que corre num `spawn_blocking`, entrega a mesma
    /// trait object sem perda.
    async fn rodar<E>(
        &self,
        sessao: &str,
        texto: &str,
        cancel: &AtomicBool,
        emit: &mut E,
    ) -> Result<Andamento>
    where
        E: FnMut(Emission),
    {
        let mut andamento = Andamento::default();
        let veredicto = {
            let mensagem = format!("/session/{sessao}/message");
            let corpo = self.corpo_do_pedido(texto);
            let envio = self
                .pedido(&self.turno, reqwest::Method::POST, &mensagem, Some(corpo))
                .send();
            let eventos = self.pedido(&self.turno, reqwest::Method::GET, "/event", None);
            let leitura = self.ler_fluxo(eventos, sessao, cancel, emit, &mut andamento);
            tokio::pin!(envio, leitura);
            // A leitura é a dona do turno: é ela que sabe quando a sessão fechou, quando
            // o filho emudeceu e quando a pessoa parou. O pedido em voo interessa pelo
            // erro que pode trazer — e um erro dele encerra na hora, porque sem o pedido
            // aceito não há fluxo esperando ninguém.
            let mut pedido_em_voo = true;
            let mut veredicto = loop {
                tokio::select! {
                    resposta = &mut envio, if pedido_em_voo => {
                        pedido_em_voo = false;
                        if let Err(e) = resposta {
                            break Err(anyhow!(tr(
                                "erros.opencodeTurno",
                                &[("detalhe", &e.to_string())]
                            )));
                        }
                    }
                    fluxo = &mut leitura => break fluxo,
                }
            };
            // O turno acabou pela leitura e o corpo do pedido ainda está em voo: o
            // filho já respondeu o que ia responder, e um POST pendurado num filho
            // travado não tem o direito de herdar a janela da pessoa.
            if pedido_em_voo {
                match tokio::time::timeout(PRAZO_CONTROLE, &mut envio).await {
                    Ok(Err(e)) if veredicto.is_ok() => {
                        veredicto = Err(anyhow!(tr(
                            "erros.opencodeTurno",
                            &[("detalhe", &e.to_string())]
                        )));
                    }
                    _ => {}
                }
            }
            veredicto
        };
        veredicto?;
        if let Some(falha) = &andamento.falha {
            return Err(anyhow!(tr("erros.opencodeFalha", &[("causa", falha)])));
        }
        Ok(andamento)
    }

    /// Um turno mínimo com o par que esta rota nomeia, devolvendo o tamanho do que
    /// respondeu.
    ///
    /// Existe para o braço grátis: o catálogo diz o que o binário *anuncia*, e só uma
    /// volta de verdade diz se aquele provedor de fora responde com a chave que a máquina
    /// tem. É o mesmo caminho de um turno normal — sessão, pedido, fluxo — com o texto
    /// escolhido para custar um token.
    async fn sondar(&self, cancel: &AtomicBool) -> Result<usize> {
        let sessao = self.sessao().await?;
        let andamento = self.rodar(&sessao, SONDA, cancel, &mut |_| {}).await?;
        if andamento.texto.trim().is_empty() {
            return Err(anyhow!(tr("erros.opencodeSondaVazia", &[])));
        }
        Ok(andamento.texto.trim().chars().count())
    }

    /// Manda o filho parar a sessão, sem esperar por ele.
    ///
    /// É o `abort` que devolve o `POST /message` pendurado a quem o abriu, e por isso
    /// ele existe: sem ele, o corte por silêncio deixaria o turno trabalhando na peça
    /// depois de a rota ter desistido. Curta de propósito — quem chama já decidiu que
    /// acabou, e um filho que não atende não ganha espera extra.
    async fn abortar(&self, sessao: &str) {
        let caminho = format!("/session/{sessao}/abort");
        let pedido = self.pedido(&self.controle, reqwest::Method::POST, &caminho, None);
        let _ = tokio::time::timeout(PRAZO_CONTROLE, pedido.send()).await;
    }

    /// O filho está trabalhando nesta sessão agora?
    ///
    /// É a pergunta que decide o corte por silêncio, e ela tem resposta porque o
    /// `GET /session/status` devolve um mapa `sessão → estado` com `idle`, `busy` e
    /// `retry` do lado do filho. O relógio do fluxo sozinho é uma suspeita: uma volta
    /// pela ponte foi medida na folha em 119 segundos, e o `opencode` passa um tempo
    /// desses sem mandar um byte enquanto espera o modelo — ou enquanto espera a
    /// próxima tentativa de um provedor que negou, que é o estado `retry`. Cortar por
    /// relógio mataria um turno vivo, e o que o dono reclamou foi de resposta que não
    /// veio, não de resposta atrasada.
    ///
    /// Toda resposta que não permite afirmar "está trabalhando" devolve falso: pedido que
    /// falha, prazo estourado, status que não é 200, corpo ilegível, sessão ausente do
    /// mapa. Um filho que não consegue dizer que está vivo não tem o que esperar dele.
    async fn sessao_ocupada(&self, sessao: &str) -> bool {
        let pedido = self.pedido(&self.controle, reqwest::Method::GET, "/session/status", None);
        let Ok(Ok(resposta)) = tokio::time::timeout(PRAZO_CONTROLE, pedido.send()).await else {
            return false;
        };
        if !resposta.status().is_success() {
            return false;
        }
        let Ok(mapa) = resposta.json::<Value>().await else { return false };
        match mapa.get(sessao).and_then(|estado| estado.get("type")).and_then(Value::as_str) {
            Some("idle") => false,
            Some(_) => true,
            None => false,
        }
    }

    /// A leitura do SSE. Cada linha `data: {…}` é um evento; entre um e outro a rota
    /// olha o Parar, e a espera por cada pedaço tem o prazo de silêncio do remoto.
    ///
    /// Genérica pelo mesmo motivo de `rodar`: esta futures fica pendurada num `select!`
    /// atravessando `await`, e uma `&mut dyn FnMut` ali dentro tiraria o `Send` dela.
    async fn ler_fluxo<E>(
        &self,
        eventos: reqwest::RequestBuilder,
        sessao: &str,
        cancel: &AtomicBool,
        emit: &mut E,
        andamento: &mut Andamento,
    ) -> Result<()>
    where
        E: FnMut(Emission),
    {
        let resposta = eventos
            .send()
            .await
            .map_err(|e| anyhow!(tr("erros.opencodeTurno", &[("detalhe", &e.to_string())])))?;
        let mut stream = resposta.bytes_stream();
        let mut pendente: Vec<u8> = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                self.abortar(sessao).await;
                bail!(tr("erros.pedidoCancelado", &[]));
            }
            let pedaco = match aguardar(stream.next(), self.silencio, Some(cancel)).await {
                Chegada::Peca(None) => {
                    // O filho fechou o fluxo sem dizer que a sessão estava ociosa. Isso
                    // não é um turno completo: é uma resposta pela metade, e meia
                    // resposta entregue como se fosse inteira é pior que um erro dito.
                    self.abortar(sessao).await;
                    return Err(anyhow!(tr("erros.opencodeCaiuFora", &[])));
                }
                Chegada::Peca(Some(Err(e))) => {
                    return Err(anyhow!(tr("erros.opencodeTurno", &[("detalhe", &e.to_string())])));
                }
                Chegada::Peca(Some(Ok(b))) => b,
                Chegada::Parado => {
                    self.abortar(sessao).await;
                    return Err(anyhow!(tr("erros.pedidoCancelado", &[])));
                }
                Chegada::Silencio => {
                    // O relógio venceu, mas ele não sabe de nada além do próprio silêncio:
                    // a palavra é do filho. Ocupada, o turno segue e o relógio recomeça do
                    // zero — é assim que uma volta de 119 segundos pela ponte sobrevive a
                    // um corte de 120. Ociosa, ou muda, o fluxo não vai dizer mais nada, e
                    // avisar ele é o que fecha o `POST /message` do outro lado: sem o
                    // abort, o pedido ficaria trabalhando na placa depois de a rota ter
                    // desistido.
                    if self.sessao_ocupada(sessao).await {
                        continue;
                    }
                    self.abortar(sessao).await;
                    return Err(anyhow!(tr(
                        "erros.opencodeSilencio",
                        &[("segundos", &self.silencio.as_secs().to_string())]
                    )));
                }
            };
            pendente.extend_from_slice(&pedaco);
            while let Some(pos) = find_bytes(&pendente, b"\n\n") {
                let bloco: Vec<u8> = pendente.drain(..=pos + 1).collect();
                for linha in String::from_utf8_lossy(&bloco).lines() {
                    let Some(dados) = linha.strip_prefix("data:").map(str::trim) else { continue };
                    if dados.is_empty() || dados == "[DONE]" {
                        continue;
                    }
                    let Ok(valor) = serde_json::from_str::<Value>(dados) else { continue };
                    if let Some(novo) = absorver(&valor, sessao, andamento) {
                        emit(Emission::Delta(novo));
                    }
                    if let Some(pedida) = andamento.pedida.take() {
                        let resposta = {
                            let guard = self.pastas.read().unwrap_or_else(|pois| pois.into_inner());
                            resposta_para(&pedida, &guard)
                        };
                        // Registrar antes de responder: a folha diz o que foi pedido,
                        // não só o que a rota respondeu.
                        self.gravar_permissao(&pedida, resposta);
                        let corpo = json!({ "reply": resposta });
                        let _ = self
                            .pedido(
                                &self.controle,
                                reqwest::Method::POST,
                                &format!("/permission/{}/reply", pedida.id),
                                Some(corpo),
                            )
                            .send()
                            .await;
                    }
                    if andamento.encerrado {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn gravar_permissao(&self, pedida: &Pedida, resposta: &str) {
        let mut argumentos = serde_json::Map::new();
        argumentos.insert("ferramenta".into(), Value::String(pedida.permission.clone()));
        argumentos.insert(
            "padroes".into(),
            Value::Array(pedida.padroes.iter().map(|p| Value::String(p.clone())).collect()),
        );
        // `NegadaPeloModo` é o caso certo, e não uma improvisação: a rota recusa por
        // política sua, antes de existir card para alguém responder. O que a pessoa
        // aprova ou nega continua sendo registrado pela porta do aplicativo. Quando a
        // política aceita — leitura dentro de pasta concedida — o veredicto é
        // `Permitida`, porque também não houve card: foi a régua que deixou passar.
        let veredicto = if resposta == RECUSA {
            crate::registro::Veredicto::NegadaPeloModo
        } else {
            crate::registro::Veredicto::Permitida
        };
        let mut entrada = crate::registro::Entrada::abrir(
            PROVEDOR,
            "permissão",
            crate::permissions::ToolEffect::Rede,
            crate::permissions::AgentMode::Default,
            veredicto,
            None,
            &argumentos,
        );
        entrada.fechar(0, true, None);
        let _ = self.registro.registrar(&entrada);
    }
}

/// A posição de uma agulha num monte de bytes. O `find` de `Vec<u8>` não existe sem
/// um crate, e o SSE se quebra em blocos exatamente por aqui.
fn find_bytes(bloco: &[u8], agulha: &[u8]) -> Option<usize> {
    bloco.windows(agulha.len()).position(|j| j == agulha)
}

impl Gerador for Rota {
    fn janela(&self) -> usize {
        self.janela
    }


    /// Nenhuma parada declarada: quem fecha a resposta é o servidor do `opencode`, do
    /// lado dele. O laço do aplicativo acrescenta o marcador de turno, como faz com o
    /// provedor remoto.
    fn paradas(&self) -> Vec<String> {
        Vec::new()
    }

    /// Estimada. O `opencode` não expõe tokenização, e a conta real vem no fim do
    /// passo — que é o que a tela mostra depois do primeiro token, com o sinal de
    /// «≈» antes.
    fn codificar(&self, texto: &str) -> Result<Vec<u32>> {
        Ok(vec![0; crate::ai::provedores::estimar(texto)])
    }

    fn conta_estimada(&self) -> bool {
        true
    }

    /// A escala de amostragem e as paradas do aplicativo não passam para esta rota: a
    /// API do `opencode` não tem campo por turno para elas, e quem escolhe o modo de
    /// amostragem é o agente dele. É por isto que a rota é uma escolha explícita na
    /// tela, e não um detalhe por trás do mesmo botão — a mesma conversa sairia com
    /// outra temperatura, e fingir o contrário seria um controle mentiroso.
    fn gerar(
        &mut self,
        prompt: &Prompt,
        _params: &SamplingParams,
        _paradas: &[String],
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(Emission),
    ) -> Result<Generation> {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Generation::cancelada(prompt.ids.len()));
        }
        let inicio = Instant::now();
        let estimado = crate::ai::provedores::estimar(&prompt.texto);
        // Repetido em `mut` local porque `rodar` é genérica: ela quer `&mut E`, e o `E`
        // daqui é a trait object que o traço entrega. Sem este rebinding, a rota
        // perderia o emissário no meio do turno.
        let mut emit = emit;
        let andamento = self.runtime.block_on(async {
            let (sessao, texto) = match &self.continuidade {
                Some((sessoes, continuidade)) => {
                    self.sessao_da_conversa(sessoes, continuidade, &prompt.texto).await?
                }
                None => (self.sessao().await?, prompt.texto.clone()),
            };
            self.rodar(&sessao, &texto, cancel, &mut emit).await
        })?;
        self.enviado = Some(prompt.texto.len());
        Ok(Generation {
            text: andamento.texto,
            // A conta do servidor quando ele a fez, a estimativa quando não: o
            // `max` é o lado honesto, porque um servidor que contou de menos não
            // encolhe a régua que protege a janela do modelo.
            prompt_tokens: andamento.entrada.max(estimado),
            reused_tokens: andamento.em_cache,
            recorte_recusado: false,
            generated_tokens: andamento.saida,
            prompt_ms: 0,
            decode_ms: inicio.elapsed().as_millis() as u64,
            stop: StopReason::Eos,
        })
    }
}

/// O que a tela lê de um servidor de pé. O `Servidor` em si não atravessa o IPC:
/// a senha do filho não é coisa de log de devtools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Servindo {
    pub url: String,
    pub porta: u16,
    /// Qual dos dois braços responde pelos pedidos deste filho. O filho é o mesmo —
    /// o que muda é o par nomeado em cada pedido.
    pub braco: Braco,
    /// O provedor que o filho viu na config injetada — é o que a pessoa escolhe no
    /// `opencode` para cair na placa do Aether.
    pub provedor: String,
    pub modelo: String,
}

/// A máquina da rota: o filho que está de pé, se estiver.
///
/// Mora no estado do aplicativo, e não na tela, por dois motivos. Um `Child` precisa
/// de alguém que o espere quando a janela fechar — sem isso fica um processo de 213
/// megabytes dono de uma porta. E a descoberta é cara (processo filho por candidato):
/// ela é feita uma vez por abertura de tela, não a cada pintura.
pub struct Maquina {
    servidor: Arc<Mutex<Option<Servidor>>>,
    /// A chave de quem mexe no filho. Provar a vida do slot exige soltá-lo por um
    /// instante, e sem a chave um segundo pedido veria o slot vazio e levantaria outro
    /// processo — que ficaria dono da porta sem que ninguém soubesse onde ele está.
    fecho: Arc<tokio::sync::Mutex<()>>,
    /// As últimas linhas que o filho escreveu, na ordem em que saiu. Sobrevive ao
    /// filho de propósito: é depois de ele morrer que a pessoa vai querer ler por que
    /// morreu, e o slot vazio não tem mais de quem pedir.
    saida: Arc<Mutex<VecDeque<String>>>,
    registro: Arc<crate::registro::Registro>,
    /// `<local data>/opencode`: a raiz onde o pacote mora e onde o turno procura o
    /// binário. É da máquina e não da tela porque quem levanta o filho no turno é ela.
    raiz: PathBuf,
    /// As escolhas da rota — braço, modelo grátis, binário apontado — em memória para o
    /// turno não ler disco a cada pedido, e no arquivo para sobreviverem ao aplicativo.
    preferencias: Arc<Mutex<Preferencias>>,
    /// `<config>/opencode.json`: o lugar onde as escolhas de cima são gravadas.
    arquivo: PathBuf,
    /// A sessão do `opencode` de cada conversa do Aether. Em memória: um filho novo não
    /// conhece as sessões do anterior, e a chave já leva a url dele.
    sessoes: Sessoes,
    /// As pastas concedidas, entregues pela rota a cada turno para responder a um
    /// `permission.asked`. É o mesmo estado do aplicativo, não uma leitura de disco.
    pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
}

impl Maquina {
    pub fn novo(
        registro: Arc<crate::registro::Registro>,
        raiz: PathBuf,
        arquivo: PathBuf,
        pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
    ) -> Self {
        Self {
            servidor: Arc::new(Mutex::new(None)),
            fecho: Arc::new(tokio::sync::Mutex::new(())),
            saida: Arc::new(Mutex::new(VecDeque::new())),
            registro,
            raiz,
            preferencias: Arc::new(Mutex::new(carregar_preferencias(&arquivo))),
            arquivo,
            sessoes: Arc::new(Mutex::new(std::collections::HashMap::new())),
            pastas,
        }
    }

    /// As escolhas de hoje, como a tela as pinta.
    pub fn preferencias(&self) -> Preferencias {
        trava_estado(&self.preferencias).clone()
    }

    /// O par que os pedidos do turno vão nomeiar.
    pub fn alvo(&self) -> Result<Alvo> {
        let p = self.preferencias();
        Alvo::do_braco(p.braco, &p.modelo)
    }

    /// Grava uma escolha e devolve o que ficou. Errar aqui é a tela mostrando um braço
    /// que o arquivo nunca recebeu.
    fn fixar(&self, novo: Preferencias) -> Result<Preferencias> {
        salvar_preferencias(&self.arquivo, &novo)?;
        *trava_estado(&self.preferencias) = novo.clone();
        Ok(novo)
    }

    /// Escolhe o braço que responde. Nenhum caminho aqui toca o outro braço: a escolha
    /// errada é dita como erro, e não resolvida em silêncio com a placa.
    pub fn escolher_braco(&self, braco: Braco) -> Result<Preferencias> {
        let mut p = self.preferencias();
        p.braco = braco;
        let guardado = self.fixar(p)?;
        // Trocar de braço é ato, e a folha é onde ele fica: a pergunta de meses depois é
        // «por que aquela resposta veio de fora».
        self.registra_braco(braco);
        Ok(guardado)
    }

    fn registra_braco(&self, braco: Braco) {
        let mut argumentos = serde_json::Map::new();
        argumentos.insert("braco".into(), Value::String(braco.em_palavra().to_string()));
        let mut entrada = crate::registro::Entrada::abrir(
            PROVEDOR,
            "rota-braco",
            crate::permissions::ToolEffect::Rede,
            crate::permissions::AgentMode::Default,
            crate::registro::Veredicto::Aprovada,
            None,
            &argumentos,
        );
        entrada.fechar(0, true, None);
        let _ = self.registro.registrar(&entrada);
    }

    /// Aponta um executável que já existe na máquina.
    ///
    /// A validação é por versão e não por nome de arquivo: o que se quer saber é se
    /// aquele executável responde, porque a alternativa a ele é baixar 213 megabytes.
    /// Uma string vazia desfaz o apontamento e devolve a procura de casa.
    pub async fn apontar_binario(&self, caminho: &str) -> Result<Descoberta> {
        let pedido = caminho.trim().to_string();
        if pedido.is_empty() {
            let mut p = self.preferencias();
            p.binario.clear();
            self.fixar(p)?;
            return Ok(self.descobrir().await);
        }
        let achado = match ensaiar(Path::new(&pedido)).await {
            Ensaio::Pronta(versao) => {
                let mut p = self.preferencias();
                p.binario = pedido.clone();
                self.fixar(p)?;
                Descoberta {
                    situacao: Situacao::Pronto,
                    caminho: Some(Path::new(&pedido).display().to_string()),
                    versao: Some(versao),
                    quebra: None,
                    raiz: self.raiz.display().to_string(),
                }
            }
            Ensaio::Quebrada(quebra) => Descoberta {
                situacao: Situacao::Quebrado,
                caminho: Some(Path::new(&pedido).display().to_string()),
                versao: None,
                quebra: Some(quebra),
                raiz: self.raiz.display().to_string(),
            },
        };
        if achado.situacao != Situacao::Pronto {
            return Err(anyhow!(tr(
                "erros.opencodeBinarioApontado",
                &[("caminho", &pedido)]
            )));
        }
        Ok(achado)
    }

    /// Roda o censo no binário achado e guarda a eleição — mas só eleição de vazio:
    /// com um modelo já gravado, o censo mede e não toca na escolha (`eleger_no_vazio`).
    ///
    /// Guardar só a escolha, e não a lista: o catálogo muda com o pacote, e uma cópia
    /// dele no arquivo do aplicativo seria uma segunda verdade sobre o que existe lá fora.
    pub async fn catalogar(&self) -> Result<Censo> {
        let achado = self.descobrir().await;
        let caminho = achado.caminho.clone().ok_or_else(|| {
            anyhow!(tr(
                "erros.opencodeAusente",
                &[("raiz", &achado.raiz), ("situacao", &format!("{:?}", achado.situacao))]
            ))
        })?;
        let censo = catalogar(Path::new(&caminho)).await?;
        if let Some(id) = eleger_no_vazio(&self.preferencias().modelo, censo.escolha.as_deref()) {
            let mut p = self.preferencias();
            p.modelo = id;
            self.fixar(p)?;
        }
        Ok(censo)
    }

    /// Sonda os gratuitos do censo e guarda o primeiro que respondeu.
    ///
    /// A lista sondada é o topo do ranking, não a lista inteira: cada sonda é um pedido de
    /// fora, e o teto existe para um clique não virar uma varredura.
    pub async fn provar(&self, janela: usize) -> Result<Prova> {
        let ids = self.candidatos_de_sonda().await?;
        let mut tentativas = Vec::new();
        for id in ids {
            let Some(alvo) = Alvo::de_id(&id) else {
                tentativas.push(Tentativa { id, ok: false, motivo: Some("id".into()) });
                continue;
            };
            let rota = match self.rota_para(alvo, janela) {
                Ok(rota) => rota,
                Err(e) => {
                    tentativas.push(Tentativa {
                        id,
                        ok: false,
                        motivo: Some(e.to_string()),
                    });
                    continue;
                }
            };
            let pare = Arc::new(AtomicBool::new(false));
            let sinal = Arc::clone(&pare);
            let sonda = async move { rota.sondar(&sinal).await };
            tokio::pin!(sonda);
            // A bandeira só vale se o laço estiver vivo para vê-la: cortar o futuro na
            // hora deixaria o filho gerando uma sessão que ninguém mais espera. Por isso
            // o prazo levanta o `cancel`, dá ao fluxo o tempo de um pedido de controle
            // para ler a bandeira e mandar abortar, e só então desiste.
            let veredicto = tokio::select! {
                resultado = &mut sonda => resultado,
                _ = tokio::time::sleep(PRAZO_SONDA) => {
                    pare.store(true, Ordering::SeqCst);
                    match tokio::time::timeout(PRAZO_CONTROLE, &mut sonda).await {
                        Ok(resultado) => resultado,
                        Err(_) => Err(anyhow!(tr("erros.opencodeSondaPrazo", &[]))),
                    }
                }
            };
            match veredicto {
                Ok(_) => {
                    let mut p = self.preferencias();
                    p.modelo = id.clone();
                    self.fixar(p)?;
                    tentativas.push(Tentativa { id: id.clone(), ok: true, motivo: None });
                    return Ok(Prova { modelo: Some(id), tentativas });
                }
                Err(e) => tentativas.push(Tentativa {
                    id,
                    ok: false,
                    motivo: Some(e.to_string()),
                }),
            }
        }
        Ok(Prova { modelo: None, tentativas })
    }

    /// Os ids que a sonda percorre: o gravado primeiro — é o que a tela mostrou à pessoa —
    /// e depois o topo do censo, sem repetir nenhum.
    ///
    /// O gravado entra mesmo fora da lista anunciada: se a pessoa escolheu um id e o
    /// binário de hoje não o anuncia mais, a sonda diz isso em vez de escolher outra
    /// coisa no lugar dele sem avisar.
    async fn candidatos_de_sonda(&self) -> Result<Vec<String>> {
        let gravado = self.preferencias().modelo;
        let achado = self.descobrir().await;
        let caminho = achado.caminho.clone().ok_or_else(|| {
            anyhow!(tr(
                "erros.opencodeAusente",
                &[("raiz", &achado.raiz), ("situacao", &format!("{:?}", achado.situacao))]
            ))
        })?;
        let texto = saida_do_catalogo(Path::new(&caminho)).await?;
        let lista = modelos_na_saida(&texto);
        let ordem = gratis_na_ordem(&lista);
        let mut ids: Vec<String> = Vec::new();
        if !gravado.trim().is_empty() {
            ids.push(gravado.trim().to_string());
        }
        for modelo in &ordem {
            if ids.len() >= SONDAS {
                break;
            }
            if !ids.iter().any(|ja| ja == &modelo.id) {
                ids.push(modelo.id.clone());
            }
        }
        if ids.is_empty() {
            return Err(anyhow!(tr(
                "erros.opencodeSemGratuito",
                &[("vistos", &lista.len().to_string()), ("uteis", &ordem.len().to_string())]
            )));
        }
        Ok(ids)
    }

    /// Se há servidor de pé, e com qual braço ele responde.
    pub fn servindo(&self) -> Option<Servindo> {
        let base = trava_estado(&self.servidor).as_ref().map(Servidor::base)?;
        Some(self.rotulo(base))
    }

    /// O rótulo que a tela lê: o filho não sabe o braço escolhido, e é a escolha que
    /// diz qual par nomeia cada pedido dele.
    fn rotulo(&self, mut servindo: Servindo) -> Servindo {
        let p = self.preferencias();
        servindo.braco = p.braco;
        match Alvo::do_braco(p.braco, &p.modelo) {
            Ok(alvo) => {
                servindo.provedor = alvo.provedor;
                servindo.modelo = alvo.modelo;
            }
            // Sem par resolvido o filho continua de pé e a linha diz a placa, que é o
            // que ele escutaria hoje; o turno é quem recusa o braço sem modelo.
            Err(_) => servindo.braco = p.braco,
        }
        servindo
    }

    /// O que o filho foi dizendo, na ordem. A tela mostra; o filho não guarda nada.
    pub fn linhas(&self) -> Vec<String> {
        trava_estado(&self.saida).iter().cloned().collect()
    }

    /// Onde a rota está nesta máquina, começando do binário apontado, se houver.
    pub async fn descobrir(&self) -> Descoberta {
        let apontado = self.preferencias().binario;
        descobrir(&self.raiz, &apontado).await
    }

    /// Instala na raiz do aplicativo e conta o que achou depois.
    pub async fn instalar(
        &self,
        cancel: &AtomicBool,
        on_line: impl FnMut(&str),
    ) -> Result<Descoberta> {
        let apontado = self.preferencias().binario;
        instalar(&self.raiz, &apontado, cancel, on_line).await
    }

    /// O `opencode` tem de existir: procura nos lugares conhecidos e, não achando um
    /// que responda versão, instala. É o que roda na abertura do aplicativo — o dono
    /// pediu a rota sempre disponível, sem botão para descobrir que ela falta.
    pub async fn garantir(
        &self,
        cancel: &AtomicBool,
        mut avisar: impl FnMut(Garantia),
    ) -> Garantia {
        avisar(Garantia::Procurando);
        let achada = self.descobrir().await;
        // Um binário mais velho que o medido responde versão, mas fala uma superfície que
        // ninguém mediu. A medida vai para a pasta do aplicativo, que a procura olha antes
        // do `PATH` e das casas conhecidas.
        // O apontado à mão é escolha da pessoa e vence a procura: reinstalar por cima
        // dele seria baixar a cada abertura um binário que nunca seria usado.
        let apontado = self.preferencias().binario;
        let escolhido = !apontado.trim().is_empty()
            && achada.caminho.as_deref() == Some(PathBuf::from(apontado.trim()).display().to_string().as_str());
        let velha = !escolhido && achada.versao.as_deref().is_some_and(|v| mais_velha(v, VERSAO));
        if achada.situacao == Situacao::Pronto && !velha {
            return Garantia::pronta(achada, false);
        }
        avisar(Garantia::Instalando { linha: String::new() });
        let feito = self
            .instalar(cancel, |linha| avisar(Garantia::Instalando { linha: linha.to_string() }))
            .await;
        match feito {
            Ok(descoberta) => Garantia::pronta(descoberta, true),
            Err(erro) => Garantia::Falhou { erro: format!("{erro:#}") },
        }
    }

    /// Levanta o `opencode serve` apontado para a ponte.
    ///
    /// A ponte é aberta primeiro, se não estiver: um provedor apontando para uma porta
    /// que não existe é o `opencode` respondendo erro de conexão em vez de resposta.
    pub async fn abrir(
        &self,
        ponte: &crate::ai::ponte::Ponte,
        contexto: usize,
        saida: usize,
    ) -> Result<Servindo> {
        // A chave fica segurada a sequência inteira: olhar, decidir, matar o morto e
        // levantar o novo. Uma `MutexGuard` padrão não pode cruzar um `await`, por
        // isso ela é só do slot — quem garante a exclusão entre awaits é esta.
        let _chave = self.fecho.lock().await;
        // Um filho morre de pé no slot — foi o que ele fez nesta máquina, no meio de
        // quatro voltas servidas. Sem o teste de vida a máquina entregaria para sempre
        // uma porta que ninguém escuta, e todo turno pela rota erraria no mesmo lugar
        // até a pessoa fechar e reabrir a conexão à mão.
        // A guarda sai antes do primeiro `await`: o `take` é síncrono e devolve o
        // filho dono do slot, que passa a ser provado fora de qualquer trava.
        // Enquanto a prova corre o slot está vazio — estado honesto: um filho em
        // dúvida ainda não é um servidor entregue, e a chave acima é o que impede
        // que outro pedido aproveite a dúvida para levantar um segundo processo.
        let existente = trava_estado(&self.servidor).take();
        if let Some(mut atual) = existente {
            if atual.vivo().await {
                let info = self.rotulo(atual.base());
                *trava_estado(&self.servidor) = Some(atual);
                return Ok(info);
            }
            let endereco = atual.url.clone();
            // `fechar` mata e espera sair; num filho já morto os dois são nulos, e o
            // que importa é não deixar a porta nas mãos de um processo zumbi.
            let _ = atual.fechar().await;
            self.conta_caida(&endereco);
        }
        // A ponte é aberta nos dois braços. Não é descuido: o filho é um só, a config
        // injetada dele já aponta para a porta, e publicar a porta custa um ouvinte na
        // placa de retorno — nada que saia para a rede. O que decide se a resposta vem de
        // fora ou da GPU é o par nomeado em cada pedido, braço escolhido na tela.
        let (estado_ponte, token) = ponte.abrir().await?;
        let apontado = self.preferencias().binario;
        let achado = descobrir(&self.raiz, &apontado).await;
        let caminho = achado.caminho.clone().ok_or_else(|| {
            anyhow!(tr(
                "erros.opencodeAusente",
                &[("raiz", &achado.raiz), ("situacao", &format!("{:?}", achado.situacao))]
            ))
        })?;
        // A janela declarada nunca é menor que o teto de resposta: um servidor que
        // prometesse menos tokens de contexto do que de saída não caberia em si.
        let servidor = Servidor::abrir(
            Path::new(&caminho),
            &estado_ponte.url,
            &token,
            contexto.max(saida * 2),
            saida,
            &self.saida,
        )
        .await?;
        let info = self.rotulo(servidor.base());
        *trava_estado(&self.servidor) = Some(servidor);
        // Levantar um processo de fora que fala com a placa é um ato, e a folha é onde
        // ele fica. O endereço vai no lugar do corpo; a senha, nunca.
        let mut argumentos = serde_json::Map::new();
        argumentos.insert("endereco".into(), Value::String(info.url.clone()));
        argumentos.insert("binario".into(), Value::String(caminho));
        argumentos.insert("braco".into(), Value::String(info.braco.em_palavra().to_string()));
        argumentos
            .insert("provedor".into(), Value::String(format!("{}/{}", info.provedor, info.modelo)));
        let mut entrada = crate::registro::Entrada::abrir(
            PROVEDOR,
            "servidor",
            crate::permissions::ToolEffect::Rede,
            crate::permissions::AgentMode::Default,
            crate::registro::Veredicto::Aprovada,
            None,
            &argumentos,
        );
        entrada.fechar(0, true, None);
        let _ = self.registro.registrar(&entrada);
        Ok(info)
    }

    /// A folha registra o filho que a máquina achou morto. A linha é `ok: false`
    /// porque nada foi pedido a ele — é o fim de um servidor que a rota ainda anunciava.
    fn conta_caida(&self, endereco: &str) {
        let mut argumentos = serde_json::Map::new();
        argumentos.insert("endereco".into(), Value::String(endereco.to_string()));
        let mut entrada = crate::registro::Entrada::abrir(
            PROVEDOR,
            "servidor",
            crate::permissions::ToolEffect::Rede,
            crate::permissions::AgentMode::Default,
            crate::registro::Veredicto::Aprovada,
            None,
            &argumentos,
        );
        entrada.fechar(0, false, Some(&tr("erros.opencodeCaiuFora", &[])));
        let _ = self.registro.registrar(&entrada);
    }

    /// Derruba o filho e espera ele sair.
    pub async fn fechar(&self) -> Result<bool> {
        // A mesma chave de `abrir`: fechar no meio de uma prova de vida mataria o
        // filho que o outro lado acabara de decidir manter.
        let _chave = self.fecho.lock().await;
        let antigo = trava_estado(&self.servidor).take();
        let Some(antigo) = antigo else {
            return Ok(false);
        };
        let endereco = antigo.url.clone();
        antigo.fechar().await?;
        let mut argumentos = serde_json::Map::new();
        argumentos.insert("endereco".into(), Value::String(endereco));
        let mut entrada = crate::registro::Entrada::abrir(
            PROVEDOR,
            "servidor-parar",
            crate::permissions::ToolEffect::Rede,
            crate::permissions::AgentMode::Default,
            crate::registro::Veredicto::Aprovada,
            None,
            &argumentos,
        );
        entrada.fechar(0, true, None);
        let _ = self.registro.registrar(&entrada);
        Ok(true)
    }

    /// A rota pronta para gerar um turno com o braço escolhido, se houver servidor de pé.
    ///
    /// A recusa de um braço grátis sem modelo sai daqui, e não de uma troca para a placa:
    /// é a rota dizendo que o pedido não tem com quem ser feito.
    pub fn rota(&self, janela: usize) -> Result<Rota> {
        self.rota_para(self.alvo()?, janela)
    }

    /// Esquece a sessão desta conversa, em qualquer filho. A próxima pergunta abre outra.
    pub fn esquecer_sessao(&self, conversa: &str) {
        let sufixo = format!("|{conversa}");
        trava_estado(&self.sessoes).retain(|chave, _| !chave.ends_with(&sufixo));
    }

    /// A rota de um turno de conversa: a mesma sessão do `opencode` turno após turno.
    pub fn rota_da_conversa(&self, janela: usize, continuidade: Continuidade) -> Result<Rota> {
        let mut rota = self.rota(janela)?;
        rota.continuidade = Some((Arc::clone(&self.sessoes), continuidade));
        Ok(rota)
    }

    /// A rota com um par dito por fora. É o caminho da sonda, que percorre candidatos
    /// enquanto a escolha gravada ainda não existe.
    fn rota_para(&self, alvo: Alvo, janela: usize) -> Result<Rota> {
        let acesso = trava_estado(&self.servidor)
            .as_ref()
            .map(|s| s.acesso())
            .ok_or_else(|| anyhow!(tr("erros.opencodeServidorParado", &[])))?;
        Rota::novo(
            acesso,
            alvo,
            janela,
            Arc::clone(&self.registro),
            Arc::clone(&self.pastas),
        )
    }

    /// A cadeia toda que a tela mostra: o binário está lá, o filho está de pé, e no
    /// braço grátis o censo conta a conta e a sonda diz se o par da rota responde — com ou
    /// sem modelo escolhido antes. As duas medidas falham para dentro (`censo_erro`,
    /// `prova_erro`): o filho que acabou de subir continua entregue na resposta, porque a
    /// cadeia não é a medida, é a cadeia.
    ///
    /// Instalar não é desta cadeia: é de [`Maquina::garantir`], que roda na abertura do
    /// aplicativo — o dono pediu, em 2026-12-14, o `opencode` sempre presente e instalado
    /// sem clique. Esta cadeia só lê o que a garantia deixou.
    pub async fn erguer(
        &self,
        ponte: &crate::ai::ponte::Ponte,
        contexto: usize,
        saida: usize,
        janela: usize,
    ) -> Result<Cadeia> {
        let descoberta = self.descobrir().await;
        if descoberta.situacao != Situacao::Pronto {
            return Ok(Cadeia {
                descoberta,
                servindo: None,
                censo: None,
                prova: None,
                censo_erro: None,
                prova_erro: None,
                falta_instalar: true,
            });
        }
        // O filho primeiro: a sonda é um turno pela porta dele, e sem porta não há o que
        // provar — um censo sem filho levanta a tela dizendo «nada grátis» quando o que
        // falta é só o processo.
        let _ = self.abrir(ponte, contexto, saida).await?;
        let mut censo = None;
        let mut prova = None;
        let mut censo_erro = None;
        let mut prova_erro = None;
        let escolha = self.preferencias();
        // O braço grátis inteiro, não só o vazio que havia antes. Com um modelo já
        // escolhido o censo mede sem eleger (`eleger_no_vazio`) e a sonda percorre o
        // gravado primeiro (`candidatos_de_sonda`), então «conferir a cadeia» continua
        // dizendo o que a conta tem e se o par da rota responde — que é o que o botão
        // promete. Correr o censo na placa também não: ele pede lista para fora.
        if escolha.braco == Braco::Gratis {
            match self.catalogar().await {
                Ok(novo) => censo = Some(novo),
                Err(e) => censo_erro = Some(e.to_string()),
            }
            // Sem censo não há lista: a sonda lê o catálogo por conta própria, e rodá-la
            // depois de um catálogo que falhou seria pagar a mesma rede duas vezes para
            // ouvir a mesma recusa.
            if censo.is_some() {
                match self.provar(janela).await {
                    Ok(nova) => prova = Some(nova),
                    Err(e) => prova_erro = Some(e.to_string()),
                }
            }
        }
        // Relido depois da sonda porque é ela que grava o modelo: o rótulo entregue tem de
        // ser o par que respondeu, e não o que a máquina estava quando o `abrir` rodou.
        Ok(Cadeia {
            descoberta,
            servindo: self.servindo(),
            censo,
            prova,
            censo_erro,
            prova_erro,
            falta_instalar: false,
        })
    }
}

pub const EVENTO_GARANTIA: &str = "opencode-garantia";

/// Onde a garantia está, para a faixa da janela. Sai pelo evento `opencode-garantia`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "fase", rename_all = "camelCase")]
pub enum Garantia {
    Procurando,
    Instalando { linha: String },
    #[serde(rename_all = "camelCase")]
    Pronto { versao: String, caminho: String, instalou: bool },
    Falhou { erro: String },
}

impl Garantia {
    fn pronta(descoberta: Descoberta, instalou: bool) -> Self {
        Garantia::Pronto {
            versao: descoberta.versao.unwrap_or_default(),
            caminho: descoberta.caminho.unwrap_or_default(),
            instalou,
        }
    }
}

/// O que a cadeia devolve para a linha da rota na tela: os estados que ela mostra, ditos
/// de uma vez. `falta_instalar` é a palavra de máquina para o único passo que ainda é da
/// pessoa.
///
/// As duas causas não medidos saem junto com a medida ausente. Um censo que falha não é
/// um censo que não existia: engolir o erro deixaria a tela sem o chip e sem dizer por
/// quê, e o filho continuaria de pé enquanto o botão devolve `Err` — o que é pior, porque
/// `aplicar` da tela não roda num `Err` e o painel perde até o endereço que ele acabou de
/// levantar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cadeia {
    pub descoberta: Descoberta,
    pub servindo: Option<Servindo>,
    pub censo: Option<Censo>,
    pub prova: Option<Prova>,
    pub censo_erro: Option<String>,
    pub prova_erro: Option<String>,
    pub falta_instalar: bool,
}

// ---------------------------------------------------------------------------
// A ferramenta do laço: `rota_perguntar`
// ---------------------------------------------------------------------------

/// As peças que a ferramenta da rota precisa, reunidas uma vez na abertura.
///
/// O despacho de ferramenta é síncrono e roda num `spawn_blocking` do runtime do turno,
/// onde não há `State<AppState>` na mão. É o mesmo acordo de `agenda::instalar` e do
/// cadastro de `agentes.rs`: o estado gerido é entregue uma vez, na abertura, e a
/// ferramenta lê dali em vez de fingir que fabrica uma máquina à parte — duas `Maquina`
/// seriam dois slots de filho, e a tela mostraria a cara de uma enquanto a outra trabalha.
struct Mao {
    maquina: Arc<Maquina>,
    ponte: Arc<ponte::Ponte>,
    ai: Arc<crate::state::AiRuntime>,
}

static MAO: OnceLock<Mao> = OnceLock::new();

/// Entrega à rota o que só existe depois de o aplicativo estar de pé. Chamada uma vez em
/// `setup`; chamar de novo não troca nada, porque a máquina do estado gerido é a única
/// verdade e uma segunda foto dela seria um filho órfão do encerramento. O nome diz
/// "ferramenta" porque `instalar` já é o do binário de fora (`:540`).
pub fn ferramenta_instalar(
    maquina: &Arc<Maquina>,
    ponte: &Arc<ponte::Ponte>,
    ai: &Arc<crate::state::AiRuntime>,
) {
    let _ = MAO.set(Mao {
        maquina: Arc::clone(maquina),
        ponte: Arc::clone(ponte),
        ai: Arc::clone(ai),
    });
}

/// Nome da ferramenta no catálogo. É o que o modelo lê depois do prefixo do conector
/// (`computador__rota_perguntar`).
pub const FERRAMENTA_ROTA: &str = "rota_perguntar";

/// A declaração da ferramenta. O efeito é `Rede` de propósito: o parecer sai da máquina
/// para o provedor que a rota usa, e é o único efeito que nenhum modo aprova sozinho
/// (`local/mod.rs:680`). classificar isto de `ReadOnly` transformaria o cartão em rodapé.
pub fn ferramenta_rota() -> crate::local::Ferramenta {
    crate::local::ferramenta(
        FERRAMENTA_ROTA,
        "rotaPerguntar",
        crate::permissions::ToolEffect::Rede,
        crate::local::objeto(
            json!({
                "pergunta": crate::local::campo("string", "pergunta"),
                "motivo": crate::local::campo("string", "motivo"),
            }),
            &["pergunta"],
        ),
    )
}

/// O passo com que o `Parar` é olhado durante um turno da rota. É o mesmo passo do
/// `cmd` (`PASSO`, `local/terminal.rs:22`): abaixo disso o fio acorda mais que o humano percebe,
/// acima disso o Parar vira espera.
const PASSO_DA_PARADA: Duration = Duration::from_millis(30);

/// Ponte entre o `Parar` do turno — uma closure — e a reserva, que lê um `AtomicBool`.
///
/// Sem este fio o `Parar` devolvia a conversa e o turno da rota corria até o fim dentro
/// do `gerar`, exatamente o defeito que a volta do `cmd` já tinha custado corrigir. O
/// `Drop` é o que garante que o fio morre: a ferramenta devolve por três caminhos e um
/// deles é o pânico de outro código.
struct Vigia {
    acabou: Arc<AtomicBool>,
    fio: Option<std::thread::JoinHandle<()>>,
}

impl Vigia {
    /// `None` quando o fio não nasce. Preferir um turno que ignora o Parar a um turno que
    /// não acontece é uma escolha, e ela é dita aqui em vez de virar um pânico.
    fn novo(parada: &crate::local::Parada, sinal: &Arc<AtomicBool>) -> Option<Self> {
        let acabou = Arc::new(AtomicBool::new(false));
        let parada = Arc::clone(parada);
        let le_sinal = Arc::clone(sinal);
        let olha = Arc::clone(&acabou);
        let fio = std::thread::Builder::new()
            .name("aether-rota-parar".to_string())
            .spawn(move || {
                while !olha.load(Ordering::Relaxed) {
                    if parada() {
                        le_sinal.store(true, Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(PASSO_DA_PARADA);
                }
            })
            .ok()?;
        Some(Self { acabou, fio: Some(fio) })
    }
}

impl Drop for Vigia {
    fn drop(&mut self) {
        self.acabou.store(true, Ordering::Relaxed);
        if let Some(fio) = self.fio.take() {
            let _ = fio.join();
        }
    }
}

/// Veste o parecer da reserva como cartão de ferramenta.
///
/// O `Parecer` entra como texto lido e o `Vazio` entra como cartão de erro com a causa:
/// `concluir` (`mcp/execucao.rs:473`) rubrica os dois como ato que aconteceu e falhou, que
/// é outra coisa de o portão ter negado. Uma função só porque a regra tem duas pontas que
/// um teste precisa alcançar sem levantar um filho de 213 megabytes.
fn escala_em_saida(rotulo: &str, escala: crate::ai::session::Escala, ms: u64) -> crate::local::Saida {
    use crate::ai::session::Escala;
    use crate::local::{Saida, Vista};
    match escala {
        Escala::Parecer { quem, texto } => {
            let visto = texto.clone();
            Saida::nova(texto, Vista::Parecer { quem, texto: visto, ms })
        }
        Escala::Vazio { por_que } => Saida {
            texto: por_que.clone(),
            vista: Vista::Parecer { quem: rotulo.to_string(), texto: por_que, ms },
            erro: true,
        },
    }
}

/// Um pedido de fora dentro do turno de dentro: o modelo pergunta, a rota responde, e o
/// parecer entra como resultado de ferramenta — sem trocar o roteador da conversa e sem
/// esperar o terceiro tropeço do laço (§14 da folha de rota).
///
/// A escala é a do dono (`geracao.json`), a sessão é nova de propósito: amarrar a
/// ferramenta à sessão da conversa era pedir à rota memória que ela não pediu, e a volta
/// viva de §14 mostrou o rótulo trocando de dono quando a sessão é compartilhada.
pub fn rota_perguntar(
    args: &serde_json::Map<String, Value>,
    parada: Option<crate::local::Parada>,
) -> Result<crate::local::Saida> {
    let mao = MAO.get().ok_or_else(|| anyhow!(tr("erros.rotaSemMaquina", &[])))?;
    let runtime = tokio::runtime::Handle::try_current()
        .map_err(|_| anyhow!(tr("erros.rotaSemMaquina", &[])))?;
    let pergunta = crate::local::obrigatorio(args, "pergunta")?;
    let ajustes = mao.ai.ajustes();
    let janela = mao.ai.janela().unwrap_or(ajustes.contexto as usize);
    // O rótulo é lido antes de `abrir`: é ele que diz a quem lê a folha qual par estava
    // gravado quando o pedido saiu, e `abrir` pode trocar o par no meio (braço grátis).
    let rotulo = match mao.maquina.alvo() {
        Ok(alvo) => format!("opencode · {}/{}", alvo.provedor, alvo.modelo),
        Err(_) => "opencode".to_string(),
    };
    let pedido = match crate::local::texto(args, "motivo") {
        Some(motivo) => format!(
            "{}\n\n{}",
            tr("conversa.rotaPergunta", &[("pergunta", &pergunta)]),
            tr("conversa.rotaMotivo", &[("motivo", &motivo)]),
        ),
        None => tr("conversa.rotaPergunta", &[("pergunta", &pergunta)]),
    };
    // `abrir` é chamado sempre, e não só quando falta servidor: é ele que testa a vida do
    // filho, e um slot herdado de porta morta erraria no mesmo lugar do turno (§14.4).
    let sinal = Arc::new(AtomicBool::new(false));
    let vigia = parada.as_ref().and_then(|p| Vigia::novo(p, &sinal));
    runtime.block_on(mao.maquina.abrir(
        &mao.ponte,
        ajustes.contexto as usize,
        ajustes.max_tokens as usize,
    ))?;
    let mut rota = mao.maquina.rota(janela)?;
    let inicio = Instant::now();
    let escala = crate::commands::reserva_perguntada(
        rotulo.clone(),
        &mut rota,
        pedido,
        &ajustes.amostragem(),
        &sinal,
    );
    let ms = inicio.elapsed().as_millis() as u64;
    drop(vigia);
    Ok(escala_em_saida(&rotulo, escala, ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evento(tipo: &str, props: Value) -> Value {
        json!({ "id": "evt_teste", "type": tipo, "properties": props })
    }

    // -----------------------------------------------------------------------
    // O binário
    // -----------------------------------------------------------------------

    #[test]
    fn a_saida_do_version_e_um_numero_e_o_resto_nao() {
        assert_eq!(versao_na_saida("1.19.6").as_deref(), Some("1.19.6"));
        // Alguns binários escrevem um aviso antes; o número continua lá, e é ele que
        // a rota guarda como evidência de que o executável serve.
        assert_eq!(versao_na_saida("opencode 1.20.0\n").as_deref(), Some("1.20.0"));
        assert_eq!(versao_na_saida("v1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(versao_na_saida("Error: postinstall não rodou"), None);
        assert_eq!(versao_na_saida(""), None);
        // Um dígito sozinho não é versão: seria a linha de um qualquer contador.
        assert_eq!(versao_na_saida("3"), None);
    }

    #[test]
    fn os_lugares_dos_instaladores_conhecidos_entram_na_procura() {
        let casa = Path::new("C:/casa-de-teste");
        let roaming = Path::new("C:/casa-de-teste/AppData/Roaming");
        let lista = casas_conhecidas(Some(casa), Some(roaming));
        assert!(lista.contains(&casa.join(".opencode").join("bin")), "{lista:?}");
        assert!(lista.contains(&casa.join(".bun").join("bin")), "{lista:?}");
        if cfg!(windows) {
            assert!(lista.contains(&roaming.join("npm")), "{lista:?}");
        }
        // Sem casa conhecida, a lista não inventa uma.
        assert!(casas_conhecidas(None, None).iter().all(|p| !p.starts_with(casa)));
        // E a procura de verdade olha lá: o instalador oficial desta máquina deixou o
        // binário em `~/.opencode/bin`, fora do `PATH`.
        let variavel = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let real = PathBuf::from(std::env::var_os(variavel).expect("a casa do usuário"));
        let esperado = real.join(".opencode").join("bin").join(nome_do_binario());
        assert!(candidatos(Path::new("C:/raiz"), "").contains(&esperado), "{esperado:?}");
    }

    #[test]
    fn a_instalacao_pede_a_versao_medida_e_nao_a_ultima() {
        let argumentos = argumentos_do_npm(Path::new("C:/raiz"));
        assert_eq!(argumentos.last().map(String::as_str), Some("opencode-ai@1.19.6"));
        assert!(!argumentos.iter().any(|a| a == "-g" || a == "--global"));
        let url = url_do_release();
        assert!(url.contains("/download/v1.19.6/"), "{url}");
        if cfg!(all(windows, target_arch = "x86_64")) {
            // O nome lido na API do GitHub em 2026-12-14.
            assert!(url.ends_with("/opencode-windows-x64.zip"), "{url}");
        }
    }

    #[test]
    fn a_versao_mais_velha_que_a_medida_e_reconhecida() {
        // As duas desta máquina: o instalador oficial e o aninhado do npm.
        assert!(mais_velha("1.14.48", VERSAO));
        assert!(!mais_velha("1.19.6", VERSAO));
        // Número a número, não texto: «1.100» é mais nova que «1.19».
        assert!(!mais_velha("1.100.0", VERSAO));
        assert!(!mais_velha("2.0.0", VERSAO));
    }

    #[test]
    fn a_fase_da_garantia_tem_a_forma_que_a_tela_le() {
        let pronta = Garantia::Pronto { versao: "1.19.6".into(), caminho: "x".into(), instalou: true };
        assert_eq!(
            serde_json::to_value(&pronta).unwrap(),
            json!({"fase": "pronto", "versao": "1.19.6", "caminho": "x", "instalou": true})
        );
        assert_eq!(
            serde_json::to_value(Garantia::Instalando { linha: "l".into() }).unwrap(),
            json!({"fase": "instalando", "linha": "l"})
        );
        assert_eq!(serde_json::to_value(Garantia::Procurando).unwrap(), json!({"fase": "procurando"}));
    }

    /// Baixa de verdade (≈ 82 MB no Windows). Fica fora da suíte; roda com
    /// `cargo test --lib o_release_oficial -- --ignored`.
    #[test]
    #[ignore]
    fn o_release_oficial_baixa_extrai_e_responde_a_versao() {
        let raiz = std::env::temp_dir().join("aether-opencode-release-teste");
        let _ = std::fs::remove_dir_all(&raiz);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut linhas = Vec::new();
        runtime
            .block_on(baixar_release(&raiz, &AtomicBool::new(false), &mut |l: &str| linhas.push(l.to_string())))
            .unwrap();
        let achada = runtime.block_on(descobrir(&raiz, ""));
        assert_eq!(achada.situacao, Situacao::Pronto, "{achada:?}");
        assert_eq!(achada.versao.as_deref(), Some(VERSAO));
        assert_eq!(
            achada.caminho.as_deref(),
            Some(raiz.join("bin").join(nome_do_binario()).display().to_string().as_str())
        );
        assert!(!raiz.join(arquivo_do_release()).exists(), "o arquivo baixado ficou no disco");
        assert!(!linhas.is_empty());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_aninhado_da_plataforma_esta_na_lista_e_a_raiz_vem_primeiro() {
        let raiz = Path::new("C:/aether-teste-opencode");
        let lista = candidatos(raiz, "");
        let bin = nome_do_binario();
        // A raiz do aplicativo inteira antes de qualquer pasta de fora: o que o
        // Aether instalou é conhecido e não compete com o npm global de alguém.
        let fora = lista.iter().position(|c| !c.starts_with(raiz)).expect("o PATH é olhado");
        assert!(fora >= 4, "os quatro candidatos da raiz vêm antes: {fora}");
        assert!(
            lista.contains(
                &raiz
                    .join("node_modules")
                    .join(PACOTE)
                    .join("node_modules")
                    .join(pacote_da_plataforma())
                    .join("bin")
                    .join(bin)
            ),
            "o binário aninhado dentro do pacote-mãe é o que existe nesta máquina"
        );
        let pastas = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).filter(|d| !d.as_os_str().is_empty()).count())
            .unwrap_or(0);
        assert!(
            lista.len() >= 4 + pastas,
            "a raiz sozinha não explica {} candidatos para {} pastas",
            lista.len(),
            pastas
        );
        let mut vistos = std::collections::HashSet::new();
        for c in &lista {
            assert!(vistos.insert(c.clone()), "candidato repetido testaria o mesmo duas vezes");
        }
    }

    /// A descoberta nesta máquina, com o npm de verdade no caminho.
    ///
    /// Ignorada de propósito: ela depende do que está instalado no PC de quem corre,
    /// e uma suíte que verifica o ambiente em vez do código fica vermelha na máquina de
    /// outra pessoa. Rodá-la é a prova de que a rota acha o binário real em vez do
    /// shim de 479 bytes — `cargo test --lib opencode -- --ignored`.
    #[tokio::test]
    #[ignore = "lida o npm da máquina de quem roda"]
    async fn a_rota_encontra_o_binario_real() {
        let raiz = std::env::temp_dir().join("aether-opencode-inexistente");
        let obtida = descobrir(&raiz, "").await;
        assert_eq!(obtida.situacao, Situacao::Pronto, "{obtida:?}");
        let caminho = obtida.caminho.expect("pronto tem caminho");
        // O critério físico do conserto: o shim do pacote-mãe tem 479 bytes e o
        // binário da plataforma, 213 megabytes. Mais de dez megabytes só pode ser ele.
        let tamanho = std::fs::metadata(&caminho).map(|m| m.len()).unwrap_or(0);
        assert!(
            tamanho > 10_000_000,
            "a rota achou um placeholder de {tamanho} bytes em {caminho}"
        );
        let versao = obtida.versao.expect("pronto tem versão");
        assert!(versao.split('.').count() >= 2, "versão lida: {versao}");
    }

    /// A cadeia inteira que não depende da placa: o binário real sobe, a config
    /// injetada pela variável de ambiente chega ao servidor e a senha dele abre o
    /// caminho. Ignorada de propósito — levanta um processo de 213 megabytes.
    ///
    /// Rodar isto é a prova de que a rota não está imaginando o endereço: é o
    /// `opencode` de verdade lendo o provedor que aponta para a ponte.
    #[tokio::test]
    #[ignore = "levanta o servidor opencode real"]
    async fn o_servidor_real_le_a_config_da_ponte() {
        let raiz = std::env::temp_dir().join("aether-opencode-inexistente");
        let achado = descobrir(&raiz, "").await;
        assert_eq!(achado.situacao, Situacao::Pronto, "{achado:?}");
        let binario = PathBuf::from(achado.caminho.expect("pronto tem caminho"));
        let servidor = Servidor::abrir(
            &binario,
            "http://127.0.0.1:59999/v1",
            "token-da-sonda",
            8192,
            1024,
            &Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .expect("o servidor real responde");
        let resposta = servidor
            .pedido(reqwest::Method::GET, "/config")
            .send()
            .await
            .expect("o caminho de config responde");
        assert!(resposta.status().is_success(), "status {}", resposta.status());
        let valor: Value = resposta.json().await.expect("a config é JSON");
        let provedor = &valor["provider"][PROVEDOR];
        assert_eq!(provedor["npm"], PACOTE_DO_MODELO, "o provedor chegou injetado");
        assert_eq!(provedor["options"]["baseURL"], "http://127.0.0.1:59999/v1");
        // Medido: o servidor resolve `{env:AETHER_PONTE_TOKEN}` ao responder `/config`
        // e devolve o valor que o filho recebeu no ambiente. É a prova de que a
        // indireção funciona — e de que o texto que escrevemos nunca levou o token.
        assert_eq!(provedor["options"]["apiKey"], "token-da-sonda");
        servidor.fechar().await.expect("o filho sai");
    }

    /// Um provedor da forma da ponte que emudece antes de falar: é o pré-fill lento da
    /// placa reproduzido sem placa. A resposta é o SSE de `chat.completion.chunk` com o
    /// `finish_reason` e o `[DONE]`, iguais aos que a ponte escreve.
    fn provedor_queto(calma: Duration) -> u16 {
        use std::io::{Read, Write};
        let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta do provedor");
        let porta = escuta.local_addr().expect("porta do provedor").port();
        std::thread::spawn(move || {
            for aceito in escuta.incoming() {
                let Ok(mut fluxo) = aceito else { break };
                let _ = fluxo.set_read_timeout(Some(Duration::from_secs(5)));
                let mut pedido = vec![0u8; 128 * 1024];
                let _ = fluxo.read(&mut pedido);
                std::thread::sleep(calma);
                let fatia = |texto: &str, fim: Option<&str>| {
                    format!(
                        "data: {}\n\n",
                        json!({
                            "id": "sonda",
                            "object": "chat.completion.chunk",
                            "created": 0,
                            "model": MODELO,
                            "choices": [{
                                "index": 0,
                                "delta": if fim.is_some() { json!({}) }
                                         else { json!({"content": texto}) },
                                "finish_reason": fim,
                            }],
                            "usage": {"prompt_tokens": 10, "completion_tokens": 2,
                                      "total_tokens": 12},
                        })
                    )
                };
                let corpo = format!(
                    "{}{}{}",
                    fatia("olá", None),
                    fatia("", Some("stop")),
                    "data: [DONE]\n\n"
                );
                let cabecalho = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\r\n",
                    corpo.len()
                );
                let _ = fluxo.write_all(cabecalho.as_bytes());
                let _ = fluxo.write_all(corpo.as_bytes());
                let _ = fluxo.flush();
            }
        });
        porta
    }

    /// O turno inteiro contra o binário real com o provedor calado mais que o prazo de
    /// vinte segundos que a rota tinha — a forma exata do que a placa faz e do que a
    /// reclamação do dono é feita: uma volta pela ponte leva de 60 a 119 segundos, o
    /// `/event` não tem o que dizer enquanto espera, e o `POST /message` só devolve a
    /// cabeça da resposta quando o turno acaba. Contra um cliente com prazo total, esta
    /// sonda morre com a frase que ele viu: `error sending request for url (…/message)`.
    ///
    /// Vinte e um segundos não são preciosismo: é o número que faz o teste passar a
    /// existir. Com uma calma menor, o prazo de vinte voltaria escondido.
    ///
    /// Ignorada porque depende do `opencode.exe` de 203 megabytes de quem roda. Rodá-la é
    /// a prova de que a rota fala com o servidor de verdade e não só com a imitação dos
    /// testes: `cargo test --lib -- --ignored o_turno_real`.
    ///
    /// O servidor vive num runtime e a rota no dela, como em produção — é por isso que
    /// isto é um `#[test]` e não um `#[tokio::test]`: o `Drop` de um runtime aninhado sob
    /// contexto de runtime pânico em vez de falhar.
    #[test]
    #[ignore = "levanta o servidor opencode real, que é binário de quem roda"]
    fn o_turno_real_sobrevive_ao_silencio_do_provedor() {
        // Acima do `PRAZO_SERVIDOR` de vinte segundos: é o que senta o prazo antigo no
        // banco dos réus, em vez de deixar ele passar escondido.
        const CALMA: Duration = Duration::from_secs(21);
        let raiz = std::env::temp_dir().join("aether-opencode-inexistente");
        let medidor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime da descoberta");
        let achado = medidor.block_on(descobrir(&raiz, ""));
        drop(medidor);
        assert_eq!(achado.situacao, Situacao::Pronto, "{achado:?}");
        let binario = PathBuf::from(achado.caminho.expect("pronto tem caminho"));

        let porta = provedor_queto(CALMA);
        let eco = Arc::new(Mutex::new(VecDeque::new()));
        let ai = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime do servidor de teste");
        let (acesso, servidor) = ai.block_on(async {
            let servidor = Servidor::abrir(
                &binario,
                &format!("http://127.0.0.1:{porta}/v1"),
                "token-da-sonda",
                8192,
                1024,
                &eco,
            )
            .await
            .expect("o servidor real responde");
            (servidor.acesso(), servidor)
        });
        let rota = Rota::novo(
            acesso,
            Alvo::placa(),
            4096,
            crate::registro::Registro::em_memoria().expect("registro de teste"),
            pastas_de_teste(),
        )
        .expect("rota de teste");

        let inicio = Instant::now();
        let (texto, encerrado, lidos) = rota.runtime.block_on(async {
            let sessao = rota.sessao().await.expect("sessão do servidor real");
            let mut vistos: Vec<String> = Vec::new();
            let andamento = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |emission: Emission| {
                    if let Emission::Delta(texto) = emission {
                        vistos.push(texto);
                    }
                })
                .await
                .expect("o turno real passou pelo silêncio do provedor");
            (andamento.texto, andamento.encerrado, vistos)
        });
        let durou = inicio.elapsed();
        ai.block_on(servidor.fechar()).expect("o filho sai");

        assert_eq!(texto, "olá", "o texto do provedor não chegou pela rota");
        assert!(encerrado, "quem fechou o turno não foi a sessão ociosa do servidor real");
        assert_eq!(lidos, vec!["olá".to_string()], "a tela viu o mesmo texto que a conta");
        assert!(durou >= CALMA, "o silêncio do provedor não foi esperado: {durou:?}");
    }

    // -----------------------------------------------------------------------
    // A vida do filho
    // -----------------------------------------------------------------------

    /// Um filho real e minúsculo: a prova é da regra que decide «ele atende?», não do
    /// `opencode`. Vinte segundos de `ping` duram mais que o teste e menos que a janela.
    fn filho_que_fica() -> Child {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping", "-n", "20", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 20"]);
            c
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.
        cmd.kill_on_drop(true).spawn().expect("a sonda nasce")
    }

    /// Uma porta que atende qualquer pedido com 200 e nada mais. É o «escuta» que o
    /// teste de vida procura — o conteúdo da resposta não entra na decisão.
    ///
    /// O pedido precisa ser lido antes da resposta sair. Um socket fechado com bytes
    /// ainda não lidos na fila de entrada ganha um RST no lugar do FIN, e o cliente vê a
    /// conexão derrubada em vez do 200: foi exatamente assim que esta sonda mentiu na
    /// primeira vez que rodou, e a mentira ia aparecer como «a rota não levanta».
    async fn porta_que_responde() -> u16 {
        use std::net::{Ipv4Addr, SocketAddr};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let ouvinte = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .expect("porta de sonda");
        let porta = ouvinte.local_addr().expect("porta conhecida").port();
        tokio::spawn(async move {
            loop {
                let Ok((mut fluxo, _)) = ouvinte.accept().await else { break };
                let mut recebido = [0u8; 4096];
                let _ = fluxo.read(&mut recebido).await;
                let _ = fluxo
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await;
                let _ = fluxo.flush().await;
                let _ = fluxo.shutdown().await;
            }
        });
        porta
    }

    fn servidor_de_sonda(filho: Child, porta: u16) -> Servidor {
        Servidor {
            filho,
            url: format!("http://127.0.0.1:{porta}"),
            porta,
            senha: "sonda".to_string(),
            ponte: "sonda".to_string(),
            cliente: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    async fn o_filho_que_saiu_nao_e_entregue_como_vivo() {
        let porta = porta_que_responde().await;
        let mut servidor = servidor_de_sonda(filho_que_fica(), porta);
        assert!(servidor.vivo().await, "porta respondendo e filho de pé: não é vivo");
        // A morte que o slot precisa ver: o processo sai, a porta continua sem dono, e
        // é o `try_wait` que conta — sem ele a rota entregaria um endereço defunto.
        servidor.filho.start_kill().expect("derrubar a sonda");
        servidor.filho.wait().await.expect("a sonda saiu");
        assert!(!servidor.vivo().await, "o filho que saiu foi entregue como vivo");
    }

    #[tokio::test]
    async fn o_filho_vivo_na_porta_muda_nao_e_entregue_como_vivo() {
        // A outra morte: o processo está lá, mas ninguém escuta no endereço. Um pedido
        // pela rota bateria num `connection refused` e a pessoa veria a rota «aberta».
        let mut servidor = servidor_de_sonda(filho_que_fica(), 1);
        servidor.url = "http://127.0.0.1:1".to_string();
        assert!(!servidor.vivo().await, "a porta muda foi entregue como viva");
    }

    /// A cadeia inteira do eco, do lado de fora do `opencode`: um filho real escreve no
    /// erro, o leitor bebe o tubo e a linha chega ao anel. É o que faltava na última
    /// morte do servidor — o processo saiu e não sobrou nenhuma palavra dele.
    ///
    /// Não usa o binário da rota de propósito: o que se prova aqui é o tubo, e um filho
    /// de 213 megabytes provaria a mesma coisa mais devagar.
    #[tokio::test]
    async fn a_saida_do_filho_chega_ao_anel() {
        let eco = Arc::new(Mutex::new(VecDeque::new()));
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo linha-do-filho 1>&2"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo linha-do-filho 1>&2"]);
            c
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.
        let mut filho = cmd.kill_on_drop(true).spawn().expect("a sonda nasce");
        let tubo = filho.stderr.take().expect("o filho nasce com tubo");
        let leitor = regar(tubo, Arc::clone(&eco));
        filho.wait().await.expect("o filho sai");
        // O handle só termina quando o tubo fecha — esperar por ele é o que prova que a
        // leitura chegou ao fim e não deixou uma linha presa no meio do caminho.
        tokio::time::timeout(Duration::from_secs(10), leitor)
            .await
            .expect("o leitor termina com o filho")
            .expect("o leitor não panica");
        let ditas = trava_estado(&eco).iter().cloned().collect::<Vec<_>>().join(" | ");
        assert!(
            ditas.contains("linha-do-filho"),
            "o anel não recebeu o que o filho disse: {ditas:?}"
        );
    }

    #[test]
    fn o_eco_da_saida_guarda_a_ordem_e_para_no_teto() {
        let eco: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
        for n in 0..(LINHAS_DA_SAIDA + 7) {
            ecoa(&eco, n.to_string());
        }
        let guarda = eco.lock().unwrap();
        // Estourou, mas não passou: o anel conta as últimas, não acumula a vida do filho.
        assert_eq!(guarda.len(), LINHAS_DA_SAIDA, "o anel passou do teto");
        // A ordem é a em que saiu, e a linha mais nova é justamente a que interessa.
        let ultimo = (LINHAS_DA_SAIDA + 6).to_string();
        assert_eq!(guarda.back(), Some(&ultimo), "a linha mais nova não é a última dita");
        let penultima = (LINHAS_DA_SAIDA + 5).to_string();
        assert_eq!(guarda.get(LINHAS_DA_SAIDA - 2), Some(&penultima));
    }

    #[test]
    fn o_anel_da_saida_sobrevive_ao_slot_que_ele_descreve() {
        // A pergunta «por que caiu» chega depois de o filho sair, quando o slot já está
        // vazio. É por isso que o anel é da máquina e não do servidor.
        let maquina = Maquina::novo(
            crate::registro::Registro::em_memoria().expect("registro de teste na memória"),
            std::env::temp_dir(),
            std::env::temp_dir().join("aether-opencode-anel.json"),
            pastas_de_teste(),
        );
        ecoa(&maquina.saida, "linha do filho".to_string());
        assert!(maquina.servindo().is_none(), "a máquina não inventa servidor");
        assert_eq!(maquina.linhas(), vec!["linha do filho".to_string()]);
    }

    #[test]
    fn o_irmao_de_plataforma_e_nome_de_ste_sistema() {
        // Não é adivinhação: é o nome que o próprio `opencode-ai` declara em
        // `optionalDependencies`, lido na máquina onde ele foi instalado.
        assert!(pacote_da_plataforma().starts_with("opencode-"));
        assert!(nome_do_binario().starts_with("opencode"));
        if cfg!(windows) {
            assert_eq!(nome_do_binario(), "opencode.exe");
            assert_eq!(pacote_da_plataforma(), "opencode-windows-x64");
        }
    }

    // -----------------------------------------------------------------------
    // A config injetada
    // -----------------------------------------------------------------------

    #[test]
    fn a_config_aponta_para_a_ponte_sem_levar_o_segredo_no_texto() {
        let config = config_injetada("http://127.0.0.1:54321/v1", 8192, 1024);
        let provedor = &config["provider"][PROVEDOR];
        assert_eq!(provedor["npm"], PACOTE_DO_MODELO);
        assert_eq!(provedor["options"]["baseURL"], "http://127.0.0.1:54321/v1");
        // A chave é uma referência de ambiente, não o token: o texto da config é o
        // que um log, uma folha ou uma tela copiaria.
        assert_eq!(
            provedor["options"]["apiKey"],
            format!("{{env:{}}}", ponte::VARIAVEL_TOKEN)
        );
        assert_eq!(provedor["models"][MODELO]["limit"]["context"], 8192);
        assert_eq!(provedor["models"][MODELO]["limit"]["output"], 1024);
        assert!(!config.to_string().contains("Bearer"), "nenhum cabeçalho mora aqui");
    }

    #[test]
    fn o_ruleset_pede_em_tudo_e_nao_libera_nada() {
        // O padrão do agente `build` do próprio `opencode` é liberar. Esta rota não
        // herda esse padrão: tudo vira `ask`, e o `ask` é recusado na leitura do fluxo.
        let regras = ruleset();
        assert!(!regras.is_empty());
        for regra in &regras {
            assert_eq!(regra["action"], "ask", "{regra}");
            assert_eq!(regra["permission"], "*");
            assert_eq!(regra["pattern"], "*");
        }
        assert_eq!(RECUSA, "reject", "a resposta dada ao pedido é uma recusa");
    }

    // -----------------------------------------------------------------------
    // O fluxo de eventos
    // -----------------------------------------------------------------------

    #[test]
    fn o_delta_de_texto_vira_emissao_e_as_outras_partes_nao() {
        let mut andamento = Andamento::default();
        let legado = evento(
            DELTA_LEGADO,
            json!({"sessionID": "ses_1", "messageID": "msg_1", "partID": "prt_1",
                   "field": "text", "delta": "olá"}),
        );
        assert_eq!(absorver(&legado, "ses_1", &mut andamento).as_deref(), Some("olá"));
        // A mesma linha serve ao raciocínio e à entrada de ferramenta: só texto sai.
        let raciocinio = evento(
            DELTA_LEGADO,
            json!({"sessionID": "ses_1", "messageID": "msg_1", "partID": "prt_1",
                   "field": "reasoning", "delta": "penso"}),
        );
        assert_eq!(absorver(&raciocinio, "ses_1", &mut andamento), None);
        let novo = evento(
            DELTA_NOVO,
            json!({"timestamp": 1, "sessionID": "ses_1", "assistantMessageID": "msg_1",
                   "textID": "txt_1", "delta": " mundo"}),
        );
        assert_eq!(absorver(&novo, "ses_1", &mut andamento).as_deref(), Some(" mundo"));
        assert_eq!(andamento.texto, "olá mundo", "a conta do turno é o que a pessoa leu");
    }

    #[test]
    fn a_fala_de_outra_sessao_nao_entra_nesta() {
        // O `/event` é global ao servidor. Duas conversas abertas — ou uma sessão
        // filha — escreveriam uma na resposta da outra sem este filtro.
        let mut andamento = Andamento::default();
        let alheio = evento(
            DELTA_LEGADO,
            json!({"sessionID": "ses_outra", "messageID": "msg_1", "partID": "prt_1",
                   "field": "text", "delta": "não é meu"}),
        );
        assert_eq!(absorver(&alheio, "ses_1", &mut andamento), None);
        assert_eq!(andamento.texto, "");
    }

    #[test]
    fn a_conta_vem_do_fim_do_passo_e_o_cache_vem_junto() {
        let mut andamento = Andamento::default();
        // Os dois nomes abaixo são escritos à mão, e não copiados das constantes
        // `FIM_DE_PASSO` e `FIM_DE_MENSAGEM`: o mutante que troca uma constante por um
        // nome com um caractere a mais deixa de casar com nada, e um teste que cita a
        // constante continua verde — provando nada. O que os testes seguram é o nome de
        // fio que o servidor mandou, medido no censo de 2026-12-15
        // (`scratch/probe-tokens.log`): `message.updated` chega, `session.next.*` não.
        let passo = evento(
            "session.next.step.ended",
            json!({"timestamp": 1, "sessionID": "ses_1", "assistantMessageID": "msg_1",
                   "finish": "stop", "cost": 0,
                   "tokens": {"input": 120, "output": 34, "reasoning": 7,
                              "cache": {"read": 96, "write": 0}}}),
        );
        assert_eq!(absorver(&passo, "ses_1", &mut andamento), None);
        // A mesma aritmética da mensagem do assistente: o `input` do servidor é o que ele
        // recalculou, então o pedido inteiro é `input + cache.read` (216); o `output`
        // exclui o raciocínio, então o gerado inteiro é `output + reasoning` (41).
        assert_eq!(andamento.entrada, 216);
        assert_eq!(andamento.saida, 41);
        // `cache.read` é o que o motor não recalculou: o mesmo papel do
        // `reused_tokens` da placa, contado do outro lado.
        assert_eq!(andamento.em_cache, 96);
    }

    #[test]
    fn a_conta_chega_na_mensagem_do_assistente() {
        let mut andamento = Andamento::default();
        // O evento de verdade copiado de `scratch/probe-cache.log`: o 1.19.6 escreve a
        // conta do turno em `message.updated`, e o `info` traz os números que ele tirou
        // de um `usage` que pediu 4242 com 1000 de cache e 1717 com 7 de raciocínio.
        let mensagem = evento(
            "message.updated",
            json!({"sessionID": "ses_1", "info": {"id": "msg_1", "role": "assistant",
                    "sessionID": "ses_1", "finish": "stop", "cost": 0,
                    "tokens": {"total": 5959, "input": 3242, "output": 1710, "reasoning": 7,
                               "cache": {"read": 1000, "write": 0}}}}),
        );
        assert_eq!(absorver(&mensagem, "ses_1", &mut andamento), None);
        // O pedido inteiro (4242) e o gerado inteiro (1717): o que o provedor cobrou, e
        // não as metades que o servidor separou em `input` e `output`.
        assert_eq!(andamento.entrada, 4242);
        assert_eq!(andamento.saida, 1717);
        assert_eq!(andamento.em_cache, 1000);
        // Evento de conta não fala e não fecha a volta.
        assert_eq!(andamento.texto, "");
        assert!(!andamento.encerrado);
    }

    #[test]
    fn a_mensagem_de_pedido_nao_faz_a_conta() {
        let mut andamento = Andamento::default();
        // O `message.updated` do pedido, como o censo o mostrou: sem campo `tokens`.
        // O `tokens` aqui é sintético — é o que a régua do papel tem de recusar caso um
        // servidor um dia escreva a conta na mensagem do usuário; sem ela esse número
        // entraria como saída do motor.
        let pedido = evento(
            "message.updated",
            json!({"sessionID": "ses_1", "info": {"id": "msg_u", "role": "user",
                    "sessionID": "ses_1",
                    "tokens": {"input": 99, "output": 99, "reasoning": 0,
                               "cache": {"read": 0, "write": 0}}}}),
        );
        absorver(&pedido, "ses_1", &mut andamento);
        assert_eq!((andamento.entrada, andamento.saida, andamento.em_cache), (0, 0, 0));
        // A conta do assistente continua chegando depois do pedido.
        absorver(
            &evento(
                "message.updated",
                json!({"sessionID": "ses_1", "info": {"role": "assistant",
                        "tokens": {"input": 5, "output": 2, "reasoning": 0,
                                   "cache": {"read": 0, "write": 0}}}}),
            ),
            "ses_1",
            &mut andamento,
        );
        assert_eq!((andamento.entrada, andamento.saida), (5, 2));
    }

    #[test]
    fn a_conta_repetida_da_mensagem_nao_soma_nem_apaga() {
        let mut andamento = Andamento::default();
        let conta = || {
            json!({"sessionID": "ses_1", "info": {"role": "assistant",
                "tokens": {"input": 3242, "output": 1710, "reasoning": 7,
                           "cache": {"read": 1000, "write": 0}}}})
        };
        // Medido: o 1.19.6 escreve `message.updated` primeiro com tudo zero e depois com
        // o número, e repete o número — dois eventos idênticos no mesmo milissegundo.
        absorver(&evento("message.updated", json!({"sessionID": "ses_1", "info": {
            "role": "assistant", "tokens": {"input": 0, "output": 0, "reasoning": 0,
                                            "cache": {"read": 0, "write": 0}}}})),
            "ses_1",
            &mut andamento
        );
        assert_eq!((andamento.entrada, andamento.saida), (0, 0));
        absorver(&evento("message.updated", conta()), "ses_1", &mut andamento);
        absorver(&evento("message.updated", conta()), "ses_1", &mut andamento);
        assert_eq!((andamento.entrada, andamento.saida), (4242, 1717));
        absorver(
            &evento(
                "message.updated",
                json!({"sessionID": "ses_1", "info": {"role": "assistant",
                    "tokens": {"input": 0, "output": 0, "reasoning": 0,
                               "cache": {"read": 0, "write": 0}}}}),
            ),
            "ses_1",
            &mut andamento,
        );
        assert_eq!(
            (andamento.entrada, andamento.saida, andamento.em_cache),
            (4242, 1717, 1000),
            "o `max` é o que segura a conta contra um evento atrasado com zero"
        );
    }

    #[test]
    fn um_servidor_que_nao_contou_devolve_zero_e_nao_finge_medida() {
        let mut andamento = Andamento::default();
        let passo = evento(
            "session.next.step.ended",
            json!({"timestamp": 1, "sessionID": "ses_1", "assistantMessageID": "msg_1"}),
        );
        absorver(&passo, "ses_1", &mut andamento);
        assert_eq!((andamento.entrada, andamento.saida, andamento.em_cache), (0, 0, 0));
    }

    #[test]
    fn o_fim_do_turno_e_a_sessao_ociosa() {
        let mut andamento = Andamento::default();
        assert!(!andamento.encerrado);
        absorver(&evento(OCIOSA, json!({"sessionID": "ses_1"})), "ses_1", &mut andamento);
        assert!(andamento.encerrado);
    }

    #[test]
    fn o_pedido_de_permissao_sai_com_id_e_com_o_que_ele_pediu() {
        let mut andamento = Andamento::default();
        let pedida = evento(
            PERMISSAO,
            json!({"id": "per_1", "sessionID": "ses_1", "permission": "bash",
                   "patterns": ["git push"], "metadata": {},
                   "always": [], "tool": {"messageID": "msg_1", "callID": "call_1"}}),
        );
        absorver(&pedida, "ses_1", &mut andamento);
        let pedida = andamento.pedida.expect("a rota tem de ver o pedido");
        // O id é o que a linha de resposta cita; a ferramenta e o padrão são o que a
        // folha guarda — sem eles «uma permissão foi recusada» não é diagnóstico.
        assert_eq!(pedida.id, "per_1");
        assert_eq!(pedida.permission, "bash");
        assert_eq!(pedida.padroes, vec!["git push".to_string()]);
    }

    fn pedida_para(ferramenta: &str, padroes: &[&str]) -> Pedida {
        Pedida {
            id: "per_1".into(),
            permission: ferramenta.into(),
            padroes: padroes.iter().map(|padrao| padrao.to_string()).collect(),
        }
    }

    #[test]
    fn leitura_dentro_da_concessao_responde_uma_vez() {
        let raiz = pasta_de_teste("resposta-dentro");
        std::fs::write(raiz.join("nota.txt"), "oi").unwrap();
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let pedido = raiz.join("nota.txt").to_string_lossy().into_owned();
        assert_eq!(resposta_para(&pedida_para("read", &[&pedido]), &guard), UMA_VEZ);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn leitura_fora_da_concessao_responde_recusa() {
        let raiz = pasta_de_teste("resposta-fora");
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let fora = raiz.parent().unwrap().join("segredo.txt").to_string_lossy().into_owned();
        assert_eq!(resposta_para(&pedida_para("read", &[&fora]), &guard), RECUSA);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn ponto_ponto_para_fora_da_concessao_responde_recusa() {
        let raiz = pasta_de_teste("resposta-ponto-ponto");
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let fuga = raiz.join("sub").join("..").join("..").join("segredo.txt").to_string_lossy().into_owned();
        assert_eq!(resposta_para(&pedida_para("read", &[&fuga]), &guard), RECUSA);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn escrita_e_comando_nao_passam_mesmo_dentro_da_concessao() {
        let raiz = pasta_de_teste("resposta-mao");
        std::fs::write(raiz.join("nota.txt"), "oi").unwrap();
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let pedido = raiz.join("nota.txt").to_string_lossy().into_owned();
        for ferramenta in ["edit", "write", "patch", "bash"] {
            assert_eq!(
                resposta_para(&pedida_para(ferramenta, &[&pedido]), &guard),
                RECUSA,
                "{ferramenta} não pode virar mão por estar dentro da concessão"
            );
        }
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn um_padrao_fora_recusa_a_pedida_inteira() {
        let raiz = pasta_de_teste("resposta-misto");
        std::fs::write(raiz.join("nota.txt"), "oi").unwrap();
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let dentro = raiz.join("nota.txt").to_string_lossy().into_owned();
        let fora = raiz.parent().unwrap().join("segredo.txt").to_string_lossy().into_owned();
        assert_eq!(
            resposta_para(&pedida_para("read", &[&dentro, &fora]), &guard),
            RECUSA
        );
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn pedido_sem_padrao_recusa() {
        let raiz = pasta_de_teste("resposta-vazia");
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        assert_eq!(resposta_para(&pedida_para("read", &[]), &guard), RECUSA);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn portao_de_escopo_dentro_da_concessao_responde_uma_vez() {
        let raiz = pasta_de_teste("resposta-escopo");
        std::fs::write(raiz.join("nota.txt"), "oi").unwrap();
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        // O padrão que o opencode manda leva o astro no fim: `<pasta>\*`.
        let padrao = format!("{}\\*", raiz.to_string_lossy());
        assert_eq!(
            resposta_para(&pedida_para(ESCOPO, &[&padrao]), &guard),
            UMA_VEZ
        );
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn portao_de_escopo_fora_da_concessao_responde_recusa() {
        let raiz = pasta_de_teste("resposta-escopo-fora");
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        let fora = format!("{}\\*", raiz.parent().unwrap().to_string_lossy());
        assert_eq!(resposta_para(&pedida_para(ESCOPO, &[&fora]), &guard), RECUSA);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn procura_relativa_dentro_da_primeira_raiz_responde_uma_vez() {
        let raiz = pasta_de_teste("resposta-procura");
        std::fs::write(raiz.join("pagina.html"), "oi").unwrap();
        let chave = pastas_com(&raiz);
        let guard = chave.read().expect("a chave não envenena");
        // `glob` e `grep` mandam padrão relativo (`**/*.html`), que a régua junta
        // à primeira raiz concedida.
        assert_eq!(
            resposta_para(&pedida_para("glob", &["**/*.html"]), &guard),
            UMA_VEZ
        );
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_erro_do_servidor_nao_passa_por_resposta() {
        let mut andamento = Andamento::default();
        let erro = evento(
            ERRO,
            json!({"sessionID": "ses_1", "error": {"name": "ContextOverflowError"}}),
        );
        absorver(&erro, "ses_1", &mut andamento);
        assert_eq!(andamento.falha.as_deref(), Some("ContextOverflowError"));
    }

    /// A forma medida vivo em 2026-12-16: o provedor de fora recusou com 400, o filho pôs
    /// a classe em `name` e a frase inteira em `data.message`. Guardar só o nome dava um
    /// cartão «APIError» — três palavras que mandam a pessoa descobrir sozinha o que o
    /// gateway respondeu, que é exatamente o que o cartão existe para evitar.
    #[test]
    fn a_frase_do_provedor_chega_na_causa_do_erro() {
        let mut andamento = Andamento::default();
        let erro = evento(
            ERRO,
            json!({"sessionID": "ses_1", "error": {
                "name": "APIError",
                "data": {
                    "message": "Status code: 400, body: {\"error\":{\"message\":\"Please check \n your user email and password.\"}}",
                    "metadata": {"statusCode": 400}
                }
            }}),
        );
        absorver(&erro, "ses_1", &mut andamento);
        let causa = andamento.falha.expect("a rota tem de ver a causa");
        assert!(causa.starts_with("APIError: "), "{causa}");
        assert!(causa.contains("email and password"), "{causa}");
        assert!(!causa.contains('\n'), "o corpo não pode levar a folha ao cartão: {causa}");
        assert!(!causa.contains("  "), "espaço duplo é a folha indo no cartão: {causa}");
    }

    /// Uma frase de cinco mil caracteres não entra: o corte é por caractere, não por byte,
    /// e acento no limite é justamente onde um corte ingênuo panicaria.
    #[test]
    fn a_causa_e_cortada_no_teto_sem_partir_acento() {
        let frase = "ação difícil ".repeat(600);
        let mut andamento = Andamento::default();
        let erro = evento(
            ERRO,
            json!({"sessionID": "ses_1", "error": {"name": "APIError", "data": {"message": frase}}}),
        );
        absorver(&erro, "ses_1", &mut andamento);
        let causa = andamento.falha.expect("a rota tem de ver a causa");
        assert_eq!(causa.chars().count(), "APIError: ".chars().count() + CAUSA_MAX);
        assert!(causa.ends_with(' ') || causa.ends_with('ã') || !causa.is_empty());
    }

    #[test]
    fn um_erro_sem_objeto_e_a_causa_inteira() {
        let mut andamento = Andamento::default();
        let erro = evento(ERRO, json!({"sessionID": "ses_1", "error": "o filho não respondeu"}));
        absorver(&erro, "ses_1", &mut andamento);
        assert_eq!(andamento.falha.as_deref(), Some("o filho não respondeu"));
        // E um `error` vazio não some: sem nome nem frase, o cartão ainda diz que houve erro.
        let mut mudo = Andamento::default();
        absorver(&evento(ERRO, json!({"sessionID": "ses_1", "error": {}})), "ses_1", &mut mudo);
        assert_eq!(mudo.falha.as_deref(), Some("desconhecido"));
    }

    #[test]
    fn o_bloco_do_sse_e_cortado_na_linha_em_branco() {
        // O `reqwest` entrega pedaços do soquete, não linhas: o corte em `\n\n` é o
        // que faz um evento partido ao meio esperar o resto em vez de virar lixo.
        assert_eq!(find_bytes(b"data: {}\n\n", b"\n\n"), Some(8));
        assert_eq!(find_bytes(b"data: {", b"\n\n"), None);
        assert_eq!(find_bytes(b"\n\n", b"\n\n"), Some(0));
    }

    // -----------------------------------------------------------------------
    // O turno pela rota
    // -----------------------------------------------------------------------

    /// Um `opencode serve` de mentira, ouvindo numa porta real.
    ///
    /// Raw TCP de propósito: o que a rota tem de obedecer aqui é o *tempo entre os
    /// bytes* — o silêncio que corta, o corpo que fica em voo, o abort que os
    /// desencanta — e qualquer moldura que bufferizasse a resposta esconderia isso.
    /// Cada conexão é lida até o fim do corpo antes de a primeira resposta sair, pela
    /// mesma razão de `porta_que_responde`: um soquete fechado com bytes na fila de
    /// entrada chega ao cliente como conexão derrubada, e não como o 200 escrito.
    struct Filho {
        url: String,
        /// A escuta, ainda do `std`: o filho nasce antes da rota porque a rota leva o
        /// endereço no construtor, e o endereço é a porta que ele vai ocupar.
        escuta: Option<std::net::TcpListener>,
        /// Os caminhos atendidos, na ordem. É assim que o teste vê o `/abort` sem a
        /// rota ter de expor estado interno para ele.
        atendidos: Arc<Mutex<Vec<String>>>,
        /// O corpo de cada `POST .../message`, na ordem: é o que a rota mandou ao filho.
        mensagens: Arc<Mutex<Vec<String>>>,
    }

    impl Filho {
        fn novo() -> Self {
            let escuta = std::net::TcpListener::bind("127.0.0.1:0").expect("porta de filho");
            let porta = escuta.local_addr().expect("porta conhecida").port();
            escuta.set_nonblocking(true).expect("filho sem bloqueio");
            Self {
                url: format!("http://127.0.0.1:{porta}"),
                escuta: Some(escuta),
                atendidos: Arc::new(Mutex::new(Vec::new())),
                mensagens: Arc::new(Mutex::new(Vec::new())),
            }
        }

        /// A escuta vira tarefa. Chamar isto dentro do `block_on` da rota é o que põe
        /// o filho e os dois pedidos do turno no mesmo runtime que o teste espera —
        /// e é por isso também que cada tarefa tem de terminar sozinha: o `Drop` de um
        /// `Runtime` espera o trabalho que vive nele.
        ///
        /// O `estado` é o que o filho confessa no `GET /session/status` — `busy`,
        /// `retry`, `idle`, ou vazio para a sessão ausente do mapa, que é o filho sem
        /// resposta. É a palavra dele que decide o corte por silêncio, então cada
        /// resposta deste teste passa por aqui.
        fn atender(
            &mut self,
            eventos: Vec<(&'static str, u64)>,
            fica_mudo: bool,
            estado: &'static str,
        ) {
            use tokio::io::AsyncWriteExt;
            let ouvinte =
                tokio::net::TcpListener::from_std(self.escuta.take().expect("porta de filho"))
                    .expect("fila de filho");
            let (atendidos, parei) = (Arc::clone(&self.atendidos), Arc::new(AtomicBool::new(false)));
            let mensagens = Arc::clone(&self.mensagens);
            tokio::spawn(async move {
                loop {
                    let Ok((mut fluxo, _)) = ouvinte.accept().await else { break };
                    let (eventos, atendidos, parei) =
                        (eventos.clone(), Arc::clone(&atendidos), Arc::clone(&parei));
                    let mensagens = Arc::clone(&mensagens);
                    tokio::spawn(async move {
                        let Some((pedido, corpo)) = ler_pedido(&mut fluxo).await else { return };
                        let Some(caminho) = pedido.split_whitespace().nth(1).map(str::to_string)
                        else {
                            return;
                        };
                        atendidos.lock().expect("lista de filho").push(caminho.clone());
                        if caminho.ends_with("/message") {
                            mensagens.lock().expect("lista de filho").push(corpo);
                        }
                        let nasceu = Instant::now();
                        if caminho == "/session" {
                            let _ = responder(&mut fluxo, r#"{"id":"ses_1"}"#).await;
                        } else if caminho == "/event" {
                            let _ = fluxo
                                .write_all(
                                    b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n",
                                )
                                .await;
                            let _ = fluxo.flush().await;
                            for (linha, atraso) in eventos {
                                tokio::time::sleep(Duration::from_millis(atraso)).await;
                                let _ = fluxo
                                    .write_all(format!("data: {linha}\n\n").as_bytes())
                                    .await;
                                let _ = fluxo.flush().await;
                            }
                            segurar(&parei, nasceu, fica_mudo).await;
                        } else if caminho == "/session/status" {
                            let corpo = if estado.is_empty() {
                                "{}".to_string()
                            } else {
                                format!("{{\"ses_1\":{{\"type\":\"{estado}\"}}}}")
                            };
                            let _ = responder(&mut fluxo, &corpo).await;
                        } else if caminho.ends_with("/abort") {
                            parei.store(true, Ordering::Relaxed);
                            let _ = responder(&mut fluxo, "{}").await;
                        } else if caminho.ends_with("/message") && fica_mudo {
                            // Como o `opencode` de verdade: o POST do turno devolve
                            // quando o trabalho acaba — ou quando mandam parar.
                            segurar(&parei, nasceu, true).await;
                            let _ = responder(&mut fluxo, "{}").await;
                        } else {
                            let _ = responder(&mut fluxo, "{}").await;
                        }
                    });
                }
            });
        }

        fn rota(&self) -> Rota {
            let acesso =
                Acesso { url: self.url.clone(), senha: "sonda".into(), ponte: "sonda".into() };
            let registro = crate::registro::Registro::em_memoria().expect("registro de teste");
            Rota::novo(acesso, Alvo::placa(), 4096, registro, pastas_de_teste()).expect("rota de teste")
        }

        /// A rota com um relógio de controle apertado, para o teste ver a diferença
        /// entre os dois clientes em vez de esperar vinte segundos por ela.
        fn rota_com_controle(&self, prazo: Duration) -> Rota {
            let acesso =
                Acesso { url: self.url.clone(), senha: "sonda".into(), ponte: "sonda".into() };
            let registro = crate::registro::Registro::em_memoria().expect("registro de teste");
            Rota::com_prazos(
                acesso,
                Alvo::placa(),
                4096,
                registro,
                pastas_de_teste(),
                prazo,
                Duration::from_secs(crate::ai::provedores::SILENCIO_SEGUNDOS),
            )
            .expect("rota de teste")
        }

        fn viu(&self, caminho: &str) -> bool {
            self.quantas_vezes(caminho) > 0
        }

        /// Quantas vezes o caminho foi atendido. O corte por silêncio é decidido uma
        /// sondagem por vencimento do relógio, e o que importa num teste é a contagem:
        /// um turno que passou três vezes pelo relógio tem de ter três respostas.
        fn quantas_vezes(&self, caminho: &str) -> usize {
            self.atendidos
                .lock()
                .expect("lista de filho")
                .iter()
                .filter(|c| c.as_str() == caminho)
                .count()
        }
    }

    /// O filho mudo é isto: o soquete aberto e nada chegando. Com a palavra ele emudece
    /// de vez e só volta a falar quando mandarem abortar; sem ela fecha a conexão logo
    /// depois do último evento, como faz com um turno completo. O teto de dois segundos
    /// é o que impede um teste de esperar para sempre se o abort quebrar — e é ele que
    /// transforma a quebra em vermelho com prazo.
    async fn segurar(parei: &AtomicBool, desde: Instant, muda: bool) {
        let teto = if muda { Duration::from_secs(2) } else { Duration::from_millis(150) };
        while !parei.load(Ordering::Relaxed) && desde.elapsed() < teto {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Lê o pedido inteiro — cabeçalho e corpo — e devolve a linha `MÉTODO caminho`.
    async fn ler_pedido(fluxo: &mut tokio::net::TcpStream) -> Option<(String, String)> {
        use tokio::io::AsyncReadExt;
        let mut bytes: Vec<u8> = Vec::new();
        let mut fatia = [0u8; 1024];
        let fim = loop {
            let lidos = fluxo.read(&mut fatia).await.ok()?;
            if lidos == 0 {
                return None;
            }
            bytes.extend_from_slice(&fatia[..lidos]);
            if let Some(pos) = find_bytes(&bytes, b"\r\n\r\n") {
                break pos;
            }
        };
        let pedido = String::from_utf8_lossy(&bytes).lines().next().unwrap_or_default().to_string();
        let cabecalho = bytes[..fim].to_ascii_lowercase();
        let preciso = cabecalho
            .split(|b| *b == b'\n')
            .find_map(|linha| {
                linha.strip_prefix(b"content-length:").map(|v| {
                    std::str::from_utf8(v.trim_ascii())
                        .ok()
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(0)
                })
            })
            .unwrap_or(0);
        while bytes.len() < fim + 4 + preciso {
            match fluxo.read(&mut fatia).await {
                Ok(0) | Err(_) => break,
                Ok(n) => bytes.extend_from_slice(&fatia[..n]),
            }
        }
        let corpo = String::from_utf8_lossy(bytes.get(fim + 4..).unwrap_or_default()).into_owned();
        Some((pedido, corpo))
    }

    /// A resposta curta, com o corpo dentro e o soquete devolvido depois.
    async fn responder(fluxo: &mut tokio::net::TcpStream, corpo: &str) -> std::io::Result<()> {
        use tokio::io::AsyncWriteExt;
        let cabecalho = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            corpo.len()
        );
        fluxo.write_all(cabecalho.as_bytes()).await?;
        fluxo.write_all(corpo.as_bytes()).await
    }

    const DELTA_OLA: &str =
        r#"{"type":"message.part.delta","properties":{"sessionID":"ses_1","field":"text","delta":"olá"}}"#;
    const DELTA_MUNDO: &str =
        r#"{"type":"session.next.text.delta","properties":{"sessionID":"ses_1","delta":" mundo"}}"#;
    const EVENTO_OCIOSO: &str = r#"{"type":"session.idle","properties":{"sessionID":"ses_1"}}"#;

    /// O relógio de vinte segundos é do controle. Nos dois pedidos que duram o turno ele
    /// era a causa da reclamação do dono: `error sending request for url
    /// (http://127.0.0.1:…/message)` no meio de uma resposta que estava saindo — uma
    /// volta pela ponte leva de 60 a 119 segundos medidos na folha, e o reqwest escreve a
    /// mesma frase tanto para o prazo vencido quanto para a conexão recusada.
    #[test]
    fn o_turno_da_rota_nao_obedece_ao_prazo_do_controle() {
        // A escala da folha não cabe num teste, mas a relação cabe: aqui o controle
        // morre em 300 ms e o turno só fecha depois de 700. Se os dois pedidos
        // voltassem a dividir um cliente, o fluxo caía no meio e a rota devolvia a
        // frase do reqwest no lugar da resposta.
        let mut filho = Filho::novo();
        let rota = filho.rota_com_controle(Duration::from_millis(300));
        rota.runtime.block_on(async {
            filho.atender(
                vec![(DELTA_OLA, 100), (DELTA_MUNDO, 300), (EVENTO_OCIOSO, 300)],
                false,
                "busy",
            );
            let sessao = rota.sessao().await.expect("sessão de teste");
            let andamento = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |_| {})
                .await
                .expect("o turno não pode obedecer ao relógio do controle");
            assert_eq!(andamento.texto, "olá mundo");
        });
    }

    #[test]
    fn a_rota_nasce_com_o_silencio_do_remoto() {
        let rota = Filho::novo().rota();
        assert_eq!(
            rota.silencio,
            Duration::from_secs(crate::ai::provedores::SILENCIO_SEGUNDOS),
            "o corte da rota é o corte do provedor remoto"
        );
    }

    #[test]
    fn a_conversa_continua_a_mesma_sessao_e_manda_so_o_pedido_novo() {
        let mut filho = Filho::novo();
        let sessoes: Sessoes = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let continua = |pedido: &str| Continuidade {
            conversa: "c1".into(),
            pedido: pedido.into(),
            abertura: "ABERTURA".into(),
        };
        // O texto que o laço do Aether renderiza: a conversa inteira. É ele que não
        // pode mais ir ao filho a cada pergunta.
        let prompt = Prompt { texto: "HISTORICO INTEIRO".into(), ids: Vec::new() };
        let mut primeira = filho.rota();
        primeira
            .runtime
            .block_on(async { filho.atender(vec![(DELTA_OLA, 10), (EVENTO_OCIOSO, 10)], false, "busy") });
        primeira.continuidade = Some((Arc::clone(&sessoes), continua("PRIMEIRO")));
        let params = SamplingParams::default();
        primeira
            .gerar(&prompt, &params, &[], &AtomicBool::new(false), &mut |_| {})
            .expect("primeira pergunta");
        let mut segunda = filho.rota();
        segunda.continuidade = Some((Arc::clone(&sessoes), continua("SEGUNDO")));
        segunda
            .gerar(&prompt, &params, &[], &AtomicBool::new(false), &mut |_| {})
            .expect("segunda pergunta");

        assert_eq!(filho.quantas_vezes("/session"), 1, "a segunda pergunta abriu outra sessão");
        let corpos = filho.mensagens.lock().expect("lista de filho").clone();
        assert_eq!(corpos.len(), 2);
        assert!(corpos[0].contains("ABERTURA") && corpos[0].contains("PRIMEIRO"), "{}", corpos[0]);
        assert!(corpos[1].contains("SEGUNDO"), "{}", corpos[1]);
        assert!(!corpos[1].contains("ABERTURA"), "a sessão conhecida recebeu a abertura de novo");
        assert!(
            corpos.iter().all(|c| !c.contains("HISTORICO INTEIRO")),
            "o histórico renderizado inteiro foi ao filho"
        );
    }

    #[test]
    fn esquecer_a_sessao_tira_so_a_da_conversa() {
        let registro = crate::registro::Registro::em_memoria().expect("registro de teste");
        let pasta = std::env::temp_dir().join("aether-opencode-esquecer");
        let maquina =
            Maquina::novo(registro, pasta.clone(), pasta.join("opencode.json"), pastas_de_teste());
        {
            let mut mapa = trava_estado(&maquina.sessoes);
            mapa.insert("http://127.0.0.1:1|c1".into(), "ses_a".into());
            mapa.insert("http://127.0.0.1:2|c1".into(), "ses_b".into());
            mapa.insert("http://127.0.0.1:1|c10".into(), "ses_c".into());
        }
        maquina.esquecer_sessao("c1");
        let mapa = trava_estado(&maquina.sessoes);
        assert_eq!(mapa.len(), 1, "{mapa:?}");
        assert!(mapa.contains_key("http://127.0.0.1:1|c10"), "a conversa vizinha foi junto");
    }

    #[test]
    fn o_turno_da_rota_le_os_deltas_e_para_na_sessao_ociosa() {
        let mut filho = Filho::novo();
        let rota = filho.rota();
        rota.runtime.block_on(async {
            filho.atender(
                vec![(DELTA_OLA, 20), (DELTA_MUNDO, 20), (EVENTO_OCIOSO, 20)],
                false,
                "busy",
            );
            let sessao = rota.sessao().await.expect("sessão de teste");
            let mut lidos: Vec<String> = Vec::new();
            let andamento = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |emission: Emission| {
                    if let Emission::Delta(piece) = emission {
                        lidos.push(piece);
                    }
                })
                .await
                .expect("o turno da sonda responde");
            assert_eq!(andamento.texto, "olá mundo");
            assert_eq!(
                lidos,
                vec!["olá".to_string(), " mundo".to_string()],
                "a tela vê o mesmo texto que a conta do turno"
            );
            assert!(andamento.encerrado, "quem fecha o turno é o evento de sessão ociosa");
        });
        assert!(filho.viu("/session/ses_1/message"), "o pedido do turno não chegou");
        assert!(filho.viu("/event"), "o fluxo de eventos não foi aberto");
    }

    #[test]
    fn o_silencio_do_filho_corta_o_turno_e_manda_abortar() {
        // O filho fala uma vez, emudece com o `POST /message` ainda em voo e diz que a
        // sessão está ociosa: sem trabalho e sem fala, o fluxo não vai contar mais nada.
        // Sem o corte, a rota esperaria a placa até o fim do mundo; sem o abort, o
        // turno continuaria rodando nela depois de a rota ter desistido.
        let mut filho = Filho::novo();
        let mut rota = filho.rota();
        rota.silencio = Duration::from_millis(200);
        rota.runtime.block_on(async {
            filho.atender(vec![(DELTA_OLA, 20)], true, "idle");
            let sessao = rota.sessao().await.expect("sessão de teste");
            let inicio = Instant::now();
            let falha = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |_| {})
                .await
                .expect_err("silêncio não é resposta");
            assert_eq!(
                falha.to_string(),
                tr("erros.opencodeSilencio", &[("segundos", "0")]),
                "o corte não foi dito como silêncio"
            );
            assert!(
                inicio.elapsed() < Duration::from_secs(2),
                "o prazo de silêncio é o que corta: {:?}",
                inicio.elapsed()
            );
        });
        assert!(
            filho.viu("/session/status"),
            "cortar sem perguntar ao filho é o relógio mandando sozinho"
        );
        assert!(
            filho.viu("/session/ses_1/abort"),
            "cortar sem avisar deixaria a placa trabalhando"
        );
    }

    #[test]
    fn o_parar_e_visto_enquanto_o_filho_nao_manda_nada() {
        // O grão do botão Parar era o evento seguinte — e evento seguinte é justamente
        // o que não chega num filho mudo: a espera por cada pedaço tem de olhar a
        // bandeira, e não só o relógio do silêncio. O filho aqui está ocupado de
        // verdade, e é o botão que fecha o turno.
        let mut filho = Filho::novo();
        let mut rota = filho.rota();
        rota.silencio = Duration::from_secs(30);
        rota.runtime.block_on(async {
            filho.atender(vec![(DELTA_OLA, 20)], true, "busy");
            let sessao = rota.sessao().await.expect("sessão de teste");
            let cancelar = Arc::new(AtomicBool::new(false));
            let bandeira = Arc::clone(&cancelar);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                bandeira.store(true, Ordering::Relaxed);
            });
            let inicio = Instant::now();
            let falha = rota
                .rodar(&sessao, "oi", &cancelar, &mut |_| {})
                .await
                .expect_err("turno parado não é resposta");
            assert_eq!(falha.to_string(), tr("erros.pedidoCancelado", &[]));
            assert!(
                inicio.elapsed() < Duration::from_secs(2),
                "o Parar esperou o prazo de silêncio inteiro: {:?}",
                inicio.elapsed()
            );
        });
        assert!(filho.viu("/session/ses_1/abort"), "parar manda abortar a sessão");
    }

    /// O filho mudo que continua trabalhando: é o caso que a folha mede. A ponte leva de
    /// 60 a 119 segundos numa volta e o `/event` não tem o que dizer enquanto espera. Se o
    /// relógio do fluxo mandasse sozinho, a rota cortaria um turno vivo do mesmo tamanho
    /// que o dono está esperando.
    #[test]
    fn o_filho_ocupado_passa_pelo_silencio_sem_ser_cortado() {
        for estado in ["busy", "retry"] {
            let mut filho = Filho::novo();
            let mut rota = filho.rota();
            rota.silencio = Duration::from_millis(200);
            rota.runtime.block_on(async {
                // O segundo evento chega 700 ms depois do primeiro: três vencimentos do
                // relógio, e a sessão só fecha quando o filho diz que está ociosa.
                filho.atender(vec![(DELTA_OLA, 20), (EVENTO_OCIOSO, 700)], false, estado);
                let sessao = rota.sessao().await.expect("sessão de teste");
                let andamento = rota
                    .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |_| {})
                    .await
                    .unwrap_or_else(|e| panic!("estado `{estado}` cortou o turno: {e}"));
                assert_eq!(andamento.texto, "olá");
                assert!(andamento.encerrado, "quem fecha é o evento, não o relógio");
            });
            assert!(
                filho.quantas_vezes("/session/status") >= 2,
                "o relógio venceu sem a pergunta ao filho ({estado}): {} sondas",
                filho.quantas_vezes("/session/status")
            );
            assert!(
                !filho.viu("/session/ses_1/abort"),
                "turno que o filho diz estar trabalhando foi abortado ({estado})"
            );
        }
    }

    #[test]
    fn o_filho_que_nao_diz_o_estado_da_sessao_e_cortado() {
        // "Ocupada" é palavra do filho, não suposição da rota. Um mapa onde a sessão não
        // aparece é o filho sem resposta — e ficar esperando por ele é exatamente a
        // reclamação que abriu este defeito.
        let mut filho = Filho::novo();
        let mut rota = filho.rota();
        rota.silencio = Duration::from_millis(200);
        rota.runtime.block_on(async {
            filho.atender(vec![(DELTA_OLA, 20)], true, "");
            let sessao = rota.sessao().await.expect("sessão de teste");
            let falha = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |_| {})
                .await
                .expect_err("silêncio sem resposta não é turno");
            assert_eq!(
                falha.to_string(),
                tr("erros.opencodeSilencio", &[("segundos", "0")]),
                "o corte não foi dito como silêncio"
            );
        });
        assert!(filho.viu("/session/status"), "a palavra pedida ao filho");
        assert!(filho.viu("/session/ses_1/abort"), "cortar manda parar a sessão");
    }

    #[test]
    fn o_fluxo_que_fecha_no_meio_nao_vira_meia_resposta() {
        // O filho fecha o soquete sem dizer que a sessão ficou ociosa — reiniciado,
        // derrubado, o que for. Entregar o pedaço que chegou como se fosse a resposta
        // inteira é o pior erro possível aqui: a pessoa lê uma frase cortada e ninguém
        // na tela sabe que faltou.
        let mut filho = Filho::novo();
        let rota = filho.rota();
        rota.runtime.block_on(async {
            filho.atender(vec![(DELTA_OLA, 20)], false, "busy");
            let sessao = rota.sessao().await.expect("sessão de teste");
            let falha = rota
                .rodar(&sessao, "oi", &AtomicBool::new(false), &mut |_| {})
                .await
                .expect_err("fluxo que acabou antes da sessão não é resposta");
            assert_eq!(
                falha.to_string(),
                tr("erros.opencodeCaiuFora", &[]),
                "a queda do filho não foi dita como queda"
            );
        });
    }

    // -----------------------------------------------------------------------
    // O catálogo que o próprio binário anuncia
    // -----------------------------------------------------------------------

    /// Um bloco no formato medido nesta máquina: o cabeçalho `provedor/modelo` na coluna
    /// zero e o JSON bonito embaixo, com a chave e o fecho também na coluna zero. É
    /// `to_string_pretty` que escreve, porque o recuo de dois espaços é o que o parser
    /// usa para separar um bloco do aviso que o binário solta entre eles.
    fn bloco(valor: &Value) -> String {
        let cabecalho = match (
            valor.get("providerID").and_then(Value::as_str),
            valor.get("id").and_then(Value::as_str),
        ) {
            (Some(p), Some(i)) => format!("{p}/{i}\n"),
            _ => String::new(),
        };
        format!("{cabecalho}{}\n", serde_json::to_string_pretty(valor).expect("bloco de teste"))
    }

    /// Um modelo anunciado com tudo que o censo olha.
    fn anunciado(
        provedor: &str,
        id: &str,
        custo: Value,
        limite: Value,
        ferramentas: bool,
        status: &str,
    ) -> String {
        bloco(&json!({
            "id": id,
            "providerID": provedor,
            "name": id,
            "api": { "id": id, "url": "https://exemplo.invalid/v1", "npm": "@ai-sdk/openai-compatible" },
            "status": status,
            "headers": {},
            "options": {},
            "cost": custo,
            "limit": limite,
            "capabilities": { "toolcall": ferramentas, "input": ["text"], "output": ["text"] }
        }))
    }

    fn gratuito(provedor: &str, id: &str, contexto: usize, ferramentas: bool, status: &str) -> String {
        anunciado(
            provedor,
            id,
            json!({ "input": 0, "output": 0, "cache": { "read": 0, "write": 0 } }),
            json!({ "context": contexto, "output": 4096 }),
            ferramentas,
            status,
        )
    }

    fn modelo(id: &str, contexto: usize, saida: usize, ferramentas: bool, ativo: bool, gratis: bool) -> Modelo {
        Modelo { id: id.to_string(), contexto, saida, ferramentas, ativo, gratis }
    }

    #[test]
    fn o_catalogo_le_bloco_por_bloco_e_ignora_o_resto() {
        // A saída real tem 439 blocos e, entre eles, linhas que não são JSON. Um aviso
        // do binário virar modelo é o censo escolhendo nada.
        let saida = format!(
            "{}aviso do binário, solto entre blocos\n{}\n{}",
            gratuito("openrouter", "ativo-grande", 262_144, true, "active"),
            bloco(&json!({ "message": "nenhum provedor configurado" })),
            anunciado(
                "opencode",
                "pago",
                json!({ "input": 1.1, "output": 3.3 }),
                json!({ "context": 1_048_576, "output": 131_072 }),
                true,
                "active"
            )
        );
        let lista = modelos_na_saida(&saida);
        assert_eq!(lista.len(), 2, "um JSON sem provedor não é modelo: {lista:?}");
        assert_eq!(lista[0].id, "openrouter/ativo-grande");
        assert_eq!(lista[0].contexto, 262_144);
        assert_eq!(lista[0].saida, 4096);
        assert!(lista[0].ferramentas, "o bloco diz que chama ferramenta");
        assert!(lista[0].ativo);
        assert!(lista[0].gratis, "as duas pontas em zero é o que o catálogo afirma");
        assert_eq!(lista[1].id, "opencode/pago");
        assert!(!lista[1].gratis, "preço dito acima de zero não é graça");
    }

    #[test]
    fn o_preco_precisa_ser_dito_zero_nas_duas_pontas() {
        let lista = modelos_na_saida(&anunciado(
            "openrouter",
            "metade",
            json!({ "input": 0, "output": 0.5 }),
            json!({ "context": 100_000, "output": 8192 }),
            true,
            "active",
        ));
        assert_eq!(lista.len(), 1);
        assert!(!lista[0].gratis, "entrada de graça com saída paga cobra por volta");
    }

    #[test]
    fn um_bloco_sem_preco_dito_nao_e_um_modelo_escolhivel() {
        // Ausente não é zero: contar como gratuito o que nunca falou de preço mandaria
        // tráfego para fora atrás de um modelo que cobra.
        let lista = modelos_na_saida(&bloco(&json!({
            "id": "m",
            "providerID": "openrouter",
            "status": "active",
            "capabilities": { "toolcall": true },
            "limit": { "context": 200_000, "output": 8192 }
        })));
        assert!(lista.is_empty(), "bloco sem `cost` entrou no censo: {lista:?}");
    }

    #[test]
    fn o_ranking_poe_ativo_antes_de_beta_e_a_janela_maior_antes_da_menor() {
        let lista = vec![
            modelo("openrouter/beta-enorme", 1_000_000, 4_096, true, false, true),
            modelo("openrouter/ativo-pequeno", 131_072, 4_096, true, true, true),
            modelo("openrouter/ativo-grande", 262_144, 4_096, true, true, true),
            modelo("openrouter/pago-enorme", 2_000_000, 4_096, true, true, false),
            modelo("openrouter/ativo-sem-ferramenta", 3_000_000, 4_096, false, true, true),
        ];
        let ordem: Vec<&str> = gratis_na_ordem(&lista).iter().map(|m| m.id.as_str()).collect();
        // O beta de um milhão entra depois do ativo de duzentos mil, e o gratuito sem
        // ferramenta fica fora da lista: sem chamada de ferramenta o laço do aplicativo
        // descreve a ferramenta em vez de chamar.
        assert_eq!(
            ordem,
            vec!["openrouter/ativo-grande", "openrouter/ativo-pequeno", "openrouter/beta-enorme"]
        );
        assert_eq!(melhor_gratis(&lista).map(|m| m.id.as_str()), Some("openrouter/ativo-grande"));
    }

    #[test]
    fn empate_de_contexto_desempata_pela_saida() {
        let lista = vec![
            modelo("openrouter/b", 100_000, 4_000, true, true, true),
            modelo("openrouter/a", 100_000, 16_000, true, true, true),
        ];
        assert_eq!(melhor_gratis(&lista).map(|m| m.id.as_str()), Some("openrouter/a"));
    }

    #[test]
    fn sem_gratuito_util_nao_ha_escolha_inventada() {
        assert!(melhor_gratis(&[]).is_none(), "lista vazia não tem melhor");
        let pago = vec![modelo("opencode/pago-grande", 1_000_000, 4_096, true, true, false)];
        assert_eq!(melhor_gratis(&pago), None, "um pago não vira gratuito por falta de opção");
    }

    #[test]
    fn o_censo_conta_o_que_a_saida_diz() {
        let saida = format!(
            "{}{}{}{}",
            gratuito("openrouter", "a", 1_000, true, "active"),
            gratuito("openrouter", "b", 2_000, true, "beta"),
            gratuito("openrouter", "c", 3_000, false, "active"),
            anunciado(
                "opencode",
                "pago",
                json!({ "input": 5, "output": 5 }),
                json!({ "context": 9_000, "output": 100 }),
                true,
                "active"
            )
        );
        let censo = censo_da_saida(&saida);
        assert_eq!(censo.vistos, 4, "o pago entra na conta do que foi visto");
        assert_eq!(censo.gratis, 3);
        assert_eq!(censo.uteis, 2, "grátis sem ferramenta não serve ao laço");
        assert_eq!(censo.escolha.as_deref(), Some("openrouter/a"));
    }

    #[test]
    fn uma_saida_vazia_diz_que_nao_ha_o_que_escolher() {
        assert_eq!(censo_da_saida(""), Censo { vistos: 0, gratis: 0, uteis: 0, escolha: None });
    }

    #[test]
    fn o_censo_elege_sobre_o_vazio_e_nao_sobre_a_escolha() {
        // No vazio a máquina tem de aproveitar o ranking: é o único caso em que eleger não
        // atropela ninguém.
        assert_eq!(
            eleger_no_vazio("", Some("openrouter/a")).as_deref(),
            Some("openrouter/a"),
            "sem modelo gravado, o topo do ranking é a eleição"
        );
        assert_eq!(
            eleger_no_vazio("   ", Some("openrouter/a")).as_deref(),
            Some("openrouter/a"),
            "espaço não é escolha: um gravado assim conta como vazio"
        );
        // Com algo gravado, o resultado do censo não vira preferência. Este é o ramo que
        // protege o par que a pessoa escolheu — trocar por um que a máquina ranqueou é o
        // atropelo que `ROTA.md` §14.7 descreve.
        assert_eq!(
            eleger_no_vazio("openrouter/eu-escolhi", Some("openrouter/a")),
            None,
            "modelo gravado não é reescrito pelo ranking do censo"
        );
        // Um gravado só de espaço não é devolvido como id a gravar: reescrever o mesmo
        // branco seria `fixar` de graça, e o vazio já foi tratado pelo ramo de cima.
        assert_eq!(eleger_no_vazio("openrouter/eu", None), None);
    }

    #[test]
    fn um_censo_sem_escolha_nao_elege_nada() {
        // Saída vazia → `escolha: None`. Eleger aqui gravaria uma string vazia na
        // preferência, que é o mesmo que apagar a escolha da pessoa com um passo a mais.
        assert_eq!(eleger_no_vazio("", None), None);
        assert_eq!(eleger_no_vazio("  \n\t ", None), None);
    }

    // -----------------------------------------------------------------------
    // Os dois braços
    // -----------------------------------------------------------------------

    #[test]
    fn o_id_do_censo_se_divide_no_primeiro_diagonal() {
        // Medido nesta máquina: `openrouter/nvidia/nemotron-3.5-lightning:free` é o par
        // `openrouter` + `nvidia/nemotron-3.5-lightning:free`. Cortar no último diagonal
        // daria o provedor `nvidia`, que não existe em lugar nenhum.
        let alvo = Alvo::de_id("openrouter/nvidia/nemotron-3.5-lightning:free").expect("par");
        assert_eq!(alvo.provedor, "openrouter");
        assert_eq!(alvo.modelo, "nvidia/nemotron-3.5-lightning:free");
    }

    #[test]
    fn um_id_que_nao_nomeia_o_par_e_recusado() {
        for id in ["", "   ", "so-provedor", "/sem-provedor", "sem-modelo/"] {
            assert_eq!(Alvo::de_id(id), None, "「{id}」 não nomeia um par");
        }
    }

    #[test]
    fn a_placa_e_o_par_que_a_config_injetada_declara() {
        let alvo = Alvo::placa();
        assert_eq!(alvo.provedor, PROVEDOR);
        assert_eq!(alvo.modelo, MODELO);
        assert_eq!(
            Alvo::do_braco(Braco::Placa, "").expect("a placa sempre tem par"),
            alvo.clone(),
            "o braço da placa não precisa do modelo de ninguém"
        );
    }

    #[test]
    fn o_braco_gratis_sem_modelo_recusa_em_voz_alta() {
        // Sem queda automática: responder por fora o que foi pedido para a placa — ou o
        // contrário — é a troca muda que faz a pessoa acreditar que falou com a GPU dela.
        let falha = Alvo::do_braco(Braco::Gratis, "").expect_err("grátis sem modelo não tem alvo");
        assert_eq!(falha.to_string(), tr("erros.opencodeSemModeloGratis", &[]));
        let falha = Alvo::do_braco(Braco::Gratis, "sem-diagonal").expect_err("id torto não tem alvo");
        assert_eq!(falha.to_string(), tr("erros.opencodeSemModeloGratis", &[]));
    }

    #[test]
    fn so_as_duas_palavras_da_casa_trocam_de_braco() {
        for braco in [Braco::Placa, Braco::Gratis] {
            assert_eq!(Braco::de_palavra(braco.em_palavra()), Some(braco));
        }
        assert_eq!(Braco::de_palavra("  GRATIS "), Some(Braco::Gratis));
        assert_eq!(Braco::default(), Braco::Placa, "nada escolhido é a placa");
        // Uma palavra torto não é o outro braço: errar por um caractere e mudar a origem
        // da resposta é a pior das quedas silenciosas.
        for torto in ["", "placas", "gratuito", "local", "ponte", "gpu"] {
            assert_eq!(Braco::de_palavra(torto), None, "「{torto}」 não é braço nenhum");
        }
    }

    fn pasta_de_teste(nome: &str) -> PathBuf {
        let pasta = std::env::temp_dir().join(format!("aether-opencode-{nome}"));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).expect("pasta de teste");
        pasta
    }

    #[test]
    fn as_escolhas_voltam_do_arquivo_como_sairam_nele() {
        let caminho = pasta_de_teste("preferencias").join(ARQUIVO);
        let original = Preferencias {
            braco: Braco::Gratis,
            modelo: "openrouter/nvidia/nemotron-3.5-lightning:free".to_string(),
            binario: "E:/fora/node_modules/opencode.exe".to_string(),
        };
        salvar_preferencias(&caminho, &original).expect("a rota consegue gravar");
        assert_eq!(carregar_preferencias(&caminho), original);
        // Escrita atômica: o temporário não fica sobrando ao lado do arquivo.
        assert!(!caminho.with_extension("json.tmp").exists(), "a escrita deixou rastro");
    }

    #[test]
    fn um_arquivo_torto_volta_para_a_placa() {
        let pasta = pasta_de_teste("preferencias-tortas");
        let caminho = pasta.join(ARQUIVO);
        std::fs::write(&caminho, "{ isto não é json").expect("arquivo de teste");
        assert_eq!(
            carregar_preferencias(&caminho),
            Preferencias::default(),
            "um JSON quebrado não pode escolher um braço sozinho"
        );
        assert_eq!(
            carregar_preferencias(&pasta.join("ausente.json")),
            Preferencias::default(),
            "ainda não houve escolha"
        );
    }

    #[test]
    fn um_braco_desconhecido_no_arquivo_volta_para_a_placa_sem_esconder_o_resto() {
        let caminho = pasta_de_teste("preferencias-braco").join(ARQUIVO);
        std::fs::write(
            &caminho,
            json!({ "braco": "nuvem", "modelo": "openrouter/a:free", "binario": "" }).to_string(),
        )
        .expect("arquivo de teste");
        let lidas = carregar_preferencias(&caminho);
        assert_eq!(lidas.braco, Braco::Placa, "「nuvem」 não manda pedido para fora");
        assert_eq!(lidas.modelo, "openrouter/a:free", "a palavra torto de um campo não apaga o outro");
    }

    #[test]
    fn o_apontamento_vence_a_procura_mas_nao_a_apaga() {
        let raiz = Path::new("C:/raiz-do-aplicativo");
        let apontado = "E:/ja-tenho/node_modules/opencode-windows-x64/bin/opencode.exe";
        let lista = candidatos(raiz, apontado);
        assert_eq!(lista.first().map(PathBuf::as_path), Some(Path::new(apontado)));
        assert!(
            lista.iter().skip(1).any(|c| c.starts_with(raiz)),
            "um apontamento velho não pode esconder o binário de casa"
        );
        let sem = candidatos(raiz, "   ");
        assert_eq!(sem, lista[1..], "desfazer o apontamento deixa a procura intacta");
    }

    // -----------------------------------------------------------------------
    // A escolha que a tela faz
    // -----------------------------------------------------------------------

    fn maquina_de_teste(nome: &str) -> Maquina {
        let pasta = pasta_de_teste(nome);
        Maquina::novo(
            crate::registro::Registro::em_memoria().expect("registro de teste na memória"),
            pasta.clone(),
            pasta.join(ARQUIVO),
            pastas_de_teste(),
        )
    }

    #[test]
    fn uma_rota_nova_escolhe_a_placa() {
        let maquina = maquina_de_teste("maquina-placa");
        assert_eq!(maquina.preferencias(), Preferencias::default());
        assert_eq!(maquina.alvo().expect("a placa sempre tem par"), Alvo::placa());
    }

    #[test]
    fn trocar_de_braco_fica_no_arquivo_que_a_proxima_abertura_lee() {
        let maquina = maquina_de_teste("maquina-braco");
        let escolhido = maquina.escolher_braco(Braco::Gratis).expect("a escolha grava");
        assert_eq!(escolhido.braco, Braco::Gratis);
        // Relida do disco: é isto que o aplicativo vê depois de um reinício, e não o
        // valor que ficou na memória de quem clicou.
        assert_eq!(carregar_preferencias(&maquina.arquivo).braco, Braco::Gratis);
        assert_eq!(maquina.preferencias().braco, Braco::Gratis);
        // Grátis sem modelo resolvido ainda não é para onde mandar. A placa não entra
        // no lugar: responder de dentro quando a pessoa pediu de fora é a troca muda.
        let falha = maquina.alvo().expect_err("grátis sem modelo não tem alvo");
        assert_eq!(falha.to_string(), tr("erros.opencodeSemModeloGratis", &[]));
        let mut p = maquina.preferencias();
        p.modelo = "openrouter/nvidia/nemotron-3.5-lightning:free".to_string();
        maquina.fixar(p).expect("o modelo do censo grava");
        let alvo = maquina.alvo().expect("grátis com modelo tem alvo");
        assert_eq!(alvo.provedor, "openrouter");
        assert_eq!(alvo.modelo, "nvidia/nemotron-3.5-lightning:free");
        // Voltar para a placa descarta o modelo de fora do pedido, mesmo ele continuando
        // gravado como escolha de catálogo.
        maquina.escolher_braco(Braco::Placa).expect("voltar também grava");
        assert_eq!(maquina.alvo().expect("a placa tem par"), Alvo::placa());
    }

    /// A rota morre onde ela morre de verdade: dentro de um pedido async.
    ///
    /// É este o contexto da sonda, que percorre candidatos e larga cada rota no fim da
    /// volta. Um `Runtime` solto aqui dentro faz o tokio panicar — e o pânico pega a
    /// thread do aplicativo, não a da rota.
    #[test]
    fn uma_rota_morre_sem_panicar_debaixo_de_outro_runtime() {
        let mae = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime do teste");
        let contado = mae.block_on(async {
            let acesso =
                Acesso { url: "http://127.0.0.1:1".into(), senha: "sonda".into(), ponte: "sonda".into() };
            let registro = crate::registro::Registro::em_memoria().expect("registro de teste");
            let rota =
                Rota::novo(acesso, Alvo::placa(), 4096, registro, pastas_de_teste())
                    .expect("rota de teste");
            drop(rota);
            1
        });
        assert_eq!(contado, 1);
    }

    /// Os dois tubos, no mesmo anel. O `a_saida_do_filho_chega_ao_anel` de cima cobre o
    /// de erro; este cobre o de dentro, que é por onde o `serve` realmente fala — e foi
    /// lendo só o outro que o anel passou meses devolvendo `[]` para a tela.
    ///
    /// Não há asserção de ordem entre os tubos: são duas tarefas lendo dois canos, e a
    /// que chega primeiro depende do escalonador. A ordem dentro de cada tubo é o que o
    /// `o_eco_da_saida_guarda_a_ordem_e_para_no_teto` já segura.
    #[tokio::test]
    async fn os_dois_tubos_do_filho_chegam_ao_mesmo_anel() {
        let eco = Arc::new(Mutex::new(VecDeque::new()));
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo dentro-do-tubo & echo fora-do-tubo 1>&2"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo dentro-do-tubo; echo fora-do-tubo 1>&2"]);
            c
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nada de console na tela.
        let mut filho = cmd.kill_on_drop(true).spawn().expect("o filho nasce");
        let dentro = filho.stdout.take().expect("o filho nasce com o tubo de dentro");
        let fora = filho.stderr.take().expect("o filho nasce com o tubo de fora");
        let um = regar(dentro, Arc::clone(&eco));
        let outro = regar(fora, Arc::clone(&eco));
        filho.wait().await.expect("o filho sai");
        for leitor in [um, outro] {
            tokio::time::timeout(Duration::from_secs(10), leitor)
                .await
                .expect("cada leitor termina com o filho")
                .expect("nenhum leitor panica");
        }
        let ditas = trava_estado(&eco).iter().cloned().collect::<Vec<_>>().join(" | ");
        assert!(
            ditas.contains("dentro-do-tubo") && ditas.contains("fora-do-tubo"),
            "o anel só recebeu metade do que o filho disse: {ditas:?}"
        );
    }

    /// Guarda de fonte, não de comportamento: `Servidor::abrir` tampar de novo o tubo de
    /// dentro é invisível para qualquer teste nosso — o filho da rota é um binário de
    /// 213 megabytes que nenhum teste levanta. Foi assim que o eco nasceu mudo.
    ///
    /// Mutações que vestem o guarda de vermelho, cada uma na frase que nomeia o dano:
    /// (a) trocar `.stdout(Stdio::piped())` de volta por `.stdout(Stdio::null())` no
    /// `Servidor::abrir`; (b) comentar uma das duas linhas que chamam `regar`.
    #[test]
    fn o_filho_do_serve_deixa_os_dois_tubos_para_serem_lidos() {
        let fonte = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai/opencode.rs"),
        )
        .expect("li src/ai/opencode.rs");
        let abre = fonte
            .find("    pub async fn abrir(\n        binario: &Path,")
            .expect("o abrir do Servidor está no arquivo");
        let corpo = &fonte[abre..];
        let fim = ["\n    fn ", "\n    pub fn ", "\n    async fn "]
            .into_iter()
            .filter_map(|corte| corpo.find(corte))
            .min()
            .expect("o `abrir` do Servidor é seguido de outro item, senão o recorte é todo o arquivo");
        // Linha comentada não conta. Commentar um dos `regar` é a mutação mais barata
        // que existe e era invisível para a contagem: o texto continuava no arquivo.
        let bloco = corpo[..fim]
            .lines()
            .filter(|linha| !linha.trim_start().starts_with("//"))
            .collect::<Vec<&str>>()
            .join("\n");
        assert!(
            bloco.matches('\n').count() > 30,
            "o leitor do bloco quebrou: {} linhas",
            bloco.matches('\n').count()
        );
        assert!(
            bloco.contains(".stdout(Stdio::piped())"),
            "o tubo de dentro do `serve` voltou a nascer tampado"
        );
        assert!(
            !bloco.contains(".stdout(Stdio::null())"),
            "tem `.stdout(Stdio::null())` no `Servidor::abrir`"
        );
        assert_eq!(
            bloco.matches("regar(").count(),
            2,
            "a leitura dos tubos do filho deixou de ser duas"
        );
        assert!(
            bloco.contains("filho.stdout.take()") && bloco.contains("filho.stderr.take()"),
            "um dos tubos do filho saiu da leitura"
        );
    }

    // -----------------------------------------------------------------------
    // A ferramenta do laço
    // -----------------------------------------------------------------------

    /// O cartão que a rota devolve ao laço. Duas pontas conferidas: parecer vira texto
    /// lido com dono e tempo, e o vazio vira cartão de erro com a causa no lugar do
    /// parecer. Trocar um dos dois — devolver `erro: false` num turno que não respondeu —
    /// é o que faria a folha contar ajuda onde houve só tentativa.
    #[test]
    fn o_parecer_vira_cartao_lido_e_o_vazio_vira_cartao_de_erro() {
        use crate::ai::session::Escala;
        use crate::local::Vista;

        let lido = escala_em_saida(
            "opencode · openrouter/auto",
            Escala::Parecer {
                quem: "opencode · openrouter/auto".into(),
                texto: "RODE O TESTE ANTES".into(),
            },
            1234,
        );
        assert!(!lido.erro, "parecer que chegou não é falha");
        assert_eq!(lido.texto, "RODE O TESTE ANTES");
        let Vista::Parecer { quem, ms, .. } = &lido.vista else {
            panic!("o cartão não é de parecer: {:?}", lido.vista);
        };
        assert_eq!(quem, "opencode · openrouter/auto");
        assert_eq!(*ms, 1234);

        let mudo = escala_em_saida(
            "opencode · openrouter/auto",
            Escala::Vazio { por_que: "a rota está parada".into() },
            7,
        );
        assert!(mudo.erro, "turno que não respondeu é cartão de erro");
        assert_eq!(mudo.texto, "a rota está parada");
        let Vista::Parecer { quem, texto, ms } = &mudo.vista else {
            panic!("o cartão não é de parecer: {:?}", mudo.vista);
        };
        assert_eq!(quem, "opencode · openrouter/auto", "o rótulo é o de quem foi pedido");
        assert_eq!(texto, "a rota está parada");
        assert_eq!(*ms, 7);
    }

    /// A ponte entre o `Parar` e o sinal que a reserva lê. O filho da rota não é nosso
    /// processo para matar, então o que o Parar faz é atravessar para o `AtomicBool` que o
    /// `gerar` consulta — e é este fio que faz a travessia. As três asserções separam as
    /// três mutações possíveis: dormir sem olhar (o sinal nunca acorda), olhar uma vez só
    /// (o sinal acorda tarde demais) e esquecer o `join` (o fio sobrevive à ferramenta).
    #[test]
    fn o_parar_do_turno_acorda_o_sinal_da_rota() {
        use std::sync::atomic::Ordering::SeqCst;

        let virou = Arc::new(AtomicBool::new(false));
        let sinal = Arc::new(AtomicBool::new(false));
        let parada: crate::local::Parada = {
            let virou = Arc::clone(&virou);
            Arc::new(move || virou.load(SeqCst))
        };
        let vigia = Vigia::novo(&parada, &sinal).expect("o fio do Parar nasce");
        assert!(!sinal.load(SeqCst), "o sinal acordou sem ninguém ter parado");

        virou.store(true, SeqCst);
        for _ in 0..100 {
            if sinal.load(SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(sinal.load(SeqCst), "o Parar não atravessou para o sinal da reserva");

        // O fio já devolveu; derrubar o vigia tem de terminar sem esperar nada.
        drop(vigia);
        // Um vigia sem Parar é `None`, e a ferramenta continua rodando sem vigia: é o
        // caminho do turno que ninguém pode parar, e ele não pode virar pânico.
        let sempre: crate::local::Parada = Arc::new(|| false);
        assert!(Vigia::novo(&sempre, &Arc::new(AtomicBool::new(false))).is_some());
    }

    /// A declaração da ferramenta existe no catálogo com o nome que o despacho conhece. É
    /// a guarda mais barata que existe e é ela que avisa quando alguém renomeia um dos
    /// dois lados e deixa o outro apontando para o vazio.
    #[test]
    fn a_rota_perguntar_tem_nome_decreto_e_esquema_batendo() {
        use crate::idiomas::tem_texto;
        let ferramenta = ferramenta_rota();
        assert_eq!(ferramenta.nome, "rota_perguntar");
        assert_eq!(ferramenta.nome, FERRAMENTA_ROTA);
        assert_eq!(ferramenta.efeito, crate::permissions::ToolEffect::Rede);
        let obrigatorios = ferramenta.esquema["required"].as_array().expect("lista");
        assert_eq!(obrigatorios.len(), 1, "só a pergunta é obrigatória");
        assert_eq!(obrigatorios[0], json!("pergunta"));
        let propriedades = ferramenta.esquema["properties"].as_object().expect("objeto");
        assert!(propriedades.contains_key("motivo"), "o motivo saiu do esquema");
        assert!(tem_texto(&format!("ferramentas.rotaPerguntar.titulo")));
        assert!(tem_texto(&format!("ferramentas.rotaPerguntar.descricao")));
        assert!(tem_texto("erros.rotaSemMaquina"));
        assert!(tem_texto("conversa.rotaPergunta"));
        assert!(tem_texto("conversa.rotaMotivo"));
    }
}
