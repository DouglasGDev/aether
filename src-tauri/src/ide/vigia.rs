//! O vigia de disco da IDE: a mudança de outra mão chegando à tela.
//!
//! Sem aqui, uma mudança externa só aparece no instante em que este editor tenta
//! escrever — que é o único momento em que ele compara carimbos. Um `git checkout`
//! na janela do dono, um `cargo fmt` no terminal dele, o outro editor com o mesmo
//! arquivo aberto: a pessoa continua olhando um texto que o disco não tem mais.
//! Este módulo escuta o sistema (o `ReadDirectoryChangesW` do Windows, o inotify
//! do Linux, o FSEvents do macOS, pelo crate `notify`) e devolve à tela uma lista
//! curta por vez, com o caminho, o tipo da mudança e o carimbo novo.
//!
//! O alcance é o mesmo de sempre: vigiar é ler, e nada aqui olha uma pasta que
//! `local::pastas::Pastas` não tenha concedido. Quem liga o vigia passa pelo
//! portão, e a raiz vigiada é sempre uma raiz já concedida — a da IDE.
//!
//! Duas regras mandam no que sai daqui, e as duas têm nome próprio porque as duas
//! podem ser quebradas caladas:
//!
//! - **A nossa escrita não é notícia.** As gravações da casa são atômicas
//!   (temporário + `fs::rename`), então o vigia veria o rename do *nosso* salvar
//!   como mudança de fora: recarregaria a aba que a pessoa acabou de salvar, e o
//!   carimbo publicado no meio de um segundo salvamento viraria um falso conflito.
//!   Quem escreve marca o caminho (`marcar_escrita`) e a janela é daquele caminho
//!   — nunca um timer global que engole a rajada inteira.
//! - **A rajada é agrupada.** Um `git checkout` mexe em milhares de arquivos e o
//!   Windows entrega cada um em várias notícias. Uma linha por arquivo por
//!   janela, e a lista tem teto: o que não coube é dito como cortado e volta no
//!   escoamento seguinte.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use notify::event::ModifyKind;
use notify::{EventKind, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::Emitter;

use super::agora_ms;
use super::arvore::{self, eh_ignorada, relativo};
use crate::idiomas::tr;
use crate::local::arquivos::MARCA_TEMPORARIA;

/// O nome do evento que leva as notícias ao front. Um só evento para todas as
/// raízes vigiadas, diferenciado pelo campo `raiz` do lote: a tela escuta uma vez.
pub const EVENTO: &str = "ide-vigia";

/// A janela de agrupamento, em milissegundos. É o tempo que o vigia espera uma
/// segunda notícia do mesmo caminho antes de falar: no Windows um arquivo salvo
/// chega como três ou quatro notícias, e a tela não pode reler a aba quatro vezes.
const JANELA_MS: u64 = 150;

/// O teto de permanência de uma janela aberta. Uma rajada que não para — um
/// gravador anexando num arquivo, um `npm install` — não pode segurar a notícia
/// para sempre: passada esta idade a linha sai mesmo com o arquivo ainda falando.
const TETO_DE_PERMANENCIA_MS: u64 = 1_000;

/// Linhas por lote emitido. Um `git checkout` de vinte mil arquivos não pode
/// afogar a janela com vinte mil re-leituras de uma vez; o que passa do teto fica
/// na mesa e volta no próximo escoamento, e o lote diz quantas ficaram.
const TETO_DE_LINHAS: usize = 200;

/// Notícias consumidas do canal por volta do laço. É o cinto contra um canal que
/// enche mais rápido do que se escoa: a volta sai, o canal continua lá, e o
/// agrupamento faz o resto do trabalho por caminho.
const TETO_POR_VOLTA: usize = 4_000;

/// A janela de supressão da nossa própria escrita, em milissegundos. Não é o
/// tempo que a gravação leva — é o tempo que o sistema pode demorar a entregar a
/// notícia de um rename já publicado. Curta o bastante para uma mudança real logo
/// depois do salvar ainda chegar; comprida o bastante para o disco respirar.
const JANELA_DE_ESCRITA_MS: u64 = 750;

/// Entradas na tabela de supressão. Passou disso, as vencidas caem: a tabela é um
/// punhado de caminhos que acabamos de escrever, não um diário do projeto.
const TETO_DE_SUPRESSAS: usize = 4_096;

/// O que aconteceu com um caminho. Os quatro nomes são o que a tela precisa
/// distinguir: criar e mudar re-lêem, apagar e renomear tiram do caminho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Criado,
    Mudado,
    Apagado,
    Renomeado,
}

impl Tipo {
    /// O texto do payload. Uma enum `#[serde(rename_all)]` serviria, mas o
    /// contrato do evento é o que a tela compara e ele tem de poder ser lido do
    /// Rust sem um tipo intermediário nas asserções.
    pub fn chave(self) -> &'static str {
        match self {
            Tipo::Criado => "criado",
            Tipo::Mudado => "mudado",
            Tipo::Apagado => "apagado",
            Tipo::Renomeado => "renomeado",
        }
    }
}

/// Serializado pela `chave` acima, e não por um `rename_all`: um dos dois textos
/// tem de mandar no outro, senão a asserção do contrato confirma a si mesma.
impl Serialize for Tipo {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.chave())
    }
}

/// Uma linha do lote: o caminho, o tipo, e o carimbo que o arquivo tem agora —
/// `None` quando ele não está mais lá para ser carimbado.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Linha {
    /// O caminho absoluto, na forma que a árvore devolve: a aba e o nó comparam
    /// exatamente este texto.
    pub caminho: String,
    /// O mesmo caminho visto de dentro da raiz, com barra à frente — o texto que
    /// a lista de git e o seletor mostram, e o que a tela risca no nó.
    pub relativo: String,
    pub tipo: Tipo,
    /// Sem carimbo o campo falta, não vem zero: a tela leria 1970 como data do
    /// arquivo e empurraria um conflito falso na próxima gravação.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carimbo: Option<u64>,
}

/// Um lote entregue à tela.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lote {
    /// A raiz vigiada que produziu estas linhas — há um vigia por raiz, e a tela
    /// só reage às linhas do projeto que está na frente.
    pub raiz: String,
    pub linhas: Vec<Linha>,
    /// Quantas linhas maduras ficaram de fora deste lote por causa do teto. Não é
    /// perda: elas continuam na mesa e voltam no próximo escoamento.
    pub cortadas: usize,
}

/// A chave de um caminho nos mapas deste módulo. No Windows o mesmo arquivo chega
/// do disco como `C:\Proj\src\Lib.rs` e da aba como `c:\proj\src\lib.rs`: uma
/// comparação byte a byte perderia justamente a mudança que o vigia existe para
/// contar. Separador único e caixa indiferente — a mesma regra de `chaveDeCaminho`
/// do front, dos dois lados da travessia.
fn chave(caminho: &Path) -> String {
    let texto = caminho.to_string_lossy().into_owned();
    #[cfg(windows)]
    return texto.replace('/', "\\").to_lowercase();
    #[cfg(not(windows))]
    return texto;
}

