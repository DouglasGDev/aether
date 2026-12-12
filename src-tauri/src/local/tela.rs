//! A visão do agente: capturar a tela e ler o que está escrito nela.
//!
//! O motor de inferência do Aether é de texto (`ai/engine.rs`): o `Gerador`
//! recebe um `Prompt` com texto e ids de token, e não há entrada para imagem em
//! nenhum dos três andares — ggml, candle ou o provedor remoto. Um modelo de
//! visão de verdade precisaria de um projetor (`mmproj`) que a FFI do llama.cpp
//! deste projeto não amarra, e de um modelo de visão no catálogo que não existe.
//!
//! O que este módulo faz é o que o motor **consegue** consumir: a tela vira
//! texto. A captura é feita com a GDI do Windows (a mesma API que o PrintScreen
//! usa), e o texto é lido pelo reconhecedor óptico do próprio sistema
//! (`Windows.Media.Ocr`), que é WinRT puro — sem binário de terceiro, sem
//! modelo baixado, sem chave. O agente «vê» o que está escrito na tela; ele não
//! «enxerga» um gráfico, e o cartão diz isso em vez de fingir.
//!
//! A imagem também volta para a interface: o `Vista::Tela` carrega o PNG em
//! base64, e a tela desenha o que foi capturado ao lado do texto lido — a
//! pessoa confere com os próprios olhos o que o reconhecedor leu.
//!
//! ## O que sai da máquina
//!
//! Nada. A captura é local, o OCR é local, e o resultado fica na conversa. Não
//! há rede neste módulo, e por isso ele não tem o efeito `Rede` nem o portão de
//! `rede.json`: o que a ferramenta toca é a tela de quem já está usando o
//! aplicativo. O efeito é `ReadOnly` — ler a tela não muda nada na máquina.
//!
//! ## O que a pessoa vê
//!
//! A ferramenta captura **a tela inteira**, não uma janela. O que estiver
//! aberto — outra conversa, uma senha digitada num campo de outro aplicativo —
//! entra na captura. É o que «ver a tela» significa, e é por isso que cada
//! captura passa pelo gate de aprovação como qualquer outra ferramenta: o
//! cartão mostra a imagem antes de o turno continuar.

use crate::idiomas::tr;
use crate::local::{Ferramenta, Parada, Saida, Vista, campo, objeto};
use anyhow::{Result, bail};
use base64::Engine;
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

/// O nome sob o qual a ferramenta entra no catálogo e no dispatch.
pub const FERRAMENTA: &str = "capturar_tela";

/// O teto de caracteres do texto entregue ao modelo. Uma tela com muito texto
/// é truncada com aviso, nunca entregue pela metade sem dizer.
pub const MAX_CARACTERES: usize = 8_000;

// ------------------------------------------------------------- o catálogo --

/// A ferramenta, no idioma da vez. `ReadOnly`: ler a tela não muda nada.
pub fn ferramenta() -> Ferramenta {
    super::ferramenta(
        FERRAMENTA,
        "capturarTela",
        crate::permissions::ToolEffect::ReadOnly,
        objeto(
            serde_json::json!({
                "regiao": campo("string", "regiao"),
            }),
            &[],
        ),
    )
}

// ------------------------------------------------------------ a execução --

/// O que a captura devolveu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captura {
    pub largura: u32,
    pub altura: u32,
    /// O texto que o reconhecedor leu, na ordem das linhas da tela.
    pub texto: String,
    /// Quantas linhas o reconhecedor encontrou.
    pub linhas: usize,
    /// O PNG da captura, em base64, para a interface desenhar.
    pub imagem: String,
    /// Milissegundos entre o pedido e o texto lido.
    pub duracao_ms: u64,
}

/// A região da tela a capturar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Regiao {
    /// A tela inteira do monitor principal.
    Inteira,
    /// Um retângulo em coordenadas de tela, em pixels físicos.
    Retangulo { x: i32, y: i32, largura: i32, altura: i32 },
}

