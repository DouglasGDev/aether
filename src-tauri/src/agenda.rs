//! A agenda: o que o aplicativo faz sozinho, na hora dita.
//!
//! O turno hoje só existe quando a pessoa escreve. Isto é a outra ponta do aviso:
//! um pedido dito agora pode rodar depois, sem ninguém olhando, e a saída chega na
//! central do sistema — ou na conversa, quando o pedido era um trabalho.
//!
//! A casa guarda as tarefas em `agenda.json`, ao lado das outras escolhas gravadas.
//! O arquivo é lido a cada toque, não cacheado em memória, pelo mesmo acordo do
//! `bancos.json`: o que a tela escreveu vale na chamada seguinte, e um segundo
//! estado em memória é o que `CONTRIBUTING.md` proíbe.
//!
//! A metade que decide — o que venceu, o que vem depois de disparar, o que é entrada
//! ilegível — recebe caminho e instante por parâmetro. Uma regra de prazo que lê o
//! próprio relógio, ou a raiz instalada escondida dentro dela, é uma asserção que
//! passa quando a máquina está rápida e nada mais.

use crate::idiomas::tr;
use crate::local::vista::{TarefaCartao, Vista};
use crate::local::{Ferramenta, Saida, campo, objeto, obrigatorio};
use crate::permissions::ToolEffect;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// O nome do arquivo na pasta de configuração do aplicativo.
pub const ARQUIVO: &str = "agenda.json";

/// Um minuto, na unidade que o arquivo guarda.
const MINUTO_MS: u64 = 60_000;

/// O que uma tarefa manda fazer quando vence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum Acao {
    /// O aviso vai para a central do sistema, pela mesma porta da ferramenta
    /// `notificar`: duas portas de aviso são duas políticas que divergem.
    Avisar { mensagem: String },
    /// O pedido entra no laço de conversa como se a pessoa o tivesse digitado.
    Executar { pedido: String },
}

impl Acao {
    /// A palavra que o cartão mostra. Máquina, não frase: o rótulo legível sai do
    /// idioma, e um cartão que embute texto traduzido congela a língua do arquivo.
    pub fn em_palavra(&self) -> &'static str {
        match self {
            Acao::Avisar { .. } => "avisar",
            Acao::Executar { .. } => "executar",
        }
    }
}

/// Uma tarefa da agenda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tarefa {
    /// Identidade curta, única no arquivo. É o que a tela e o `cancelar_tarefa`
    /// usam; um título repetido não poderia apagar duas tarefas de uma vez.
    pub id: String,
    pub titulo: String,
    /// Milissegundos desde 1970. A mesma unidade que a `Vista` usa para datas, para
    /// a tela formatar no idioma em vez de receber texto de outro.
    pub quando: u64,
    /// Zero dispara uma vez e a tarefa sai da lista. Qualquer outro valor é o
    /// passo, em minutos: depois de disparar, ela volta com `repetir × 60 s`.
    pub repetir: u64,
    pub acao: Acao,
}

/// O que um toque da agenda fez. É o número que a tela lê e o teste confere:
/// disparadas, adiadas (o slot estava tomado) e o que falhou.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Relatorio {
    pub disparadas: Vec<String>,
    /// Tarefas que venceram e não puderam rodar porque já havia um turno em curso.
    /// Ficaram na lista e tentam de novo no próximo toque.
    pub adiadas: Vec<String>,
    /// `id: motivo`, na palavra crua de quem recusou. Silenciar um erro de agenda é
    /// a tarefa que nunca dispara e ninguém sabe por quê.
    pub erros: Vec<String>,
    /// Entradas do arquivo que não são tarefa nenhuma.
    pub ilegiveis: usize,
}

impl Relatorio {
    /// Nada aconteceu: o toque não tem o que dizer para a tela, e um evento por
    /// toque seria a janela relendo a agenda 2 880 vezes por dia à toa.
    pub fn mudo(&self) -> bool {
        self.disparadas.is_empty() && self.adiadas.is_empty() && self.erros.is_empty()
    }

    /// O que cruza a IPC no canal `agenda-evento`.
    pub fn evento(&self) -> Evento {
        Evento::Toque {
            disparadas: self.disparadas.clone(),
            adiadas: self.adiadas.clone(),
            erros: self.erros.clone(),
            ilegiveis: self.ilegiveis,
        }
    }
}