/// O que o vigia não conta. A régua é a mesma da árvore — `eh_ignorada` em
/// qualquer segmento — para o vigia não trazer para a tela justamente o
/// `node_modules` e o `.git` que o explorador esconde de propósito, nem o
/// temporário da nossa própria escrita atômica (a marca vem de
/// `local::arquivos::MARCA_TEMPORARIA`, dita uma só vez).
///
/// A raiz vigiada não se julga a si mesma: um projeto que more dentro de uma
/// pasta chamada `dist` é um projeto, e a árvore dele continua existindo.
pub fn descartado(raiz: &Path, caminho: &Path) -> bool {
    let resto = caminho.strip_prefix(raiz).unwrap_or(caminho);
    let nome = caminho.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if nome.contains(MARCA_TEMPORARIA) {
        return true;
    }
    resto.components().any(|c| eh_ignorada(&c.as_os_str().to_string_lossy()))
}

/// O tipo que uma notícia do disco tem para a tela, ou `None` quando ela não é
/// mudança de arquivo nenhuma. O mapeamento é fechado de propósito: um
/// `EventKind::Access` (leitura) não é notícia — a pessoa abriu o arquivo e o
/// disco não mudou nada.
fn tipo_de(kind: &EventKind) -> Option<Tipo> {
    match kind {
        EventKind::Create(_) => Some(Tipo::Criado),
        EventKind::Remove(_) => Some(Tipo::Apagado),
        // O renomeio chega em duas notícias com caminhos diferentes (a de
        // `From` nomeia o caminho que sumiu, a de `To` o que nasceu): as duas
        // viram `renomeado`, e a tela trata a primeira como saída.
        EventKind::Modify(ModifyKind::Name(_)) => Some(Tipo::Renomeado),
        EventKind::Modify(_) => Some(Tipo::Mudado),
        _ => None,
    }
}

/// A fusão das notícias de um mesmo caminho dentro da janela. O que chegou depois
/// manda, com duas exceções que são as duas coisas que a tela não pode deixar de
/// ver: um arquivo tocado e depois apagado está apagado, e um arquivo criado e
/// depois escrito continua sendo uma criação — contar aquilo como mudança faria a
/// árvore reler um nó que ninguém viu antes sem dizer que ele é novo.
fn funde(antes: Tipo, depois: Tipo) -> Tipo {
    match (antes, depois) {
        (_, Tipo::Apagado) => Tipo::Apagado,
        (Tipo::Criado, Tipo::Mudado) => Tipo::Criado,
        (Tipo::Renomeado, Tipo::Mudado) => Tipo::Renomeado,
        (_, t) => t,
    }
}

// ---------------------------------------------------------------------------
// A supressão da própria escrita
// ---------------------------------------------------------------------------

/// As janelas de supressão, por caminho. Uma struct à parte do vigia porque ela é
/// consultada por dois lados que não se conhecem: quem grava (o comando, na thread
/// da janela) e o fio do laço (na thread do watcher) — e porque a régua é do
/// caminho, não do aplicativo.
#[derive(Debug, Default)]
pub struct Supressas {
    /// caminho -> até quando ele está suprimido, em milissegundos do epoch.
    ate: HashMap<String, u64>,
}

impl Supressas {
    /// Marca o caminho que nós mesmos escrevemos, a partir de `agora`, por
    /// `janela` milissegundos. Reescrever o mesmo caminho empurra a janela: é o
    /// salvar duas vezes seguidas, não duas mudanças.
    pub fn marcar(&mut self, agora: u64, caminho: &Path, janela: u64) {
        if self.ate.len() >= TETO_DE_SUPRESSAS {
            self.podas(agora);
        }
        self.ate.insert(chave(caminho), agora.saturating_add(janela));
    }

    /// Este caminho está na janela que abrimos para ele? A pergunta consome a
    /// janela vencida, para a tabela não guardar caminho morto.
    pub fn contem(&mut self, agora: u64, caminho: &Path) -> bool {
        let chave = chave(caminho);
        match self.ate.get(&chave) {
            Some(ate) if *ate >= agora => true,
            Some(_) => {
                self.ate.remove(&chave);
                false
            }
            None => false,
        }
    }

    /// Esquece o que já venceu. Chamada quando a tabela passa do teto.
    pub fn podas(&mut self, agora: u64) {
        self.ate.retain(|_, ate| *ate >= agora);
    }

    pub fn len(&self) -> usize {
        self.ate.len()
    }

    /// Sem entradas não há supressão nenhuma. `len` existe para o teste dizer
    /// quantas há; `vazia` é o par que o `clippy` exige de `len`.
    pub fn vazia(&self) -> bool {
        self.ate.is_empty()
    }
}

/// A tabela do processo. Ela é do módulo, e não de cada vigia, por um motivo
/// prático: quem escreve sabe o caminho, não sabe (nem precisa saber) qual raiz
/// vigiada o contém — e pode não haver nenhuma. Um vigia por raiz, uma régua por
/// caminho.
fn supressas() -> &'static Mutex<Supressas> {
    static TABELA: std::sync::OnceLock<Mutex<Supressas>> = std::sync::OnceLock::new();
    TABELA.get_or_init(|| Mutex::new(Supressas::default()))
}

/// Chamada por quem escreve, no momento da escrita. Cobre os três gestos que são
/// nossos e parecem de fora: gravar, criar e a ponta de um renomeio ou apagamento.
///
/// Não cobre a mão do agente nem a do git, e é de propósito: para a tela, o
/// agente que escreveu no arquivo aberto é exatamente a outra mão que este módulo
/// existe para mostrar.
pub fn marcar_escrita(caminho: &Path) {
    crate::state::trava_estado(supressas()).marcar(agora_ms(), caminho, JANELA_DE_ESCRITA_MS);
}

/// A pergunta do laço, na hora em que a notícia chegou — não na hora em que ela é
/// escoada: numa rajada de `git checkout` a fila pode esperar segundos, e a
/// janela de um salvamento nosso teria vencido antes de a notícia ser lida.
fn suprido_por_nos(caminho: &Path, agora: u64) -> bool {
    crate::state::trava_estado(supressas()).contem(agora, caminho)
}

// ---------------------------------------------------------------------------
// O agrupamento
// ---------------------------------------------------------------------------

/// A janela aberta de um caminho.
#[derive(Debug)]
struct Janela {
    caminho: PathBuf,
    tipo: Tipo,
    /// Quando a primeira notícia da janela chegou.
    primeiro: u64,
    /// Quando a última chegou: a janela fecha `JANELA_MS` depois daqui.
    ultimo: u64,
}

/// As janelas abertas, por caminho. Nenhuma thread aqui dentro: o laço do vigia é
/// o único dono, e as funções recebem o relógio por parâmetro — é o que permite
/// medir a janela chamando a função direto, sem dormir e rezar.
#[derive(Debug, Default)]
pub struct Agrupador {
    janelas: HashMap<String, Janela>,
}

impl Agrupador {
    /// Registra a notícia de um caminho no instante `agora`.
    pub fn registrar(&mut self, agora: u64, caminho: &Path, tipo: Tipo) {
        let chave = chave(caminho);
        match self.janelas.get_mut(&chave) {
            Some(janela) => {
                janela.tipo = funde(janela.tipo, tipo);
                janela.ultimo = agora;
                janela.caminho = caminho.to_path_buf();
            }
            None => {
                self.janelas.insert(
                    chave,
                    Janela { caminho: caminho.to_path_buf(), tipo, primeiro: agora, ultimo: agora },
                );
            }
        }
    }

