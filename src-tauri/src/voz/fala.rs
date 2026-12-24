//! A fala: o Kokoro sintetiza e o cpal toca.
//!
//! As duas metades correm em ritmos diferentes: gerar uma sentença leva mais
//! tempo que ouvi-la (medido: 8,9 s para 8,1 s de áudio), então esperar o texto
//! inteiro custaria segundos de silêncio antes da primeira sílaba. Em vez disso
//! o sherpa entrega as amostras sentença por sentença num callback, que escreve
//! num buffer sem trava lido pela thread de áudio no ritmo do alto-falante. A
//! voz começa a sair enquanto o resto ainda está sendo gerado.
//!
//! O callback do Windows não pode bloquear nem tomar lock, e o `Stream` do cpal
//! não é `Send`: por isso uma única thread do aplicativo é dona do stream e do
//! modelo, e o que atravessa para ela é só o pedido.

use super::ffi::{ConfigGeracao, ConfigTts, Opaco, Sherpa};
use super::Relogio;
use crate::idiomas::tr;
use crate::state::trava_estado;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Host, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::ffi::{c_float, c_void, CString};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Threads de inferência do sherpa. É a configuração com que a porta de fala
/// pt-BR foi medida: 8,9 s para sintetizar 8,1 s de áudio.
const FILAMENTOS: i32 = 4;

/// Pausa entre sentenças, no valor padrão do próprio sherpa.
const SILÊNCIO: f32 = 0.2;

/// Quantos segundos de áudio cabem no buffer. A geração é mais lenta que a
/// reprodução, então ele raramente enche; isto é a folga para um pico.
const SEGUNDOS_NO_BUFFER: u32 = 4;

/// O que o sherpa aceita de multiplicador de velocidade sem virar ruído. A
/// tela de voz e o `voz.json` usam a mesma faixa: pedir fora dela é recusado
/// na entrada, não corrigido em segredo.
pub const VELOCIDADE_MÍNIMA: f32 = 0.5;
pub const VELOCIDADE_MÁXIMA: f32 = 2.0;

struct Pedido {
    /// Identificador monotônico do que o callback de áudio pode tocar.
    serial: i64,
    dir: PathBuf,
    texto: String,
    sid: i32,
    velocidade: f32,
    /// O mesmo áudio que vai para o alto-falante, gravado para conferência.
    gravar: Option<PathBuf>,
    /// Pedido de soltar o modelo desta pasta, com o cano do acuse. Uma fala tem
    /// `texto` e nenhum acuse; um `largar` é o contrário. Sem ele, apagar um
    /// modelo poderia reescrever o disco enquanto o sherpa ainda o tem aberto.
    ack: Option<Sender<()>>,
}

/// O que o callback de entrega escreve enquanto o sherpa gera. Vive na pilha da
/// thread do sherpa durante a chamada — exatamente o tempo em que o ponteiro
/// que o sherpa recebe vale.
struct Entregador<'a> {
    prod: &'a mut HeapProd<f32>,
    estado: &'a Estado,
    gravado: Option<&'a mut Vec<f32>>,
}

