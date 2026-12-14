//! # As janelas da máquina: ver, organizar e fechar
//!
//! O assistente já escrevia arquivos, rodava comandos e lia a tela. Faltava o degrau
//! que ele mais ouve pedir em voz alta: «minimiza isso», «traz o Spotify», «fecha essa
//! janela». Este módulo faz isso pela API de janela do próprio Windows — `EnumWindows`,
//! `ShowWindow`, `SetForegroundWindow`, `PostMessageW` — e não pelo teclado: nem
//! Alt+Tab nem a tecla de mídia caem nesta janela, caem em quem estiver em foco, que na
//! máquina do dono é frequentemente um jogo em tela cheia.
//!
//! ## Por que três portas e não uma
//!
//! O portão de permissão decide por ferramenta, e as três coisas que este módulo faz
//! têm pesos diferentes de verdade:
//!
//! - `janelas_abertas` é `ReadOnly`: olhar a lista não muda nada na máquina. É ela que
//!   dá ao modo Plano e a um turno autônomo a capacidade de ver a área de trabalho
//!   antes de tocar nela.
//! - `organizar_janela` é `Mutating`: focar, minimizar, maximizar e restaurar têm todos
//!   o inverso na mesma lista, então o pior que um turno autônomo faz aqui é deixar uma
//!   janela minimizada — e ele mesmo desfaz.
//! - `fechar_janela` é `Destructive` pelo mesmo motivo de `apagar`: um documento com
//!   trabalho não salvo some junto com a janela, e o turno que fechou não tem como
//!   abrir de novo.
//!
//! ## O cartão é o que a máquina mostra depois
//!
//! Nenhum ato devolve o pedido: ele manda, relê `IsIconic`, `IsZoomed` e
//! `GetForegroundWindow`, e conta o que mediu. `SetForegroundWindow` devolve falso
//! quando o Windows está segurando o foco — jogo em tela cheia, aplicativo que acabou
//! de receber teclado — e dizer «trouxe» nesse caso seria o assistente mentindo sobre a
//! própria máquina. Daí o `fora da porta`: o ato que o Windows recusou vira recusa com
//! o motivo cru, e não um cartão otimista.
//!
//! ## Ambiguidade é recusa, não escolha
//!
//! «Fecha o Chrome» com três janelas do Chrome abertas não tem resposta certa. Este
//! módulo recusa e lista as três com o número de cada uma, em vez de pegar a primeira
//! — que é o que um laço ingênuo faria, e é a diferença entre fechar uma aba e fechar o
//! trabalho de uma tarde. Título exato vence trecho; um número é o número impresso no
//! cartão que a pessoa acabou de ver; «esta», «atual» e «foco» é a janela em foco.
//!
//! ## O que sai da máquina
//!
//! Nada. Nenhum byte deste módulo vai à rede, e por isso nenhuma ferramenta dele tem o
//! efeito `Rede`. O que ele lê são títulos de janela e nomes de executável — a mesma
//! informação que já está na barra de tarefas.

use crate::ai::memoria::sem_acento;
use crate::idiomas::tr;
use crate::local::{Ferramenta, Saida, Vista, campo, objeto, vista::Par};
use crate::permissions::ToolEffect;
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

/// As ferramentas que este módulo entra no catálogo.
pub const FERRAMENTAS: [&str; 3] = ["janelas_abertas", "organizar_janela", "fechar_janela"];

/// O teto de janelas no censo. Uma máquina com quarenta janelas abertas tem mais
/// janelas do que qualquer pedido nomeia de uma vez; o cartão diz quantas ficaram de
/// fora em vez de entregar uma lista que parece completa.
pub const MAX_JANELAS: usize = 40;

/// O tempo que um `fechar` espera a janela sumir antes de dar o resultado por lido.
/// Fechar é uma mensagem, não uma ordem: o aplicativo pode estar salvando.
#[cfg(windows)]
const ESPERA_FECHO: std::time::Duration = std::time::Duration::from_millis(1_500);

/// O passo da espera de fecho. Vinte e cinco milissegundos é invisível para quem pede
/// e barato para a máquina; sem passo, a espera viria um giro de CPU ocupado.
#[cfg(windows)]
const PASSO_FECHO: std::time::Duration = std::time::Duration::from_millis(25);

/// O motivo cru de quem falou com o sistema, para a recusa citar a resposta real.
pub type Motivo = String;

/// Como a janela está desenhada na área de trabalho, lido do próprio Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    Minimizada,
    Normal,
    Maximizada,
}

impl Estado {
    /// A palavra que vai no cartão. Literal de código e não frase de idioma porque ela
    /// é o que o estado significa para quem lê a linha, e tem de ser estável.
    pub const fn palavra(&self) -> &'static str {
        match self {
            Estado::Minimizada => "minimizada",
            Estado::Normal => "normal",
            Estado::Maximizada => "maximizada",
        }
    }
}

/// Uma janela de primeiro nível da área de trabalho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Janela {
    /// O handle da janela como inteiro. Nenhum outro campo a identifica — o título muda
    /// a cada página e dois aplicativos podem ter o mesmo nome — e ele só vale enquanto
    /// a janela existir, que é justamente o que o ato confere antes de escrever.
    pub id: usize,
    pub titulo: String,
    /// O nome do executável sem caminho e sem extensão. Vazio quando o processo não é
    /// legível para este usuário, o que é normal em janela de sistema protegida.
    pub aplicativo: String,
    pub estado: Estado,
    pub em_foco: bool,
}

impl Janela {
    /// O rótulo de uma linha do cartão: o número que o pedido seguinte pode usar.
    pub fn rotulo(&self, posi: usize) -> String {
        if self.aplicativo.trim().is_empty() {
            format!("{}. {}", posi, self.titulo)
        } else {
            format!("{}. {} — {}", posi, self.titulo, self.aplicativo)
        }
    }
}

/// O que se pode fazer com uma janela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ato {
    Focar,
    Minimizar,
    Maximizar,
    Restaurar,
    Fechar,
}

impl Ato {
    pub const fn nome(&self) -> &'static str {
        match self {
            Ato::Focar => "focar",
            Ato::Minimizar => "minimizar",
            Ato::Maximizar => "maximizar",
            Ato::Restaurar => "restaurar",
            Ato::Fechar => "fechar",
        }
    }

    /// Os atos da porta reversível.
    pub const fn organizar() -> &'static [Ato] {
        &[Ato::Focar, Ato::Minimizar, Ato::Maximizar, Ato::Restaurar]
    }

    /// A porta que apaga só tem um ato, e ela não aceita os de organizar: um ato lido
    /// na porta errada seria o destrutivo entrando pelo portão do reversível.
    pub const fn fechar() -> &'static [Ato] {
        &[Ato::Fechar]
    }

    /// A palavra dita, em qualquer idioma e sem depender de acento.
    pub fn de_palavra(palavra: &str) -> Option<Ato> {
        let limpo = limpar(palavra);
        match limpo.as_str() {
            "focar" | "foco" | "trazer" | "traga" | "frente" | "ativar" | "bring" | "focus" => {
                Some(Ato::Focar)
            }
            "minimizar" | "minimiza" | "recolher" | "esconder" | "minimize" | "iconify" => {
                Some(Ato::Minimizar)
            }
            "maximizar" | "maximiza" | "maximize" | "engrandecer" | "ampliar" => {
                Some(Ato::Maximizar)
            }
            "restaurar" | "restaura" | "normal" | "devolver" | "reduzir" | "restore" => {
                Some(Ato::Restaurar)
            }
            "fechar" | "fecha" | "feche" | "encerrar" | "close" => Some(Ato::Fechar),
            _ => None,
        }
    }
}

