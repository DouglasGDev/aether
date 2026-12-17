//! O terminal da IDE: uma sessão real de pseudo-terminal por aba.
//!
//! Um terminal de verdade não é `Command::output()` pintado num `<pre>`: é uma
//! janela com colunas e linhas onde `cargo run`, um TUI ou o bash do dono com
//! cores respondem ao que se digita. A frente conversa com um ConPTY (Windows) /
//! ptmx (unix) e manda os bytes crus — quem entende ANSI é o renderizador no
//! front, que já existe e é maduro.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::Emitter;

/// O nome do evento que leva bytes ao front. Um só evento para todas as sessões,
/// diferenciado pelo id: a tela escuta uma vez quando abre.
pub const EVENTO: &str = "ide-terminal";

/// Bytes de saída viram texto na travessia do IPC, e um caractere multi-byte
/// partido entre dois eventos corromperia a linha. Base64 não parte.
fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A casca que a tela recebe: `dados` é a saída crua, com os códigos ANSI
/// intactos; `codigo` chega uma única vez, quando o processo morreu.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sinal {
    pub sessao: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dados: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codigo: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erro: Option<String>,
}

fn emitir(app: &tauri::AppHandle, sinal: &Sinal) {
    let _ = app.emit(EVENTO, sinal);
}

/// Decide se a morte da casca é notícia para a tela. `fechar` e `encerrar_tudo`
/// baixam a bandeira antes de matar, então o pedido que veio da própria tela já
/// desligou a escuta quando a colher chega aqui: anunciar seria bater num
/// identificador de callback que a página já esqueceu (o aviso do runtime
/// Tauri no console). Quem sai sozinho deixa a bandeira subindo e é anunciado.
fn anunciar_fim(viva: &AtomicBool) -> bool {
    viva.swap(false, Ordering::SeqCst)
}

/// Uma sessão viva: o que basta para escrever, redimensionar e matar. O leitor
/// mora numa thread própria e se despe quando o mestre fecha. Os campos ficam
/// privados de propósito: nada fora deste módulo segura um processo do dono.
pub struct Vivo {
    escritor: Box<dyn Write + Send>,
    mestre: Box<dyn MasterPty + Send>,
    matar: Box<dyn ChildKiller + Send + Sync>,
    pid: Option<u32>,
    viva: Arc<AtomicBool>,
}

pub type Sessoes = Arc<Mutex<HashMap<String, Vivo>>>;

pub fn mapa_vazio() -> Sessoes {
    Arc::new(Mutex::new(HashMap::new()))
}

static CONTADOR: AtomicU64 = AtomicU64::new(0);

fn nova_id() -> String {
    format!("s{}", CONTADOR.fetch_add(1, Ordering::Relaxed) + 1)
}

/// A casca que abre na máquina: PowerShell moderno antes de `cmd`, porque é onde
/// cor e histórico existem. As duas fontes entram como closures para o teste
/// poder mentir sobre o PATH e sobre o ambiente — a resposta de verdade só o
/// computador do dono tem.
pub fn casca(
    procura_nome: impl Fn(&str) -> Option<PathBuf>,
    variavel: impl Fn(&str) -> Option<String>,
) -> PathBuf {
    for candidato in ["pwsh.exe", "pwsh"] {
        if let Some(encontrado) = procura_nome(candidato) {
            return encontrado;
        }
    }
    #[cfg(windows)]
    {
        if let Some(comspec) = variavel("COMSPEC").filter(|v| !v.trim().is_empty()) {
            return PathBuf::from(comspec);
        }
        if let Some(powershell) = procura_nome("powershell.exe") {
            return powershell;
        }
        return PathBuf::from("cmd.exe");
    }
    #[cfg(not(windows))]
    {
        if let Some(shell) = variavel("SHELL").filter(|v| !v.trim().is_empty()) {
            return PathBuf::from(shell);
        }
        procura_nome("bash").unwrap_or_else(|| PathBuf::from("/bin/sh"))
    }
}

/// Onde está um executável do PATH, sem varrer unidade nenhuma: é a mesma
/// resposta que o dono daria num prompt.
fn no_path(nome: &str) -> Option<PathBuf> {
    let caminho = std::env::var_os("PATH")?;
    std::env::split_paths(&caminho)
        .map(|pasta| pasta.join(nome))
        .find(|candidato| candidato.is_file())
}

/// O que `abrir` devolve: o id com que o front escreve nesta sessão e o pid
/// real, que é o que distingue "rodando" de "janela vazia".
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Abertura {
    pub sessao: String,
    pub pid: Option<u32>,
    pub casca: String,
    pub colunas: u16,
    pub linhas: u16,
}

