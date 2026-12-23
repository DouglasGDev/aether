//! A escuta: o microfone grava e o Whisper transcreve, na mesma máquina.
//!
//! Quem aperta o botão liga o microfone e quem o solta pede o texto. Entre os
//! dois, uma thread coleta o que o dispositivo de entrada entrega num buffer sem
//! trava; nada é transcrito durante a captura, porque o Whisper trabalha com o
//! áudio inteiro e uma frase cortada em pedaços perde o contexto.
//!
//! A captura abre o microfone no formato que o sistema lhe dá — na maioria dos
//! aparelhos, estéreo a 48 kHz — e reduz a mono aqui mesmo. Pedir 16 kHz mono
//! direto ao WASAPI é o que faz a abertura falhar com "formato não suportado" em
//! vários endpoints: medido nesta máquina, o cabo virtual não abre de jeito
//! nenhum a 16 kHz, enquanto entrega som verdadeiro na taxa nativa. O Whisper
//! recebe a taxa com que o áudio foi gravado e reamostra ele mesmo.

use super::ffi::{ConfigReconhecimento, Opaco, Sherpa};
use super::modelos::EspecVoz;
use super::Relogio;
use crate::idiomas::tr;
use crate::state::trava_estado;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Host, StreamConfig};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Taxa em que os coeficientes mel do modelo são calculados. É o que o sherpa
/// espera no `feat_config`; o áudio chega na taxa do aparelho e é ele quem
/// reamostra.
const TAXA_DO_MODELO: u32 = 16_000;

/// Coeficientes mel que o modelo de fala consome.
const DIMENSÃO_DA_FEATURE: i32 = 80;

/// Teto de uma escuta só, para o botão ligado sem querer não crescer a memória
/// da aplicação até ela tombar. Um minuto de float são ~3,8 MB a 16 kHz e ~11 MB
/// a 48 kHz, a taxa em que a maioria dos microfones de desktop fala.
const LIMITE_DE_SEGUNDOS: u32 = 60;

/// Menos que isso não é fala, é um estalo do teclado.
const MENOS_QUE_UM_SILABO: f32 = 0.2;

/// Pico abaixo do qual a gravação é o nada. Um microfone mudo no sistema
/// entrega zeros, e o Whisper não devolve vazio para silêncio: ele inventa
/// "[Música]", que na tela seria uma frase que ninguém falou.
const SEM_SINAL: f32 = 0.002;

/// O fundo do medidor, em dBFS. É a mesma régua dos medidores do Windows: uma
/// fala normal picoa entre 0,05 e 0,3 e, linear, o vidro ficaria quase cheio.
const FUNDO_DO_MEDIDOR: f32 = -50.0;

struct Captura {
    parar: Arc<AtomicBool>,
    /// A thread disse a última palavra. É o último ato dela, depois do
    /// [`Estado::fechar`], e é o que separa uma escuta em curso de uma que acabou
    /// sozinha: o teto de [`LIMITE_DE_SEGUNDOS`] ou um microfone que não abriu
    /// terminam a captura sem que ninguém tenha pedido o texto.
    terminou: Arc<AtomicBool>,
    /// O áudio mono e a taxa com que foi gravado.
    handle: JoinHandle<(Vec<f32>, u32)>,
}

/// A escuta em curso ainda é uma escuta? Dado puro, sem thread e sem microfone, pela
/// mesma razão de [`super::hora_de_descansar`]: a decisão separada da execução é a
/// que se pode provar. Um slot ocupado por uma thread que já acabou não segura o
/// botão — quem chega depois tem de poder abrir a escuta de novo em vez de ler uma
/// recusa para sempre.
fn segura_o_botao(captura: &Option<Captura>) -> bool {
    captura
        .as_ref()
        .is_some_and(|c| !c.terminou.load(Ordering::Relaxed))
}

#[derive(Default)]
struct Estado {
    ouvindo: AtomicBool,
    /// Altura do medidor no último bloco lido, de 0 a 1, como bits de f32. É o
    /// que prova que o microfone está entregando algo.
    nivel: AtomicU32,
    aviso: Mutex<Option<String>>,
}

impl Estado {
    /// Dado puro: um `Option<String>` trocado por atribuição inteira. Um panic
    /// segurando esta trava deixa o aviso de antes ou o de depois, nunca um aviso
    /// partido — e `erro()` e `transcrever()` leem daqui na thread da janela,
    /// onde `expect` fecharia a aplicação em vez de mostrar o motivo.
    fn avisar(&self, texto: Option<String>) {
        *trava_estado(&self.aviso) = texto;
    }

    /// Fecha o ouvido: o botão apaga e o medidor volta ao chão, juntos.
    ///
    /// Os dois caem juntos porque a tela lê os dois — um «gravando» com a barra em
    /// 0% é a mesma mentira que uma barra parada sem «gravando», e o próprio fim da
    /// captura já dizia isto do medidor. O `ouvindo` não é enfeite: é o que o veto
    /// de [`super::MotorVoz::descansar_se_ocioso`] lê, então um `true` que ninguém
    /// desliga veta a folga da voz para a vida do processo.
    ///
    /// É a última palavra da thread da captura e também a do `transcrever` e do
    /// `descartar`. A boca já faz o mesmo por conta própria, em `fala.rs`: `falando`
    /// e `gerando` caem como último ato da thread que sintetizou.
    fn fechar(&self) {
        self.ouvindo.store(false, Ordering::Relaxed);
        self.nivel.store(0, Ordering::Relaxed);
    }
}