/// A resposta de «qual janela?»: o índice no censo mostrado, nenhum, ou mais de um.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Escolha {
    Um(usize),
    Nenhum,
    Varias(Vec<usize>),
}

/// A forma canônica de uma palavra para comparação: minúscula e sem diacrítico. A mesa
/// tabela que a busca léxica usa, para que «memo», «Memó» e «MEMO» sejam uma coisa só
/// neste aplicativo inteiro.
fn limpar(texto: &str) -> String {
    texto
        .trim()
        .chars()
        .flat_map(|c| c.to_lowercase())
        .map(sem_acento)
        .collect()
}

/// As palavras que significam «a janela que está na frente agora».
const EM_FOCO: [&str; 6] = ["esta", "atual", "foco", "em foco", "emfoco", "this"];

/// O nome de um aplicativo como o cartão o escreve, sem a extensão que o Windows
/// esconde dele.
fn nome_do_aplicativo(aplicativo: &str) -> String {
    limpar(aplicativo).trim_end_matches(".exe").to_string()
}

/// Decide em qual janela do censo o ato entra, sem tocar na máquina.
///
/// A ordem é a de quem lê o cartão: um número dito é o número impresso; as palavras de
/// foco apontam para a janela que o Windows diz em foco; um título dito por inteiro não
/// disputa com um trecho; e nada aqui escolhe por entre duas candidatas.
pub fn escolher(censo: &[Janela], dito: &str) -> Escolha {
    let limpo = limpar(dito);
    if limpo.is_empty() {
        return Escolha::Nenhum;
    }
    if let Ok(posi) = limpo.parse::<usize>() {
        return match posi.checked_sub(1) {
            Some(i) if i < censo.len() => Escolha::Um(i),
            _ => Escolha::Nenhum,
        };
    }
    if EM_FOCO.contains(&limpo.as_str()) {
        return por_criterio(censo, |j| j.em_foco);
    }
    let exata = por_criterio(censo, |j| {
        !j.titulo.trim().is_empty() && (limpar(&j.titulo) == limpo || limpar(&j.aplicativo) == limpo)
    });
    if exata != Escolha::Nenhum {
        return exata;
    }
    // O aplicativo é comparado por prefixo, e não por trecho solto: «notepad» tem de
    // achar `notepad.exe`, e um trecho livre acharia também uma pasta «meu-notebook».
    por_criterio(censo, |j| {
        limpar(&j.titulo).contains(&limpo) || nome_do_aplicativo(&j.aplicativo).starts_with(&limpo)
    })
}

fn por_criterio(censo: &[Janela], criterio: impl Fn(&Janela) -> bool) -> Escolha {
    let achadas: Vec<usize> =
        censo.iter().enumerate().filter(|(_, j)| criterio(j)).map(|(i, _)| i).collect();
    match achadas.len() {
        1 => Escolha::Um(achadas[0]),
        0 => Escolha::Nenhum,
        _ => Escolha::Varias(achadas),
    }
}

// ---------------------------------------------------------------------------
// A porta para a máquina
// ---------------------------------------------------------------------------

/// Quem fala com as janelas de verdade. `Nativo` implementa isto em `mod nativo`, e
/// fora do Windows o impl do fim deste arquivo recusa em vez de fingir que mediu.
pub trait Painel {
    /// As janelas de primeiro nível, da frente para trás. O índice no vetor é o número
    /// que o cartão imprime, e o corte em `MAX_JANELAS` acontece aqui, antes de
    /// qualquer escolha: um número que o cartão não mostrou não pode ser obedecido.
    fn censo(&self) -> std::result::Result<Vec<Janela>, Motivo>;

    /// Aplica o ato à janela de `id` e confirma pelo Windows que ela aceitou. Erro é a
    /// máquina dizendo não — inclusive «essa janela já não existe».
    fn ato(&self, ato: Ato, id: usize) -> std::result::Result<(), Motivo>;
}

/// O Windows de verdade: `Painel` é implementado por ele em `mod nativo`, e fora do
/// Windows pelo impl que recusa no fim deste arquivo.
pub struct Nativo;

// ---------------------------------------------------------------------------
// Argumentos
// ---------------------------------------------------------------------------

fn motivo(motivo: Motivo) -> anyhow::Error {
    anyhow::anyhow!(tr("erros.janelaRecusou", &[("motivo", &motivo)]))
}

fn texto(args: &Map<String, Value>, chave: &str) -> Option<String> {
    match args.get(chave) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn obrigatorio(args: &Map<String, Value>, chave: &str) -> Result<String> {
    texto(args, chave)
        .ok_or_else(|| anyhow::anyhow!(tr("erros.argumentoFaltando", &[("nome", chave)])))
}

// ---------------------------------------------------------------------------
// As portas, com o painel dito
// ---------------------------------------------------------------------------

fn recortar(censo: &[Janela]) -> (Vec<Janela>, usize) {
    if censo.len() <= MAX_JANELAS {
        return (censo.to_vec(), 0);
    }
    (censo[..MAX_JANELAS].to_vec(), censo.len() - MAX_JANELAS)
}

/// As linhas do cartão: uma por janela, com o número que o próximo pedido usa.
fn cartao_de_janelas(censo: &[Janela], cortadas: usize) -> Vec<Par> {
    let mut linhas: Vec<Par> = censo
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let mut valor = j.estado.palavra().to_string();
            if j.em_foco {
                valor.push_str(" · ");
                valor.push_str(&tr("janela.sim", &[]));
            }
            Par::texto(j.rotulo(i + 1), valor)
        })
        .collect();
    if cortadas > 0 {
        linhas.push(Par::texto(tr("janela.foramCortadas", &[]), cortadas.to_string()));
    }
    linhas
}

/// O censo, sem nenhum ato pedido.
pub fn abertas_pelo(canal: &dyn Painel) -> Result<Saida> {
    let total = canal.censo().map_err(motivo)?;
    let (censo, cortadas) = recortar(&total);
    // Duas frases e não uma com um zero dentro: «0 ficaram de fora» é a sobra de um
    // molde, e o texto do modelo é o que a pessoa lê quando o cartão não está na tela.
    let saida = if cortadas > 0 {
        tr(
            "janela.abertasCortadas",
            &[("janelas", &censo.len().to_string()), ("cortadas", &cortadas.to_string())],
        )
    } else {
        tr("janela.abertasTexto", &[("janelas", &censo.len().to_string())])
    };
    Ok(Saida::nova(saida, Vista::Sistema { linhas: cartao_de_janelas(&censo, cortadas) }))
}

