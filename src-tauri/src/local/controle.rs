//! O controle da máquina: o volume, o brilho e a mídia que um dedo alcança na
//! bandeja — e que até aqui o assistente só podia ler, nunca mexer.
//!
//! A casa já media a máquina (`local/sistema.rs`) e já falava com ela por arquivo
//! e por comando. O que faltava é o painel: pedir «baixa o volume para 20» e ver o
//! número mudar de verdade. Cada ato daqui vai pela API do próprio Windows, e não
//! por teclado sintético, e essa escolha é a razão de o módulo existir:
//!
//! `SendInput` com `VK_VOLUME_DOWN` não tem ideia de *quanto* está o volume nem de
//! quem o escuta — a tecla cai no aplicativo em foco, que numa máquina com jogo em
//! tela cheia é o jogo. Um comando de volume que vira input de jogo é pior que
//! nenhum comando. O `IAudioEndpointVolume` do endpoint de renderização é por
//! dispositivo, não por foco, e é absoluto: diz 20 e fica 20, lido de volta na
//! mesma chamada. O brilho é a mesma história com `SetMonitorBrightness`, e a mídia
//! é a mesma história com o SMTC, que controla a sessão de reprodução do sistema
//! sem tocar em janela nenhuma.
//!
//! Todo ato devolve o estado **medido depois** de aplicar, e não o pedido. Entre
//! «falei 20» e «o sistema está em 20» há drivers que recusam, monitores sem DDC/CI
//! e uma sessão de mídia que fechou entre a leitura e o ato — e o cartão não pode
//! contar como feito o que a máquina não fez.
//!
//! A porta é injetada, pelo mesmo motivo de `local/notificar.rs`: `Console` é o
//! traço, `Nativo` é o Windows de verdade, e o teste escreve num poço. Assim a
//! varredura de argumentos, o corte da faixa, a recusa e o cartão são provados sem
//! mudar o volume de quem roda os testes — que é a única coisa nesta casa que um
//! teste de atuação jamais poderia fazer.

use super::vista::{Par, Vista};
use super::{Ferramenta, Saida, campo, inteiro, objeto, obrigatorio, texto};
use crate::idiomas::tr;
use crate::permissions::ToolEffect;
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

/// As ferramentas que este módulo entra no catálogo.
pub const FERRAMENTAS: [&str; 4] = ["ajustar_volume", "ajustar_brilho", "controlar_midia", "travar_tela"];

/// O piso e o teto de uma regulagem percentual. Não há faixa maior: 100 é o
/// máximo do mixer e 0 é o silêncio, e um pedido fora disso é um erro de escrita,
/// não uma intenção.
pub const NIVEL_MINIMO: u8 = 0;
pub const NIVEL_MAXIMO: u8 = 100;

/// O motivo cru de quem falou com o sistema, para a recusa citar a resposta real.
pub type Motivo = String;

/// O volume do endpoint de renderização, como o mixer do sistema o tem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub percentual: u8,
    pub mudo: bool,
}

/// Um monitor e a faixa que ele próprio declara. O mínimo e o máximo vêm do
/// driver — um painel que só aceita 10 a 100 não é regulado por fora dela, e há
/// painéis que falam em 0 a 255, então a faixa é `u32` cru e não um percentual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brilho {
    pub monitor: String,
    pub percentual: u8,
    pub minimo: u32,
    pub maximo: u32,
}

/// A sessão de mídia que o sistema considera ativa, e o estado dela em palavra de
/// máquina — o cartão traduz, o registro agrupa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Midia {
    pub aplicativo: String,
    pub titulo: String,
    pub artista: String,
    pub estado: String,
}

/// Os atos que a sessão de mídia aceita. `Alternar` é o da tecla de play/pause; os
/// demais falam com o player em si, e não com a janela dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ato {
    Estado,
    Reproduzir,
    Pausar,
    Alternar,
    Proximo,
    Anterior,
    Parar,
}

impl Ato {
    /// A palavra de máquina, a mesma que o esquema declara e que o teste confere.
    pub const fn nome(&self) -> &'static str {
        match self {
            Ato::Estado => "estado",
            Ato::Reproduzir => "reproduzir",
            Ato::Pausar => "pausar",
            Ato::Alternar => "alternar",
            Ato::Proximo => "proximo",
            Ato::Anterior => "anterior",
            Ato::Parar => "parar",
        }
    }

    fn todos() -> &'static [Ato] {
        &[
            Ato::Estado,
            Ato::Reproduzir,
            Ato::Pausar,
            Ato::Alternar,
            Ato::Proximo,
            Ato::Anterior,
            Ato::Parar,
        ]
    }

    /// A palavra que a pessoa escreveu, aceita em português e em inglês e sem
    /// acento: o modelo troca de idioma no meio de um pedido, e um «próximo» que
    /// recusasse por causa de um agudo obrigaria a pessoa a repetir.
    pub fn de_palavra(palavra: &str) -> Option<Ato> {
        let limpo: String =
            palavra.trim().chars().map(sem_acento).flat_map(|c| c.to_lowercase()).collect();
        match limpo.as_str() {
            "estado" | "status" | "tocando" | "info" => Some(Ato::Estado),
            "reproduzir" | "tocar" | "play" | "resume" | "continuar" => Some(Ato::Reproduzir),
            "pausar" | "pause" => Some(Ato::Pausar),
            "alternar" | "toggle" | "playpause" | "play pause" => Some(Ato::Alternar),
            "proximo" | "next" | "seguinte" | "pular" => Some(Ato::Proximo),
            "anterior" | "previous" | "prev" | "voltar" => Some(Ato::Anterior),
            "parar" | "stop" | "interromper" => Some(Ato::Parar),
            _ => None,
        }
    }
}

/// A letra sem o diacrítico, para comparar palavra de ato. O português tem cinco
/// vogais acentuadas e mais o cedilha, e nenhuma delas muda o que foi pedido — o
/// `ç` de «retroceder» nem é letra do ato, é acento da frase. A tabela é a da casa
/// (`ai/memoria.rs`), que já cobre também as vogais de outras línguas: uma só
/// forma de dizer «estas duas palavras são a mesma».
fn sem_acento(letra: char) -> char {
    crate::ai::memoria::sem_acento(letra)
}

/// Quem fala com a máquina. Os erros saem como `String` e não como `anyhow::Error`
/// pelo mesmo motivo do `Canal` de `notificar.rs`: quem implementa é o Windows, e o
/// que ele devolve é texto cru — a recusa que a pessoa lê cita isso, não um «falhou».
pub trait Console {
    /// O volume medido agora, sem tocar em nada.
    fn volume(&self) -> std::result::Result<Volume, Motivo>;
    /// Aplica o que foi pedido (`None` é não mexer naquilo) e devolve o estado lido
    /// depois da escrita.
    fn ajustar_volume(
        &self,
        percentual: Option<u8>,
        mudo: Option<bool>,
    ) -> std::result::Result<Volume, Motivo>;
    /// Um monitor por linha, na ordem em que o sistema os enumera.
    fn brilho(&self) -> std::result::Result<Vec<Brilho>, Motivo>;
    /// Regulagem percentual da faixa do próprio monitor. `monitor` é o nome que
    /// `brilho` devolveu; `None` é o primário, que é o de quem está olhando. O vetor
    /// devolvido começa pelo painel que este pedido alterou, e os outros vêm atrás
    /// como contexto — é assim que o cartão pode mostrar a máquina inteira e ainda
    /// assim dizer qual deles ele mudou.
    fn ajustar_brilho(
        &self,
        percentual: u8,
        monitor: Option<&str>,
    ) -> std::result::Result<Vec<Brilho>, Motivo>;
    /// A sessão atual, com ou sem pedido de ato.
    fn midia(&self) -> std::result::Result<Midia, Motivo>;
    fn ato_midia(&self, ato: Ato) -> std::result::Result<Midia, Motivo>;
    /// A máquina na tela de bloqueio. Reversível só pela senha do dono, e é por
    /// isso que ela é a única ferramenta daqui que um turno autônomo pode fechar
    /// a própria conversa: depois de travar, ninguém mais manda nela.
    fn travar(&self) -> std::result::Result<(), Motivo>;
}

/// O Windows de verdade: `Console` é implementado por ele em `mod nativo`, e fora
/// do Windows pelo impl que recusa no fim deste arquivo.
pub struct Nativo;

// ---------------------------------------------------------------------------
// Argumentos
// ---------------------------------------------------------------------------