/// O que a agenda publica para a interface: o balanço de um toque do relógio e o
/// desfecho de um turno que ela pôs para rodar.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Evento {
    Toque {
        disparadas: Vec<String>,
        adiadas: Vec<String>,
        erros: Vec<String>,
        ilegiveis: usize,
    },
    /// A janela descarta o `chat-event` de um turno que ela não pediu — é a guarda
    /// que impede um delta atrasado de escrever na bolha errada. Então o turno da
    /// agenda avisa por aqui, com a conversa, para a tela reler o que mudou.
    Turno { tarefa: String, conversa: String, ok: bool, erro: String },
}

/// A pasta de configuração do aplicativo, entregue uma vez no `setup`. Dois
/// cálculos de raiz fariam dois arquivos de agenda.
fn raiz_instalada() -> &'static OnceLock<PathBuf> {
    static CAMINHO: OnceLock<PathBuf> = OnceLock::new();
    &CAMINHO
}

pub fn instalar(caminho: PathBuf) {
    let _ = raiz_instalada().set(caminho);
}

/// O arquivo da agenda, ou a recusa de quem ainda não foi instalado.
pub fn arquivo() -> Result<PathBuf> {
    raiz_instalada().get().cloned().context(tr("erros.agendaSemArquivo", &[]))
}

/// O instante, em milissegundos. Um relógio só, para o arquivo, a tela e o toque.
pub fn agora_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// O id curto da tarefa: milissegundo + contador. Duas tarefas criadas no mesmo
/// milissegundo têm ids diferentes, e o contador é o único jeito de prometer isto
/// sem pedir um gerador de números aleatórios para a casa.
fn novo_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    format!("t{:x}{:x}", agora_ms(), n)
}

/// Lê o arquivo. Ausente é agenda vazia, e não erro: a primeira vez que alguém abre
/// a tela ainda não marcou nada. Uma entrada que não é tarefa não derruba as
/// outras — sai contada, para o cartão dizer que o arquivo tem corpo torto.
pub fn carregar(caminho: &Path) -> (Vec<Tarefa>, usize) {
    let Ok(texto) = std::fs::read_to_string(caminho) else {
        return (Vec::new(), 0);
    };
    let entradas: Vec<Value> = match serde_json::from_str(&texto) {
        Ok(Value::Array(lista)) => lista,
        _ => return (Vec::new(), 1),
    };
    let mut tarefas = Vec::new();
    let mut ilegiveis = 0usize;
    for entrada in entradas {
        match serde_json::from_value::<Tarefa>(entrada) {
            Ok(tarefa) if !tarefa.id.is_empty() && !tarefa.titulo.trim().is_empty() => {
                tarefas.push(tarefa)
            }
            _ => ilegiveis += 1,
        }
    }
    (tarefas, ilegiveis)
}