extern "C" fn entregar(
    amostras: *const c_float,
    n: i32,
    _progresso: f32,
    usuario: *mut c_void,
) -> i32 {
    if usuario.is_null() {
        return 0;
    }
    let e = unsafe { &mut *(usuario as *mut Entregador) };
    if e.estado.abortar.load(Ordering::Relaxed) {
        return 0;
    }
    if amostras.is_null() || n <= 0 {
        return 1;
    }
    // O ponteiro do sherpa só é válido durante esta chamada: tudo é copiado.
    let dados = unsafe { std::slice::from_raw_parts(amostras, n as usize) };
    if let Some(gravado) = &mut e.gravado {
        gravado.extend_from_slice(dados);
    }
    let mut escrito = 0usize;
    while escrito < dados.len() {
        if e.estado.abortar.load(Ordering::Relaxed) {
            return 0;
        }
        escrito += e.prod.push_slice(&dados[escrito..]);
        if escrito < dados.len() {
            // O alto-falante ainda não consumiu: em vez de jogar áudio fora,
            // espera. A geração desacelera junto com a reprodução.
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    1
}

/// Estado vivo da fala, lido pela interface e escrito pelas duas threads.
#[derive(Default)]
struct Estado {
    /// Há áudio saindo: gerado agora ou ainda no buffer.
    falando: AtomicBool,
    /// O sherpa está produzindo neste instante.
    gerando: AtomicBool,
    /// Peça de interrupção: vale para a geração em curso e para o buffer.
    abortar: AtomicBool,
    /// O stream morreu (dispositivo trocado) e precisa ser reaberto.
    recriar: AtomicBool,
    /// Serial do áudio que o callback de áudio tem permissão de tocar.
    tocando: AtomicI64,
    /// Serial máximo derrubado por um `parar`: pedidos atrás dele não falam.
    corte: AtomicI64,
    prox: AtomicI64,
    aviso: Mutex<Option<String>>,
    /// A pasta do modelo que está aberto agora, escrita só pela thread do falante. É como o
    /// descanso sabe que há instância para cair sem ter que adivinhar pelo ajuste: trocar de
    /// modelo deixa a instância velha de pé até a próxima fala, e o carimbo do relógio não diz
    /// qual pasta ela é.
    aberta: Mutex<Option<PathBuf>>,
}

impl Estado {
    fn novo() -> Estado {
        Estado {
            prox: AtomicI64::new(1),
            ..Estado::default()
        }
    }

    /// Para de falar agora e esquece o que estava na fila.
    fn parar(&self) {
        self.abortar.store(true, Ordering::Relaxed);
        self.falando.store(false, Ordering::Relaxed);
        self.corte.store(self.prox.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    /// `Option<String>` trocado por atribuição inteira: não há meia frase de
    /// aviso para ficar atrás de um panic, e `erro()` é lido na thread da janela.
    fn avisar(&self, texto: Option<String>) {
        *trava_estado(&self.aviso) = texto;
    }
}

/// O stream e a ponta escritora do buffer. O consumidor vai embora dentro do
/// closure: só a thread de áudio pode tocá-lo. O stream nunca é lido — ele
/// existe para viver tanto quanto o contexto, e cair junto com ele.
struct Contexto {
    _stream: Stream,
    prod: HeapProd<f32>,
    taxa: u32,
}

/// A boca do Aether: uma thread só, dona do modelo e do alto-falante.
pub struct Parlante {
    /// A ponta escritora do canal, presa numa trava só para `send` ser chamado
    /// por uma thread de cada vez. Ela nunca é reescrita depois de `novo`, e é
    /// por isso que a trava recupera do envenenamento: o `Sender` atrás da trava
    /// envenenada é exatamente o mesmo `Sender` de antes — não há valor partido
    /// para descartar, e `send` ou põe o pedido na fila inteiro ou devolve erro.
    pedidos: Mutex<Sender<Pedido>>,
    estado: Arc<Estado>,
    /// O mesmo relógio do `MotorVoz`: quem fala carimba, o descanso lê. Vive nas duas pontas
    /// porque o pedido entra numa thread e o som sai na outra.
    relogio: Arc<Relogio>,
    _thread: JoinHandle<()>,
}

impl Parlante {
    pub(super) fn novo(sherpa: Arc<Sherpa>, relogio: Arc<Relogio>) -> Result<Parlante, String> {
        let (tx, rx) = std::sync::mpsc::channel::<Pedido>();
        let estado = Arc::new(Estado::novo());
        let thread = std::thread::Builder::new()
            .name("aether-fala".to_string())
            .spawn({
                let estado = Arc::clone(&estado);
                let relogio = Arc::clone(&relogio);
                move || administrar(sherpa, rx, estado, relogio)
            })
            .map_err(|e| tr("erros.vozSemThread", &[("detalhe", &e.to_string())]))?;
        Ok(Parlante {
            pedidos: Mutex::new(tx),
            estado,
            relogio,
            _thread: thread,
        })
    }

    /// Fala `texto` com a voz `sid` do modelo em `dir`. Devolve assim que o
    /// pedido entra na fila: a fala em si é assíncrona por natureza.
    pub fn dizer(&self, dir: &Path, texto: &str, sid: i32, velocidade: f32) -> Result<(), String> {
        self.enfileirar(dir, texto, sid, velocidade, None)
    }

    /// Como `dizer`, mas grava no WAV de `destino` exatamente o áudio que passou
    /// pelo buffer. É a prova de que a fala do aplicativo existiu.
    pub fn dizer_e_gravar(
        &self,
        dir: &Path,
        texto: &str,
        sid: i32,
        velocidade: f32,
        destino: &Path,
    ) -> Result<(), String> {
        self.enfileirar(dir, texto, sid, velocidade, Some(destino.to_path_buf()))
    }

    fn enfileirar(
        &self,
        dir: &Path,
        texto: &str,
        sid: i32,
        velocidade: f32,
        gravar: Option<PathBuf>,
    ) -> Result<(), String> {
        let texto = limpar_texto(texto);
        if texto.is_empty() {
            return Err(tr("erros.vozSemTexto", &[]));
        }
        let serial = self.estado.prox.fetch_add(1, Ordering::Relaxed);
        // Carimbar antes de enfileirar fecha o vão entre o pedido e a primeira amostra: sem
        // isto, um descanso caindo nesse intervalo veria `falando` falso com a folga vencida e
        // soltaria a instância de uma frase que acabou de ser pedida.
        self.relogio.tocar();
        self.mandar(Pedido {
            serial,
            dir: dir.to_path_buf(),
            texto,
            sid: sid.max(0),
            velocidade: velocidade.clamp(VELOCIDADE_MÍNIMA, VELOCIDADE_MÁXIMA),
            gravar,
            ack: None,
        })
    }

    /// Solta o modelo desta pasta e espera o acuse da thread que o abriu. É o
    /// que permite apagar o arquivo no Windows: enquanto o sherpa segura a
    /// instância, o disco está ocupado.
    ///
    /// Devolve falso se a thread não respondeu: aí quem chama não apaga nada,
    /// em vez de trocar um arquivo que ainda está em uso.
    pub fn largar(&self, dir: &Path) -> bool {
        self.acuse(dir.to_path_buf(), true)
    }

    /// Solta o modelo que estiver aberto, sem cortar nada: é o descanso da casa, não a mão de
    /// quem apaga um arquivo. O acuse entra na mesma fila das falas, então uma frase pedida
    /// pouco antes é falada até o fim e a instância cai depois — o descanso espera a vez, nunca
    /// interrompe. Devolve falso quando não havia instância nenhuma, quando a thread não
    /// respondeu, ou quando a pasta nomeada deixou de ser a aberta; nos três casos não há o
    /// que contar como devolvido.
    pub fn descansar(&self) -> bool {
        let aberto = {
            let guard = trava_estado(&self.estado.aberta);
            guard.clone()
        };
        match aberto {
            Some(dir) => {
                // O acuse diz que a thread respondeu, não que ela derrubou algo: o ramo de
                // ack devolve o acuse mesmo quando a pasta não é a que está aberta. Contar a
                // resposta como queda zeraria o relógio da casa com o peso ainda na mão.
                self.acuse(dir, false) && trava_estado(&self.estado.aberta).is_none()
            }
            None => false,
        }
    }

    /// O pedido de soltar, com ou sem corte na frente dele. `cortar` é o `parar` de quem vai
    /// apagar o arquivo do disco: ali o áudio em curso já não serve a nada. No descanso não há
    /// o que cortar, e um `parar` na fila jogaria fora a fala que a pessoa acabou de pedir.
    fn acuse(&self, dir: PathBuf, cortar: bool) -> bool {
        if cortar {
            self.estado.parar();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let serial = self.estado.prox.fetch_add(1, Ordering::Relaxed);
        let pedido = Pedido {
            serial,
            dir,
            texto: String::new(),
            sid: 0,
            velocidade: 1.0,
            gravar: None,
            ack: Some(tx),
        };
        if self.mandar(pedido).is_err() {
            return false;
        }
        // Trinta segundos é folga para a frase mais longa que o texto de uma
        // resposta costuma formar; o acuse chega assim que ela termina.
        rx.recv_timeout(Duration::from_secs(30)).is_ok()
    }

    fn mandar(&self, pedido: Pedido) -> Result<(), String> {
        trava_estado(&self.pedidos)
            .send(pedido)
            .map_err(|_| tr("erros.vozFilaFechada", &[]))
    }

    pub fn parar(&self) {
        self.estado.parar();
    }

    pub fn falando(&self) -> bool {
        self.estado.falando.load(Ordering::Relaxed)
    }

    /// O erro da última tentativa, ou None depois de uma que deu certo. Falar é
    /// assíncrono: um alto-falante ausente só se revela aqui.
    pub fn erro(&self) -> Option<String> {
        trava_estado(&self.estado.aviso).clone()
    }
}

/// Abre o alto-falante padrão na taxa que o modelo entrega e monta o buffer.
/// Devolve o stream junto com a ponta escritora; a leitora fica no closure.
fn abrir_stream(host: &Host, estado: &Arc<Estado>, taxa: u32) -> Result<Contexto, String> {
    let device = host
        .default_output_device()
        .ok_or_else(|| tr("erros.vozSemSaida", &[]))?;
    let rb = HeapRb::<f32>::new((taxa * SEGUNDOS_NO_BUFFER) as usize);
    let (prod, mut cons): (HeapProd<f32>, HeapCons<f32>) = rb.split();
    let config = StreamConfig {
        channels: 1,
        sample_rate: taxa,
        buffer_size: BufferSize::Default,
    };

    // Serial do áudio que este closure já adotou. Fica fora do closure de
    // propósito: é memória da thread de áudio, e só ela a lê.
    let mut visto = 0i64;
    let escrita = Arc::clone(estado);
    let stream = device
        .build_output_stream(
            config,
            move |dados: &mut [f32], _info: &cpal::OutputCallbackInfo| {
                if escrita.abortar.load(Ordering::Relaxed) {
                    cons.clear();
                    escrita.falando.store(false, Ordering::Relaxed);
                    dados.fill(0.0);
                    return;
                }
                let tocando = escrita.tocando.load(Ordering::Relaxed);
                if tocando != visto {
                    // Começou outra fala: o que sobrou da anterior é descartado.
                    cons.clear();
                    visto = tocando;
                }
                let ouvidos = cons.pop_slice(dados);
                dados[ouvidos..].fill(0.0);
                if ouvidos == 0 && !escrita.gerando.load(Ordering::Relaxed) {
                    // Buffer vazio e geração terminada: acabou de falar.
                    escrita.falando.store(false, Ordering::Relaxed);
                }
            },
            {
                let aviso = Arc::clone(estado);
                move |err: cpal::Error| {
                    // O Windows corta o stream quando o dispositivo padrão muda.
                    // A thread reabre antes da próxima fala; o motivo fica à
                    // mostra para o usuário entender por que a voz parou.
                    aviso.recriar.store(true, Ordering::Relaxed);
                    aviso.falando.store(false, Ordering::Relaxed);
                    aviso.avisar(Some(tr(
                        "erros.vozStreamInterrompido",
                        &[("detalhe", &err.to_string())],
                    )));
                }
            },
            None,
        )
        .map_err(|e| {
            tr(
                "erros.vozNaoAbrirSaida",
                &[("detalhe", &e.to_string()), ("taxa", &taxa.to_string())],
            )
        })?;
    stream
        .play()
        .map_err(|e| tr("erros.vozNaoTocar", &[("detalhe", &e.to_string())]))?;
    Ok(Contexto {
        _stream: stream,
        prod,
        taxa,
    })
}

/// Monta a configuração do Kokoro a partir dos arquivos do modelo. Os CStrings
/// vivem enquanto o sherpa copia os caminhos, ou seja, só aqui dentro.
fn montar_tts(sherpa: &Sherpa, dir: &Path) -> Result<Opaco, String> {
    for nome in [
        "model.int8.onnx",
        "voices.bin",
        "tokens.txt",
        "espeak-ng-data/pt_dict",
    ] {
        if !dir.join(nome).is_file() {
            return Err(tr(
                "erros.vozModeloIncompleto",
                &[("arquivo", nome), ("pasta", &dir.display().to_string())],
            ));
        }
    }
    let caminho = |nome: &str| -> CString {
        CString::new(dir.join(nome).to_string_lossy().replace('\0', ""))
            .expect("um caminho sem nulo interno")
    };
    let modelo = caminho("model.int8.onnx");
    let vozes = caminho("voices.bin");
    let tokens = caminho("tokens.txt");
    let dados = caminho("espeak-ng-data");
    let idioma = CString::new("pt-br").expect("constante sem nulo");
    let provedor = CString::new("cpu").expect("constante sem nulo");

    // Kokoro é um dos muitos backends deste config: o resto precisa chegar
    // zerado para o sherpa entender qual modelo é o usado.
    let mut config: ConfigTts = unsafe { std::mem::zeroed() };
    config.model.num_threads = FILAMENTOS;
    config.model.provider = provedor.as_ptr();
    config.model.kokoro.model = modelo.as_ptr();
    config.model.kokoro.voices = vozes.as_ptr();
    config.model.kokoro.tokens = tokens.as_ptr();
    config.model.kokoro.data_dir = dados.as_ptr();
    config.model.kokoro.lang = idioma.as_ptr();
    config.model.kokoro.length_scale = 1.0;
    config.max_num_sentences = 2;
    config.silence_scale = SILÊNCIO;

    sherpa
        .novo_tts(&config)
        .ok_or_else(|| tr("erros.vozNaoCriou", &[("pasta", &dir.display().to_string())]))
}

fn administrar(sherpa: Arc<Sherpa>, rx: Receiver<Pedido>, estado: Arc<Estado>, relogio: Arc<Relogio>) {
    let host = cpal::default_host();
    let mut contexto: Option<Contexto> = None;
    // A instância do modelo fica aberta entre as falas: abrí-la leva ~1 s e só
    // troca quando o modelo em disco é outro.
    let mut instancia: Option<Opaco> = None;
    let mut pasta_aberta = PathBuf::new();
    let mut taxa_aberta = 0u32;

    for pedido in rx.iter() {
        // Um `largar` não é fala: ele passa antes do corte, porque soltar o
        // modelo depois de um "parar" continua sendo necessário.
        if let Some(ack) = pedido.ack {
            if pasta_aberta == pedido.dir {
                if let Some(velho) = instancia.take() {
                    sherpa.destruir_tts(velho);
                }
                pasta_aberta = PathBuf::new();
                taxa_aberta = 0;
                *trava_estado(&estado.aberta) = None;
            }
            let _ = ack.send(());
            continue;
        }
        if pedido.serial <= estado.corte.load(Ordering::Relaxed) {
            continue;
        }

        if instancia.is_none() || pasta_aberta != pedido.dir {
            if let Some(velho) = instancia.take() {
                sherpa.destruir_tts(velho);
            }
            match montar_tts(&sherpa, &pedido.dir) {
                Ok(nova) => {
                    taxa_aberta = sherpa.taxa_de_amostragem(nova) as u32;
                    pasta_aberta = pedido.dir.clone();
                    *trava_estado(&estado.aberta) = Some(pedido.dir.clone());
                    instancia = Some(nova);
                }
                Err(e) => {
                    estado.avisar(Some(e));
                    continue;
                }
            }
        }
        let Some(opaco) = instancia else { continue };
        let taxa = taxa_aberta;

        let reabrir = contexto
            .as_ref()
            .is_none_or(|c| c.taxa != taxa || estado.recriar.load(Ordering::Relaxed));
        if reabrir {
            // Soltar o stream antigo antes de abrir o novo: o alto-falante é um
            // recurso exclusivo por vez.
            contexto = None;
            match abrir_stream(&host, &estado, taxa) {
                Ok(novo) => contexto = Some(novo),
                Err(e) => {
                    estado.avisar(Some(e));
                    continue;
                }
            }
            estado.recriar.store(false, Ordering::Relaxed);
        }
        let Some(contexto) = contexto.as_mut() else { continue };

        let texto = CString::new(pedido.texto.replace('\0', ""))
            .expect("o texto limpo não tem nulo interno");
        let geracao = ConfigGeracao {
            silence_scale: SILÊNCIO,
            speed: pedido.velocidade,
            sid: pedido.sid,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps: 0,
            extra: null(),
        };

        let mut gravado: Option<Vec<f32>> = pedido.gravar.as_ref().map(|_| Vec::new());
        // A ordem importa: o serial muda antes de `abortar` cair, para que o
        // callback de áudio limpe o buffer velho assim que puder voltar.
        estado.tocando.store(pedido.serial, Ordering::Relaxed);
        estado.abortar.store(false, Ordering::Relaxed);
        estado.gerando.store(true, Ordering::Relaxed);
        estado.falando.store(true, Ordering::Relaxed);
        estado.avisar(None);

        // O bloco delimita o empréstimo: `envio` só existe enquanto o sherpa
        // pode chamá-lo, e o produtor volta para o contexto quando ele sai.
        let saiu = {
            let mut envio = Entregador {
                prod: &mut contexto.prod,
                estado: &estado,
                gravado: gravado.as_mut(),
            };
            unsafe {
                sherpa.falar(
                    opaco,
                    &texto,
                    &geracao,
                    Some(entregar),
                    &mut envio as *mut Entregador as *mut c_void,
                )
            }
        };
        estado.gerando.store(false, Ordering::Relaxed);

        if !saiu {
            estado.falando.store(false, Ordering::Relaxed);
            let trecho: String = pedido.texto.chars().take(80).collect();
            estado.avisar(Some(tr("erros.vozNaoSintetizou", &[("texto", &trecho)])));
        } else if let (Some(destino), Some(amostras)) = (&pedido.gravar, &gravado) {
            if sherpa.escrever_wav(amostras, taxa as i32, destino) == 0 {
                estado.avisar(Some(tr(
                    "erros.vozFalhaWav",
                    &[("caminho", &destino.display().to_string())],
                )));
            }
        }
        // Fim do uso, não fim da fila: a folga conta daqui, e uma fala em curso já foi barrada
        // pelo `falando` que o descanso lê antes de decidir.
        relogio.tocar();
    }

    if let Some(velho) = instancia.take() {
        sherpa.destruir_tts(velho);
    }
    // O contexto cai aqui, nesta thread: o stream não pode ser solto de fora.
    drop(contexto);
    estado.falando.store(false, Ordering::Relaxed);
    estado.gerando.store(false, Ordering::Relaxed);
}

/// O texto que o modelo lê. Uma resposta do assistente vem em markdown: cercas
/// de código, ênfase e links não são fala, e ler "asterisco asterisco" seria o
/// oposto de uma voz natural.
pub fn limpar_texto(texto: &str) -> String {
    // Blocos alternados: os de índice par estão fora das cercas de código.
    let sem_cercas: String = texto
        .split("```")
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
        .map(|(_, parte)| parte)
        .collect();
    let sem_marcas: String = sem_cercas
        .chars()
        .filter(|c| !matches!(c, '`' | '*' | '_' | '#' | '|'))
        .collect();
    let limpo = remover_urls(&sem_marcas)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if limpo.is_empty() {
        return String::new();
    }
    // Sem pontuação final o espeak emenda a frase na próxima e corta a
    // entonação da última palavra.
    if matches!(
        limpo.chars().next_back(),
        Some('.' | '!' | '?' | ':' | ';' | '…')
    ) {
        limpo
    } else {
        format!("{limpo}.")
    }
}

/// `[rótulo](http://url)` vira `rótulo`; o que não tem a forma de um link fica
/// como está.
fn remover_urls(texto: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut resto = texto.chars().peekable();
    while let Some(c) = resto.next() {
        if c != '[' {
            saida.push(c);
            continue;
        }
        let mut rotulo = String::new();
        let mut fechou = false;
        for d in resto.by_ref() {
            if d == ']' {
                fechou = true;
                break;
            }
            rotulo.push(d);
        }
        if !fechou {
            // Colchetes sem fechamento não são um link: devolve como veio.
            saida.push('[');
            saida.push_str(&rotulo);
            continue;
        }
        if resto.peek() == Some(&'(') {
            resto.next();
            let mut abertos = 1usize;
            for d in resto.by_ref() {
                match d {
                    '(' => abertos += 1,
                    ')' => {
                        abertos -= 1;
                        if abertos == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        saida.push_str(&rotulo);
    }
    saida
}

#[cfg(test)]
mod testes {
    use super::*;
    use super::super::{modelos, pastas_da_dll, raiz_dos_modelos, FOLGA_VOX, MotorVoz};

    #[test]
    fn cercas_de_codigo_nao_sao_faladas() {
        let limpo = limpar_texto("Rodo o teste:\n```rust\nfn main() {}\n```\nPronto.");
        assert_eq!(limpo, "Rodo o teste: Pronto.");
    }

    #[test]
    fn o_rotulo_de_um_link_fica_e_a_url_sai() {
        assert_eq!(
            limpar_texto("Veja [a documentação](https://example.com/aether)."),
            "Veja a documentação."
        );
    }

    #[test]
    fn enfase_e_tabela_desaparecem() {
        assert_eq!(limpar_texto("**oi** _tudo_ | bem |"), "oi tudo bem.");
    }

    #[test]
    fn a_prosa_acabada_em_ponto_nao_ganha_nada() {
        assert_eq!(limpar_texto("Já terminei."), "Já terminei.");
        assert_eq!(limpar_texto("Só uma pergunta?"), "Só uma pergunta?");
    }

    #[test]
    fn texto_que_nao_e_fala_devolve_vazio() {
        assert!(limpar_texto("   \n  ").is_empty());
        assert!(limpar_texto("```\ncódigo\n```").is_empty());
    }

    #[test]
    fn colchetes_sem_fechamento_continam_no_texto() {
        assert_eq!(limpar_texto("item [opcional"), "item [opcional.");
    }

    /// A banda da boca medida de unidade. `montar_tts` (`:399`) e `destruir_tts`
    /// são exatamente as duas chamadas com que a thread abre e solta o Kokoro
    /// (`:475` e `:458`), e nada daqui passa por `abrir_stream`: o número é o peso
    /// do modelo, não o do alto-falante. Monta duas vezes porque a parte 36 mostrou
    /// que a ordem do processo entra na conta, e o que se procura é a banda, não um
    /// número só. As magnitudes só valem em corrida isolada: dentro do suite os testes
    /// correm juntos, o piso chega sujo do que os outros ainda seguram, e a segunda
    /// montagem pode cair abaixo da primeira porque foi a devolução de outro teste que
    /// aconteceu debaixo dela. `valida` diz qual dos dois casos se está lendo, e nada
    /// aqui é asserção enquanto ela for falsa.
    #[test]
    fn a_boca_de_pe_custa_mais_que_o_disco_e_a_maioria_volta() {
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o Kokoro antes: {}", dir.display());

        // O disco lido arquivo por arquivo, não a tabela: são os quatro que
        // `montar_tts` exige antes de chamar o sherpa.
        let disco: u64 = ["model.int8.onnx", "voices.bin", "tokens.txt", "espeak-ng-data/pt_dict"]
            .iter()
            .map(|nome| std::fs::metadata(dir.join(nome)).map(|m| m.len()).unwrap_or(0))
            .sum();
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL do sherpa abre");
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        // O piso é lido depois de abrir a DLL de propósito: é o que a parte 34
        // estabeleceu — as duas bibliotecas estão no piso, não na banda.
        let piso = mem();
        // Válida é a corrida em que o processo ainda está vazio: isolado, o piso mediu
        // 13,4 MiB aqui e 13,7-13,9 nas partes 34 e 36. Com outro teste de peso no ar,
        // as leituras contam o vizinho e não a boca.
        let valida = piso.residente < 40 * 1_048_576 && piso.pico < 60 * 1_048_576;
        let antes = std::time::Instant::now();
        let um = montar_tts(&sherpa, &dir).expect("o Kokoro monta");
        let ms_um = antes.elapsed().as_millis();
        let abriu_um = mem();
        let taxa = sherpa.taxa_de_amostragem(um);
        sherpa.destruir_tts(um);
        let solto_um = mem();

        let antes = std::time::Instant::now();
        let dois = montar_tts(&sherpa, &dir).expect("o Kokoro monta uma segunda vez");
        let ms_dois = antes.elapsed().as_millis();
        let abriu_dois = mem();
        sherpa.destruir_tts(dois);
        let solto_dois = mem();

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.1}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        let subida_um = abriu_um.residente.saturating_sub(piso.residente);
        let volta_um = abriu_um.residente.saturating_sub(solto_um.residente);
        let subida_dois = abriu_dois.residente.saturating_sub(solto_um.residente);
        let volta_dois = abriu_dois.residente.saturating_sub(solto_dois.residente);
        // Razão sem zero no denominador: `n/d` é lido como «não medido», não como infinito.
        let pct = |tomado: u64, devolvido: u64| -> String {
            if tomado == 0 {
                "n/d".to_string()
            } else {
                format!("{:.1}", 100.0 * devolvido as f64 / tomado as f64)
            }
        };
        println!(
            "PROBE boca-unidade modelo=kokoro-ptbr valida={valida} disco={disco} MiB \
             taxa={taxa} Hz ms1={ms1} ms2={ms2} piso={piso_r}/{piso_p}/{piso_k} \
             abriu1={a1r}/{a1p}/{a1k} subida1={sub1} devolvido1={vol1} residuo1={res1} \
             solto1={s1r}/{s1p}/{s1k} abriu2={a2r}/{a2p}/{a2k} subida2={sub2} \
             devolvido2={vol2} residuo2={res2} solto2={s2r}/{s2p}/{s2k} \
             vez_disco={vez1} vez_montado={vez2} devolvido_pct={pct1} devolvido_pct2={pct2}",
            disco = mib(disco),
            ms1 = ms_um,
            ms2 = ms_dois,
            piso_r = mib(piso.residente),
            piso_p = mib(piso.privada),
            piso_k = mib(piso.pico),
            a1r = mib(abriu_um.residente),
            a1p = mib(abriu_um.privada),
            a1k = mib(abriu_um.pico),
            sub1 = delta(piso.residente, abriu_um.residente),
            vol1 = format!("{:.1}", volta_um as f64 / 1_048_576.0),
            res1 = delta(piso.residente, solto_um.residente),
            s1r = mib(solto_um.residente),
            s1p = mib(solto_um.privada),
            s1k = mib(solto_um.pico),
            a2r = mib(abriu_dois.residente),
            a2p = mib(abriu_dois.privada),
            a2k = mib(abriu_dois.pico),
            sub2 = delta(solto_um.residente, abriu_dois.residente),
            vol2 = format!("{:.1}", volta_dois as f64 / 1_048_576.0),
            res2 = delta(piso.residente, solto_dois.residente),
            s2r = mib(solto_dois.residente),
            s2p = mib(solto_dois.privada),
            s2k = mib(solto_dois.pico),
            vez1 = format!("{:.2}", subida_um as f64 / disco as f64),
            vez2 = format!("{:.2}", abriu_um.residente as f64 / disco as f64),
            pct1 = pct(subida_um, volta_um),
            pct2 = pct(subida_dois, volta_dois),
        );

        assert_eq!(
            taxa, 24_000,
            "o Kokoro multi-lang entrega {taxa} Hz: a instância que abriu não é a do catálogo"
        );
        if !valida {
            println!(
                "PROBE boca-unidade SALTO das magnitudes: o piso veio em {} MiB com \
                 {} MiB de pico, que é o peso de outro teste ainda na mão — a banda se \
                 lê nas corridas isoladas",
                mib(piso.residente),
                mib(piso.pico),
            );
            return;
        }

        // Daqui em diante é corrida limpa, e a banda é asserção.
        assert!(
            subida_um > 0,
            "o Kokoro abriu sem mexer no working set: {} MiB contra {} MiB",
            mib(abriu_um.residente),
            mib(piso.residente)
        );
        assert!(
            subida_um > disco,
            "a boca de pé não passou o seu próprio disco: {} MiB contra {} MiB",
            mib(subida_um),
            mib(disco)
        );
        assert!(
            solto_um.residente < abriu_um.residente,
            "soltar a instância não devolveu working set nenhum"
        );
        assert!(
            solto_um.privada < abriu_um.privada,
            "o working set caiu e os privados não: aparado do sistema, não descanso"
        );
        assert!(
            subida_dois > 0,
            "a segunda montagem não pesou nada sobre a devolução da primeira"
        );
        assert!(
            solto_dois.residente < abriu_dois.residente,
            "a segunda montagem não devolveu nada, e a banda não é uma banda"
        );
        assert!(
            solto_dois.privada < abriu_dois.privada,
            "na segunda montagem os privados ficaram onde estavam: aparado, não descanso"
        );
    }

    /// O braço da boca no descanso da casa conta «a thread respondeu» como «a
    /// instância caiu». A thread está de pé, o Kokoro nunca abriu nesta instância,
    /// e a pasta é nomeada por fora: o ramo de ack (`:455-465`) não acha a pasta
    /// aberta, não derruba nada, e mesmo assim o acuse volta — e `caiu` fica
    /// verdadeiro, e `mod.rs:463` zera o relógio com a casa cheia de peso alheio.
    #[test]
    fn o_acuse_da_boca_nao_prova_que_a_boca_caiu() {
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        let ajustes =
            std::env::temp_dir().join(format!("aether-voz-boca-{}.json", std::process::id()));
        let motor = MotorVoz::novo(&pastas, raiz, ajustes.clone());
        assert!(
            motor.disponivel(),
            "a DLL do sherpa não abriu: {:?}",
            motor.motivo
        );
        let parlante = motor.parlante.as_ref().expect("com DLL há boca");

        // (A) Nada nomeado, nada cai: este falso já é o contrato das trinta e seis
        // passagens e é ele que separa o braço do ack do braço do vazio.
        assert!(
            trava_estado(&parlante.estado.aberta).is_none(),
            "a boca nasceu com uma pasta nomeada"
        );
        let vazio = parlante.descansar();

        // (B) Uma pasta nomeada que a thread nunca abriu. O acuse volta porque a
        // thread está viva; derrubar ela não derruba nada, porque não há instância.
        *trava_estado(&parlante.estado.aberta) = Some(dir.clone());
        let inicio = std::time::Instant::now();
        let caiu = parlante.descansar();
        let volta = inicio.elapsed();
        let nomeada = trava_estado(&parlante.estado.aberta).clone();

        // (C) A consequência na entrada de produção: com o carimbo maduro, um `true`
        // daqui derruba o relógio e `hora_de_esfriar` (`memoria.rs:150`) para de
        // visitar a voz até alguém carimbar de novo.
        let agora = crate::agenda::agora_ms();
        motor
            .relogio
            .usado_em
            .store(agora - 2 * FOLGA_VOX.as_millis() as u64, Ordering::Relaxed);
        let folga = motor.descansar_se_ocioso(FOLGA_VOX);
        let carimbo = motor.relogio.usado_em.load(Ordering::Relaxed);
        let nomeada_depois = trava_estado(&parlante.estado.aberta).clone();

        // (D) A fila fechada: os dois braços têm de dizer falso, senão `largar`
        // libera apagar um arquivo que o sherpa ainda tem na mão.
        let (morta, ouvinte) = std::sync::mpsc::channel::<Pedido>();
        drop(ouvinte);
        *trava_estado(&parlante.pedidos) = morta;
        let largo_fechado = parlante.largar(&dir);
        let descanso_fechado = parlante.descansar();

        println!(
            "PROBE boca-acuse vazio={vazio} descanso={caiu} volta={} ms nomeada_apos={:?} \
             folga={folga} carimbo_pos={carimbo} fila_fechada_descanso={descanso_fechado} \
             fila_fechada_largar={largo_fechado}",
            volta.as_millis(),
            nomeada.as_ref().map(|p| p.display().to_string()),
        );
        let _ = std::fs::remove_file(&ajustes);

        assert!(!vazio, "sem pasta nomeada o descanso da boca devolveu verdadeiro");
        assert!(
            volta.as_millis() < 2_000,
            "o acuse levou {volta:?}: aqui o falso pode ser o timeout de trinta segundos, \
             não uma resposta"
        );
        assert!(
            !caiu,
            "o ack de uma pasta que a thread nunca abriu contou como instância derrubada"
        );
        assert_eq!(
            nomeada.as_deref(),
            Some(dir.as_path()),
            "um descanso que não derrubou nada desnomeou a pasta aberta"
        );
        assert!(
            !folga,
            "`descansar_se_ocioso` devolveu verdadeiro sem instância alguma (`mod.rs:445`)"
        );
        assert_ne!(
            carimbo, 0,
            "um acuse sem instância zerou o relógio da casa com a boca nomeada"
        );
        assert_eq!(
            nomeada_depois, nomeada,
            "a folga mexeu na pasta nomeada sem haver o que derrubar"
        );
        assert!(
            !descanso_fechado && !largo_fechado,
            "com a fila fechada o descanso disse {descanso_fechado} e o largar disse {largo_fechado}"
        );
    }

    /// O que o callback de medição ajunta. Vive na pilha do teste durante a chamada,
    /// que é exatamente o tempo em que o ponteiro entregue ao sherpa vale — a invariante
    /// que `ffi.rs:516-519` escreve e que a produção respeita com o bloco de `:534-549`.
    #[derive(Default)]
    struct Coleta {
        amostras: Vec<f32>,
        blocos: u32,
        vazios: u32,
        maior_bloco: usize,
        /// O progresso de cada bloco, na ordem: é a única pista que o campo dá.
        progs: Vec<f32>,
        pico: f32,
        thread: Option<std::thread::ThreadId>,
        /// Em que bloco devolver zero; zero quer dizer «até o fim».
        cortar_em: u32,
        /// Leituras do processo feitas com a geração em curso: a do primeiro bloco, a
        /// última, e o maior residente visto entre elas.
        voo1: Option<crate::ai::alojamento::MemoriaProcesso>,
        voo: Option<crate::ai::alojamento::MemoriaProcesso>,
        maior_voo: u64,
    }

    /// Um callback que só ajunta `f32` num `Vec`. Não abre alto-falante, não toca
    /// anel nenhum, e por isso mede a síntesa sola: o peso que a produção tem no
    /// `Entregador` (`:66`) — o `HeapProd` do cpal e as esperas de 2 ms — fica fora.
    extern "C" fn ajuntar(
        amostras: *const c_float,
        n: i32,
        progresso: f32,
        usuario: *mut c_void,
    ) -> i32 {
        if usuario.is_null() {
            return 0;
        }
        let c = unsafe { &mut *(usuario as *mut Coleta) };
        c.blocos += 1;
        c.thread = Some(std::thread::current().id());
        c.progs.push(progresso);
        if amostras.is_null() || n <= 0 {
            c.vazios += 1;
            return 1;
        }
        // O ponteiro do sherpa só é válido durante esta chamada: tudo é copiado.
        let dados = unsafe { std::slice::from_raw_parts(amostras, n as usize) };
        c.maior_bloco = c.maior_bloco.max(dados.len());
        c.amostras.extend_from_slice(dados);
        for a in dados {
            let v = a.abs();
            if v > c.pico {
                c.pico = v;
            }
        }
        if let Some(m) = crate::ai::alojamento::memoria_do_processo() {
            if m.residente > c.maior_voo {
                c.maior_voo = m.residente;
            }
            if c.blocos == 1 {
                c.voo1 = Some(m);
            }
            c.voo = Some(m);
        }
        // A cláusula que o documento de `CallbackAudio` (`ffi.rs:150-151`) enuncia e
        // que nenhuma passagem deste registro tinha testemunhado.
        if c.cortar_em != 0 && c.blocos >= c.cortar_em {
            return 0;
        }
        1
    }

    /// O que uma frase custa por cima do modelo, medido em silêncio — a metade que a
    /// parte 37 deixou de fora de propósito. O alvo tem nome: a diferença entre os
    /// 161,0-162,1 MiB que aquela devolveu e os 237,2/283,1 que a parte 30 leu em
    /// `aether.exe` com uma frase falada de verdade, ~76 MiB de working set e ~100 de
    /// privados. Nada daqui fala no alto-falante: `Sherpa::falar` (`ffi.rs:520`) entrega
    /// os blocos ao callback que o chamador dá e é o chamador que decide o que fazer com
    /// eles; a produção escolhe o anel do cpal (`:66`), aqui um `Vec` ajunta `f32` e mais
    /// nada, e `abrir_stream` (`:326`) não é chamado por caminho algum deste teste. A rota
    /// com som foi recusada pela pessoa duas vezes e não foi tomada.
    ///
    /// Três casos: (A) a frase inteira, com o processo lido antes, dentro do callback e
    /// depois; (B) o mesmo texto devolvendo zero no primeiro bloco, que é a cláusula de
    /// `ffi.rs:150-151` testemunhada pela primeira vez no registro; (C) a mesma frase
    /// outra vez, para ler se o custo é teto pago uma vez ou degrau por mensagem — a
    /// pergunta que a parte 37 deixou em aberto ao montar duas vezes e não falar duas.
    /// As magnitudes só valem em corrida isolada, pelo mesmo motivo da banda da boca:
    /// dentro do suite o piso chega sujo do que os outros testes ainda seguram.
    #[test]
    fn a_sintese_de_unidade_pesa_acima_do_modelo_e_o_zero_do_callback_corta() {
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o Kokoro antes: {}", dir.display());
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL do sherpa abre");
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        let piso = mem();
        let valida = piso.residente < 40 * 1_048_576 && piso.pico < 60 * 1_048_576;
        let tts = montar_tts(&sherpa, &dir).expect("o Kokoro monta");
        let abriu = mem();
        let taxa = sherpa.taxa_de_amostragem(tts);

        // A frase exata que o teste ignorado da janela fala (`mod.rs:1079`), com os
        // valores do `voz.json` desta máquina — sid 42, velocidade 1.0 — e o `SILÊNCIO`
        // de sempre: o que se compara com os 237,2/283,1 da parte 30 é a mesma prosa,
        // não uma prosa do tamanho parecido.
        let frase = "Boa tarde. Eu escolho a minha voz e falo por aqui.";
        let texto = CString::new(frase).expect("a frase não tem nulo interno");
        let geracao = ConfigGeracao {
            silence_scale: SILÊNCIO,
            speed: 1.0,
            sid: 42,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps: 0,
            extra: null(),
        };
        let quem = std::thread::current().id();

        // (A) A frase inteira, com o working set lido antes, durante e depois.
        let mut cheio = Coleta::default();
        let inicio = std::time::Instant::now();
        // O bloco delimita o empréstimo, como em `:534`: `cheio` só vale enquanto o
        // sherpa pode chamá-lo, e isto é lido antes de `falar` retornar.
        let saiu = {
            let alvo = &mut cheio as *mut Coleta;
            unsafe { sherpa.falar(tts, &texto, &geracao, Some(ajuntar), alvo as *mut c_void) }
        };
        let ms_cheio = inicio.elapsed().as_millis();
        let com_amostras = mem();
        let n = cheio.amostras.len();
        // Soltar o `Vec` antes de desmontar separa o peso das amostras do peso da
        // biblioteca: os dois caem em momentos diferentes e a folha precisa dizer qual.
        drop(std::mem::take(&mut cheio.amostras));
        let pos_soltar = mem();

        // (B) O mesmo texto cortado no primeiro bloco.
        let mut curto = Coleta { cortar_em: 1, ..Coleta::default() };
        let inicio = std::time::Instant::now();
        let saiu_curto = {
            let alvo = &mut curto as *mut Coleta;
            unsafe {
                sherpa.falar(tts, &texto, &geracao, Some(ajuntar), alvo as *mut c_void)
            }
        };
        let ms_curto = inicio.elapsed().as_millis();
        let n_curto = curto.amostras.len();
        let blocos_curto = curto.blocos;
        let pos_corte = mem();
        drop(curto.amostras);

        // (C) A mesma frase uma segunda vez no mesmo modelo: se o degrau da primeira é
        // arena de inferência, a segunda não tem de subir nada; se é por frase, a casa
        // ganha ~60 MiB por mensagem falada e só os perde no descanso.
        let antes_dois = mem();
        let mut de_novo = Coleta::default();
        let inicio = std::time::Instant::now();
        let saiu_dois = {
            let alvo = &mut de_novo as *mut Coleta;
            unsafe {
                sherpa.falar(tts, &texto, &geracao, Some(ajuntar), alvo as *mut c_void)
            }
        };
        let ms_dois = inicio.elapsed().as_millis();
        let n_dois = de_novo.amostras.len();
        let topo_dois = de_novo.maior_voo;
        drop(de_novo.amostras);
        let com_dois = mem();

        sherpa.destruir_tts(tts);
        let desmontado = mem();

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.1}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        let pct = |tomado: u64, devolvido: u64| -> String {
            if tomado == 0 {
                "n/d".to_string()
            } else {
                format!("{:.1}", 100.0 * devolvido as f64 / tomado as f64)
            }
        };
        let voo = cheio.voo.unwrap_or(crate::ai::alojamento::MemoriaProcesso {
            residente: 0,
            pico: 0,
            privada: 0,
        });
        // O topo da geração: o maior residente que o callback viu, que pode ser o da
        // última leitura. O custo é o que ele tem acima do modelo montado.
        let topo = voo.residente.max(cheio.maior_voo);
        let topo_p = voo.privada;
        let um_bloco = cheio.voo1.unwrap_or(voo);
        let progs = cheio
            .progs
            .iter()
            .map(|p| format!("{:.2}", p))
            .collect::<Vec<_>>()
            .join(",");
        let custo = topo.saturating_sub(abriu.residente);
        let custo_p = topo_p.saturating_sub(abriu.privada);
        let segundos = n as f64 / taxa.max(1) as f64;
        println!(
            "PROBE fala-unidade modelo=kokoro-ptbr valida={valida} taxa={taxa} Hz \
             blocos={blocos} vazios={vazios} maior_bloco={maior} amostras={n} \
             segundos={seg} ms={ms_cheio} vez_rt={rt} pico_audio={pa} progresso={progs} \
             mesma_thread={mesma} saiu={saiu}",
            blocos = cheio.blocos,
            vazios = cheio.vazios,
            maior = cheio.maior_bloco,
            seg = format!("{:.2}", segundos),
            rt = format!("{:.2}", ms_cheio as f64 / (segundos * 1000.0).max(1.0)),
            pa = format!("{:.3}", cheio.pico),
            mesma = cheio.thread == Some(quem),
        );
        println!(
            "PROBE fala-memoria piso={piso_r}/{piso_p}/{piso_k} abriu={abriu_r}/{abriu_p}/{abriu_k} \
             voo1={w1} bloco1={b1} voo={voo_r}/{voo_p}/{voo_k} voo_max={vmax} \
             com_amostras={com_r}/{com_p}/{com_k} pos_soltar={sol_r}/{sol_p}/{sol_k} \
             desmontado={des_r}/{des_p}/{des_k} custo={custo} custo_priv={custo_p} \
             volta_do_vec={vec} custo_seg={cs} alvo_p30=+76/+100",
            piso_r = mib(piso.residente),
            piso_p = mib(piso.privada),
            piso_k = mib(piso.pico),
            abriu_r = mib(abriu.residente),
            abriu_p = mib(abriu.privada),
            abriu_k = mib(abriu.pico),
            w1 = mib(um_bloco.residente),
            b1 = delta(abriu.residente, um_bloco.residente),
            voo_r = mib(voo.residente),
            voo_p = mib(voo.privada),
            voo_k = mib(voo.pico),
            vmax = mib(cheio.maior_voo),
            com_r = mib(com_amostras.residente),
            com_p = mib(com_amostras.privada),
            com_k = mib(com_amostras.pico),
            sol_r = mib(pos_soltar.residente),
            sol_p = mib(pos_soltar.privada),
            sol_k = mib(pos_soltar.pico),
            des_r = mib(desmontado.residente),
            des_p = mib(desmontado.privada),
            des_k = mib(desmontado.pico),
            custo = delta(abriu.residente, topo),
            custo_p = delta(abriu.privada, topo_p),
            vec = delta(com_amostras.residente, pos_soltar.residente),
            cs = format!("{:+.1}", (topo as i64 - abriu.residente as i64) as f64 / 1_048_576.0
                / segundos.max(0.01)),
        );
        println!(
            "PROBE fala-corte saiu={saiu_curto} blocos={blocos_curto} amostras={n_curto} \
             ms={ms_curto} devolvido_pct={pc} pos_corte={pc_r}/{pc_p}/{pc_k} \
             resido_do_corte={rc}",
            pc = pct(n.max(1) as u64, n_curto as u64),
            pc_r = mib(pos_corte.residente),
            pc_p = mib(pos_corte.privada),
            pc_k = mib(pos_corte.pico),
            rc = delta(abriu.residente, pos_corte.residente),
        );
        println!(
            "PROBE fala-repete saiu={saiu_dois} blocos={b2} amostras={n_dois} ms={ms_dois} \
             antes={a2}/{a2p} topo={t2}/{t2p} com={c2}/{c2p} desvio={dv} \
             sobre_montado={sub1} sobre_a_primeira={sub2} sobre_montado_priv={sub3}",
            b2 = de_novo.blocos,
            a2 = mib(antes_dois.residente),
            a2p = mib(antes_dois.privada),
            t2 = mib(topo_dois),
            t2p = mib(de_novo.voo.unwrap_or(voo).privada),
            c2 = mib(com_dois.residente),
            c2p = mib(com_dois.privada),
            dv = n.abs_diff(n_dois),
            sub1 = delta(abriu.residente, topo_dois),
            sub2 = delta(antes_dois.residente, topo_dois),
            sub3 = delta(abriu.privada, de_novo.voo.unwrap_or(voo).privada),
        );
        println!(
            "PROBE fala-conta custo={c} custo_priv={cp} voltou={v} \
             residuo_apos_vec={r} residuo_do_ciclo={rc} devolvido={d}",
            c = delta(abriu.residente, topo),
            cp = delta(abriu.privada, topo_p),
            v = delta(pos_soltar.residente, topo),
            r = delta(abriu.residente, pos_soltar.residente),
            rc = delta(piso.residente, desmontado.residente),
            d = pct(custo, topo.saturating_sub(pos_soltar.residente)),
        );

        assert_eq!(
            taxa, 24_000,
            "o Kokoro multi-lang entrega {taxa} Hz: a instância que abriu não é a do catálogo"
        );
        assert!(
            saiu,
            "o sherpa não produziu nada para {} caracteres de prosa limpa",
            frase.chars().count()
        );
        assert!(
            cheio.blocos >= 1,
            "o callback nunca foi chamado: `falar` devolveu verdadeiro sem entregar um bloco"
        );
        assert_eq!(
            cheio.thread,
            Some(quem),
            "o callback rodou em {:?} e a chamada é de {quem:?}: o `&mut` que a produção \
             entrega pelo FFI (`:546`) não é `Send`, e a invariante de `ffi.rs:516-519` \
             não cobre threads",
            cheio.thread,
        );
        assert!(
            n > (taxa as usize) / 2,
            "a frase entregou {n} amostras, menos de meio segundo de áudio a {taxa} Hz"
        );
        assert!(
            cheio.pico > 0.05,
            "as amostras chegaram, mas o pico é {}: áudio de silêncio, não de fala",
            cheio.pico
        );
        assert!(
            curto.pico > 0.05,
            "o corte devolveu blocos sem áudio: pico {}",
            curto.pico
        );
        // O corte só é testemunha se havia mais de um bloco para cortar: com um bloco,
        // «parou no primeiro» e «chegou ao fim» são a mesma frase.
        assert!(
            cheio.blocos >= 2,
            "a frase inteira deu {} bloco(s): não há o que cortar e a cláusula do zero \
             fica sem testemunha",
            cheio.blocos,
        );
        assert_eq!(
            blocos_curto, 1,
            "devolver zero no primeiro bloco deixou a geração correr {blocos_curto} blocos: \
             a cláusula de `ffi.rs:150-151` não é o que o `parar()` da casa espera"
        );
        assert!(
            n_curto > 0 && n_curto < n,
            "o corte entregou {n_curto} amostras contra {n}: ou não ajuntou nada, ou não cortou"
        );
        assert!(
            ms_curto < ms_cheio,
            "cortar no primeiro bloco levou {ms_curto} ms contra {ms_cheio}: o zero devolveu \
             o controle, mas não parou o trabalho"
        );
        assert!(
            saiu_curto,
            "interrompida, a geração contou como fracasso: a produção acusaria \
             `vozNaoSintetizou` (`:555`) depois de cada `parar()`"
        );
        assert!(
            de_novo.blocos == cheio.blocos,
            "a segunda chamada da mesma frase deu {} blocos contra {}",
            de_novo.blocos,
            cheio.blocos,
        );
        // O Kokoro int8 desta máquina não devolve o mesmo número de amostras de uma
        // chamada para outra: o desvio medido entre a primeira e a segunda chamada foi de
        // zero a 167 amostras, até 0,2% da frase. A conta é com tolerância; a falta de
        // determinismo é achado da medida, não ruído do teste.
        let desvio = n.abs_diff(n_dois);
        assert!(
            desvio * 100 < n,
            "a segunda chamada diveriu {desvio} amostras de {n}: mais de 1% da frase"
        );

        if !valida {
            println!(
                "PROBE fala-memoria SALTO das magnitudes: o piso veio em {} MiB com \
                 {} MiB de pico, que é o peso de outro teste ainda na mão — o custo da \
                 síntese se lê nas corridas isoladas",
                mib(piso.residente),
                mib(piso.pico),
            );
            return;
        }

        // Daqui em diante é corrida limpa.
        assert!(
            custo > 0,
            "a síntese não pesou um byte acima do modelo montado: topo {} MiB contra \
             montado {} MiB",
            mib(topo),
            mib(abriu.residente)
        );
        // O peso que a síntese toma não vai embora com o áudio: sai do `falar` com as
        // amostras na mão, as amostras são soltas, e ele continua lá — o modelo desmontado
        // é que o devolve, não o fim da fala, que é por que a janela da parte 30 devolveu
        // 237,2 MiB num descanso e não numa pausa.
        assert!(
            pos_soltar.residente.saturating_sub(abriu.residente) > custo / 2,
            "desfeita a geração, o custo dela voltou sozinho: ficou {} MiB dos {} MiB \
             que a síntese tomou",
            mib(pos_soltar.residente.saturating_sub(abriu.residente)),
            mib(custo)
        );
        // Entre uma fala e outra a casa não devolve nada: o processo entra na segunda
        // chamada com o platô da primeira inteiro na mão.
        assert!(
            antes_dois.residente + 1_048_576 >= topo,
            "acabada a frase, o working set recuou antes da chamada seguinte: platô {} MiB, \
             entrada da segunda {} MiB",
            mib(topo),
            mib(antes_dois.residente)
        );
        // Interrompida no primeiro bloco, a geração deixa o custo inteiro para trás: o
        // `parar()` do produto corta o trabalho, não a conta.
        assert!(
            pos_corte.residente + 1_048_576 >= topo,
            "o corte devolveu working set: platô {} MiB contra {} MiB depois de interromper",
            mib(topo),
            mib(pos_corte.residente)
        );
        // A segunda frase pesa de novo sobre a primeira, e é o achado da fatia: o custo
        // não é um teto pago uma vez. A coluna de privados diz quanto disso é endereço de
        // verdade — nas três corridas, quase nada.
        let subida_dois = topo_dois.saturating_sub(antes_dois.residente);
        let subida_dois_priv = de_novo
            .voo
            .unwrap_or(voo)
            .privada
            .saturating_sub(antes_dois.privada);
        assert!(
            subida_dois > 0,
            "a segunda frase não pesou nada acima do platô da primeira: {} MiB contra \
             {} MiB — o custo seria um teto pago uma vez",
            mib(topo_dois),
            mib(antes_dois.residente)
        );
        assert!(
            subida_dois < custo,
            "a segunda frase custou mais que a primeira ({} MiB contra {} MiB): a conta da \
             fatia é por mensagem, não por instância",
            mib(subida_dois),
            mib(custo)
        );
        println!(
            "PROBE fala-degrau subida2={subida2} MiB residente e {subida2p} MiB privados \
             ({pc}% do primeiro degrau em privado)",
            subida2 = mib(subida_dois),
            subida2p = mib(subida_dois_priv),
            pc = pct(custo_p, subida_dois_priv),
        );

        assert!(
            desmontado.residente < abriu.residente,
            "desmontar a boca depois de falar não devolveu working set nenhum"
        );
        assert!(
            desmontado.privada < abriu.privada,
            "o working set caiu e os privados não: aparado do sistema, não descanso"
        );
    }

    /// Fatia 39: o degrau por mensagem medido até dez frases no mesmo modelo montado, em
    /// silêncio, pelo mesmo `ajuntar` da parte 38. Aquela respondeu que falar pesa por
    /// mensagem e não uma vez — **+29,9 a +30,6 MiB** de residente sobre o platô da
    /// primeira, com **0,0 a 0,6** de privados novos —, e fechou com a pergunta aberta:
    /// duas frases por corrida não dizem se a curva achata. Se achata, a casa paga uma
    /// arena na primeira mensagem e o resto é reuso, e a folga se cobra em privados; se
    /// sobe reta, cada mensagem da conversa é um degrau que só o `destruir_tts` devolve, e
    /// a política passa a ser desmontar entre mensagens — pagando os 1 462-1 760 ms da
    /// parte 37. A frase é repetida de propósito: a única variável entre uma volta e outra
    /// é a contagem, e não se procura aqui a variedade de prosa. Nenhum byte sai por
    /// alto-falante — `Sherpa::falar` (`ffi.rs:520`) entrega os blocos ao callback que o
    /// chamador dá, `abrir_stream` (`:326`) não é chamado por caminho algum deste teste, e
    /// a rota com som continua recusada pela pessoa. As magnitudes só valem em corrida
    /// isolada, pelo mesmo motivo das partes 37 e 38: dentro do suite o piso chega sujo.
    /// E há uma segunda recusa, que o piso da abertura não vê: o laço dura ~44 s, e se a
    /// casa esvazia debaixo dele — queda alheia acima de um MiB entre duas mensagens, que é
    /// o que o `destruir_tts` de outro teste faz — a janela também não é limpa e as
    /// magnitudes saltam.
    #[test]
    fn dez_frases_no_mesmo_modelo_dizem_se_o_degrau_satura() {
        type Mem = crate::ai::alojamento::MemoriaProcesso;
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o Kokoro antes: {}", dir.display());
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL do sherpa abre");
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        let piso: Mem = mem();
        let valida = piso.residente < 40 * 1_048_576 && piso.pico < 60 * 1_048_576;
        let tts = montar_tts(&sherpa, &dir).expect("o Kokoro monta");
        let abriu = mem();
        let taxa = sherpa.taxa_de_amostragem(tts);

        // A mesma frase da parte 38, com os valores do `voz.json` desta máquina, para que a
        // curva de dez seja continuação da de duas e não um experimento novo.
        let frase = "Boa tarde. Eu escolho a minha voz e falo por aqui.";
        let texto = CString::new(frase).expect("a frase não tem nulo interno");
        let geracao = ConfigGeracao {
            silence_scale: SILÊNCIO,
            speed: 1.0,
            sid: 42,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps: 0,
            extra: null(),
        };
        let quem = std::thread::current().id();

        #[derive(Clone, Copy)]
        struct Rodada {
            /// Lido antes de `falar`: é o platô em que a casa entra a cada mensagem.
            entrada: Mem,
            /// Lido com as amostras na mão.
            com: Mem,
            /// Lido depois de soltar o `Vec`: o platô que a mensagem deixa.
            pos: Mem,
            voo_max: u64,
            blocos: u32,
            n: usize,
            ms: u128,
            saiu: bool,
        }

        let mut rodadas: Vec<Rodada> = Vec::new();
        for _k in 1..=10u32 {
            let entrada = mem();
            // Uma `Coleta` por volta: os contadores são da mensagem, não do modelo —
            // reusar a estrutura somaria blocos e amostras de tudo que já falou aqui.
            let mut c = Coleta::default();
            let inicio = std::time::Instant::now();
            let saiu = {
                let alvo = &mut c as *mut Coleta;
                unsafe { sherpa.falar(tts, &texto, &geracao, Some(ajuntar), alvo as *mut c_void) }
            };
            let ms = inicio.elapsed().as_millis();
            let n = c.amostras.len();
            let (blocos, voo_max, thread) = (c.blocos, c.maior_voo, c.thread);
            let com = mem();
            // Soltar o `Vec` a cada volta, como a produção faz quando o áudio acaba: senão a
            // curva mede as amostras acumuladas na pilha do teste em vez de medir a biblioteca.
            drop(std::mem::take(&mut c.amostras));
            let pos = mem();
            assert_eq!(
                thread,
                Some(quem),
                "a rodada {} sintetizou em {:?} e a chamada é de {:?}: o `&mut` entregue pelo \
                 FFI não vale fora desta thread",
                rodadas.len() + 1,
                thread,
                quem,
            );
            rodadas.push(Rodada {
                entrada,
                com,
                pos,
                voo_max,
                blocos,
                n,
                ms,
                saiu,
            });
        }
        sherpa.destruir_tts(tts);
        let desmontado = mem();

        // A janela de dez voltas dura ~44 s. Dentro do suite, outro teste pode soltar
        // centenas de MiB no meio dela, e isso não é o piso sujo da abertura — que o
        // `valida` já recusa —, é uma queda acontecendo debaixo do laço, que nenhuma
        // leitura inicial vê. Virar asserção pintaria de vermelho uma janela que não é
        // minha; virar coluna é o jeito de dizer que estes números só valem se a casa não
        // esvaziou sozinha entre duas mensagens.
        let queda_alheia = (1..rodadas.len())
            .map(|i| {
                rodadas[i - 1]
                    .pos
                    .residente
                    .saturating_sub(rodadas[i].entrada.residente)
            })
            .max()
            .unwrap_or(0);
        let janela_limpa = queda_alheia < 1_048_576;

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.2}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        let sinal = |bytes: i64| format!("{:+.2}", bytes as f64 / 1_048_576.0);
        let anterior_de = |i: usize| -> Mem {
            if i == 0 {
                abriu
            } else {
                rodadas[i - 1].pos
            }
        };

        for (i, r) in rodadas.iter().enumerate() {
            let ante = anterior_de(i);
            println!(
                "PROBE fala-satura k={} entrada={e}/{ep} com={c}/{cp} pos={p}/{pp} \
                 voo_max={v} blocos={b} amostras={n} ms={ms} saiu={s} \
                 passo={s_r}/{s_p} sobre_abriu={a_r}/{a_p} soltou_vec={sv}",
                i + 1,
                e = mib(r.entrada.residente),
                ep = mib(r.entrada.privada),
                c = mib(r.com.residente),
                cp = mib(r.com.privada),
                p = mib(r.pos.residente),
                pp = mib(r.pos.privada),
                v = mib(r.voo_max),
                b = r.blocos,
                n = r.n,
                ms = r.ms,
                s = r.saiu,
                s_r = delta(ante.residente, r.pos.residente),
                s_p = delta(ante.privada, r.pos.privada),
                a_r = delta(abriu.residente, r.pos.residente),
                a_p = delta(abriu.privada, r.pos.privada),
                sv = delta(r.com.residente, r.pos.residente),
            );
        }

        let primeira = rodadas[0];
        let custo1 = primeira
            .pos
            .residente
            .saturating_sub(abriu.residente) as i64;
        let custo1_p = primeira.pos.privada.saturating_sub(abriu.privada) as i64;
        // Os passos marginais: o que a mensagem k deixa a mais que a k-1 já tinha deixado.
        // É a coluna que responde à pergunta, e ela é impressa antes de ser asserida.
        let marginais: Vec<i64> = (1..rodadas.len())
            .map(|i| rodadas[i].pos.residente as i64 - rodadas[i - 1].pos.residente as i64)
            .collect();
        let positivos = marginais.iter().filter(|d| **d > 0).count();
        let soma: i64 = marginais.iter().sum();
        let media = soma as f64 / marginais.len() as f64;
        let passo = |b: i64| format!("{:+.2}", b as f64 / 1_048_576.0);
        let lista = marginais
            .iter()
            .map(|d| passo(*d))
            .collect::<Vec<_>>()
            .join(",");
        // Os bytes crus de cada passo, porque arredondar um degrau para «+0,0» e contar
        // «positivos=3» na mesma folha é esconder a medida atrás do formato.
        let crus = marginais
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let sobre = |k: usize| -> (i64, i64) {
            let r = rodadas[k - 1].pos;
            (
                r.residente as i64 - abriu.residente as i64,
                r.privada as i64 - abriu.privada as i64,
            )
        };
        let (r3, p3) = sobre(3);
        let (r5, p5) = sobre(5);
        let (r10, p10) = sobre(10);
        println!(
            "PROBE fala-passos k2a10={lista} positivos={positivos}/{} \
             media={med} mínimo={mn} máximo={mx} soma={sm} \
             custo1={c1} razao_k10_sobre_k1={rz} crus={crus}",
            marginais.len(),
            med = format!("{:+.2}", media / 1_048_576.0),
            mn = passo(*marginais.iter().min().unwrap_or(&0)),
            mx = passo(*marginais.iter().max().unwrap_or(&0)),
            sm = passo(soma),
            c1 = passo(custo1),
            rz = format!(
                "{:.2}",
                r10 as f64 / (custo1.max(1) as f64)
            ),
        );
        println!(
            "PROBE fala-degrau-total piso={pr}/{pp} abriu={ar}/{ap} \
             k1={r1}/{p1} k3={r3}/{p3} k5={r5}/{p5} k10={r10}/{p10} \
             desmontado={dr}/{dp} volta_do_destruir={vd}/{vp} \
             queda_alheia={qa} janela_limpa={jl} \
             alvo_p38=+29,9a+30,6",
            pr = mib(piso.residente),
            pp = mib(piso.privada),
            ar = mib(abriu.residente),
            ap = mib(abriu.privada),
            r1 = sinal(custo1),
            p1 = sinal(custo1_p),
            r3 = sinal(r3),
            p3 = sinal(p3),
            r5 = sinal(r5),
            p5 = sinal(p5),
            r10 = sinal(r10),
            p10 = sinal(p10),
            dr = mib(desmontado.residente),
            dp = mib(desmontado.privada),
            vd = delta(abriu.residente, desmontado.residente),
            vp = delta(abriu.privada, desmontado.privada),
            qa = mib(queda_alheia),
            jl = janela_limpa,
        );

        // Comportamento, que vale dentro e fora do suite.
        assert_eq!(
            taxa, 24_000,
            "o Kokoro multi-lang entrega {taxa} Hz: a instância que abriu não é a do catálogo"
        );
        let sairam = rodadas.iter().filter(|r| r.saiu).count();
        assert_eq!(
            sairam,
            rodadas.len(),
            "só {sairam} de {} falas devolveram verdadeiro: uma das dez não sintetizou",
            rodadas.len()
        );
        assert!(
            primeira.blocos >= 2,
            "a primeira fala deu {} bloco(s): a régua de blocos por frase não fecha",
            primeira.blocos
        );
        let diferentes = rodadas
            .iter()
            .filter(|r| r.blocos != primeira.blocos)
            .count();
        assert_eq!(
            diferentes, 0,
            "{diferentes} das dez falas deram contagem de blocos diferente da primeira \
             ({}): a régua por mensagem não é estável",
            primeira.blocos
        );
        let curtos = rodadas
            .iter()
            .filter(|r| r.n <= (taxa as usize) / 2)
            .count();
        assert_eq!(
            curtos, 0,
            "{curtos} falas entregaram menos de meio segundo de áudio: o Kokoro emudeceu no laço"
        );
        let mudos = rodadas.iter().filter(|r| r.voo_max == 0).count();
        assert_eq!(
            mudos, 0,
            "{mudos} falas nunca leram o processo dentro do callback: `ajuntar` não rodou nelas"
        );

        if !valida || !janela_limpa {
            println!(
                "PROBE fala-satura SALTO das magnitudes: valida={} janela_limpa={} com piso de \
                 {} MiB, {} MiB de pico e {} MiB de queda alheia no meio das dez voltas — a \
                 curva do degrau se lê nas corridas isoladas",
                valida,
                janela_limpa,
                mib(piso.residente),
                mib(piso.pico),
                mib(queda_alheia),
            );
            return;
        }

        // Daqui em diante é corrida limpa dos dois lados: piso da abertura liso e nenhuma
        // casa alheia esvaziando debaixo do laço. Nenhuma asserção abaixo decide a forma da
        // curva — o que a fatia procura é impresso, e o que se asser é o que a curva não
        // pode contrariar sem que a casa esteja mentindo sobre si mesma.
        assert!(
            custo1 > 0,
            "a primeira fala não pesou nada acima do modelo montado: platô {} MiB contra \
             montado {} MiB",
            mib(primeira.pos.residente),
            mib(abriu.residente)
        );
        // Soltar o `Vec` devolve quase nada: é a coluna `volta_do_vec=+0.0` da parte 38,
        // agora lida dez vezes. Se ela devolvesse as amostras, a curva estaria medindo a
        // pilha do teste.
        for (i, r) in rodadas.iter().enumerate() {
            assert!(
                r.pos.residente + 1_048_576 >= r.com.residente,
                "a rodada {} devolveu {} MiB ao soltar o `Vec`: o platô não é da biblioteca",
                i + 1,
                passo(r.com.residente as i64 - r.pos.residente as i64)
            );
        }
        // O custo marginal de uma mensagem é menor que o da primeira, que pagou a arena
        // inteira. Um passo maior que o primeiro diria que a conta é superlinear. A coluna
        // «nada é recolhido entre mensagens» foi asserção aqui e virou portão em cima: as
        // duas leituras são a mesma conta, e como portão ela vale também dentro do suite.
        for (i, r) in rodadas.iter().enumerate().skip(1) {
            let passo_i = r.pos.residente as i64 - rodadas[i - 1].pos.residente as i64;
            assert!(
                passo_i < custo1,
                "a rodada {} subiu {} MiB, mais que os {} MiB da primeira fala: a conta da \
                 fatia é por mensagem e não por instância, mas não é superlinear",
                i + 1,
                passo(passo_i),
                passo(custo1)
            );
        }
        assert!(
            r10 > 0,
            "dez falas deixaram o processo mais leve que o modelo montado sozinho: {} MiB",
            sinal(r10)
        );
        assert!(
            desmontado.residente < abriu.residente,
            "desmontar a boca depois de dez falas não devolveu working set nenhum: {} MiB \
             contra {} MiB montado",
            mib(desmontado.residente),
            mib(abriu.residente)
        );
        assert!(
            desmontado.privada < abriu.privada,
            "o working set caiu e os privados não depois de dez falas: aparado do sistema, \
             não descanso"
        );
    }
    /// Fatia 40: o degrau medido pelo outro eixo — uma só chamada de `falar` com três,
    /// cinco e dez sentenças no texto, em silêncio pelo mesmo caminho da 38 e da 39. Aquela
    /// pregou o texto e mexeu na contagem de mensagens: dez frases no mesmo modelo montado
    /// somaram **+0,03 a +0,13 MiB** da terceira à décima, e a casa concluiu que a contagem
    /// não custa. Falta o comprimento do que se fala dentro de uma chamada, e aqui duas
    /// variáveis crescem juntas — dez sentenças são também ~17 s de áudio —, de modo que um
    /// quarto caso desata o nó: as mesmas dez locuções sem ponto nenhum, que são ~17 s de
    /// áudio em uma só sentença. Se o degrau é da arena, os quatro pesam o mesmo; se é do
    /// comprimento, os três primeiros escalam com N e o quarto vai com o terceiro; se é da
    /// sentença, o quarto vai com o primeiro. Cada caso monta (`montar_tts`, `:399`) e
    /// desmonta (`destruir_tts`) a sua boca, para que o degrau lido seja o de UMA chamada
    /// sobre um modelo recém-montado e não o da segunda mensagem de platô: a 37 fez isso com
    /// duas montagens, a 39 com dez falas, e a precedência de asserir as magnitudes pelo
    /// `valida` da primeira abertura é dali. O `config.max_num_sentences = 2` (`:435`) é
    /// nosso e a biblioteca imprime que ele é ignorado para Kokoro em toda chamada desde a
    /// 38; a contagem de blocos por caso é a primeira vez que isso se lê em vez de se ouvir.
    /// Nenhum byte sai por alto-falante: `Sherpa::falar` (`ffi.rs:520`) entrega os blocos ao
    /// callback que o chamador dá, `ajuntar` (`:985`) só ajunta `f32` num `Vec`, e
    /// `abrir_stream` (`:326`) não é chamado por caminho algum deste teste, de modo que a rota com som
    /// continua recusada pela pessoa, que a recusou duas vezes — e a recusa é registro, não
    /// impedimento. As magnitudes só valem em corrida isolada, pelo mesmo motivo das partes
    /// 37, 38 e 39: dentro do suite o piso chega sujo do que os outros testes ainda seguram,
    /// e um caso de dez sentenças segura a janela por ~22 s, que é mais tempo do que a casa
    /// leva para esvaziar debaixo de um teste. As duas guardas de magnitude que a 39 não
    /// precisou ter foram escritas contra a primeira folha desta fatia, não contra o que as
    /// anteriores previram. «Custar menos que a própria montagem» vale para os três casos
    /// pontuados — +95,70 contra +188,60, +93,00 contra +163,65, +92,57 contra +164,32 — e é
    /// falsa no controle (+465,96 contra +165,37), de modo que a régua é por caso e o oposto
    /// do controle é asserção. O resíduo do ciclo é banda de ±40 MiB, não direção: o `piso` de
    /// cada caso é o `desmontado` do anterior, lido igual na mesma folha (42,3 e 42,3), e só o
    /// primeiro ciclo carrega os ~27 MiB que as três fatias anteriores mediram — a folha lê
    /// +28,75, +0,36, +2,11 e −0,70. Por que o do controle sai negativo não é medido aqui.
    #[test]
    fn uma_chamada_com_tres_cinco_e_dez_sentencas_diz_se_o_degrau_e_do_comprimento() {
        type Mem = crate::ai::alojamento::MemoriaProcesso;
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o Kokoro antes: {}", dir.display());
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL do sherpa abre");
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        // Um portão só, lido antes da primeira montagem: é o piso da casa inteira, e a
        // precedência é da 37 — que mediu duas montagens no mesmo processo e asseriu as
        // duas pelo piso da primeira. A segunda, a terceira e a quarta abertura começam no
        // resíduo da anterior (~42 MiB), e portão nenhum se fecha depois disso sem que a
        // folha inteira deixe de existir.
        let piso0: Mem = mem();
        let valida = piso0.residente < 40 * 1_048_576 && piso0.pico < 60 * 1_048_576;

        // A mesma locução da 38 e da 39 (`mod.rs:1079`), sem o ponto final no caso de
        // controle, para que as quatro folhas se leiam na mesma voz e no mesmo tamanho de
        // frase. A variável é o que está em volta do ponto.
        let loc = "Eu escolho a minha voz e falo por aqui.";
        let sem_ponto = loc.trim_end_matches('.');
        let casos_txt: Vec<(&'static str, usize, String)> = vec![
            ("tres", 3, vec![loc; 3].join(" ")),
            ("cinco", 5, vec![loc; 5].join(" ")),
            ("dez", 10, vec![loc; 10].join(" ")),
            ("controle", 1, vec![sem_ponto; 10].join(" ")),
        ];
        let geracao = ConfigGeracao {
            silence_scale: SILÊNCIO,
            speed: 1.0,
            sid: 42,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps: 0,
            extra: null(),
        };
        let quem = std::thread::current().id();

        #[derive(Clone, Copy)]
        struct Lido {
            nome: &'static str,
            sent: usize,
            /// Lido antes de `montar_tts`: o chão deste caso, que é o resíduo do anterior.
            piso: Mem,
            /// Lido depois de `montar_tts`: a boca montada e ainda muda.
            montado: Mem,
            /// Lido com as amostras na mão, depois que o `falar` voltou.
            com: Mem,
            /// Lido depois de soltar o `Vec`.
            pos: Mem,
            /// Lido depois de `destruir_tts`.
            desmontado: Mem,
            /// O maior residente que o callback viu durante a geração.
            voo_max: u64,
            /// A primeira leitura do callback, no primeiro bloco.
            bloco1: u64,
            blocos: u32,
            maior_bloco: usize,
            progs: usize,
            prog_fim: f32,
            n: usize,
            pico: f32,
            ms: u128,
            /// `taxa_de_amostragem` devolve `i32` — a assinatura do FFI, não a nossa escolha.
            taxa: i32,
            saiu: bool,
        }

        let mut lidos: Vec<Lido> = Vec::new();
        for (nome, sent, texto) in &casos_txt {
            let piso = mem();
            let tts = montar_tts(&sherpa, &dir).expect("o Kokoro monta");
            let montado = mem();
            let taxa = sherpa.taxa_de_amostragem(tts);
            let ctext = CString::new(texto.as_str()).expect("o texto não tem nulo interno");
            // Uma `Coleta` por caso: os contadores são da chamada, não do modelo. Somá-los
            // seria ler «quantas sentenças este processo falou» em vez de «quantas blocos
            // esta chamada entregou», que é exatamente a pergunta do `max_num_sentences`.
            let mut c = Coleta::default();
            let inicio = std::time::Instant::now();
            let saiu = {
                let alvo = &mut c as *mut Coleta;
                unsafe { sherpa.falar(tts, &ctext, &geracao, Some(ajuntar), alvo as *mut c_void) }
            };
            let ms = inicio.elapsed().as_millis();
            let n = c.amostras.len();
            let (blocos, voo_max, thread, maior_bloco, pico) =
                (c.blocos, c.maior_voo, c.thread, c.maior_bloco, c.pico);
            let bloco1 = c.voo1.map(|m| m.residente).unwrap_or(0);
            let progs = c.progs.len();
            let prog_fim = c.progs.last().copied().unwrap_or(0.0);
            let com = mem();
            // Soltar o `Vec` antes de desmontar: aqui ele pesa de verdade (dez sentenças são
            // ~410 000 amostras = 1,6 MiB), e a 39 leu «o `Vec` não é o custo» com 0,31 MiB
            // na mão — abaixo do MiB que a guarda dela arredondava a zero.
            drop(std::mem::take(&mut c.amostras));
            let pos = mem();
            assert_eq!(
                thread,
                Some(quem),
                "o caso {nome} sintetizou em {thread:?} e a chamada é de {quem:?}: o `&mut` \
                 entregue pelo FFI não vale fora desta thread"
            );
            sherpa.destruir_tts(tts);
            let desmontado = mem();
            lidos.push(Lido {
                nome: *nome,
                sent: *sent,
                piso,
                montado,
                com,
                pos,
                desmontado,
                voo_max,
                bloco1,
                blocos,
                maior_bloco,
                progs,
                prog_fim,
                n,
                pico,
                ms,
                taxa,
                saiu,
            });
        }

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.2}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        let sinal = |bytes: i64| format!("{:+.2}", bytes as f64 / 1_048_576.0);

        for l in &lidos {
            println!(
                "PROBE fala-comprimento caso={} sent={} piso={e}/{ep} montado={m}/{mp} \
                 com={c}/{cp} pos={p}/{pp} desmontado={d}/{dp} degrau={gr}/{gp} \
                 subida_mount={sm}/{smp} resíduo={rs}/{rsp} volta_destruir={dv}/{dvp} \
                 bloco1={b1} voo_max={vm} voo_vs_com={vc} blocos={b} maior_bloco={mb} \
                 progs={pg} prog_fim={pf} amostras={n} audio_s={au} ms={ms} razao={rz} \
                 taxa={tx} saiu={s}",
                l.nome,
                l.sent,
                e = mib(l.piso.residente),
                ep = mib(l.piso.privada),
                m = mib(l.montado.residente),
                mp = mib(l.montado.privada),
                c = mib(l.com.residente),
                cp = mib(l.com.privada),
                p = mib(l.pos.residente),
                pp = mib(l.pos.privada),
                d = mib(l.desmontado.residente),
                dp = mib(l.desmontado.privada),
                gr = delta(l.montado.residente, l.pos.residente),
                gp = delta(l.montado.privada, l.pos.privada),
                sm = delta(l.piso.residente, l.montado.residente),
                smp = delta(l.piso.privada, l.montado.privada),
                rs = delta(l.piso.residente, l.desmontado.residente),
                rsp = delta(l.piso.privada, l.desmontado.privada),
                dv = delta(l.montado.residente, l.desmontado.residente),
                dvp = delta(l.montado.privada, l.desmontado.privada),
                b1 = mib(l.bloco1),
                vm = mib(l.voo_max),
                vc = delta(l.com.residente, l.voo_max),
                b = l.blocos,
                mb = l.maior_bloco,
                pg = l.progs,
                pf = l.prog_fim,
                n = l.n,
                au = format!("{:.2}", l.n as f64 / (l.taxa.max(1) as f64)),
                ms = l.ms,
                rz = format!("{:.2}", (l.ms as f64 / 1000.0) / (l.n as f64 / l.taxa.max(1) as f64)),
                tx = l.taxa,
                s = l.saiu,
            );
        }

        // Os dois portões de janela, colunas antes de sentença. A travessia é o que a casa
        // perdeu ou ganhou entre o fim de um caso e o chão do seguinte — leitura com
        // microsegundos entre elas, de modo que um vizinho que esvaziou aparece ali. O
        // `voo_vs_com` é a outra metade: se o residente caiu dentro da própria geração, a
        // travessia não vê e ele sim, porque o callback registrou o topo enquanto o `com` foi
        // lido depois. O ponto cego continua dito: uma queda que acontece E se recompõe
        // dentro de uma volta não aparece em nenhum dos dois.
        let travessia = lidos
            .windows(2)
            .map(|w| w[0].desmontado.residente.saturating_sub(w[1].piso.residente))
            .max()
            .unwrap_or(0);
        let voo_frouxo = lidos
            .iter()
            .map(|l| l.com.residente.saturating_sub(l.voo_max))
            .max()
            .unwrap_or(0);
        let janela_limpa = travessia < 1_048_576 && voo_frouxo < 1_048_576;

        let d = |l: &Lido| l.pos.residente as i64 - l.montado.residente as i64;
        let por_sentenca = |l: &Lido| -> f64 {
            d(l) as f64 / 1_048_576.0 / (l.sent.max(1) as f64)
        };
        fn lista(lidos: &[Lido], f: impl Fn(&Lido) -> String) -> String {
            lidos.iter().map(f).collect::<Vec<_>>().join(",")
        }
        println!(
            "PROBE fala-eixos degraus_r={a} degraus_p={b} por_sentenca={c} \
             amostras={e} blocos={f} audio_s={g} \
             k_dez_over_k_tres={r} k_controle_over_k_dez={rc} \
             travessia={tv} voo_frouxo={vf} janela_limpa={jl} \
             alvo_p39=+93,79a+94,42",
            a = lista(&lidos, |l| delta(l.montado.residente, l.pos.residente)),
            b = lista(&lidos, |l| delta(l.montado.privada, l.pos.privada)),
            c = lidos
                .iter()
                .map(|l| format!("{:.2}", por_sentenca(l)))
                .collect::<Vec<_>>()
                .join(","),
            e = lista(&lidos, |l| l.n.to_string()),
            f = lista(&lidos, |l| l.blocos.to_string()),
            g = lista(&lidos, |l| format!("{:.2}", l.n as f64 / 24_000.0)),
            r = format!(
                "{:.2}",
                d(&lidos[2]) as f64 / (d(&lidos[0]).max(1) as f64)
            ),
            rc = format!(
                "{:.2}",
                d(&lidos[3]) as f64 / (d(&lidos[2]).max(1) as f64)
            ),
            tv = mib(travessia),
            vf = mib(voo_frouxo),
            jl = janela_limpa,
        );

        // Comportamento, que vale dentro e fora do suite.
        for l in &lidos {
            assert_eq!(
                l.taxa, 24_000,
                "o caso {} entregou {} Hz: a instância que abriu não é a do catálogo",
                l.nome, l.taxa
            );
            assert!(
                l.saiu,
                "o caso {} não sintetizou nada (`falar` devolveu falso)",
                l.nome
            );
            assert!(
                l.blocos >= 1 && l.n > (l.taxa as usize) / 2,
                "o caso {} deu {} blocos e {} amostras: a boca emudeceu nele",
                l.nome,
                l.blocos,
                l.n
            );
            // A primeira vez que o `max_num_sentences = 2` (`:435`) é lido em vez de ouvido: a
            // folha deu um bloco por sentença em três, cinco, dez e no controle de uma só, de
            // modo que a coluna `blocos` é contagem de sentenças e não de lotes. É
            // comportamento, e por isso vale dentro do suite também.
            assert_eq!(
                l.blocos,
                l.sent as u32,
                "o caso {} deu {} blocos para {} sentenças: a biblioteca juntou o texto, e as \
                 quatro folhas desta fatia não viram isso",
                l.nome,
                l.blocos,
                l.sent
            );
            assert!(
                l.voo_max > 0,
                "o caso {} nunca leu o processo dentro do callback: `ajuntar` não rodou nele",
                l.nome
            );
            assert!(
                l.pico > 0.05 && l.pico < 1.0,
                "o caso {} devolveu pico de amplitude {}: síntese muda ou estourada",
                l.nome, l.pico
            );
        }
        // O eixo que a fatia abriu: as sentenças têm de virar amostras na proporção delas,
        // senão o que se mediu foi um texto truncado e não um texto comprido.
        let a3 = lidos[0].n;
        let a5 = lidos[1].n;
        let a10 = lidos[2].n;
        assert!(
            a3 < a5 && a5 < a10,
            "as amostras não cresceram com as sentenças: {} / {} / {}",
            a3,
            a5,
            a10
        );
        // A aritmética da régua: dez sentenças são ~três vezes três sentenças. Uma folga de
        // um terço cobre o não-determinismo do int8 (0,21 % registrado nas 38 e 39) e a
        // prosódia de começo e fim de frase, e não cobre um truncamento.
        assert!(
            a10 * 100 < a3 * 400 && a10 * 100 > a3 * 200,
            "dez sentenças deram {} amostras contra {} de três: a razão não é ~3,3",
            a10,
            a3
        );
        let iguais = lidos[3].n * 100 / a10.max(1);
        assert!(
            iguais > 80 && iguais < 125,
            "o caso de controle tem {} % das amostras do caso de dez sentenças: as palavras \
             não são as mesmas",
            iguais
        );

        if !valida || !janela_limpa {
            println!(
                "PROBE fala-comprimento SALTO das magnitudes: valida={} janela_limpa={} com piso \
                 de {} MiB, {} MiB de pico, {} MiB de travessia entre casos e {} MiB de voo \
                 frouxo — o degrau por comprimento se lê nas corridas isoladas",
                valida,
                janela_limpa,
                mib(piso0.residente),
                mib(piso0.pico),
                mib(travessia),
                mib(voo_frouxo),
            );
            return;
        }

        // Daqui em diante é corrida limpa. Nenhuma asserção abaixo decide a forma da curva —
        // o que a fatia procura é impresso acima — e o que se asser é o que não pode
        // contrariar o que as partes 37, 38 e 39 já leram.
        for l in &lidos {
            assert!(
                d(l) > 0,
                "o caso {} não pesou nada acima do modelo montado: platô {} MiB contra \
                 montado {} MiB",
                l.nome,
                mib(l.pos.residente),
                mib(l.montado.residente)
            );
            // Uma chamada pontuada custa menos que a boca inteira: a 37 mediu +188,1 a +188,9
            // de montagem e a 38/+39 mediram +63,7 a +94,4 de fala. O controle não é governado
            // por esta régua — a primeira folha desta fatia o leu acima dela —, e ali se asser
            // o contrário para que a inversão seja medida, não comentário.
            let subida = l.montado.residente as i64 - l.piso.residente as i64;
            if l.nome == "controle" {
                assert!(
                    d(l) > subida,
                    "o controle subiu {} MiB com o texto, menos que os {} MiB da própria \
                     montagem: a folha que leu +465,96 contra +165,37 não se reproduz, e o eixo \
                     do comprimento fica sem leitura",
                    sinal(d(l)),
                    sinal(subida)
                );
            } else {
                assert!(
                    d(l) < subida,
                    "o caso {} subiu {} MiB com texto pontuado, mais que os {} MiB da própria \
                     montagem: a régua deste teste não é a da boca",
                    l.nome,
                    sinal(d(l)),
                    sinal(subida)
                );
            }
            // Soltar o `Vec` devolve no máximo os bytes que ele segurava — 4 por amostra. É a
            // guarda que a 39 não precisou ter: lá o `Vec` valia 0,31 MiB e a coluna era zero
            // por construção da escala.
            let devolvido = l.com.residente.saturating_sub(l.pos.residente);
            assert!(
                devolvido <= (4 * l.n as u64) + 1_048_576,
                "o caso {} devolveu {} MiB ao soltar um `Vec` de {} bytes: o platô lido não é \
                 da biblioteca",
                l.nome,
                mib(devolvido),
                4 * l.n
            );
            // O resíduo do ciclo é lido como banda, não como direção: a 37 leu +26,8 a +27,1, a
            // 38 +28,0 a +28,9, a 39 a mesma conta depois de dez falas — e todas montaram uma
            // vez sobre um piso limpo. Aqui são quatro ciclos e o chão do segundo já é o
            // resíduo do primeiro, de modo que a conta só é ~27 MiB no `tres` (+28,75) e fica em
            // +0,36, +2,11 e −0,70 nos outros. A banda de 40 MiB cobre as duas situações sem
            // assinar uma direção que os bytes desta máquina contrariam.
            let residuo = l.desmontado.residente as i64 - l.piso.residente as i64;
            assert!(
                residuo.abs() < 40 * 1_048_576,
                "o caso {} terminou {} MiB fora do próprio piso depois do `destruir_tts`, fora \
                 da banda que as três fatias anteriores e esta folha deixam",
                l.nome,
                sinal(residuo)
            );
        }
        // A coluna que a 39 não tinha como ter: com o número de mensagens pregado em um, o
        // que sobra é o comprimento. Se os degraus de três, cinco e dez couberem na banda que
        // a 39 leu para a décima mensagem, a arena é o dono do custo e o texto manda no
        // relógio dele; se não couberem, a casa tem de cobrar folga por tamanho de fala.
        let maior_degrau = d(&lidos[2]).max(d(&lidos[0]));
        let menor_degrau = d(&lidos[2]).min(d(&lidos[0]));
        assert!(
            maior_degrau > 0 && menor_degrau > 0,
            "o degrau de três ou de dez sentenças não é positivo: {} e {}",
            sinal(menor_degrau),
            sinal(maior_degrau)
        );
        assert!(
            lidos[2].pos.residente >= lidos[0].pos.residente,
            "dez sentenças deixaram a casa mais leve que três: {} MiB contra {} MiB",
            mib(lidos[2].pos.residente),
            mib(lidos[0].pos.residente)
        );
        // Os blocos por sentença é onde o `max_num_sentences = 2` (`:435`) deixa de ser
        // leitura de fonte: se a biblioteca juntasse duas sentenças por bloco, o caso de dez
        // daria cinco blocos.
        let por_bloco: Vec<String> = lidos
            .iter()
            .map(|l| format!("{}:{}", l.nome, l.blocos))
            .collect();
        assert!(
            lidos[2].blocos >= lidos[0].blocos,
            "o caso de dez sentenças deu menos blocos que o de três ({}): o lotejamento da \
             biblioteca não é o que a coluna diz",
            por_bloco.join(" ")
        );
        assert!(
            lidos[3].blocos < lidos[2].blocos,
            "as mesmas palavras sem ponto deram {} blocos contra {} do caso pontuado: a \
             sentença não é o que separa bloco — o caso de controle perde o sentido",
            lidos[3].blocos,
            lidos[2].blocos
        );
    }
    /// Fatia 41: o degrau medido contra o `maior_bloco`, não contra o texto — o endereço que a
    /// 40 deixou, lido à letra e com duas correções ditas antes de morder. Aquele endereço pedia
    /// «pregar a duração total da fala (~18 s, as mesmas dez locuções) e mudar só o lotejamento:
    /// um bloco de 18 s, dois de ~9 s, quatro de ~4,5 s, dez de ~1,8 s». Primeira correção: quatro
    /// não existe. Dez locuções idênticas não se dividem em quatro lotes iguais, e a escada que os
    /// divisores de dez permitem é 10, 5, 2 e 1 locuções por bloco — maior bloco de ~18,2 s, ~9,1 s,
    /// ~4,0 s e ~2,2 s. Segunda correção, e é a que muda o desenho: a duração total não se prega,
    /// porque o único botão que loteja é o ponto e o ponto acrescenta áudio. A 40 leu
    /// `blocos == sentenças` em dezesseis casos de dezesseis, e as mesmas dez locuções lhe deram
    /// 436 001 a 436 106 amostras sem ponto nenhum contra 518 916 a 518 941 com dez pontos —
    /// ~8 300 amostras de silêncio por ponto, 19 % de duração a mais. O que se prega aqui são as
    /// palavras; duração, amostras e relógio são desfecho lido. Isso é dito em vez de fingir que a
    /// escada cumpre o endereço à letra, e o que sobra é justamente o que ele pediu: entre os mesmos
    /// dez enunciados o `maior_bloco` cai 8,4 vezes e o texto quase não se move.
    ///
    /// A escada tem duas âncoras fora desta folha, e elas são o motivo de a régua ter alvo: o caso
    /// `um` é o controle da 40 byte a byte, com degrau lido lá em +465,95 a +466,04, e o caso `dez`
    /// é o caso `dez` dela, em +92,46 a +93,43. Os dois do meio nunca foram medidos. As três
    /// hipóteses têm assinaturas diferentes neles, e é por isso que a parede gasta vale: se o custo
    /// é do lote, os degraus escalam com o `maior_bloco` e as duas colunas de fração andam juntas;
    /// se é do texto total, os quatro pesam ~+466 e o controle da 40 foi coincidência; se é da
    /// sentença — o platô que a 39 e a 40 mediram —, os três primeiros ficam em ~+94 e só o `um`
    /// escapa. Ler `f_deg` contra `f_mb` é a forma de não ter de escolher entre as três olhando
    /// magnitude crua: cada uma vale 1,00 no `um` e 0,00 no `dez` por construção, e o que importa é
    /// onde caem as duas do meio.
    ///
    /// A primeira folha respondeu, e duas réguas foram reescritas contra ela antes de a fatia
    /// fechar (`scratch/_41_prova1.log`, rc 101, datada de 05:42:18, `valida` com piso de 13,8,
    /// `travessia` de 0,07 MiB, `janela_limpa=true`). Os degraus saíram +467,48, +421,46, +168,12 e
    /// +92,82 MiB para blocos de 436 444, 227 672, 93 127 e 51 897 amostras, e a inclinação
    /// «degrau ÷ maior_bloco» vale 1071, 1851, 1805 e 1789 MiB por Mamostra: três casos numa
    /// plataforma de 3,5 % e o `um` 42 % abaixo dela. Os privados dizem por quê — o degrau de
    /// privados é +496,26 no `um` e +496,26 no `dois`, o mesmo teto que a 40 leu em +496,10 a +496,11
    /// com um bloco só de 436 001 a 436 106 amostras. A resposta do endereço é então «sim, com teto»:
    /// o degrau acompanha o maior bloco até os privados baterem em ~496 MiB, e acima disso o
    /// residente entorta porque os privados já não sobem — o que era coincidência de frações no
    /// `dois` virou joelho nomeado. A duração que o endereço pedia pregada também não se pregou, e é
    /// medido em vez de presumido: `audio_s` saiu 18,15 a 18,19 no `um` e 21,62 a 21,64 no `dez`, então
    /// os dez pontos custam 82 393 a 83 240 amostras e 3,43 a 3,47 s — 8 239 a 8 324 por ponto.
    ///
    /// A terceira régua escrita antes de medir caiu nas folhas anteriores à bateria, e esta fatia
    /// corrige ainda a impressão de uma coluna que só aparecia nelas. A guarda de dispersão do caso
    /// `dez` — que é a âncora que amarra esta escada às folhas da 40 — estava asserida em valores
    /// absolutos, banda de 256 amostras escrita sobre as isoladas de então, que davam 10, 32, 36, 36
    /// e 64 nesta fatia e 54, 29, 36 e 27 na 40. Três caem fora: o gate do módulo (`_41_voz_antes.log`)
    /// com **1 299**, o do suite (`_41_verde_antes.log`) com **1 459**, e a isolada (`_41_prova4.log`)
    /// com **1 298** — cinco vezes a banda num `cargo test` de `1643 filtered out`, que é corrida
    /// isolada do teste e não máquina quieta: o censo de vizinhança é o de `scratch/_41_pre.log`.
    /// O que as três grandes têm em comum é o `maior_bloco` em 52 056-52 057 contra 51 897-51 900 das
    /// contra 51 897-51 900 das outras cinco, e o que faz ele sair maior não é medido aqui — fica dito
    /// como não-atribuído em vez de virar culpa do suite. Nenhuma das três imprime sha, de modo que
    /// são datadas pelo mtime. O que não se move nas oito leituras desta fatia antes da bateria —
    /// quinze somadas as sete da 40 — é a média do bloco (51 893 a 51 927 aqui, 51 891 a 51 927 nas
    /// duas) nem a ordem de grandeza da dispersão, 10 a 1 459 amostras, que são 0,002 % a 0,281 % do
    /// total: por isso a régua passou a relativa, com a média numa janela e a dispersão em 1 %. É a
    /// terceira guarda que a folha desmente antes de a fatia fechar: a igualdade exata de amostras, a
    /// coincidência de frações no `dois` e agora esta banda. A coluna derrubada é `um_over_dez`: o
    /// gate do módulo imprimiu 349638656.00, que é o
    /// numerador em bytes crus sobre um denominador negativo pinado em um pelo `.max(1)` — o
    /// `devolvido_pct2=inf` da 37 e o `razao_k10_sobre_k1` da 39 pela terceira vez —, e agora a razão
    /// devolve `n/d` quando o denominador não é positivo. Nenhuma das duas correções toca o achado: ele
    /// é lido em folha limpa, e as magnitudes continuam atrás dos dois portões.
    ///
    /// Cada caso monta (`montar_tts`, `:399`) e desmonta (`destruir_tts`) a sua boca, pelo mesmo
    /// motivo da 40: o degrau lido tem de ser o de UMA chamada sobre um modelo recém-montado, não o
    /// da segunda mensagem de platô. A ordem é a da escada descendente, do lote mais pesado ao mais
    /// leve, para que o resíduo do ciclo grande não sente em cima do degrau pequeno — a 40 leu
    /// +28,75 no primeiro ciclo e +0,17 a +2,11 nos três seguintes, e o `piso` de cada caso é o
    /// `desmontado` do anterior, lido igual na mesma folha. O `subida_mount` do `um` é o único que
    /// vale ~+188 (a 37); os outros três valem ~+164 porque começam no resíduo, como na 40.
    ///
    /// Nenhum byte sai por alto-falante, e isso é dito antes como a 37 pediu e as 38, 39 e 40
    /// repetiram: `Sherpa::falar` (`ffi.rs:520`) entrega os blocos ao callback que o chamador dá,
    /// `ajuntar` (`:985`) só ajunta `f32` num `Vec`, `abrir_stream` (`:326`) não é chamado por
    /// caminho algum deste teste, e o `Entregador` (`:66`) com o anel do cpal ficam fora da medida
    /// por construção. A rota com som foi recusada pela pessoa duas vezes e continua recusada; o
    /// caminho é o silencioso de sempre, com `silence_scale: SILÊNCIO`, sid 42 e velocidade 1,0, e a
    /// recusa é registro, não impedimento. O teste não escreve arquivo nenhum — nem WAV, nem
    /// config —, porque não há entrega a lugar nenhum.
    ///
    /// As magnitudes só valem em corrida isolada, pelo motivo das partes 37, 38, 39 e 40: dentro do
    /// suite o piso chega sujo do que os outros testes ainda seguram, e esta escada segura a janela
    /// por ~90 s de síntese. Os dois portões são os da 40 com o teto escolhido com a leitura dela na
    /// mão, como ela pediu: a `travessia` isolada saiu 0,0, 0,3, 0,3 e 1,2 MiB contra um teto de
    /// 1 MiB — que custou uma folha em cinco — e a maior leitura suja nomeada foi 2,2 MiB dentro do
    /// suite. O teto vai a 2 MiB, entre as duas, e as duas colunas saem impressas com dois decimais
    /// para que a escolha se confira. Duas coisas que a folha parece medir e não medem são ditas
    /// aqui em vez de virar guarda: `progs == blocos` e `voo_max >= bloco1` são verdades de
    /// construção do `ajuntar` (as duas leituras acontecem na mesma chamada), de modo que nenhuma
    /// mutação as derruba e elas não asserem nada.
    #[test]
    fn o_lotejamento_de_dez_cinco_dois_e_um_blocos_diz_se_o_degrau_e_do_maior_bloco() {
        type Mem = crate::ai::alojamento::MemoriaProcesso;
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o Kokoro antes: {}", dir.display());
        let (sherpa, _) = Sherpa::abrir(&pastas).expect("a DLL do sherpa abre");
        let mem = || {
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória")
        };

        // Um portão só, lido antes da primeira montagem: é o piso da casa inteira, e a
        // precedência é da 37. Os outros três casos começam no resíduo do anterior (~42 MiB), e
        // fechar portão depois disso faria a folha inteira deixar de existir.
        let piso0: Mem = mem();
        let valida = piso0.residente < 40 * 1_048_576 && piso0.pico < 60 * 1_048_576;

        // A mesma locução da 38, da 39 e da 40 (`mod.rs:1079`), e o mesmo `sem_ponto` dela. Um
        // grupo é locuções juntas SEM ponto dentro, e grupos se separam por ponto — assim o `um`
        // sai byte a byte o controle da 40 (nenhum ponto) e o `dez` sai byte a byte o caso `dez`
        // dela (dez pontos). As âncoras são conferidas em bytes, não presumidas.
        let loc = "Eu escolho a minha voz e falo por aqui.";
        let sem_ponto = loc.trim_end_matches('.');
        // (nome, grupos esperados, locuções por grupo). O produto é sempre dez locuções ditas.
        let escada: Vec<(&'static str, usize, usize)> =
            vec![("um", 1, 10), ("dois", 2, 5), ("cinco", 5, 2), ("dez", 10, 1)];
        let casos_txt: Vec<(&'static str, usize, usize, String)> = escada
            .iter()
            .map(|(nome, sent, locs)| {
                let grupos: Vec<String> =
                    (0..*sent).map(|_| vec![sem_ponto; *locs].join(" ")).collect();
                let mut txt = grupos.join(". ");
                if *sent > 1 {
                    txt.push('.');
                }
                (*nome, *sent, *locs, txt)
            })
            .collect();
        let geracao = ConfigGeracao {
            silence_scale: SILÊNCIO,
            speed: 1.0,
            sid: 42,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps: 0,
            extra: null(),
        };
        let quem = std::thread::current().id();

        #[derive(Clone, Copy)]
        struct Lido {
            nome: &'static str,
            /// Grupos que o ponto pede: é a hipótese sobre a biblioteca, conferida por `blocos`.
            sent: usize,
            /// Locuções dentro de cada grupo — a variável desta fatia, o inverso de `sent`.
            locs: usize,
            /// Pontos do texto, contados no texto: é o botão que loteja, lido e não presumido.
            pontos: usize,
            /// Vezes que a locução aparece no texto, contado: a prova de que o texto é o mesmo.
            locucoes: usize,
            /// Lido antes de `montar_tts`: o chão deste caso, que é o resíduo do anterior.
            piso: Mem,
            /// Lido depois de `montar_tts`: a boca montada e ainda muda.
            montado: Mem,
            /// Lido com as amostras na mão, depois que o `falar` voltou.
            com: Mem,
            /// Lido depois de soltar o `Vec`.
            pos: Mem,
            /// Lido depois de `destruir_tts`.
            desmontado: Mem,
            /// O maior residente que o callback viu durante a geração.
            voo_max: u64,
            /// A primeira leitura do callback, no primeiro bloco.
            bloco1: u64,
            blocos: u32,
            /// Blocos que chegaram sem amostra nenhuma: a 38 leu zero em todos os casos.
            vazios: u32,
            /// O maior bloco em amostras: a variável independente do endereço.
            maior_bloco: usize,
            progs: usize,
            prog_fim: f32,
            n: usize,
            pico: f32,
            ms: u128,
            /// `taxa_de_amostragem` devolve `i32` — a assinatura do FFI, não a nossa escolha.
            taxa: i32,
            saiu: bool,
        }

        let mut lidos: Vec<Lido> = Vec::new();
        for (nome, sent, locs, texto) in &casos_txt {
            let pontos = texto.matches('.').count();
            let locucoes = texto.matches("Eu escolho").count();
            let piso = mem();
            let tts = montar_tts(&sherpa, &dir).expect("o Kokoro monta");
            let montado = mem();
            let taxa = sherpa.taxa_de_amostragem(tts);
            let ctext = CString::new(texto.as_str()).expect("o texto não tem nulo interno");
            // Uma `Coleta` por caso: os contadores são da chamada, não do modelo.
            let mut c = Coleta::default();
            let inicio = std::time::Instant::now();
            let saiu = {
                let alvo = &mut c as *mut Coleta;
                unsafe { sherpa.falar(tts, &ctext, &geracao, Some(ajuntar), alvo as *mut c_void) }
            };
            let ms = inicio.elapsed().as_millis();
            let n = c.amostras.len();
            let (blocos, vazios, voo_max, thread, maior_bloco, pico) =
                (c.blocos, c.vazios, c.maior_voo, c.thread, c.maior_bloco, c.pico);
            let bloco1 = c.voo1.map(|m| m.residente).unwrap_or(0);
            let progs = c.progs.len();
            let prog_fim = c.progs.last().copied().unwrap_or(0.0);
            let com = mem();
            // Soltar o `Vec` antes de desmontar: no caso de um bloco ele vale 1,74 MiB, que é a
            // ordem de grandeza que a guarda `devolvido` abaixo cobra.
            drop(std::mem::take(&mut c.amostras));
            let pos = mem();
            assert_eq!(
                thread,
                Some(quem),
                "o caso {nome} sintetizou em {thread:?} e a chamada é de {quem:?}: o `&mut` \
                 entregue pelo FFI não vale fora desta thread"
            );
            sherpa.destruir_tts(tts);
            let desmontado = mem();
            lidos.push(Lido {
                nome: *nome,
                sent: *sent,
                locs: *locs,
                pontos,
                locucoes,
                piso,
                montado,
                com,
                pos,
                desmontado,
                voo_max,
                bloco1,
                blocos,
                vazios,
                maior_bloco,
                progs,
                prog_fim,
                n,
                pico,
                ms,
                taxa,
                saiu,
            });
        }

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.2}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        let sinal = |bytes: i64| format!("{:+.2}", bytes as f64 / 1_048_576.0);
        let dois = |v: u64| format!("{:.2}", v as f64 / 1_048_576.0);
        fn lista(lidos: &[Lido], f: impl Fn(&Lido) -> String) -> String {
            lidos.iter().map(f).collect::<Vec<_>>().join(",")
        }
        let k_por_mb = |l: &Lido| {
            format!(
                "{:.0}",
                (l.pos.residente as f64 - l.montado.residente as f64) / 1_048_576.0
                    / ((l.maior_bloco as f64) / 1_000_000.0).max(0.001)
            )
        };

        for l in &lidos {
            println!(
                "PROBE fala-lote caso={} sent={} loc={} pontos={} locucoes={} \
                 piso={e}/{ep} montado={m}/{mp} com={c}/{cp} pos={p}/{pp} desmontado={d}/{dp} \
                 degrau={gr}/{gp} subida_mount={sm}/{smp} resíduo={rs}/{rsp} \
                 volta_destruir={dv}/{dvp} bloco1={b1} voo_max={vm} voo_vs_com={vc} \
                 blocos={b} vazios={vaz} maior_bloco={mb} mb_s={mbs} progs={pg} prog_fim={pf} \
                 amostras={n} audio_s={au} ms={ms} razao={rz} \
                 k_MiB_por_Mamostra_de_bloco={km} taxa={tx} saiu={s}",
                l.nome,
                l.sent,
                l.locs,
                l.pontos,
                l.locucoes,
                e = mib(l.piso.residente),
                ep = mib(l.piso.privada),
                m = mib(l.montado.residente),
                mp = mib(l.montado.privada),
                c = mib(l.com.residente),
                cp = mib(l.com.privada),
                p = mib(l.pos.residente),
                pp = mib(l.pos.privada),
                d = mib(l.desmontado.residente),
                dp = mib(l.desmontado.privada),
                gr = delta(l.montado.residente, l.pos.residente),
                gp = delta(l.montado.privada, l.pos.privada),
                sm = delta(l.piso.residente, l.montado.residente),
                smp = delta(l.piso.privada, l.montado.privada),
                rs = delta(l.piso.residente, l.desmontado.residente),
                rsp = delta(l.piso.privada, l.desmontado.privada),
                dv = delta(l.montado.residente, l.desmontado.residente),
                dvp = delta(l.montado.privada, l.desmontado.privada),
                b1 = mib(l.bloco1),
                vm = mib(l.voo_max),
                vc = delta(l.com.residente, l.voo_max),
                b = l.blocos,
                vaz = l.vazios,
                mb = l.maior_bloco,
                mbs = format!("{:.2}", l.maior_bloco as f64 / (l.taxa.max(1) as f64)),
                pg = l.progs,
                pf = l.prog_fim,
                n = l.n,
                au = format!("{:.2}", l.n as f64 / (l.taxa.max(1) as f64)),
                ms = l.ms,
                rz = format!("{:.2}", (l.ms as f64 / 1000.0) / (l.n as f64 / l.taxa.max(1) as f64)),
                km = k_por_mb(l),
                tx = l.taxa,
                s = l.saiu,
            );
        }

        // Os dois portões de janela, colunas antes de sentença. A `travessia` é o que a casa
        // perdeu ou ganhou entre o fim de um caso e o chão do seguinte; o `voo_frouxo` é o topo que
        // o callback NÃO viu. O ponto cego continua o da 40, dito em vez de escondido: uma queda
        // que acontece E se recompõe dentro de uma chamada não aparece em nenhum dos dois, e o
        // `pico` mora só no portão e na linha de SALTO.
        let travessia = lidos
            .windows(2)
            .map(|w| w[0].desmontado.residente.saturating_sub(w[1].piso.residente))
            .max()
            .unwrap_or(0);
        let voo_frouxo = lidos
            .iter()
            .map(|l| l.com.residente.saturating_sub(l.voo_max))
            .max()
            .unwrap_or(0);
        let janela_limpa = travessia < 2 * 1_048_576 && voo_frouxo < 2 * 1_048_576;

        let d = |l: &Lido| l.pos.residente as i64 - l.montado.residente as i64;
        let dp = |l: &Lido| l.pos.privada as i64 - l.montado.privada as i64;
        let mb = |l: &Lido| l.maior_bloco as i64;
        let dez = &lidos[3];
        let um = &lidos[0];
        // As duas frações do endereço: em que ponto do caminho entre os extremos está o degrau, e
        // em que ponto está o maior bloco. Iguais é a assinatura do lote sem teto; `f_deg` colado em
        // 1 com `f_mb` no meio é a do texto; `f_deg` colado em 0 é a do platô. A folha leu as duas
        // juntas no `cinco` e adiantadas no `dois`, que é a assinatura de um teto — o joelho é
        // asserido embaixo, em inclinação e não em fração.
        let span_d = (d(um) - d(dez)).max(1);
        let span_mb = (mb(um) - mb(dez)).max(1);
        let f_deg = |l: &Lido| format!("{:.2}", (d(l) - d(dez)) as f64 / span_d as f64);
        let f_mb = |l: &Lido| format!("{:.2}", (mb(l) - mb(dez)) as f64 / span_mb as f64);
        // Razão com denominador não positivo sai `n/d`, não um número. O gate do módulo imprimiu
        // `um_over_dez=349638656.00` com o degrau do `dez` em −484,52 MiB: o `.max(1)` pinou o
        // denominador e a conta virou os bytes crus do numerador. É o `devolvido_pct2=inf` da 37 e o
        // `razao_k10_sobre_k1` da 39 de novo, e a casa corrige a impressão em vez de relê-la.
        let raz = |num: i64, den: i64| -> String {
            if den <= 0 {
                "n/d".to_string()
            } else {
                format!("{:.2}", num as f64 / den as f64)
            }
        };
        println!(
            "PROBE fala-escada degraus_r={a} degraus_p={b} maior_bloco={c} mb_s={e} \
             amostras={f} audio_s={g} blocos={h} pontos={i} locs={ii} \
             f_deg={j} f_mb={k} k_MiB_por_Mamostra_de_bloco={l} \
             um_over_dez={r} um_over_cinco={rc} \
             valida={vl} travessia={tv} voo_frouxo={vf} janela_limpa={jl} \
             alvo_p40_um=+465,95a+466,04 alvo_p40_dez=+92,46a+93,43 teto_p41=2MiB",
            a = lista(&lidos, |x| delta(x.montado.residente, x.pos.residente)),
            b = lista(&lidos, |x| delta(x.montado.privada, x.pos.privada)),
            c = lista(&lidos, |x| x.maior_bloco.to_string()),
            e = lista(&lidos, |x| format!("{:.2}", x.maior_bloco as f64 / 24_000.0)),
            f = lista(&lidos, |x| x.n.to_string()),
            g = lista(&lidos, |x| format!("{:.2}", x.n as f64 / 24_000.0)),
            h = lista(&lidos, |x| x.blocos.to_string()),
            i = lista(&lidos, |x| x.pontos.to_string()),
            ii = lista(&lidos, |x| x.locs.to_string()),
            j = lista(&lidos, f_deg),
            k = lista(&lidos, f_mb),
            l = lista(&lidos, k_por_mb),
            r = raz(d(um), d(dez)),
            rc = raz(d(um), d(&lidos[2])),
            vl = valida,
            tv = dois(travessia),
            vf = dois(voo_frouxo),
            jl = janela_limpa,
        );

        // Comportamento, que vale dentro e fora do suite.
        for l in &lidos {
            assert_eq!(
                l.taxa, 24_000,
                "o caso {} entregou {} Hz: a instância que abriu não é a do catálogo",
                l.nome, l.taxa
            );
            assert!(
                l.saiu,
                "o caso {} não sintetizou nada (`falar` devolveu falso)",
                l.nome
            );
            assert!(
                l.blocos >= 1 && l.n > (l.taxa as usize) / 2,
                "o caso {} deu {} blocos e {} amostras: a boca emudeceu nele",
                l.nome,
                l.blocos,
                l.n
            );
            assert_eq!(
                l.vazios, 0,
                "o caso {} recebeu {} blocos vazios: o que o contador chama de bloco não é áudio",
                l.nome, l.vazios
            );
            assert_eq!(
                l.locucoes, 10,
                "o caso {} tem {} locuções no texto, não dez: o que mudou não foi só o lotejamento",
                l.nome, l.locucoes
            );
            // O botão é o ponto, e ele é contado no texto em vez de presumido: um grupo só não tem
            // ponto nenhum (o controle da 40), e N grupos têm N pontos.
            assert_eq!(
                l.pontos,
                if l.sent == 1 { 0 } else { l.sent },
                "o caso {} tem {} pontos para {} grupos: a escada não está onde o texto diz",
                l.nome,
                l.pontos,
                l.sent
            );
            // A testemunha desta fatia sobre a biblioteca: o lotejamento que o ponto pede é o que
            // sai. Se ela juntasse ou cortasse por outro critério, a escada perde o sentido aqui.
            assert_eq!(
                l.blocos as usize, l.sent,
                "o caso {} deu {} blocos para {} grupos de {} locuções: o ponto não é o botão",
                l.nome,
                l.blocos,
                l.sent,
                l.locs
            );
            assert!(
                l.prog_fim > 0.99 && l.prog_fim <= 1.001,
                "o caso {} terminou com progresso {}: a chamada não foi até o fim do texto",
                l.nome,
                l.prog_fim
            );
            assert!(
                l.voo_max > 0,
                "o caso {} nunca leu o processo dentro do callback: `ajuntar` não rodou nele",
                l.nome
            );
            assert!(
                l.pico > 0.05 && l.pico < 1.0,
                "o caso {} devolveu pico de amplitude {}: síntese muda ou estourada",
                l.nome, l.pico
            );
            // O corte é uniforme: o maior bloco vezes a contada cobre o total, e não o excede em
            // mais de um quinto. Arithmética sobre amostras contadas pelo callback.
            assert!(
                l.maior_bloco * l.blocos as usize >= l.n
                    && l.maior_bloco * l.blocos as usize * 100 < l.n * 120,
                "o caso {} tem maior bloco de {} com {} blocos e {} amostras: o corte não é \
                 uniforme",
                l.nome,
                l.maior_bloco,
                l.blocos,
                l.n
            );
        }
        // A escada tem de descer em tamanho de bloco, senão não há eixo para ler.
        let mbs: Vec<usize> = lidos.iter().map(|l| l.maior_bloco).collect();
        assert!(
            mbs[0] > mbs[1] && mbs[1] > mbs[2] && mbs[2] > mbs[3],
            "o maior bloco não desce com a escada ({}): não há lotejamento para ler",
            mbs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("/")
        );
        // O texto não pode ter mudado junto com o lotejamento: as dez locuções são as mesmas, e o
        // único efeito do ponto é o silêncio de fim de frase. A 40 leu 436 001 sem ponto e
        // 518 941 com dez, razão 1,19; a banda de 1,30 cobre o não-determinismo do int8 (0,21 %
        // registrado nas 38 e 39) e a prosódia, e não cobre um truncamento.
        let n_max = lidos.iter().map(|l| l.n).max().unwrap_or(0);
        let n_min = lidos.iter().map(|l| l.n).min().unwrap_or(1);
        assert!(
            n_max * 100 < n_min * 130,
            "a escada mudou o texto: {} amostras no maior caso contra {} no menor",
            n_max,
            n_min
        );
        // A âncora do meio de baixo tem de ser o caso `dez` da 40, que era dez blocos de ~51 897
        // amostras. **Duas versões desta guarda caíram por motivo que a folha explicou.** A primeira
        // exigia `maior_bloco × blocos == n` exato e foi desmentida por 10 amostras (518 960 contra
        // 518 970) — e as quatro folhas certificadas da 40 a desmentem também, com déficits de 54,
        // 29, 36 e 27. A segunda assere a dispersão em amostras com banda de 256, escrita sobre as
        // isoladas de então (10, 32, 36, 36 e 64 nesta fatia). Três leituras caem fora dela: o gate do
        // módulo (`_41_voz_antes.log`) com **1 299**, o do suite (`_41_verde_antes.log`) com **1 459**,
        // e `_41_prova4.log` com **1 298** — cinco vezes a banda numa corrida de teste único. As três
        // grandes têm o `maior_bloco` em 52 056-52 057 contra 51 897-51 900 das outras cinco,
        // e o que faz ele sair maior não é medido nem atribuído aqui; nenhuma das três imprime sha,
        // de modo que são datadas pelo mtime. O que não se move nas oito leituras desta fatia antes
        // da bateria — quinze com as sete da 40 — é a média do bloco (51 893 a 51 927 aqui, 51 891 a
        // 51 927 nas duas, 36 amostras de largura somando) e a ordem de grandeza da dispersão (10 a
        // 1 459 amostras, 0,002 % a 0,281 % do total). A guarda fica em duas partes, ambas de
        // comportamento e ambas antes do portão: a média numa janela, e a dispersão como fração do
        // total — 1 % cobre o pior 0,281 % medido e não cobre um truncamento, que é o que ela jura.
        let folga_dez = dez
            .maior_bloco
            .saturating_mul(dez.blocos as usize)
            .saturating_sub(dez.n);
        let media_dez = dez.n / (dez.blocos.max(1) as usize);
        assert!(
            media_dez > 50_000 && media_dez < 54_000,
            "o caso âncora `dez` dá blocos de {} amostras em média sobre {} no total: não são os \
             ~51 897 que a 40 releu, e a comparação entre as duas folhas cai com isto",
            media_dez,
            dez.n
        );
        assert!(
            folga_dez * 100 < dez.n,
            "o caso âncora `dez` tem {} de dispersão sobre {} amostras, mais de 1 % do total: o \
             corte deixou de ser uniforme e a escada não lê um eixo só",
            folga_dez,
            dez.n
        );

        if !valida || !janela_limpa {
            println!(
                "PROBE fala-lote SALTO das magnitudes: valida={} janela_limpa={} com piso \
                 de {} MiB, {} MiB de pico, {} MiB de travessia entre casos e {} MiB de voo \
                 frouxo — o degrau pelo lotejamento se lê nas corridas isoladas",
                valida,
                janela_limpa,
                mib(piso0.residente),
                mib(piso0.pico),
                dois(travessia),
                dois(voo_frouxo),
            );
            return;
        }

        // Daqui em diante é corrida limpa. O que a fatia procura é impresso acima; as guardas
        // abaixo são o que não pode contrariar as 37, 38, 39 e 40. Duas delas — a escada monotônica e
        // a coincidência de frações — nasceram como previsões deixadas pela 40, e a primeira folha
        // desmentiu a segunda e a âncora exata do `dez`; foram reescritas contra ela, como as 38, 39
        // e 40 fizeram, e o que mudou está dito na docstring e na passagem.
        for l in &lidos {
            assert!(
                d(l) > 0,
                "o caso {} não pesou nada acima do modelo montado: platô {} MiB contra \
                 montado {} MiB",
                l.nome,
                mib(l.pos.residente),
                mib(l.montado.residente)
            );
            // O custo chega com o bloco: a 40 leu `bloco1` de 265,7 a 265,9 contra `montado` de
            // 202, e 678,3 a 681,1 contra 207,3 a 210,1 — quase todo o degrau já estava na mão na
            // primeira leitura do callback.
            assert!(
                l.bloco1 >= l.montado.residente,
                "o caso {} pesou {} MiB no primeiro bloco contra um modelo montado de {} MiB: a \
                 conta do lote não fecha por cima",
                l.nome,
                mib(l.bloco1),
                mib(l.montado.residente)
            );
            // Soltar o `Vec` devolve no máximo os bytes que ele segurava — 4 por amostra. É a
            // guarda da 40, agora com um caso de 1,74 MiB de payload na mão.
            let devolvido = l.com.residente.saturating_sub(l.pos.residente);
            assert!(
                devolvido <= (4 * l.n as u64) + 1_048_576,
                "o caso {} devolveu {} MiB ao soltar um `Vec` de {} bytes: o platô lido não é \
                 da biblioteca",
                l.nome,
                mib(devolvido),
                4 * l.n
            );
            // O resíduo do ciclo é banda, não direção — a régua que a 40 teve de reescrever porque
            // a primeira folha lhe leu −0,70 no controle.
            let residuo = l.desmontado.residente as i64 - l.piso.residente as i64;
            assert!(
                residuo.abs() < 40 * 1_048_576,
                "o caso {} terminou {} MiB fora do próprio piso depois do `destruir_tts`, fora \
                 da banda que as quatro fatias anteriores deixam",
                l.nome,
                sinal(residuo)
            );
            // Desmontar devolve o lote: a 40 deixou `desmontado` entre 41,2 e 44,2 de residente
            // depois de um bloco de 436 106 amostras, e a conta não pode depender do lotejamento.
            assert!(
                l.desmontado.residente < 60 * 1_048_576,
                "o caso {} deixou {} MiB de pé depois do `destruir_tts`: o lote não voltou",
                l.nome,
                mib(l.desmontado.residente)
            );
        }
        // As duas âncoras releem a 40, e é por elas que a escada tem alvo: se o `um` não pesar
        // ~+466 ou o `dez` não pesar ~+93, esta folha não é a continuação daquela.
        let d_um = d(um);
        let d_dez = d(dez);
        assert!(
            d_um > 456 * 1_048_576 && d_um < 476 * 1_048_576,
            "o caso `um` pesou {} MiB, fora da banda que a 40 leu para o controle (+465,95 a \
             +466,04): a escada não está medindo o mesmo fenômeno",
            sinal(d_um)
        );
        assert!(
            d_dez > 90 * 1_048_576 && d_dez < 96 * 1_048_576,
            "o caso `dez` pesou {} MiB, fora da banda que a 40 leu para dez sentenças (+92,46 a \
             +93,43): a escada não está medindo o mesmo fenômeno",
            sinal(d_dez)
        );
        assert!(
            d_um * 10 > d_dez * 35 && d_um * 10 < d_dez * 70,
            "a razão `um` sobre `dez` saiu {:.2}, fora da banda 4,97 a 5,04 lida pela 40 em \
             quatro folhas",
            d_um as f64 / (d_dez.max(1) as f64)
        );
        // A hipótese do endereço em asserção: o degrau desce com o lote. Se a folha ler platô nos
        // três primeiros casos, isto cai por motivo legítimo e a régua é reescrita contra a medida.
        assert!(
            d(um) > d(&lidos[1])
                && d(&lidos[1]) > d(&lidos[2])
                && d(&lidos[2]) > d(dez),
            "os degraus não descem com a escada: {} MiB em blocos de 10, 5, 2 e 1 locuções",
            lista(&lidos, |l| sinal(d(l)))
        );
        // O discriminador do endereço, reescrito contra a folha. A primeira versão pedia coincidência
        // entre `f_deg` e `f_mb` nos dois casos do meio: o `cinco` leu 0,20 contra 0,11 (dentro da
        // banda de 0,15) e o `dois` leu 0,88 contra 0,46 — vermelha por motivo que a própria folha
        // explica, porque os privados daquele caso já estavam no teto de +496,26 MiB, e um degrau que
        // bate em teto não acompanha o bloco. Onde o teto não alcança, a coincidência vale e fica
        // assida; onde ele alcança, o que se assere é a plataforma de inclinação e o joelho.
        let incl = |l: &Lido| {
            (d(l) as f64 / 1_048_576.0) / ((mb(l) as f64 / 1_000_000.0).max(0.001))
        };
        let fd = |l: &Lido| (d(l) - d_dez) as f64 / span_d as f64;
        let fm = |l: &Lido| (mb(l) - mb(dez)) as f64 / span_mb as f64;
        assert!(
            (fd(&lidos[2]) - fm(&lidos[2])).abs() < 0.15,
            "o caso `cinco` está em {:.2} do caminho do degrau e {:.2} do caminho do bloco: longe \
             do teto as duas frações não andam juntas, e o eixo não é o do lote",
            fd(&lidos[2]),
            fm(&lidos[2])
        );
        assert!(
            fd(&lidos[1]) - fm(&lidos[1]) > 0.15,
            "o caso `dois` está em {:.2} do caminho do degrau e {:.2} do do bloco: ele não passou \
             do degrau que o seu bloco paga, e o joelho que esta fatia leu no topo da escada não \
             existe sem ele",
            fd(&lidos[1]),
            fm(&lidos[1])
        );
        // Os três casos abaixo do teto têm a mesma inclinação — 1851, 1805 e 1789 MiB por Mamostra de
        // bloco na folha que escreveu a banda, 3,5 % de ponta a ponta. É isto, e não a coincidência de
        // frações, que responde «o custo é do lote».
        for l in [&lidos[1], &lidos[2], dez] {
            assert!(
                incl(l) > 1700.0 && incl(l) < 1950.0,
                "o caso {} cobrou {:.0} MiB por Mamostra de maior bloco, fora da plataforma de 1789 \
                 a 1851 que a folha leu nos casos abaixo do teto",
                l.nome,
                incl(l)
            );
        }
        // E o `um` é o joelho: cobra 1071, 40 % abaixo da plataforma, com o bloco 1,92 vez o do
        // `dois`. Sem o joelho, a história do teto cai — por isso ele é asserção e não comentário.
        assert!(
            incl(um) * 100.0 < incl(dez) * 80.0,
            "o caso `um` cobrou {:.0} MiB por Mamostra contra {:.0} do `dez`: o topo da escada não \
             entortou, e a leitura do teto desce com isto",
            incl(um),
            incl(dez)
        );
        // As colunas de privados confirmam as de residente no mesmo passo: a 40 leu +496,10 a
        // +496,11 no controle e +99,86 a +101,32 no platô, e a escada tem de cair entre elas.
        let dp_um = dp(um);
        let dp_dez = dp(dez);
        let dp_dois = dp(&lidos[1]);
        assert!(
            dp_um > 480 * 1_048_576 && dp_um < 512 * 1_048_576,
            "o caso `um` subiu {} MiB de privados contra os +496,10 a +496,11 da 40",
            sinal(dp_um)
        );
        assert!(
            dp_dez > 95 * 1_048_576 && dp_dez < 106 * 1_048_576,
            "o caso `dez` subiu {} MiB de privados contra os +99,86 a +101,32 da 40",
            sinal(dp_dez)
        );
        // O teto em si, que é o achado da fatia: `um` (bloco de 18,19 s) e `dois` (dois de 9,49 s)
        // subiram os mesmos +496,26 MiB de privados, 0,00 de diferença impressa, contra os ~+800 que
        // a inclinação do `dois` previa para o bloco do `um`. Não falta lote — chegou o teto. A banda
        // de 8 MiB é larga de propósito: a folha que a escreveu tem 0,00, e a 40 tem 0,01 entre
        // quatro folhas.
        assert!(
            dp_dois > 480 * 1_048_576 && dp_dois < 512 * 1_048_576,
            "o caso `dois` subiu {} MiB de privados, fora da banda do teto que a folha leu no `um`",
            sinal(dp_dois)
        );
        let dif_teto = (dp_um - dp_dois).abs();
        assert!(
            dif_teto < 8 * 1_048_576,
            "os privados do `um` e do `dois` diferem {} MiB: o degrau de privados não está num teto, \
             e sem teto não há joelho que ler",
            sinal(dif_teto)
        );
    }

}