/// A altura do medidor para um pico de 0 a 1.
pub(crate) fn nivel_de(pico: f32) -> f32 {
    if pico <= 0.0 {
        0.0
    } else {
        let db = 20.0 * pico.log10();
        ((db - FUNDO_DO_MEDIDOR) / -FUNDO_DO_MEDIDOR).clamp(0.0, 1.0)
    }
}

/// O ouvido do Aether. O reconhecedor fica aberto entre as frases e só cai por
/// folga ([`super::FOLGA_VOX`]) ou por troca de modelo; a captura é de um botão só.
pub struct Escuta {
    sherpa: Arc<Sherpa>,
    estado: Arc<Estado>,
    /// O carimbo compartilhado com a boca: os dois motores são moradores da mesma
    /// folga, e um relógio por motor seriam duas noções de «a casa está ociosa».
    /// É das threads que ele sabe quando o som realmente aconteceu, não das
    /// escolhas guardadas no `voz.json`.
    relogio: Arc<Relogio>,
    /// A escuta em curso, sempre escrita inteira: um `Captura` nasce do literal
    /// e sai por `take`. Sob um panic isto é `None` ou o par completo, e as duas
    /// leituras são verdadeiras — por isso a trava recupera com `into_inner`.
    captura: Mutex<Option<Captura>>,
    /// (pasta do modelo, instância)
    ///
    /// Guarda um ponteiro cru do sherpa, e mesmo assim é dado puro: os dois
    /// caminhos que o tocam (`na_cache`, `largar`) primeiro tiram o `Some` com
    /// `take` e só depois chamam `destruir_reconhecedor`. Não existe instrução
    /// entre a trava e o valor que deixe um ponteiro morto dentro do cache, então
    /// o que um panic devolve é `None` ou uma instância viva — nunca uma
    /// instância já destruída, que é o que uma decodificação seguiria usando.
    recon: Mutex<Option<(PathBuf, Opaco)>>,
}

impl Escuta {
    pub(super) fn novo(sherpa: Arc<Sherpa>, relogio: Arc<Relogio>) -> Escuta {
        Escuta {
            sherpa,
            estado: Arc::new(Estado::default()),
            relogio,
            captura: Mutex::new(None),
            recon: Mutex::new(None),
        }
    }

    /// Liga o microfone. Devolve na hora: o que se ouve fica na thread até
    /// `transcrever` pedir. `entrada` é o nome escolhido na tela; vazio é o
    /// microfone padrão do sistema.
    ///
    /// A escuta também acaba sozinha — no teto de [`LIMITE_DE_SEGUNDOS`] ou quando o
    /// microfone não abre — e o botão apaga junto, por [`Estado::fechar`].
    pub fn ouvir(&self, entrada: String) -> Result<(), String> {
        let mut em_curso = trava_estado(&self.captura);
        if segura_o_botao(&*em_curso) {
            return Err(tr("erros.vozEscutaEmCurso", &[]));
        }
        // Uma captura que acabou sozinha fica no lugar dela até alguém pedir o texto.
        // Sem esta aposentadoria o conserto do botão trocaria a tela presa por uma
        // recusa presa: `erros.vozEscutaEmCurso` para sempre, e sem caminho para o
        // áudio abandonado. O join não espera nada — a thread já disse a última
        // palavra — e o áudio vai fora, como no `descartar`.
        if let Some(velha) = em_curso.take() {
            let _ = velha.handle.join();
            // Custa nada quando a captura acabou sozinha — a thread já fez o
            // `fechar` — e é o que apaga o botão quando o join devolveu um panic.
            self.estado.fechar();
        }
        self.estado.avisar(None);
        // Acende ANTES de nascer a thread. Um microfone que não abre devolve na hora,
        // e um `true` escrito depois do spawn podia chegar depois do `fechar` da
        // thread — a mesma tela presa, por outra porta.
        self.estado.ouvindo.store(true, Ordering::Relaxed);
        let estado_thread = Arc::clone(&self.estado);
        let parar = Arc::new(AtomicBool::new(false));
        let terminou = Arc::new(AtomicBool::new(false));
        let do_thread = Arc::clone(&parar);
        let do_fim = Arc::clone(&terminou);
        let handle = std::thread::Builder::new()
            .name("aether-escuta".to_string())
            .spawn(move || capturar(do_thread, do_fim, estado_thread, entrada))
            .map_err(|e| {
                self.estado.fechar();
                tr("erros.vozSemThread", &[("detalhe", &e.to_string())])
            })?;
        *em_curso = Some(Captura {
            parar,
            terminou,
            handle,
        });
        // O dedo que aperta o botão já é uso da voz: a folga conta daqui, não só
        // do texto que sair depois.
        self.relogio.tocar();
        Ok(())
    }