/// As janelas nomeadas de uma vez, para a recusa poder ser corrigida sem novo censo.
fn nomes(censo: &[Janela]) -> String {
    censo
        .iter()
        .take(12)
        .enumerate()
        .map(|(i, j)| j.rotulo(i + 1))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Um ato sobre a janela nomeada. `porta` são os atos que aquela ferramenta pode
/// executar — a lista do catálogo, não uma inferência do que a frase pediu.
pub fn ato_pelo(canal: &dyn Painel, args: &Map<String, Value>, porta: &[Ato]) -> Result<Saida> {
    let dito = obrigatorio(args, "janela")?;
    let pedido = obrigatorio(args, "ato")?;
    let lista = porta.iter().map(|a| a.nome()).collect::<Vec<_>>().join(", ");
    let Some(ato) = Ato::de_palavra(&pedido) else {
        bail!(tr("erros.janelaAtoInvalido", &[("nome", &pedido), ("lista", &lista)]));
    };
    if !porta.contains(&ato) {
        // A palavra existe, mas é da outra porta. Dizer «não existe o ato fechar» seria
        // mentira, e executá-lo seria abrir a porta destrutiva pelo portão comum.
        let outra = if porta.contains(&Ato::Fechar) { "organizar_janela" } else { "fechar_janela" };
        bail!(tr(
            "erros.janelaAtoForaPorta",
            &[("nome", ato.nome()), ("ferramenta", outra), ("lista", &lista)]
        ));
    }
    // O corte vem antes da escolha de propósito: o número que a pessoa leu é o número
    // que ela pode dizer, e uma janela escondida do cartão não pode ser alcançada por ele.
    let (antes, _) = recortar(&canal.censo().map_err(motivo)?);
    if antes.is_empty() {
        bail!("{}", tr("erros.janelaCensoVazio", &[]));
    }
    let i = match escolher(&antes, &dito) {
        Escolha::Um(i) => i,
        Escolha::Nenhum => {
            bail!(tr("erros.janelaSemAlvo", &[("nome", &dito), ("lista", &nomes(&antes))]))
        }
        Escolha::Varias(indices) => {
            let candidatas: Vec<String> =
                indices.iter().map(|i| antes[*i].rotulo(i + 1)).collect();
            bail!(tr(
                "erros.janelaAmbigua",
                &[("nome", &dito), ("lista", &candidatas.join(" | "))]
            ));
        }
    };
    let alvo = antes[i].clone();
    let (id, rotulo) = (alvo.id, alvo.rotulo(i + 1));
    canal.ato(ato, id).map_err(motivo)?;
    // Reler depois de escrever é a única forma de dizer o que a máquina mostra: uma
    // janela fechada sai da lista, uma que abriu um «salvar?» continua exatamente nela.
    let (depois, cortadas) = recortar(&canal.censo().map_err(motivo)?);
    let janelas = depois.len().to_string();
    let sobrevivente = depois.iter().position(|j| j.id == id);
    let texto = match sobrevivente {
        Some(posi) => {
            let viva = &depois[posi];
            tr(
                "janela.atoTexto",
                &[
                    ("ato", ato.nome()),
                    ("janela", &viva.rotulo(posi + 1)),
                    ("estado", viva.estado.palavra()),
                    ("foco", &tr(if viva.em_foco { "janela.sim" } else { "janela.nao" }, &[])),
                    ("janelas", &janelas),
                ],
            )
        }
        None if ato == Ato::Fechar => tr(
            "janela.fechadaTexto",
            &[("janela", &rotulo), ("janelas", &janelas)],
        ),
        None => tr(
            "janela.sumiuTexto",
            &[("ato", ato.nome()), ("janela", &rotulo), ("janelas", &janelas)],
        ),
    };
    Ok(Saida::nova(texto, Vista::Sistema { linhas: cartao_de_janelas(&depois, cortadas) }))
}

// ---------------------------------------------------------------------------
// O catálogo e o despacho
// ---------------------------------------------------------------------------

pub fn ferramentas() -> Vec<Ferramenta> {
    use ToolEffect::{Destructive, Mutating, ReadOnly};
    vec![
        // Olhar a lista não muda nada: é a única porta daqui que um turno em Plano usa.
        ferramenta_de("janelas_abertas", "janelasAbertas", ReadOnly, json!({}), &[]),
        ferramenta_de(
            "organizar_janela",
            "organizarJanela",
            Mutating,
            json!({
                "janela": campo("string", "janela"),
                "ato": campo("string", "atoJanela"),
            }),
            &["janela", "ato"],
        ),
        // Fechar é `Destructive` e não `Mutating` pelo que fica pelo caminho: um
        // documento não salvo morre com a janela, e o turno que fechou não tem como
        // abri-lo de novo. É a mesma régua de `apagar` e de `travar_tela`.
        ferramenta_de(
            "fechar_janela",
            "fecharJanela",
            Destructive,
            json!({
                "janela": campo("string", "janela"),
                "ato": campo("string", "atoFechar"),
            }),
            &["janela", "ato"],
        ),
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

pub fn executar(nome: &str, args: &Map<String, Value>) -> Result<Saida> {
    executar_pelo(&Nativo, nome, args)
}

/// O despacho pelas mesmas razões de `controle::executar_pelo`: o `Painel` entra como
/// argumento para que os testes escrevam num espelho e nunca mexam nas janelas de quem
/// corre a suíte.
pub fn executar_pelo(canal: &dyn Painel, nome: &str, args: &Map<String, Value>) -> Result<Saida> {
    match nome {
        "janelas_abertas" => abertas_pelo(canal),
        "organizar_janela" => ato_pelo(canal, args, Ato::organizar()),
        "fechar_janela" => ato_pelo(canal, args, Ato::fechar()),
        outra => unreachable!("{outra} não é ferramenta de janela"),
    }
}

// ---------------------------------------------------------------------------
// O Windows de verdade
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod nativo {
    use super::{Ato, Estado, Janela, MAX_JANELAS, Motivo, Painel, ESPERA_FECHO, PASSO_FECHO};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging as wm;

    /// Uma janela só entra no censo se ela é o que a pessoa veria na barra de tarefas:
    /// visível, com título e sem o estilo de ferramenta. Um overlay de um pixel de um
    /// utilitário não é «uma janela aberta», e listá-lo faria o censo dizer uma coisa e
    /// a tela mostrar outra.
    fn enderecavel(hwnd: HWND) -> bool {
        // SAFETY: chamadas de API com o handle que a própria EnumWindows entregou.
        unsafe {
            if !wm::IsWindowVisible(hwnd).as_bool() {
                return false;
            }
            let extra = wm::GetWindowLongPtrW(hwnd, wm::GWL_EXSTYLE);
            let ferramenta = extra & (wm::WS_EX_TOOLWINDOW.0 as isize) != 0;
            let barra = extra & (wm::WS_EX_APPWINDOW.0 as isize) != 0;
            if ferramenta && !barra {
                return false;
            }
            !titulo(hwnd).is_empty()
        }
    }

    /// SAFETY: chamado só por `EnumWindows`, com o `LPARAM` que `enumerar` passou — um
    /// `*mut Vec<HWND>` vivo nesta pilha.
    unsafe extern "system" fn ajuntar(hwnd: HWND, dados: LPARAM) -> windows::core::BOOL {
        let lista = unsafe { &mut *(dados.0 as *mut Vec<HWND>) };
        if lista.len() >= MAX_JANELAS {
            // A cota é checada aqui e não depois: `EnumWindows` anda a pilha inteira do
            // z-order, e parar na cota é o motivo de o cartão dizer «foram cortadas» em
            // vez de medir trezentas janelas para mostrar quarenta.
            return false.into();
        }
        if enderecavel(hwnd) {
            lista.push(hwnd);
        }
        true.into()
    }

    /// O censo cru de handles. `EnumWindows` devolve erro quando a enumeração parou — o
    /// mesmo motivo que faz uma lista cortada ser recusada e não um censo menor.
    fn enumerar() -> std::result::Result<Vec<HWND>, Motivo> {
        let mut lista: Vec<HWND> = Vec::new();
        // SAFETY: o callback escreve só no vetor desta pilha, e `EnumWindows` o chama
        // no mesmo fio, antes de devolver.
        let resultado =
            unsafe { wm::EnumWindows(Some(ajuntar), LPARAM(core::ptr::addr_of_mut!(lista) as isize)) };
        // O `Err` daqui é o BOOL falso do Windows, e ele aparece nos dois casos: quando o
        // callback devolve falso — a cota, que é o motivo escolhido — e quando a
        // enumeração falha de verdade. A API não separa os dois, então a separação é
        // feita pelo que a cota promete: um censo cheio é a parada pedida, um censo curto
        // sem ter batido nela é a máquina dizendo que não conseguiu andar.
        if resultado.is_err() && lista.len() < MAX_JANELAS {
            return Err("EnumWindows interrompeu a enumeração".to_string());
        }
        Ok(lista)
    }

    /// O título da janela. Vazio é a janela sem nome, que não é nomeável e fica de fora.
    fn titulo(hwnd: HWND) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: `GetWindowTextW` escreve no slice que recebeu e devolve quantos
        // caracteres copiou; o valor é a cota do próprio slice.
        let copiados = unsafe { wm::GetWindowTextW(hwnd, &mut buf) };
        if copiados <= 0 {
            return String::new();
        }
        let tomados = (copiados as usize).min(buf.len());
        String::from_utf16_lossy(&buf[..tomados])
    }

    /// O nome curto do executável da janela. `None` quando o processo não é legível —
    /// protegido, de outro usuário, ou já encerrado — e isso é dito como ausência no
    /// cartão, em vez de inventado a partir do título.
    fn aplicativo(processo: u32) -> Option<String> {
        // SAFETY: o direito pedido é só o de consultar o nome; o handle é fechado em
        // qualquer caminho de saída daqui.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, processo) }
            .ok()?;
        let mut buf = [0u16; 260];
        let mut tamanho = buf.len() as u32;
        // SAFETY: o PWSTR aponta para o buffer abaixo e `tamanho` é a cota dele na
        // entrada e sai como o comprimento escrito.
        let lido = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut tamanho,
            )
        };
        // SAFETY: handle obtido três linhas acima, nesta mesma função.
        let _ = unsafe { CloseHandle(handle) };
        if lido.is_err() {
            return None;
        }
        let tomados = (tamanho as usize).min(buf.len());
        let caminho = String::from_utf16_lossy(&buf[..tomados]);
        let ultimo = caminho.rsplit(['\\', '/']).next().unwrap_or("");
        let sem_extensao = super::nome_do_aplicativo(ultimo);
        (!sem_extensao.is_empty()).then_some(sem_extensao)
    }

    /// O estado lido do Windows, e não deduzido do último ato pedido.
    fn estado(hwnd: HWND) -> Estado {
        // SAFETY: chamadas de leitura com o handle da enumeração.
        unsafe {
            if wm::IsIconic(hwnd).as_bool() {
                Estado::Minimizada
            } else if wm::IsZoomed(hwnd).as_bool() {
                Estado::Maximizada
            } else {
                Estado::Normal
            }
        }
    }

    /// Manda o `ShowWindow` e confere pela API o resultado do pedido. O BOOL que
    /// `ShowWindow` devolve é o estado de visibilidade *anterior* da janela, e não um
    /// sucesso do ato — ler aquilo como resposta seria perguntar uma coisa e conferir
    /// outra. A confirmação vem do `confere`, que relê a janela depois da escrita.
    fn mostrar(
        hwnd: HWND,
        ato: Ato,
        comando: wm::SHOW_WINDOW_CMD,
        confere: impl Fn(HWND) -> bool,
    ) -> std::result::Result<(), Motivo> {
        // SAFETY: handle conferido pelo chamador.
        unsafe {
            let _ = wm::ShowWindow(hwnd, comando);
        }
        if confere(hwnd) {
            return Ok(());
        }
        Err(format!("a janela não aceitou o ato «{}»", ato.nome()))
    }

    impl Painel for super::Nativo {
        fn censo(&self) -> std::result::Result<Vec<Janela>, Motivo> {
            // SAFETY: `GetForegroundWindow` não recebe argumento e devolve um handle.
            let foco = unsafe { wm::GetForegroundWindow() };
            let mut saida = Vec::new();
            for hwnd in enumerar()? {
                let mut processo = 0u32;
                // SAFETY: escreve no inteiro desta pilha; o identificador de fio é o que
                // a API pede e não nos interessa, então vai `None`.
                unsafe {
                    wm::GetWindowThreadProcessId(hwnd, Some(core::ptr::addr_of_mut!(processo)));
                }
                saida.push(Janela {
                    id: hwnd.0 as usize,
                    titulo: titulo(hwnd),
                    aplicativo: aplicativo(processo).unwrap_or_default(),
                    estado: estado(hwnd),
                    em_foco: !foco.0.is_null() && foco == hwnd,
                });
            }
            Ok(saida)
        }

        fn ato(&self, ato: Ato, id: usize) -> std::result::Result<(), Motivo> {
            let hwnd = HWND(id as *mut core::ffi::c_void);
            // A janela pode ter morrido entre o censo que a pessoa viu e este ato — é o
            // que acontece com um vídeo que terminou sozinha.
            // SAFETY: `IsWindow` aceita qualquer valor; handle inválido devolve falso.
            if !(unsafe { wm::IsWindow(Some(hwnd)) }).as_bool() {
                return Err("essa janela já não existe na área de trabalho".to_string());
            }
            match ato {
                Ato::Focar => {
                    // Uma janela minimizada não aceita foco: primeiro ela volta, depois
                    // ela vem à frente — a mesma ordem de um clique na barra de tarefas.
                    // Os dois BOOLs são o estado anterior da janela, e não o resultado do
                    // pedido: o que responde aqui é o foco relêdo logo abaixo.
                    // SAFETY: handle conferido logo acima.
                    unsafe {
                        if wm::IsIconic(hwnd).as_bool() {
                            let _ = wm::ShowWindow(hwnd, wm::SW_RESTORE);
                        }
                        let _ = wm::SetForegroundWindow(hwnd);
                    }
                    // O retorno de `SetForegroundWindow` é uma dica do momento; o foco
                    // relido é o fato, porque o Windows segura o foco sem avisar.
                    // SAFETY: leitura de foco, sem argumento.
                    if unsafe { wm::GetForegroundWindow() } != hwnd {
                        return Err(
                            "o Windows manteve o foco em outra janela (bloqueio de troca de foco)"
                                .to_string(),
                        );
                    }
                    Ok(())
                }
                Ato::Minimizar => mostrar(hwnd, ato, wm::SW_MINIMIZE, |h| unsafe {
                    wm::IsIconic(h).as_bool()
                }),
                Ato::Maximizar => mostrar(hwnd, ato, wm::SW_MAXIMIZE, |h| unsafe {
                    wm::IsZoomed(h).as_bool()
                }),
                Ato::Restaurar => mostrar(hwnd, ato, wm::SW_RESTORE, |h| unsafe {
                    !wm::IsIconic(h).as_bool() && !wm::IsZoomed(h).as_bool()
                }),
                Ato::Fechar => {
                    // `WM_CLOSE` é o que o clique no X manda: o aplicativo decide, pode
                    // salvar e pode recusar. Matar o processo faria as janelas sumirem do
                    // mesmo jeito e perderia o documento aberto.
                    // SAFETY: handle válido e mensagem de três argumentos da própria API.
                    unsafe {
                        wm::PostMessageW(
                            Some(hwnd),
                            wm::WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        )
                        .map_err(|e| format!("PostMessageW(WM_CLOSE): {e}"))?;
                    }
                    // A mensagem é assíncrona: espera delimitada pela janela sumir. O que
                    // não sumir é dito pelo censo relido como «ainda aberta», que é a
                    // verdade — muitas vezes porque apareceu um diálogo de «salvar?».
                    let inicio = std::time::Instant::now();
                    while inicio.elapsed() < ESPERA_FECHO {
                        // SAFETY: leitura de validade do handle.
                        if !(unsafe { wm::IsWindow(Some(hwnd)) }).as_bool() {
                            return Ok(());
                        }
                        std::thread::sleep(PASSO_FECHO);
                    }
                    Ok(())
                }
            }
        }
    }
}