/// Escrita atômica: ou o JSON inteiro está no disco, ou fica o anterior.
pub fn salvar(caminho: &Path, tarefas: &[Tarefa]) -> Result<()> {
    if let Some(pai) = caminho.parent() {
        std::fs::create_dir_all(pai).map_err(|e| {
            anyhow::anyhow!(tr(
                "erros.falhaCriarPasta",
                &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
    }
    let texto = serde_json::to_string_pretty(tarefas).context(tr("erros.falhaSalvarConfig", &[]))?;
    let temporario = caminho.with_extension("json.tmp");
    std::fs::write(&temporario, &texto).with_context(|| {
        tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
    })?;
    std::fs::rename(&temporario, caminho).with_context(|| {
        tr("erros.falhaSubstituirConfig", &[("caminho", &caminho.display().to_string())])
    })?;
    Ok(())
}

/// As tarefas que já venceram, na ordem em que vencem. A mais atrasada dispara
/// primeiro porque a fila é de prazo, não de chegada.
pub fn vencidas(tarefas: &[Tarefa], agora: u64) -> Vec<Tarefa> {
    let mut devidas: Vec<Tarefa> = tarefas.iter().filter(|t| t.quando <= agora).cloned().collect();
    devidas.sort_by_key(|t| (t.quando, t.id.clone()));
    devidas
}

/// O que a tarefa vira depois de disparar: a próxima vez, ou nada.
///
/// O passo conta do instante em que disparou, e não do vencimento: uma tarefa
/// diária que perdeu o horário por um turno em curso não dispara duas vezes na
/// sequência para «pagar» o atraso.
pub fn depois_disparada(tarefa: &Tarefa, agora: u64) -> Option<Tarefa> {
    if tarefa.repetir == 0 {
        return None;
    }
    let passo = tarefa.repetir.checked_mul(MINUTO_MS)?;
    let quando = agora.checked_add(passo)?;
    let mut proxima = tarefa.clone();
    proxima.quando = quando;
    Some(proxima)
}

/// Substitui ou remove: a lista que volta é a que vai para o arquivo.
fn aplicar(tarefas: &mut Vec<Tarefa>, antiga: &Tarefa, nova: Option<Tarefa>) {
    let Some(posicao) = tarefas.iter().position(|t| t.id == antiga.id) else { return };
    match nova {
        Some(proxima) => tarefas[posicao] = proxima,
        None => {
            tarefas.remove(posicao);
        }
    }
}

/// O toque, com a ação nas mãos de quem chama e o caminho na mão do teste. É aqui
/// que a casa prova o que dispara, o que fica e o que é adiado — sem motor, sem
/// janela e sem escrever na tela de ninguém.
pub fn rodar_com(
    caminho: &Path,
    fogo: &dyn Fn(&Tarefa) -> std::result::Result<(), String>,
    agora: u64,
) -> Result<Relatorio> {
    let (mut tarefas, ilegiveis) = carregar(caminho);
    let devidas = vencidas(&tarefas, agora);
    let mut saida = Relatorio { ilegiveis, ..Default::default() };
    for tarefa in devidas {
        match fogo(&tarefa) {
            Ok(()) => {
                let nova = depois_disparada(&tarefa, agora);
                saida.disparadas.push(tarefa.id.clone());
                aplicar(&mut tarefas, &tarefa, nova);
            }
            Err(motivo) => {
                // O motivo cru decide se a tarefa fica esperando (o slot alheio) ou
                // se ela quebrou de verdade. Quem sabe isto é o código que recusou:
                // ele devolve a frase registrada abaixo, e a casa não adivinha.
                if motivo == tr("erros.agendaSlotOcupado", &[]) {
                    saida.adiadas.push(tarefa.id.clone());
                } else {
                    saida.erros.push(format!("{}: {motivo}", tarefa.id));
                    aplicar(&mut tarefas, &tarefa, None);
                }
            }
        }
    }
    if !saida.disparadas.is_empty() || !saida.erros.is_empty() {
        salvar(caminho, &tarefas)?;
    }
    Ok(saida)
}

/// O toque no aplicativo: o aviso sai pela porta do `notificar` e o pedido entra no
/// laço de conversa. Um erro de agenda não derruba o toque seguinte — é contado e
/// volta para a tela.
pub fn rodar(app: &tauri::AppHandle, agora: u64) -> Relatorio {
    let Ok(caminho) = arquivo() else {
        return Relatorio { erros: vec![tr("erros.agendaSemArquivo", &[])], ..Default::default() };
    };
    let fogo = |tarefa: &Tarefa| -> std::result::Result<(), String> {
        match &tarefa.acao {
            Acao::Avisar { mensagem } => {
                let aviso = crate::local::notificar::preparar(&tarefa.titulo, mensagem);
                crate::local::notificar::enviar(&aviso).map_err(|erro| erro.to_string())
            }
            Acao::Executar { pedido } => crate::commands::turno_agendado(app, &tarefa.id, pedido),
        }
    };
    match rodar_com(&caminho, &fogo, agora) {
        Ok(relatorio) => relatorio,
        Err(erro) => Relatorio { erros: vec![erro.to_string()], ..Default::default() },
    }
}

/// A tarefa que o arquivo guarda, como o cartão a mostra. O `quando` vai cru: a tela
/// formata na data do idioma escolhido.
pub fn cartao(tarefa: &Tarefa) -> TarefaCartao {
    TarefaCartao {
        id: tarefa.id.clone(),
        titulo: tarefa.titulo.clone(),
        quando: tarefa.quando,
        repetir: tarefa.repetir,
        acao: tarefa.acao.em_palavra().to_string(),
    }
}

/// A agenda inteira como a janela a lê: ordenada pelo prazo, com o censo do que não
/// pôde ser lido. Usada pela ferramenta e pelo comando da tela — duas ordenações
/// seriam duas verdades sobre a mesma lista.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Painel {
    pub itens: Vec<TarefaCartao>,
    pub ilegiveis: usize,
}

pub fn painel(caminho: &Path) -> Painel {
    let (tarefas, ilegiveis) = carregar(caminho);
    let mut ordenadas = tarefas;
    ordenadas.sort_by_key(|t| (t.quando, t.id.clone()));
    Painel { itens: ordenadas.iter().map(cartao).collect(), ilegiveis }
}

/// Monta a tarefa a partir do que a pessoa ou o modelo disseram. Nenhuma I/O aqui:
/// um prazo calculado duas vezes — uma na validação, outra na escrita — é um prazo
/// que pode divergir do que foi aprovado.
pub fn nova(
    titulo: &str,
    em_minutos: i64,
    recorrer: i64,
    qual: &str,
    corpo: &str,
) -> Result<Tarefa> {
    if titulo.trim().is_empty() {
        bail!("{}", tr("agenda.erro.tituloVazio", &[]));
    }
    if em_minutos < 0 {
        bail!("{}", tr("agenda.erro.prazoPassado", &[]));
    }
    if qual.trim().is_empty() || corpo.trim().is_empty() {
        bail!("{}", tr("agenda.erro.textoVazio", &[]));
    }
    let acao = match qual.trim().to_ascii_lowercase().as_str() {
        "avisar" => Acao::Avisar { mensagem: corpo.to_string() },
        "executar" => Acao::Executar { pedido: corpo.to_string() },
        outra => {
            return Err(anyhow::anyhow!(tr(
                "agenda.erro.acaoInvalida",
                &[("valor", outra), ("lista", "avisar, executar")]
            )));
        }
    };
    Ok(Tarefa {
        id: novo_id(),
        titulo: titulo.trim().to_string(),
        quando: agora_ms().saturating_add(em_minutos as u64 * MINUTO_MS),
        repetir: recorrer.max(0) as u64,
        acao,
    })
}

/// Marca a tarefa no arquivo e devolve o painel com ela dentro.
pub fn marcar(caminho: &Path, tarefa: &Tarefa) -> Result<Painel> {
    let (mut tarefas, _) = carregar(caminho);
    tarefas.push(tarefa.clone());
    salvar(caminho, &tarefas)?;
    Ok(painel(caminho))
}

/// Desmarca pelo id. Id que não existe é recusa com a lista dos reais: um
/// «cancelado» dito sobre um id torto deixaria a tarefa disparando.
pub fn desmarcar(caminho: &Path, id: &str) -> Result<Painel> {
    let (tarefas, _) = carregar(caminho);
    let Some(posicao) = tarefas.iter().position(|t| t.id == id) else {
        let nomes: Vec<String> =
            tarefas.iter().map(|t| format!("{} ({})", t.id, t.titulo)).collect();
        bail!("{}", tr("agenda.erro.idAusente", &[("id", id), ("lista", &nomes.join(", "))]));
    };
    let mut restantes = tarefas;
    restantes.remove(posicao);
    salvar(caminho, &restantes)?;
    Ok(painel(caminho))
}

// ------------------------------------------------------------- as ferramentas

/// As três ferramentas da agenda: criar, listar, cancelar. Entram no catálogo base
/// e passam pelo mesmo cadastro, allowlist e gate que as outras.
pub fn ferramentas() -> Vec<Ferramenta> {
    vec![
        crate::local::ferramenta(
            "criar_tarefa",
            "criarTarefa",
            ToolEffect::Mutating,
            objeto(
                json!({
                    "titulo": campo("string", "tituloTarefa"),
                    "emMinutos": campo("integer", "emMinutos"),
                    "recorrerMinutos": campo("integer", "recorrerMinutos"),
                    "acao": campo("string", "acao"),
                    "texto": campo("string", "texto"),
                }),
                &["titulo", "emMinutos", "acao", "texto"],
            ),
        ),
        crate::local::ferramenta(
            "listar_tarefas",
            "listarTarefas",
            ToolEffect::ReadOnly,
            objeto(json!({}), &[]),
        ),
        crate::local::ferramenta(
            "cancelar_tarefa",
            "cancelarTarefa",
            ToolEffect::Mutating,
            objeto(json!({"id": campo("string", "idTarefa")}), &["id"]),
        ),
    ]
}

/// Um número que pode ser negativo: `local::inteiro` só enxerga os naturais, e um
/// prazo torto precisa chegar à validação para ser recusado pelo nome.
fn numero(args: &Map<String, Value>, chave: &str) -> Option<i64> {
    match args.get(chave) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// O argumento numérico de uma tarefa: ausente entrega o padrão, presente e torto é
/// recusado pelo nome. Virar zero em silêncio dispararia uma tarefa que ninguém
/// pediu para agora.
fn prazo(args: &Map<String, Value>, chave: &str, padrao: i64) -> Result<i64> {
    if !args.contains_key(chave) {
        return Ok(padrao);
    }
    numero(args, chave).ok_or_else(|| {
        anyhow::anyhow!(tr("agenda.erro.numeroIlegivel", &[("nome", chave)]))
    })
}

/// A distância até o disparo, em palavras que o modelo cita. Uma data absoluta num
/// cartão de conversa seria menos útil que «em 2 h» — e o número cru continua no
/// `quando` do cartão, para a tela formatar como quiser.
fn data_de(quando: u64, agora: u64) -> String {
    if quando <= agora {
        return tr("agenda.agora", &[]);
    }
    let minutos = (quando - agora) / MINUTO_MS;
    if minutos < 60 {
        return tr("agenda.emMinutos", &[("n", &minutos.to_string())]);
    }
    if minutos < 60 * 24 {
        return tr("agenda.emHoras", &[("n", &(minutos / 60).to_string())]);
    }
    tr("agenda.emDias", &[("n", &(minutos / (60 * 24)).to_string())])
}

/// A frase que vai ao modelo junto do cartão. O painel já vem ordenado pelo prazo, e
/// cada cartão traz a própria palavra de ação — montar o texto a partir dele é o que
/// impede a frase e a vista de contarem listas diferentes.
fn texto_das_tarefas(painel: &Painel) -> String {
    let agora = agora_ms();
    let mut texto = if painel.itens.is_empty() {
        tr("agenda.vazia", &[])
    } else {
        let linhas: Vec<String> = painel
            .itens
            .iter()
            .map(|t| {
                tr(
                    "agenda.linha",
                    &[
                        ("titulo", &t.titulo),
                        ("quando", &data_de(t.quando, agora)),
                        ("acao", &t.acao),
                    ],
                )
            })
            .collect();
        format!("{}: {}", tr("agenda.lista", &[]), linhas.join(" | "))
    };
    if painel.ilegiveis > 0 {
        texto.push_str(&tr("agenda.ilegiveis", &[("n", &painel.ilegiveis.to_string())]));
    }
    texto
}

/// `criar_tarefa`: o prazo é dito em minutos a partir de agora — um pedido de agenda
/// nasce de uma frase como «daqui a duas horas», e o modelo não tem relógio para
/// calcular um epoch.
pub fn criar_tarefa(args: &Map<String, Value>) -> Result<Saida> {
    let titulo = obrigatorio(args, "titulo")?;
    if !args.contains_key("emMinutos") {
        return Err(anyhow::anyhow!(tr("erros.argumentoFaltando", &[("nome", "emMinutos")])));
    }
    let em_minutos = prazo(args, "emMinutos", 0)?;
    let recorrer = prazo(args, "recorrerMinutos", 0)?;
    let qual = obrigatorio(args, "acao")?;
    let corpo = obrigatorio(args, "texto")?;
    let tarefa = nova(&titulo, em_minutos, recorrer, &qual, &corpo)?;
    let painel = marcar(&arquivo()?, &tarefa)?;
    let mut texto = tr(
        "agenda.criada",
        &[("titulo", &tarefa.titulo), ("quando", &data_de(tarefa.quando, agora_ms()))],
    );
    if tarefa.repetir > 0 {
        texto.push_str(&tr("agenda.recorre", &[("n", &tarefa.repetir.to_string())]));
    }
    Ok(Saida::nova(
        texto,
        Vista::Agenda { itens: painel.itens, ilegiveis: painel.ilegiveis },
    ))
}

/// `listar_tarefas`: o que está marcado, na ordem do prazo. Só lê.
pub fn listar_tarefas() -> Result<Saida> {
    let painel = painel(&arquivo()?);
    let texto = texto_das_tarefas(&painel);
    Ok(Saida::nova(
        texto,
        Vista::Agenda { itens: painel.itens, ilegiveis: painel.ilegiveis },
    ))
}

/// `cancelar_tarefa`: o id é o que a listagem e o cartão devolvem.
pub fn cancelar_tarefa(args: &Map<String, Value>) -> Result<Saida> {
    let id = obrigatorio(args, "id")?;
    let caminho = arquivo()?;
    let titulo =
        carregar(&caminho).0.iter().find(|t| t.id == id).map(|t| t.titulo.clone()).unwrap_or_default();
    let painel = desmarcar(&caminho, &id)?;
    Ok(Saida::nova(
        tr("agenda.cancelada", &[("titulo", &titulo)]),
        Vista::Agenda { itens: painel.itens, ilegiveis: painel.ilegiveis },
    ))
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Cada teste escreve na própria pasta: a suíte corre em paralelo, e uma agenda
    /// compartilhada seria um disparo visto por dois toques.
    fn arquivo_de(nome: &str) -> PathBuf {
        let raiz = std::env::temp_dir()
            .join(format!("aether-agenda-{}-{nome}", std::process::id()));
        std::fs::create_dir_all(&raiz).expect("pasta de teste");
        raiz.join(ARQUIVO)
    }

    fn tarefa(id: &str, quando: u64, repetir: u64) -> Tarefa {
        Tarefa {
            id: id.to_string(),
            titulo: format!("tarefa {id}"),
            quando,
            repetir,
            acao: Acao::Avisar { mensagem: "oi".into() },
        }
    }

    fn mapa(valor: Value) -> Map<String, Value> {
        valor.as_object().expect("objeto").clone()
    }

    fn cortar(caminho: &Path) {
        std::fs::remove_dir_all(caminho.parent().expect("pasta")).ok();
    }

    /// O arquivo que ainda não existe é a primeira vez de alguém, não uma falha.
    #[test]
    fn a_agenda_que_nunca_foi_escrita_e_vazia_e_nao_erro() {
        let caminho = arquivo_de("ausente").join("inexistente.json");
        let (tarefas, ilegiveis) = carregar(&caminho);
        assert!(tarefas.is_empty(), "{tarefas:?}");
        assert_eq!(ilegiveis, 0, "arquivo ausente foi contado como ilegível");
    }

    /// O round-trip prova o contrato do arquivo: o que entra é o que sai, com o
    /// `quando` em milissegundos e as duas ações no lugar.
    #[test]
    fn o_que_e_salvo_e_o_que_volta() {
        let caminho = arquivo_de("volta");
        let lista = vec![
            tarefa("a", 1_700_000_000_000, 0),
            Tarefa {
                id: "b".into(),
                titulo: "rodar".into(),
                quando: 1_700_000_000_500,
                repetir: 90,
                acao: Acao::Executar { pedido: "resumo do dia".into() },
            },
        ];
        salvar(&caminho, &lista).expect("salvou");
        let (lido, ilegiveis) = carregar(&caminho);
        assert_eq!(lido, lista);
        assert_eq!(ilegiveis, 0);
        assert!(!caminho.with_extension("json.tmp").exists(), "sobrou rascunho");
        cortar(&caminho);
    }

    /// Uma entrada torta não leva as outras embora: sai contada, e o censo chega ao
    /// cartão. Um arquivo que derruba a agenda inteira seria pior que o corpo
    /// ilegível que ele contém.
    #[test]
    fn a_entrada_torta_fica_de_fora_e_e_contada() {
        let caminho = arquivo_de("torta");
        std::fs::write(
            &caminho,
            r#"[{"id":"a","titulo":"certa","quando":10,"repetir":0,"acao":{"tipo":"avisar","mensagem":"m"}},
                {"id":"b"}, {"nada":"serve"}, 7]"#,
        )
        .expect("escreveu");
        let (lido, ilegiveis) = carregar(&caminho);
        assert_eq!(lido.len(), 1, "{lido:?}");
        assert_eq!(lido[0].id, "a");
        assert_eq!(ilegiveis, 3);
        let painel = painel(&caminho);
        assert_eq!(painel.ilegiveis, 3, "o cartão perdeu o censo");
        assert!(texto_das_tarefas(&painel).contains("3"), "{}", texto_das_tarefas(&painel));
        cortar(&caminho);
    }

    #[test]
    fn o_json_que_nao_e_lista_vai_inteiro_para_o_censo() {
        let caminho = arquivo_de("naolista");
        std::fs::write(&caminho, "isto não é json").expect("escreveu");
        let (lido, ilegiveis) = carregar(&caminho);
        assert!(lido.is_empty());
        assert_eq!(ilegiveis, 1);
        cortar(&caminho);
    }

    /// A fila é de prazo: a mais atrasada dispara primeiro, e a que ainda não venceu
    /// não entra, por menos que falte.
    #[test]
    fn vencem_as_que_ja_passaram_na_ordem_do_prazo() {
        let lista =
            vec![tarefa("depois", 1_000, 0), tarefa("agora", 400, 0), tarefa("ontem", 200, 0)];
        let devidas = vencidas(&lista, 500);
        assert_eq!(devidas.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["ontem", "agora"]);
    }

    /// Uma tarefa só sai da lista depois de disparar; a recorrente volta com o passo
    /// contado do disparo, e não do vencimento — pagar atraso em cima de atraso seria
    /// a agenda disparando sozinha em sequência.
    #[test]
    fn a_unica_sai_e_a_recorrente_volta_um_passo_a_frente() {
        assert_eq!(depois_disparada(&tarefa("a", 1_000, 0), 1_500), None);
        let volta = depois_disparada(&tarefa("b", 1_000, 90), 1_500).expect("recorrente fica");
        assert_eq!(volta.quando, 1_500 + 90 * MINUTO_MS);
        assert_eq!(volta.id, "b");
    }

    /// O toque grava o que aconteceu e deixa na lista o que só foi adiado: a agenda
    /// não apaga nada que não tenha acontecido.
    #[test]
    fn o_toque_grava_a_saida_e_deixa_a_adiada_na_lista() {
        let caminho = arquivo_de("toque");
        salvar(&caminho, &[tarefa("unica", 10, 0), tarefa("adiada", 20, 60)]).expect("semeou");
        let fogo = |t: &Tarefa| -> std::result::Result<(), String> {
            if t.id == "adiada" {
                return Err(tr("erros.agendaSlotOcupado", &[]));
            }
            Ok(())
        };
        let relatorio = rodar_com(&caminho, &fogo, 30).expect("tocou");
        assert_eq!(relatorio.disparadas, vec!["unica".to_string()]);
        assert_eq!(relatorio.adiadas, vec!["adiada".to_string()]);
        assert!(relatorio.erros.is_empty(), "{:?}", relatorio.erros);
        let (restantes, _) = carregar(&caminho);
        assert_eq!(restantes.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["adiada"]);
        let adiada = &restantes[0];
        assert_eq!(adiada.quando, 20, "o adiamento mudou o prazo da tarefa que não rodou");
        cortar(&caminho);
    }

    /// Um disparo que falhou por outro motivo que não o slot tomado leva a tarefa
    /// embora com o motivo: uma tarefa quebrada re-tocando a cada 30 segundos seria o
    /// erro que nunca descansa.
    #[test]
    fn o_disparo_que_quebrou_sai_da_lista_com_o_motivo() {
        let caminho = arquivo_de("quebra");
        salvar(&caminho, &[tarefa("ma", 10, 0)]).expect("semeou");
        let relatorio =
            rodar_com(&caminho, &|_| Err("a janela não está de pé".to_string()), 20).expect("tocou");
        assert!(relatorio.disparadas.is_empty());
        assert_eq!(relatorio.erros.len(), 1);
        assert!(relatorio.erros[0].contains("a janela não está de pé"), "{:?}", relatorio.erros);
        assert!(relatorio.erros[0].starts_with("ma:"), "{:?}", relatorio.erros);
        let (restantes, _) = carregar(&caminho);
        assert!(restantes.is_empty(), "{restantes:?}");
        cortar(&caminho);
    }

    /// O toque que não disparou nada não reescreve o arquivo nem fala com a tela.
    #[test]
    fn um_toque_sem_prazo_vencido_e_mudo() {
        let caminho = arquivo_de("mudo");
        salvar(&caminho, &[tarefa("futura", 10_000, 0)]).expect("semeou");
        let antes = std::fs::metadata(&caminho).expect("arquivo").modified().expect("data");
        let relatorio = rodar_com(&caminho, &|_| Ok(()), 500).expect("tocou");
        assert!(relatorio.mudo(), "{relatorio:?}");
        assert_eq!(std::fs::metadata(&caminho).expect("arquivo").modified().expect("data"), antes);
        assert!(matches!(relatorio.evento(), Evento::Toque { disparadas, adiadas, erros, .. }
            if disparadas.is_empty() && adiadas.is_empty() && erros.is_empty()));
        cortar(&caminho);
    }

    /// A tarefa nasce do que a pessoa diz: o prazo em minutos vira instante e a
    /// palavra da ação decide qual das duas pontas ela alimenta.
    #[test]
    fn o_prazo_em_minutos_vira_instante_e_a_acao_decide_a_ponta() {
        let aviso = nova("Aviso", 90, 0, "avisar", "levanta").expect("criada");
        assert!(aviso.quando >= agora_ms() + 90 * MINUTO_MS - 5_000, "{aviso:?}");
        assert_eq!(aviso.acao.em_palavra(), "avisar");
        assert_eq!(aviso.repetir, 0);
        let execucao = nova("Roda", 0, 30, "EXECUTAR", "resumo").expect("criada");
        assert_eq!(execucao.acao.em_palavra(), "executar");
        assert_eq!(execucao.repetir, 30);
        assert!(matches!(execucao.acao, Acao::Executar { ref pedido } if pedido == "resumo"));
    }

    #[test]
    fn a_acao_que_nao_existe_recusa_com_a_lista_das_reais() {
        let erro = nova("t", 5, 0, "apagar tudo", "m").unwrap_err().to_string();
        assert!(erro.contains("avisar") && erro.contains("executar"), "{erro}");
        assert!(nova("t", -5, 0, "avisar", "m").is_err(), "prazo no passado foi aceito");
        assert!(nova("  ", 5, 0, "avisar", "m").is_err(), "título vazio foi aceito");
        assert!(nova("t", 5, 0, "avisar", " ").is_err(), "corpo vazio foi aceito");
    }

    /// O painel é a mesma lista que o arquivo, ordenada pelo prazo: a tela e a
    /// ferramenta não podem contar duas ordens diferentes.
    #[test]
    fn o_painel_devolve_o_arquivo_na_ordem_do_prazo() {
        let caminho = arquivo_de("painel");
        let tarde = nova("tarde", 120, 0, "avisar", "m").expect("criada");
        let cedo = nova("cedo", 1, 0, "executar", "m").expect("criada");
        marcar(&caminho, &tarde).expect("marcou 1");
        marcar(&caminho, &cedo).expect("marcou 2");
        let painel = painel(&caminho);
        assert_eq!(painel.itens.len(), 2);
        assert_eq!(painel.itens[0].titulo, "cedo", "{:?}", painel.itens);
        assert_eq!(painel.itens[0].acao, "executar");
        assert_eq!(painel.ilegiveis, 0);
        assert!(desmarcar(&caminho, &tarde.id).expect("desmarcou").itens.len() == 1);
        cortar(&caminho);
    }

    /// O id que não existe devolve a lista dos reais: «cancelado» sobre um id torto
    /// seria a tarefa continuando marcada e a pessoa achando que não.
    #[test]
    fn o_id_que_nao_existe_devolve_os_que_existem() {
        let caminho = arquivo_de("id");
        salvar(&caminho, &[tarefa("real", 10, 0)]).expect("semeou");
        let erro = desmarcar(&caminho, "fantasma").unwrap_err().to_string();
        assert!(erro.contains("fantasma"), "{erro}");
        assert!(erro.contains("real"), "{erro}");
        assert_eq!(carregar(&caminho).0.len(), 1, "a recusa apagou alguma coisa");
        assert!(desmarcar(&caminho, "real").expect("cancelou o real").itens.is_empty());
        cortar(&caminho);
    }

    /// O argumento torto é recusado pelo nome, e o ausente entrega o padrão.
    #[test]
    fn o_prazo_que_nao_e_numero_e_recusado_pelo_nome() {
        let args = mapa(json!({ "emMinutos": "duas horas" }));
        let erro = prazo(&args, "emMinutos", 0).unwrap_err().to_string();
        assert!(erro.contains("emMinutos"), "{erro}");
        assert_eq!(prazo(&mapa(json!({})), "recorrerMinutos", 0).expect("ausente é o padrão"), 0);
        assert_eq!(prazo(&mapa(json!({ "emMinutos": 45 })), "emMinutos", 0).expect("número"), 45);
        assert_eq!(prazo(&mapa(json!({ "emMinutos": "-10" })), "emMinutos", 0).expect("texto"), -10);
    }

    /// As chaves que a família escreve em tempo de execução — o varredor de
    /// `idiomas.rs` não alcança as montadas por `format!`.
    const CHAVES: &[&str] = &[
        "ferramentas.criarTarefa.titulo",
        "ferramentas.criarTarefa.descricao",
        "ferramentas.listarTarefas.titulo",
        "ferramentas.listarTarefas.descricao",
        "ferramentas.cancelarTarefa.titulo",
        "ferramentas.cancelarTarefa.descricao",
        "argumentos.tituloTarefa",
        "argumentos.tituloTarefaDescricao",
        "argumentos.emMinutos",
        "argumentos.emMinutosDescricao",
        "argumentos.recorrerMinutos",
        "argumentos.recorrerMinutosDescricao",
        "argumentos.acao",
        "argumentos.acaoDescricao",
        "argumentos.texto",
        "argumentos.textoDescricao",
        "argumentos.idTarefa",
        "argumentos.idTarefaDescricao",
        "agenda.vazia",
        "agenda.lista",
        "agenda.linha",
        "agenda.ilegiveis",
        "agenda.agora",
        "agenda.emMinutos",
        "agenda.emHoras",
        "agenda.emDias",
        "agenda.criada",
        "agenda.recorre",
        "agenda.cancelada",
        "agenda.erro.tituloVazio",
        "agenda.erro.prazoPassado",
        "agenda.erro.textoVazio",
        "agenda.erro.acaoInvalida",
        "agenda.erro.idAusente",
        "agenda.erro.numeroIlegivel",
        "erros.agendaSemArquivo",
        "erros.agendaSlotOcupado",
    ];

    #[test]
    fn toda_chave_da_agenda_tem_texto_em_todo_idioma() {
        for chave in CHAVES {
            assert!(crate::idiomas::tem_texto(chave), "{chave} apareceria na tela como chave");
        }
    }
}