/// O percentual pedido, conferido na faixa. A recusa nomeia o campo e a faixa: um
/// `nivel: 120` cortado para 100 em silêncio seria o assistente decidindo que a
/// pessoa quis dizer outra coisa. E um `nivel: "muito alto"` também recusa, em vez de
/// virar ausência — que, nas portas onde o nível é opcional, responderia «qual está
/// agora» a um pedido de escrita.
fn nivel(args: &Map<String, Value>, chave: &str, obrigatorio_nivel: bool) -> Result<Option<u8>> {
    let Some(dito) = args.get(chave) else {
        if obrigatorio_nivel {
            return Err(anyhow::anyhow!(tr("erros.argumentoFaltando", &[("nome", chave)])));
        }
        return Ok(None);
    };
    let Some(pedido) = inteiro(args, chave) else {
        bail!(tr(
            "erros.controleNumeroInvalido",
            &[("nome", chave), ("valor", &dito.to_string())]
        ));
    };
    // `usize` não tem negativo, e o piso da faixa é 0: o que existe de verificação
    // aqui é o teto, e o motivo de o piso não aparecer é este, não um esquecimento.
    if pedido > NIVEL_MAXIMO as usize {
        bail!(tr(
            "erros.controleForaFaixa",
            &[
                ("nome", chave),
                ("min", &NIVEL_MINIMO.to_string()),
                ("max", &NIVEL_MAXIMO.to_string()),
                ("valor", &pedido.to_string()),
            ]
        ));
    }
    Ok(Some(pedido as u8))
}

/// Um booleano que pode não ter sido dito — e um que foi dito torto recusa, em vez
/// de virar ausência. O `booleano` da casa devolve o padrão quando a chave falta, e
/// aqui a ausência é justamente a informação: «mudo» sem valor não é «não mexa no
/// mudo», é um pedido mal escrito, e respondê-lo lendo o volume seria o assistente
/// escolhendo o que a pessoa quis dizer.
fn opcional_booleano(args: &Map<String, Value>, chave: &str) -> Result<Option<bool>> {
    let Some(valor) = args.get(chave) else {
        return Ok(None);
    };
    let dito = match valor {
        Value::Bool(b) => Some(*b),
        Value::String(s) => {
            let s = s.trim().to_lowercase();
            if matches!(s.as_str(), "true" | "sim" | "1" | "ligado" | "on") {
                Some(true)
            } else if matches!(s.as_str(), "false" | "nao" | "não" | "0" | "desligado" | "off") {
                Some(false)
            } else {
                None
            }
        }
        Value::Number(n) => n.as_u64().map(|v| v != 0),
        _ => None,
    };
    dito.map(Some).ok_or_else(|| {
        anyhow::anyhow!(tr(
            "erros.controleBooleano",
            &[("nome", chave), ("valor", &valor.to_string())]
        ))
    })
}

/// As linhas do cartão, sempre rotuladas: um número solto na tela não diz se é o
/// volume, o brilho ou o ano.
fn linha_percentual(rotulo: &str, percentual: u8) -> Par {
    Par::medida(rotulo, percentual as f64, "%")
}

fn cartao(linhas: Vec<Par>) -> Vista {
    Vista::Sistema { linhas }
}

// ---------------------------------------------------------------------------
// Conversões de escala
// ---------------------------------------------------------------------------

/// A escala do mixer (0,0 a 1,0) em percentual inteiro. O arredondamento é
/// declarado e não truncado: 0,995 lido como 99 faria o assistente jurar que
/// baixou um ponto que não baixou. Um `NaN` de driver sem mixer vira 0, que é o
/// único número que não acusa um volume que a máquina não tem.
pub fn percentual_da_escala(escala: f32) -> u8 {
    if !escala.is_finite() {
        return 0;
    }
    (f64::from(escala) * 100.0).round().clamp(0.0, 100.0) as u8
}

/// O percentual pedido na escala que o `IAudioEndpointVolume` escreve.
pub fn escala_do_percentual(percentual: u8) -> f32 {
    percentual as f32 / 100.0
}

/// O nível bruto do driver (a faixa que ele declarou) em percentual da própria
/// faixa. `maximo <= minimo` é um painel que não regula — e devolver 0 para ele é
/// honesto, porque não há posição nenhuma dentro de uma faixa de um ponto só.
pub fn percentual_bruto(atual: u32, minimo: u32, maximo: u32) -> u8 {
    if maximo <= minimo {
        return 0;
    }
    let dentro = atual.saturating_sub(minimo).min(maximo - minimo);
    ((dentro as f64 * 100.0) / (maximo - minimo) as f64).round().clamp(0.0, 100.0) as u8
}

/// O percentual pedido no nível bruto que o driver aceita, dentro da faixa dele.
pub fn bruto_percentual(percentual: u8, minimo: u32, maximo: u32) -> u32 {
    if maximo <= minimo {
        return minimo;
    }
    let amplitude = maximo - minimo;
    minimo + ((percentual as f64 * amplitude as f64) / 100.0).round() as u32
}

// ---------------------------------------------------------------------------
// As portas, com o canal dito
// ---------------------------------------------------------------------------

/// O volume é a única ferramenta que pode ser só leitura sem argumento: «qual está
/// o volume?» é uma pergunta, e a resposta é o número medido.
pub fn volume_pelo(canal: &dyn Console, args: &Map<String, Value>) -> Result<Saida> {
    let percentual = nivel(args, "nivel", false)?;
    let mudo = opcional_booleano(args, "mudo")?;
    let estado = if percentual.is_none() && mudo.is_none() {
        canal.volume().map_err(motivo)?
    } else {
        canal.ajustar_volume(percentual, mudo).map_err(motivo)?
    };
    let mudo = tr(if estado.mudo { "controle.mudoLigado" } else { "controle.mudoDesligado" }, &[]);
    let linhas = vec![
        linha_percentual(&tr("controle.volume", &[]), estado.percentual),
        Par::texto(tr("controle.mudo", &[]), mudo.clone()),
    ];
    Ok(Saida::nova(
        tr(
            "controle.volumeTexto",
            &[("percentual", &estado.percentual.to_string()), ("mudo", &mudo)],
        ),
        cartao(linhas),
    ))
}

pub fn brilho_pelo(canal: &dyn Console, args: &Map<String, Value>) -> Result<Saida> {
    let percentual = nivel(args, "nivel", true)?.expect("obrigatório conferido acima");
    let alvo = texto(args, "monitor");
    let monitores = canal
        .ajustar_brilho(percentual, alvo.as_deref())
        .map_err(motivo)?;
    if monitores.is_empty() {
        bail!("{}", tr("erros.controleSemMonitor", &[]));
    }
    let linhas = monitores
        .iter()
        .map(|b| linha_percentual(&format!("{} {}", tr("controle.brilho", &[]), b.monitor), b.percentual))
        .collect();
    let primeiro = &monitores[0];
    Ok(Saida::nova(
        tr(
            "controle.brilhoTexto",
            &[
                ("monitor", &primeiro.monitor),
                ("percentual", &primeiro.percentual.to_string()),
                ("monitores", &monitores.len().to_string()),
            ],
        ),
        cartao(linhas),
    ))
}

pub fn midia_pelo(canal: &dyn Console, args: &Map<String, Value>) -> Result<Saida> {
    let pedido = obrigatorio(args, "ato")?;
    let Some(ato) = Ato::de_palavra(&pedido) else {
        let lista = Ato::todos().iter().map(|a| a.nome()).collect::<Vec<_>>().join(", ");
        bail!(tr("erros.controleAtoInvalido", &[("nome", &pedido), ("lista", &lista)]));
    };
    let estado = if ato == Ato::Estado {
        canal.midia()
    } else {
        canal.ato_midia(ato)
    }
    .map_err(motivo)?;
    // A ordem é a de quem lê: primeiro o player, depois o que ele toca. E uma linha
    // em branco não entra no cartão — um player sem metadado é comum, e o campo vazio
    // na tela parece um dado que se perdeu no caminho.
    let mut linhas = Vec::new();
    for (chave, valor) in [
        ("controle.midiaApp", &estado.aplicativo),
        ("controle.midiaTitulo", &estado.titulo),
        ("controle.midiaArtista", &estado.artista),
        ("controle.midiaEstado", &estado.estado),
    ] {
        if !valor.trim().is_empty() {
            linhas.push(Par::texto(tr(chave, &[]), valor.clone()));
        }
    }
    // No texto do modelo, porém, o vazio é informação, e as três palavras abaixo são
    // justamente a diferença entre «o player não sabe» e «a ferramenta não olhou».
    let dito = |cru: &str, vazio: &str| {
        if cru.trim().is_empty() { tr(vazio, &[]) } else { cru.to_string() }
    };
    Ok(Saida::nova(
        tr(
            "controle.midiaTexto",
            &[
                ("ato", ato.nome()),
                ("estado", &estado.estado),
                ("titulo", &dito(&estado.titulo, "controle.semTitulo")),
                ("artista", &dito(&estado.artista, "controle.semArtista")),
                ("aplicativo", &dito(&estado.aplicativo, "controle.semApp")),
            ],
        ),
        cartao(linhas),
    ))
}

pub fn travar_pelo(canal: &dyn Console) -> Result<Saida> {
    canal.travar().map_err(motivo)?;
    // A linha do cartão é um estado medido e não a frase repetida: «Tela / bloqueada»
    // é o que a outra ponta do par diz, e o texto vai no topo do card.
    Ok(Saida::nova(
        tr("controle.travada", &[]),
        cartao(vec![Par::texto(tr("controle.tela", &[]), tr("controle.bloqueada", &[]))]),
    ))
}

/// Um `anyhow::Error` a partir do motivo cru, pela mesma política das outras
/// recusas: o motivo entra na frase, nunca no lugar dela.
fn motivo(motivo: Motivo) -> anyhow::Error {
    anyhow::anyhow!(tr("erros.controleFalhou", &[("motivo", &motivo)]))
}