#[cfg(not(windows))]
impl Painel for Nativo {
    fn censo(&self) -> std::result::Result<Vec<Janela>, Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }

    fn ato(&self, _ato: Ato, _id: usize) -> std::result::Result<(), Motivo> {
        Err(SEM_PLATAFORMA.to_string())
    }
}

#[cfg(not(windows))]
const SEM_PLATAFORMA: &str = "este sistema não tem as janelas do Windows";

#[cfg(test)]
mod testes {
    use super::*;
    use std::cell::RefCell;

    /// O painel de teste. As janelas vivem num vetor desta pilha: nenhum teste deste
    /// módulo toca na área de trabalho de quem corre a suíte, que é uma máquina com
    /// jogo em tela cheia e transmissão no ar.
    struct Espelho {
        janelas: RefCell<Vec<Janela>>,
        pedidos: RefCell<Vec<String>>,
        /// A resposta crua do Windows recusando — o motivo tem de aparecer na recusa.
        recusa: RefCell<Option<&'static str>>,
        /// O aplicativo que recebe o fecho e continua na área de trabalho. Um «salvar?»
        /// aberto é exatamente isso, e o cartão tem de dizer que a janela está lá.
        ignora_fecho: bool,
        /// O Windows que segura o foco: o pedido de focar chega e a frente não muda, que
        /// é o bloqueio de troca de foco de um jogo em tela cheia.
        prende_foco: bool,
    }