    /// Desliga o microfone e transcreve o que foi ouvido na modelo de `dir`.
    /// Demora menos que a própria fala: medido, o fator em tempo real do
    /// Whisper base int8 é 0,117.
    pub fn transcrever(&self, dir: &Path, espec: &EspecVoz) -> Result<String, String> {
        let captura = trava_estado(&self.captura)
            .take()
            .ok_or_else(|| tr("erros.vozNaoOuvindo", &[]))?;
        captura.parar.store(true, Ordering::Relaxed);
        let saida = captura.handle.join();
        // O ouvido fecha antes do `?`: uma thread que morreu no meio também parou de
        // gravar, e um `ouvindo` verdadeiro sem ninguém atrás dele é a tela presa e a
        // folga vetada — os dois defeitos que este arquivo conserta.
        self.estado.fechar();
        let (amostras, taxa) = saida.map_err(|_| tr("erros.vozCapturaNaoTerminou", &[]))?;

        if amostras.len() < (taxa as f32 * MENOS_QUE_UM_SILABO) as usize {
            // O motivo de haver pouco áudio é outro quando o microfone nem
            // abriu: devolve o aviso da thread, não uma desculpa genérica.
            let guard = trava_estado(&self.estado.aviso);
            return Err(guard.clone().unwrap_or_else(|| tr("erros.vozSemFala", &[])));
        }
        if pico(&amostras) < SEM_SINAL {
            // Áudio houve, silêncio foi o que tinha nele.
            return Err(tr("erros.vozSemSinal", &[]));
        }

        self.decodificar(dir, espec, &amostras, taxa)
    }

    /// Lê `amostras`, gravadas a `taxa`, no modelo de escuta de `dir`. É o que a
    /// captura do microfone chama no fim, e é também o caminho de uma prova de
    /// ponta a ponta: o áudio que a fala escreveu em WAV pode ser lido de volta
    /// sem depender de ninguém estar ouvindo.
    pub(crate) fn decodificar(
        &self,
        dir: &Path,
        espec: &EspecVoz,
        amostras: &[f32],
        taxa: u32,
    ) -> Result<String, String> {
        let texto = {
            // A decodificação acontece com o lock da instância tomado: é a mesma
            // que um `largar` destrói, e as duas nunca podem se cruzar.
            let mut cache = trava_estado(&self.recon);
            let opaco = self.na_cache(&mut cache, dir, espec)?;
            // A instância só é destruída sob este mesmo lock, então não há
            // decodificação com ponteiro solto.
            unsafe { self.sherpa.transcrever(opaco, taxa as i32, amostras) }
        };
        // O carimbo é do fim do uso. `transcrever` desliga o medidor antes de
        // chamar aqui, então este é o único registro de que a instância acabou de
        // trabalhar: sem ele, uma decodificação mais longa que a folga cairia no
        // tick seguinte a ela — e o `try_lock` de `descansar` só protege a que
        // está em voo.
        self.relogio.tocar();
        texto
            .map(|texto| texto.trim().to_string())
            .ok_or_else(|| tr("erros.vozNaoTranscreveu", &[]))
    }

    /// Solta o reconhecedor desta pasta para que o modelo seja apagado. Se
    /// houver uma decodificação em curso, ela segura o mesmo lock: esperada.
    pub fn largar(&self, dir: &Path) {
        self.descartar();
        let mut cache = trava_estado(&self.recon);
        if cache.as_ref().is_some_and(|(aberta, _)| aberta == dir) {
            if let Some((_, velho)) = cache.take() {
                self.sherpa.destruir_reconhecedor(velho);
            }
        }
    }

