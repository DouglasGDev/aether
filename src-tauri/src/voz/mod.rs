//! A voz do Aether: fala, escuta e os modelos que cada uma precisa.
//!
//! Tudo aqui é local. O runtime de síntese e reconhecimento é o sherpa-onnx
//! vendorizado no repositório, carregado em tempo de execução; os modelos vêm do
//! release do sherpa-onnx e do HuggingFace para o disco do aplicativo, e a
//! decisão de que foi dito acontece na máquina, nunca num serviço de terceiro.
//!
//! Se a DLL não estiver ao lado do executável, nada neste módulo funciona — e
//! nada disto impede o resto do aplicativo de abrir. A voz é um recurso, não um
//! pré-requisito do processo.

pub mod baixar;
pub mod escuta;
pub mod fala;
pub mod ffi;
pub mod modelos;

use crate::idiomas::tr;
use crate::state::trava_estado;
use escuta::Escuta;
use fala::Parlante;
use ffi::Sherpa;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use baixar::VozEvento;
pub use modelos::{CATALOGO_VOZ, EspecVoz, Servico, StatusVoz, VOZES_KOKORO, Voz};

/// O que o usuário escolheu na tela de voz, guardado em `voz.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ajustes {
    /// Ler a resposta em voz alta quando ela terminar.
    pub auto_falar: bool,
    /// Id do modelo de fala no catálogo.
    pub modelo_fala: String,
    /// Alto-falante do modelo: 42 é a Dora, 43 o Alex, 44 o Santa.
    pub sid: i32,
    pub velocidade: f32,
    /// Id do modelo de escuta; vazio desliga o microfone.
    pub modelo_escuta: String,
    /// Nome do microfone escolhido na tela; vazio é o que o sistema usa.
    pub entrada: String,
}

impl Default for Ajustes {
    fn default() -> Self {
        Ajustes {
            auto_falar: false,
            modelo_fala: "kokoro-ptbr".to_string(),
            // A primeira voz da lista é feminina: é a que mais gente espera
            // ouvir ao ligar a fala pela primeira vez.
            sid: 42,
            velocidade: 1.0,
            modelo_escuta: "whisper-base".to_string(),
            // Ninguém é gravado por um microfone que o dono não escolheu: sem
            // escolha, vale o padrão do Windows.
            entrada: String::new(),
        }
    }
}

impl Ajustes {
    /// Um ajuste lido do disco só vale se o modelo existir no catálogo e for do
    /// serviço: um `voz.json` escrito à mão não pode apontar a fala para um
    /// Whisper.
    fn valido(&self) -> Result<(), String> {
        modelo_de(&self.modelo_fala, Servico::Fala)?;
        if self.modelo_escuta.is_empty() {
            return Ok(());
        }
        modelo_de(&self.modelo_escuta, Servico::Escuta).map(|_| ())
    }

    /// As escolhas guardadas. Um arquivo que não existe ainda é o padrão; um que
    /// existe e não bate é um defeito que a tela precisa ver, não engolir.
    fn carregar(caminho: &Path) -> Result<Ajustes, String> {
        let texto = match std::fs::read_to_string(caminho) {
            Ok(texto) => texto,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Ajustes::default()),
            Err(e) => {
                return Err(tr(
                    "erros.vozFalhaLerAjustes",
                    &[
                        ("caminho", &caminho.display().to_string()),
                        ("detalhe", &e.to_string()),
                    ],
                ));
            }
        };
        let ajustes: Ajustes = serde_json::from_str(&texto).map_err(|e| {
            tr(
                "erros.vozAjustesInvalidos",
                &[
                    ("caminho", &caminho.display().to_string()),
                    ("detalhe", &e.to_string()),
                ],
            )
        })?;
        ajustes.valido()?;
        Ok(Ajustes {
            velocidade: na_faixa(ajustes.velocidade),
            ..ajustes
        })
    }

    /// Escrita atômica: ou o JSON inteiro está no disco, ou fica o anterior. Um
    /// meio arquivo lido na próxima abertura seria um ajuste perdido em silêncio.
    fn salvar(&self, caminho: &Path) -> Result<(), String> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                tr(
                    "erros.vozFalhaCriarPasta",
                    &[("pasta", &pai.display().to_string()), ("detalhe", &e.to_string())],
                )
            })?;
        }
        let texto = serde_json::to_string_pretty(self)
            .map_err(|e| tr("erros.vozFalhaSerializar", &[("detalhe", &e.to_string())]))?;
        let temporario = caminho.with_extension("json.tmp");
        std::fs::write(&temporario, &texto).map_err(|e| {
            tr(
                "erros.vozFalhaEscrever",
                &[("caminho", &temporario.display().to_string()), ("detalhe", &e.to_string())],
            )
        })?;
        std::fs::rename(&temporario, caminho).map_err(|e| {
            tr(
                "erros.vozFalhaSubstituir",
                &[("caminho", &caminho.display().to_string()), ("detalhe", &e.to_string())],
            )
        })?;
        Ok(())
    }
}

/// A mesma faixa que o falante impõe ao pedido: guardar uma velocidade que ele
/// recusaria é prometer um ritmo que nunca toca.
fn na_faixa(velocidade: f32) -> f32 {
    velocidade.clamp(fala::VELOCIDADE_MÍNIMA, fala::VELOCIDADE_MÁXIMA)
}

/// O pulso que a tela lê a cada quadro: três atômicos do motor, nenhum acesso a
/// disco. É o que mantém o medidor do microfone e o botão de parar a fala vivos
/// sem reler o catálogo de modelos.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Medidor {
    pub falando: bool,
    pub ouvindo: bool,
    pub nivel: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dispositivos {
    /// Nome do alto-falante padrão do sistema agora.
    pub saida: Option<String>,
    /// O microfone que a captura vai abrir: o escolhido, ou o padrão do sistema.
    pub entrada: Option<String>,
    /// Todo microfone que o sistema mostra, na ordem dele.
    pub entradas: Vec<String>,
}

/// O que a tela de voz lê: se a voz existe, o que está escolhido, o que está
/// instalado e o que o microfone está fazendo agora.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoVoz {
    pub disponivel: bool,
    /// Por que não está disponível, quando não está.
    pub motivo: Option<String>,
    pub ajustes: Ajustes,
    pub modelos: Vec<StatusVoz>,
    pub vozes: &'static [Voz],
    pub falando: bool,
    pub ouvindo: bool,
    /// Pico do microfone neste instante, de 0 a 1.
    pub nivel: f32,
    /// O que está errado agora: a fala ou a escuta que falhou, ou o `voz.json`
    /// que não pôde ser lido.
    pub erro: Option<String>,
    pub dispositivos: Dispositivos,
    /// Ids dos modelos de voz com download em curso.
    pub baixando: Vec<String>,
}