    impl Espelho {
        fn novo(janelas: Vec<Janela>) -> Self {
            Self {
                janelas: RefCell::new(janelas),
                pedidos: RefCell::new(Vec::new()),
                recusa: RefCell::new(None),
                ignora_fecho: false,
                prende_foco: false,
            }
        }

        /// Um censo com `quantas` janelas, de títulos e aplicativos sem dígito nenhum:
        /// assim um número citado numa asserção só pode vir de quem conta.
        fn cheio(quantas: usize) -> Self {
            let palavras = [
                "Diário", "Relatório", "Navegador", "Editor", "Terminal", "Música", "Mapas",
                "Cartas",
            ];
            let janelas = (0..quantas)
                .map(|i| {
                    let titulo = palavras[i % palavras.len()];
                    let aplicativo = format!("app{i}");
                    Janela {
                        id: 100 + i,
                        titulo: titulo.into(),
                        aplicativo,
                        estado: Estado::Normal,
                        em_foco: i == 0,
                    }
                })
                .collect();
            Self::novo(janelas)
        }

        fn com_fecho_lento(mut self) -> Self {
            self.ignora_fecho = true;
            self
        }

        fn segurando_foco(mut self) -> Self {
            self.prende_foco = true;
            self
        }

        fn pedir_recusa(&self, motivo: &'static str) {
            *self.recusa.borrow_mut() = Some(motivo);
        }

        fn pedidos(&self) -> Vec<String> {
            self.pedidos.borrow().clone()
        }

        /// Quantos censos o espelho respondeu — a prova de que o cartão veio de uma
        /// leitura depois do ato, e não da lista antes dele.
        fn censos(&self) -> usize {
            self.pedidos.borrow().iter().filter(|p| **p == "censo").count()
        }
    }

    impl Painel for Espelho {
        fn censo(&self) -> std::result::Result<Vec<Janela>, Motivo> {
            self.pedidos.borrow_mut().push("censo".into());
            if let Some(motivo) = *self.recusa.borrow() {
                return Err(motivo.to_string());
            }
            Ok(self.janelas.borrow().clone())
        }

        fn ato(&self, ato: Ato, id: usize) -> std::result::Result<(), Motivo> {
            self.pedidos.borrow_mut().push(format!("ato({}, {id})", ato.nome()));
            if let Some(motivo) = *self.recusa.borrow() {
                return Err(motivo.to_string());
            }
            let mut lista = self.janelas.borrow_mut();
            let Some(posi) = lista.iter().position(|j| j.id == id) else {
                return Err("essa janela já não existe na área de trabalho".to_string());
            };
            match ato {
                Ato::Focar => {
                    if self.prende_foco {
                        return Err(
                            "o Windows manteve o foco em outra janela (bloqueio de troca de foco)"
                                .to_string(),
                        );
                    }
                    for j in lista.iter_mut() {
                        j.em_foco = j.id == id;
                    }
                    if lista[posi].estado == Estado::Minimizada {
                        lista[posi].estado = Estado::Normal;
                    }
                }
                Ato::Minimizar => {
                    lista[posi].estado = Estado::Minimizada;
                    // Minimizar tira a janela da frente: o foco vai embora junto, e é o
                    // censo relido que tem de mostrar isso.
                    for j in lista.iter_mut() {
                        j.em_foco = false;
                    }
                }
                Ato::Maximizar => {
                    lista[posi].estado = Estado::Maximizada;
                    for j in lista.iter_mut() {
                        j.em_foco = j.id == id;
                    }
                }
                Ato::Restaurar => {
                    lista[posi].estado = Estado::Normal;
                    for j in lista.iter_mut() {
                        j.em_foco = j.id == id;
                    }
                }
                Ato::Fechar => {
                    if self.ignora_fecho {
                        return Ok(());
                    }
                    lista.remove(posi);
                }
            }
            Ok(())
        }
    }

    fn mapa(valor: Value) -> Map<String, Value> {
        valor.as_object().expect("objeto").clone()
    }

    fn janela(id: usize, titulo: &str, aplicativo: &str) -> Janela {
        Janela { id, titulo: titulo.into(), aplicativo: aplicativo.into(), estado: Estado::Normal, em_foco: false }
    }

    /// As linhas do cartão como `(rótulo, valor)`, para o teste falar com o número e não
    /// com a formatação de quem desenha.
    fn linhas(saida: &Saida) -> Vec<(String, String)> {
        match &saida.vista {
            Vista::Sistema { linhas } => {
                linhas.iter().map(|l| (l.rotulo.clone(), l.valor.clone())).collect()
            }
            outra => panic!("cartão de sistema esperado, veio {outra:?}"),
        }
    }

    fn linha(saida: &Saida, rotulo: &str) -> Option<String> {
        linhas(saida).into_iter().find(|(r, _)| r == rotulo).map(|(_, v)| v)
    }

    /// Uma janela legível de um censo de teste, sem depender da ordem que o Windows daria.
    fn tres() -> Vec<Janela> {
        vec![
            janela(11, "Diário", "editor"),
            Janela { em_foco: true, ..janela(12, "Relatório", "planilha") },
            janela(13, "Música", "leitor"),
        ]
    }

    // -- escolher -----------------------------------------------------------

    #[test]
    fn um_numero_dito_e_o_numero_impresso_no_cartao() {
        let censo = tres();
        assert_eq!(escolher(&censo, "2"), Escolha::Um(1));
        assert_eq!(escolher(&censo, "3"), Escolha::Um(2));
        // Zero e além do fim não têm tradução para índice: escolher por conta própria
        // o que a pessoa não viu seria o assistente adivinhando a janela de alguém.
        assert_eq!(escolher(&censo, "0"), Escolha::Nenhum);
        assert_eq!(escolher(&censo, "4"), Escolha::Nenhum);
    }