// ---------------------------------------------------------------------------
// O catálogo e o despacho
// ---------------------------------------------------------------------------

pub fn ferramentas() -> Vec<Ferramenta> {
    use ToolEffect::{Destructive, Mutating};
    vec![
        // Volume e brilho entram como `Mutating`, e não `ReadOnly`, mesmo quando a
        // chamada só pergunta: a mesma porta escreve, e o gate decide por porta, não
        // por argumento. `Rede` não são: nenhum byte sai da máquina.
        ferramenta_de(
            "ajustar_volume",
            "ajustarVolume",
            Mutating,
            json!({
                "nivel": campo("integer", "nivel"),
                "mudo": campo("boolean", "mudo"),
            }),
            &[],
        ),
        ferramenta_de(
            "ajustar_brilho",
            "ajustarBrilho",
            Mutating,
            json!({
                "nivel": campo("integer", "nivel"),
                "monitor": campo("string", "monitor"),
            }),
            &["nivel"],
        ),
        ferramenta_de(
            "controlar_midia",
            "controlarMidia",
            Mutating,
            json!({ "ato": campo("string", "ato") }),
            &["ato"],
        ),
        // Travar é `Destructive`, e não `Mutating`, por um motivo que não é o dado:
        // ela não apaga nada, mas fecha a sessão de quem mandou. Numa máquina com
        // transmissão no ar, o `LockWorkStation` derruba a cena inteira, e o turno
        // autônomo que a executou não tem como se corrigir — ele está do outro lado
        // da tela bloqueada. É a única daqui que pede aprovação em todo modo que não
        // seja o de acesso total.
        ferramenta_de("travar_tela", "travarTela", Destructive, json!({}), &[]),
    ]
}

fn ferramenta_de(
    nome: &'static str,
    chave: &str,
    efeito: ToolEffect,
    propriedades: Value,
    obrigatorios: &[&str],
) -> Ferramenta {
    super::ferramenta(nome, chave, efeito, objeto(propriedades, obrigatorios))
}

/// O despacho das quatro, pela mesma porta de `local::executar`.
///
/// O `Console` entra como argumento e não como singleton escondido: `executar` é a
/// única chamada que conhece o Windows de verdade, e todo teste deste arquivo passa
/// um poço. Sem essa forma, provar que o cartão diz o número certo exigiria mudar o
/// volume da máquina de quem roda a suíte.
pub fn executar(nome: &str, args: &Map<String, Value>) -> Result<Saida> {
    executar_pelo(&Nativo, nome, args)
}

pub fn executar_pelo(canal: &dyn Console, nome: &str, args: &Map<String, Value>) -> Result<Saida> {
    match nome {
        "ajustar_volume" => volume_pelo(canal, args),
        "ajustar_brilho" => brilho_pelo(canal, args),
        "controlar_midia" => midia_pelo(canal, args),
        "travar_tela" => travar_pelo(canal),
        outra => unreachable!("{outra} não é ferramenta de controle"),
    }
}

// ---------------------------------------------------------------------------
// O Windows
// ---------------------------------------------------------------------------

/// O `CLSID_MMDeviceEnumerator`. O crate `windows` 0.62 gera a interface e o IID
/// dela (a constante `MMDeviceEnumerator` dele é o IID, não a classe), mas não gera
/// o coclass — e é pelo CLSID que `CoCreateInstance` constrói o enumerador. O valor
/// é o do SDK, e todo o resto do caminho é API tipada do próprio crate.
#[cfg(windows)]
pub const CLSID_MM_DEVICE_ENUMERATOR: windows::core::GUID =
    windows::core::GUID::from_u128(0xbcfa0c95_2c3d_4233_adcc_1e46a4dbec8b);