    /// Devolve o reconhecedor que estiver de pé porque a casa esvaziou. Não é o
    /// `largar`: aquele corta a captura — quem apaga o modelo quer o arquivo
    /// livre agora — e este espera só o que já estava esperando. Um `WouldBlock`
    /// é uma decodificação em voo, e derrubar o ponteiro debaixo dela é o único
    /// jeito de quebrar a frase de quem falou; a volta fica para o próximo tick.
    /// O relógio é do `MotorVoz`: aqui não há conta de folga, só a execução.
    pub(crate) fn descansar(&self) -> bool {
        let mut cache = match self.recon.try_lock() {
            Ok(cache) => cache,
            // Dado puro: o `Option` inteiro entra ou sai, nunca partido.
            Err(std::sync::TryLockError::Poisoned(g)) => g.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        match cache.take() {
            Some((_, velho)) => {
                self.sherpa.destruir_reconhecedor(velho);
                true
            }
            None => false,
        }
    }

    /// Desliga o microfone sem ler nada: é o botão solto em cancelamento. O
    /// áudio vai fora, mas a thread é esperada, para o próximo clique abrir com
    /// o buffer vazio e o estado coerente.
    pub fn descartar(&self) {
        let Some(captura) = trava_estado(&self.captura).take() else {
            return;
        };
        captura.parar.store(true, Ordering::Relaxed);
        let _ = captura.handle.join();
        self.estado.fechar();
    }

    /// Pega o reconhecedor da pasta, abrindo-o na primeira vez ou quando o
    /// modelo trocou. Recebe o lock já tomado por quem vai decodificar: a
    /// instância morre somente quando ninguém está usando.
    fn na_cache(
        &self,
        cache: &mut Option<(PathBuf, Opaco)>,
        dir: &Path,
        espec: &EspecVoz,
    ) -> Result<Opaco, String> {
        if cache.as_ref().map(|(d, _)| d != dir).unwrap_or(true) {
            if let Some((_, velho)) = cache.take() {
                self.sherpa.destruir_reconhecedor(velho);
            }
            match montar_asr(&self.sherpa, dir, espec) {
                Ok(novo) => *cache = Some((dir.to_path_buf(), novo)),
                Err(e) => return Err(e),
            }
        }
        let Some((_, opaco)) = cache.as_ref() else {
            return Err(tr("erros.vozNaoCriouReconhecedor", &[]));
        };
        Ok(*opaco)
    }

    pub fn ouvindo(&self) -> bool {
        self.estado.ouvindo.load(Ordering::Relaxed)
    }

    pub fn nivel(&self) -> f32 {
        f32::from_bits(self.estado.nivel.load(Ordering::Relaxed))
    }

    pub fn erro(&self) -> Option<String> {
        trava_estado(&self.estado.aviso).clone()
    }
}

/// A thread da escuta inteira: grava, fecha o ouvido e diz que acabou.
///
/// A envoltória existe porque o corpo tem quatro saídas de falha do dispositivo e o
/// teto de [`LIMITE_DE_SEGUNDOS`], e todas terminavam sem escrever nada em `ouvindo`:
/// a tela continuava dizendo «gravando» para sempre e o veto da folga ficava preso.
/// Um caminho que alguém escrever depois desta função fecha o ouvido junto, sem
/// precisar saber disto.
fn capturar(
    parar: Arc<AtomicBool>,
    terminou: Arc<AtomicBool>,
    estado: Arc<Estado>,
    entrada: String,
) -> (Vec<f32>, u32) {
    let saida = gravar(parar, Arc::clone(&estado), entrada);
    // O `fechar` antes do `terminou`: quem lê a última palavra lê o estado já fechado.
    estado.fechar();
    terminou.store(true, Ordering::Relaxed);
    saida
}

/// Drena o microfone até o botão soltar ou o teto de tempo chegar, e devolve o
/// que ouviu junto com a taxa em que ouviu. Roda na thread do botão: nada aqui
/// toca o callback de áudio.
fn gravar(parar: Arc<AtomicBool>, estado: Arc<Estado>, entrada: String) -> (Vec<f32>, u32) {
    let host = cpal::default_host();
    let device = match escolher_entrada(&host, &entrada) {
        Ok(device) => device,
        Err(motivo) => {
            estado.avisar(Some(motivo));
            return (Vec::new(), TAXA_DO_MODELO);
        }
    };
    // O formato que o aparelho entrega, não o que o modelo gostaria de receber:
    // ver o topo deste arquivo.
    let nativo = match device.default_input_config() {
        Ok(nativo) => nativo,
        Err(e) => {
            estado.avisar(Some(tr(
                "erros.vozNaoAbrirEntrada",
                &[("detalhe", &e.to_string())],
            )));
            return (Vec::new(), TAXA_DO_MODELO);
        }
    };
    let canais = nativo.channels().max(1) as usize;
    let taxa = nativo.sample_rate();
    let silencioso = (Vec::new(), taxa);
    let config = StreamConfig {
        channels: canais as u16,
        sample_rate: taxa,
        buffer_size: BufferSize::Default,
    };
    let rb = HeapRb::<f32>::new((taxa as usize).saturating_mul(LIMITE_DE_SEGUNDOS as usize + 2));
    // O produtor desce com o closure: só a thread de áudio escreve nele.
    let (mut prod, mut cons): (HeapProd<f32>, HeapCons<f32>) = rb.split();

    let nivel_estado = Arc::clone(&estado);
    let erro_estado = Arc::clone(&estado);
    let stream = match device.build_input_stream(
        config,
        move |dados: &[f32], _info: &cpal::InputCallbackInfo| {
            // Os quadros interleaved viram uma voz só: o modelo lê um canal.
            let mut pico = 0f32;
            for quadro in dados.chunks_exact(canais) {
                let mono = quadro.iter().sum::<f32>() / canais as f32;
                pico = pico.max(mono.abs());
                let _ = prod.try_push(mono);
            }
            nivel_estado
                .nivel
                .store(nivel_de(pico).to_bits(), Ordering::Relaxed);
        },
        move |err: cpal::Error| {
            // Um microfone arrancado no meio da frase não é um texto vazio: o
            // aviso explica por que a transcrição não chegou.
            erro_estado.avisar(Some(tr(
                "erros.vozStreamInterrompido",
                &[("detalhe", &err.to_string())],
            )));
        },
        None,
    ) {
        Ok(stream) => stream,
        Err(e) => {
            estado.avisar(Some(tr(
                "erros.vozNaoAbrirEntrada",
                &[("detalhe", &e.to_string())],
            )));
            return silencioso;
        }
    };
    if let Err(e) = stream.play() {
        estado.avisar(Some(tr(
            "erros.vozNaoOuvir",
            &[("detalhe", &e.to_string())],
        )));
        return silencioso;
    }

    let inicio = Instant::now();
    let teto = (taxa as usize).saturating_mul(LIMITE_DE_SEGUNDOS as usize);
    let mut coletado: Vec<f32> = Vec::with_capacity(teto.min(1 << 20));
    let mut bloco = vec![0f32; 4096];
    while inicio.elapsed().as_secs() < LIMITE_DE_SEGUNDOS as u64 {
        let lidos = cons.pop_slice(&mut bloco);
        coletado.extend_from_slice(&bloco[..lidos]);
        if parar.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // O que o callback entregou no último instante ainda está no buffer.
    loop {
        let lidos = cons.pop_slice(&mut bloco);
        if lidos == 0 {
            break;
        }
        coletado.extend_from_slice(&bloco[..lidos]);
    }
    coletado.truncate(teto);
    drop(stream);
    (coletado, taxa)
}

/// O microfone escolhido na tela, ou o que o sistema usa quando ninguém escolheu.
/// Uma escolha que sumiu — o aparelho foi desligado no meio do caminho — é dita,
/// não trocada em silêncio por outra que esteja ali.
fn escolher_entrada(host: &Host, entrada: &str) -> Result<cpal::Device, String> {
    if entrada.is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| tr("erros.vozSemEntrada", &[]));
    }
    let devices = host
        .input_devices()
        .map_err(|e| tr("erros.vozNaoAbrirEntrada", &[("detalhe", &e.to_string())]))?;
    for device in devices {
        let nome = device
            .description()
            .ok()
            .map(|d| d.name().to_owned())
            .unwrap_or_default();
        if nome == entrada {
            return Ok(device);
        }
    }
    Err(tr("erros.vozEntradaSumiu", &[("nome", entrada)]))
}