/// Levanta uma sessão apontada para `pasta`. O leitor é uma thread dedicada: um
/// `read` bloqueante dentro de um comando Tauri travaria a fila inteira.
pub fn abrir(
    app: &tauri::AppHandle,
    sessoes: &Sessoes,
    pasta: &Path,
    colunas: u16,
    linhas: u16,
) -> anyhow::Result<Abertura> {
    if colunas == 0 || linhas == 0 {
        anyhow::bail!("o terminal precisa de colunas e linhas maiores que zero");
    }
    let sistema = native_pty_system();
    let par = sistema.openpty(PtySize {
        rows: linhas,
        cols: colunas,
        pixel_width: 0,
        pixel_height: 0,
    })?;

    let caminho_da_casca = casca(no_path, |nome| std::env::var(nome).ok());
    let mut pedido = CommandBuilder::new(&caminho_da_casca);
    pedido.env("TERM", "x-256color");
    pedido.env("COLORTERM", "truecolor");
    // `cmd` sem `/K` executa e morre: a janela abriria vazia. As demais cascas
    // já são interativas quando ninguém passa comando.
    if caminho_da_casca
        .file_name()
        .map(|nome| nome.to_string_lossy().eq_ignore_ascii_case("cmd.exe"))
        .unwrap_or(false)
    {
        pedido.arg("/K");
    }
    if pasta.is_dir() {
        pedido.cwd(pasta);
    }

    let mut filho = par.slave.spawn_command(pedido)?;
    let matar = filho.clone_killer();
    let pid = filho.process_id();
    let id = nova_id();
    let mestre = par.master;
    let escritor = mestre.take_writer()?;
    let mut leitor = mestre.try_clone_reader()?;
    let viva = Arc::new(AtomicBool::new(true));

    let janelas = app.clone();
    let leitor_id = id.clone();
    std::thread::spawn(move || {
        let mut quadro = [0u8; 8192];
        while let Ok(tamanho) = leitor.read(&mut quadro) {
            if tamanho == 0 {
                break;
            }
            emitir(
                &janelas,
                &Sinal {
                    sessao: leitor_id.clone(),
                    dados: Some(b64(&quadro[..tamanho])),
                    codigo: None,
                    erro: None,
                },
            );
        }
    });

    // Colher a criança: sem `wait` o processo fica zumbi e a tela nunca sabe o
    // código com que acabou. Uma thread por sessão é o preço de saber.
    let colheitadeira = app.clone();
    let colher_id = id.clone();
    let colher_viva = viva.clone();
    std::thread::spawn(move || {
        let (codigo, erro) = match filho.wait() {
            Ok(status) => (Some(status.exit_code()), None),
            Err(falha) => (None, Some(falha.to_string())),
        };
        if anunciar_fim(&colher_viva) {
            emitir(
                &colheitadeira,
                &Sinal {
                    sessao: colher_id,
                    dados: None,
                    codigo,
                    erro,
                },
            );
        }
    });

    mapa(sessoes)?.insert(
        id.clone(),
        Vivo {
            escritor,
            mestre,
            matar,
            pid,
            viva,
        },
    );

    Ok(Abertura {
        sessao: id,
        pid,
        casca: caminho_da_casca.display().to_string(),
        colunas,
        linhas,
    })
}

fn mapa(sessoes: &Sessoes) -> anyhow::Result<std::sync::MutexGuard<'_, HashMap<String, Vivo>>> {
    sessoes
        .lock()
        .map_err(|_| anyhow::anyhow!("o mapa de terminais travou"))
}

/// Manda o que a pessoa digitou. Terminal é translúcido: nada aqui interpreta.
pub fn escrever(sessoes: &Sessoes, id: &str, bytes: &[u8]) -> anyhow::Result<()> {
    // A trava fica segura até o fim da escrita de propósito: o leitor tem thread
    // própria e nunca passa por aqui, então ninguém espera este `flush`.
    let mut mapa = mapa(sessoes)?;
    let vivo = mapa
        .get_mut(id)
        .ok_or_else(|| anyhow::anyhow!("não há terminal com este identificador"))?;
    vivo.escritor.write_all(bytes)?;
    vivo.escritor.flush()?;
    Ok(())
}