#[cfg(windows)]
mod nativo {
    use super::{
        bruto_percentual, escala_do_percentual, percentual_bruto, percentual_da_escala, Ato, Brilho,
        Console, Midia, Motivo, Volume, CLSID_MM_DEVICE_ENUMERATOR,
    };
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::BOOL;
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HMONITOR, HDC, MONITORINFOEXW,
    };
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows_future::{AsyncOperationCompletedHandler, IAsyncOperation};

    /// O teto de espera de uma chamada WinRT. Cinco segundos é o que um player com
    /// a fila travada leva para dizer «não» em vez de pendurar o turno inteiro — a
    /// operação assíncrona do SMTC não tem prazo próprio.
    const PRAZO_MIDIA: Duration = Duration::from_secs(5);

    /// A flag de monitor primário em `MONITORINFO::dwFlags`.
    const MONITOR_PRIMARIO: u32 = 1;

    /// O COM do fio, desfeito na saída. As duas famílias daqui — o endpoint de
    /// áudio e o SMTC — são COM, e um `CoInitializeEx` sem par deixa o apartment
    /// preso no fio que chamou; num aplicativo com fila de tarefas, isso é um vazamento
    /// por chamada.
    ///
    /// O apartment é o `MULTITHREADED`: quem chama é um fio de trabalho sem laço de
    /// mensagens, e um STA aqui seria um apartment que bloqueia a própria conclusão.
    /// `RPC_E_CHANGED_MODE` não é falha — o fio já está inicializado em outro modo
    /// (o principal do Tauri é STA), e o que não abrimos nós não desligamos.
    struct Apartamento {
        desliga: bool,
    }

    impl Apartamento {
        fn abrir() -> Self {
            let abriu = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().is_ok();
            Self { desliga: abriu }
        }
    }

    impl Drop for Apartamento {
        fn drop(&mut self) {
            if self.desliga {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// O motivo cru que o teste cita na recusa: a API nomeada e a resposta dela,
    /// nunca um «falhou» solto.
    fn motivo_de(onde: &str, erro: &windows::core::Error) -> Motivo {
        format!("{onde}: {erro}")
    }

    // -- volume --------------------------------------------------------------

    /// Abre o mixer do endpoint de renderização padrão — exatamente a coluna que a
    /// bandeja move. A leitura e a escrita passam todas por aqui, e a inicialização
    /// de COM vive no escopo da chamada: o `IAudioEndpointVolume` não pode sobreviver
    /// ao `CoUninitialize` que o criou.
    fn mixer<R>(fazer: impl FnOnce(&IAudioEndpointVolume) -> std::result::Result<R, Motivo>) -> std::result::Result<R, Motivo> {
        let _apartamento = Apartamento::abrir();
        let enumerador: IMMDeviceEnumerator = unsafe {
            CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|e| motivo_de("CoCreateInstance(MMDeviceEnumerator)", &e))?;
        let dispositivo = unsafe { enumerador.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|e| motivo_de("GetDefaultAudioEndpoint", &e))?;
        let volume: IAudioEndpointVolume = unsafe { dispositivo.Activate(CLSCTX_INPROC_SERVER, None) }
            .map_err(|e| motivo_de("Activate(IAudioEndpointVolume)", &e))?;
        fazer(&volume)
    }

    /// O estado lido do mixer, depois de qualquer escrita.
    fn ler_mixer(volume: &IAudioEndpointVolume) -> std::result::Result<Volume, Motivo> {
        let escala = unsafe { volume.GetMasterVolumeLevelScalar() }
            .map_err(|e| motivo_de("GetMasterVolumeLevelScalar", &e))?;
        let mudo = unsafe { volume.GetMute() }
            .map_err(|e| motivo_de("GetMute", &e))?
            .as_bool();
        Ok(Volume { percentual: percentual_da_escala(escala), mudo })
    }

    // -- brilho --------------------------------------------------------------

    /// A largura fixa de uma string larga do Windows em texto: o nome do dispositivo
    /// e a descrição do painel vêm em buffers de 32 e 128 `u16` onde só a frente é
    /// preenchida — o resto é lixo que não é nome.
    fn texto_largo(buffer: &[u16]) -> String {
        let fim = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..fim])
    }

    /// O nome que a pessoa tem condições de dizer: a descrição física do painel
    /// quando ele há («Generic PnP Monitor»), e o `\\.\DISPLAY2` como o que sobra.
    fn nome_do_monitor(hmonitor: HMONITOR) -> String {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = core::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` vive nesta pilha, e o `cbSize` declarado é o do
        // MONITORINFOEXW inteiro — a API escreve só o prefixo MONITORINFO, que é o
        // campo zero da struct maior, e enche `szDevice` porque foi avisada do tamanho.
        let obteve = unsafe { GetMonitorInfoW(hmonitor, core::ptr::addr_of_mut!(info.monitorInfo)) };
        if obteve.as_bool() {
            texto_largo(&info.szDevice)
        } else {
            String::new()
        }
    }

    /// Se este monitor tem área de trabalho — o critério de «o de quem está olhando»
    /// quando o pedido não nomeou painel.
    fn eh_primario(hmonitor: HMONITOR) -> bool {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = core::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: como em `nome_do_monitor`.
        let obteve = unsafe { GetMonitorInfoW(hmonitor, core::ptr::addr_of_mut!(info.monitorInfo)) };
        obteve.as_bool() && (info.monitorInfo.dwFlags & MONITOR_PRIMARIO) != 0
    }

    /// Os monitores lógicos da área de trabalho, na ordem em que o sistema os acha.
    fn monitores() -> Vec<HMONITOR> {
        let mut lista: Vec<HMONITOR> = Vec::new();
        // SAFETY: o ponteiro vivido no `LPARAM` é o do vetor desta pilha, e ele não
        // é movido enquanto o laço de enumeração segura a referência — o `Vec` só
        // cresce por dentro, e o callback escreve pelo mesmo ponteiro.
        unsafe {
            let obteve = EnumDisplayMonitors(
                None,
                None,
                Some(ajuntar),
                LPARAM(core::ptr::addr_of_mut!(lista) as isize),
            );
            // O callback abaixo devolve TRUE sempre, então um FALSE aqui só pode ser a
            // própria API dizendo que a enumeração parou no meio. Uma lista cortada não
            // é uma resposta menor: seria um censo errado de painéis, com um monitor
            // escondido do pedido. Devolve-se vazia para o chamador recusar.
            if !obteve.as_bool() {
                lista.clear();
            }
        }
        lista
    }

    /// SAFETY: chamado só por `EnumDisplayMonitors`, com o `LPARAM` que ela recebeu
    /// de `monitores()` — um `*mut Vec<HMONITOR>` vivo.
    unsafe extern "system" fn ajuntar(
        hmonitor: HMONITOR,
        _cdc: HDC,
        _retangulo: *mut RECT,
        dados: LPARAM,
    ) -> BOOL {
        let lista = unsafe { &mut *(dados.0 as *mut Vec<HMONITOR>) };
        lista.push(hmonitor);
        true.into()
    }

    /// Os handles físicos de um monitor lógico, com a descrição do painel. A cota é
    /// o `Vec` que os segura vivos: um `PHYSICAL_MONITOR` é um handle do processo, e
    /// soltar o `Vec` sem o `DestroyPhysicalMonitors` vaza um driver por leitura.
    struct Fisicos {
        itens: Vec<PHYSICAL_MONITOR>,
    }

    impl Fisicos {
        fn abrir(hmonitor: HMONITOR) -> std::result::Result<Option<Self>, Motivo> {
            let mut quantidade = 0u32;
            // SAFETY: um u32 vivo desta pilha.
            if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut quantidade) }.is_err() {
                // Sem canal físico: projetor, display virtual, headless. Não é uma
                // recusa do pedido — é um painel que não fala DDC/CI.
                return Ok(None);
            }
            if quantidade == 0 {
                return Ok(None);
            }
            let mut itens = vec![PHYSICAL_MONITOR::default(); quantidade as usize];
            // SAFETY: o corte tem exatamente `quantidade` elementos, que é o número a
            // API prometeu preencher.
            unsafe { GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut itens) }
                .map_err(|e| motivo_de("GetPhysicalMonitorsFromHMONITOR", &e))?;
            Ok(Some(Self { itens }))
        }

        fn primeiro(&self) -> Option<&PHYSICAL_MONITOR> {
            self.itens.first()
        }
    }

    impl Drop for Fisicos {
        fn drop(&mut self) {
            // SAFETY: devolve os handles que a própria API alocou no vetor.
            let _ = unsafe { DestroyPhysicalMonitors(&self.itens) };
        }
    }

    /// (mínimo, atual, máximo) como o painel os declara. `minimo`/`maximo` podem ser
    /// iguais num painel que só tem liga/desliga — a conversão trata isso.
    fn ler_painel(handle: HANDLE) -> std::result::Result<(u32, u32, u32), Motivo> {
        let (mut minimo, mut atual, mut maximo) = (0u32, 0u32, 0u32);
        // SAFETY: três u32 vivos desta pilha.
        if unsafe { GetMonitorBrightness(handle, &mut minimo, &mut atual, &mut maximo) } == 0 {
            return Err("GetMonitorBrightness recusou (o painel não expõe brilho por DDC/CI)".to_string());
        }
        Ok((minimo, atual, maximo))
    }

    /// O brilho de um monitor lógico, lido e — com `pedido` — escrito pelo canal
    /// físico dele. `Ok(None)` é o painel mudo; o valor devolvido é o relido depois
    /// da escrita, não o pedido.
    fn regular(
        hmonitor: HMONITOR,
        nome: String,
        pedido: Option<u8>,
    ) -> std::result::Result<Option<Brilho>, Motivo> {
        let Some(painel) = Fisicos::abrir(hmonitor)? else {
            return Ok(None);
        };
        let Some(fisico) = painel.primeiro() else {
            return Ok(None);
        };
        let (minimo, atual, maximo) = ler_painel(fisico.hPhysicalMonitor)?;
        let escolhido = match pedido {
            None => atual,
            Some(pedido) => {
                let bruto = bruto_percentual(pedido, minimo, maximo);
                // SAFETY: um handle que a API acabou de nos dar, no escopo do `painel`.
                if unsafe { SetMonitorBrightness(fisico.hPhysicalMonitor, bruto) } == 0 {
                    return Err(format!(
                        "SetMonitorBrightness recusou o nível {bruto} (faixa {minimo}–{maximo})"
                    ));
                }
                // Relido: um painel aceita a chamada e se ajusta a outro ponto da
                // faixa própria, e o cartão não pode jurar o número que ele não tem.
                ler_painel(fisico.hPhysicalMonitor)?.1
            }
        };
        Ok(Some(Brilho {
            monitor: nome,
            percentual: percentual_bruto(escolhido, minimo, maximo),
            minimo,
            maximo,
        }))
    }

    // -- mídia ---------------------------------------------------------------

    /// A espera de uma operação WinRT no fio de quem chamou — o mesmo recipe de
    /// `local/tela.rs`: o handler de conclusão acorda um canal e `GetResults` lê o
    /// valor depois. Sem executor, sem runtime de janela no meio.
    fn esperar<T>(operacao: IAsyncOperation<T>, onde: &str) -> std::result::Result<T, Motivo>
    where
        T: windows::core::RuntimeType + 'static,
    {
        let (transmissor, receptor) = mpsc::channel::<()>();
        let handler = AsyncOperationCompletedHandler::new(move |_, _| {
            let _ = transmissor.send(());
            Ok(())
        });
        operacao
            .SetCompleted(&handler)
            .map_err(|e| motivo_de(onde, &e))?;
        if receptor.recv_timeout(PRAZO_MIDIA).is_err() {
            return Err(format!(
                "{onde} não respondeu em {}s (o player não está ouvindo o SMTC)",
                PRAZO_MIDIA.as_secs()
            ));
        }
        operacao.GetResults().map_err(|e| motivo_de(onde, &e))
    }

    /// A sessão de mídia que o sistema considera ativa agora. Err quando não há
    /// nenhuma — e isso é uma resposta, não um defeito do assistente.
    fn sessao() -> std::result::Result<GlobalSystemMediaTransportControlsSession, Motivo> {
        let _apartamento = Apartamento::abrir();
        let gerente = esperar(
            GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .map_err(|e| motivo_de("RequestAsync", &e))?,
            "RequestAsync",
        )?;
        gerente
            .GetCurrentSession()
            .map_err(|_| "não há nenhuma sessão de mídia ativa no sistema".to_string())
    }

    /// A palavra de estado que vai no cartão. Vem do `PlaybackStatus` do sistema, e
    /// não de inferência: «parado» e «fechado» são coisas diferentes para quem ouve.
    fn palavra_de_estado(estado: GlobalSystemMediaTransportControlsSessionPlaybackStatus) -> String {
        let nome = if estado == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
            "tocando"
        } else if estado == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused {
            "pausada"
        } else if estado == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped {
            "parada"
        } else if estado == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Changing {
            "mudando"
        } else if estado == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened {
            "aberta"
        } else {
            "fechada"
        };
        nome.to_string()
    }

    /// A sessão como ela é, lida depois de qualquer ato.
    fn estado_da_sessao(sessao: &GlobalSystemMediaTransportControlsSession) -> std::result::Result<Midia, Motivo> {
        let aplicativo = sessao
            .SourceAppUserModelId()
            .map(|id| id.to_string())
            .unwrap_or_default();
        let operacao = sessao
            .TryGetMediaPropertiesAsync()
            .map_err(|e| motivo_de("TryGetMediaPropertiesAsync", &e))?;
        let propiedades = esperar(operacao, "TryGetMediaPropertiesAsync")?;
        let titulo = propiedades.Title().map(|t| t.to_string()).unwrap_or_default();
        // Artista tem duas casas no SMTC: o da faixa e o do álbum. Um player preenche
        // só uma, e a que falta não é um dado perdido — é o que o player não sabe.
        let artista = {
            let da_faixa = propiedades.Artist().map(|a| a.to_string()).unwrap_or_default();
            if !da_faixa.trim().is_empty() {
                da_faixa
            } else {
                propiedades.AlbumArtist().map(|a| a.to_string()).unwrap_or_default()
            }
        };
        let info = sessao
            .GetPlaybackInfo()
            .map_err(|e| motivo_de("GetPlaybackInfo", &e))?;
        let estado = info
            .PlaybackStatus()
            .map_err(|e| motivo_de("PlaybackStatus", &e))?;
        Ok(Midia { aplicativo, titulo, artista, estado: palavra_de_estado(estado) })
    }

    /// Manda um ato à sessão e espera a resposta do player. `false` é o SMTC dizendo
    /// que aquele controle não está habilitado — o player pode tocar, mas não aceita
    /// «pular», e o cartão tem que dizer isso em vez de anunciar o pulo.
    fn controlar(
        nome: &str,
        operacao: windows::core::Result<IAsyncOperation<bool>>,
    ) -> std::result::Result<(), Motivo> {
        let aceitou = esperar(operacao.map_err(|e| motivo_de(nome, &e))?, nome)?;
        if !aceitou {
            return Err(format!("{nome}: o player não tem esse controle habilitado"));
        }
        Ok(())
    }

    impl Console for super::Nativo {
        fn volume(&self) -> std::result::Result<Volume, Motivo> {
            mixer(ler_mixer)
        }

        fn ajustar_volume(
            &self,
            percentual: Option<u8>,
            mudo: Option<bool>,
        ) -> std::result::Result<Volume, Motivo> {
            mixer(|volume| {
                if let Some(mudo) = mudo {
                    // SAFETY: `None` é o GUID de contexto de evento permitido pela
                    // API — não há evento de UI para correlacionar aqui.
                    unsafe { volume.SetMute(mudo.into(), core::ptr::null()) }
                        .map_err(|e| motivo_de("SetMute", &e))?;
                }
                if let Some(percentual) = percentual {
                    unsafe {
                        volume.SetMasterVolumeLevelScalar(
                            escala_do_percentual(percentual),
                            core::ptr::null(),
                        )
                    }
                    .map_err(|e| motivo_de("SetMasterVolumeLevelScalar", &e))?;
                }
                ler_mixer(volume)
            })
        }

        fn brilho(&self) -> std::result::Result<Vec<Brilho>, Motivo> {
            let mut saida = Vec::new();
            let mut ultimo_motivo = String::new();
            for hmonitor in monitores() {
                let nome = nome_do_monitor(hmonitor);
                match regular(hmonitor, nome, None) {
                    Ok(Some(brilho)) => saida.push(brilho),
                    Ok(None) => {}
                    Err(motivo) => ultimo_motivo = motivo,
                }
            }
            if saida.is_empty() {
                return Err(if ultimo_motivo.is_empty() {
                    "nenhum monitor responde ao DDC/CI — o brilho não é regulável por software nesta máquina".to_string()
                } else {
                    format!("nenhum monitor tem brilho regulável: {ultimo_motivo}")
                });
            }
            Ok(saida)
        }

        fn ajustar_brilho(
            &self,
            percentual: u8,
            monitor: Option<&str>,
        ) -> std::result::Result<Vec<Brilho>, Motivo> {
            let alvos = monitores();
            if alvos.is_empty() {
                return Err("não há monitor na área de trabalho para regular".to_string());
            }
            // O nome dito é comparado sem caixa e como substring: quem lê o cartão vê
            // «DISPLAY2» e escreve «2» ou «display2», e as três vezes são o mesmo painel.
            let alvo_dito = monitor.map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty());
            let escolhido = match &alvo_dito {
                None => alvos
                    .iter()
                    .copied()
                    .find(|h| eh_primario(*h))
                    .unwrap_or(alvos[0]),
                Some(dito) => {
                    let Some(h) = alvos
                        .iter()
                        .copied()
                        .find(|h| nome_do_monitor(*h).to_lowercase().contains(dito))
                    else {
                        let nomes = alvos
                            .iter()
                            .map(|h| nome_do_monitor(*h))
                            .filter(|n| !n.is_empty())
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(format!(
                            "não há monitor chamado «{dito}»; a máquina tem: {}",
                            if nomes.is_empty() { "nenhum nome lido".to_string() } else { nomes }
                        ));
                    };
                    h
                }
            };
            let nome = nome_do_monitor(escolhido);
            let alterado = regular(escolhido, nome.clone(), Some(percentual))?
                .ok_or_else(|| format!("«{nome}» não tem brilho regulável por DDC/CI"))?;
            // Os outros painéis vêm depois, como contexto: o cartão mostra a máquina
            // inteira, e o [0] é justamente o que este pedido mudou.
            let mut saida = vec![alterado];
            for hmonitor in alvos.iter().copied().filter(|h| *h != escolhido) {
                if let Ok(Some(outro)) = regular(hmonitor, nome_do_monitor(hmonitor), None) {
                    saida.push(outro);
                }
            }
            Ok(saida)
        }

        fn midia(&self) -> std::result::Result<Midia, Motivo> {
            estado_da_sessao(&sessao()?)
        }

        fn ato_midia(&self, ato: Ato) -> std::result::Result<Midia, Motivo> {
            let sessao = sessao()?;
            match ato {
                Ato::Estado => return estado_da_sessao(&sessao),
                Ato::Reproduzir => controlar("TryPlayAsync", sessao.TryPlayAsync())?,
                Ato::Pausar => controlar("TryPauseAsync", sessao.TryPauseAsync())?,
                Ato::Alternar => {
                    // Não há «toggle» no SMTC: o que alterna é a leitura do estado de
                    // agora, e é ela que decide o ato — a tecla de play/pause do
                    // teclado faz a mesma coisa pelo mesmo caminho.
                    let tocando = sessao
                        .GetPlaybackInfo()
                        .and_then(|i| i.PlaybackStatus())
                        .map(|e| e == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                        .unwrap_or(false);
                    if tocando {
                        controlar("TryPauseAsync", sessao.TryPauseAsync())?;
                    } else {
                        controlar("TryPlayAsync", sessao.TryPlayAsync())?;
                    }
                }
                Ato::Proximo => controlar("TrySkipNextAsync", sessao.TrySkipNextAsync())?,
                Ato::Anterior => {
                    controlar("TrySkipPreviousAsync", sessao.TrySkipPreviousAsync())?
                }
                Ato::Parar => controlar("TryStopAsync", sessao.TryStopAsync())?,
            }
            estado_da_sessao(&sessao)
        }

        fn travar(&self) -> std::result::Result<(), Motivo> {
            // SAFETY: uma chamada de API, sem ponteiro em jogo.
            unsafe { LockWorkStation() }.map_err(|e| motivo_de("LockWorkStation", &e))
        }
    }
}

/// Fora do Windows não há mixer de endpoint, DDC/CI nem SMTC, e a recusa diz isto
/// em vez de fingir que regulou.
#[cfg(not(windows))]
impl Console for Nativo {
    fn volume(&self) -> std::result::Result<Volume, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn ajustar_volume(&self, _: Option<u8>, _: Option<bool>) -> std::result::Result<Volume, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn brilho(&self) -> std::result::Result<Vec<Brilho>, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn ajustar_brilho(&self, _: u8, _: Option<&str>) -> std::result::Result<Vec<Brilho>, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn midia(&self) -> std::result::Result<Midia, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn ato_midia(&self, _: Ato) -> std::result::Result<Midia, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
    fn travar(&self) -> std::result::Result<(), Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
}

#[cfg(not(windows))]
const SEM_PLATAFORMA: &str = "este sistema não tem os controles de áudio, brilho e mídia do Windows";

#[cfg(test)]
mod testes {
    use super::*;
    use std::cell::RefCell;

    const DISPLAY1: &str = "\\\\.\\DISPLAY1";
    const DISPLAY2: &str = "\\\\.\\DISPLAY2";

    /// O console de teste. Anota cada chamada e devolve o estado que o teste elegeu —
    /// inclusive um estado que não é o pedido, que é a única forma de provar que o
    /// cartão mostra a máquina em vez da intenção de quem escreveu.
    struct Poco {
        volume: RefCell<Volume>,
        brilho: RefCell<Vec<Brilho>>,
        midia: RefCell<Midia>,
        pedidos: RefCell<Vec<String>>,
        /// O tanto que o painel pousa abaixo do que foi pedido. Um driver que aceita a
        /// chamada e entrega outro número é o caso que o cartão tem de denunciar.
        desvio: i8,
        recusa: RefCell<Option<&'static str>>,
    }

    impl Poco {
        fn novo() -> Self {
            Self {
                volume: RefCell::new(Volume { percentual: 50, mudo: false }),
                brilho: RefCell::new(vec![
                    Brilho { monitor: DISPLAY1.into(), percentual: 70, minimo: 0, maximo: 100 },
                    Brilho { monitor: DISPLAY2.into(), percentual: 40, minimo: 0, maximo: 100 },
                ]),
                midia: RefCell::new(Midia {
                    aplicativo: "spotify".into(),
                    titulo: "Águas claras".into(),
                    artista: "Rosa dos Ventos".into(),
                    estado: "pausada".into(),
                }),
                pedidos: RefCell::new(Vec::new()),
                desvio: 2,
                recusa: RefCell::new(None),
            }
        }

        fn falhar(&self) -> std::result::Result<(), Motivo> {
            match *self.recusa.borrow() {
                Some(motivo) => Err(motivo.to_string()),
                None => Ok(()),
            }
        }

        /// O que o poço registrou, na ordem em que chegou.
        fn pedidos(&self) -> Vec<String> {
            self.pedidos.borrow().clone()
        }
    }

    impl Console for Poco {
        fn volume(&self) -> std::result::Result<Volume, Motivo> {
            self.pedidos.borrow_mut().push("volume".into());
            self.falhar()?;
            Ok(self.volume.borrow().clone())
        }

        fn ajustar_volume(
            &self,
            percentual: Option<u8>,
            mudo: Option<bool>,
        ) -> std::result::Result<Volume, Motivo> {
            self.pedidos
                .borrow_mut()
                .push(format!("ajustar_volume({percentual:?},{mudo:?})"));
            self.falhar()?;
            let mut estado = self.volume.borrow_mut();
            if let Some(pedido) = percentual {
                estado.percentual = pousar(pedido, self.desvio);
            }
            if let Some(mudo) = mudo {
                estado.mudo = mudo;
            }
            Ok(estado.clone())
        }

        fn brilho(&self) -> std::result::Result<Vec<Brilho>, Motivo> {
            self.pedidos.borrow_mut().push("brilho".into());
            self.falhar()?;
            Ok(self.brilho.borrow().clone())
        }

        fn ajustar_brilho(
            &self,
            percentual: u8,
            monitor: Option<&str>,
        ) -> std::result::Result<Vec<Brilho>, Motivo> {
            self.pedidos
                .borrow_mut()
                .push(format!("ajustar_brilho({percentual},{monitor:?})"));
            self.falhar()?;
            // Como o nativo: um painel por vez, e o alterado devolvido primeiro.
            let dito = monitor.map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty());
            let casa = |b: &Brilho| match &dito {
                // Nenhum nome dito é o painel primário — não é «todos os painéis». Se o
                // poço tratasse `None` assim, um teste verde esconderia justamente o
                // erro que o nativo não pode cometer.
                None => b.monitor == DISPLAY1,
                Some(alvo) => b.monitor.to_lowercase().contains(alvo),
            };
            let mut lista = self.brilho.borrow_mut();
            for b in lista.iter_mut().filter(|b| casa(b)) {
                b.percentual = pousar(percentual, self.desvio);
            }
            if let Some(i) = lista.iter().position(casa) {
                if i != 0 {
                    lista.swap(0, i);
                }
            }
            Ok(lista.clone())
        }

        fn midia(&self) -> std::result::Result<Midia, Motivo> {
            self.pedidos.borrow_mut().push("midia".into());
            self.falhar()?;
            Ok(self.midia.borrow().clone())
        }

        fn ato_midia(&self, ato: Ato) -> std::result::Result<Midia, Motivo> {
            self.pedidos.borrow_mut().push(format!("ato_midia({})", ato.nome()));
            self.falhar()?;
            let mut sessao = self.midia.borrow_mut();
            match ato {
                Ato::Estado => {}
                Ato::Reproduzir => sessao.estado = "tocando".into(),
                Ato::Pausar => sessao.estado = "pausada".into(),
                Ato::Proximo => sessao.titulo = "Maré de segunda".into(),
                Ato::Anterior => sessao.titulo = "Águas claras".into(),
                Ato::Parar => {
                    sessao.estado = "parada".into();
                    sessao.titulo = String::new();
                }
                Ato::Alternar => {
                    sessao.estado = if sessao.estado == "tocando" {
                        "pausada".into()
                    } else {
                        "tocando".into()
                    };
                }
            }
            Ok(sessao.clone())
        }

        fn travar(&self) -> std::result::Result<(), Motivo> {
            self.pedidos.borrow_mut().push("travar".into());
            self.falhar()
        }
    }

    /// O nível em que o painel pousa depois de um pedido: o desvio do poço, dentro da
    /// faixa.
    fn pousar(pedido: u8, desvio: i8) -> u8 {
        (i16::from(pedido) - i16::from(desvio)).clamp(0, 100) as u8
    }

    fn mapa(valor: Value) -> Map<String, Value> {
        valor.as_object().expect("objeto").clone()
    }

    /// Uma linha do cartão pelo rótulo, para o teste falar com o número e não com a
    /// formatação de quem desenha.
    fn linha(saida: &Saida, rotulo: &str) -> Option<String> {
        match &saida.vista {
            Vista::Sistema { linhas } => {
                linhas.iter().find(|l| l.rotulo == rotulo).map(|l| l.valor.clone())
            }
            outra => panic!("o cartão não é de sistema: {outra:?}"),
        }
    }

    fn linha_obrigatoria(saida: &Saida, rotulo: &str) -> String {
        linha(saida, rotulo)
            .unwrap_or_else(|| panic!("o cartão não tem a linha {rotulo:?}: {:?}", saida.vista))
    }

    // -- volume --------------------------------------------------------------

    #[test]
    fn o_volume_sem_pedido_apenas_le_a_maquina() {
        let poco = Poco::novo();
        let saida = volume_pelo(&poco, &mapa(json!({}))).expect("ler o volume é um pedido");
        assert_eq!(poco.pedidos(), ["volume"], "escreveu sem ninguém pedir");
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.volume", &[])), "50.0 %");
        assert!(saida.texto.contains("50"), "{}", saida.texto);
    }

    #[test]
    fn o_nivel_fora_da_faixa_recusa_antes_de_falar_com_a_maquina() {
        for pedido in [120usize, 4000] {
            let poco = Poco::novo();
            let erro = volume_pelo(&poco, &mapa(json!({ "nivel": pedido })))
                .expect_err("{pedido}% não é uma regulagem");
            assert!(
                poco.pedidos().is_empty(),
                "escreveu na máquina antes de conferir: {:?}",
                poco.pedidos()
            );
            let texto = format!("{erro:#}");
            assert!(texto.contains("100") && texto.contains(&pedido.to_string()), "{texto}");
        }
    }

    #[test]
    fn um_booleano_dito_torto_recusa_em_vez_de_virar_leitura() {
        // O caso que separa «não mexa no mudo» de «mude o mudo»: se um valor torto
        // virasse ausência, um `{"mudo": "talvez"}` responderia com o volume atual e
        // o modelo concluiria que não havia nada a fazer.
        for dito in ["talvez", "mudo", "", "2"] {
            let poco = Poco::novo();
            let erro = volume_pelo(&poco, &mapa(json!({ "mudo": dito })))
                .expect_err("{dito:?} não é um booleano");
            assert!(poco.pedidos().is_empty(), "{dito:?} chegou a escrever: {:?}", poco.pedidos());
            let texto = format!("{erro:#}");
            assert!(texto.contains("mudo"), "{texto}");
            assert!(texto.contains(&dito.to_string()), "{texto} não citou o valor recebido");
        }
    }

    #[test]
    fn um_nivel_dito_com_palavra_recusa_em_vez_de_virar_leitura() {
        // O caso espelhado do mudo: um `nivel` torto que vira ausência responde «qual é o
        // volume agora» a um pedido de escrita, e o turno conclui que não havia nada a
        // fazer. Nas duas portas a palavra dita é recusada, não reinterpretada.
        for dito in ["meio", "muito alto", "50%", "-10", "0.5", ""] {
            for porta in ["volume", "brilho"] {
                let poco = Poco::novo();
                let erro = match porta {
                    "volume" => volume_pelo(&poco, &mapa(json!({ "nivel": dito }))),
                    _ => brilho_pelo(&poco, &mapa(json!({ "nivel": dito }))),
                }
                .expect_err("{dito:?} não é um nível");
                assert!(poco.pedidos().is_empty(), "{porta}: {dito:?} escreveu: {:?}", poco.pedidos());
                let texto = format!("{erro:#}");
                assert!(texto.contains("nivel"), "{porta}: {texto}");
                assert!(texto.contains(dito), "{porta}: {texto} não citou o valor recebido");
            }
        }
        // O número dito como texto continua sendo um número: o que recusa é o que não é
        // nível, e não o tipo que o modelo escolheu para dizer.
        let poco = Poco::novo();
        volume_pelo(&poco, &mapa(json!({ "nivel": "35" }))).expect("«35» é um nível");
        assert_eq!(poco.pedidos(), ["ajustar_volume(Some(35),None)"]);
    }

    #[test]
    fn o_mudo_ligado_nao_apaga_o_nivel() {
        let poco = Poco::novo();
        let saida = volume_pelo(&poco, &mapa(json!({ "mudo": true }))).expect("mudo é pedido");
        assert_eq!(poco.pedidos(), ["ajustar_volume(None,Some(true))"]);
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.volume", &[])), "50.0 %");
        assert_eq!(
            linha_obrigatoria(&saida, &tr("controle.mudo", &[])),
            tr("controle.mudoLigado", &[])
        );
    }

    #[test]
    fn o_cartao_devolve_o_numero_medido_depois_e_nao_o_pedido() {
        // O poço pousa dois pontos abaixo do pedido, como um driver que só tem etapa
        // de dois. Se o cartão mostrasse o 20, a ferramenta teria mentido.
        let poco = Poco::novo();
        let saida = volume_pelo(&poco, &mapa(json!({ "nivel": 20 }))).expect("escreve");
        assert_eq!(poco.pedidos(), ["ajustar_volume(Some(20),None)"]);
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.volume", &[])), "18.0 %");
        assert!(!saida.texto.contains("20"), "{}", saida.texto);
    }

    #[test]
    fn a_recusa_do_windows_cita_o_motivo_cru() {
        let poco = Poco::novo();
        *poco.recusa.borrow_mut() =
            Some("GetDefaultAudioEndpoint: não foi possível encontrar o dispositivo (0x80070490)");
        let erro = volume_pelo(&poco, &mapa(json!({ "nivel": 10 }))).expect_err("sem endpoint");
        let texto = format!("{erro:#}");
        assert!(texto.contains("0x80070490"), "a resposta do sistema sumiu: {texto}");
        // O buraco entra vazio porque o que se compara é a frase antes dos dois
        // pontos — e um buraco esquecido num chamado é exatamente o que a guarda de
        // idiomas cobra, chamado a chamado.
        assert!(
            texto.contains(
                &tr("erros.controleFalhou", &[("motivo", "")])
                    .split(':')
                    .next()
                    .unwrap()
            ),
            "a frase da casa sumiu: {texto}"
        );
    }

    #[test]
    fn as_formas_de_dizer_mudo_sao_lidas_em_duas_linguas() {
        for (dito, esperado) in [
            (json!(true), Some(true)),
            (json!(false), Some(false)),
            (json!("sim"), Some(true)),
            (json!("ligado"), Some(true)),
            (json!("true"), Some(true)),
            (json!(1), Some(true)),
            (json!(0), Some(false)),
            (json!("não"), Some(false)),
            (json!("nao"), Some(false)),
            (json!("off"), Some(false)),
        ] {
            let args = mapa(json!({ "mudo": dito }));
            assert_eq!(opcional_booleano(&args, "mudo").expect("dito"), esperado, "{dito}");
        }
        // Ausente é ausência, e continua valendo como «não mexa nisso».
        assert_eq!(
            opcional_booleano(&mapa(json!({})), "mudo").expect("não dito"),
            None,
            "ausente virou um pedido"
        );
    }

    // -- brilho --------------------------------------------------------------

    #[test]
    fn o_brilho_pede_um_nivel_e_recusa_sem_escrever() {
        let poco = Poco::novo();
        let erro = brilho_pelo(&poco, &mapa(json!({}))).expect_err("sem nível não há ato");
        assert!(poco.pedidos().is_empty(), "{:?}", poco.pedidos());
        assert!(format!("{erro:#}").contains("nivel"), "{erro:#}");
    }

    #[test]
    fn o_brilho_escolhido_por_um_pedaco_do_nome_mexe_so_aquele_painel() {
        let poco = Poco::novo();
        let saida =
            brilho_pelo(&poco, &mapa(json!({ "nivel": 30, "monitor": "2" }))).expect("nome");
        assert_eq!(poco.pedidos(), ["ajustar_brilho(30,Some(\"2\"))"]);
        let rotulo = |nome: &str| format!("{} {}", tr("controle.brilho", &[]), nome);
        // O painel alterado vem primeiro, e o outro continua onde estava.
        assert_eq!(linha_obrigatoria(&saida, &rotulo(DISPLAY2)), "28.0 %");
        assert_eq!(linha_obrigatoria(&saida, &rotulo(DISPLAY1)), "70.0 %");
        assert!(saida.texto.contains("DISPLAY2"), "{}", saida.texto);
    }

    #[test]
    fn o_brilho_sem_nome_dito_regula_o_de_quem_esta_olhando() {
        let poco = Poco::novo();
        brilho_pelo(&poco, &mapa(json!({ "nivel": 60 }))).expect("sem monitor é o primário");
        assert_eq!(poco.pedidos(), ["ajustar_brilho(60,None)"]);
    }

    #[test]
    fn a_lista_de_brilho_e_a_leitura_pura() {
        let poco = Poco::novo();
        let saida = brilho_pelo(&poco, &mapa(json!({ "nivel": 100 }))).expect("escreve");
        let rotulo = |nome: &str| format!("{} {}", tr("controle.brilho", &[]), nome);
        assert_eq!(linha_obrigatoria(&saida, &rotulo(DISPLAY1)), "98.0 %");
        // O outro painel não se moveu: um pedido sem nome é o de quem está olhando, não
        // um broadcast para todos os painéis da mesa.
        assert_eq!(linha_obrigatoria(&saida, &rotulo(DISPLAY2)), "40.0 %");
        // Os dois painéis aparecem, e o texto diz quantos são: um cartão que mostrasse
        // só o alterado esconderia que a máquina tem outro painel.
        assert!(saida.texto.contains('2'), "{}", saida.texto);
    }

    // -- mídia ---------------------------------------------------------------

    #[test]
    fn os_atos_sao_lidos_em_portugues_e_em_ingles_e_sem_acento() {
        for (palavra, esperado) in [
            ("estado", Ato::Estado),
            ("tocando", Ato::Estado),
            ("tocar", Ato::Reproduzir),
            ("Play", Ato::Reproduzir),
            ("continuar", Ato::Reproduzir),
            ("pause", Ato::Pausar),
            ("alternar", Ato::Alternar),
            ("play pause", Ato::Alternar),
            ("Próximo", Ato::Proximo),
            ("next", Ato::Proximo),
            ("pular", Ato::Proximo),
            ("voltar", Ato::Anterior),
            ("previous", Ato::Anterior),
            ("interromper", Ato::Parar),
        ] {
            assert_eq!(Ato::de_palavra(palavra), Some(esperado), "{palavra} não foi entendido");
        }
        assert_eq!(Ato::de_palavra("retroceder vinte segundos"), None);
        assert_eq!(Ato::de_palavra("  "), None);
    }

    #[test]
    fn as_palavras_que_a_descricao_promete_sao_as_que_o_lector_aceita() {
        // A descrição de `ato` é o que o modelo lê na hora de escolher. Se ela citar
        // uma palavra que o parser recusa, a ferramenta passa a falhar no pedido bem
        // escrito — e o teste de tradução nunca veria isso.
        let descricao = tr("argumentos.atoDescricao", &[]);
        assert!(!descricao.starts_with("argumentos."), "a descrição não foi traduzida");
        for ato in Ato::todos() {
            assert!(descricao.contains(ato.nome()), "a descrição não cita {}", ato.nome());
            assert_eq!(Ato::de_palavra(ato.nome()), Some(*ato), "{} não volta", ato.nome());
        }
    }

    #[test]
    fn um_ato_desconhecido_lista_os_que_existem_sem_escrever() {
        let poco = Poco::novo();
        let erro = midia_pelo(&poco, &mapa(json!({ "ato": "retroceder" })))
            .expect_err("isto não é um ato do SMTC");
        let texto = format!("{erro:#}");
        for ato in Ato::todos() {
            assert!(texto.contains(ato.nome()), "a recusa não citou {}: {texto}", ato.nome());
        }
        assert!(poco.pedidos().is_empty(), "{:?}", poco.pedidos());
    }

    #[test]
    fn o_ato_faltando_recusa_antes_de_falar_com_o_player() {
        let poco = Poco::novo();
        let erro = midia_pelo(&poco, &mapa(json!({}))).expect_err("sem ato não há o que fazer");
        assert!(poco.pedidos().is_empty(), "{:?}", poco.pedidos());
        assert!(format!("{erro:#}").contains("ato"), "{erro:#}");
    }

    #[test]
    fn o_estado_perguntado_nao_passa_pelo_ato() {
        let poco = Poco::novo();
        let saida = midia_pelo(&poco, &mapa(json!({ "ato": "estado" }))).expect("ler é pedido");
        assert_eq!(poco.pedidos(), ["midia"], "perguntar o estado mexeu na sessão");
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.midiaEstado", &[])), "pausada");
    }

    #[test]
    fn o_cartao_de_midia_devolve_o_que_o_player_diz_depois_do_ato() {
        let poco = Poco::novo();
        let saida = midia_pelo(&poco, &mapa(json!({ "ato": "tocar" }))).expect("pediu play");
        assert_eq!(poco.pedidos(), ["ato_midia(reproduzir)"]);
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.midiaEstado", &[])), "tocando");
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.midiaTitulo", &[])), "Águas claras");
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.midiaApp", &[])), "spotify");
    }

    #[test]
    fn uma_sessao_sem_metadado_nao_deixa_linha_em_branco() {
        let poco = Poco::novo();
        // «parar» no poço esvazia o título: a linha some do cartão e, no texto do
        // modelo, o vazio passa a ser dito em palavras — é essa a diferença entre «o
        // player não sabe» e «a ferramenta não olhou».
        let saida = midia_pelo(&poco, &mapa(json!({ "ato": "parar" }))).expect("pediu stop");
        assert_eq!(
            linha(&saida, &tr("controle.midiaTitulo", &[])),
            None,
            "linha vazia no cartão: {:?}",
            saida.vista
        );
        assert!(saida.texto.contains(&tr("controle.semTitulo", &[])), "{}", saida.texto);
    }

    #[test]
    fn a_pista_seguinte_e_lida_como_o_player_a_devolve() {
        let poco = Poco::novo();
        let saida = midia_pelo(&poco, &mapa(json!({ "ato": "pular" }))).expect("pediu next");
        assert_eq!(linha_obrigatoria(&saida, &tr("controle.midiaTitulo", &[])), "Maré de segunda");
        assert!(saida.texto.contains("proximo"), "{}", saida.texto);
    }

    // -- travar --------------------------------------------------------------

    #[test]
    fn travar_devolve_o_estado_lido_e_nao_a_frase_repetida() {
        let poco = Poco::novo();
        let saida = travar_pelo(&poco).expect("travar não pede argumento");
        assert_eq!(poco.pedidos(), ["travar"]);
        assert_eq!(
            linha_obrigatoria(&saida, &tr("controle.tela", &[])),
            tr("controle.bloqueada", &[])
        );
    }

    #[test]
    fn a_sessao_que_nao_pode_ser_bloqueada_diz_quem_recusou() {
        let poco = Poco::novo();
        *poco.recusa.borrow_mut() = Some("LockWorkStation: acesso negado (0x80070005)");
        let erro = travar_pelo(&poco).expect_err("sem privilégio não trava");
        assert!(format!("{erro:#}").contains("0x80070005"), "{erro:#}");
    }

    // -- o catálogo e o despacho ---------------------------------------------

    #[test]
    fn as_quatro_portas_declaram_o_efeito_de_escrita() {
        let lista = ferramentas();
        let nomes: Vec<&str> = lista.iter().map(|f| f.nome).collect();
        assert_eq!(nomes, FERRAMENTAS.to_vec());
        for f in &lista {
            let esperado = if f.nome == "travar_tela" {
                ToolEffect::Destructive
            } else {
                ToolEffect::Mutating
            };
            assert_eq!(f.efeito, esperado, "{}", f.nome);
            assert!(!f.titulo.is_empty() && !f.titulo.starts_with("ferramentas."), "{}", f.nome);
            assert!(!f.descricao.is_empty() && !f.descricao.starts_with("ferramentas."), "{}", f.nome);
            // Cada campo do esquema tem rótulo e descrição traduzidos, ou o formulário
            // mostra a chave crua para o usuário.
            for (chave, valor) in f.esquema["properties"].as_object().expect("objeto") {
                let titulo = valor["title"].as_str().unwrap_or("");
                let descricao = valor["description"].as_str().unwrap_or("");
                assert!(!titulo.is_empty() && !titulo.starts_with("argumentos."), "{chave} sem rótulo");
                assert!(!descricao.is_empty() && !descricao.starts_with("argumentos."), "{chave} sem descrição");
            }
        }
    }

    #[test]
    fn so_o_brilho_e_a_midia_obrigam_um_campo() {
        // Volume pode ser pergunta («qual está o volume?»), e travar não tem o que
        // dizer. Um `required` a mais transformaria leitura em recusa.
        let obrigatorios: Vec<(&str, Vec<String>)> = ferramentas()
            .iter()
            .map(|f| {
                (
                    f.nome,
                    f.esquema["required"]
                        .as_array()
                        .expect("lista")
                        .iter()
                        .map(|v| v.as_str().expect("texto").to_string())
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            obrigatorios,
            vec![
                ("ajustar_volume", vec![]),
                ("ajustar_brilho", vec!["nivel".to_string()]),
                ("controlar_midia", vec!["ato".to_string()]),
                ("travar_tela", vec![]),
            ]
        );
        for (nome, obrigatorios) in &obrigatorios {
            let f = ferramentas().into_iter().find(|f| f.nome == *nome).expect("existe");
            let propriedades = f.esquema["properties"].as_object().expect("objeto");
            for chave in obrigatorios {
                assert!(propriedades.contains_key(chave), "{nome}: {chave} não declarado");
            }
        }
    }

    #[test]
    fn o_despacho_escolhe_a_porta_pelo_nome() {
        let poco = Poco::novo();
        executar_pelo(&poco, "ajustar_volume", &mapa(json!({ "nivel": 20 }))).expect("volume");
        executar_pelo(&poco, "ajustar_brilho", &mapa(json!({ "nivel": 20 }))).expect("brilho");
        executar_pelo(&poco, "controlar_midia", &mapa(json!({ "ato": "pausar" }))).expect("mídia");
        executar_pelo(&poco, "travar_tela", &mapa(json!({}))).expect("travar");
        assert_eq!(
            poco.pedidos(),
            [
                "ajustar_volume(Some(20),None)",
                "ajustar_brilho(20,None)",
                "ato_midia(pausar)",
                "travar"
            ]
        );
    }

    #[test]
    #[should_panic(expected = "não é ferramenta de controle")]
    fn um_nome_fora_do_painel_e_defeito_de_codigo_e_nao_um_pedido() {
        let poco = Poco::novo();
        let _ = executar_pelo(&poco, "ler_arquivo", &mapa(json!({})));
    }

    // -- as conversões de escala ---------------------------------------------

    #[test]
    fn a_escala_do_mixer_arredonda_em_vez_de_truncar() {
        // 0,995 lido como 99 faria o assistente jurar um ponto que a máquina não tem.
        assert_eq!(percentual_da_escala(0.995), 100);
        assert_eq!(percentual_da_escala(0.1234), 12);
        assert_eq!(percentual_da_escala(0.0), 0);
        assert_eq!(percentual_da_escala(-0.4), 0);
        assert_eq!(percentual_da_escala(1.4), 100);
        assert_eq!(percentual_da_escala(f32::NAN), 0, "NaN não é volume");
    }

    #[test]
    fn o_ida_e_volta_da_escala_nao_perde_nenhum_ponto() {
        for percentual in 0..=NIVEL_MAXIMO {
            assert_eq!(
                percentual_da_escala(escala_do_percentual(percentual)),
                percentual,
                "{percentual}% não voltou"
            );
        }
    }

    #[test]
    fn a_faixa_declarada_pelo_painel_e_a_que_manda() {
        // Um painel que vai de 10 a 100 não é regulado por fora dela, e um que vai de
        // 0 a 255 não é cortado em 100.
        assert_eq!(bruto_percentual(50, 10, 100), 55);
        assert_eq!(bruto_percentual(0, 10, 100), 10);
        assert_eq!(bruto_percentual(100, 10, 100), 100);
        assert_eq!(bruto_percentual(100, 0, 255), 255);
        assert_eq!(percentual_bruto(55, 10, 100), 50);
        assert_eq!(percentual_bruto(10, 10, 100), 0);
        assert_eq!(percentual_bruto(255, 0, 255), 100);
        // Faixa de um ponto só é um painel que não regula: nada entra, nada sai.
        assert_eq!(percentual_bruto(9, 7, 7), 0);
        assert_eq!(bruto_percentual(42, 7, 7), 7);
    }

    #[test]
    fn uma_faixa_com_cem_posicoes_devolve_o_percentual_exato() {
        // A propriedade que o cartão depende: quando o painel tem pelo menos 101
        // níveis, cada ponto pedido volta igual. Abaixo disso a perda é do painel, e o
        // teste de baixo mede exatamente quanto.
        for (minimo, maximo) in [(0u32, 100u32), (0, 200), (0, 255), (5, 205), (40, 240)] {
            for percentual in 0..=NIVEL_MAXIMO {
                let bruto = bruto_percentual(percentual, minimo, maximo);
                assert!(bruto >= minimo && bruto <= maximo, "{bruto} fora de {minimo}–{maximo}");
                assert_eq!(
                    percentual_bruto(bruto, minimo, maximo),
                    percentual,
                    "{percentual}% de {minimo}–{maximo} voltou torto"
                );
            }
        }
    }

    #[test]
    fn uma_faixa_estreita_perde_o_que_o_painel_nao_tem_e_nao_esconde_isso() {
        // Um painel de 0 a 4 tem cinco níveis para cem pedidos. A escrita continua
        // monotônica — subir nunca escurece — e o cartão devolve o relido, que é o que
        // o teste confere aqui: o número que volta é o que a máquina tem.
        let (minimo, maximo) = (0u32, 4u32);
        let mut anterior = 0u32;
        for percentual in 0..=NIVEL_MAXIMO {
            let bruto = bruto_percentual(percentual, minimo, maximo);
            assert!(bruto >= anterior, "subiu e escureceu em {percentual}%");
            anterior = bruto;
            let devolvido = percentual_bruto(bruto, minimo, maximo);
            assert!(devolvido <= 100);
            assert!(bruto <= maximo);
        }
        assert_eq!(bruto_percentual(50, minimo, maximo), 2);
        assert_eq!(percentual_bruto(2, minimo, maximo), 50);
    }

    #[test]
    fn o_acento_nao_muda_a_letra() {
        for (cru, limpo) in [
            ('á', 'a'), ('à', 'a'), ('â', 'a'), ('ã', 'a'), ('ä', 'a'),
            ('é', 'e'), ('è', 'e'), ('ê', 'e'), ('í', 'i'), ('î', 'i'),
            ('ó', 'o'), ('ò', 'o'), ('ô', 'o'), ('õ', 'o'), ('ú', 'u'),
            ('ü', 'u'), ('ç', 'c'), ('n', 'n'), ('-', '-'), (' ', ' '),
        ] {
            assert_eq!(sem_acento(cru), limpo, "{cru}");
        }
    }
}