/// O maior módulo de uma gravação: o que separa fala de silêncio.
fn pico(amostras: &[f32]) -> f32 {
    amostras.iter().fold(0f32, |m, x| m.max(x.abs()))
}

/// Os três arquivos do Whisper, na ordem em que o catálogo os declara: encoder,
/// decoder e tokens. É a ordem do próprio release do sherpa-onnx.
fn trio(espec: &EspecVoz) -> Option<(&'static str, &'static str, &'static str)> {
    match espec.obrigatorios {
        [(encoder, _), (decoder, _), (tokens, _), ..] => Some((*encoder, *decoder, *tokens)),
        _ => None,
    }
}

/// Abre o reconhecedor. Os CStrings vivem enquanto o sherpa copia os caminhos.
fn montar_asr(sherpa: &Sherpa, dir: &Path, espec: &EspecVoz) -> Result<Opaco, String> {
    let Some((encoder, decoder, tokens)) = trio(espec) else {
        return Err(tr(
            "erros.vozFormatoInesperado",
            &[("modelo", espec.id), ("pasta", &dir.display().to_string())],
        ));
    };
    for nome in [encoder, decoder, tokens] {
        if !dir.join(nome).is_file() {
            return Err(tr(
                "erros.vozModeloIncompleto",
                &[("arquivo", nome), ("pasta", &dir.display().to_string())],
            ));
        }
    }
    let caminho = |nome: &str| -> CString {
        CString::new(dir.join(nome).to_string_lossy().replace('\0', ""))
            .expect("um caminho não tem nulo interno")
    };
    let encoder = caminho(encoder);
    let decoder = caminho(decoder);
    let tokens = caminho(tokens);
    // "pt" em vez de deixar o Whisper adivinhar: com poucos segundos de fala a
    // detecção automática erra o idioma e a transcrição vem em outra língua.
    let idioma = CString::new("pt").expect("constante sem nulo");
    let tarefa = CString::new("transcribe").expect("constante sem nulo");
    let metodo = CString::new("greedy_search").expect("constante sem nulo");
    let provedor = CString::new("cpu").expect("constante sem nulo");

    // Zero em todo o resto é o "não usado" dos outros backends deste config.
    let mut config: ConfigReconhecimento = unsafe { std::mem::zeroed() };
    config.feat_config.sample_rate = TAXA_DO_MODELO as i32;
    config.feat_config.feature_dim = DIMENSÃO_DA_FEATURE;
    config.model_config.num_threads = 4;
    config.model_config.provider = provedor.as_ptr();
    config.model_config.tokens = tokens.as_ptr();
    config.model_config.whisper.encoder = encoder.as_ptr();
    config.model_config.whisper.decoder = decoder.as_ptr();
    config.model_config.whisper.language = idioma.as_ptr();
    config.model_config.whisper.task = tarefa.as_ptr();
    // -1 é o cálculo próprio do sherpa para o reboque da cauda do áudio.
    config.model_config.whisper.tail_paddings = -1;
    config.decoding_method = metodo.as_ptr();
    config.max_active_paths = 4;

    sherpa
        .novo_reconhecedor(&config)
        .ok_or_else(|| tr("erros.vozEscutaNaoAbriu", &[("pasta", &dir.display().to_string())]))
}