impl Regiao {
    /// A região do argumento do modelo. `tela` é o nome da inteira; qualquer
    /// outra coisa é um retângulo `x,y,largura,altura` em pixels.
    pub fn do_texto(texto: &str) -> Result<Self> {
        let texto = texto.trim();
        if texto.is_empty() || texto.eq_ignore_ascii_case("tela") || texto.eq_ignore_ascii_case("inteira") {
            return Ok(Self::Inteira);
        }
        let partes: Vec<i32> = texto
            .split([',', 'x', ' '])
            .filter(|p| !p.trim().is_empty())
            .filter_map(|p| p.trim().parse::<i32>().ok())
            .collect();
        if partes.len() != 4 {
            bail!("{}", tr("erros.telaRegiaoInvalida", &[("valor", texto)]));
        }
        let (x, y, largura, altura) = (partes[0], partes[1], partes[2], partes[3]);
        if largura <= 0 || altura <= 0 {
            bail!("{}", tr("erros.telaRegiaoInvalida", &[("valor", texto)]));
        }
        Ok(Self::Retangulo { x, y, largura, altura })
    }
}

/// Executa a ferramenta. Síncrona como as outras do catálogo: quem chama roda
/// isto numa tarefa bloqueante.
pub fn capturar(args: &Map<String, Value>, parada: Option<Parada>) -> Result<Saida> {
    if parada.as_ref().is_some_and(|p| p()) {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    let regiao = match crate::local::texto(args, "regiao") {
        Some(texto) => Regiao::do_texto(&texto)?,
        None => Regiao::Inteira,
    };
    let inicio = Instant::now();
    let captura = plataforma::capturar(regiao, parada)?;
    let duracao_ms = inicio.elapsed().as_millis() as u64;
    let captura = Captura { duracao_ms, ..captura };
    Ok(saida(&captura))
}

/// Decodifica PNG e lê texto do anexo com o OCR local, sem capturar a tela.
pub fn ler_imagem_png(imagem: &str) -> Result<String> {
    use base64::Engine as _;
    use std::io::Cursor;

    const MAX_PNG_BYTES: usize = 20 * 1024 * 1024;
    const MAX_PIXELS: usize = 2048 * 2048;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(imagem)
        .map_err(|_| anyhow::anyhow!(tr("erros.visaoImagemInvalida", &[])))?;
    if bytes.is_empty() || bytes.len() > MAX_PNG_BYTES {
        bail!("{}", tr("erros.visaoImagemTamanho", &[]));
    }

    let mut decodificador = png::Decoder::new(Cursor::new(bytes));
    decodificador.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    decodificador.set_limits(png::Limits { bytes: 32 * 1024 * 1024 });
    let mut leitor = decodificador
        .read_info()
        .map_err(|_| anyhow::anyhow!(tr("erros.visaoImagemInvalida", &[])))?;
    let largura = leitor.info().width;
    let altura = leitor.info().height;
    let pixels = (largura as usize).checked_mul(altura as usize);
    if largura == 0 || altura == 0 || pixels.map_or(true, |n| n > MAX_PIXELS) {
        bail!("{}", tr("erros.visaoImagemTamanho", &[]));
    }

    let mut quadro = vec![0; leitor.output_buffer_size()];
    let info = leitor
        .next_frame(&mut quadro)
        .map_err(|_| anyhow::anyhow!(tr("erros.visaoImagemInvalida", &[])))?;
    let canais = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => bail!("{}", tr("erros.visaoImagemInvalida", &[])),
    };
    let rgba = &quadro[..info.buffer_size()];
    let mut bgra = Vec::with_capacity(pixels.unwrap() * 4);
    for pixel in rgba.chunks_exact(canais) {
        let (r, g, b, a) = match canais {
            1 => (pixel[0], pixel[0], pixel[0], 255),
            2 => (pixel[0], pixel[0], pixel[0], pixel[1]),
            3 => (pixel[0], pixel[1], pixel[2], 255),
            _ => (pixel[0], pixel[1], pixel[2], pixel[3]),
        };
        bgra.extend_from_slice(&[b, g, r, a]);
    }
    let texto = plataforma::ler_imagem(&bgra, largura, altura)?;
    Ok(texto.chars().take(100_000).collect())
}

