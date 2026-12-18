//! O terminal de verdade: um processo filho, saída real e código de saída real.
//!
//! O comando nunca abre janela nem espera digitação: a entrada é fechada, a
//! saída é lida até o fim e há um prazo. Quando o prazo estoura, a árvore
//! inteira é derrubada — matar só o processo direto deixaria um `npm` com netos
//! vivos rodando escondido.

use crate::idiomas::tr;
use crate::local::pastas::Pastas;
use crate::local::{Parada, Saida, Vista, inteiro, raiz_de_trabalho, texto};
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TEMPO_PADRAO: u64 = 60;
const TEMPO_MINIMO: u64 = 1;
const TEMPO_MAXIMO: u64 = 600;
const LIMITE_SAIDA: usize = 64 * 1024;
const PASSO: Duration = Duration::from_millis(30);
const ESPERA_TUBOS: Duration = Duration::from_secs(3);

#[cfg(windows)]
const SEM_JANELA: u32 = 0x0800_0000;

/// Lê um tubo até o fim, guardando só o começo. Continua lendo depois do limite
/// de propósito: parar de ler encheria o tubo e o filho travaria para sempre.
fn drenar(mut fonte: impl Read + Send + 'static) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (envia, recebe) = mpsc::channel();
    std::thread::spawn(move || {
        let mut guardado: Vec<u8> = Vec::new();
        let mut truncado = false;
        let mut pedaco = [0u8; 8192];
        loop {
            match fonte.read(&mut pedaco) {
                Ok(0) | Err(_) => break,
                Ok(lidos) => {
                    let cabe = LIMITE_SAIDA.saturating_sub(guardado.len()).min(lidos);
                    guardado.extend_from_slice(&pedaco[..cabe]);
                    truncado |= cabe < lidos;
                }
            }
        }
        let _ = envia.send((guardado, truncado));
    });
    recebe
}

fn receber(recebe: &mpsc::Receiver<(Vec<u8>, bool)>) -> (Vec<u8>, bool, bool) {
    match recebe.recv_timeout(ESPERA_TUBOS) {
        Ok((bruto, truncado)) => (bruto, truncado, false),
        // Um neto pode manter o tubo aberto depois de o filho morrer. Não
        // prendemos o aplicativo esperando: dizemos que a saída não veio toda.
        Err(_) => (Vec::new(), true, true),
    }
}

/// O console do Windows escreve na página de códigos local, não em UTF-8. Sem
/// esta troca o acento de um `dir` viraria caractere de substituição.
///
/// A página que manda é a **OEM**, e não a de ANSI do Windows: é nela que o
/// `cmd` grava a própria mensagem de erro. Numa máquina em português a OEM é a
/// 850, onde `0xC6` é «ã», enquanto a 1252 guarda «Æ» nesse lugar — por isso um
/// «não é reconhecido» do `cmd` chegava à tela como `nÆo ‚ reconhecido`, ilegível
/// para a pessoa e para o modelo que lia o erro da ferramenta. UTF-8 vem antes
/// porque toda ferramenta moderna já escreve assim; a consulta ao sistema vem
/// depois porque é a página da máquina que decide o resto, e ela muda de PC para
/// PC (437, 850, 932, 65001).
///
/// É a mão de todo texto que sai de um programa de console desta máquina: o
/// `ipconfig` e o `tasklist` de `system_utils.rs` escrevem na mesma página, e o
/// `reg query` também.
#[cfg(windows)]
pub(crate) fn decodificar_console(bruto: &[u8]) -> String {
    use windows::Win32::Globalization::{GetOEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    if let Ok(texto) = std::str::from_utf8(bruto) {
        return texto.to_string();
    }
    let pagina = unsafe { GetOEMCP() };
    let largo = unsafe {
        let medido =
            MultiByteToWideChar(pagina, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bruto, None);
        if medido <= 0 {
            return encoding_rs::WINDOWS_1252.decode(bruto).0.into_owned();
        }
        let mut largo = vec![0u16; medido as usize];
        let escrito =
            MultiByteToWideChar(pagina, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bruto, Some(&mut largo));
        if escrito <= 0 {
            return encoding_rs::WINDOWS_1252.decode(bruto).0.into_owned();
        }
        largo.truncate(escrito as usize);
        largo
    };
    String::from_utf16_lossy(&largo)
}

#[cfg(not(windows))]
pub(crate) fn decodificar_console(bruto: &[u8]) -> String {
    match std::str::from_utf8(bruto) {
        Ok(texto) => texto.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bruto).0.into_owned(),
    }
}

