/// Utilitários de sistema: informações de CPU, RAM, disco, rede e processos.
/// Expõe Tauri commands para o frontend exibir no painel de utilitários.

use serde::Serialize;
// `ipconfig`, `tasklist` e `reg query` são programas de console desta máquina:
// escrevem na página OEM, não em UTF-8, e o acento do nome de uma placa de rede
// ou do processador se perde se alguém decodificar pela página errada.
#[cfg(windows)]
use crate::local::terminal::decodificar_console;

#[derive(Debug, Clone, Serialize)]
pub struct InfoSistema {
    pub cpu_nome: String,
    pub cpu_cores: u32,
    pub ram_total_mb: u64,
    pub ram_uso_mb: u64,
    pub ram_pct: f32,
    pub discos: Vec<DiscoInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoInfo {
    pub letra: String,
    pub nome: String,
    pub total_gb: f64,
    pub livre_gb: f64,
    pub uso_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct InfoRede {
    pub interfaces: Vec<InterfaceRede>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InterfaceRede {
    pub nome: String,
    pub ip: String,
    pub tipo: String,
    pub ativa: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessoInfo {
    pub pid: u32,
    pub nome: String,
    pub memoria_mb: f64,
}

pub fn info_sistema() -> InfoSistema {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let cpu_nome = ler_cpu_nome();
        let cpu_cores = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1);

        let mut mem_status = MEMORYSTATUSEX::default();
        mem_status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut mem_status);
        }
        let ram_total_mb = mem_status.ullTotalPhys / 1024 / 1024;
        let ram_uso_mb = (mem_status.ullTotalPhys - mem_status.ullAvailPhys) / 1024 / 1024;
        let ram_pct = if ram_total_mb > 0 {
            (ram_uso_mb as f32 / ram_total_mb as f32) * 100.0
        } else {
            0.0
        };

        let discos = ler_discos();

        InfoSistema {
            cpu_nome,
            cpu_cores,
            ram_total_mb,
            ram_uso_mb,
            ram_pct,
            discos,
        }
    }
    #[cfg(not(windows))]
    {
        InfoSistema {
            cpu_nome: "Unknown".into(),
            cpu_cores: 1,
            ram_total_mb: 0,
            ram_uso_mb: 0,
            ram_pct: 0.0,
            discos: vec![],
        }
    }
}

#[cfg(windows)]
fn ler_cpu_nome() -> String {
    std::process::Command::new("reg")
        .args([
            "query",
            r"HKEY_LOCAL_MACHINE\HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "/v",
            "ProcessorNameString",
        ])
        .output()
        .ok()
        .and_then(|out| {
            let texto = decodificar_console(&out.stdout);
            texto
                .lines()
                .find(|l| l.contains("ProcessorNameString"))
                .map(|l| {
                    l.split("REG_SZ")
                        .nth(1)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                })
        })
        .unwrap_or_else(|| "CPU".to_string())
}

#[cfg(windows)]
fn ler_discos() -> Vec<DiscoInfo> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;

    let mut discos = Vec::new();
    for letra in b'A'..=b'Z' {
        let path = format!("{}:\\", letra as char);
        let hpath = HSTRING::from(&path);
        let mut free_bytes_available = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free_bytes = 0u64;

        let ok = unsafe {
            GetDiskFreeSpaceExW(
                &hpath,
                Some(&mut free_bytes_available),
                Some(&mut total_bytes),
                Some(&mut total_free_bytes),
            )
        };

        if ok.is_ok() && total_bytes > 0 {
            let total_gb = total_bytes as f64 / 1_073_741_824.0;
            let livre_gb = total_free_bytes as f64 / 1_073_741_824.0;
            let uso_pct = ((total_bytes - total_free_bytes) as f64 / total_bytes as f64) * 100.0;

            let nome = ler_label_disco(&path);

            discos.push(DiscoInfo {
                letra: format!("{}:", letra as char),
                nome,
                total_gb: (total_gb * 10.0).round() / 10.0,
                livre_gb: (livre_gb * 10.0).round() / 10.0,
                uso_pct: (uso_pct as f32 * 10.0).round() / 10.0,
            });
        }
    }
    discos
}

#[cfg(windows)]
fn ler_label_disco(path: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows::core::{HSTRING, PCWSTR};

    let hpath = HSTRING::from(path);
    let mut nome_buf = [0u16; 128];
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR::from_raw(hpath.as_ptr()),
            Some(&mut nome_buf),
            None,
            None,
            None,
            None,
        )
    };
    if ok.is_ok() {
        let len = nome_buf.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&nome_buf[..len])
    } else {
        "Local Disk".to_string()
    }
}

pub fn info_rede() -> InfoRede {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("ipconfig")
            .args(["/all"])
            .output()
            .ok();

        let mut interfaces = Vec::new();
        if let Some(out) = output {
            let texto = decodificar_console(&out.stdout);
            let mut nome_atual = String::new();
            let mut ip_atual = String::new();
            let mut tipo_atual = "ethernet".to_string();

            for linha in texto.lines() {
                let linha = linha.trim();
                if linha.ends_with(':') && !linha.is_empty() && !linha.starts_with(' ') {
                    if !nome_atual.is_empty() && !ip_atual.is_empty() {
                        interfaces.push(InterfaceRede {
                            nome: nome_atual.clone(),
                            ip: ip_atual.clone(),
                            tipo: tipo_atual.clone(),
                            ativa: true,
                        });
                    }
                    nome_atual = linha.trim_end_matches(':').to_string();
                    ip_atual = String::new();
                    tipo_atual = if linha.to_lowercase().contains("wireless") || linha.to_lowercase().contains("wi-fi") {
                        "wifi".to_string()
                    } else {
                        "ethernet".to_string()
                    };
                }
                if linha.contains("IPv4") || linha.contains("Endereço IPv4") {
                    if let Some(ip) = linha.split(':').nth(1) {
                        ip_atual = ip.trim().to_string();
                    }
                }
            }
            if !nome_atual.is_empty() && !ip_atual.is_empty() {
                interfaces.push(InterfaceRede {
                    nome: nome_atual,
                    ip: ip_atual,
                    tipo: tipo_atual,
                    ativa: true,
                });
            }
        }

        InfoRede { interfaces }
    }
    #[cfg(not(windows))]
    {
        InfoRede { interfaces: vec![] }
    }
}

pub fn lista_processos() -> Vec<ProcessoInfo> {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
            .ok();

        let mut processos = Vec::new();
        if let Some(out) = output {
            let texto = decodificar_console(&out.stdout);
            for linha in texto.lines().take(50) {
                let partes: Vec<&str> = linha.split("\",\"").collect();
                if partes.len() >= 5 {
                    let nome = partes[0].trim_matches('"').to_string();
                    let pid = partes[1].trim_matches('"').parse().unwrap_or(0);
                    let mem_str = partes[4].trim_matches('"').replace(',', "").replace(" K", "");
                    let mem_kb: f64 = mem_str.parse().unwrap_or(0.0);
                    processos.push(ProcessoInfo {
                        pid,
                        nome,
                        memoria_mb: (mem_kb / 1024.0 * 10.0).round() / 10.0,
                    });
                }
            }
        }
        processos.sort_by(|a, b| b.memoria_mb.partial_cmp(&a.memoria_mb).unwrap_or(std::cmp::Ordering::Equal));
        processos.truncate(30);
        processos
    }
    #[cfg(not(windows))]
    {
        vec![]
    }
}