/// O cartão e o texto do modelo. O texto do modelo abre com o aviso de que o
/// que ele lê é o que o reconhecedor óptico encontrou na tela — um texto que
/// o modelo cite como se tivesse visto a imagem seria uma mentira sobre a
/// própria capacidade.
fn saida(captura: &Captura) -> Saida {
    let total = captura.texto.chars().count();
    let truncado = total > MAX_CARACTERES;
    let texto = if truncado {
        captura.texto.chars().take(MAX_CARACTERES).collect::<String>()
    } else {
        captura.texto.clone()
    };

    let mut para_modelo = format!("{}\n", tr("tela.aviso", &[]));
    para_modelo.push_str(&format!(
        "{}: {} × {}\n",
        tr("tela.dimensoes", &[]),
        captura.largura,
        captura.altura
    ));
    if truncado {
        para_modelo.push_str(&format!(
            "{}: {} / {}\n",
            tr("tela.truncado", &[]),
            MAX_CARACTERES,
            total
        ));
    }
    para_modelo.push_str("\n---\n");
    para_modelo.push_str(&texto);

    Saida::nova(
        para_modelo,
        Vista::Tela {
            largura: captura.largura,
            altura: captura.altura,
            imagem: captura.imagem.clone(),
            texto_ocr: texto,
            linhas_ocr: captura.linhas,
            duracao_ms: captura.duracao_ms,
        },
    )
}

// ------------------------------------------------------------- a plataforma --

#[cfg(windows)]
mod plataforma {
    use super::*;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
        CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    use windows_future::AsyncOperationCompletedHandler;

    /// Quanto tempo o reconhecedor óptico pode levar por captura. Uma tela de
    /// muito texto leva segundos, não minutos; sem teto, uma captura presa é um
    /// turno que nunca volta.
    const PRAZO_OCR: Duration = Duration::from_secs(30);

    /// Captura a tela com a GDI e lê o texto com o reconhecedor do sistema.
    ///
    /// A ordem é a que importa: os pixels saem do `GetDIBits` em BGRA de cima
    /// para baixo, que é exatamente o formato que o `SoftwareBitmap` do WinRT
    /// aceita — e por isso não há conversão entre a captura e o reconhecedor.
    /// A conversão para RGBA só acontece na hora de escrever o PNG, que é o
    /// formato que o navegador sabe desenhar.
    pub fn capturar(regiao: Regiao, parada: Option<Parada>) -> Result<Captura> {
        let (x, y, largura, altura) = match regiao {
            Regiao::Inteira => {
                // SAFETY: as duas métricas são leituras puras do sistema, sem
                // ponteiro nenhum, e o valor é conferido logo abaixo.
                let (l, a) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
                if l <= 0 || a <= 0 {
                    bail!("{}", tr("erros.telaSemDimensao", &[]));
                }
                (0, 0, l, a)
            }
            Regiao::Retangulo { x, y, largura, altura } => (x, y, largura, altura),
        };

        let pixels = capturar_pixels(x, y, largura, altura)?;
        if parada.as_ref().is_some_and(|p| p()) {
            bail!(tr("erros.pedidoCancelado", &[]));
        }

        let (texto, linhas) = ler_ocr(&pixels, largura as u32, altura as u32)?;
        if parada.as_ref().is_some_and(|p| p()) {
            bail!(tr("erros.pedidoCancelado", &[]));
        }

        let imagem = png_base64(&pixels, largura as u32, altura as u32)?;

        Ok(Captura {
            largura: largura as u32,
            altura: altura as u32,
            texto,
            linhas,
            imagem,
            duracao_ms: 0,
        })
    }