    #[test]
    fn as_palavras_de_foco_apontam_para_a_janela_que_o_windows_diz_em_foco() {
        let censo = tres();
        for dita in ["esta", "atual", "foco", "em foco", "this"] {
            assert_eq!(escolher(&censo, dita), Escolha::Um(1), "{dita} não achou a em foco");
        }
        // Nenhuma em foco não é «a primeira»: é nenhuma.
        let sem_foco: Vec<Janela> = censo.iter().cloned().map(|mut j| { j.em_foco = false; j }).collect();
        assert_eq!(escolher(&sem_foco, "esta"), Escolha::Nenhum);
    }

    #[test]
    fn um_titulo_dito_por_inteiro_nao_disputa_com_um_trecho() {
        let censo = vec![
            janela(21, "Notas", "editor"),
            janela(22, "Notas de ontem", "editor"),
            janela(23, "Outra coisa", "navegador"),
        ];
        // «Notas» existe por inteiro, então é ela — e não as duas que contêm a palavra,
        // que é o que a mesma letra devolve quando não há título igual a dizer.
        assert_eq!(escolher(&censo, "Notas"), Escolha::Um(0));
        assert_eq!(escolher(&censo, "ota"), Escolha::Varias(vec![0, 1]));
        // Um trecho que só uma tem escolhe essa uma.
        assert_eq!(escolher(&censo, "de ontem"), Escolha::Um(1));
    }

    #[test]
    fn escolher_nao_depende_de_acento_nem_de_caixa() {
        let censo = vec![janela(31, "Configuração do motor", "ajuste"), janela(32, "Diário", "editor")];
        for dita in ["configuração do motor", "CONFIGURACAO DO MOTOR", "configuracao do motor"] {
            assert_eq!(escolher(&censo, dita), Escolha::Um(0), "{dita}");
        }
    }

    #[test]
    fn o_aplicativo_casa_por_prefixo_e_nao_por_trecho_solto() {
        // O prefixo é o que separa «chama o notepad» de «acha qualquer janela que tenha
        // essas letras no nome»: `notepad.exe` começa com "note", e um trecho livre
        // acharia também `meunotebook`, que é outra janela e outro trabalho.
        let censo = vec![janela(41, "Sem título", "notepad"), janela(42, "Agenda", "meunotebook")];
        for dita in ["note", "notep", "notepad"] {
            assert_eq!(escolher(&censo, dita), Escolha::Um(0), "{dita}");
        }
        assert_eq!(escolher(&censo, "meunotebook"), Escolha::Um(1));
        // Trecho do meio não é prefixo de nada: a recusa é a resposta, e não a janela
        // mais parecida.
        assert_eq!(escolher(&censo, "book"), Escolha::Nenhum);
        assert_eq!(escolher(&censo, "ote"), Escolha::Nenhum);
    }

    #[test]
    fn um_nome_que_casa_com_mais_de_uma_nao_escolhe_nenhuma() {
        let censo = vec![janela(51, "Chrome", "chrome"), janela(52, "Chrome", "chrome")];
        assert_eq!(escolher(&censo, "Chrome"), Escolha::Varias(vec![0, 1]));
    }

    #[test]
    fn o_dito_vazio_nao_e_a_janela_em_foco() {
        // Tratar o vazio como «esta» escreveria numa janela que ninguém pediu.
        assert_eq!(escolher(&tres(), ""), Escolha::Nenhum);
        assert_eq!(escolher(&tres(), "   "), Escolha::Nenhum);
    }

    #[test]
    fn o_rotulo_do_cartao_numer_e_e_a_janela_aplicativo() {
        let com = janela(61, "Diário", "editor");
        assert_eq!(com.rotulo(3), "3. Diário — editor");
        // Janela de sistema protegida não tem aplicativo legível; a linha não pode sair
        // com um traço pendurado.
        let sem = janela(62, "Gerenciador", "");
        assert_eq!(sem.rotulo(1), "1. Gerenciador");
    }

    // -- o censo ------------------------------------------------------------

    #[test]
    fn o_censo_numero_cada_janela_e_nao_toca_na_maquina() {
        let espelho = Espelho::novo(tres());
        let saida = abertas_pelo(&espelho).expect("ler a área de trabalho");
        assert_eq!(espelho.pedidos(), ["censo"], "o censo escreveu na máquina");
        assert_eq!(saida.texto.matches('3').count(), 1, "{}", saida.texto);
        assert_eq!(
            linhas(&saida),
            [
                ("1. Diário — editor".to_string(), "normal".to_string()),
                ("2. Relatório — planilha".to_string(), format!("normal · {}", tr("janela.sim", &[]))),
                ("3. Música — leitor".to_string(), "normal".to_string()),
            ]
        );
    }

    #[test]
    fn o_censo_curto_diz_quem_ficou_fora_em_vez_de_parecer_completo() {
        let espelho = Espelho::cheio(MAX_JANELAS + 3);
        let saida = abertas_pelo(&espelho).expect("ler a área de trabalho");
        let cartao = linhas(&saida);
        assert_eq!(cartao.len(), MAX_JANELAS + 1, "o cartão não cortou na cota");
        assert_eq!(cartao.last().expect("linha da sobra").0, tr("janela.foramCortadas", &[]));
        assert_eq!(cartao.last().expect("linha da sobra").1, "3");
        assert!(saida.texto.contains(&3.to_string()), "{}", saida.texto);
        assert!(saida.texto.contains(&MAX_JANELAS.to_string()), "o cartão não contou o que mostrou");
    }