#[cfg(test)]
mod testes {
    use super::super::{
        FOLGA_VOX, MotorVoz, Relogio, ffi::Sherpa, modelos, pastas_da_dll, raiz_dos_modelos,
    };
    use super::{nivel_de, pico, Captura, Escuta, Estado, segura_o_botao, SEM_SINAL};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn o_medidor_mostra_a_fala_na_meia_altura() {
        // Linear, um microfone funcionando quase não mexeria no vidro: medido na
        // captura desta máquina, a fala picoa em 0,09 e é metade da régua.
        assert!((nivel_de(0.09) - 0.58).abs() < 0.01);
        assert_eq!(nivel_de(0.0), 0.0);
        assert_eq!(nivel_de(1.0), 1.0);
        // O que passa do teto do medidor não passa do fim da régua.
        assert_eq!(nivel_de(2.0), 1.0);
        assert_eq!(nivel_de(-1.0), 0.0);
    }

    #[test]
    fn silencio_nao_e_uma_frase_vazia() {
        let zeros = vec![0f32; 48_000];
        assert_eq!(pico(&zeros), 0.0);
        assert!(pico(&zeros) < SEM_SINAL);
        // O fundo de um microfone aberto também não é sinal; uma fala baixa é.
        assert!(pico(&vec![0.0005f32; 1_000]) < SEM_SINAL);
        assert!(pico(&vec![0.02f32; 1_000]) > SEM_SINAL);
    }

    /// Os dois campos caem juntos porque a tela lê os dois. Um «gravando» com a barra
    /// em 0% é a mesma mentira que uma barra parada sem «gravando», e o `ouvindo` não
    /// é enfeite: é o que o veto da folga lê, então deixá-lo aceso veta a folga da voz
    /// para a vida do processo.
    #[test]
    fn fechar_apaga_o_botao_e_o_medidor_juntos() {
        let estado = Estado::default();
        estado.ouvindo.store(true, Ordering::Relaxed);
        estado.nivel.store(nivel_de(0.5).to_bits(), Ordering::Relaxed);
        assert!(estado.ouvindo.load(Ordering::Relaxed));
        estado.fechar();
        assert!(!estado.ouvindo.load(Ordering::Relaxed));
        assert_eq!(estado.nivel.load(Ordering::Relaxed), 0);
        // Fechar duas vezes não é erro: a thread fecha e o `transcrever` fecha depois.
        estado.fechar();
        assert!(!estado.ouvindo.load(Ordering::Relaxed));
    }

    /// O slot ocupado por uma thread que já acabou não segura o botão. Sem isto o
    /// conserto do `ouvindo` trocaria a tela presa por uma recusa presa: o próximo
    /// clique leria `erros.vozEscutaEmCurso` para sempre, e o áudio abandonado — até o
    /// teto de um minuto — ficaria sem caminho para sair.
    #[test]
    fn uma_captura_que_acabou_nao_segura_o_botao() {
        // Sem escuta nenhuma o botão está livre.
        assert!(!segura_o_botao(&None));

        let captura = |fim: Arc<AtomicBool>, handle| Captura {
            parar: Arc::new(AtomicBool::new(false)),
            terminou: fim,
            handle,
        };
        // A thread viva segura o botão: é a recusa de sempre.
        let viva = std::thread::spawn(|| (Vec::new(), 16_000));
        assert!(segura_o_botao(&Some(captura(
            Arc::new(AtomicBool::new(false)),
            viva
        ))));

        // A thread que acabou não segura. O `terminou` é a última palavra dela,
        // escrita antes de ela devolver — a mesma ordem da captura. O `join` não serve
        // aqui porque ele consome o `JoinHandle`, e é o `JoinHandle` que o `Captura`
        // guarda; o que se espera é a palavra da thread pelo canal.
        let fim = Arc::new(AtomicBool::new(false));
        let (avisei, escutei) = std::sync::mpsc::channel();
        let dono = Arc::clone(&fim);
        let acabou = std::thread::spawn(move || {
            dono.store(true, Ordering::Relaxed);
            let _ = avisei.send(());
            (Vec::new(), 16_000)
        });
        escutei.recv().expect("a thread disse a última palavra");
        assert!(!segura_o_botao(&Some(captura(fim, acabou))));
    }

    /// Uma decodificação em voo segura o mesmo lock que o descanso tenta tomar, e o
    /// `try_lock` devolve `WouldBlock`: a vez passa, a instância fica de pé e a
    /// volta fica para o próximo tick.
    ///
    /// Esta é a terceira coluna que a parte 34 disse faltar. `None → false` e
    /// `WouldBlock → false` são indistinguíveis com a cache vazia; aqui a cache é
    /// sabidamente `Some` antes de qualquer descanso — lido na trava e não
    /// presumido —, então um `false` só pode ter vindo do lock, e a cache lida
    /// depois prova que o braço não a esvaziou. Solto o lock, o mesmo braço
    /// derruba o que estava de pé: a testemunha é o par, não uma chamada só.
    ///
    /// Vive neste módulo e não em `voz::testes` porque `recon` é privado dele.
    #[test]
    fn o_wouldblock_passa_a_vez_e_deixa_o_reconhecedor_de_pe() {
        let pastas = pastas_da_dll();
        let raiz = raiz_dos_modelos();
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL vendorizada está ao lado do build");
        let escuta = Escuta::novo(Arc::new(sherpa), Arc::new(Relogio::default()));
        let espec = modelos::encontrar("whisper-tiny").expect("o whisper-tiny está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        let taxa = 16_000u32;
        // Um segundo de senoide a 220 Hz: `decodificar` não tem guarda de áudio
        // antes de `na_cache`, então chega igual e enche a cache sem microfone.
        let amostras: Vec<f32> = (0..taxa)
            .map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / taxa as f32).sin() * 0.2)
            .collect();
        escuta
            .decodificar(&dir, espec, &amostras, taxa)
            .expect("a senoide decodifica e enche a cache");