/// Quanto tempo a voz fica de pé depois do último som. Dez minutos, o mesmo fôlego do
/// modelo de conversa ([`crate::state::FOLGA_MOTOR`]): a pergunta que os dois respondem é a
/// mesma — «a pessoa saiu?» — e dois números diferentes seriam dois acordos sobre quando a
/// casa está vazia. O preço de devolver é conhecido e medido nesta máquina: reabrir o Kokoro
/// custa ~1 s, lido como a diferença entre a primeira amostra da noite (pulso 2 038 ms depois
/// do toque, com a instância nascendo) e uma amostra com a instância quente (1 013 ms) —
/// `scratch/_30_prever.log:5`, `scratch/_30_prever_quente.log:5`.
pub const FOLGA_VOX: Duration = Duration::from_secs(10 * 60);

/// O carimbo do último som da voz, em milissegundos desde a era. Um relógio só para os dois
/// motores porque a casa tem uma noção de ocioso só: quem fala e quem ouve são moradores
/// diferentes da mesma folga, e dois carimbos seriam duas respostas para «a pessoa saiu?».
/// Zero não é «há muito tempo» — é «esta execução nunca abriu peso nenhum», e a conta aceita
/// os dois sentidos: carregado agora, ou já devolvido.
#[derive(Default)]
struct Relogio {
    usado_em: AtomicU64,
}

impl Relogio {
    /// O instante em que um dos motores tocou num som de verdade. Chamado pelas threads,
    /// nunca pela olhada: quem sabe do áudio é quem o manuseia.
    fn tocar(&self) {
        self.usado_em.store(crate::agenda::agora_ms(), Ordering::Relaxed);
    }

    /// Depois de devolver a instância não há o que contar: o carimbo volta a zero para o
    /// próximo toque do relógio não achar trabalho feito onde já caiu.
    fn zerar(&self) {
        self.usado_em.store(0, Ordering::Relaxed);
    }
}

/// A conta nua do descanso da voz: um morador falando ou gravando veta a olhada — a folga
/// conta do FIM do uso, e cortar no meio de uma frase jogaria fora o áudio de quem acabou de
/// falar — e nos demais casos vale a régua única da casa
/// ([`crate::ai::memoria::hora_de_esfriar`]): zero nunca derruba, e um relógio que voltou
/// (ajuste do sistema, suspensão da máquina) também não. Separada do método para que a decisão
/// seja testável sem DLL, sem microfone e sem alto-falante: o que existe atrás daqui é um
/// ponteiro cru do sherpa-onnx.
fn hora_de_descansar(usado: u64, agora: u64, folga_ms: u64, em_uso: bool) -> bool {
    !em_uso && crate::ai::memoria::hora_de_esfriar(usado, agora, folga_ms)
}