pub fn redimensionar(sessoes: &Sessoes, id: &str, colunas: u16, linhas: u16) -> anyhow::Result<()> {
    if colunas == 0 || linhas == 0 {
        anyhow::bail!("o terminal precisa de colunas e linhas maiores que zero");
    }
    let vivo = mapa(sessoes)?;
    let vivo = vivo
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("não há terminal com este identificador"))?;
    vivo.mestre.resize(PtySize {
        rows: linhas,
        cols: colunas,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    Ok(())
}

/// Fecha a sessão de verdade: mata a criança e larga o mestre, o que derruba o
/// leitor e devolve a thread.
pub fn fechar(sessoes: &Sessoes, id: &str) -> bool {
    let Ok(mut mapa) = sessoes.lock() else {
        return false;
    };
    let Some(mut vivo) = mapa.remove(id) else {
        return false;
    };
    vivo.viva.store(false, Ordering::SeqCst);
    let _ = vivo.matar.kill();
    true
}

/// A foto que a tela lista: quais sessões existem e quais ainda têm processo.
pub fn listar(sessoes: &Sessoes) -> Vec<(String, Option<u32>, bool)> {
    let Ok(mapa) = sessoes.lock() else {
        return Vec::new();
    };
    mapa.iter()
        .map(|(id, vivo)| (id.clone(), vivo.pid, vivo.viva.load(Ordering::SeqCst)))
        .collect()
}

/// Limpeza de festa: uma janela que fecha sem chamar `terminal_fechar` deixaria
/// a casca do dono viva no sistema.
pub fn encerrar_tudo(sessoes: &Sessoes) {
    let Ok(mut mapa) = sessoes.lock() else {
        return;
    };
    for (_, mut vivo) in mapa.drain() {
        vivo.viva.store(false, Ordering::SeqCst);
        let _ = vivo.matar.kill();
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn base64_naoparte_a_seta() {
        // Três bytes que formam um só caractere: o buffer do leitor cortaria
        // entre eles, o base64 não corta e o xterm remonta.
        let seta = "→".as_bytes();
        use base64::Engine as _;
        let um_pouco = b64(&seta[..1]);
        let resto = b64(&seta[1..]);
        let mut juntado = Vec::new();
        juntado.extend(base64::engine::general_purpose::STANDARD.decode(&um_pouco).unwrap());
        juntado.extend(base64::engine::general_purpose::STANDARD.decode(&resto).unwrap());
        assert_eq!(juntado, seta);
    }

    #[test]
    fn casca_escolhe_o_powershell_moderno() {
        let achado = casca(
            |nome| (nome == "pwsh.exe").then(|| PathBuf::from(r"C:\psh7\pwsh.exe")),
            |_| None,
        );
        assert_eq!(achado, PathBuf::from(r"C:\psh7\pwsh.exe"));
    }

    #[test]
    fn casca_usa_a_comspec_quando_nao_ha_pwsh() {
        let achado = casca(|_| None, |nome| {
            (nome == "COMSPEC").then(|| r"C:\Windows\System32\cmd.exe".to_string())
        });
        #[cfg(windows)]
        assert_eq!(achado, PathBuf::from(r"C:\Windows\System32\cmd.exe"));
        #[cfg(not(windows))]
        assert!(achado == PathBuf::from("/bin/sh"));
    }

    #[test]
    fn casca_nao_inventa_o_que_nao_existe() {
        // PATH e ambiente vazios: a resposta é o nome cru, e quem executa diz se
        // falhou — varrer o disco atrás de uma casca não é papel daqui.
        let achado = casca(|_| None, |_| None);
        #[cfg(windows)]
        assert_eq!(achado, PathBuf::from("cmd.exe"));
        #[cfg(not(windows))]
        assert_eq!(achado, PathBuf::from("/bin/sh"));
    }

    #[test]
    fn casca_recusa_variavel_branca() {
        // Uma SHELL/COMSPEC vazia não é uma resposta: cair no próximo candidato
        // é o que faz a janela abrir.
        let achado = casca(|nome| (nome == "powershell.exe").then(|| PathBuf::from("PS")), |_| {
            Some("   ".to_string())
        });
        #[cfg(windows)]
        assert_eq!(achado, PathBuf::from("PS"));
        #[cfg(not(windows))]
        assert_eq!(achado, PathBuf::from("/bin/sh"));
    }

    #[test]
    fn ids_nao_se_repetem() {
        assert_ne!(nova_id(), nova_id());
    }

    #[test]
    fn escrever_num_terminal_que_nao_existe_diz_isso() {
        let mapa = mapa_vazio();
        let erro = escrever(&mapa, "s999", b"ls").unwrap_err();
        assert!(erro.to_string().contains("identificador"));
    }

    #[test]
    fn zero_colunas_nao_redimensiona() {
        let mapa = mapa_vazio();
        assert!(redimensionar(&mapa, "s1", 0, 24).is_err());
        assert!(redimensionar(&mapa, "s1", 80, 0).is_err());
    }

    #[test]
    fn fechar_o_ultimo_nao_deixa_rastro() {
        let mapa = mapa_vazio();
        assert!(!fechar(&mapa, "s1"));
        assert!(listar(&mapa).is_empty());
        encerrar_tudo(&mapa);
    }

    #[test]
    fn fim_pedido_nao_acorda_escuta_morta() {
        // A mesma bandeira que `fechar` baixa antes de matar é a que a colher
        // consulta: pedido da tela não anuncia, saída sozinha anuncia uma vez.
        let pedida = AtomicBool::new(true);
        pedida.store(false, Ordering::SeqCst);
        assert!(!anunciar_fim(&pedida));
        let sozinha = AtomicBool::new(true);
        assert!(anunciar_fim(&sozinha), "quem saiu sozinha tem código pra dizer");
        assert!(!anunciar_fim(&sozinha), "a morte se anuncia uma vez só");
    }
}
