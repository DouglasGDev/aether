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
}