    pub fn ler_imagem(pixels: &[u8], largura: u32, altura: u32) -> Result<String> {
        ler_ocr(pixels, largura, altura).map(|(texto, _)| texto)
    }

    /// Os pixels da região, em BGRA de cima para baixo.
    ///
    /// Cada chamada de limpeza devolve um `BOOL` que não é conferido: o caminho
    /// de erro já está decidido, e um objeto GDI que não foi solto morre com o
    /// processo — não há nada a reportar sobre ele.
    fn capturar_pixels(x: i32, y: i32, largura: i32, altura: i32) -> Result<Vec<u8>> {
        use windows::Win32::Graphics::Gdi::HGDIOBJ;
        // SAFETY: a sequência é a canônica da GDI — cada objeto criado é
        // liberado no fim, e o `GetDIBits` escreve em um buffer cujo tamanho é
        // `largura * altura * 4`, conferido antes da chamada. O `HWND` nulo pede
        // o contexto da tela inteira, que é o que a região descreve.
        unsafe {
            let nulo = HWND(std::ptr::null_mut());
            let tela = GetDC(Some(nulo));
            if tela.is_invalid() {
                bail!("{}", tr("erros.telaSemContexto", &[]));
            }
            let memoria = CreateCompatibleDC(Some(tela));
            if memoria.is_invalid() {
                let _ = ReleaseDC(Some(nulo), tela);
                bail!("{}", tr("erros.telaSemContexto", &[]));
            }
            let bitmap = CreateCompatibleBitmap(tela, largura, altura);
            if bitmap.is_invalid() {
                let _ = DeleteDC(memoria);
                let _ = ReleaseDC(Some(nulo), tela);
                bail!("{}", tr("erros.telaSemContexto", &[]));
            }
            // O bitmap é pedido como `HBITMAP` pelo `GetDIBits` e como `HGDIOBJ`
            // pelo `SelectObject`/`DeleteObject`: são o mesmo identificador sob
            // duas assinaturas, e a cópia é a que a GDI aceita.
            let objeto = HGDIOBJ(bitmap.0);
            let anterior = SelectObject(memoria, objeto);
            let copiou = BitBlt(memoria, 0, 0, largura, altura, Some(tela), x, y, SRCCOPY);
            if copiou.is_err() {
                let _ = SelectObject(memoria, anterior);
                let _ = DeleteObject(objeto);
                let _ = DeleteDC(memoria);
                let _ = ReleaseDC(Some(nulo), tela);
                bail!("{}", tr("erros.telaFalhou", &[]));
            }

            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: largura,
                    // Negativo é o que pede de cima para baixo: a primeira linha
                    // do buffer é a primeira linha da tela, e o reconhecedor
                    // óptico lê nessa ordem.
                    biHeight: -altura,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let total = (largura as usize)
                .checked_mul(altura as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or_else(|| anyhow::anyhow!("{}", tr("erros.telaSemDimensao", &[])))?;
            let mut pixels = vec![0u8; total];
            let linhas = GetDIBits(
                memoria,
                bitmap,
                0,
                altura as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut info,
                DIB_RGB_COLORS,
            );

            let _ = SelectObject(memoria, anterior);
            let _ = DeleteObject(objeto);
            let _ = DeleteDC(memoria);
            let _ = ReleaseDC(Some(nulo), tela);

            if linhas == 0 || linhas != altura {
                bail!("{}", tr("erros.telaFalhou", &[]));
            }
            Ok(pixels)
        }
    }

    /// O texto da imagem, pelo reconhecedor óptico do Windows.
    ///
    /// O `RecognizeAsync` devolve um `IAsyncOperation`, e a espera bloqueante é
    /// feita aqui à mão: o `get()` que o `windows-future` antigo dava saiu do
    /// crate, e o desenho é o mesmo — `SetCompleted` avisa um canal, e quem
    /// chamada dorme nele até a conclusão. Um handler que não chega estoura no
    /// prazo, que é o que mantém o turno vivo.
    fn ler_ocr(pixels: &[u8], largura: u32, altura: u32) -> Result<(String, usize)> {
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Media::Ocr::OcrEngine;
        use windows::Storage::Streams::DataWriter;

        let motor = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;

        let escritor = DataWriter::new()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;
        escritor
            .WriteBytes(pixels)
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;
        let buffer = escritor
            .DetachBuffer()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            largura as i32,
            altura as i32,
        )
        .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;

        let operacao = motor
            .RecognizeAsync(&bitmap)
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;
        let (transmissor, receptor) = std::sync::mpsc::channel::<()>();
        operacao
            .SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
                let _ = transmissor.send(());
                Ok(())
            }))
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;
        if receptor
            .recv_timeout(PRAZO_OCR)
            .is_err()
        {
            bail!("{}", tr("erros.telaPrazo", &[]));
        }
        let resultado = operacao
            .GetResults()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;

        let linhas_ocr = resultado
            .Lines()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?;
        let total = linhas_ocr.Size().unwrap_or(0) as usize;

        let texto = resultado
            .Text()
            .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaSemOcr", &[])))?
            .to_string();

        Ok((texto, total))
    }

    /// O PNG em base64, para a interface desenhar. A conversão BGRA → RGBA é o
    /// que o formato do PNG pede; o reconhecedor recebe os pixels crus e esta
    /// função recebe os mesmos bytes já com os canais trocados.
    fn png_base64(pixels: &[u8], largura: u32, altura: u32) -> Result<String> {
        let mut rgba = pixels.to_vec();
        for peca in rgba.chunks_exact_mut(4) {
            peca.swap(0, 2);
        }
        let mut saida = Vec::new();
        {
            let mut codificador = png::Encoder::new(&mut saida, largura, altura);
            codificador.set_color(png::ColorType::Rgba);
            codificador.set_depth(png::BitDepth::Eight);
            let mut escritor = codificador
                .write_header()
                .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaFalhou", &[])))?;
            escritor
                .write_image_data(&rgba)
                .map_err(|e| anyhow::anyhow!("{}: {e}", tr("erros.telaFalhou", &[])))?;
        }
        Ok(base64::engine::general_purpose::STANDARD.encode(&saida))
    }
}