/// A árvore do comando, segurada por um job object do próprio Windows.
///
/// O `taskkill /T /F` era a mão de antes, e ela falha calada: a ferramenta mata um a um
/// e aborta no primeiro processo que não consegue derrubar — medido nesta máquina com
/// código 255 e o `cmd` de baixo escrevendo cento e vinte e seis linhas depois de o
/// corte ter «dado certo». O job é a garantia do kernel: ele tem a lista dos processos
/// que nasceram ali dentro, e `TerminateJobObject` derruba a lista inteira.
///
/// Fechar a alça sem terminar o job não mata ninguém, e isso é escolhido de propósito:
/// um comando que deixou um servidor de pé não deve morrer só porque a ferramenta
/// terminou bem. O corte acontece no Parar e no prazo, não na volta boa.
#[cfg(windows)]
pub(crate) struct Arvore {
    alca: Option<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
impl Arvore {
    /// Prende o filho recém-nascido no job. Sem job quando o sistema não permite — o
    /// caso raro é o processo-mãe estar num job que recusa ninho: aí o corte fica no
    /// `filho.kill()` de sempre e a árvore do `cmd` continua viva, como continuava.
    pub(crate) fn amarrar(pid: u32) -> Self {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        let job = match unsafe { CreateJobObjectW(None, PCWSTR::null()) } {
            Ok(alca) if !alca.is_invalid() => alca,
            _ => return Self { alca: None },
        };
        let preso = match unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) } {
            Ok(processo) if !processo.is_invalid() => {
                let resultado = unsafe { AssignProcessToJobObject(job, processo) };
                let _ = unsafe { CloseHandle(processo) };
                resultado
            }
            _ => Err(windows::core::Error::from_thread()),
        };
        if preso.is_err() {
            let _ = unsafe { CloseHandle(job) };
            return Self { alca: None };
        }
        Self { alca: Some(job) }
    }

    /// Derruba o job inteiro: o `cmd` e tudo que ele botou no mundo depois disso.
    pub(crate) fn cortar(&self) {
        use windows::Win32::System::JobObjects::TerminateJobObject;
        if let Some(job) = self.alca {
            let _ = unsafe { TerminateJobObject(job, 1) };
        }
    }
}

#[cfg(windows)]
impl Drop for Arvore {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        if let Some(job) = self.alca {
            let _ = unsafe { CloseHandle(job) };
        }
    }
}

#[cfg(not(windows))]
pub(crate) struct Arvore;

#[cfg(not(windows))]
impl Arvore {
    pub(crate) fn amarrar(_pid: u32) -> Self {
        Self
    }
    pub(crate) fn cortar(&self) {}
}

#[cfg(windows)]
fn encerrar(filho: &mut Child, arvore: &Arvore) {
    arvore.cortar();
    let _ = filho.kill();
    let _ = filho.wait();
}

#[cfg(not(windows))]
fn encerrar(filho: &mut Child, arvore: &Arvore) {
    let _ = arvore;
    let _ = filho.kill();
    let _ = filho.wait();
}

pub fn executar(args: &Map<String, Value>, pastas: &Pastas) -> Result<Saida> {
    executar_com_parada(args, pastas, None)
}