/// A voz inteira do aplicativo: o runtime carregado, a boca, o ouvido e as
/// escolhas guardadas.
pub struct MotorVoz {
    sherpa: Option<Arc<Sherpa>>,
    motivo: Option<String>,
    parlante: Option<Parlante>,
    escuta: Option<Escuta>,
    /// Compartilhado com as duas threads: elas é que sabem quando o som realmente
    /// aconteceu, e é delas que o carimbo vem.
    relogio: Arc<Relogio>,
    ajustes: Mutex<Ajustes>,
    /// Um `voz.json` ilegível: a voz segue com o padrão, mas a tela fica sabendo.
    aviso: Option<String>,
    /// `models/voz`, onde os modelos moram.
    raiz: PathBuf,
    ajustes_path: PathBuf,
    /// Um cancelador por download em curso: a UI precisa poder parar sem
    /// esperar a barra chegar ao fim.
    downloads: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl MotorVoz {
    /// Abre o sherpa-onnx e lê as escolhas guardadas. Nada aqui baixa modelo
    /// nenhum nem abre peso: só carrega a DLL e o JSON.
    pub fn novo(pastas_dll: &[PathBuf], raiz: PathBuf, ajustes_path: PathBuf) -> MotorVoz {
        let (sherpa, motivo) = match Sherpa::abrir(pastas_dll) {
            Ok((sherpa, _caminho)) => (Some(Arc::new(sherpa)), None),
            Err(motivo) => (None, Some(motivo)),
        };
        let relogio = Arc::new(Relogio::default());
        let (parlante, escuta) = match sherpa.as_ref() {
            Some(sherpa) => (
                Parlante::novo(Arc::clone(sherpa), Arc::clone(&relogio)).ok(),
                Some(Escuta::novo(Arc::clone(sherpa), Arc::clone(&relogio))),
            ),
            None => (None, None),
        };
        let (ajustes, aviso) = match Ajustes::carregar(&ajustes_path) {
            Ok(ajustes) => (ajustes, None),
            Err(aviso) => (Ajustes::default(), Some(aviso)),
        };
        MotorVoz {
            sherpa,
            motivo,
            parlante,
            escuta,
            relogio,
            aviso,
            ajustes: Mutex::new(ajustes),
            raiz,
            ajustes_path,
            downloads: Mutex::new(HashMap::new()),
        }
    }

    pub fn disponivel(&self) -> bool {
        self.sherpa.is_some()
    }

    pub fn ajustes(&self) -> Ajustes {
        // Dado puro: `Ajustes` só muda pela atribuição inteira de `ajustar`, e
        // isto é lido por comando síncrono da tela (`estado`), onde um panic
        // fecharia o aplicativo em vez de mostrar a voz.
        trava_estado(&self.ajustes).clone()
    }

    /// Grava as escolhas e as devolve. Cada modelo é conferido contra o
    /// catálogo: um id que não existe é recusado em vez de trocado por outro.
    pub fn ajustar(&self, novos: Ajustes) -> Result<Ajustes, String> {
        novos.valido()?;
        let guardados = Ajustes {
            velocidade: na_faixa(novos.velocidade),
            ..novos
        };
        guardados.salvar(&self.ajustes_path)?;
        *trava_estado(&self.ajustes) = guardados.clone();
        Ok(guardados)
    }

    /// Fala com a voz e a velocidade escolhidas. É o caminho da resposta do
    /// assistente: o texto vem como está e a limpeza é a do falante.
    pub fn dizer(&self, texto: &str) -> Result<(), String> {
        let ajustes = self.ajustes();
        self.falar_com(texto, &ajustes.modelo_fala, ajustes.sid, ajustes.velocidade)
    }

    /// Amostra uma voz da lista sem mudar o que está guardado.
    pub fn prever(
        &self,
        texto: &str,
        id_voz: &str,
        sid: i32,
        velocidade: f32,
    ) -> Result<(), String> {
        self.falar_com(texto, id_voz, sid, velocidade)
    }

    fn falar_com(
        &self,
        texto: &str,
        id_voz: &str,
        sid: i32,
        velocidade: f32,
    ) -> Result<(), String> {
        let parlante = self.parlante.as_ref().ok_or_else(|| self.indisponivel())?;
        let espec = modelo_de(id_voz, Servico::Fala)?;
        self.baixado(espec)?;
        parlante.dizer(&modelos::modelo_dir(&self.raiz, espec), texto, sid, velocidade)
    }

    /// Grava em WAV o áudio exato que passou pelo alto-falante. É a prova de fim
    /// a fim da fala: sem ela, só a orelha de quem ouve confere se saiu som.
    pub fn gravar(&self, texto: &str, destino: &Path) -> Result<(), String> {
        let ajustes = self.ajustes();
        let parlante = self.parlante.as_ref().ok_or_else(|| self.indisponivel())?;
        let espec = modelo_de(&ajustes.modelo_fala, Servico::Fala)?;
        self.baixado(espec)?;
        parlante.dizer_e_gravar(
            &modelos::modelo_dir(&self.raiz, espec),
            texto,
            ajustes.sid,
            ajustes.velocidade,
            destino,
        )
    }

    pub fn parar_fala(&self) {
        if let Some(parlante) = self.parlante.as_ref() {
            parlante.parar();
        }
    }

    pub fn falando(&self) -> bool {
        self.parlante.as_ref().is_some_and(|p| p.falando())
    }

    /// Liga o microfone com o modelo de escuta escolhido.
    pub fn ouvir(&self) -> Result<(), String> {
        let ajustes = self.ajustes();
        let escuta = self.escuta.as_ref().ok_or_else(|| self.indisponivel())?;
        if ajustes.modelo_escuta.is_empty() {
            return Err(tr("erros.vozSemModeloDeEscuta", &[]));
        }
        let espec = modelo_de(&ajustes.modelo_escuta, Servico::Escuta)?;
        self.baixado(espec)?;
        escuta.ouvir(ajustes.entrada)
    }

    /// Desliga o microfone e devolve o texto que o Whisper leu.
    pub fn transcrever(&self) -> Result<String, String> {
        let ajustes = self.ajustes();
        let escuta = self.escuta.as_ref().ok_or_else(|| self.indisponivel())?;
        let espec = modelo_de(&ajustes.modelo_escuta, Servico::Escuta)?;
        escuta.transcrever(&modelos::modelo_dir(&self.raiz, espec), espec)
    }

    /// Interrompe a captura sem transcrever: soltar o botão para cancelar não é
    /// pedir texto de um áudio que ninguém quis gravar.
    pub fn descartar_escuta(&self) {
        if let Some(escuta) = self.escuta.as_ref() {
            escuta.descartar();
        }
    }

    /// Solta um modelo do disco para que ele possa ser apagado. No Windows um
    /// `.onnx` aberto pela onnxruntime não é removível, então apagar sem isto
    /// deixaria um erro de sistema no meio de uma ação do usuário.
    ///
    /// A fala espera o acuse da thread que abriu o modelo; sem acuse, devolve
    /// erro e nada é apagado.
    pub fn liberar(&self, espec: &EspecVoz) -> Result<(), String> {
        let dir = modelos::modelo_dir(&self.raiz, espec);
        match espec.servico {
            Servico::Fala => match self.parlante.as_ref() {
                Some(parlante) if parlante.largar(&dir) => Ok(()),
                Some(_) => Err(tr(
                    "erros.vozFalaNaoLiberou",
                    &[("nome", espec.nome)],
                )),
                // Sem motor aberto não há instância nenhuma segurando o disco.
                None => Ok(()),
            },
            Servico::Escuta => {
                if let Some(escuta) = self.escuta.as_ref() {
                    escuta.largar(&dir);
                }
                Ok(())
            }
        }
    }

    /// Devolve a memória que a voz prende quando ninguém fala nem ouve há `folga`. Não é o
    /// [`Self::liberar`]: aquele solta um modelo escolhido pela pessoa para que o arquivo
    /// possa sair do disco, e para isso corta o áudio em curso; este solta o que estiver de pé
    /// porque a casa esvaziou, e por isso não corta nada — uma fala enfileirada um instante
    /// antes do descanso é falada até o fim e a instância cai depois, porque o acuse entra na
    /// mesma fila e sai atrás dele. As escolhas do `voz.json`, o índice e o histórico ficam
    /// onde estão: devolver memória não é mudar de ideia.
    ///
    /// Cai o que a thread tem aberto, não o que o ajuste nomeia — trocar de modelo deixa a
    /// instância velha de pé até a próxima fala, e um descanso que olhasse só para o escolhido
    /// devolveria nada justamente nesse caso.
    ///
    /// Quem grava o carimbo são as threads, nos pontos em que o som realmente acontece: a fala
    /// ao enfileirar e ao terminar cada frase, a escuta ao apertar o botão e ao devolver o
    /// texto. A olhada não escreve um carimbo próprio — um segundo registro do «quando» seria
    /// uma segunda conta, e a que ela leria seria a mais atrasada das duas.
    ///
    /// Passa a vez, nunca espera: é chamada do relógio de 30 s do aplicativo, e o reconhecedor
    /// pode estar nas mãos de uma decodificação. Devolve `true` só quando havia instância e
    /// ela caiu.
    pub fn descansar_se_ocioso(&self, folga: Duration) -> bool {
        if !hora_de_descansar(
            self.relogio.usado_em.load(Ordering::Relaxed),
            crate::agenda::agora_ms(),
            folga.as_millis() as u64,
            self.falando() || self.ouvindo(),
        ) {
            return false;
        }
        let mut caiu = false;
        if let Some(parlante) = self.parlante.as_ref() {
            caiu |= parlante.descansar();
        }
        if let Some(escuta) = self.escuta.as_ref() {
            caiu |= escuta.descansar();
        }
        if caiu {
            self.relogio.zerar();
        }
        caiu
    }

    pub fn ouvindo(&self) -> bool {
        self.escuta.as_ref().is_some_and(|e| e.ouvindo())
    }

    pub fn nivel(&self) -> f32 {
        self.escuta.as_ref().map(Escuta::nivel).unwrap_or(0.0)
    }

    /// O que a tela de voz mostra inteiro, lido do disco e das threads agora.
    pub fn estado(&self) -> EstadoVoz {
        let erro_fala = self.parlante.as_ref().and_then(|p| p.erro());
        let erro_escuta = self.escuta.as_ref().and_then(|e| e.erro());
        let erro = erro_fala.or(erro_escuta).or_else(|| self.aviso.clone());
        let ajustes = self.ajustes();
        EstadoVoz {
            disponivel: self.disponivel(),
            motivo: self.motivo.clone(),
            modelos: modelos::todos_status(&self.raiz),
            vozes: &VOZES_KOKORO,
            falando: self.falando(),
            ouvindo: self.ouvindo(),
            nivel: self.nivel(),
            erro,
            dispositivos: ler_dispositivos(&ajustes.entrada),
            baixando: self.baixando(),
            ajustes,
        }
    }

    /// Onde os modelos de voz ficam: serve para o gerenciador apagar o LLM sem
    /// tocar nesta pasta.
    pub fn raiz(&self) -> &Path {
        &self.raiz
    }

    fn indisponivel(&self) -> String {
        self.motivo
            .clone()
            .unwrap_or_else(|| tr("erros.vozNaoDisponivel", &[]))
    }

    fn baixado(&self, espec: &'static EspecVoz) -> Result<(), String> {
        if modelos::status(&self.raiz, espec).baixado {
            Ok(())
        } else {
            Err(tr("erros.vozModeloNaoBaixado", &[("nome", espec.nome)]))
        }
    }

    /// Registra um download. Devolve None se este modelo já está baixando: duas
    /// tarefas escreveriam no mesmo `.part`.
    pub fn iniciar_download(&self, id: &str) -> Option<Arc<AtomicBool>> {
        let mut cursos = trava_estado(&self.downloads);
        if cursos.contains_key(id) {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        cursos.insert(id.to_string(), Arc::clone(&cancel));
        Some(cancel)
    }

    pub fn encerrar_download(&self, id: &str) {
        trava_estado(&self.downloads).remove(id);
    }

    pub fn cancelar_download(&self, id: &str) -> bool {
        match trava_estado(&self.downloads).get(id) {
            Some(cancel) => {
                cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn baixando(&self) -> Vec<String> {
        let mut ids: Vec<String> = trava_estado(&self.downloads).keys().cloned().collect();
        ids.sort();
        ids
    }
}

/// Acha a entrada do catálogo e confere o serviço: não se fala com um Whisper
/// nem se escuta com um Kokoro.
pub fn modelo_de(id: &str, servico: Servico) -> Result<&'static EspecVoz, String> {
    let espec =
        modelos::encontrar(id).ok_or_else(|| tr("erros.vozModeloNaoCatalogado", &[("id", id)]))?;
    if espec.servico != servico {
        let pedido = nome_servico(servico);
        return Err(tr(
            "erros.vozServicoTrocado",
            &[("nome", espec.nome), ("servico", &pedido)],
        ));
    }
    Ok(espec)
}

fn nome_servico(servico: Servico) -> String {
    match servico {
        Servico::Fala => tr("voz.servicoFala", &[]),
        Servico::Escuta => tr("voz.servicoEscuta", &[]),
    }
}

/// Os aparelhos que a voz pode usar, lidos na hora: um fone desligado some da
/// lista entre duas aberturas da tela, e uma lista velha viraria um botão morto.
fn ler_dispositivos(escolhida: &str) -> Dispositivos {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let nome = |device: &cpal::Device| {
        device
            .description()
            .ok()
            .map(|d| d.name().to_owned())
            .filter(|n| !n.is_empty())
    };
    let entradas = host
        .input_devices()
        .map(|todos| todos.filter_map(|d| nome(&d)).collect())
        .unwrap_or_default();
    let escolha = (!escolhida.is_empty()).then(|| escolhida.to_owned());
    Dispositivos {
        saida: host.default_output_device().as_ref().and_then(&nome),
        // O que a captura vai abrir: a escolha da tela, ou o do sistema.
        entrada: escolha.or_else(|| host.default_input_device().as_ref().and_then(&nome)),
        entradas,
    }
}

/// As pastas onde o aplicativo procura a DLL. Num teste o executável está em
/// `target/debug/deps`, um nível abaixo de onde o build a publica.
///
/// Vive no módulo e não dentro de `testes` porque dois módulos de teste leem
/// daqui: o do `voz` e o do `escuta`. A testemunha do `WouldBlock` só pode morar
/// no segundo — `recon` é privado de `escuta.rs` — e ela precisa da DLL e da raiz
/// dos modelos iguais às que este módulo já usa.
#[cfg(test)]
pub(super) fn pastas_da_dll() -> Vec<PathBuf> {
    let exe = std::env::current_exe().expect("o teste roda de um executável");
    let mut pastas = Vec::new();
    let mut atual = exe.parent().map(Path::to_path_buf);
    for _ in 0..3 {
        let Some(pasta) = atual else { break };
        if pasta.join("sherpa-onnx-c-api.dll").is_file() {
            pastas.push(pasta.clone());
        }
        atual = pasta.parent().map(Path::to_path_buf);
    }
    pastas
}

/// A mesma raiz que o aplicativo monta em `app_local_data_dir()/models/voz`.
#[cfg(test)]
pub(super) fn raiz_dos_modelos() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").expect("o Windows tem LOCALAPPDATA")
    } else {
        std::env::var_os("XDG_DATA_HOME").or_else(|| {
            std::env::var_os("HOME")
                .map(|h| format!("{}/.local/share", h.to_string_lossy()).into())
        }).expect("uma pasta de dados do usuário")
    };
    PathBuf::from(base).join("ai.aether.core").join("models").join("voz")
}

#[cfg(test)]
mod testes {
    use super::*;

    /// O corpo de `fn nome`, do `{` da assinatura até o `}` que fecha no mesmo nível.
    ///
    /// Vive no módulo e não dentro de um teste porque duas varreduras leem daqui — a
    /// do descanso e a do ouvido — e duas cópias de uma agulha são duas agulhas que
    /// podem divergir sem que nada perceba.
    fn corpo(fonte: &str, assinatura: &str) -> String {
        let inicio = fonte
            .find(assinatura)
            .unwrap_or_else(|| panic!("assinatura ausente: {assinatura}"));
        let abre = fonte[inicio..]
            .find('{')
            .expect("o corpo de uma função abre com chave");
        let mut nivel = 0usize;
        let mut saida = String::new();
        for ch in fonte[inicio + abre..].chars() {
            match ch {
                '{' => nivel += 1,
                '}' => {
                    nivel -= 1;
                    if nivel == 0 {
                        saida.push('}');
                        break;
                    }
                }
                _ => {}
            }
            saida.push(ch);
        }
        saida
    }

    /// Um motor aberto sem DLL nenhuma: a voz está desligada, mas nada disto
    /// quebra, e toda recusa chega com motivo.
    fn sem_dll() -> MotorVoz {
        let raiz =
            std::env::temp_dir().join(format!("aether-voz-sem-dll-{}", std::process::id()));
        MotorVoz::novo(&[], raiz.clone(), raiz.join("voz.json"))
    }

    #[test]
    fn o_padrao_fala_com_a_primeira_voz_do_kokoro() {
        let ajustes = Ajustes::default();
        assert_eq!(ajustes.modelo_fala, "kokoro-ptbr");
        assert_eq!(ajustes.sid, 42);
        assert_eq!(ajustes.velocidade, 1.0);
        assert!(ajustes.valido().is_ok());
        // Ninguém é falado por acaso na primeira vez: o auto-falar é escolha.
        assert!(!ajustes.auto_falar);
    }

    #[test]
    fn um_whisper_nao_fala_e_um_kokoro_nao_escuta() {
        assert!(modelo_de("whisper-base", Servico::Fala).is_err());
        assert!(modelo_de("kokoro-ptbr", Servico::Escuta).is_err());
        assert!(modelo_de("quem-nunca-existiu", Servico::Fala).is_err());
        assert_eq!(modelo_de("whisper-tiny", Servico::Escuta).unwrap().nome, "Whisper tiny");
    }

    #[test]
    fn um_ajuste_fora_do_catalogo_e_recusado() {
        let ruim = Ajustes {
            modelo_fala: "whisper-base".to_string(),
            ..Ajustes::default()
        };
        assert!(ruim.valido().is_err());
        // Desligar o microfone é legítimo: o campo vazio passa.
        let sem_microfone = Ajustes {
            modelo_escuta: String::new(),
            ..Ajustes::default()
        };
        assert!(sem_microfone.valido().is_ok());
    }

    #[test]
    fn o_arquivo_de_ajustes_sobrevive_a_uma_releitura() {
        let caminho =
            std::env::temp_dir().join(format!("aether-voz-ajustes-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&caminho);
        // Sem arquivo, o padrão: isso não é um erro, é a primeira vez.
        assert_eq!(Ajustes::carregar(&caminho).unwrap().sid, 42);

        let escolhidos = Ajustes {
            auto_falar: true,
            sid: 43,
            velocidade: 1.4,
            ..Ajustes::default()
        };
        escolhidos.salvar(&caminho).unwrap();
        let lidos = Ajustes::carregar(&caminho).unwrap();
        assert_eq!((lidos.sid, lidos.velocidade, lidos.auto_falar), (43, 1.4, true));
        // A escrita atômica não deixa o temporário para trás.
        assert!(!caminho.with_extension("json.tmp").exists());

        // Velocidade fora da faixa volta para o que o falante aceita.
        Ajustes {
            velocidade: 9.0,
            ..Ajustes::default()
        }
        .salvar(&caminho)
        .unwrap();
        assert_eq!(Ajustes::carregar(&caminho).unwrap().velocidade, 2.0);

        std::fs::write(&caminho, "{ isto não é json").unwrap();
        assert!(Ajustes::carregar(&caminho).is_err());
        let _ = std::fs::remove_file(&caminho);
    }

    #[test]
    fn sem_dll_a_voz_recusa_com_motivo_e_o_resto_vive() {
        let motor = sem_dll();
        assert!(!motor.disponivel());
        let estado = motor.estado();
        assert!(!estado.disponivel);
        assert!(estado.motivo.is_some());
        assert!(motor.ouvir().is_err());
        assert!(motor.dizer("oi").is_err());
        assert!(motor.transcrever().is_err());
        // Parar o que nunca começou é inocente, não um pânico.
        motor.parar_fala();
        motor.descartar_escuta();
        assert_eq!(motor.nivel(), 0.0);
        assert!(!motor.falando());
        assert!(!motor.ouvindo());
        // O catálogo continua legível: a tela mostra o que baixar mesmo sem voz.
        assert_eq!(motor.estado().modelos.len(), CATALOGO_VOZ.len());
    }

    #[test]
    fn um_unico_download_por_modelo() {
        let motor = sem_dll();
        assert!(motor.iniciar_download("whisper-tiny").is_some());
        assert_eq!(motor.baixando(), vec!["whisper-tiny".to_string()]);
        assert!(motor.iniciar_download("whisper-tiny").is_none());
        assert!(motor.iniciar_download("kokoro-ptbr").is_some());
        assert!(motor.cancelar_download("whisper-tiny"));
        assert!(!motor.cancelar_download("quem-nao-esta-baixando"));
        motor.encerrar_download("whisper-tiny");
        motor.encerrar_download("kokoro-ptbr");
        assert!(motor.baixando().is_empty());
    }

    /// A folga da voz mora no relógio que a casa já tem. O passo de 30 s do `lib.rs` é o único
    /// lugar em que o aplicativo olha para si mesmo: ele expira aprovações, toca a agenda e
    /// devolve a placa do codificador e a do modelo de conversa. A voz é a moradora que falta —
    /// hoje os dois `largar` andam só pela mão de quem apaga um modelo ou troca o escolhido na
    /// tela, e o Kokoro fica de pé até fechar o processo (medido nesta máquina: uma amostra de
    /// voz levou a folha do `aether.exe` de 45,8 a 308,7 MiB e não devolveu nada em cinco
    /// minutos, `scratch/_30_ram_voz.log:29,32-`). Vermelho antes de qualquer código novo, e por
    /// varredura de fonte e não de comportamento porque o que este teste prende é a decisão: a
    /// voz descansa *neste* relógio; um ticker próprio seria um segundo acordo sobre quando a
    /// casa está ociosa.
    #[test]
    fn a_folga_da_voz_mora_no_relogio_de_trinta_segundos() {
        let fonte = include_str!("../lib.rs");
        let inicio = fonte
            .find("Duration::from_secs(30)")
            .expect("o aplicativo tem um relógio de 30 s");
        let bruto = &fonte[inicio..];
        let olhada = bruto
            .find("spawn_blocking(move || {")
            .expect("a olhada do tick vai para a thread de bloqueio");
        let corpo = &bruto[olhada..];
        // O `});` mais próximo fecha o `spawn_blocking`: é ali que mora a visita, e não depois.
        let passo = match corpo.find("});") {
            Some(fim) => &corpo[..fim + 3],
            None => corpo,
        };
        println!(
            "PROBE tick-30s bytes={} visitas={} folga_voz={} descansos={}",
            passo.len(),
            passo.matches("_ocioso(").count(),
            passo.contains("FOLGA_VOX"),
            passo.matches("descansar_se_ocioso(").count(),
        );
        assert!(
            passo.contains("FOLGA_VOX") && passo.contains("descansar_se_ocioso("),
            "o passo de 30 s devolve o codificador e o motor, mas nunca a voz"
        );
    }

    /// A conta nua do descanso, separada do ponteiro cru que ela protege. Cada
    /// caso é uma resposta que um erro daria cara: derrubar a instância de quem
    /// está falando, derrubar na primeira olhada de um aplicativo que nunca abriu
    /// peso, ou derrubar depois de o relógio do sistema ter voltado no tempo.
    #[test]
    fn a_folga_da_voz_só_cai_quem_já_estava_parada() {
        let folga_ms = FOLGA_VOX.as_millis() as u64;
        let agora = crate::agenda::agora_ms();
        // Uso em voo empurra o relógio, mesmo com a folga vencida: o Kokoro de
        // quem aperta a amostra não cai no meio da frase.
        assert!(!hora_de_descansar(
            agora - 2 * folga_ms,
            agora,
            folga_ms,
            true
        ));
        // Zero não é «há muito tempo», é «esta execução nunca abriu peso». Um
        // aplicativo recém-aberto não tem instância nenhuma para devolver.
        assert!(!hora_de_descansar(0, agora, folga_ms, false));
        // Relógio que voltou (ajuste do sistema, suspensão) também não derruba:
        // `agora < usado` não é folga vencida, é máquina desarregulada.
        assert!(!hora_de_descansar(
            agora + folga_ms,
            agora,
            folga_ms,
            false
        ));
        // A folga conta do FIM do uso, e um milissegundo antes dela não é depois.
        assert!(!hora_de_descansar(
            agora - (folga_ms - 1),
            agora,
            folga_ms,
            false
        ));
        assert!(hora_de_descansar(
            agora - folga_ms,
            agora,
            folga_ms,
            false
        ));
        // A folga da voz é a dos outros moradores: dez minutos, a régua que a
        // parte 27 já mediu para o modelo de conversa, não um número novo.
        assert_eq!(folga_ms, 600_000);
    }

    /// O descanso não é a mão de quem apaga um modelo. `liberar` corta o áudio em curso
    /// porque o arquivo precisa sair do disco agora; o descanso solta o que estiver de pé
    /// porque a casa esvaziou, e uma frase pedida um instante antes tem de ser falada até o
    /// fim. É a diferença que este contrato prende, e ela não tem como aparecer num teste de
    /// comportamento sem DLL: o `parar` mora numa thread que só existe com o sherpa aberto.
    /// Varredura, então — com a comparação escrita, porque um corpo vazio também não chama
    /// `parar` e passaria numa asserção solta.
    #[test]
    fn o_descanso_da_voz_nao_corta_nenhum_som() {
        let fala = include_str!("fala.rs");
        let escuta = include_str!("escuta.rs");
        let descanso_fala = corpo(fala, "pub fn descansar(&self) -> bool");
        let descanso_escuta = corpo(escuta, "pub(crate) fn descansar(&self) -> bool");
        println!(
            "PROBE descanso fala={} chars escuta={} chars",
            descanso_fala.len(),
            descanso_escuta.len()
        );
        // O piso da varredura: os dois corpos existem e têm miúdo, senão um recorte vazio
        // passaria em qualquer `!contem`.
        assert!(
            descanso_fala.len() > 40 && descanso_escuta.len() > 40,
            "a varredura leu um corpo vazio"
        );
        for (quem, corpo) in [("fala", &descanso_fala), ("escuta", &descanso_escuta)] {
            assert!(
                !corpo.contains("parar(") && !corpo.contains("descartar("),
                "o descanso de {quem} corta o áudio em curso: liberar, não folga"
            );
        }
        // E o contrato contrário, para a varredura não ser só ausência: `largar` corta, e é
        // por isso que ele existe.
        let largar = corpo(escuta, "pub fn largar(&self, dir: &Path)");
        assert!(
            largar.contains("descartar("),
            "quem apaga o modelo deixou de cortar a captura"
        );
        let larga_fala = corpo(fala, "pub fn largar(&self, dir: &Path) -> bool");
        let acuse = corpo(fala, "fn acuse(&self, dir: PathBuf, cortar: bool)");
        assert!(
            larga_fala.contains("acuse(") && acuse.contains("parar()"),
            "o largar da fala não corta mais antes de soltar o arquivo"
        );
        // O `false` é a decisão inteira do descanso na fala, e mora num argumento: sem esta
        // linha, trocar `acuse(dir, false)` por `acuse(dir, true)` deixaria a folga jogando
        // fora a frase que a pessoa acabou de pedir, e nada acima perceberia.
        assert!(
            descanso_fala.contains("acuse(dir, false)"),
            "o descanso da fala pediu o acuse com corte"
        );
    }

    /// O ouvido fecha sozinho. A thread da captura acaba por conta própria — o teto de
    /// 60 s de `LIMITE_DE_SEGUNDOS`, ou qualquer um dos quatro caminhos em que o
    /// microfone não abre — e só `transcrever` e `descartar` escrevem `false` em
    /// `ouvindo`. Os dois pedem um SEGUNDO toque, e a pessoa pode nunca dar: a tela
    /// fica dizendo «gravando» para sempre com a barra em 0% e sem cartão de falha, e
    /// o veto `self.falando() || self.ouvindo()` de `descansar_se_ocioso` fica
    /// verdadeiro para a vida do processo — o que mata a folga da voz medida na parte
    /// 30. É a boca que já faz isto certo: `fala.rs` fecha `falando` e `gerando` como
    /// último ato da própria thread.
    ///
    /// Varredura, pelo motivo do descanso acima: sem DLL não há thread de captura nem
    /// microfone, e o que se prova aqui é que os caminhos de saída fecham o estado —
    /// inclusive o que ninguém chama.
    #[test]
    fn o_ouvido_se_fecha_sozinho() {
        let escuta = include_str!("escuta.rs");
        let capturar = corpo(escuta, "fn capturar(");
        let ouvir = corpo(escuta, "pub fn ouvir(&self, entrada: String)");
        println!(
            "PROBE ouvido capturar={} chars ouvir={} chars",
            capturar.len(),
            ouvir.len()
        );
        // O piso da varredura: um recorte vazio passaria em qualquer `!contem` e
        // também deixaria os índices abaixo apontarem para lugar nenhum.
        assert!(
            capturar.len() > 40 && ouvir.len() > 40,
            "a varredura leu um corpo vazio"
        );

        // A thread fecha o ouvido ANTES de dizer que acabou: quem lê `terminou`
        // também lê `ouvindo` já falso. Na ordem contrária, uma escuta aposentada pelo
        // próximo clique herda um botão que ainda está aceso.
        let fecha = capturar
            .find("estado.fechar()")
            .expect("a thread da captura não fecha o estado");
        let terminou = capturar
            .find("terminou.store(true")
            .expect("a thread da captura não marca que acabou");
        assert!(
            fecha < terminou,
            "o `terminou` foi acendido antes de o estado fechar"
        );

        // Quem chega depois não encontra uma escuta morta segurando o botão: sem isto
        // o conserto troca a tela presa por uma recusa presa (`erros.vozEscutaEmCurso`).
        assert!(
            ouvir.contains("segura_o_botao("),
            "ouvir recusa uma escuta que já acabou sozinha"
        );

        // O botão acende ANTES de nascer a thread. Um microfone que não abre devolve na
        // hora, e um `true` escrito depois do spawn pode chegar depois do `fechar` da
        // thread — a mesma tela presa, por outra porta.
        let acende = ouvir
            .find(".store(true")
            .expect("ouvir não acende o botão");
        let nasce = ouvir.find("spawn(").expect("ouvir não nasce thread");
        assert!(
            acende < nasce,
            "o botão acende depois de a thread nascer, e a thread pode fechar antes"
        );
    }


    /// devolveu algo: é a resposta que o tick lê para zerar ou não o carimbo. O
    /// carimbo velho é posto à mão porque o que se testa é o ramo depois da
    /// decisão — sem DLL não há `Parlante` nem `Escuta` atrás das travas.
    #[test]
    fn uma_casa_sem_voz_nao_tem_o_que_descansar() {
        let motor = sem_dll();
        assert!(!motor.disponivel());
        let agora = crate::agenda::agora_ms();
        motor
            .relogio
            .usado_em
            .store(agora - 2 * FOLGA_VOX.as_millis() as u64, Ordering::Relaxed);
        assert!(
            !motor.descansar_se_ocioso(FOLGA_VOX),
            "a voz sem DLL devolveu um descanso que não existe"
        );
        // O carimbo fica onde estava: nada caiu, então não há o que zerar — e a
        // próxima olhada continua achando a mesma casa vazia.
        assert_eq!(
            motor.relogio.usado_em.load(Ordering::Relaxed),
            agora - 2 * FOLGA_VOX.as_millis() as u64
        );
        assert!(!motor.descansar_se_ocioso(FOLGA_VOX));
    }

    /// O descanso não é uma escolha nova da pessoa. As instâncias caem e o
    /// `voz.json` fica: modelo de fala, de escuta, sid, velocidade e o auto-falar
    /// sobrevivem à olhada, porque devolver memória não é mudar de ideia — é a
    /// mesma regra que o `esfriar_se_ocioso` do codificador e o
    /// `descansar_se_ocioso` do motor seguram desde as partes 26 e 27.
    #[test]
    fn o_descanso_da_voz_nao_muda_o_que_a_pessoa_escolheu() {
        let motor = sem_dll();
        let antes = motor.ajustes();
        let agora = crate::agenda::agora_ms();
        motor
            .relogio
            .usado_em
            .store(agora - 2 * FOLGA_VOX.as_millis() as u64, Ordering::Relaxed);
        let _ = motor.descansar_se_ocioso(FOLGA_VOX);
        let depois = motor.ajustes();
        assert_eq!(depois.modelo_fala, antes.modelo_fala);
        assert_eq!(depois.modelo_escuta, antes.modelo_escuta);
        assert_eq!((depois.sid, depois.velocidade), (antes.sid, antes.velocidade));
        assert_eq!(depois.auto_falar, antes.auto_falar);
        // E o que a tela lê continua sendo a mesma verdade: sem DLL, sem voz.
        assert!(!motor.falando());
        assert!(!motor.ouvindo());
    }

    /// O PCM16 mono que o sherpa escreveu, com a taxa que está no próprio
    /// cabeçalho: a prova não pode presumir os 24 kHz do Kokoro.
    fn ler_wav(caminho: &Path) -> (Vec<f32>, u32) {
        let bytes = std::fs::read(caminho).expect("o WAV foi escrito");
        let taxa = u32::from_le_bytes(bytes[24..28].try_into().expect("cabeçalho RIFF tem 28 bytes"));
        let inicio = bytes
            .windows(4)
            .position(|janela| janela == b"data")
            .expect("o WAV tem o chunk data");
        let quantidade =
            u32::from_le_bytes(bytes[inicio + 4..inicio + 8].try_into().expect("chunk data tem tamanho"))
                as usize;
        let corpo = &bytes[inicio + 8..];
        let amostras = corpo
            .chunks_exact(2)
            .take(quantidade / 2)
            .map(|par| i16::from_le_bytes([par[0], par[1]]) as f32 / 32768.0)
            .collect();
        (amostras, taxa)
    }

    /// A prova de ponta a ponta na máquina, com o runtime e os modelos reais: a
    /// frase que o Kokoro fala é a frase que o Whisper escreve. Roda só quando
    /// alguém pede, porque precisa da DLL vendorizada e dos ~280 MB de modelos
    /// baixados — e fala alto, no alto-falante que estiver padrão.
    #[test]
    #[ignore]
    fn o_que_o_kokoro_fala_e_o_que_o_whisper_ouve() {
        let pastas = pastas_da_dll();
        assert!(!pastas.is_empty(), "a DLL do sherpa não está ao lado do executável");
        let raiz = raiz_dos_modelos();
        let kokoro = modelos::encontrar("kokoro-ptbr").expect("kokoro-ptbr está no catálogo");
        let whisper = modelos::encontrar("whisper-base").expect("whisper-base está no catálogo");
        let dir_fala = modelos::modelo_dir(&raiz, kokoro);
        let dir_escuta = modelos::modelo_dir(&raiz, whisper);
        for pasta in [&dir_fala, &dir_escuta] {
            assert!(pasta.is_dir(), "baixe os modelos de voz antes: {}", pasta.display());
        }

        let (sherpa, _) = ffi::Sherpa::abrir(&pastas).expect("a DLL abre");
        let sherpa = Arc::new(sherpa);
        let relogio = Arc::new(Relogio::default());
        let parlante = fala::Parlante::novo(Arc::clone(&sherpa), Arc::clone(&relogio))
            .expect("o falante liga");
        let escuta = escuta::Escuta::novo(Arc::clone(&sherpa), relogio);

        let wav =
            std::env::temp_dir().join(format!("aether-voz-roda-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&wav);
        let frase = "Boa tarde. Eu escolho a minha voz e falo por aqui.";
        parlante
            .dizer_e_gravar(&dir_fala, frase, 42, 1.0, &wav)
            .expect("a fala entrou na fila");

        // Gravar é assíncrono: o arquivo aparece quando o sherpa termina a frase.
        let limite = std::time::Instant::now() + std::time::Duration::from_secs(180);
        while !wav.is_file() {
            assert!(
                std::time::Instant::now() < limite,
                "o WAV não chegou: {}",
                wav.display()
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }

        let (amostras, taxa) = ler_wav(&wav);
        assert!(taxa > 8_000, "a taxa do WAV está errada: {taxa}");
        assert!(
            amostras.len() > (taxa as usize) / 2,
            "meio segundo de áudio não é uma frase: {} amostras a {taxa} Hz",
            amostras.len()
        );
        let pico = amostras.iter().fold(0.0f32, |maior, a| maior.max(a.abs()));
        assert!(pico > 0.05, "o WAV gravou silêncio: pico {pico}");

        let ouvido = escuta
            .decodificar(&dir_escuta, whisper, &amostras, taxa)
            .expect("o whisper respondeu");
        let _ = std::fs::remove_file(&wav);
        println!("dito:   {frase}\nouvido: {ouvido}");

        for palavra in ["escolho", "voz", "falo"] {
            assert!(
                ouvido.to_lowercase().contains(palavra),
                "a frase falada foi \"{frase}\" e o whisper escreveu \"{ouvido}\"; faltou \"{palavra}\""
            );
        }

        // A mesma frase na taxa em que um microfone de desktop entrega o áudio.
        // É o caminho da captura: se o decodificador não honrar a taxa que recebe,
        // a fala sai acelerada e o Whisper escreve outra coisa — medido, a 48 kHz
        // vem a mesma transcrição de 24 kHz.
        let em_48 = rematar(&amostras, taxa, 48_000);
        let ouvido_em_48 = escuta
            .decodificar(&dir_escuta, whisper, &em_48, 48_000)
            .expect("o whisper respondeu a 48 kHz");
        println!("ouvido a 48 kHz: {ouvido_em_48}");
        for palavra in ["escolho", "voz", "falo"] {
            assert!(
                ouvido_em_48.to_lowercase().contains(palavra),
                "a 48 kHz a frase \"{frase}\" virou \"{ouvido_em_48}\"; faltou \"{palavra}\""
            );
        }
    }

    /// Reamostragem linear, a mesma que um aparelho de áudio faz entre duas taxas.
    fn rematar(amostras: &[f32], de: u32, para: u32) -> Vec<f32> {
        if de == para || de == 0 {
            return amostras.to_vec();
        }
        let total = amostras.len() as u64 * para as u64 / de as u64;
        (0..total)
            .map(|i| {
                let x = i as f64 * de as f64 / para as f64;
                let base = (x as usize).min(amostras.len() - 1);
                let vizinho = (base + 1).min(amostras.len() - 1);
                let t = (x - base as f64) as f32;
                amostras[base] * (1.0 - t) + amostras[vizinho] * t
            })
            .collect()
    }

    /// A testemunha que o registro esperava desde a parte 30: a folga da voz
    /// derrubando um reconhecedor de verdade, com a folga de verdade. Roda na
    /// unidade porque `decodificar` não tem guarda de áudio antes de `na_cache` — as
    /// duas (`MENOS_QUE_UM_SILABO` e `SEM_SINAL`) moram em `transcrever`, acima — então
    /// amostras sintéticas enchem `recon` sem microfone e sem alto-falante. Precisa da
    /// DLL ao lado do executável e do whisper-tiny no disco; o caminho dos ajustes é um
    /// arquivo que não existe, para que o `voz.json` desta máquina nunca seja lido nem
    /// escrito por um teste.
    #[test]
    fn a_folga_derruba_um_reconhecedor_que_estava_de_pe() {
        let pastas = pastas_da_dll();
        assert!(
            !pastas.is_empty(),
            "a DLL do sherpa não está ao lado do executável"
        );
        let raiz = raiz_dos_modelos();
        let espec = modelos::encontrar("whisper-tiny").expect("whisper-tiny está no catálogo");
        let dir = modelos::modelo_dir(&raiz, espec);
        assert!(dir.is_dir(), "baixe o whisper-tiny antes: {}", dir.display());
        let disco: u64 = espec
            .obrigatorios
            .iter()
            .map(|(nome, _)| {
                std::fs::metadata(dir.join(nome))
                    .map(|meta| meta.len())
                    .unwrap_or(0)
            })
            .sum();

        let ajustes =
            std::env::temp_dir().join(format!("aether-voz-folga-{}.json", std::process::id()));
        let motor = MotorVoz::novo(&pastas, raiz, ajustes.clone());
        assert!(
            motor.disponivel(),
            "a DLL do sherpa não abriu: {:?}",
            motor.motivo
        );
        let escuta = motor.escuta.as_ref().expect("com DLL há ouvido");

        // Um segundo de senoide a 16 kHz: o que um microfone entregaria, sem
        // microfone nenhum. `decodificar` não julga o áudio, então isto chega igual.
        let taxa = 16_000u32;
        let amostras: Vec<f32> = (0..taxa)
            .map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / taxa as f32).sin() * 0.2)
            .collect();

        let antes =
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória");
        let ouvido = escuta.decodificar(&dir, espec, &amostras, taxa);
        let depois =
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória");
        assert!(
            ouvido.is_ok(),
            "o reconhecedor abriu e a decodificação não respondeu: {}",
            ouvido.as_ref().err().map(String::as_str).unwrap_or("")
        );

        // A folga de verdade com o carimbo de agora: dez minutos não passaram, então
        // nada cai — e o que está de pé continua de pé.
        assert!(
            !motor.descansar_se_ocioso(FOLGA_VOX),
            "a folga derrubou a instância antes de a casa estar vazia"
        );

        // Amadurece o carimbo do jeito que a casa já faz em
        // `uma_casa_sem_voz_nao_tem_o_que_descansar`: dois FOLGA_VOX no passado.
        let agora = crate::agenda::agora_ms();
        motor
            .relogio
            .usado_em
            .store(agora - 2 * FOLGA_VOX.as_millis() as u64, Ordering::Relaxed);
        let caiu = motor.descansar_se_ocioso(FOLGA_VOX);
        let descanso =
            crate::ai::alojamento::memoria_do_processo().expect("o Windows mede a memória");

        assert!(caiu, "a folga não derrubou um reconhecedor que estava de pé");
        assert_eq!(
            motor.relogio.usado_em.load(Ordering::Relaxed),
            0,
            "o carimbo não voltou a zero depois de cair"
        );
        assert!(
            !escuta.descansar(),
            "o cache continuou com a instância depois da folga"
        );

        let mib = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.0);
        let delta = |de: u64, para: u64| {
            format!("{:+.1}", (para as i64 - de as i64) as f64 / 1_048_576.0)
        };
        println!(
            "PROBE reconhecedor modelo=whisper-tiny disco={} MiB saida={} chars \
             antes={}/{}/{} MiB abriu={}/{}/{} MiB folga_caiu={} descanso={}/{}/{} MiB \
             subida={} MiB queda={} MiB",
            mib(disco),
            ouvido.as_ref().map(|t| t.chars().count()).unwrap_or(0),
            mib(antes.residente),
            mib(antes.privada),
            mib(antes.pico),
            mib(depois.residente),
            mib(depois.privada),
            mib(depois.pico),
            caiu,
            mib(descanso.residente),
            mib(descanso.privada),
            mib(descanso.pico),
            delta(antes.residente, depois.residente),
            delta(depois.residente, descanso.residente),
        );
        let _ = std::fs::remove_file(&ajustes);
    }
}