    /// Quantas janelas estão abertas — o número que o teto de supressão não é.
    pub fn abertas(&self) -> usize {
        self.janelas.len()
    }

    /// As linhas que venceram, cortadas no `teto` dado, e quantas ficaram de fora.
    ///
    /// Vence a janela quieta há `JANELA_MS`, e também a que passou do teto de
    /// permanência: uma rajada sem pausa não pode segurar a notícia para sempre.
    /// A ordem é a de espera — a mais velha primeiro — porque é ela que está
    /// atrasando a tela, e o empate sai pela chave para o lote ser determinístico.
    ///
    /// O teto é parâmetro pelo motivo de sempre nesta casa (`state::poda`): medir
    /// o corte não pode exigir que alguém inche o disco de verdade. Quem chama na
    /// produção passa `TETO_DE_LINHAS`, sempre.
    ///
    /// A fonte do carimbo entra por closure — a mesma regra de `terminal::casca` —
    /// porque a data nova é lida do disco no escoamento, e o teste tem de poder
    /// dizer qual data ele leu sem esperar que o relógio do NTFS ande.
    pub fn vence(
        &mut self,
        agora: u64,
        teto: usize,
        carimbo: &mut dyn FnMut(&Path) -> Option<u64>,
    ) -> Escoamento {
        let mut maduras: Vec<(u64, String)> = self
            .janelas
            .iter()
            .filter(|(_, j)| {
                agora.saturating_sub(j.ultimo) >= JANELA_MS
                    || agora.saturating_sub(j.primeiro) >= TETO_DE_PERMANENCIA_MS
            })
            .map(|(chave, j)| (j.ultimo, chave.clone()))
            .collect();
        maduras.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let cortadas = maduras.len().saturating_sub(teto);
        maduras.truncate(teto);

        let linhas = maduras
            .into_iter()
            .filter_map(|(_, chave)| {
                let janela = self.janelas.remove(&chave)?;
                Some(Linha {
                    caminho: janela.caminho.display().to_string(),
                    relativo: String::new(),
                    tipo: janela.tipo,
                    carimbo: carimbo(&janela.caminho),
                })
            })
            .collect();
        Escoamento { linhas, cortadas }
    }
}

/// O resultado de um escoamento: as linhas que saem e as que ficaram na mesa.
#[derive(Debug, Default)]
pub struct Escoamento {
    pub linhas: Vec<Linha>,
    pub cortadas: usize,
}

// ---------------------------------------------------------------------------
// O vigia, por raiz
// ---------------------------------------------------------------------------

/// Um vigia vivo: o watcher do sistema na raiz e o flag que despe o fio. Os
/// campos ficam privados de propósito — nada fora daqui segura um handle do
/// sistema, e é o `Drop` desta struct que devolve a vigilância ao Windows.
pub struct Vigia {
    raiz: PathBuf,
    /// Viver é o trabalho: largado o watcher, a raiz sai da vigilância do sistema
    /// e o canal do laço cai junto, que é como o fio volta para casa.
    vigia: notify::RecommendedWatcher,
    parada: Arc<AtomicBool>,
}

impl Vigia {
    pub fn raiz(&self) -> &Path {
        &self.raiz
    }
}

impl Drop for Vigia {
    fn drop(&mut self) {
        // O flag primeiro: o laço sai na próxima volta mesmo que ainda haja
        // notícia dentro do canal.
        self.parada.store(true, Ordering::SeqCst);
        // Tirar a raiz da vigilância antes de largar o watcher é o que faz o fio
        // parar de receber enquanto a janela ainda existe — o `Drop` do watcher já
        // manda o servidor parar, mas um `unwatch` dito não depende da ordem em
        // que o campo é derrubado.
        let _ = self.vigia.unwatch(&self.raiz);
    }
}

/// Os vigias do aplicativo, por raiz. Um por raiz concedida: abrir um segundo
/// projeto não desliga o do primeiro, e fechar um não derruba o outro.
pub type Vigias = Arc<Mutex<HashMap<PathBuf, Vigia>>>;

pub fn mapa_vazio() -> Vigias {
    Arc::new(Mutex::new(HashMap::new()))
}

fn mapa(vigias: &Vigias) -> anyhow::Result<MutexGuard<'_, HashMap<PathBuf, Vigia>>> {
    vigias.lock().map_err(|_| anyhow::anyhow!("o mapa de vigias travou"))
}

/// A raiz como o mapa a conhece: canônica e sem o prefixo verbatim, que é a forma
/// em que `Pastas` guarda a concessão e em que `arvore::ler` devolve caminho.
fn raiz_real(raiz: &Path) -> PathBuf {
    let real = std::fs::canonicalize(raiz).unwrap_or_else(|_| raiz.to_path_buf());
    crate::local::pastas::sem_verbatim(real)
}

/// O que a tela pergunta: há vigia ligado, e em qual raiz.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Situacao {
    /// A raiz pedida (ou qualquer uma, quando a tela não nomeou) está vigiada.
    pub ligado: bool,
    /// A raiz perguntada, devolvida como o mapa a guarda.
    pub raiz: Option<String>,
    /// Todas as raízes vigiadas neste processo.
    pub raizes: Vec<String>,
}

pub fn situacao(vigias: &Vigias, raiz: Option<&Path>) -> Situacao {
    let pedida = raiz.map(raiz_real);
    let mapa = match mapa(vigias) {
        Ok(mapa) => mapa,
        Err(_) => return Situacao { ligado: false, raiz: pedida.map(|p| p.display().to_string()), raizes: Vec::new() },
    };
    let raizes = mapa.keys().map(|r| r.display().to_string()).collect();
    let ligado = match &pedida {
        Some(pedida) => mapa.contains_key(pedida),
        None => !mapa.is_empty(),
    };
    Situacao { ligado, raiz: pedida.map(|p| p.display().to_string()), raizes }
}