/// O mesmo comando com o «já pode parar» de quem chamou. Sem a parada o Parar do
/// turno cortava só a espera: o `cmd` continuava até o próprio fim e ainda
/// escrevia na pasta concedida depois de a conversa ter virado a página. Aqui a
/// parada derruba a árvore pelo mesmo `encerrar` que o prazo já usa.
pub fn executar_com_parada(
    args: &Map<String, Value>,
    pastas: &Pastas,
    parada: Option<Parada>,
) -> Result<Saida> {
    let comando = texto(args, "comando").unwrap_or_default().trim().to_string();
    if comando.is_empty() {
        bail!(tr("erros.comandoVazio", &[]));
    }

    let pasta = match texto(args, "caminho") {
        Some(pedido) => pastas.resolver(&pedido)?,
        None => raiz_de_trabalho(pastas).ok_or_else(|| anyhow!(tr("erros.semPastas", &[])))?,
    };
    if !pasta.is_dir() {
        bail!(tr("erros.naoEPasta", &[("caminho", &pasta.display().to_string())]));
    }

    let segundos = inteiro(args, "tempoLimite")
        .map(|v| v as u64)
        .unwrap_or(TEMPO_PADRAO)
        .clamp(TEMPO_MINIMO, TEMPO_MAXIMO);

    let mut programa = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C");
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", &comando]);
        c
    };
    // A linha do `cmd` entra crua, e não por `arg`: o Rust escapa cada aspa
    // interna com backslash e o `cmd` repassa o backslash ao filho, então
    // `findstr /c:"um dois"` chegava como três nomes de arquivo e
    // `powershell -Command "..."` como um programa chamado `\"powershell`.
    // No `sh` não há essa camada: o argumento é um só e vai inteiro.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        programa.raw_arg(&comando);
    }
    programa
        .current_dir(&pasta)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        programa.creation_flags(SEM_JANELA);
    }

    let inicio = Instant::now();
    let mut filho = programa
        .spawn()
        .map_err(|e| anyhow!(tr("erros.falhaExecutar", &[("detalhe", &e.to_string())])))?;
    let arvore = Arvore::amarrar(filho.id());

    let tubo_saida = drenar(filho.stdout.take().expect("saída criada como tubo"));
    let tubo_erro = drenar(filho.stderr.take().expect("erro criado como tubo"));

    let prazo = Duration::from_secs(segundos);
    let mut estourou = false;
    let mut cancelou = false;
    let mut falha: Option<String> = None;
    let estado = loop {
        match filho.try_wait() {
            Ok(Some(estado)) => break Some(estado),
            Ok(None) => {
                // A parada é conferida enquanto o filho ainda vive: é isso que a
                // distingue de uma checagem na entrada, que só adiaria a ida.
                if parada.as_ref().is_some_and(|parada| parada()) {
                    cancelou = true;
                    encerrar(&mut filho, &arvore);
                    break None;
                }
                if inicio.elapsed() >= prazo {
                    estourou = true;
                    encerrar(&mut filho, &arvore);
                    break None;
                }
                std::thread::sleep(PASSO);
            }
            Err(e) => {
                falha = Some(e.to_string());
                encerrar(&mut filho, &arvore);
                break None;
            }
        }
    };

    // O comando não terminou: foi o turno que o derrubou. Ler o que sobrou dos
    // tubos daria uma saída pela metade como se fosse o resultado, e o prazo de
    // três segundos de cada tubo ainda seria pago por ninguém.
    if cancelou {
        bail!(tr("erros.pedidoCancelado", &[]));
    }

    let (bruto_saida, corte_saida, perda_saida) = receber(&tubo_saida);
    let (bruto_erro, corte_erro, perda_erro) = receber(&tubo_erro);
    let duracao = inicio.elapsed().as_millis() as u64;

    let saida = decodificar_console(&bruto_saida).trim_end().to_string();
    let erros = decodificar_console(&bruto_erro).trim_end().to_string();
    let codigo = estado.and_then(|e| e.code());
    let incompleto = perda_saida || perda_erro;

    // Um código diferente de zero é resultado, não defeito da ferramenta: o
    // modelo precisa ler a saída para decidir o que fazer. O cartão é que
    // pinta a falha, a partir deste mesmo código.
    let mut para_modelo = format!("$ {comando}\n");
    if !saida.is_empty() {
        para_modelo.push_str(&saida);
        para_modelo.push('\n');
    }
    if !erros.is_empty() {
        para_modelo.push_str(&format!("{}:\n{erros}\n", tr("cartao.saidaErro", &[])));
    }
    if let Some(codigo) = codigo {
        para_modelo.push_str(&tr("cartao.codigoSaida", &[("n", &codigo.to_string())]));
        para_modelo.push('\n');
    }
    // O `raw_arg` de cima leva a linha como ela é, e um `\"` escrito pelo pedido é
    // literal para o `cmd`: ele sai procurando um programa chamado `"dir …"`. O erro
    // do `cmd` diz que não reconhece as próprias aspas, mas não diz por quê — esta
    // linha fecha o ciclo no turno do tropeço em vez de deixar o modelo repetir a
    // mesma escrita volta após volta. Só na falha: dentro de um `powershell -Command`
    // o `\"` é aspa legítima, e a dica ali seria mentira.
    if cfg!(windows) && codigo.is_some_and(|c| c != 0) && comando.contains("\\\"") {
        para_modelo.push_str(&tr("erros.comandoAspasEscapadas", &[]));
        para_modelo.push('\n');
    }
    if estourou {
        para_modelo.push_str(&tr("erros.tempoEsgotado", &[("segundos", &segundos.to_string())]));
        para_modelo.push('\n');
    }
    if let Some(detalhe) = &falha {
        para_modelo.push_str(&tr("erros.falhaExecutar", &[("detalhe", detalhe)]));
        para_modelo.push('\n');
    }
    if incompleto {
        para_modelo.push_str(&tr("cartao.saidaIncompleta", &[]));
        para_modelo.push('\n');
    }
    if saida.is_empty() && erros.is_empty() && !estourou && falha.is_none() {
        para_modelo.push_str(&tr("cartao.semSaida", &[]));
        para_modelo.push('\n');
    }

    Ok(Saida::nova(
        para_modelo,
        Vista::Comando {
            comando,
            pasta: pasta.display().to_string(),
            codigo,
            saida,
            erro: erros,
            duracao_ms: duracao,
            estourou,
            truncado: corte_saida || corte_erro || incompleto,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::pastas::Pastas;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CONTADOR: AtomicUsize = AtomicUsize::new(0);

    /// Cada teste ganha a própria pasta: testes rodam em paralelo e um não pode
    /// apagar o arquivo que o outro acabou de escrever.
    struct Temporaria(std::path::PathBuf);

    impl Drop for Temporaria {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn pasta() -> (Pastas, Temporaria) {
        let n = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("aether-terminal-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&base).expect("criei a pasta de teste");
        let mut pastas = Pastas::default();
        pastas.conceder(&base.display().to_string()).expect("concedi");
        (pastas, Temporaria(base))
    }

    fn rodar(pastas: &Pastas, comando: &str) -> Saida {
        let args = json!({ "comando": comando }).as_object().expect("objeto").clone();
        executar(&args, pastas).expect("executei")
    }

    #[test]
    fn a_saida_e_o_codigo_de_saida_sao_os_do_processo_real() {
        let (pastas, _guarda) = pasta();
        let saida = rodar(&pastas, "echo aether");
        assert!(saida.texto.contains("aether"), "{}", saida.texto);
        match saida.vista {
            Vista::Comando { codigo, saida: texto, estourou, .. } => {
                assert_eq!(codigo, Some(0));
                assert!(texto.contains("aether"), "{texto}");
                assert!(!estourou);
            }
            outra => panic!("vista errada: {outra:?}"),
        }
    }

    /// A aspa que o modelo escreve é a aspa que o filho tem de receber. Passar a
    /// linha por `arg` faz o Rust escapar cada aspa interna com backslash, e o
    /// `cmd` não desfaz isso: o `findstr` passa a ver três arquivos e o `echo`
    /// devolve `\"um dois\"`. Foi assim que uma rodada inteira de comandos do
    /// `powershell -Command "..."` morreu em falso na máquina do dono.
    #[test]
    #[cfg(windows)]
    fn a_aspa_do_comando_chega_como_aspa_ao_filho() {
        let (pastas, guarda) = pasta();
        std::fs::write(guarda.0.join("linha dupla.txt"), "um dois\n").expect("escrevi");
        let dito = rodar(&pastas, "echo \"um dois\"");
        match &dito.vista {
            Vista::Comando { saida: texto, .. } => {
                assert_eq!(texto.trim(), "\"um dois\"", "{texto:?}");
            }
            outra => panic!("vista errada: {outra:?}"),
        }
        let achado = rodar(&pastas, "findstr /c:\"um dois\" \"linha dupla.txt\"");
        match &achado.vista {
            Vista::Comando { codigo, saida: texto, .. } => {
                assert_eq!(*codigo, Some(0), "{texto}");
                assert!(texto.contains("um dois"), "{texto}");
            }
            outra => panic!("vista errada: {outra:?}"),
        }
    }

    /// A outra ponta do `raw_arg`: um `\"` escrito no pedido chega literal ao `cmd`, que
    /// sai procurando um programa chamado `"dir …"` e devolve «não é reconhecido» sem
    /// dizer por quê. Medido na janela do dono: o modelo repetiu a mesma linha escapada
    /// volta após volta porque o erro não lhe dava o defeito da escrita. A dica entra
    /// com a falha, e só com ela — a mesma barra dentro de um comando que dá certo
    /// (`echo a\"b`, um `powershell -Command "…\"…\"…"`) não recebe sermão de graça.
    #[test]
    #[cfg(windows)]
    fn a_aspa_escapada_por_barra_recebe_a_dica_so_quando_a_linha_falha() {
        let (pastas, _guarda) = pasta();
        let dica = tr("erros.comandoAspasEscapadas", &[]);

        let quebrada = rodar(&pastas, "cmd /C \\\"dir linha-que-nao-existe-ax7.txt\\\"");
        match quebrada.vista {
            Vista::Comando { codigo, .. } => assert_ne!(codigo, Some(0), "{}", quebrada.texto),
            outra => panic!("vista errada: {outra:?}"),
        }
        assert!(
            quebrada.texto.contains(&dica),
            "a linha escapada e caída não recebeu a dica: {}",
            quebrada.texto
        );

        let limpa = rodar(&pastas, "cmd /C dir linha-que-nao-existe-ax7.txt");
        match limpa.vista {
            Vista::Comando { codigo, .. } => assert_ne!(codigo, Some(0), "{}", limpa.texto),
            outra => panic!("vista errada: {outra:?}"),
        }
        assert!(
            !limpa.texto.contains(&dica),
            "a dica apareceu numa linha sem barra: {}",
            limpa.texto
        );

        // Aspa escapada que *funciona* não recebe sermão: `echo` imprime o que vier,
        // inclusive a barra, e devolve zero. É a régua do «só na falha», sem depender
        // de um `powershell` que nem toda máquina tem.
        let viva = rodar(&pastas, "echo a\\\"b");
        match viva.vista {
            Vista::Comando { codigo, .. } => assert_eq!(codigo, Some(0), "{}", viva.texto),
            outra => panic!("vista errada: {outra:?}"),
        }
        assert!(
            !viva.texto.contains(&dica),
            "linha escapada que funcionou não devia ouvir nada: {}",
            viva.texto
        );
    }

    /// A régua não é uma sequência fixa de bytes: é a página OEM **desta** máquina.
    /// Pedir ao próprio Windows como ele escreve «não é reconhecido» e conferir que
    /// `decodificar_console` devolve as mesmas palavras vale em qualquer PC — 437, 850, 932
    /// — e continua mordendo quando alguém trocar a OEM pela página de ANSI, que é
    /// o erro que fazia o erro do `cmd` chegar quebrado na tela.
    #[test]
    #[cfg(windows)]
    fn a_mensagem_que_o_console_escreve_na_pagina_oem_volta_acento() {
        use windows::Win32::Globalization::{GetACP, GetOEMCP, WideCharToMultiByte};
        use windows::core::PCSTR;

        let esperado = "não é reconhecido";
        let largo: Vec<u16> = esperado.encode_utf16().collect();
        let pagina = unsafe { GetOEMCP() };
        let medido =
            unsafe { WideCharToMultiByte(pagina, 0, &largo, None, PCSTR::null(), None) };
        assert!(medido > 0, "a página {pagina} não consegue escrever a frase");
        let mut bruto = vec![0u8; medido as usize];
        let escrito = unsafe {
            WideCharToMultiByte(pagina, 0, &largo, Some(&mut bruto), PCSTR::null(), None)
        };
        assert!(escrito > 0, "a página {pagina} não escreveu a frase");
        bruto.truncate(escrito as usize);

        assert_eq!(decodificar_console(&bruto), esperado);
        if pagina != unsafe { GetACP() } {
            assert_ne!(
                encoding_rs::WINDOWS_1252.decode(&bruto).0.into_owned(),
                esperado,
                "as duas páginas descodificam igual aqui, então o teste não distingue uma da outra"
            );
        }
    }

    /// O descodificador não serve de nada se só o `cmd` o usar. `system_utils.rs` spawna
    /// `ipconfig`, `tasklist` e `reg query` — os três escrevem na mesma página OEM — e um
    /// `String::from_utf8_lossy` de volta num deles troca o acento do nome de uma placa de
    /// rede ou de um processador por caractere de substituição sem levantar erro nenhum.
    /// A guarda lê o fonte do irmão porque chamar `ipconfig` num teste amarraria o resultado
    /// à máquina do momento, e a régua desta casa é o que vale em qualquer PC.
    #[test]
    fn as_tres_leituras_de_console_de_system_utils_passam_pela_pagina_oem() {
        let fonte = include_str!("../system_utils.rs");
        assert!(
            !fonte.contains("from_utf8_lossy"),
            "system_utils.rs voltou a contar bytes por conta própria em vez de perguntar a página"
        );
        assert_eq!(
            fonte.matches("decodificar_console(&out.stdout)").count(),
            3,
            "uma das três leituras de console de system_utils.rs deixou de passar pelo descodificador"
        );
    }

    #[test]
    fn um_comando_que_falha_devolve_o_codigo_verdadeiro() {
        let (pastas, _guarda) = pasta();
        let saida = rodar(&pastas, "exit 7");
        match saida.vista {
            Vista::Comando { codigo, .. } => assert_eq!(codigo, Some(7)),
            outra => panic!("vista errada: {outra:?}"),
        }
        assert!(saida.texto.contains('7'), "{}", saida.texto);
    }

    #[test]
    #[cfg(windows)]
    fn o_comando_roda_dentro_da_pasta_concedida() {
        let (pastas, guarda) = pasta();
        std::fs::write(guarda.0.join("marca.txt"), "presente").expect("escrevi");
        let saida = rodar(&pastas, "dir /b");
        assert!(saida.texto.contains("marca.txt"), "{}", saida.texto);
    }

    #[test]
    #[cfg(windows)]
    fn o_prazo_interrompe_o_comando_e_diz_que_interrompeu() {
        let (pastas, _guarda) = pasta();
        let args = json!({ "comando": "ping -n 30 127.0.0.1", "tempoLimite": 1 })
            .as_object()
            .expect("objeto")
            .clone();
        let inicio = Instant::now();
        let saida = executar(&args, &pastas).expect("executei");
        assert!(inicio.elapsed() < Duration::from_secs(20), "demorou demais");
        match saida.vista {
            Vista::Comando { estourou, duracao_ms, codigo, .. } => {
                assert!(estourou);
                assert!(duracao_ms < 20_000, "{duracao_ms}");
                assert_eq!(codigo, None, "prazo sem código de saída: {codigo:?}");
            }
            outra => panic!("vista errada: {outra:?}"),
        }
        // O que a escada do turno e a folha de ações passaram a ler aqui: sem código não
        // houve fim, e é isto que declara a parede — não o `erro` da ferramenta, que
        // continua falso porque o trabalho de executar aconteceu.
        assert!(saida.vista.sem_fim(), "a carta do prazo não se declarou incompleta");
        assert!(!saida.erro, "estourar não é a ferramenta ter falhado");
        assert!(saida.texto.contains("interrompido"), "{}", saida.texto);
    }

    #[test]
    #[cfg(windows)]
    fn saida_gigante_e_cortada_sem_travar_o_filho() {
        let (pastas, _guarda) = pasta();
        // Mais que o limite: se parássemos de ler, o tubo encheria e o comando
        // nunca terminaria.
        let args = json!({
            "comando": "for /l %i in (1,1,4000) do @echo 0123456789012345678901234567890123456789",
            "tempoLimite": 30
        })
        .as_object()
        .expect("objeto")
        .clone();
        let saida = executar(&args, &pastas).expect("executei");
        match saida.vista {
            Vista::Comando { truncado, saida: texto, codigo, .. } => {
                assert!(truncado);
                assert!(texto.len() <= LIMITE_SAIDA, "{}", texto.len());
                assert_eq!(codigo, Some(0));
            }
            outra => panic!("vista errada: {outra:?}"),
        }
    }

    #[test]
    fn sem_pasta_concedida_o_comando_e_recusado() {
        let args = json!({ "comando": "echo oi" }).as_object().expect("objeto").clone();
        let erro = executar(&args, &Pastas::default()).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.semPastas", &[]));
    }

    /// A parada que conta as próprias leituras e só acende na segunda: a primeira
    /// falsa prova que o laço continuou rodando depois de consultá-la, o que uma
    /// checagem única na entrada jamais faria.
    fn acende_na_segunda(paradas: &std::sync::Arc<AtomicUsize>) -> Parada {
        let contando = std::sync::Arc::clone(paradas);
        std::sync::Arc::new(move || contando.fetch_add(1, Ordering::Relaxed) >= 1)
    }

    #[test]
    #[cfg(windows)]
    fn a_parada_e_ouvida_enquanto_o_comando_ainda_rodava() {
        let (pastas, _guarda) = pasta();
        let lidos = std::sync::Arc::new(AtomicUsize::new(0));
        // Cinco segundos de `ping` com prazo de 60: o que devolve em menos de três
        // não foi o prazo nem o fim do comando.
        let args = json!({ "comando": "ping -n 6 127.0.0.1", "tempoLimite": 60 })
            .as_object()
            .expect("objeto")
            .clone();
        let inicio = Instant::now();
        let erro = match executar_com_parada(&args, &pastas, Some(acende_na_segunda(&lidos))) {
            Ok(_) => panic!("a parada não cortou: o comando rodou até o fim"),
            Err(e) => e,
        };
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(inicio.elapsed() < Duration::from_secs(3), "{:?}", inicio.elapsed());
        assert!(
            lidos.load(Ordering::Relaxed) >= 2,
            "a espera consultou a parada uma vez só, na entrada"
        );
    }

    #[test]
    fn a_parada_baixa_deixa_o_comando_terminar() {
        let (pastas, _guarda) = pasta();
        let parada: Parada = std::sync::Arc::new(|| false);
        let args = json!({ "comando": "echo aether" }).as_object().expect("objeto").clone();
        let saida = executar_com_parada(&args, &pastas, Some(parada)).expect("executei");
        assert!(saida.texto.contains("aether"), "{}", saida.texto);
        assert!(matches!(saida.vista, Vista::Comando { codigo: Some(0), .. }));
    }

    #[test]
    fn comando_vazio_e_recusado() {
        let (pastas, _guarda) = pasta();
        let args = json!({ "comando": "   " }).as_object().expect("objeto").clone();
        let erro = executar(&args, &pastas).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.comandoVazio", &[]));
    }

    #[test]
    fn pasta_fora_das_concedidas_e_recusada() {
        let (pastas, guarda) = pasta();
        // A pasta-mãe da concedida está fora dela: é o próprio diretório temporário.
        let fora = guarda.0.parent().expect("pasta-mãe").display().to_string();
        let args = json!({ "comando": "echo oi", "caminho": fora })
            .as_object()
            .expect("objeto")
            .clone();
        let erro = executar(&args, &pastas).unwrap_err().to_string();
        assert!(erro.contains("fora das pastas"), "{erro}");
    }

    #[test]
    fn o_prazo_pedido_e_limitado_ao_maximo() {
        let (pastas, _guarda) = pasta();
        let args = json!({ "comando": "echo oi", "tempoLimite": 999_999 })
            .as_object()
            .expect("objeto")
            .clone();
        let saida = executar(&args, &pastas).expect("executei");
        assert!(matches!(saida.vista, Vista::Comando { estourou: false, .. }));
    }

    #[test]
    fn a_saida_do_erro_chega_separada_da_saida_normal() {
        let (pastas, _guarda) = pasta();
        let saida = rodar(&pastas, "echo problema 1>&2");
        match saida.vista {
            Vista::Comando { erro, saida: texto, .. } => {
                assert!(erro.contains("problema"), "{erro}");
                assert!(!texto.contains("problema"), "{texto}");
            }
            outra => panic!("vista errada: {outra:?}"),
        }
    }
}