    #[test]
    fn um_numero_fora_do_cartao_nao_alcancia_a_janela_escondida() {
        // O corte vem antes da escolha de propósito: a janela existe no censo cru, mas o
        // cartão nunca a mostrou, então o número dela não pode ser obedecido.
        let espelho = Espelho::cheio(MAX_JANELAS + 1);
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": (MAX_JANELAS + 1).to_string(), "ato": "minimizar" })),
            Ato::organizar(),
        )
        .expect_err("um número que o cartão não imprimiu não é um alvo");
        assert!(espelho.pedidos().iter().all(|p| p == "censo"), "{:?}", espelho.pedidos());
        assert!(format!("{erro:#}").contains(&(MAX_JANELAS + 1).to_string()), "{erro:#}");
    }

    // -- os atos ------------------------------------------------------------

    #[test]
    fn o_cartao_devolve_o_estado_medido_depois_do_ato() {
        // A janela em foco perde o foco ao minimizar: se o cartão repetisse o pedido, diria
        // «minimizada · em foco» — um estado que a máquina não tem.
        let espelho = Espelho::novo(tres());
        let saida = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "2", "ato": "minimizar" })),
            Ato::organizar(),
        )
        .expect("minimizar");
        assert_eq!(espelho.censos(), 2, "o cartão não relê a área de trabalho depois de escrever");
        assert_eq!(espelho.pedidos(), ["censo", "ato(minimizar, 12)", "censo"]);
        assert_eq!(linha(&saida, "2. Relatório — planilha").as_deref(), Some("minimizada"));
        assert!(saida.texto.contains("minimizada"), "{}", saida.texto);
    }

    #[test]
    fn cada_ato_da_porta_reversivel_pousa_no_estado_que_a_maquina_mostra() {
        for (ato, esperado) in [
            (Ato::Minimizar, "minimizada"),
            (Ato::Maximizar, "maximizada"),
            (Ato::Restaurar, "normal"),
        ] {
            let espelho = Espelho::novo(tres());
            let saida = ato_pelo(
                &espelho,
                &mapa(json!({ "janela": "1", "ato": ato.nome() })),
                Ato::organizar(),
            )
            .expect("ato reversível");
            let cartao = linha(&saida, "1. Diário — editor").expect("a janela atuada está no cartão");
            assert!(cartao.starts_with(esperado), "{ato:?} pousou em «{cartao}»: {}", saida.texto);
            assert!(saida.texto.contains(esperado), "o texto não disse o estado lido: {}", saida.texto);
        }
    }

    #[test]
    fn focar_a_janela_minimizada_devolve_a_janela_para_a_frente() {
        let espelho = Espelho::novo(vec![
            Janela { estado: Estado::Minimizada, ..janela(71, "Diário", "editor") },
            Janela { em_foco: true, ..janela(72, "Música", "leitor") },
        ]);
        let saida = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "Diário", "ato": "trazer" })),
            Ato::organizar(),
        )
        .expect("focar por título");
        assert_eq!(
            linha(&saida, "1. Diário — editor").as_deref(),
            Some(&format!("normal · {}", tr("janela.sim", &[]))[..]),
            "a janela voltou sem vir à frente: {}",
            saida.texto
        );
    }

    #[test]
    fn a_janela_que_fecha_sai_do_cartao_e_a_contagem_e_a_que_ficou() {
        let espelho = Espelho::novo(tres());
        let saida = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "fechar" })),
            Ato::fechar(),
        )
        .expect("fechar");
        // As duas que sobram remontam os números: o cartão é o estado da máquina, não o
        // censo congelado que a pessoa viu antes.
        assert_eq!(linhas(&saida).len(), 2);
        assert_eq!(linhas(&saida)[0].0, "1. Relatório — planilha");
        // O estado não aparece em nenhum dos dois textos: uma janela que saiu da lista não
        // tem estado a anunciar, e a frase dita é a de fecho, não a de ato cumprido.
        for estado in [Estado::Minimizada, Estado::Normal, Estado::Maximizada] {
            assert!(!saida.texto.contains(estado.palavra()), "{}", saida.texto);
        }
        assert!(saida.texto.contains("Diário"), "a recusa não disse qual janela: {}", saida.texto);
        assert!(saida.texto.contains('2'), "a contagem não é a janela relida: {}", saida.texto);
        assert!(!saida.texto.contains('3'), "{}", saida.texto);
    }

    #[test]
    fn a_janela_que_ignora_o_fecho_continua_no_cartao() {
        // `WM_CLOSE` é um pedido: um documento não salvo segura a janela aberta, e dizer
        // «fechou» nesse caso seria o assistente contando um fecho que não houve.
        let espelho = Espelho::novo(tres()).com_fecho_lento();
        let saida = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "fechar" })),
            Ato::fechar(),
        )
        .expect("o fecho foi pedido");
        assert_eq!(linhas(&saida).len(), 3, "a janela sumiu do cartão sem sumir da máquina");
        assert!(linha(&saida, "1. Diário — editor").is_some());
        assert!(saida.texto.contains("fechar"), "{}", saida.texto);
        assert!(saida.texto.contains("Diário"), "{}", saida.texto);
    }

    #[test]
    fn a_recusa_do_windows_cita_o_motivo_cru_e_nao_faz_cartao() {
        let espelho = Espelho::novo(tres()).segurando_foco();
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "focar" })),
            Ato::organizar(),
        )
        .expect_err("o Windows segurou o foco");
        let texto = format!("{erro:#}");
        assert!(texto.contains("bloqueio de troca de foco"), "{texto}");
        assert_eq!(espelho.pedidos(), ["censo", "ato(focar, 11)"], "releu depois de um ato recusado");
    }

    #[test]
    fn a_porta_reversivel_nao_deixa_fechar_entrar() {
        // A palavra existe, mas é da porta destrutiva. Executá-la aqui seria abrir o ato
        // sem volta pelo portão que o modo Auto libera em silêncio.
        let espelho = Espelho::novo(tres());
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "fechar" })),
            Ato::organizar(),
        )
        .expect_err("«fechar» não é ato de organizar");
        assert!(espelho.pedidos().is_empty(), "{:?}", espelho.pedidos());
        let texto = format!("{erro:#}");
        assert!(texto.contains("fechar_janela"), "a recusa não disse onde o ato mora: {texto}");
        assert!(texto.contains("focar"), "a recusa não listou os atos daqui: {texto}");
    }

    #[test]
    fn a_porta_destrutiva_nao_aceita_ato_de_organizar() {
        let espelho = Espelho::novo(tres());
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "minimizar" })),
            Ato::fechar(),
        )
        .expect_err("«minimizar» não é ato de fechar");
        assert!(espelho.pedidos().is_empty(), "{:?}", espelho.pedidos());
        let texto = format!("{erro:#}");
        assert!(texto.contains("organizar_janela"), "a recusa não disse onde o ato mora: {texto}");
    }

    #[test]
    fn uma_palavra_de_ato_que_nao_existe_lista_os_atos_da_porta() {
        for porta in [Ato::organizar(), Ato::fechar()] {
            let espelho = Espelho::novo(tres());
            let erro = ato_pelo(
                &espelho,
                &mapa(json!({ "janela": "1", "ato": "desaparecer" })),
                porta,
            )
            .expect_err("ninguém sabe o que é «desaparecer»");
            assert!(
                espelho.pedidos().iter().all(|p| p == "censo"),
                "escreveu com um ato que não existe: {:?}",
                espelho.pedidos()
            );
            let texto = format!("{erro:#}");
            assert!(texto.contains("desaparecer"), "a recusa não citou a palavra dita: {texto}");
            for ato in porta {
                assert!(texto.contains(ato.nome()), "a recusa esqueceu «{}»: {texto}", ato.nome());
            }
        }
    }

    #[test]
    fn o_censo_vazio_recusa_em_vez_de_dizer_que_nada_casa() {
        let espelho = Espelho::novo(Vec::new());
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "minimizar" })),
            Ato::organizar(),
        )
        .expect_err("sem janela não há ato");
        assert_eq!(espelho.pedidos(), ["censo"], "{:?}", espelho.pedidos());
        // As duas recusas têm de ser distinguíveis sem ler idioma: a de área de trabalho
        // vazia não cita número de janela nenhum, porque não havia o que numerar.
        let texto = format!("{erro:#}");
        assert!(
            !texto.chars().any(|c| c.is_ascii_digit()),
            "a recusa citou um alvo que não existe: {texto}"
        );
    }

    #[test]
    fn o_alvo_ambiguo_recusa_e_numera_as_candidatas() {
        let espelho = Espelho::novo(vec![
            janela(81, "Chrome", "chrome"),
            janela(82, "Chrome — nova aba", "chrome"),
        ]);
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "chrome", "ato": "minimizar" })),
            Ato::organizar(),
        )
        .expect_err("duas janelas do Chrome não têm resposta certa");
        assert!(
            espelho.pedidos().iter().all(|p| p == "censo"),
            "escolheu uma das duas por conta própria: {:?}",
            espelho.pedidos()
        );
        let texto = format!("{erro:#}");
        assert!(texto.contains("1. Chrome") && texto.contains("2. Chrome — nova aba"), "{texto}");
    }

    #[test]
    fn faltando_o_alvo_a_recusa_nomeia_o_campo() {
        let espelho = Espelho::novo(tres());
        for (args, campo) in [
            (json!({ "ato": "minimizar" }), "janela"),
            (json!({ "janela": "1" }), "ato"),
            (json!({}), "janela"),
        ] {
            let erro = ato_pelo(&espelho, &mapa(args), Ato::organizar())
                .expect_err("{campo} é obrigatório");
            assert!(espelho.pedidos().is_empty(), "{:?}", espelho.pedidos());
            assert!(format!("{erro:#}").contains(campo), "{erro:#}");
        }
    }

    // -- o catálogo e o despacho ---------------------------------------------

    #[test]
    fn cada_porta_despacha_pelo_proprio_nome() {
        for (nome, args) in [
            ("janelas_abertas", json!({})),
            ("organizar_janela", json!({ "janela": "1", "ato": "maximizar" })),
            ("fechar_janela", json!({ "janela": "1", "ato": "fecha" })),
        ] {
            let espelho = Espelho::cheio(3);
            let saida = executar_pelo(&espelho, nome, &mapa(args)).expect("a porta despacha");
            assert!(!saida.texto.is_empty(), "{nome} devolveu vazio");
            assert!(!saida.erro, "{nome} = {:?}", saida.texto);
        }
    }

    #[test]
    fn as_tres_portas_sao_as_que_o_modulo_declara() {
        let nomes: Vec<&str> = ferramentas().iter().map(|f| f.nome).collect();
        assert_eq!(nomes, FERRAMENTAS.to_vec());
    }

    #[test]
    fn o_esquema_de_cada_porta_e_o_que_a_porta_obedece() {
        // O modelo não vê o `porta.contains` do despacho: ele vê o esquema. Se as duas
        // listas divergirem, o pedido mais honesto chega numa recusa — e a pior divergência
        // possível é o esquema da porta reversível anunciar o ato sem volta.
        let cada = ferramentas();
        for (nome, porta) in [("organizar_janela", Ato::organizar()), ("fechar_janela", Ato::fechar())]
        {
            let f = cada.iter().find(|f| f.nome == nome).expect("porta no catálogo");
            let propriedades = f.esquema["properties"].as_object().expect("objeto");
            for campo in ["janela", "ato"] {
                assert!(propriedades.contains_key(campo), "{nome}: falta {campo}");
                assert!(
                    f.esquema["required"].as_array().expect("lista").contains(&json!(campo)),
                    "{nome}: {campo} não é obrigatório"
                );
            }
            // Sem `enum`: a faixa de atos é o que o despacho aceita, e ela é dita na
            // descrição do campo — o mesmo motivo das outras portas deste aplicativo.
            assert!(f.esquema["properties"]["ato"].get("enum").is_none(), "{nome}: enum no ato");
            for ato in porta {
                assert!(Ato::de_palavra(ato.nome()) == Some(*ato), "{nome}: «{}» sumiu", ato.nome());
            }
            assert!(
                porta.contains(&Ato::Fechar) == (nome == "fechar_janela"),
                "{nome}: a porta errada levou o ato destrutivo"
            );
        }
    }

    #[test]
    fn a_recusa_do_censo_aparece_na_leitura_tambem() {
        // O censo é a primeira coisa que `janelas_abertas` faz, e a resposta do sistema tem
        // de chegar inteira: um censo que falha e devolve lista vazia diria «a área de
        // trabalho está limpa» sobre uma máquina com janelas abertas.
        let espelho = Espelho::novo(tres());
        espelho.pedir_recusa("GetWindowTextW: acesso negado (0x80070005)");
        let erro = abertas_pelo(&espelho).expect_err("censo recusado não é censo vazio");
        let texto = format!("{erro:#}");
        assert!(texto.contains("0x80070005"), "{texto}");
        let erro = ato_pelo(
            &espelho,
            &mapa(json!({ "janela": "1", "ato": "minimizar" })),
            Ato::organizar(),
        )
        .expect_err("sem censo não há ato");
        assert!(format!("{erro:#}").contains("0x80070005"), "a escrita engoliu a recusa");
        assert!(espelho.pedidos().iter().all(|p| p == "censo"), "{:?}", espelho.pedidos());
    }

    #[test]
    fn todo_ato_da_porta_tem_palavra_que_volta_para_ele() {
        // A lista do catálogo e a do despacho têm de ser a mesma palavra, ou o ato que a
        // pessoa lê no cartão é recusado por não existir.
        for porta in [Ato::organizar(), Ato::fechar()] {
            for ato in porta {
                assert_eq!(Ato::de_palavra(ato.nome()), Some(*ato), "{}", ato.nome());
            }
        }
    }

    /// A sonda viva: `Nativo` de verdade, lendo a área de trabalho desta máquina.
    ///
    /// Ela é `#[ignore]` por dois motivos, e os dois são a razão de não ser um teste de
    /// suite: o censo depende do que a pessoa tem aberto agora, e as linhas do cartão são
    /// títulos de janela — que não vão para log de teste nenhum. O que ela confere é
    /// estrutura (números contíguos, estados da tabela, no máximo uma janela em foco),
    /// nunca o texto de quem usa a máquina.
    #[test]
    #[ignore = "lê as janelas reais desta área de trabalho"]
    fn o_censo_nativo_devolve_estrutura_e_nenhum_titulo_vai_para_o_log() {
        let saida = abertas_pelo(&Nativo).expect("o censo nativo responde");
        let cartao = linhas(&saida);
        let foco = tr("janela.sim", &[]);
        let numeradas = cartao
            .iter()
            .filter(|(r, _)| r.chars().next().is_some_and(|c| c.is_ascii_digit()))
            .count();
        let cortadas = cartao
            .iter()
            .filter(|(r, _)| r == &tr("janela.foramCortadas", &[]))
            .count();
        let estados: Vec<&str> = cartao
            .iter()
            .map(|(_, v)| v.split(" · ").next().unwrap_or(v))
            .filter(|v| matches!(*v, "minimizada" | "normal" | "maximizada"))
            .collect();
        let em_foco = cartao.iter().filter(|(_, v)| v.contains(&foco)).count();
        // Só números saem daqui. Um título impresso num log de teste é a conversa de
        // alguém publicada em outro lugar.
        println!(
            "censo nativo: {} linhas, {} numeradas, {} com estado válido, {} em foco, {} cortadas",
            cartao.len(),
            numeradas,
            estados.len(),
            em_foco,
            cortadas
        );
        assert_eq!(
            estados.len() + cortadas,
            cartao.len(),
            "o cartão tem uma linha fora da tabela de estados"
        );
        // O número impresso é a posição no vetor, e é nisto que um pedido «fecha a 3» se
        // apoia: se o Windows enumerar fora de ordem ou pulcar um índice, a janela que ele
        // alcança não é a que a pessoa leu.
        let numeros: Vec<usize> = cartao
            .iter()
            .filter_map(|(r, _)| r.split('.').next()?.trim().parse().ok())
            .collect();
        assert_eq!(numeros, (1..=numeradas).collect::<Vec<_>>(), "o cartão não numera na ordem");
        assert!(em_foco <= 1, "a área de trabalho tem mais de uma janela em foco");
        assert!(
            saida.texto.contains(&numeradas.to_string()),
            "a contagem do texto não bate com o cartão"
        );
        // A marca de foco tem de ser o `GetForegroundWindow` de verdade, e não um campo que
        // nunca se acende: conferir contra a API é o único teste que distingue os dois.
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging as wm;
            // SAFETY: leitura de foco, sem argumento; o handle só é comparado, nunca escrito.
            let foco = unsafe { wm::GetForegroundWindow() }.0 as usize;
            let censo = Nativo.censo().expect("o censo nativo responde");
            let presente = censo.iter().any(|j| j.id == foco);
            let marcadas = censo.iter().filter(|j| j.em_foco).count();
            println!("foreground no censo: {presente}, janelas marcadas em foco: {marcadas}");
            assert_eq!(
                marcadas,
                usize::from(presente),
                "a marca de foco não bate com o Windows (foreground {foco:#x})"
            );
        }
    }
}