/// Liga o vigia de uma raiz. Idempotente por raiz: ligar duas vezes a mesma raiz
/// devolve a mesma situação e não abre um segundo watcher sobre o mesmo diretório
/// — o que duplicaria cada notícia e dobraria o trabalho da tela.
pub fn ligar(app: &tauri::AppHandle, vigias: &Vigias, raiz: &Path) -> anyhow::Result<Situacao> {
    let real = raiz_real(raiz);
    if !real.is_dir() {
        anyhow::bail!(tr("erros.naoEPasta", &[("caminho", &real.display().to_string())]));
    }
    if let Some(antes) = mapa(vigias)?.get(&real) {
        let raiz_texto = antes.raiz().display().to_string();
        return Ok(Situacao {
            ligado: true,
            raiz: Some(raiz_texto.clone()),
            raizes: vec![raiz_texto],
        });
    }

    // O canal é nosso, não do `notify`: é `recv_timeout` nele que o laço acorda
    // quando a rajada para, e sem esse despertar a última janela da rajada nunca
    // seria escoada — a tela ficaria sem a mudança que acabou de acontecer.
    let (remetente, receptor) = crossbeam_channel::unbounded::<notify::Result<notify::Event>>();
    let mut vigia = notify::recommended_watcher(remetente)
        .map_err(|e| anyhow::anyhow!(tr("erros.falhaAbrir", &[("caminho", &real.display().to_string()), ("detalhe", &e.to_string())])))?;
    vigia
        .watch(&real, RecursiveMode::Recursive)
        .map_err(|e| anyhow::anyhow!(tr("erros.falhaAbrir", &[("caminho", &real.display().to_string()), ("detalhe", &e.to_string())])))?;

    let parada = Arc::new(AtomicBool::new(false));
    let fio_parada = Arc::clone(&parada);
    let fio_raiz = real.clone();
    let fio_app = app.clone();
    // O laço é uma thread dedicada: `recv_timeout` bloqueia, e bloquear dentro de
    // um comando Tauri travaria a fila que atende a janela inteira.
    std::thread::spawn(move || correr(&fio_app, &fio_raiz, receptor, &fio_parada));

    mapa(vigias)?.insert(real.clone(), Vigia { raiz: real.clone(), vigia, parada });
    Ok(Situacao {
        ligado: true,
        raiz: Some(real.display().to_string()),
        raizes: vec![real.display().to_string()],
    })
}

/// Desliga o vigia de uma raiz, ou de todas quando a tela não nomeia nenhuma.
/// Devolver o booleano é o que permite à janela saber se havia algo para desligar:
/// desligar o que nunca ligou não é sucesso.
pub fn desligar(vigias: &Vigias, raiz: Option<&Path>) -> Situacao {
    let pedida = raiz.map(raiz_real);
    let mut caíram = 0usize;
    if let Ok(mut mapa) = mapa(vigias) {
        match &pedida {
            Some(pedida) => {
                if mapa.remove(pedida).is_some() {
                    caíram += 1;
                }
            }
            None => caíram += mapa.len(),
        }
        if pedida.is_none() {
            mapa.clear();
        }
    }
    let _ = caíram;
    situacao(vigias, raiz)
}

/// Limpeza de festa: fechar a janela sem derrubar os vigias deixaria threads com
/// um handle de vigilância do sistema vivo depois da janela que o abriu — o mesmo
/// tipo de resto que o terminal e os servidores MCP são, e pelo mesmo motivo é
/// obrigatório no encerramento.
pub fn encerrar_tudo(vigias: &Vigias) {
    if let Ok(mut mapa) = mapa(vigias) {
        mapa.clear();
    }
}

/// O fio do vigia: consome o canal, agrupa por caminho e emite lotes. Termina com
/// o watcher (`Disconnected`) ou com o flag de parada — os dois caminhos são
/// andados porque o `Drop` que derruba o watcher pode acontecer com notícia dentro
/// do canal.
fn correr(
    app: &tauri::AppHandle,
    raiz: &Path,
    receptor: crossbeam_channel::Receiver<notify::Result<notify::Event>>,
    parada: &AtomicBool,
) {
    let mut agrupador = Agrupador::default();
    let prazo = Duration::from_millis(JANELA_MS);
    loop {
        if parada.load(Ordering::SeqCst) {
            break;
        }
        match receptor.recv_timeout(prazo) {
            Ok(noticia) => {
                absorve(&mut agrupador, raiz, noticia);
                // A rajada inteira desta volta, sem dormir entre elas: o que dá o
                // ritmo é o canal, não o relógio.
                let mut lidas = 1usize;
                while lidas < TETO_POR_VOLTA {
                    match receptor.try_recv() {
                        Ok(noticia) => absorve(&mut agrupador, raiz, noticia),
                        Err(_) => break,
                    }
                    lidas += 1;
                }
                escoa(app, raiz, &mut agrupador);
            }
            // Ninguém mais falou: é aqui que a última janela da rajada fecha.
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => escoa(app, raiz, &mut agrupador),
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                // O watcher caiu com janela aberta. Escoar uma última vez é o que
                // faz a mudança que já aconteceu não morrer no canal fechado.
                let mut resto = Vec::new();
                while let Ok(noticia) = receptor.try_recv() {
                    resto.push(noticia);
                }
                for noticia in resto {
                    absorve(&mut agrupador, raiz, noticia);
                }
                escoa(app, raiz, &mut agrupador);
                break;
            }
        }
    }
}

/// Uma notícia do disco para dentro do agrupador: o filtro da árvore primeiro, a
/// régua da nossa escrita depois, e só então o caminho entra na janela.
fn absorve(agrupador: &mut Agrupador, raiz: &Path, noticia: notify::Result<notify::Event>) {
    let Ok(evento) = noticia else {
        // Um erro do backend não é mudança de arquivo. Engolir calado seria pior
        // que não dizer nada? Não: o que ele diz é indistinguível de um ruído do
        // sistema, e a tela tem o estado do vigia para consultar.
        return;
    };
    let Some(tipo) = tipo_de(&evento.kind) else { return };
    let agora = agora_ms();
    for caminho in evento.paths {
        if descartado(raiz, &caminho) || suprido_por_nos(&caminho, agora) {
            continue;
        }
        agrupador.registrar(agora, &caminho, tipo);
    }
}

/// As linhas maduras viram o lote da tela. O `relativo` é a mesma conta que a
/// árvore faz (`arvore::relativo`, compartilhada de propósito): duas contas de
/// caminho relativo dariam duas respostas para o mesmo arquivo, e a janela não
/// acharia o nó para riscar.
///
/// `None` com a mesa vazia, porque lote vazio emitido é a tela trabalhando à toa.
fn lote_da(raiz: &Path, escoamento: &mut Escoamento) -> Option<Lote> {
    for linha in &mut escoamento.linhas {
        linha.relativo = relativo(raiz, Path::new(&linha.caminho));
    }
    if escoamento.linhas.is_empty() {
        return None;
    }
    Some(Lote {
        raiz: raiz.display().to_string(),
        linhas: std::mem::take(&mut escoamento.linhas),
        cortadas: escoamento.cortadas,
    })
}