        let pe = escuta.recon.lock().expect("a trava não está envenenada");
        let de_pe = pe.as_ref().is_some_and(|(aberta, _)| aberta == &dir);
        drop(pe);
        assert!(de_pe, "a decodificação não deixou o reconhecedor na cache");
        // O carimbo do fim do uso (`:263`) é o que reboteia a folga depois de uma
        // vez passada: sem ele o relógio ficaria em zero e o próximo tick não
        // visitaria a voz. Lido aqui porque é a única coluna que separa o
        // «passou a vez» do «ficou de pé para sempre».
        let carimbo = escuta.relogio.usado_em.load(Ordering::Relaxed);
        assert!(carimbo != 0, "a decodificação não carimbou o relógio");

        // O lock seguro por esta thread é a decodificação em voo.
        let em_voo = escuta.recon.lock().expect("a trava não está envenenada");
        let passou = escuta.descansar();
        let cache_apos = em_voo.as_ref().is_some_and(|(aberta, _)| aberta == &dir);
        drop(em_voo);
        let livre = escuta.descansar();
        let vazio = escuta
            .recon
            .lock()
            .expect("a trava não está envenenada")
            .is_none();
        println!(
            "PROBE wouldblock modelo=whisper-tiny cache_antes={de_pe} carimbo={carimbo} \
             passou_a_vez={passou} cache_apos_passar={cache_apos} livre={livre} vazio={vazio}"
        );