/// Fora do Windows não há GDI nem reconhecedor óptico do sistema, e a recusa
/// diz isto em vez de fingir que capturou.
#[cfg(not(windows))]
mod plataforma {
    use super::*;

    pub fn capturar(_regiao: Regiao, _parada: Option<Parada>) -> Result<Captura> {
        bail!("{}", tr("erros.telaSemPlataforma", &[]))
    }

    pub fn ler_imagem(_pixels: &[u8], _largura: u32, _altura: u32) -> Result<String> {
        bail!("{}", tr("erros.telaSemPlataforma", &[]))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    // -- a região ------------------------------------------------------------

    #[test]
    fn a_regiao_vazia_e_a_tela_inteira() {
        assert_eq!(Regiao::do_texto("").unwrap(), Regiao::Inteira);
        assert_eq!(Regiao::do_texto("  ").unwrap(), Regiao::Inteira);
        assert_eq!(Regiao::do_texto("tela").unwrap(), Regiao::Inteira);
        assert_eq!(Regiao::do_texto("Inteira").unwrap(), Regiao::Inteira);
    }

    #[test]
    fn um_retangulo_vem_dos_quatro_numeros() {
        assert_eq!(
            Regiao::do_texto("10,20,640,480").unwrap(),
            Regiao::Retangulo { x: 10, y: 20, largura: 640, altura: 480 }
        );
        assert_eq!(
            Regiao::do_texto("10 20 640 480").unwrap(),
            Regiao::Retangulo { x: 10, y: 20, largura: 640, altura: 480 }
        );
    }

    #[test]
    fn um_retangulo_de_tamanho_negativo_e_recusado() {
        assert!(Regiao::do_texto("10,20,0,480").is_err());
        assert!(Regiao::do_texto("10,20,640,-1").is_err());
    }

    #[test]
    fn uma_regiao_com_numero_errado_e_recusada() {
        assert!(Regiao::do_texto("10,20,640").is_err());
        assert!(Regiao::do_texto("a,b,c,d").is_err());
    }

    #[test]
    fn um_anexo_que_nao_e_png_e_recusado() {
        assert!(ler_imagem_png("nao-e-png").is_err());
    }

    // -- a ferramenta no catálogo -------------------------------------------

    #[test]
    fn a_ferramenta_e_read_only() {
        let f = ferramenta();
        assert_eq!(f.efeito, crate::permissions::ToolEffect::ReadOnly);
        assert_eq!(f.nome, FERRAMENTA);
    }

    #[test]
    fn a_ferramenta_nao_exige_nenhum_argumento() {
        let f = ferramenta();
        let obrigatorios = f.esquema["required"].as_array().expect("lista");
        assert!(obrigatorios.is_empty(), "a captura da tela inteira não exige argumento");
    }

    // -- o texto do modelo ---------------------------------------------------

    #[test]
    fn o_texto_do_modelo_avisa_que_e_ocr() {
        let captura = Captura {
            largura: 1920,
            altura: 1080,
            texto: "olá mundo".into(),
            linhas: 1,
            imagem: "aGVsbG8=".into(),
            duracao_ms: 42,
        };
        let s = saida(&captura);
        assert!(s.texto.contains(&tr("tela.aviso", &[])), "{}", s.texto);
        assert!(s.texto.contains("olá mundo"), "{}", s.texto);
        assert!(s.texto.contains("1920"), "{}", s.texto);
    }

    #[test]
    fn um_texto_longo_trunca_com_o_total_preservado() {
        let captura = Captura {
            largura: 1920,
            altura: 1080,
            texto: "x".repeat(MAX_CARACTERES + 100),
            linhas: 1,
            imagem: "aGVsbG8=".into(),
            duracao_ms: 0,
        };
        let s = saida(&captura);
        assert!(s.texto.contains(&tr("tela.truncado", &[])), "{}", s.texto);
        let Vista::Tela { texto_ocr, .. } = &s.vista else {
            panic!("vista de tela");
        };
        assert_eq!(texto_ocr.chars().count(), MAX_CARACTERES);
    }

    #[test]
    fn a_vista_carrega_a_imagem_e_o_texto() {
        let captura = Captura {
            largura: 800,
            altura: 600,
            texto: "texto lido".into(),
            linhas: 3,
            imagem: "aW1hZ2Vt".into(),
            duracao_ms: 7,
        };
        let s = saida(&captura);
        let Vista::Tela { largura, altura, imagem, texto_ocr, linhas_ocr, duracao_ms } = &s.vista
        else {
            panic!("vista de tela");
        };
        assert_eq!((*largura, *altura), (800, 600));
        assert_eq!(imagem, "aW1hZ2Vt");
        assert_eq!(texto_ocr, "texto lido");
        assert_eq!(*linhas_ocr, 3);
        assert_eq!(*duracao_ms, 7);
    }

    // -- o portão -----------------------------------------------------------

    #[test]
    fn o_parar_do_turno_chega_a_captura() {
        let args = Map::new();
        let parada: Parada = std::sync::Arc::new(|| true);
        let erro = capturar(&args, Some(parada)).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.pedidoCancelado", &[]));
    }

    #[test]
    fn uma_regiao_invalida_recusa_antes_de_capturar() {
        let mut args = Map::new();
        args.insert("regiao".into(), Value::String("a,b,c,d".into()));
        let erro = capturar(&args, None).unwrap_err().to_string();
        assert!(erro.contains("a,b,c,d"), "{erro}");
    }
}