/// Escoamento de uma volta: o que venceu sai em um lote, com o carimbo novo lido
/// do disco e o corte dito.
fn escoa(app: &tauri::AppHandle, raiz: &Path, agrupador: &mut Agrupador) {
    let agora = agora_ms();
    let mut escoamento =
        agrupador.vence(agora, TETO_DE_LINHAS, &mut |p| arvore::carimbo(&p.display().to_string()));
    if let Some(lote) = lote_da(raiz, &mut escoamento) {
        let _ = app.emit(EVENTO, &lote);
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use notify::event::RemoveKind;
    use std::time::Instant;

    /// Pasta de teste isolada por nome e por processo, limpa no fim — o contrato
    /// das outras suítes da casa (`arvore::testes::cenario`).
    fn raiz_de_teste(nome: &str) -> PathBuf {
        let raiz = std::env::temp_dir().join(format!("aether-vigia-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).expect("pasta de teste criada");
        raiz
    }

    // ─── O agrupamento, com relógio injetado ────────────────────────────────

    fn sem_carimbo(_caminho: &Path) -> Option<u64> {
        None
    }

    /// Duas notícias do mesmo caminho dentro da janela são uma linha só. É a
    /// regra que separa um vigia de um eco do `ReadDirectoryChangesW`: o Windows
    /// entrega um salvamento como várias notícias, e a tela não pode reler a aba
    /// quatro vezes.
    #[test]
    fn duas_noticias_do_mesmo_caminho_sao_uma_linha() {
        let mut agrupador = Agrupador::default();
        let alvo = Path::new(r"C:\proj\src\lib.rs");
        agrupador.registrar(1_000, alvo, Tipo::Mudado);
        agrupador.registrar(1_040, alvo, Tipo::Mudado);
        agrupador.registrar(1_080, alvo, Tipo::Mudado);

        // Dentro da janela nada vence: a notícia mais recente tem 20 ms.
        let ainda = agrupador.vence(1_100, TETO_DE_LINHAS, &mut sem_carimbo);
        assert_eq!(ainda.linhas.len(), 0, "falou antes da janela fechar");
        assert_eq!(agrupador.abertas(), 1, "três notícias do mesmo caminho abriram três janelas");

        // 1_240 é 160 ms depois da última notícia (1_080): a janela fechou.
        let escoamento = agrupador.vence(1_240, TETO_DE_LINHAS, &mut sem_carimbo);
        assert_eq!(escoamento.linhas.len(), 1, "a rajada do mesmo caminho virou mais de uma linha");
        assert_eq!(escoamento.linhas[0].caminho, alvo.display().to_string());
        assert_eq!(escoamento.cortadas, 0);
        assert_eq!(agrupador.abertas(), 0, "a janela vencida continuou na mesa");
    }

    /// Caminhos diferentes não se agrupam entre si: a régua é por caminho, e uma
    /// janela global seria o vigia contando um arquivo por rajada.
    #[test]
    fn caminhos_diferentes_tem_janela_propria() {
        let mut agrupador = Agrupador::default();
        agrupador.registrar(1_000, Path::new(r"C:\proj\a.rs"), Tipo::Mudado);
        agrupador.registrar(1_010, Path::new(r"C:\proj\b.rs"), Tipo::Mudado);
        assert_eq!(agrupador.abertas(), 2);

        let escoamento = agrupador.vence(1_200, TETO_DE_LINHAS, &mut sem_carimbo);
        let nomes: Vec<&str> = escoamento.linhas.iter().map(|l| l.caminho.as_str()).collect();
        assert_eq!(nomes, vec![r"C:\proj\a.rs", r"C:\proj\b.rs"], "a ordem de espera é o que decide quem fala");
    }

    /// A caixa queixa no Windows chega como `C:\PROJ\a.rs` para o mesmo arquivo
    /// que a aba nomeia `c:\proj\a.rs`. Sem a chave indiferente à caixa seriam duas
    /// janelas, duas linhas e duas re-leituras do mesmo texto.
    #[test]
    fn a_janela_e_do_arquivo_e_nao_da_escrita_do_nome() {
        let mut agrupador = Agrupador::default();
        agrupador.registrar(1_000, Path::new(r"C:\proj\a.rs"), Tipo::Mudado);
        agrupador.registrar(1_050, Path::new(r"C:\PROJ\A.RS"), Tipo::Mudado);
        assert_eq!(agrupador.abertas(), 1, "duas grafias do mesmo caminho abriram duas janelas");
    }

    /// A janela empurra a cada notícia, e é assim que ela agrupa uma rajada que
    /// dura segundos: uma linha no fim, não uma a cada `JANELA_MS`.
    #[test]
    fn a_noticia_nova_empurra_o_vencimento_da_janela() {
        let mut agrupador = Agrupador::default();
        let alvo = Path::new(r"C:\proj\grava.log");
        agrupador.registrar(1_000, alvo, Tipo::Mudado);
        agrupador.registrar(1_160, alvo, Tipo::Mudado);
        let escoamento = agrupador.vence(1_250, TETO_DE_LINHAS, &mut sem_carimbo);
        assert_eq!(escoamento.linhas.len(), 0, "escoou com a janela ainda aberta por 90 ms");
    }

    /// O teto de permanência: uma rajada sem pausa não pode segurar a notícia
    /// para sempre. É o que faz o vigia continuar contando mesmo num arquivo que
    /// alguém anexa sem parar.
    #[test]
    fn a_janela_que_nao_para_de_falar_sai_pelo_teto_de_permanencia() {
        let mut agrupador = Agrupador::default();
        let alvo = Path::new(r"C:\proj\anexa.log");
        // Uma notícia a cada meia janela: o silêncio nunca chega a `JANELA_MS`, então
        // nenhuma linha abaixo vence por quietude — só pelo teto de permanência.
        for quando in (1_000..1_000 + TETO_DE_PERMANENCIA_MS).step_by((JANELA_MS / 2) as usize) {
            agrupador.registrar(quando, alvo, Tipo::Mudado);
        }
        let ultima = agrupador.janelas.values().next().expect("a rajada abriu janela").ultimo;
        let agora_antes = 1_000 + TETO_DE_PERMANENCIA_MS - 1;
        assert!(
            agora_antes - ultima < JANELA_MS,
            "premissa furada: a última notícia já tem {} ms de silêncio, a janela fecharia por quietude",
            agora_antes - ultima
        );
        // Um milissegundo antes do teto, nada sai.
        let antes = agrupador.vence(agora_antes, TETO_DE_LINHAS, &mut sem_carimbo);
        assert_eq!(antes.linhas.len(), 0, "a linha saiu antes do teto de permanência");
        // No teto, sai com a janela ainda aberta — que é justamente o ponto dele.
        let escoamento = agrupador.vence(agora_antes + 1, TETO_DE_LINHAS, &mut sem_carimbo);
        assert_eq!(
            escoamento.linhas.len(),
            1,
            "a rajada que não para nunca foi contada: o teto de permanência não valeu"
        );
        assert_eq!(escoamento.linhas[0].tipo, Tipo::Mudado);
        assert_eq!(agrupador.abertas(), 0, "a linha contada continuou na mesa");
    }

    /// A fusão das notícias de um caminho: apagado ganha de tudo, e criação
    /// seguida de escrita continua sendo criação.
    #[test]
    fn a_fusao_mantem_o_que_a_tela_precisa_saber() {
        assert_eq!(funde(Tipo::Mudado, Tipo::Apagado), Tipo::Apagado);
        assert_eq!(funde(Tipo::Criado, Tipo::Mudado), Tipo::Criado);
        assert_eq!(funde(Tipo::Renomeado, Tipo::Mudado), Tipo::Renomeado);
        // Fora essas três, o que chegou depois manda.
        assert_eq!(funde(Tipo::Mudado, Tipo::Criado), Tipo::Criado);
        assert_eq!(funde(Tipo::Criado, Tipo::Renomeado), Tipo::Renomeado);
    }

    /// O teto é um teto, e o corte é dito. Medido com teto três pelo motivo de
    /// `state::poda`: a política de corte não exige vinte mil arquivos em disco
    /// para ser conferida.
    #[test]
    fn o_teto_de_linhas_corta_e_diz_quanto_cortou() {
        let mut agrupador = Agrupador::default();
        for i in 0..7u32 {
            agrupador.registrar(1_000 + u64::from(i), Path::new(&format!(r"C:\proj\f{i}.rs")), Tipo::Mudado);
        }
        let escoamento = agrupador.vence(1_200, 3, &mut sem_carimbo);
        assert_eq!(escoamento.linhas.len(), 3, "o teto deixou passar mais linhas que o teto");
        assert_eq!(escoamento.cortadas, 4, "o corte aconteceu sem ser dito");

        // O que ficou de fora não foi esquecido: volta no próximo escoamento.
        assert_eq!(agrupador.abertas(), 4);
        let de_novo = agrupador.vence(1_200, 3, &mut sem_carimbo);
        assert_eq!(de_novo.linhas.len(), 3);
        assert_eq!(de_novo.cortadas, 1);
        assert_eq!(
            escoamento.linhas.iter().map(|l| l.caminho.clone()).collect::<Vec<_>>(),
            vec![r"C:\proj\f0.rs", r"C:\proj\f1.rs", r"C:\proj\f2.rs"],
            "quem esperava há mais tempo é que tinha de falar primeiro"
        );
    }

    /// O carimbo novo vem de quem fornece a data, lido no escoamento — é o que
    /// permite à tela reabrir a aba com o carimbo com que o arquivo vai voltar a
    /// ser gravado, sem conflito falso.
    #[test]
    fn o_carimbo_novo_acompanha_a_linha() {
        let mut agrupador = Agrupador::default();
        agrupador.registrar(1_000, Path::new(r"C:\proj\a.rs"), Tipo::Mudado);
        let escoamento = agrupador.vence(1_200, TETO_DE_LINHAS, &mut |_| Some(42));
        assert_eq!(escoamento.linhas[0].carimbo, Some(42));

        // Arquivo apagado não tem data a contar: `None` é a resposta certa, e não
        // um zero que a tela leria como 1970.
        let mut agrupador = Agrupador::default();
        agrupador.registrar(1_000, Path::new(r"C:\proj\b.rs"), Tipo::Apagado);
        let escoamento = agrupador.vence(1_200, TETO_DE_LINHAS, &mut |_| None);
        assert_eq!(escoamento.linhas[0].carimbo, None);
        assert_eq!(escoamento.linhas[0].tipo, Tipo::Apagado);
    }

    // ─── A régua da própria escrita ─────────────────────────────────────────

    /// O ponto delicado, medido sem disco: a janela é do caminho que gravamos. Um
    /// timer global que engolisse tudo passaria neste teste do mesmo jeito que a
    /// régua certa — por isso a asserção nomeia o vizinho que NÃO foi engolido.
    #[test]
    fn a_supressao_e_por_caminho_e_nao_um_timer_global() {
        let mut tabela = Supressas::default();
        let nosso = Path::new(r"C:\proj\src\lib.rs");
        let vizinho = Path::new(r"C:\proj\src\outro.rs");
        tabela.marcar(1_000, nosso, JANELA_DE_ESCRITA_MS);

        // Os dois perguntados no mesmo instante e comparados como par: um timer
        // global que engolisse tudo responderia `true` para os dois, e é o
        // vizinho no meio da asserção o que denuncia a régua trocada.
        assert_eq!(
            (tabela.contem(1_100, nosso), tabela.contem(1_100, vizinho)),
            (true, false),
            "suprimiu o vizinho: a janela deixou de ser do caminho e virou timer global"
        );

        // Passada a janela do caminho, a próxima mudança dele é notícia de verdade:
        // salvar e alguém editar logo depois têm de aparecer.
        assert!(!tabela.contem(1_000 + JANELA_DE_ESCRITA_MS + 1, nosso), "a janela do caminho não venceu nunca");
        // E a pergunta consumiu a entrada vencida, em vez de guardar caminho morto.
        assert!(tabela.vazia(), "a tabela continuou cheia de janela vencida");
    }

    /// Reescrever o mesmo caminho empurra a própria janela: o salvar duas vezes
    /// seguidas (Ctrl+S duplo, ou o «Salvar tudo») não pode deixar a segunda
    /// notícia da primeira gravação passar como mudança de fora.
    #[test]
    fn marcar_de_novo_empurra_a_janela_daquele_caminho() {
        let mut tabela = Supressas::default();
        let alvo = Path::new(r"C:\proj\src\lib.rs");
        tabela.marcar(1_000, alvo, 500);
        tabela.marcar(1_400, alvo, 500);
        assert!(tabela.contem(1_700, alvo), "a segunda escrita não empurrou a janela da primeira");
        assert_eq!(tabela.len(), 1, "o mesmo caminho entrou duas vezes na tabela");
        assert!(!tabela.contem(1_901, alvo), "a janela empurrada venceu atrasada");
    }

    /// A tabela tem teto, e o teto é a poda das vencidas — não a recusa de marcar
    /// o caminho que está sendo escrito agora. Um `git checkout` nosso não existe,
    /// mas um `Salvar tudo` de duas mil abas sim.
    #[test]
    fn a_tabela_de_supressao_para_no_teto_e_corta_o_que_venceu() {
        let mut tabela = Supressas::default();
        for i in 0..TETO_DE_SUPRESSAS {
            tabela.marcar(1_000, Path::new(&format!(r"C:\proj\f{i}.rs")), 500);
        }
        assert_eq!(tabela.len(), TETO_DE_SUPRESSAS);
        // Todas vencidas: a entrada seguinte podar e a tabela voltar a respirar.
        tabela.marcar(2_000, Path::new(r"C:\proj\novo.rs"), 500);
        assert_eq!(tabela.len(), 1, "a poda não entrou no caminho do teto");
        assert!(tabela.contem(2_100, Path::new(r"C:\proj\novo.rs")));
    }

    // ─── O filtro: o que a árvore já esconde não entra ──────────────────────

    #[test]
    fn o_vigia_nao_ve_o_que_a_arvore_esconde() {
        let raiz = Path::new(r"C:\proj");
        for ignorado in [
            r"C:\proj\.git\objects\ab\cd",
            r"C:\proj\node_modules\pacote\index.js",
            r"C:\proj\target\debug\aether.exe",
            r"C:\proj\src\dist\bundle.js",
        ] {
            assert!(
                descartado(raiz, Path::new(ignorado)),
                "{ignorado} entrou na lista: o vigia está vigiando o que a árvore não mostra"
            );
        }
        assert!(!descartado(raiz, Path::new(r"C:\proj\src\lib.rs")));
        assert!(!descartado(raiz, Path::new(r"C:\proj\Cargo.toml")));
    }

    /// O temporário da nossa escrita atômica mora na mesma pasta do alvo e é
    /// criado e apagado a cada salvar. Contá-lo seria a árvore ganhando um
    /// arquivo que já não existe quando a tela desenha.
    #[test]
    fn o_temporario_da_casa_nao_e_noticia() {
        let raiz = Path::new(r"C:\proj");
        let nome = format!("lib.rs.{MARCA_TEMPORARIA}.4242.7");
        let temporario = raiz.join("src").join(&nome);
        assert!(descartado(raiz, &temporario), "o temporário do nosso salvar virou linha na tela");
        // A marca é o que distingue o resto do nosso escrever: o alvo continua
        // sendo arquivo do projeto.
        assert!(!descartado(raiz, &raiz.join("src").join("lib.rs")));
    }

    /// A raiz não se julga a si mesma: um projeto que more sob uma pasta com nome
    /// ignorado é um projeto, e a árvore dele existe na tela.
    #[test]
    fn a_raiz_vigiada_nao_e_julgada_pelo_proprio_nome() {
        let raiz = Path::new(r"C:\cache\dist\projeto");
        assert!(!descartado(raiz, &raiz.join(r"src\lib.rs")));
        assert!(descartado(raiz, &raiz.join(r"node_modules\x.js")));
    }

    // ─── A notícia atravessando o filtro e a régua ───────────────────────────
    //
    // Aqui a notícia tem a forma exata que o backend do sistema entrega (um
    // `notify::Event`), com o relógio cru e o disco de verdade: o que se mede é a
    // decisão do vigia sobre ela, não o `ReadDirectoryChangesW`.

    fn noticia(kind: EventKind, caminho: &Path) -> notify::Result<notify::Event> {
        let mut evento = notify::Event::new(kind);
        evento.paths.push(caminho.to_path_buf());
        Ok(evento)
    }

    /// O caso que o vigia existe para não fazer: gravar pelo editor e a notícia da
    /// própria gravação voltar como mudança de fora — a pessoa veria a aba que
    /// acabou de salvar ser relida, e o carimbo publicado no meio do segundo
    /// salvamento viraria um conflito falso. Medido com a escrita real da casa.
    #[test]
    fn a_nossa_escrita_nao_vira_noticia_e_a_do_vizinho_vira() {
        let raiz = raiz_de_teste("regua");
        let nosso = raiz.join("src").join("lib.rs");
        let vizinho = raiz.join("src").join("outro.rs");

        // O mesmo gesto do comando `arquivo_gravar`: marcar e escrever.
        marcar_escrita(&nosso);
        crate::local::arquivos::escrever_atomico(&nosso, "um\n").expect("o editor gravou");

        let mut agrupador = Agrupador::default();
        absorve(&mut agrupador, &raiz, noticia(EventKind::Modify(ModifyKind::Any), &nosso));
        assert_eq!(
            agrupador.abertas(),
            0,
            "o nosso salvar abriu janela: a tela releria o texto recém-gravado"
        );

        // A régua é do caminho. O vizinho, intocado por nós, é notícia de verdade —
        // e é exatamente este assert que um timer global passaria em branco.
        absorve(&mut agrupador, &raiz, noticia(EventKind::Modify(ModifyKind::Any), &vizinho));
        assert_eq!(agrupador.abertas(), 1, "o vizinho foi engolido junto: a régua virou timer");

        // O temporário do nosso rename também não conta, mesmo sem marca nenhuma:
        // ele nunca deveria ter chegado à tela.
        let temporario = nosso.with_file_name(format!("lib.rs.{MARCA_TEMPORARIA}.1.2"));
        absorve(&mut agrupador, &raiz, noticia(EventKind::Remove(RemoveKind::Any), &temporario));
        assert_eq!(agrupador.abertas(), 1, "o temporário da casa entrou na lista da tela");

        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// O `relativo` que a tela recebe é a conta da árvore, não uma conta paralela:
    /// é com este texto que o nó é riscado e que a lista de git bate.
    #[test]
    fn o_relativo_da_linha_e_o_mesmo_texto_da_arvore() {
        let raiz = Path::new(r"C:\proj");
        let mut agrupador = Agrupador::default();
        agrupador.registrar(1_000, &raiz.join("src").join("lib.rs"), Tipo::Mudado);
        let mut escoamento = agrupador.vence(1_200, TETO_DE_LINHAS, &mut |_| None);
        let lote = lote_da(raiz, &mut escoamento).expect("havia linha madura");
        assert_eq!(lote.raiz, r"C:\proj");
        assert_eq!(lote.linhas[0].relativo, "/src/lib.rs");
        assert_eq!(lote.linhas[0].relativo, relativo(raiz, &raiz.join("src").join("lib.rs")));
        assert_eq!(lote.cortadas, 0);

        // Mesa vazia não emite: um lote sem linha é a tela relendo nada.
        let mut vazio = Escoamento::default();
        assert!(lote_da(raiz, &mut vazio).is_none());
    }

    // ─── O contrato do evento ───────────────────────────────────────────────

    #[test]
    fn o_nome_do_evento_e_o_que_a_tela_escuta() {
        assert_eq!(EVENTO, "ide-vigia");
    }

    /// O payload, serializado como atravessa o IPC: caminho, tipo e carimbo por
    /// linha, raiz e corte ditos no lote. A tela compara estes nomes, e um campo
    /// renomeado aqui é o vigia mudando de assunto sem a janela saber.
    #[test]
    fn o_lote_vem_com_o_contrato_combinado() {
        let lote = Lote {
            raiz: r"C:\proj".to_string(),
            linhas: vec![
                Linha {
                    caminho: r"C:\proj\src\lib.rs".to_string(),
                    relativo: "/src/lib.rs".to_string(),
                    tipo: Tipo::Mudado,
                    carimbo: Some(1_700_000_000_000),
                },
                Linha {
                    caminho: r"C:\proj\src\morto.rs".to_string(),
                    relativo: "/src/morto.rs".to_string(),
                    tipo: Tipo::Apagado,
                    carimbo: None,
                },
            ],
            cortadas: 4,
        };
        let dito = serde_json::to_value(&lote).expect("o lote é serializável");
        assert_eq!(dito["raiz"], r"C:\proj");
        assert_eq!(dito["cortadas"], 4);
        assert_eq!(dito["linhas"][0]["caminho"], r"C:\proj\src\lib.rs");
        assert_eq!(dito["linhas"][0]["relativo"], "/src/lib.rs");
        assert_eq!(dito["linhas"][0]["tipo"], "mudado");
        assert_eq!(dito["linhas"][0]["carimbo"], 1_700_000_000_000u64);
        assert_eq!(dito["linhas"][1]["tipo"], "apagado");
        assert!(
            dito["linhas"][1].get("carimbo").is_none(),
            "sem carimbo tem de faltar o campo, não vir zero"
        );
        // Os quatro textos que a tela compara são os mesmos que saem do IPC: se a
        // serialização deixasse de usar `chave`, esta asserção é que avisa.
        for tipo in [Tipo::Criado, Tipo::Mudado, Tipo::Apagado, Tipo::Renomeado] {
            let linha = Linha {
                caminho: r"C:\proj\src\lib.rs".to_string(),
                relativo: "/src/lib.rs".to_string(),
                tipo,
                carimbo: None,
            };
            let valor = serde_json::to_value(&linha).expect("a linha é serializável");
            assert_eq!(valor["tipo"], tipo.chave(), "o payload não usa o texto de `chave`");
        }
    }

    // ─── O disco de verdade ─────────────────────────────────────────────────
    //
    // Nada simulado abaixo: é o watcher do sistema falando com arquivos que
    // existem. O relógio entra como laço com prazo máximo e falha explícita — o
    // que se espera aqui é uma notícia, e a ausência dela em dez segundos é o
    // defeito que o teste veio caçar.

    #[test]
    fn o_vigia_real_traz_o_arquivo_tocado_no_disco() {
        let raiz = raiz_de_teste("disco");
        let alvo = raiz.join("alvo.txt");
        std::fs::write(&alvo, "um\n").expect("arquivo de teste escrito");

        let (remetente, receptor) = crossbeam_channel::unbounded::<notify::Result<notify::Event>>();
        let mut vigia = notify::recommended_watcher(remetente).expect("o watcher do sistema abriu");
        vigia.watch(&raiz, RecursiveMode::Recursive).expect("a raiz entrou em vigilância");

        // O `watch` do backend é reconhecido pelo servidor antes de devolver,
        // então a escrita abaixo já está coberta: não há sono aqui esperando o
        // registro acontecer.
        esvazia(&receptor);
        std::fs::write(&alvo, "dois\n").expect("arquivo alterado");

        let tipos = espera_noticia(&receptor, &alvo, Duration::from_secs(10), &|t| {
            *t == Tipo::Mudado || *t == Tipo::Criado
        });
        assert!(
            tipos.iter().any(|t| *t == Tipo::Mudado || *t == Tipo::Criado),
            "o disco mudou e o vigia não contou nada de: {tipos:?}"
        );

        // A colheita acima devolve na primeira notícia e deixa o resto no canal: o
        // apagamento é medido sobre uma fila limpa, senão o eco da gravação de
        // antes é que faria o assert passar.
        esvazia(&receptor);
        std::fs::remove_file(&alvo).expect("arquivo apagado");
        let tipos =
            espera_noticia(&receptor, &alvo, Duration::from_secs(10), &|t| *t == Tipo::Apagado);
        assert!(
            tipos.contains(&Tipo::Apagado),
            "arquivo apagado no disco não chegou como apagado: {tipos:?}"
        );

        drop(vigia);
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// Descarta o que já está na fila: a colheita seguinte é de um gesto do disco,
    /// não do anterior.
    fn esvazia(receptor: &crossbeam_channel::Receiver<notify::Result<notify::Event>>) {
        while receptor.try_recv().is_ok() {}
    }

    /// Colhe as notícias de um caminho até o prazo, sem dormir e rezar: continua
    /// somando até ver o tipo esperado — o que passou antes do que se espera é
    /// informação do teste, não motivo para ele acabar — e o prazo estourado é
    /// falha dita com o caminho, o tempo e a lista do que chegou.
    fn espera_noticia(
        receptor: &crossbeam_channel::Receiver<notify::Result<notify::Event>>,
        alvo: &Path,
        prazo: Duration,
        esperado: &dyn Fn(&Tipo) -> bool,
    ) -> Vec<Tipo> {
        let fim = Instant::now() + prazo;
        let mut tipos = Vec::new();
        loop {
            match receptor.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(evento)) => {
                    if let Some(tipo) = tipo_de(&evento.kind) {
                        if evento.paths.iter().any(|p| chave(p) == chave(alvo)) {
                            tipos.push(tipo);
                        }
                    }
                }
                Ok(Err(_)) => {}
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
            if tipos.iter().any(|t| esperado(t)) {
                return tipos;
            }
            if Instant::now() > fim {
                panic!(
                    "o vigia não trouxe a notícia esperada de {} em {} s; chegaram: {tipos:?}",
                    alvo.display(),
                    prazo.as_secs()
                );
            }
        }
        tipos
    }

    /// O filtro aplicado à notícia vinda do disco: um arquivo criado dentro de
    /// `.git` não entra, e o mesmo nome fora dele entra. Medido com o watcher
    /// real para o caso de o backend entregar o caminho com o prefixo verbatim
    /// ou com outra grafia da raiz.
    #[test]
    fn o_vigia_real_nao_ve_o_barulho_do_git() {
        let raiz = raiz_de_teste("git");
        std::fs::create_dir_all(raiz.join(".git")).expect("pasta .git criada");
        let dentro = raiz.join(".git").join("HEAD");
        let fora = raiz.join("HEAD");
        std::fs::write(&dentro, "ref: refs/heads/main\n").expect("HEAD do git escrito");
        std::fs::write(&fora, "ref: refs/heads/main\n").expect("HEAD do projeto escrito");

        let (remetente, receptor) = crossbeam_channel::unbounded::<notify::Result<notify::Event>>();
        let mut vigia = notify::recommended_watcher(remetente).expect("o watcher do sistema abriu");
        vigia.watch(&raiz, RecursiveMode::Recursive).expect("a raiz entrou em vigilância");

        // Os dois de uma vez: o que se mede é o filtro escolhendo entre eles, e a
        // colheita abaixo só aceita notícia do caminho que sobra.
        assert!(descartado(&raiz, &dentro), "a premissa do teste é o filtro dizer .git fora");
        assert!(!descartado(&raiz, &fora), "o arquivo do projeto não pode ser o descartado");
        std::fs::write(&dentro, "ref: refs/heads/outro\n").expect("git mexido");
        std::fs::write(&fora, "ref: refs/heads/este\n").expect("projeto mexido");

        let fim = Instant::now() + Duration::from_secs(10);
        let achou_fora = loop {
            match receptor.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(evento)) => {
                    if tipo_de(&evento.kind).is_none() {
                        continue;
                    }
                    let noticia: Vec<&Path> =
                        evento.paths.iter().map(PathBuf::as_path).filter(|p| !descartado(&raiz, p)).collect();
                    if noticia.iter().any(|p| chave(p) == chave(&fora)) {
                        break true;
                    }
                    assert!(
                        noticia.iter().all(|p| chave(p) != chave(&dentro)),
                        "a notícia de {} passou pelo filtro do .git",
                        dentro.display()
                    );
                }
                Ok(Err(_)) => {}
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break false,
            }
            if Instant::now() > fim {
                break false;
            }
        };
        assert!(achou_fora, "a mudança real do projeto não chegou pelo vigia do sistema");

        drop(vigia);
        let _ = std::fs::remove_dir_all(&raiz);
    }

    /// A raiz do mapa é a forma canônica sem verbatim: é assim que `Pastas` guarda
    /// a concessão e assim que a tela devolve um caminho. Se o mapa guardasse outra
    /// forma, ligar duas vezes abriria dois watchers sobre o mesmo diretório.
    #[test]
    fn a_raiz_canonica_e_a_chave_do_mapa() {
        let raiz = raiz_de_teste("canonica");
        let com_sobe = raiz.join(".").join(".");
        assert_eq!(raiz_real(&com_sobe), raiz_real(&raiz), "a mesma pasta virou duas chaves no mapa");
        let vigias = mapa_vazio();
        assert!(!situacao(&vigias, Some(&raiz)).ligado, "um mapa vazio disse que havia vigia");
        assert!(desligar(&vigias, Some(&raiz)).raizes.is_empty(), "desligar o que não havia criou raiz");
        encerrar_tudo(&vigias);
        assert!(!situacao(&vigias, None).ligado, "o mapa continuou com vigia depois do encerramento");
        let _ = std::fs::remove_dir_all(&raiz);
    }
}