        assert!(!passou, "o descanso derrubou um reconhecedor que estava em voo");
        assert!(cache_apos, "o braço passou a vez esvaziando a cache");
        assert!(livre, "solto o lock o mesmo braço não derruba o que estava de pé");
        assert!(vazio, "a cache continuou com a instância depois de cair");
    }

    /// A testemunha do `WouldBlock` com o tick inteiro por trás: uma thread decodifica de
    /// verdade — `decodificar` é quem toma a trava, não a mão do teste — enquanto
    /// `descansar_se_ocioso` bate na porta com a folga vencida, e o que se lê são as três
    /// colunas durante o voo: quanto ele durou, quantas vezes a folga passou a vez, e se o
    /// carimbo sobreviveu a elas. A parte 35 segurou a trava à mão e provou o braço; a
    /// cláusula que ficou em aberto — «a sua frequência e a sua magnitude continuam
    /// desconhecidas» — é a que este teste mede.
    ///
    /// O oráculo é a privacidade do módulo: `recon` é nomeável daqui, e `try_lock` nele
    /// responde «o voo está dentro» sem esperar e sem linha de produção. Nada é batido
    /// antes dele dizer sim, porque uma batida fora do voo cai de verdade, zeraria o
    /// carimbo, e cada `false` seguinte seria um `None` — a ambiguidade que a parte 34
    /// nomeou, aqui eliminada por espera e não por presunção.
    ///
    /// Trinta segundos é o teto que o próprio whisper impõe (`Only waves less than 30
    /// seconds are supported`, dito pela biblioteca no stderr do teste), então esta é a
    /// janela mais larga que o caminho pode ter.
    #[test]
    fn o_tick_passa_a_vez_enquanto_um_voo_segura_o_reconhecedor() {
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("whisper-tiny").expect("whisper-tiny está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o whisper-tiny antes: {}", dir.display());

        let ajustes =
            std::env::temp_dir().join(format!("aether-voz-voo-{}.json", std::process::id()));
        let motor = MotorVoz::novo(&pastas, raiz, ajustes.clone());
        assert!(
            motor.disponivel(),
            "a DLL do sherpa não abriu: {:?}",
            motor.motivo
        );
        let escuta = motor.escuta.as_ref().expect("com DLL há ouvido");

        let taxa = 16_000u32;
        let senoide = |segundos: u32| -> Vec<f32> {
            (0..(taxa * segundos) as usize)
                .map(|i| {
                    (2.0 * std::f32::consts::PI * 220.0 * i as f32 / taxa as f32).sin() * 0.2
                })
                .collect()
        };
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        let piso = mem();
        // Decodificação curta, nesta thread: é ela que põe a instância na cache, para que
        // o `false` do laço não tenha com o que ser confundido.
        escuta
            .decodificar(&dir, espec, &senoide(1), taxa)
            .expect("a senoide de um segundo decodifica e enche a cache");
        let abriu = mem();
        let de_pe = escuta
            .recon
            .lock()
            .expect("a trava não está envenenada")
            .is_some();
        assert!(de_pe, "a decodificação curta não deixou reconhecedor na cache");

        // Amadurece o carimbo. Com a folga vencida, a boca inerte — `aberta` é escrito só
        // pela thread da fala, que nunca rodou aqui — e o ouvido sem captura, o único
        // motivo que sobra para o descanso devolver falso é passar a vez.
        let maduro = crate::agenda::agora_ms() - 2 * FOLGA_VOX.as_millis() as u64;
        motor.relogio.usado_em.store(maduro, Ordering::Relaxed);

        let amostras_voo = senoide(30);
        let mut passos = 0usize;
        let mut cairam = 0usize;
        let mut rearmou = 0usize;
        let mut outros = 0usize;
        let mut fora = 0usize;
        let mut minimo_voo = u64::MAX;
        let mut duracao_ms = 0u128;
        std::thread::scope(|escopo| {
            let dir = &dir;
            let amostras = &amostras_voo;
            // A duração é medida por dentro: o que importa é quanto tempo a trava fica
            // tomada, e o `Instant` desta thread contaria o `spawn`.
            let voo = escopo.spawn(move || {
                let t0 = std::time::Instant::now();
                let saida = escuta.decodificar(dir, espec, amostras, taxa);
                (t0.elapsed().as_millis(), saida)
            });
            loop {
                let dentro = match escuta.recon.try_lock() {
                    Ok(_) => false,
                    Err(std::sync::TryLockError::WouldBlock) => true,
                    Err(std::sync::TryLockError::Poisoned(_)) => {
                        panic!("a trava do reconhecedor está envenenada")
                    }
                };
                if voo.is_finished() {
                    break;
                }
                if !dentro {
                    fora += 1;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
                minimo_voo = minimo_voo.min(mem().residente);
                let antes = motor.relogio.usado_em.load(Ordering::Relaxed);
                let devolveu = motor.descansar_se_ocioso(FOLGA_VOX);
                let depois = motor.relogio.usado_em.load(Ordering::Relaxed);
                if devolveu {
                    cairam += 1;
                } else if antes == maduro && depois == maduro {
                    passos += 1;
                } else if antes == maduro && depois > maduro {
                    // O `tocar()` do fim da decodificação caiu entre as duas leituras do
                    // carimbo: é a cura acontecendo debaixo do laço, não um defeito.
                    rearmou += 1;
                } else {
                    outros += 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let (dentro, saida) = voo.join().expect("a thread do voo não morreu");
            duracao_ms = dentro;
            assert!(
                saida.is_ok(),
                "a decodificação em voo falhou: {}",
                saida.unwrap_err()
            );
        });

        let pos_voo = mem();
        let carimbo = motor.relogio.usado_em.load(Ordering::Relaxed);

        // Amadurece de novo: a mesma folga tem de derrubar o que passou a vez.
        let maduro2 = crate::agenda::agora_ms() - 2 * FOLGA_VOX.as_millis() as u64;
        motor.relogio.usado_em.store(maduro2, Ordering::Relaxed);
        let caiu = motor.descansar_se_ocioso(FOLGA_VOX);
        let descanso = mem();

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.1}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        println!(
            "PROBE tick-voo modelo=whisper-tiny cache_antes={de_pe} passos={passos} \
             cairam={cairam} rearmou={rearmou} outros={outros} fora={fora} \
             duracao={duracao_ms} ms carimbo_maduro={maduro} carimbo_pos_voo={carimbo} \
             avance={} ms piso={}/{}/{} MiB abriu={}/{}/{} MiB minimo_voo={} MiB \
             pos_voo={}/{}/{} MiB caiu={caiu} descanso={}/{}/{} MiB subida={} MiB \
             queda={} MiB queda_privada={} MiB",
            carimbo.saturating_sub(maduro),
            mib(piso.residente),
            mib(piso.privada),
            mib(piso.pico),
            mib(abriu.residente),
            mib(abriu.privada),
            mib(abriu.pico),
            mib(minimo_voo),
            mib(pos_voo.residente),
            mib(pos_voo.privada),
            mib(pos_voo.pico),
            mib(descanso.residente),
            mib(descanso.privada),
            mib(descanso.pico),
            delta(piso.residente, abriu.residente),
            delta(pos_voo.residente, descanso.residente),
            delta(pos_voo.privada, descanso.privada),
        );

        assert_eq!(
            cairam, 0,
            "a folga derrubou um reconhecedor debaixo de uma decodificação em voo"
        );
        assert!(
            passos >= 1,
            "nenhum descanso passou a vez num voo de {duracao_ms} ms com a folga vencida \
             ({fora} oráculos disseram fora antes de o voo acabar)"
        );
        assert_eq!(
            outros, 0,
            "o carimbo se mexeu no meio do voo sem que a folga caísse e sem que o voo o \
             re-carimbasse"
        );
        assert!(
            carimbo > maduro,
            "o fim da decodificação não re-carimbou o relógio: ficou em {carimbo}, \
             o carimbo maduro era {maduro}"
        );
        assert!(
            caiu,
            "passada a vez, a folga nunca mais derrubou o reconhecedor que ficou de pé"
        );
        assert!(
            descanso.privada < pos_voo.privada,
            "o working set caiu e os privados não: aparado do sistema, não descanso"
        );
        assert!(
            !escuta.descansar(),
            "o cache continuou com a instância depois da folga que curou o voo"
        );
        let _ = std::fs::remove_file(&ajustes);
    }
}
