//! # O registro unificado de ações
//!
//! Todo ato que passa pelo portão de permissão deixa uma linha aqui: a ferramenta
//! que o modelo pediu, o efeito declarado, o modo do assistente naquele instante, o
//! que o gate decidiu, quanto durou, se deu certo e quantos segredos a chamada
//! trazia. É a resposta para a pergunta que ninguém consegue fazer depois de um
//! turno — «o que ele fez na minha máquina, e o que ele tentou fazer?».
//!
//! ## Recusa é registro, não silêncio
//!
//! Uma tabela que só ganha linha quando a ferramenta roda é uma folha de marketing:
//! mostra o que deu certo e apaga o que a pessoa negou. As quatro recusas do gate —
//! o modo que nega, o card que a pessoa negou, o Parar no meio da espera e o
//! servidor que caiu na aprovação — entram com o mesmo peso de um sucesso, e é por
//! isso que [`crate::mcp::execucao::Execucao::aprovar_cancelavel`] devolve um tipo
//! de recusa em vez de uma string traduzida: a mensagem é o que a pessoa lê, o
//! motivo é o que fica.
//!
//! ## Só acréscimo, e por quê
//!
//! Não há caminho neste módulo que atualize ou apague uma linha escolhida — a poda
//! apaga as mais antigas inteiras, nunca uma linha a linha. Uma tabela onde o
//! próprio aplicativo só insere não tem como reescrever o passado por acidente: um
//! bug que erra o `WHERE` de um `UPDATE` não tem `UPDATE` para errar.
//!
//! ## A corrente não é prova contra quem tem o arquivo
//!
//! Cada linha fecha com `sha256(hash da anterior || corpo desta)`. Isso prova uma
//! coisa estreita e real: que **este aplicativo** não escreveu duas versões do mesmo
//! histórico, que um processo caído no meio de um acréscimo não deixou uma linha
//! partida, e que duas instâncias gravando no mesmo arquivo não se atravessaram. O
//! que ela não prova é contra alguém com o arquivo em mãos e um editor de hex:
//! refazer a cauda inteira a partir do ponto cortado custa um script. Dizer o
//! contrário seria vender uma garantia que este código não dá — e é por isso que a
//! conferência devolve `cortada` quando a linha mais antiga não nasce da raiz, em
//! vez de fingir que um começo podado é um histórico íntegro.
//!
//! ## O que sai da máquina, e o que fica escrito
//!
//! Nada vai à rede; nenhuma ferramenta deste módulo tem o efeito `Rede`. O que fica
//! no disco é o esqueleto dos argumentos — as chaves e os valores curtos, com todo
//! segredo rubricado por [`crate::ai::segredo::redigir`] e o corpo longo cortado no
//! tamanho — mais as **classes** de segredo que a chamada trazia, contadas por
//! [`crate::ai::segredo::formas`]. De um `escrever_arquivo` ficam sabidos o caminho e
//! quantos bytes o conteúdo tinha, não o conteúdo; um token que passou por
//! `argumentos` volta como `chave-provedor`, nunca como o token.

use crate::ai::segredo::{formas, redigir};
use crate::idiomas::{tem_texto, tr};
use crate::local::{self, Ferramenta, Saida, Vista, campo, ferramenta, objeto};
use crate::local::vista::AcaoCartao;
use crate::permissions::{AgentMode, ToolEffect};
use crate::state::trava_estado;
use anyhow::{Result, anyhow, bail};
use rusqlite::types::Value as Marra;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// O arquivo do registro, na pasta de dados locais: é corpo do que a máquina fez,
/// não escolha de configuração, e por isso mora ao lado dos modelos e do depósito de
/// resultados, e não ao lado do `mcp.json`.
pub const ARQUIVO: &str = "acoes.sqlite";

/// As ferramentas que este módulo entra no catálogo. São duas portas de leitura e
/// nenhuma de escrita: não existe ferramenta que apague o próprio registro, e é isso
/// que faz dele um registro.
pub const FERRAMENTAS: [&str; 2] = ["acoes_recentes", "acoes_verificar"];

/// A versão do esquema, gravada em `PRAGMA user_version`. Zero é banco novo.
const VERSAO: i64 = 1;

/// O hash que fecha antes da primeira linha. Não é segredo nem sal: é o lugar de
/// onde a corrente começa, e a ausência dele na linha mais antiga sobrevivente é o
/// que `cortada` significa.
pub const RAIZ: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Quantas linhas a poda mantém. Vinte mil ações cobrem semanas de uso de um
/// assistente que faz dez chamadas por conversa, e o arquivo cabe em poucos
/// megabytes com o esqueleto cortado.
pub const TETO_LINHAS: i64 = 20_000;

/// A cada quantas linhas a poda roda, contada pelo número de registro. Amarrada ao
/// `seq` e não a um relógio para a conta ser determinística: podar «de tempos em
/// tempos» daria um teste cujo resultado depende de quando ele roda. O preço é que
/// entre duas podas a tabela pode passar do teto em até `PASSO_PODA` linhas — o teto
/// é o que a poda mantém, não um máximo absoluto.
pub const PASSO_PODA: i64 = 512;

/// O teto de linhas devolvidas por consulta, e o padrão quando ninguém pede número.
pub const LIMITE_PADRAO: usize = 50;
pub const LIMITE_MAXIMO: usize = 500;

/// Até onde vai um valor textual no esqueleto. Um `conteudo` de 40 KB não é uma ação,
/// é um arquivo — e o arquivo já tem o próprio nome no registro.
pub const LIMITE_TEXTO: usize = 160;

/// Até onde vai o esqueleto inteiro. Cem argumentos nomeados numa chamada é raro; o
/// corte é dito em caracteres, não escondido.
pub const LIMITE_ESQUELETO: usize = 2_000;

/// Até onde vai o texto de uma falha. O stderr de um comando pode ser megabytes.
pub const LIMITE_FALHA: usize = 400;

/// Até onde vai a nota de quarentena. O nome do arquivo e o motivo cru cabem aqui; um
/// despejo de SQLite não.
pub const LIMITE_QUARENTENA: usize = 300;

/// Quantos elementos duma lista entran no esqueleto antes do marcador de sobra.
pub const AMOSTRA_LISTA: usize = 3;

/// Quantos níveis de objeto o esqueleto desce antes de mostrar só as chaves.
pub const PROFUNDIDADE: usize = 3;

/// O que o gate respondeu sobre um ato, em palavra de máquina. Vai para a tabela
/// crua — um registro que embutisse texto traduzido congelaria a língua do arquivo
/// para todas as telas, que é a regra já dita em `vista::TarefaCartao`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veredicto {
    /// O modo deixou passar sem card.
    Permitida,
    /// A pessoa aprovou o card.
    Aprovada,
    /// O modo negou antes de perguntar.
    NegadaPeloModo,
    /// A pessoa negou o card.
    NegadaNaAprovacao,
    /// O Parar venceu antes de a chamada rodar.
    Cancelada,
    /// A espera de aprovação caiu sem resposta.
    CaiuNaAprovacao,
    /// A mesma chamada já estava pendurada: recarga de janela reentrega o pedido, e a
    /// cópia não ganha cartão próprio para não rodar duas vezes.
    Duplicada,
}

impl Veredicto {
    pub const TODOS: [Veredicto; 7] = [
        Veredicto::Permitida,
        Veredicto::Aprovada,
        Veredicto::NegadaPeloModo,
        Veredicto::NegadaNaAprovacao,
        Veredicto::Cancelada,
        Veredicto::CaiuNaAprovacao,
        Veredicto::Duplicada,
    ];

    pub const fn nome(&self) -> &'static str {
        match self {
            Veredicto::Permitida => "permitida",
            Veredicto::Aprovada => "aprovada",
            Veredicto::NegadaPeloModo => "negada-modo",
            Veredicto::NegadaNaAprovacao => "negada-card",
            Veredicto::Cancelada => "cancelada",
            Veredicto::CaiuNaAprovacao => "caiu-card",
            Veredicto::Duplicada => "duplicada",
        }
    }

    /// A palavra legível no idioma da vez, para o texto que vai ao modelo. O cartão
    /// leva a cru, e as duas portas respondem pela mesma linha da mesma tabela.
    pub fn palavra(&self) -> String {
        let chave = format!("registro.veredicto.{}", self.nome());
        if tem_texto(&chave) { tr(&chave, &[]) } else { self.nome().to_string() }
    }

    /// A consulta por veredicto aceita texto livre vindo do modelo, e um nome que não
    /// está na lista é recusa e não filtro silencioso: `negada` sozinho poderia
    /// significar as três recusas, e devolver «nenhuma ação» lido como notícia boa é
    /// o contrário do que a tabela diz.
    pub fn de_palavra(texto: &str) -> Option<Veredicto> {
        let dito = texto.trim().to_lowercase();
        Veredicto::TODOS.into_iter().find(|v| v.nome() == dito)
    }
}

/// O estado da corrente, como a conferência o devolve. Serializa em palavra de máquina
/// — "vazia", "integra", "cortada", "rompida" — porque a frase legível sai do idioma na
/// tela, e um cartão que embutisse texto traduzido congelaria a língua para todos os
/// idiomas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Estado {
    /// Nada gravado ainda.
    Vazia,
    /// Cada linha fecha com a anterior desde a raiz.
    Integra,
    /// As linhas presentes fecham entre si, mas a mais antiga não nasce da raiz: a
    /// poda levou o começo. É o estado normal de um registro vivido.
    Cortada,
    /// Uma linha mentiu sobre si mesma ou sobre a vizinha.
    Rompida,
}

impl Estado {
    pub const TODOS: [Estado; 4] =
        [Estado::Vazia, Estado::Integra, Estado::Cortada, Estado::Rompida];

    pub const fn nome(&self) -> &'static str {
        match self {
            Estado::Vazia => "vazia",
            Estado::Integra => "integra",
            Estado::Cortada => "cortada",
            Estado::Rompida => "rompida",
        }
    }

    pub fn palavra(&self) -> String {
        let chave = format!("registro.estado.{}", self.nome());
        if tem_texto(&chave) { tr(&chave, &[]) } else { self.nome().to_string() }
    }
}

/// A conferência inteira, com o número de linhas que ela percorreu e onde parou.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verificacao {
    pub estado: Estado,
    pub linhas: i64,
    /// Linhas que a aritmética diz estarem fora: `máx(seq) - count`. A poda é a causa
    /// prevista; qualquer outra causa aparece aqui como número.
    pub podadas: i64,
    /// A linha onde a conferência parou, quando o estado é `rompida`.
    pub seq: Option<i64>,
    /// `elo` é a vizinha errada, `conteudo` é a linha que não fecha consigo mesma. Os
    /// dois significam coisas diferentes para quem vai olhar o arquivo.
    pub motivo: Option<&'static str>,
    /// Acréscimos que a tabela recusou desde que o processo abriu o registro. Uma
    /// linha que não entrou não quebra a corrente — ela simplesmente não está —, e é
    /// por isso que este número precisa aparecer: é a única marca do buraco.
    pub falhas: u64,
    /// A nota deixada quando o arquivo encontrado estava ilegível e foi posto de lado
    /// para este processo abrir um novo.
    pub quarentena: Option<String>,
}

impl Verificacao {
    /// O texto que o modelo lê. Os quatro estados têm frase própria porque a
    /// diferença entre eles é o que se faz depois: `cortada` não pede nada, `rompida`
    /// pede que se olhe o arquivo.
    pub fn texto(&self) -> String {
        match self.estado {
            Estado::Vazia => tr("registro.estadoVazia", &[]),
            Estado::Integra => {
                tr("registro.estadoIntegra", &[("linhas", &self.linhas.to_string())])
            }
            Estado::Cortada => tr("registro.estadoCortada", &[
                ("linhas", &self.linhas.to_string()),
                ("podadas", &self.podadas.to_string()),
            ]),
            Estado::Rompida => tr("registro.estadoRompida", &[
                ("linhas", &self.linhas.to_string()),
                ("seq", &self.seq.map(|s| s.to_string()).unwrap_or_default()),
                ("motivo", &self.motivo.unwrap_or("elo").to_string()),
            ]),
        }
    }
}

/// O que uma linha afirma. `turno` ausente é chamada manual ou externa — a mesma
/// leitura que o gate já faz do mesmo campo.
#[derive(Debug, Clone)]
pub struct Entrada {
    pub ts: i64,
    pub conector: String,
    pub ferramenta: String,
    pub efeito: String,
    pub modo: String,
    pub veredicto: Veredicto,
    pub turno: Option<i64>,
    pub duracao_ms: i64,
    pub ok: bool,
    pub alvo: String,
    pub segredos: Vec<String>,
    pub bytes: usize,
}

impl Entrada {
    /// A linha como ela é conhecida no instante em que o gate decide. O que aconteceu
    /// depois — duração, se deu certo, o texto da falha — entra por [`Entrada::fechar`].
    pub fn abrir(
        conector: &str,
        ferramenta: &str,
        efeito: ToolEffect,
        modo: AgentMode,
        veredicto: Veredicto,
        turno: Option<u64>,
        argumentos: &Map<String, Value>,
    ) -> Self {
        let crua = Value::Object(argumentos.clone()).to_string();
        Self {
            ts: agora_ms(),
            conector: conector.to_string(),
            ferramenta: ferramenta.to_string(),
            efeito: maquina(efeito),
            modo: maquina(modo),
            veredicto,
            turno: turno.map(|t| i64::try_from(t).unwrap_or(i64::MAX)),
            duracao_ms: 0,
            ok: false,
            alvo: esqueleto(&Value::Object(argumentos.clone())),
            segredos: nomes_de_formas(&crua),
            bytes: crua.len(),
        }
    }

    /// Fecha a linha com o que a ferramenta devolveu. A falha entra no mesmo campo do
    /// alvo porque um erro sem texto não diz nada a quem consulta depois, e ela já sai
    /// rubricado.
    pub fn fechar(&mut self, duracao_ms: u64, ok: bool, falha: Option<&str>) {
        self.duracao_ms = duracao_ms.min(i64::MAX as u64) as i64;
        self.ok = ok;
        if let Some(texto) = falha {
            let cortado = cortar(&redigir(texto), LIMITE_FALHA);
            self.alvo = if self.alvo.is_empty() {
                cortado
            } else {
                format!("{} · {}", self.alvo, cortado)
            };
        }
    }
}

/// A linha como ela está na tabela, lida de volta.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Acao {
    pub seq: i64,
    pub ts: i64,
    pub conector: String,
    pub ferramenta: String,
    pub efeito: String,
    pub modo: String,
    pub veredicto: String,
    pub turno: Option<i64>,
    pub duracao_ms: i64,
    pub ok: bool,
    pub alvo: String,
    pub segredos: Vec<String>,
    pub bytes: i64,
    pub hash: String,
    pub anterior: String,
}

impl Acao {
    pub fn cartao(&self) -> AcaoCartao {
        AcaoCartao {
            seq: self.seq,
            ts: self.ts,
            conector: self.conector.clone(),
            ferramenta: self.ferramenta.clone(),
            efeito: self.efeito.clone(),
            modo: self.modo.clone(),
            veredicto: self.veredicto.clone(),
            turno: self.turno,
            duracao_ms: self.duracao_ms,
            ok: self.ok,
            alvo: self.alvo.clone(),
            segredos: self.segredos.clone(),
            bytes: self.bytes,
        }
    }

    /// A linha que o modelo lê, numerada pela consulta e não pelo banco: o `seq` vai
    /// junto, então a pessoa pode citar os dois sem ambiguidade.
    pub fn linha(&self, posi: usize, agora: i64) -> String {
        let resultado =
            if self.ok { tr("registro.resultadoOk", &[]) } else { tr("registro.resultadoFalha", &[]) };
        let veredicto = Veredicto::TODOS
            .into_iter()
            .find(|v| v.nome() == self.veredicto)
            .map(|v| v.palavra())
            .unwrap_or_else(|| self.veredicto.clone());
        let segredo = if self.segredos.is_empty() {
            String::new()
        } else {
            format!(" {}", tr("registro.comSegredo", &[("formas", &self.segredos.join("+"))]))
        };
        format!(
            "{}. #{} {} — {} — {} — {} — {} ms{segredo}",
            posi,
            self.seq,
            self.ferramenta,
            veredicto,
            idade(agora - self.ts),
            resultado,
            self.duracao_ms,
        )
    }

    /// A linha reconvertida no que ela afirmava na hora de entrar. É pela mesma porta
    /// do [`corpo`] original, o que é o ponto: uma conferência que reimplementasse a
    /// sintaxe provaria a própria sintaxe, e não o arquivo.
    fn entrada(&self) -> Result<Entrada> {
        Ok(Entrada {
            ts: self.ts,
            conector: self.conector.clone(),
            ferramenta: self.ferramenta.clone(),
            efeito: self.efeito.clone(),
            modo: self.modo.clone(),
            // Um veredicto que este código não conhece mais não pode virar
            // «permitida» em silêncio: a linha é reportada como ilegível, que é o
            // fato, em vez de reescrita com uma decisão que ela não teve.
            veredicto: Veredicto::de_palavra(&self.veredicto).ok_or_else(|| {
                anyhow!(tr("erros.registroVeredicto", &[
                    ("nome", &self.veredicto),
                    ("lista", &veredictos()),
                ]))
            })?,
            turno: self.turno,
            duracao_ms: self.duracao_ms,
            ok: self.ok,
            alvo: self.alvo.clone(),
            segredos: self.segredos.clone(),
            bytes: usize::try_from(self.bytes.max(0)).unwrap_or(usize::MAX),
        })
    }
}

/// O recorte de uma consulta. Tudo ausente é «sem filtro», nunca «nada»: uma consulta
/// vazia devolve as mais recentes, que é o que alguém quer ver.
#[derive(Debug, Clone)]
pub struct Filtro {
    pub conector: Option<String>,
    pub ferramenta: Option<String>,
    pub veredicto: Option<Veredicto>,
    /// Milissegundos de época: só o que aconteceu depois disto.
    pub desde: Option<i64>,
    pub ate: Option<i64>,
    pub limite: usize,
}

impl Default for Filtro {
    fn default() -> Self {
        Self {
            conector: None,
            ferramenta: None,
            veredicto: None,
            desde: None,
            ate: None,
            limite: LIMITE_PADRAO,
        }
    }
}

// ---------------------------------------------------------------------------
// A corrente
// ---------------------------------------------------------------------------

/// A palavra de máquina dum tipo que já é `Serialize` em kebab-case. Uma lista escrita
/// à mão aqui seria uma segunda verdade sobre o mesmo enum, e a do `permissions` é a
/// que a API e a tela já leem.
fn maquina<T: Serialize>(valor: T) -> String {
    serde_json::to_value(valor)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "desconhecido".to_string())
}

fn agora_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default()
}

/// Corta no limite de caracteres, dizendo quantos ficaram de fora. Um corte calado é a
/// linha mais curta possível parecendo a linha inteira.
fn cortar(texto: &str, limite: usize) -> String {
    let total = texto.chars().count();
    if total <= limite {
        return texto.to_string();
    }
    let kept: String = texto.chars().take(limite).collect();
    format!("{kept}…(+{})", total - limite)
}

/// As classes de segredo dum texto, ordenadas e sem repetida: a ordem estável é o que
/// faz o mesmo argumento produzir a mesma linha em dois processos.
fn nomes_de_formas(texto: &str) -> Vec<String> {
    let mut nomes: Vec<String> =
        formas(texto).into_iter().map(|m| m.forma.nome().to_string()).collect();
    nomes.sort();
    nomes.dedup();
    nomes
}

/// Um pedaço do corpo, com o próprio comprimento na frente. Sem o prefixo,
/// `["ab","c"]` e `["a","bc"]` teriam bytes idênticos — que é exatamente como uma
/// linha forjada passaria numa conferência feita por concatenação simples.
fn pedaco(saida: &mut Vec<u8>, trecho: &[u8]) {
    saida.extend_from_slice(&(trecho.len() as u64).to_le_bytes());
    saida.extend_from_slice(trecho);
}

/// O corpo canônico: tudo que a linha afirma, menos o número de registro e os dois
/// hashes. O `seq` fica de fora de propósito — ele é dado pelo banco, e uma linha cujo
/// hash dependesse dele não poderia ser calculada antes do `INSERT`.
fn corpo(e: &Entrada) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(e.alvo.len() + 128);
    pedaco(&mut bytes, e.ts.to_string().as_bytes());
    pedaco(&mut bytes, e.conector.as_bytes());
    pedaco(&mut bytes, e.ferramenta.as_bytes());
    pedaco(&mut bytes, e.efeito.as_bytes());
    pedaco(&mut bytes, e.modo.as_bytes());
    pedaco(&mut bytes, e.veredicto.nome().as_bytes());
    // `-` é o nada. Um dígito nunca é um traço, então «sem turno» não se confunde com
    // «turno de texto vazio».
    pedaco(&mut bytes, e.turno.map(|t| t.to_string()).unwrap_or_else(|| "-".into()).as_bytes());
    pedaco(&mut bytes, e.duracao_ms.to_string().as_bytes());
    pedaco(&mut bytes, if e.ok { b"ok" } else { b"falha" });
    pedaco(&mut bytes, e.alvo.as_bytes());
    pedaco(&mut bytes, e.segredos.join(",").as_bytes());
    pedaco(&mut bytes, e.bytes.to_string().as_bytes());
    bytes
}

fn sha256(pedaços: &[&[u8]]) -> String {
    let mut cuba = Sha256::new();
    for trecho in pedaços {
        cuba.update((trecho.len() as u64).to_le_bytes());
        cuba.update(trecho);
    }
    let soma = cuba.finalize();
    let mut texto = String::with_capacity(soma.len() * 2);
    for byte in soma.iter() {
        texto.push_str(&format!("{byte:02x}"));
    }
    texto
}

/// O fecho de uma linha: a corrente até aqui.
fn fecho(anterior: &str, corpo: &[u8]) -> String {
    sha256(&[anterior.as_bytes(), corpo])
}

// ---------------------------------------------------------------------------
// O esqueleto dos argumentos
// ---------------------------------------------------------------------------

/// Os argumentos como o registro os guarda: as chaves, os valores curtos rubricados, e
/// o tamanho no lugar do corpo.
pub fn esqueleto(valor: &Value) -> String {
    let mut saida = String::new();
    espremer(valor, &mut saida, 0);
    cortar(&redigir(&saida), LIMITE_ESQUELETO)
}

fn espremer(valor: &Value, saida: &mut String, profundidade: usize) {
    match valor {
        Value::Object(mapa) if profundidade < PROFUNDIDADE => {
            saida.push('{');
            for (i, (chave, filho)) in mapa.iter().enumerate() {
                if i > 0 {
                    saida.push_str(", ");
                }
                saida.push_str(chave);
                saida.push_str(": ");
                espremer(filho, saida, profundidade + 1);
            }
            saida.push('}');
        }
        // Passada a cota de profundidade, o que para de entrar é o valor — que é onde
        // o corpo mora. A chave continua legível.
        Value::Object(mapa) => {
            saida.push('{');
            saida.push_str(
                &mapa.keys().take(AMOSTRA_LISTA).cloned().collect::<Vec<_>>().join(", "),
            );
            if mapa.len() > AMOSTRA_LISTA {
                saida.push_str(&format!(", +{}", mapa.len() - AMOSTRA_LISTA));
            }
            saida.push('}');
        }
        Value::Array(itens) => {
            saida.push('[');
            for (i, item) in itens.iter().take(AMOSTRA_LISTA).enumerate() {
                if i > 0 {
                    saida.push_str(", ");
                }
                espremer(item, saida, profundidade + 1);
            }
            if itens.len() > AMOSTRA_LISTA {
                saida.push_str(&format!(", +{}", itens.len() - AMOSTRA_LISTA));
            }
            saida.push(']');
        }
        Value::String(texto) => {
            saida.push('"');
            saida.push_str(&cortar(&redigir(texto), LIMITE_TEXTO));
            saida.push('"');
        }
        outra => saida.push_str(&outra.to_string()),
    }
}

/// As classes de segredo presentes num conjunto de argumentos, sem o byte de nenhuma
/// delas. É a mesma conta que [`Entrada::abrir`] faz, exposta para o teste poder
/// conferir a contagem sem passar por uma linha de tabela.
pub fn formas_de_segredo(argumentos: &Map<String, Value>) -> Vec<String> {
    nomes_de_formas(&Value::Object(argumentos.clone()).to_string())
}

/// Tempo decorrido em unidade curta, legível nas duas línguas do aplicativo.
fn idade(ms: i64) -> String {
    let seg = (ms / 1_000).max(0);
    if seg < 60 {
        return format!("{seg} s");
    }
    if seg < 3_600 {
        return format!("{} min", seg / 60);
    }
    if seg < 86_400 {
        return format!("{} h", seg / 3_600);
    }
    format!("{} d", seg / 86_400)
}

// ---------------------------------------------------------------------------
// O banco
// ---------------------------------------------------------------------------

const LINHAS_SQL: &str = "SELECT seq, ts, conector, ferramenta, efeito, modo, veredicto,
       turno, duracao_ms, ok, alvo, segredos, bytes, hash, anterior FROM acoes";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS acoes (
  seq         INTEGER PRIMARY KEY AUTOINCREMENT,
  ts          INTEGER NOT NULL,
  conector    TEXT NOT NULL,
  ferramenta  TEXT NOT NULL,
  efeito      TEXT NOT NULL,
  modo        TEXT NOT NULL,
  veredicto   TEXT NOT NULL,
  turno       INTEGER,
  duracao_ms  INTEGER NOT NULL,
  ok          INTEGER NOT NULL,
  alvo        TEXT NOT NULL,
  segredos    TEXT NOT NULL,
  bytes       INTEGER NOT NULL,
  hash        TEXT NOT NULL,
  anterior    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS acoes_ts ON acoes (ts DESC);
CREATE INDEX IF NOT EXISTS acoes_ferramenta ON acoes (ferramenta, seq DESC);
CREATE INDEX IF NOT EXISTS acoes_veredicto ON acoes (veredicto, seq DESC);
";

#[derive(Debug)]
pub struct Registro {
    conexao: Mutex<Connection>,
    /// O teto desta instância. Produção usa [`TETO_LINHAS`]; o valor é campo porque a
    /// poda só é conferível passando dela, e reimplementar a regra num teste provaria a
    /// reimplementação.
    teto: i64,
    /// Acréscimos recusados pela tabela. Visível em `acoes_verificar` porque uma linha
    /// que não entrou não deixa rastro na corrente, e um histórico mudo sobre o próprio
    /// buraco não é histórico.
    falhas: AtomicU64,
    quarentena: Mutex<Option<String>>,
}

impl Registro {
    /// Abre (ou cria) o arquivo e garante o esquema. Um banco ilegível é posto de lado
    /// com o nome que tinha, e não apagado: quem vai olhar o que aconteceu é a pessoa,
    /// e não este processo. Um banco de versão mais nova que este binário não é posto de
    /// lado nem alterado — é recusado com o número que ele traz.
    pub fn abrir(caminho: &Path) -> Result<Arc<Self>> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow!(tr("erros.registroPasta", &[("detalhe", &e.to_string())]))
            })?;
        }
        match abrir_da_vez(caminho, TETO_LINHAS) {
            Ok(registro) => Ok(registro),
            Err(Recusa::Futuro(e)) => Err(e),
            Err(Recusa::Danificado(primeiro)) => {
                let causa = primeiro.to_string();
                let nota = isolar(caminho, &causa).map_err(|e| {
                    anyhow!(tr("erros.registroQuarentena", &[
                        ("detalhe", &e.to_string()),
                        ("causa", &causa),
                    ]))
                })?;
                let registro = abrir_da_vez(caminho, TETO_LINHAS).map_err(|segundo| {
                    anyhow!(tr("erros.registroAbrir", &[
                        ("detalhe", &segundo.dizer()),
                        ("causa", &causa),
                    ]))
                })?;
                *trava_estado(&registro.quarentena) = Some(nota);
                Ok(registro)
            }
        }
    }

    /// Um registro de teste, na memória do processo e não na pasta de dados de quem corre
    /// a suíte. Nenhuma linha escrita aqui sobrevive ao teste.
    pub fn em_memoria() -> Result<Arc<Self>> {
        Self::na_memoria(TETO_LINHAS)
    }

    /// O mesmo banco de memória com outro teto de poda. Só para o teste chegar à poda sem
    /// escrever vinte mil linhas; a produção chama [`Registro::abrir`], que sempre usa
    /// [`TETO_LINHAS`].
    pub fn com_teto(teto: i64) -> Result<Arc<Self>> {
        Self::na_memoria(teto)
    }

    fn na_memoria(teto: i64) -> Result<Arc<Self>> {
        let mut conexao = Connection::open_in_memory().map_err(|e| {
            anyhow!(tr("erros.registroAbrir", &[
                ("detalhe", &e.to_string()),
                ("causa", &"memória".to_string()),
            ]))
        })?;
        instalar(&mut conexao).map_err(|r| anyhow!("{}", r.dizer()))?;
        Ok(Arc::new(Registro {
            conexao: Mutex::new(conexao),
            teto,
            falhas: AtomicU64::new(0),
            quarentena: Mutex::new(None),
        }))
    }

    pub fn quarentena(&self) -> Option<String> {
        trava_estado(&self.quarentena).clone()
    }

    pub fn falhas(&self) -> u64 {
        self.falhas.load(Ordering::Relaxed)
    }

    /// Acrescenta uma linha e devolve o que ficou no disco, com os dois hashes.
    ///
    /// A transação é `IMMEDIATE` de propósito: o que ela protege não é um segundo fio
    /// deste processo — a `Mutex` já protege isso — é um segundo processo com o mesmo
    /// arquivo, que acontece quando a pessoa abre dois Aether. Sob `DEFERRED`, os dois
    /// leriam a mesma cabeça da corrente e escreveriam duas linhas filhas dela, e a
    /// conferência chamaria uma delas de rompida.
    pub fn registrar(&self, entrada: &Entrada) -> Result<Acao> {
        let mut conexao = trava_estado(&self.conexao);
        let transacao = conexao
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| self.recusa_erro(&e))?;
        let anterior: String = transacao
            .query_row("SELECT hash FROM acoes ORDER BY seq DESC LIMIT 1", [], |l| l.get(0))
            .unwrap_or_else(|_| RAIZ.to_string());
        let corpo = corpo(entrada);
        let hash = fecho(&anterior, &corpo);
        transacao
            .execute(
                "INSERT INTO acoes (ts, conector, ferramenta, efeito, modo, veredicto, turno,
                                   duracao_ms, ok, alvo, segredos, bytes, hash, anterior)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                params![
                    entrada.ts,
                    entrada.conector,
                    entrada.ferramenta,
                    entrada.efeito,
                    entrada.modo,
                    entrada.veredicto.nome(),
                    entrada.turno,
                    entrada.duracao_ms,
                    i64::from(entrada.ok),
                    entrada.alvo,
                    entrada.segredos.join(","),
                    entrada.bytes as i64,
                    hash,
                    anterior,
                ],
            )
            .map_err(|e| self.recusa_erro(&e))?;
        let seq = transacao.last_insert_rowid();
        if seq % PASSO_PODA == 0 {
            // O offset é `teto - 1` porque a linha contada é a que fica: tudo abaixo
            // dela é mais antigo que o teto.
            transacao
                .execute(
                    "DELETE FROM acoes WHERE seq <
                       (SELECT seq FROM acoes ORDER BY seq DESC LIMIT 1 OFFSET ?1)",
                    params![self.teto - 1],
                )
                .map_err(|e| self.recusa_erro(&e))?;
        }
        transacao.commit().map_err(|e| self.recusa_erro(&e))?;
        Ok(Acao {
            seq,
            ts: entrada.ts,
            conector: entrada.conector.clone(),
            ferramenta: entrada.ferramenta.clone(),
            efeito: entrada.efeito.clone(),
            modo: entrada.modo.clone(),
            veredicto: entrada.veredicto.nome().to_string(),
            turno: entrada.turno,
            duracao_ms: entrada.duracao_ms,
            ok: entrada.ok,
            alvo: entrada.alvo.clone(),
            segredos: entrada.segredos.clone(),
            bytes: entrada.bytes as i64,
            hash,
            anterior,
        })
    }

    /// Um acréscimo que a tabela recusou. A corrente não quebra — a linha nunca existiu
    /// — mas o buraco precisa de uma marca, e ela é este contador.
    fn recusa_erro(&self, erro: &rusqlite::Error) -> anyhow::Error {
        self.falhas.fetch_add(1, Ordering::Relaxed);
        anyhow!(tr("erros.registroGravar", &[("detalhe", &erro.to_string())]))
    }

    /// As linhas mais recentes, da mais nova para a mais antiga, no recorte pedido.
    pub fn recentes(&self, filtro: &Filtro) -> Result<Vec<Acao>> {
        let mut sql = String::from(LINHAS_SQL);
        let mut args: Vec<Marra> = Vec::new();
        let mut condicoes: Vec<&str> = Vec::new();
        if let Some(texto) = &filtro.conector {
            condicoes.push("conector = ?");
            args.push(Marra::Text(texto.clone()));
        }
        if let Some(texto) = &filtro.ferramenta {
            condicoes.push("ferramenta = ?");
            args.push(Marra::Text(texto.clone()));
        }
        if let Some(veredicto) = filtro.veredicto {
            condicoes.push("veredicto = ?");
            args.push(Marra::Text(veredicto.nome().to_string()));
        }
        if let Some(desde) = filtro.desde {
            condicoes.push("ts >= ?");
            args.push(Marra::Integer(desde));
        }
        if let Some(ate) = filtro.ate {
            condicoes.push("ts <= ?");
            args.push(Marra::Integer(ate));
        }
        if !condicoes.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&condicoes.join(" AND "));
        }
        sql.push_str(" ORDER BY seq DESC LIMIT ?");
        args.push(Marra::Integer(filtro.limite as i64));
        self.consulta(&sql, &args)
    }

    /// Linhas na tabela inteira. O cartão precisa dizer quantas ficaram de fora da
    /// consulta, e «quantas» sem filtro é o tamanho do histórico.
    pub fn total(&self) -> Result<i64> {
        let conexao = trava_estado(&self.conexao);
        conexao
            .query_row("SELECT COUNT(*) FROM acoes", [], |l| l.get::<_, i64>(0))
            .map_err(|e| erro_de_leitura(&e))
    }

    /// Percorre a corrente toda e confere cada fecho contra o disco.
    ///
    /// Duas coisas são conferidas, e elas não são a mesma: o elo com a linha de antes
    /// (`elo`) e a linha consigo mesma (`conteudo`). Um arquivo com o meio apagado
    /// quebra o primeiro sem tocar no segundo; uma linha reescrita byte a byte quebra só
    /// o segundo.
    pub fn verificar(&self) -> Result<Verificacao> {
        let todas = self.consulta(&format!("{LINHAS_SQL} ORDER BY seq ASC"), &[])?;
        let linhas = todas.len() as i64;
        let topo = todas.last().map(|a| a.seq).unwrap_or(0);
        let podadas = topo - linhas;
        let defeito = corrente_quebrada(&todas);
        let estado = if todas.is_empty() {
            Estado::Vazia
        } else if defeito.is_some() {
            Estado::Rompida
        } else if todas[0].anterior != RAIZ {
            // Sem defeito e com a cabeça nascendo de outra coisa que não a raiz, o começo
            // do histórico saiu da tabela. A poda é a causa prevista.
            Estado::Cortada
        } else {
            Estado::Integra
        };
        let (seq, motivo) = match defeito {
            Some((seq, motivo)) => (seq, Some(motivo)),
            None => (None, None),
        };
        Ok(Verificacao {
            estado,
            linhas,
            podadas,
            seq,
            motivo,
            falhas: self.falhas(),
            quarentena: self.quarentena(),
        })
    }

    /// Uma consulta devolvendo as linhas na ordem pedida pelo SQL. As duas portas de
    /// leitura passam por aqui, então o leitor de linha é um só — duas cópias dele
    /// seriam duas noções do que é uma linha válida.
    fn consulta(&self, sql: &str, args: &[Marra]) -> Result<Vec<Acao>> {
        let conexao = trava_estado(&self.conexao);
        let mut declaracao = conexao.prepare(sql).map_err(|e| erro_de_leitura(&e))?;
        let amarras: Vec<&dyn rusqlite::ToSql> =
            args.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
        let linhas = declaracao
            .query_map(amarras.as_slice(), |linha| {
                Ok(Acao {
                    seq: linha.get(0)?,
                    ts: linha.get(1)?,
                    conector: linha.get(2)?,
                    ferramenta: linha.get(3)?,
                    efeito: linha.get(4)?,
                    modo: linha.get(5)?,
                    veredicto: linha.get(6)?,
                    turno: linha.get(7)?,
                    duracao_ms: linha.get(8)?,
                    ok: linha.get::<_, i64>(9)? != 0,
                    alvo: linha.get(10)?,
                    segredos: linha
                        .get::<_, String>(11)?
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect(),
                    bytes: linha.get(12)?,
                    hash: linha.get(13)?,
                    anterior: linha.get(14)?,
                })
            })
            .map_err(|e| erro_de_leitura(&e))?;
        let mut saida = Vec::new();
        for linha in linhas {
            saida.push(linha.map_err(|e| erro_de_leitura(&e))?);
        }
        Ok(saida)
    }
}

fn erro_de_leitura(erro: &rusqlite::Error) -> anyhow::Error {
    anyhow!(tr("erros.registroLer", &[("detalhe", &erro.to_string())]))
}

/// O primeiro defeito da corrente, como `(linha, motivo)`, ou `None` quando ela bate.
///
/// Os dois motivos não são a mesma coisa e a pessoa precisa saber qual deles aconteceu:
/// `elo` é uma linha que não nasce da anterior — apagaram o meio do histórico; `conteudo`
/// é uma linha que não bate consigo mesma — reescreveram seu texto no disco, ou ele saiu
/// de um vocabulário que este código já não conhece.
///
/// A primeira linha da tabela nunca é conferida contra a raiz. Ela pode nascer da raiz —
/// num histórico que a poda ainda não tocou é exatamente o que acontece — ou nascer duma
/// cabeça que a poda cortou, e as duas situações são legais. Dizer que a primeira precisa
/// fechar com a raiz chamaria `rompida` ao histórico vivo de qualquer aplicativo usado por
/// mais de uma sessão, que é o estado normal. O que se confere a partir dela é o elo de
/// cada linha com a sua vizinha de cima, e é isso que a poda não ableia.
fn corrente_quebrada(todas: &[Acao]) -> Option<(Option<i64>, &'static str)> {
    let mut restantes = todas.iter();
    let Some(primeira) = restantes.next() else {
        return None;
    };
    if conteudo_errado(primeira) {
        return Some((Some(primeira.seq), "conteudo"));
    }
    let mut espera = primeira.hash.clone();
    for acao in restantes {
        if acao.anterior != espera {
            return Some((Some(acao.seq), "elo"));
        }
        if conteudo_errado(acao) {
            return Some((Some(acao.seq), "conteudo"));
        }
        espera = acao.hash.clone();
    }
    None
}

/// A linha fecha consigo mesma? `entrada()` recusar conta como conteúdo: sem ler a linha
/// não há como recalcular o fecho, então chamar aquilo de `integra` seria afirmar o que
/// não se conferiu.
fn conteudo_errado(acao: &Acao) -> bool {
    acao
        .entrada()
        .map(|entrada| fecho(&acao.anterior, &corpo(&entrada)) != acao.hash)
        .unwrap_or(true)
}

/// Por que a montagem de um arquivo recusou. Os dois casos pedem reações diferentes, e
/// confundi-los custa histórico: um banco ilegível é posto de lado para o aplicativo
/// voltar a funcionar, mas um banco de um executável mais novo é exatamente o arquivo
/// que a pessoa quer — movê-lo para um nome `.danificado-` apagaria o histórico dela
/// porque este binário é que é velho.
enum Recusa {
    Danificado(anyhow::Error),
    Futuro(anyhow::Error),
}

impl Recusa {
    fn dizer(&self) -> String {
        match self {
            Recusa::Danificado(e) | Recusa::Futuro(e) => e.to_string(),
        }
    }
}

/// Abre o arquivo e monta o esquema. Só [`Registro::abrir`] chama, e é ela quem decide
/// o que fazer com cada recusa.
fn abrir_da_vez(caminho: &Path, teto: i64) -> std::result::Result<Arc<Registro>, Recusa> {
    let mut conexao = Connection::open(caminho).map_err(|e| {
        Recusa::Danificado(anyhow!(tr("erros.registroAbrir", &[
            ("detalhe", &e.to_string()),
            ("causa", &caminho.display().to_string()),
        ])))
    })?;
    instalar(&mut conexao)?;
    Ok(Arc::new(Registro {
        conexao: Mutex::new(conexao),
        teto,
        falhas: AtomicU64::new(0),
        quarentena: Mutex::new(None),
    }))
}

/// A montagem de verdade: as pragmas, o esquema e a conferência de versão.
///
/// `synchronous=FULL` é o preço de uma promessa. Em WAL, `NORMAL` sobrevive a queda do
/// processo mas não a queda da máquina, e o que se perderia são os últimos acréscimos —
/// um histórico que encurta em silêncio depois de um blecaute não é um histórico. FULL
/// fsynca cada commit, o que custa poucos milissegundos por chamada de ferramenta.
fn instalar(conexao: &mut Connection) -> std::result::Result<(), Recusa> {
    // A causa vem nomeada em cada recusa: "não abri o registro" sem dizer em que passo
    // manda a pessoa reinstalar o aplicativo por nada.
    let causa_de = |nome: &str, e: rusqlite::Error| {
        Recusa::Danificado(anyhow!(tr("erros.registroAbrir", &[
            ("detalhe", &e.to_string()),
            ("causa", &nome.to_string()),
        ])))
    };
    conexao.busy_timeout(Duration::from_secs(5)).map_err(|e| causa_de("busy_timeout", e))?;
    conexao
        .pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| causa_de("journal_mode", e))?;
    conexao
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|e| causa_de("synchronous", e))?;
    let versao: i64 = conexao
        .query_row("PRAGMA user_version", [], |l| l.get(0))
        .map_err(|e| causa_de("user_version", e))?;
    if versao > VERSAO {
        // Um arquivo mais novo do que este executável não é reescrito por baixo: um
        // esquema que este código não conhece produziria linhas cujo corpo ele calcularia
        // errado, e a corrente passaria verde sobre um estrago. É recusa terminal — o
        // arquivo fica onde está, intacto, porque o velho aqui é este binário.
        return Err(Recusa::Futuro(anyhow!(tr("erros.registroFuturo", &[
            ("versao", &versao.to_string()),
        ]))));
    }
    // `IF NOT EXISTS` nos dois casos: num banco zero é a criação, num banco na versão é
    // o nada, e num banco que tem a tabela mas perdeu um índice ele volta.
    conexao.execute_batch(SCHEMA).map_err(|e| causa_de("esquema", e))?;
    if versao == 0 {
        conexao
            .pragma_update(None, "user_version", VERSAO)
            .map_err(|e| causa_de("user_version", e))?;
    }
    Ok(())
}

/// Põe um banco ilegível de lado, com o nome que tinha e o instante em que ele foi posto
/// lá. Os arquivos `-wal` e `-shm` vão junto: deixá-los para trás faria o arquivo
/// isolado impossível de abrir depois, que é o oposto do motivo de isolá-lo.
fn isolar(caminho: &Path, causa: &str) -> Result<String> {
    let nome = format!(
        "{}.danificado-{}",
        caminho.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| ARQUIVO.into()),
        agora_ms()
    );
    let destino = caminho.with_file_name(nome.clone());
    std::fs::rename(caminho, &destino)?;
    let sufixo = |ext: &str| format!("{nome}-{ext}");
    para_lado(
        &caminho.with_file_name(format!("{}-wal", ARQUIVO)),
        &caminho.with_file_name(sufixo("wal")),
    );
    para_lado(
        &caminho.with_file_name(format!("{}-shm", ARQUIVO)),
        &caminho.with_file_name(sufixo("shm")),
    );
    Ok(cortar(
        &tr("registro.quarentena", &[("arquivo", &nome), ("causa", &causa.to_string())]),
        LIMITE_QUARENTENA,
    ))
}

fn para_lado(origem: &Path, destino: &Path) {
    if origem.exists() {
        let _ = std::fs::rename(origem, destino);
    }
}

// ---------------------------------------------------------------------------
// As ferramentas
// ---------------------------------------------------------------------------

pub fn catalogo() -> Vec<Ferramenta> {
    vec![
        ferramenta(
            "acoes_recentes",
            "acoesRecentes",
            ToolEffect::ReadOnly,
            objeto(
                json!({
                    "conector": campo("string", "conector"),
                    "ferramenta": campo("string", "ferramenta"),
                    "veredicto": campo("string", "veredicto"),
                    "minutos": campo("integer", "minutos"),
                    "limite": campo("integer", "limite"),
                }),
                &[],
            ),
        ),
        ferramenta(
            "acoes_verificar",
            "acoesVerificar",
            ToolEffect::ReadOnly,
            objeto(json!({}), &[]),
        ),
    ]
}

/// O roteamento de `Execucao::ferramenta` precisa decidir sem montar o catálogo: o nome
/// é estável, e o teste abaixo cobra que os dois digam a mesma coisa.
pub fn e_ferramenta(nome: &str) -> bool {
    FERRAMENTAS.contains(&nome)
}

/// Síncrono de propósito: quem chama roda isto numa tarefa bloqueante, como as outras
/// ferramentas do aplicativo.
pub fn executar(nome: &str, argumentos: Value, registro: &Registro) -> Result<Saida> {
    let args = match argumentos {
        Value::Object(mapa) => mapa,
        _ => bail!(tr("erros.argumentosInvalidos", &[])),
    };
    match nome {
        "acoes_recentes" => recentes(&args, registro),
        "acoes_verificar" => verificar_ferramenta(registro),
        outra => bail!(tr("erros.ferramentaInexistente", &[
            ("nome", &format!("{}__{outra}", local::CONECTOR)),
            ("lista", &lista()),
        ])),
    }
}

fn lista() -> String {
    catalogo().into_iter().map(|t| t.nome).collect::<Vec<_>>().join(", ")
}

fn veredictos() -> String {
    Veredicto::TODOS.into_iter().map(|v| v.nome()).collect::<Vec<_>>().join(", ")
}

/// O recorte pedido, montado num lugar só. A ferramenta e a tela leem a mesma folha
/// com as mesmas regras — inclusive a recusa de um veredicto que não existe e de um
/// limite fora do teto — porque duas validações de porta são dois acordos, e um deles
/// sempre fica mais velho que o outro.
pub fn recorte(
    conector: Option<String>,
    ferramenta: Option<String>,
    veredicto: Option<&str>,
    minutos: Option<usize>,
    limite: Option<usize>,
) -> Result<Filtro> {
    let mut filtro = Filtro { conector, ferramenta, ..Default::default() };
    if let Some(dito) = veredicto {
        match Veredicto::de_palavra(dito) {
            Some(v) => filtro.veredicto = Some(v),
            None => bail!(tr("erros.registroVeredicto", &[("nome", dito), ("lista", &veredictos())])),
        }
    }
    if let Some(minutos) = minutos {
        let ms = i64::try_from(minutos).unwrap_or(i64::MAX);
        filtro.desde = agora_ms().checked_sub(ms.saturating_mul(60_000));
    }
    if let Some(limite) = limite {
        if limite == 0 || limite > LIMITE_MAXIMO {
            bail!(tr("erros.registroLimite", &[
                ("valor", &limite.to_string()),
                ("max", &LIMITE_MAXIMO.to_string()),
            ]));
        }
        filtro.limite = limite;
    }
    Ok(filtro)
}

fn recentes(args: &Map<String, Value>, registro: &Registro) -> Result<Saida> {
    let filtro = recorte(
        local::texto(args, "conector"),
        local::texto(args, "ferramenta"),
        local::texto(args, "veredicto").as_deref(),
        local::inteiro(args, "minutos"),
        local::inteiro(args, "limite"),
    )?;
    let total = registro.total()?;
    let itens = registro.recentes(&filtro)?;
    let cabecilha = if (itens.len() as i64) < total {
        tr("registro.recentesCortadas", &[
            ("acoes", &itens.len().to_string()),
            ("total", &total.to_string()),
        ])
    } else {
        tr("registro.recentesTexto", &[("acoes", &itens.len().to_string())])
    };
    let agora = agora_ms();
    let corrente = registro.verificar()?;
    if itens.is_empty() {
        return Ok(Saida::nova(
            format!("{cabecilha}\n{}", tr("registro.nenhumaAcao", &[])),
            Vista::Acoes {
                itens: Vec::new(),
                total,
                corrente: corrente.estado.nome().to_string(),
                falhas: corrente.falhas,
            },
        ));
    }
    let corpo = itens
        .iter()
        .enumerate()
        .map(|(i, a)| a.linha(i + 1, agora))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Saida::nova(
        format!("{cabecilha}\n{corpo}\n{}", corrente.texto()),
        Vista::Acoes {
            itens: itens.iter().map(Acao::cartao).collect(),
            total,
            corrente: corrente.estado.nome().to_string(),
            falhas: corrente.falhas,
        },
    ))
}

fn verificar_ferramenta(registro: &Registro) -> Result<Saida> {
    let corrente = registro.verificar()?;
    Ok(Saida::nova(
        corrente.texto(),
        Vista::Corrente {
            estado: corrente.estado.nome().to_string(),
            linhas: corrente.linhas,
            podadas: corrente.podadas,
            seq: corrente.seq,
            motivo: corrente.motivo.map(str::to_string),
            falhas: corrente.falhas,
            quarentena: corrente.quarentena,
        },
    ))
}

/// O painel que a tela lê: as linhas, a corrente e o total, numa chamada só. Separado
/// da ferramenta porque a tela não passa pelo gate — é o dono olhando o próprio arquivo.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Painel {
    pub itens: Vec<AcaoCartao>,
    pub total: i64,
    pub corrente: Verificacao,
}

impl Registro {
    pub fn painel(&self, limite: usize) -> Result<Painel> {
        self.painel_filtrado(&Filtro { limite: limite.clamp(1, LIMITE_MAXIMO), ..Default::default() })
    }

    /// O mesmo painel com o recorte que a ferramenta aceita. O recorte entra nas
    /// linhas e não no `total`: a tela mostra «12 de 4.318», e o número grande é a
    /// folha inteira — esconder o resto atrás de um filtro seria a folha mentir.
    /// A corrente, essa é sempre a inteira: conferir só o recorte não prova nada.
    pub fn painel_filtrado(&self, filtro: &Filtro) -> Result<Painel> {
        let recorte = Filtro { limite: filtro.limite.clamp(1, LIMITE_MAXIMO), ..filtro.clone() };
        Ok(Painel {
            itens: self.recentes(&recorte)?.iter().map(Acao::cartao).collect(),
            total: self.total()?,
            corrente: self.verificar()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapa(valor: Value) -> Map<String, Value> {
        match valor {
            Value::Object(mapa) => mapa,
            _ => panic!("a fixture precisa ser um objeto"),
        }
    }

    static CONTADOR: AtomicU64 = AtomicU64::new(0);

    /// Pasta de teste com pid **e** contador: só o pid daria a mesma raiz a dois testes
    /// do mesmo processo, e a raiz dum teste morto sob outro pid jamais seria alcançada
    /// por uma limpeza.
    fn pasta(tag: &str) -> std::path::PathBuf {
        let n = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let raiz = std::env::temp_dir().join(format!(
            "aether-registro-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).expect("pasta de teste");
        raiz
    }

    fn entrada(ferramenta: &str) -> Entrada {
        let mut e = Entrada::abrir(
            local::CONECTOR,
            ferramenta,
            ToolEffect::ReadOnly,
            AgentMode::Default,
            Veredicto::Permitida,
            Some(1),
            &mapa(json!({ "caminho": "C:/a.txt" })),
        );
        e.fechar(3, true, None);
        e
    }

    fn registro() -> Arc<Registro> {
        Registro::em_memoria().expect("o registro em memória abre")
    }

    #[test]
    fn uma_linha_entra_e_volve_com_dois_hashes() {
        let registro = registro();
        let gravada = registro.registrar(&entrada("ler_arquivo")).expect("entra");
        assert_eq!(gravada.seq, 1);
        assert_eq!(gravada.anterior, RAIZ, "a primeira linha fecha com a raiz");
        assert_eq!(gravada.hash.len(), 64, "um SHA-256 são 64 hex");
        assert_eq!(registro.total().expect("conta"), 1);
        let lidas = registro.recentes(&Filtro::default()).expect("lê");
        assert_eq!(lidas.len(), 1);
        assert_eq!(lidas[0].hash, gravada.hash);
        assert_eq!(lidas[0].alvo, gravada.alvo);
        assert_eq!(lidas[0].bytes, gravada.bytes);
        assert_eq!(lidas[0].veredicto, "permitida");
        assert_eq!(lidas[0].efeito, "read-only");
        assert_eq!(lidas[0].modo, "default");
    }

    #[test]
    fn cada_linha_filha_da_anterior() {
        let registro = registro();
        let mut anterior = RAIZ.to_string();
        for i in 0..5 {
            let gravada = registro.registrar(&entrada(&format!("f{i}"))).expect("entra");
            assert_eq!(gravada.anterior, anterior, "a linha {i} não nasceu da cabeça");
            assert_eq!(registro.verificar().expect("conferência").estado, Estado::Integra);
            anterior = gravada.hash.clone();
        }
    }

    #[test]
    fn uma_linha_reescrita_no_disco_e_rompida_por_conteudo() {
        let registro = registro();
        for i in 0..3 {
            registro.registrar(&entrada(&format!("f{i}"))).expect("entra");
        }
        // A escrita direta é o defeito que a corrente existe para ver. O elo continua
        // batendo porque ninguém tocou nos hashes vizinhos — o que quebra é a linha
        // consigo mesma, e é por isso que os dois motivos não podem ser um só.
        {
            let conexao = trava_estado(&registro.conexao);
            conexao
                .execute("UPDATE acoes SET alvo = ?1 WHERE seq = 2", params!["mudado"])
                .expect("escreve");
        }
        let corrente = registro.verificar().expect("conferência responde");
        assert_eq!(corrente.estado, Estado::Rompida);
        assert_eq!(corrente.seq, Some(2));
        assert_eq!(corrente.motivo, Some("conteudo"));
    }

    #[test]
    fn uma_linha_apagada_no_meio_e_rompida_por_elo() {
        let registro = registro();
        for i in 0..4 {
            registro.registrar(&entrada(&format!("f{i}"))).expect("entra");
        }
        {
            let conexao = trava_estado(&registro.conexao);
            conexao.execute("DELETE FROM acoes WHERE seq = 2", []).expect("apaga");
        }
        let corrente = registro.verificar().expect("conferência responde");
        assert_eq!(corrente.estado, Estado::Rompida);
        assert_eq!(corrente.seq, Some(3), "a quebra é anunciada na linha órfã");
        assert_eq!(corrente.motivo, Some("elo"));
        assert_eq!(corrente.podadas, 1, "a aritmética conta a linha que saiu");
    }

    #[test]
    fn a_poda_corta_a_cabeca_sem_quebrar_o_resto() {
        // O teto do aplicativo, conferido no tamanho dele. Vinte mil acréscimos num
        // banco em memória custam menos de dois segundos, e um teto que só vale num
        // número menor do que o escrito no código não é o teto de ninguém.
        let registro = registro();
        let enviados = TETO_LINHAS + PASSO_PODA;
        for i in 0..enviados {
            let mut e = entrada("ler_arquivo");
            e.ts = i; // ts crescente: a conferência anda por `seq`, não por relógio.
            registro.registrar(&e).expect("entra");
        }
        let corrente = registro.verificar().expect("conferência responde");
        // A poda roda a cada `PASSO_PODA` acréscimos, então a tabela fica entre o teto e
        // o teto mais um passo. Cobrar o valor exato aqui seria cobrar a aritmética do
        // passo por extenso — que o teste pequeno já confere linha por linha.
        assert!(corrente.linhas >= TETO_LINHAS, "a poda não cortou nada: {corrente:?}");
        assert!(
            corrente.linhas <= TETO_LINHAS + PASSO_PODA,
            "a tabela passou do pior caso do passo: {corrente:?}"
        );
        assert_eq!(corrente.podadas, enviados - corrente.linhas, "a conta do que saiu erra");
        assert_eq!(corrente.estado, Estado::Cortada, "{corrente:?}");
        assert_eq!(corrente.motivo, None, "poda não é defeito");
        assert_eq!(corrente.seq, None);
        // E a prova de que `Cortada` é a palavra certa: a linha mais antiga que sobrou
        // não é a número um, então o começo do histórico saiu mesmo da tabela.
        let mais_antiga: i64 = trava_estado(&registro.conexao)
            .query_row("SELECT MIN(seq) FROM acoes", [], |l| l.get(0))
            .expect("a tabela não ficou vazia");
        assert!(mais_antiga > 1, "nada foi podado, e o estado diz cortada");
    }

    #[test]
    fn a_regra_da_poda_mantem_as_mais_recentes() {
        // A mesma regra com o teto pequeno, para a conta do offset ficar legível linha
        // por linha: aqui dá para nomear o que saiu e o que ficou.
        let teto = 4;
        let registro = Registro::com_teto(teto).expect("teto pequeno");
        // A poda não corre a cada acréscimo — ela roda um passo a cada `PASSO_PODA`
        // linhas, porque uma `DELETE` por chamada custaria mais que o histórico que ela
        // economiza. Este teste pisa exatamente no passo em que ela roda.
        for i in 0..PASSO_PODA {
            let mut e = entrada("ler_arquivo");
            e.ts = i;
            registro.registrar(&e).expect("entra");
        }
        let lidas = registro.recentes(&Filtro { limite: 50, ..Default::default() }).expect("lê");
        let seqs: Vec<i64> = lidas.iter().map(|a| a.seq).collect();
        assert_eq!(seqs.len(), teto as usize, "{seqs:?}");
        let topo = seqs[0];
        assert_eq!(topo, PASSO_PODA, "a poda apagou uma linha nova");
        assert_eq!(seqs, vec![topo, topo - 1, topo - 2, topo - 3], "não são as mais novas");
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.estado, Estado::Cortada, "{corrente:?}");
        assert_eq!(corrente.podadas, topo - teto, "a conta do que saiu não bate");
        assert_eq!(corrente.motivo, None, "cortar a cabeça não é quebrar a corrente");
    }

    #[test]
    fn a_poda_so_roda_no_passo_e_o_teto_e_um_piso() {
        // O preço dito em voz alta: entre dois passos a tabela passa do teto, e isso é
        // escolha, não defeito. O que importa é o teto ser um piso do qual a corrente não
        // passa muito — nunca `2 * teto`.
        let teto = 4;
        let registro = Registro::com_teto(teto).expect("teto pequeno");
        for i in 0..(PASSO_PODA + teto) {
            let mut e = entrada("ler_arquivo");
            e.ts = i;
            registro.registrar(&e).expect("entra");
        }
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.linhas, teto * 2, "{corrente:?}");
        assert!(
            corrente.linhas <= teto + PASSO_PODA,
            "a tabela passou do pior caso previsto: {corrente:?}"
        );
        assert_eq!(corrente.estado, Estado::Cortada, "{corrente:?}");
    }

    #[test]
    fn um_registro_vazio_devolve_vazia() {
        let corrente = registro().verificar().expect("conferência responde");
        assert_eq!(corrente.estado, Estado::Vazia);
        assert_eq!(corrente.linhas, 0);
        assert_eq!(corrente.podadas, 0);
        assert!(corrente.texto().contains("vazia") || !corrente.texto().is_empty());
    }

    #[test]
    fn o_corpo_muda_com_cada_campo() {
        let base = entrada("ler_arquivo");
        let original = fecho(RAIZ, &corpo(&base));
        let variações: Vec<(&'static str, Entrada)> = vec![
            ("conector", { let mut e = base.clone(); e.conector = "outro".into(); e }),
            ("ferramenta", { let mut e = base.clone(); e.ferramenta = "outra".into(); e }),
            ("efeito", { let mut e = base.clone(); e.efeito = "mutating".into(); e }),
            ("modo", { let mut e = base.clone(); e.modo = "plan".into(); e }),
            ("veredicto", { let mut e = base.clone(); e.veredicto = Veredicto::Aprovada; e }),
            ("turno", { let mut e = base.clone(); e.turno = None; e }),
            ("duracao", { let mut e = base.clone(); e.duracao_ms += 1; e }),
            ("ok", { let mut e = base.clone(); e.ok = false; e }),
            ("alvo", { let mut e = base.clone(); e.alvo.push('x'); e }),
            ("segredos", { let mut e = base.clone(); e.segredos.push("token-jwt".into()); e }),
            ("bytes", { let mut e = base.clone(); e.bytes += 1; e }),
            ("ts", { let mut e = base.clone(); e.ts += 1; e }),
        ];
        assert_eq!(variações.len(), 12, "um campo sem variação não é conferido");
        for (nome, e) in &variações {
            assert_ne!(fecho(RAIZ, &corpo(e)), original, "{nome} não mudou o corpo");
        }
        // E o round-pelo-disco: a linha lida de volta tem de fechar com o mesmo hash
        // que a escrita calculou, senão a conferência só vale até a primeira reinicialização.
        let registro = registro();
        let gravada = registro.registrar(&base).expect("entra");
        let lida = &registro.recentes(&Filtro::default()).expect("lê")[0];
        assert_eq!(fecho(&lida.anterior, &corpo(&lida.entrada().expect("legível"))), gravada.hash);
    }

    #[test]
    fn campos_adjacentes_nao_se_confundem() {
        // O caso que o prefixo de comprimento existe para fechar: dois conjuntos de
        // campos cuja concatenação simples daria os mesmos bytes.
        let mut a = entrada("ler_arquivo");
        let mut b = entrada("ler_arquivo");
        // O mesmo instante nas duas linhas. Sem isto elas se distinguem pelo `ts` que
        // `agora_ms()` deu a cada chamada e a fronteira nunca é conferida: o teste
        // passaria verde sobre um corpo sem prefixo nenhum, que foi o que a mutação
        // abaixo mostrou.
        b.ts = a.ts;
        a.conector = "ab".into();
        a.ferramenta = "c".into();
        b.conector = "a".into();
        b.ferramenta = "bc".into();
        assert_ne!(corpo(&a), corpo(&b), "a fronteira entre campos não separa nada");
        assert_ne!(fecho(RAIZ, &corpo(&a)), fecho(RAIZ, &corpo(&b)), "e o fecho também não");
    }

    #[test]
    fn turno_ausente_nao_e_turno_de_texto_vazio() {
        let mut sem = entrada("ler_arquivo");
        sem.turno = None;
        let mut com = entrada("ler_arquivo");
        com.turno = Some(0);
        assert_ne!(corpo(&sem), corpo(&com));
    }

    #[test]
    fn o_esqueleto_corta_o_corpo_e_diz_o_tamanho() {
        let args = mapa(json!({ "caminho": "C:/notas.md", "conteudo": "x".repeat(5_000) }));
        let dito = esqueleto(&Value::Object(args.clone()));
        assert!(dito.contains("C:/notas.md"), "{dito}");
        assert!(!dito.contains(&"x".repeat(200)), "o corpo entrou inteiro no histórico");
        assert!(dito.contains("…(+"), "{dito}");
        assert!(dito.chars().count() <= LIMITE_ESQUELETO + 12, "{}", dito.chars().count());
        // O tamanho de verdade não se perde: a linha pode dizer «o arquivo tinha 5 KB»
        // sem carregar o arquivo.
        let e = Entrada::abrir(
            local::CONECTOR,
            "escrever_arquivo",
            ToolEffect::Mutating,
            AgentMode::Default,
            Veredicto::Permitida,
            None,
            &args,
        );
        assert!(e.bytes > 5_000, "{}", e.bytes);
        let registro = registro();
        let mut fechado = e;
        fechado.fechar(1, true, None);
        assert_eq!(
            registro.registrar(&fechado).expect("entra").bytes,
            i64::try_from(fechado.bytes).expect("cabe na coluna")
        );
    }

    #[test]
    fn um_token_nao_passa_para_o_registro() {
        let args = mapa(json!({
            "url": "https://api.openai.com",
            "chave": "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789",
        }));
        let mut e = Entrada::abrir(
            local::CONECTOR,
            "bancos_sql",
            ToolEffect::Mutating,
            AgentMode::Default,
            Veredicto::Aprovada,
            None,
            &args,
        );
        assert_eq!(e.segredos, vec!["chave-provedor".to_string()], "{:?}", e.segredos);
        assert!(e.alvo.contains(crate::ai::segredo::MARCA), "{}", e.alvo);
        assert!(!e.alvo.contains("sk-proj"), "a chave vazou para o esqueleto: {}", e.alvo);
        e.fechar(1, true, None);
        let registro = registro();
        let gravada = registro.registrar(&e).expect("entra");
        assert!(!gravada.alvo.contains("sk-proj"), "{}", gravada.alvo);
        assert_eq!(registro.verificar().expect("conferência").estado, Estado::Integra);
    }

    #[test]
    fn a_falha_e_rubricada_antes_de_ficar_na_tabela() {
        let registro = registro();
        let mut e = entrada("executar_comando");
        e.fechar(12, false, Some("erro: senha=SuperSecreta12345678 não bate com o cofre"));
        let gravada = registro.registrar(&e).expect("entra");
        assert!(!gravada.alvo.contains("SuperSecreta12345678"), "{}", gravada.alvo);
        assert!(gravada.alvo.contains(crate::ai::segredo::MARCA), "{}", gravada.alvo);
        assert!(!gravada.ok);
        assert_eq!(gravada.duracao_ms, 12);
    }

    #[test]
    fn os_filtros_recortam_e_a_injecao_nao_vira_sql() {
        let registro = registro();
        let mut a = Entrada::abrir(
            "computador",
            "ler_arquivo",
            ToolEffect::ReadOnly,
            AgentMode::Default,
            Veredicto::Permitida,
            Some(1),
            &mapa(json!({})),
        );
        a.fechar(1, true, None);
        let mut b = Entrada::abrir(
            "github",
            "criar_issue",
            ToolEffect::Mutating,
            AgentMode::Default,
            Veredicto::NegadaNaAprovacao,
            Some(2),
            &mapa(json!({})),
        );
        b.fechar(1, false, Some("negada"));
        // O `ts` de `b` é escrito aqui de propósito: as duas linhas nascem do mesmo
        // `agora_ms()` dum teste que roda em menos de um milissegundo, e sem isso as duas
        // janelas abaixo seriam a mesma consulta — o filtro de tempo passaria verde sem
        // ter filtrado tempo nenhum.
        b.ts = a.ts + 5_000;
        for e in [&a, &b] {
            registro.registrar(e).expect("entra");
        }
        let so_de_github = registro
            .recentes(&Filtro { conector: Some("github".into()), ..Default::default() })
            .expect("lê");
        assert_eq!(so_de_github.len(), 1, "{so_de_github:?}");
        assert_eq!(so_de_github[0].ferramenta, "criar_issue");

        let negadas = registro
            .recentes(&Filtro {
                veredicto: Some(Veredicto::NegadaNaAprovacao),
                ..Default::default()
            })
            .expect("lê");
        assert_eq!(negadas.len(), 1);

        let por_ferramenta = registro
            .recentes(&Filtro { ferramenta: Some("ler_arquivo".into()), ..Default::default() })
            .expect("lê");
        assert_eq!(por_ferramenta.len(), 1);

        assert!(
            registro
                .recentes(&Filtro { conector: Some("quem-nao-existe".into()), ..Default::default() })
                .expect("lê")
                .is_empty()
        );
        // Os dois lados do intervalo: cada janela alcança uma linha e não a outra.
        assert_eq!(
            registro
                .recentes(&Filtro { desde: Some(a.ts - 1), ate: Some(a.ts + 1), ..Default::default() })
                .expect("lê")
                .iter()
                .map(|a| a.ferramenta.clone())
                .collect::<Vec<_>>(),
            vec!["ler_arquivo".to_string()],
            "a janela de `a` não excluiu `b`"
        );
        assert_eq!(
            registro
                .recentes(&Filtro { desde: Some(b.ts - 1), ate: Some(b.ts + 1), ..Default::default() })
                .expect("lê")
                .iter()
                .map(|a| a.ferramenta.clone())
                .collect::<Vec<_>>(),
            vec!["criar_issue".to_string()],
            "a janela de `b` não excluiu `a`"
        );
        // O intervalo aberto dos dois lados não deixa nada de fora.
        assert_eq!(
            registro
                .recentes(&Filtro { desde: Some(a.ts - 1), ..Default::default() })
                .expect("lê")
                .len(),
            2
        );

        // Um texto com apóstrofo tem de voltar como zero linhas, e não como uma sql
        // quebrada nem como um `OR 1=1` que entregaria o histórico inteiro.
        let tentativa = registro
            .recentes(&Filtro { conector: Some("' OR 1=1 --".into()), ..Default::default() })
            .expect("a injeção não virou sql");
        assert!(tentativa.is_empty(), "{tentativa:?}");
        assert_eq!(registro.total().expect("total"), 2, "a tabela sobreviveu à tentativa");
    }

    #[test]
    fn o_limite_zero_e_o_limite_grande_demais_recusam() {
        let registro = registro();
        for pedido in [0usize, LIMITE_MAXIMO + 1] {
            let erro =
                executar("acoes_recentes", json!({ "limite": pedido }), &registro)
                    .expect_err("fora da faixa não é consulta");
            let texto = format!("{erro:#}");
            assert!(texto.contains(&pedido.to_string()), "{texto}");
            assert!(texto.contains(&LIMITE_MAXIMO.to_string()), "{texto}");
        }
        assert!(executar("acoes_recentes", json!({ "limite": LIMITE_MAXIMO }), &registro).is_ok());
        assert!(executar("acoes_recentes", json!({ "limite": LIMITE_PADRAO }), &registro).is_ok());
    }

    #[test]
    fn um_veredicto_escrito_de_outro_modo_recusa_com_a_lista() {
        let registro = registro();
        let erro = executar("acoes_recentes", json!({ "veredicto": "negada" }), &registro)
            .expect_err("«negada» não diz qual recusa");
        let texto = format!("{erro:#}");
        assert!(texto.contains("negada"), "{texto}");
        for v in Veredicto::TODOS {
            assert!(texto.contains(v.nome()), "{texto} não listou {}", v.nome());
            assert!(
                executar("acoes_recentes", json!({ "veredicto": v.nome() }), &registro).is_ok(),
                "{} foi recusado embora exista",
                v.nome()
            );
        }
    }

    #[test]
    fn o_catalogo_e_o_despacho_dizem_a_mesma_coisa() {
        for nome in FERRAMENTAS {
            assert!(e_ferramenta(nome), "{nome} não roteia");
            assert!(catalogo().iter().any(|f| f.nome == nome), "{nome} não está no catálogo");
        }
        assert!(!e_ferramenta("acoes_apagar"), "não existe porta de apagar o registro");
        assert_eq!(catalogo().len(), FERRAMENTAS.len());
        for f in catalogo() {
            assert_eq!(f.efeito, ToolEffect::ReadOnly, "{} não é leitura", f.nome);
            assert!(!f.titulo.is_empty());
            assert!(!f.descricao.is_empty());
            assert_eq!(f.esquema["type"], "object");
        }
    }

    #[test]
    fn uma_ferramenta_que_nao_e_deste_modulo_nao_roda_aqui() {
        let erro = executar("ler_arquivo", json!({}), &registro()).expect_err("não é do registro");
        assert!(format!("{erro:#}").contains("acoes_recentes"), "{erro:#}");
        let erro = executar("acoes_recentes", json!([]), &registro())
            .expect_err("argumento que não é objeto recusa");
        assert_eq!(erro.to_string(), tr("erros.argumentosInvalidos", &[]));
    }

    #[test]
    fn a_consulta_devolve_cartao_e_texto_pela_mesma_conta() {
        let registro = registro();
        for i in 0..3 {
            let mut e = entrada(&format!("f{i}"));
            e.ts -= i;
            registro.registrar(&e).expect("entra");
        }
        let saida = executar("acoes_recentes", json!({ "limite": 2 }), &registro).expect("consulta");
        let cartao = saida.vista.para_json();
        assert_eq!(cartao["type"], "acoes");
        assert_eq!(cartao["itens"].as_array().expect("itens").len(), 2);
        assert_eq!(cartao["total"].as_i64(), Some(3), "o cartão escondeu o corte");
        assert_eq!(cartao["corrente"].as_str(), Some("integra"));
        assert_eq!(cartao["falhas"].as_i64(), Some(0));
        assert!(saida.texto.contains("#3"), "{}", saida.texto);
        assert!(saida.texto.contains("#2"), "{}", saida.texto);
        assert!(!saida.texto.contains("#1 "), "o limite de 2 vazou a terceira linha");
        // A ordem do cartão é a do texto: a mais nova primeiro.
        assert_eq!(cartao["itens"][0]["seq"].as_i64(), Some(3));

        let ver = executar("acoes_verificar", json!({}), &registro).expect("conferência");
        let json = ver.vista.para_json();
        assert_eq!(json["type"], "corrente");
        assert_eq!(json["estado"].as_str(), Some("integra"));
        assert_eq!(json["linhas"].as_i64(), Some(3));
        assert!(ver.texto.contains('3'), "{}", ver.texto);
    }

    #[test]
    fn uma_consulta_vazia_diz_isso_em_vez_de_devolver_um_cartao_sem_linha() {
        let registro = registro();
        let saida = executar("acoes_recentes", json!({}), &registro).expect("consulta");
        assert!(saida.texto.contains("0"), "{}", saida.texto);
        assert_eq!(saida.vista.para_json()["itens"].as_array().expect("itens").len(), 0);
        assert_eq!(saida.vista.para_json()["corrente"].as_str(), Some("vazia"));
    }

    #[test]
    fn a_janela_de_tempo_filtra_por_data() {
        let registro = registro();
        let agora = agora_ms();
        let mut velho = entrada("ler_arquivo");
        velho.ts = agora - 2 * 60_000;
        let mut novo = entrada("apagar");
        novo.ts = agora;
        registro.registrar(&velho).expect("entra");
        registro.registrar(&novo).expect("entra");
        let cartao = executar("acoes_recentes", json!({ "minutos": 1 }), &registro)
            .expect("consulta")
            .vista
            .para_json();
        assert_eq!(cartao["itens"].as_array().expect("itens").len(), 1, "{cartao:?}");
        assert_eq!(cartao["itens"][0]["ferramenta"].as_str(), Some("apagar"));
        assert_eq!(
            cartao["total"].as_i64(),
            Some(2),
            "o total tem de ser o da tabela, não o do recorte"
        );
        let sete = executar("acoes_recentes", json!({ "minutos": 7 }), &registro)
            .expect("consulta")
            .vista
            .para_json();
        assert_eq!(sete["itens"].as_array().expect("itens").len(), 2);
    }

    #[test]
    fn as_formas_de_segredo_contam_sem_mostrar_o_byte() {
        let args = mapa(json!({
            "chave": "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789",
            "senha": "hunter2-senha-rotulada-aqui",
        }));
        let nomes = formas_de_segredo(&args);
        assert!(nomes.iter().any(|n| n == "chave-provedor"), "{nomes:?}");
        assert!(nomes.windows(2).all(|w| w[0] <= w[1]), "a lista não saiu ordenada: {nomes:?}");
        let mut repetido = nomes.clone();
        repetido.dedup();
        assert_eq!(repetido.len(), nomes.len(), "a lista tem repetida: {nomes:?}");
        // A mesma conta das duas portas: se `Entrada` divergir da função exposta, um
        // segredo aparece na consulta e não aparece na linha.
        let e = Entrada::abrir(
            local::CONECTOR,
            "bancos_salvar",
            ToolEffect::Mutating,
            AgentMode::Default,
            Veredicto::Permitida,
            None,
            &args,
        );
        assert_eq!(e.segredos, nomes);
        assert!(nomes_contem(&e.segredos, "senha-rotulada"), "{:?}", e.segredos);
    }

    fn nomes_contem(lista: &[String], nome: &str) -> bool {
        lista.iter().any(|n| n == nome)
    }

    #[test]
    fn todo_veredicto_e_todo_estado_tem_palavra_em_todo_idioma() {
        // As chaves são montadas em runtime, e a varredura do catálogo não as vê:
        // esta é a guarda delas, no mesmo formato que `bancada::testes` usa.
        for v in Veredicto::TODOS {
            let chave = format!("registro.veredicto.{}", v.nome());
            assert!(tem_texto(&chave), "{chave} não foi escrita");
            assert_ne!(v.palavra(), chave, "{chave} voltou como caminho");
        }
        for e in Estado::TODOS {
            let chave = format!("registro.estado.{}", e.nome());
            assert!(tem_texto(&chave), "{chave} não foi escrita");
            assert_ne!(e.palavra(), chave, "{chave} voltou como caminho");
        }
        // Palavras únicas, senão a consulta por texto devolveria a linha errada e a
        // recusa de veredicto ambíguo seria mentira.
        let mut nomes: Vec<&str> = Veredicto::TODOS.iter().map(|v| v.nome()).collect();
        nomes.sort();
        let total = nomes.len();
        nomes.dedup();
        assert_eq!(nomes.len(), total, "dois veredictos têm a mesma palavra");
        for v in Veredicto::TODOS {
            assert_eq!(Veredicto::de_palavra(v.nome()), Some(v), "{} não volta", v.nome());
            assert_eq!(Veredicto::de_palavra(&v.nome().to_uppercase()), Some(v));
        }
    }

    #[test]
    fn a_maquina_nao_inventa_palavra_para_um_tipo_novo() {
        assert_eq!(maquina(ToolEffect::Rede), "rede");
        assert_eq!(maquina(ToolEffect::ReadOnly), "read-only");
        assert_eq!(maquina(AgentMode::FullAccess), "full-access");
        assert_eq!(maquina(AgentMode::AutoAccept), "auto-accept");
        assert_eq!(maquina(ToolEffect::Destructive), "destructive");
        assert_eq!(maquina(AgentMode::Plan), "plan");
    }

    #[test]
    fn o_arquivo_abre_reabre_e_mantem_a_corrente() {
        let raiz = pasta("reabrir");
        let caminho = raiz.join(ARQUIVO);
        {
            let registro = Registro::abrir(&caminho).expect("abre");
            registro.registrar(&entrada("ler_arquivo")).expect("entra");
            registro.registrar(&entrada("apagar")).expect("entra");
        }
        // Reabrir é o caminho do aplicativo: um registro que recomeça a corrente a cada
        // inicialização não é uma corrente, é uma sessão.
        let registro = Registro::abrir(&caminho).expect("reabre");
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.estado, Estado::Integra, "{corrente:?}");
        assert_eq!(corrente.linhas, 2);
        assert_eq!(registro.total().expect("conta"), 2);
        assert_eq!(registro.falhas(), 0);
        assert!(registro.quarentena().is_none());
        // WAL de verdade: o modo fica gravado no arquivo, e relê-lo é o que prova que a
        // pragma não foi recusada em silêncio.
        let modo: String = trava_estado(&registro.conexao)
            .query_row("PRAGMA journal_mode", [], |l| l.get(0))
            .expect("lê o modo");
        assert_eq!(modo.to_lowercase(), "wal", "journal_mode devolveu {modo}");
        assert!(raiz.join(format!("{ARQUIVO}-wal")).exists(), "sem arquivo -wal não há WAL");
        drop(registro);
        std::fs::remove_dir_all(&raiz).expect("limpa");
    }

    #[test]
    fn um_banco_ilegivel_e_posto_de_lado_e_um_novo_abre() {
        let raiz = pasta("ruim");
        let caminho = raiz.join(ARQUIVO);
        let lixo = b"isto nao e um banco sqlite de jeito nenhum";
        std::fs::write(&caminho, lixo).expect("escreve");
        let registro = Registro::abrir(&caminho).expect("o registro abre por cima do estrago");
        let nota = registro.quarentena().expect("a quarentena foi anotada");
        assert!(nota.contains("danificado"), "{nota}");
        assert_eq!(registro.verificar().expect("conferência").estado, Estado::Vazia);
        registro.registrar(&entrada("ler_arquivo")).expect("o novo arquivo aceita linha");
        let guardado: Vec<String> = std::fs::read_dir(&raiz)
            .expect("lê a pasta")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("danificado"))
            .collect();
        assert_eq!(guardado.len(), 1, "{guardado:?}: o ilegível não foi preservado");
        assert_eq!(std::fs::read(raiz.join(&guardado[0])).expect("relê"), lixo, "o isolado mudou");
        // A nota sobrevive na conferência, que é onde alguém vai procurar por ela.
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.quarentena.as_deref(), Some(nota.as_str()));
        drop(registro);
        std::fs::remove_dir_all(&raiz).expect("limpa");
    }

    #[test]
    fn um_banco_de_futuro_nao_e_reescrito_por_baixo() {
        let raiz = pasta("futuro");
        let caminho = raiz.join(ARQUIVO);
        {
            let conexao = Connection::open(&caminho).expect("cria");
            conexao.pragma_update(None, "user_version", VERSAO + 7).expect("sobe a versão");
        }
        // O arquivo do futuro é recusado, e o fato aparece na mensagem com o número que
        // ele traz: «não abri» sem dizer por quê manda a pessoa reinstalar o app.
        let erro = Registro::abrir(&caminho).expect_err("versão futura não é aceita");
        let texto = format!("{erro:#}");
        assert!(texto.contains(&(VERSAO + 7).to_string()), "{texto}");
        assert!(caminho.exists(), "o banco do futuro foi apagado");
        assert_eq!(
            Connection::open(&caminho)
                .expect("abre")
                .query_row("PRAGMA user_version", [], |l| l.get::<_, i64>(0))
                .expect("lê"),
            VERSAO + 7,
            "a versão do arquivo foi rebaixada"
        );
        // O arquivo não foi posto de lado nem reescrito: ele é o histórico de um
        // aplicativo mais novo, e movê-lo seria apagá-lo.
        let ao_lado: Vec<String> = std::fs::read_dir(&raiz)
            .expect("lê a pasta")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("danificado"))
            .collect();
        assert!(ao_lado.is_empty(), "o banco do futuro foi isolado: {ao_lado:?}");
        std::fs::remove_dir_all(&raiz).expect("limpa");
    }

    #[test]
    fn cinco_conexoes_o_mesmo_arquivo_e_a_corrente_fecha() {
        // A prova do `BEGIN IMMEDIATE` pela concorrência que ele protege: cinco fios,
        // cada um com a PRÓPRIA conexão no mesmo arquivo — o cenário de dois processos
        // abertos, que é o único que a Mutex do registro não alcança.
        let raiz = pasta("fios");
        let caminho = raiz.join(ARQUIVO);
        drop(Registro::abrir(&caminho).expect("abre"));
        let mut fios = Vec::new();
        for fio in 0..5 {
            let caminho = caminho.clone();
            fios.push(std::thread::spawn(move || {
                let registro = Registro::abrir(&caminho).expect("abre de novo");
                for i in 0..10u64 {
                    // `SQLITE_BUSY` é esperado e tratado: o `busy_timeout` de cinco
                    // segundos é o que faz a gravação esperar em vez de falhar.
                    let mut e = entrada(&format!("f{fio}-{i}"));
                    e.fechar(i, true, None);
                    registro.registrar(&e).expect("entra com espera");
                }
            }));
        }
        for fio in fios {
            fio.join().expect("nenhum fio derrubou o registro");
        }
        let registro = Registro::abrir(&caminho).expect("reabre");
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.estado, Estado::Integra, "{corrente:?}");
        assert_eq!(corrente.linhas, 50, "{corrente:?}");
        assert_eq!(corrente.falhas, 0);
        // Sem duas linhas filhas da mesma cabeça: é isto que o IMMEDIATE compra, e a
        // corrente íntegra acima já é a conta dela — cada hash aparece uma vez.
        let lidas = registro.recentes(&Filtro { limite: 50, ..Default::default() }).expect("lê");
        let mut cabecas: Vec<String> = lidas.iter().map(|a| a.anterior.clone()).collect();
        cabecas.sort();
        let antes = cabecas.len();
        cabecas.dedup();
        assert_eq!(cabecas.len(), antes, "duas linhas nasceram da mesma cabeça");
        drop(registro);
        std::fs::remove_dir_all(&raiz).expect("limpa");
    }

    #[test]
    fn um_acrescimo_recusado_pelo_banco_e_contado_sem_partir_a_corrente() {
        let registro = registro();
        registro.registrar(&entrada("ler_arquivo")).expect("entra");
        // A recusa vem do próprio SQLite, não de um caminho inventado para o teste:
        // `query_only` é a porta que a tabela expõe para dizer «não escreve aqui».
        trava_estado(&registro.conexao)
            .pragma_update(None, "query_only", "ON")
            .expect("fecha a escrita");
        let mut recusado = entrada("apagar");
        recusado.ts += 1;
        let erro = registro.registrar(&recusado).expect_err("query_only recusa o acréscimo");
        let texto = format!("{erro:#}");
        assert!(!texto.contains("erros.registroGravar"), "a chave não resolveu: {texto}");
        assert_eq!(registro.falhas(), 1, "a recusa não foi contada");
        trava_estado(&registro.conexao)
            .pragma_update(None, "query_only", "OFF")
            .expect("reabre a escrita");
        let depois = entrada("ler_arquivo");
        let mut seguinte = depois.clone();
        seguinte.ts += 2;
        registro.registrar(&seguinte).expect("depois da recusa entra");
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.estado, Estado::Integra, "uma linha que não entrou não parte a corrente");
        assert_eq!(corrente.linhas, 2, "{corrente:?}");
        assert_eq!(corrente.falhas, 1, "a conferência escondeu o buraco");
    }

    #[test]
    fn o_esqueleto_e_limitado_em_profundidade_e_em_lista() {
        let fundo = json!({ "a": { "b": { "c": { "d": { "e": "x".repeat(400) } } } } });
        let dito = esqueleto(&fundo);
        assert!(!dito.contains(&"x".repeat(50)), "o corpo passou inteiro: {dito}");
        // Passada a cota, o que para de entrar é o valor — a chave continua legível, que é
        // o que diz a quem consulta *onde* o corpo foi cortado.
        assert!(dito.contains('d'), "a chave da última profundidade lida sumiu: {dito}");
        assert!(!dito.contains('e'), "entrou uma profundidade além da cota: {dito}");

        let lista = json!({ "linhas": (0..40).map(|i| json!(i)).collect::<Vec<_>>() });
        assert!(esqueleto(&lista).contains("[0, 1, 2, +37]"), "{}", esqueleto(&lista));

        // Chaves demais abaixo da cota de profundidade: as três primeiras nomeadas e o
        // resto contado. É o `arguments` dum filtro longo, onde o nome das chaves importa e
        // o valor de cada uma não.
        let demais =
            json!({ "a": { "b": { "c": { "um": 1, "dois": 2, "tres": 3, "quatro": 4 } } } });
        let dito = esqueleto(&demais);
        assert!(dito.contains("um, dois, tres, +1"), "{dito} não contou o que ficou de fora");
        assert!(!dito.contains("quatro"), "{dito} nomeou a chave que devia só contar");
    }

    #[test]
    fn a_idade_e_unidade_curta_e_nunca_negativa() {
        assert_eq!(idade(0), "0 s");
        assert_eq!(idade(-5_000), "0 s", "relógio atrás não virou idade negativa");
        assert_eq!(idade(59_000), "59 s");
        assert_eq!(idade(60_000), "1 min");
        assert_eq!(idade(120_000), "2 min");
        assert_eq!(idade(2 * 3_600_000), "2 h");
        assert_eq!(idade(3 * 86_400_000), "3 d");
    }

    #[test]
    fn o_painel_da_tela_e_a_mesma_consulta_do_modelo() {
        let registro = registro();
        for i in 0..3 {
            registro.registrar(&entrada(&format!("f{i}"))).expect("entra");
        }
        let painel = registro.painel(2).expect("painel");
        assert_eq!(painel.itens.len(), 2);
        assert_eq!(painel.total, 3);
        assert_eq!(painel.corrente.estado, Estado::Integra);
        let json = serde_json::to_value(&painel).expect("serializa");
        assert_eq!(json["itens"][0]["seq"].as_i64(), Some(3), "a mais nova não veio primeiro");
        assert_eq!(json["corrente"]["estado"].as_str(), Some("integra"));
        // Os dois limites da porta: zero vira um, e o teto da consulta é o do catálogo.
        assert_eq!(registro.painel(0).expect("painel").itens.len(), 1);
        assert_eq!(registro.painel(usize::MAX).expect("painel").itens.len(), 3);
    }

    /// A tela e a ferramenta filtram pela mesma mão. Se `recorte` fosse só da
    /// ferramenta, a janela teria uma segunda régua — e a régua da tela é a que a
    /// pessoa lê quando quer saber «o que ele fez nos últimos 10 minutos?».
    #[test]
    fn o_recorte_da_tela_e_o_mesmo_da_ferramenta() {
        let registro = registro();
        for (i, veredicto) in Veredicto::TODOS.iter().enumerate() {
            let mut e = entrada(&format!("f{i}"));
            e.veredicto = *veredicto;
            // Duas linhas nascem velhas: a janela de tempo só é provada se houver o
            // que ela deixa fora, e o relógio de milissegundo não dá essa conta.
            if i < 2 {
                e.ts -= 60 * 60 * 1000;
            }
            registro.registrar(&e).expect("entra");
        }
        let negadas = registro
            .painel_filtrado(&recorte(None, None, Some("negada-card"), None, None).expect("recorte"))
            .expect("painel");
        assert_eq!(negadas.itens.len(), 1, "{:?}", negadas.itens);
        assert_eq!(negadas.itens[0].veredicto, "negada-card");
        // O total é a folha, não o recorte: uma linha gravada por veredicto, uma mostrada.
        // Esconder o resto atrás de um filtro é a folha deixar de dizer o tamanho que tem.
        // A conta vem de `TODOS`, não de um número escrito aqui, senão o teste sobrevive a
        // um veredicto novo dizendo uma mentira sobre a folha.
        let folha = Veredicto::TODOS.len();
        assert_eq!(negadas.total, folha as i64, "o filtro escondeu o tamanho da folha");
        // Cinco minutos sobre linhas de uma hora atrás não acham as duas velhas, e
        // acham as de agora.
        let janela = registro
            .painel_filtrado(&recorte(None, None, None, Some(5), None).expect("recorte"))
            .expect("painel");
        assert_eq!(janela.itens.len(), folha - 2, "{:?}", janela.itens);
        assert_eq!(janela.total, folha as i64);
        let tudo = registro
            .painel_filtrado(&recorte(None, Some("f0".to_string()), None, None, None).expect("recorte"))
            .expect("painel");
        assert_eq!(tudo.itens.len(), 1, "{:?}", tudo.itens);
        assert_eq!(tudo.itens[0].ferramenta, "f0");
    }

    /// Os dois vetos da porta de leitura: um veredicto que o vocabulário não tem e um
    /// limite fora do teto. A tela manda os mesmos valores que o modelo pode mandar,
    /// então a recusa tem de existir dos dois lados — aceitar por baixo abriria uma
    /// consulta de histórico inteiro sem pedir.
    #[test]
    fn o_recorte_recusa_o_que_a_folha_nao_sabe_filtrar() {
        let erro = recorte(None, None, Some("aprovada-hoje"), None, None)
            .expect_err("veredicto inventado não é filtro");
        assert!(erro.to_string().contains("aprovada-hoje"), "{erro}");
        for limite in [0usize, LIMITE_MAXIMO + 1] {
            let erro = recorte(None, None, None, None, Some(limite))
                .expect_err("limite fora do teto não é consulta");
            assert!(erro.to_string().contains(&LIMITE_MAXIMO.to_string()), "{erro}");
        }
        assert!(recorte(None, None, None, None, Some(LIMITE_MAXIMO)).is_ok());
    }

    #[test]
    fn nenhuma_ferramenta_deste_modulo_tira_bytes_da_maquina() {
        // O efeito é o que o gate cobra, e ele é declarado aqui. Uma ferramenta de
        // registro marcada como `Mutating` pediria card para ler o histórico, e marcada
        // como `Rede` mandaria o histórico para fora.
        assert!(catalogo().iter().all(|f| f.efeito == ToolEffect::ReadOnly));
        for e in Estado::TODOS {
            assert!(!e.nome().contains(' '), "{}", e.nome());
            assert_eq!(Estado::TODOS.iter().filter(|o| o.nome() == e.nome()).count(), 1);
        }
        for v in Veredicto::TODOS {
            assert!(!v.nome().contains(' '), "{}", v.nome());
        }
        assert_eq!(FERRAMENTAS.len(), 2, "uma terceira porta precisa de catálogo e teste");
    }

    #[test]
    fn um_veredicto_que_esta_ficha_nao_reconhece_mais_e_reportado() {
        // O caminho inverso do «banco do futuro»: uma linha gravada por um código que
        // mudou o vocabulário. Reescrevê-la para «permitida» faria a conferência
        // afirmar que uma linha existiu quando ela não pode saber disso.
        let registro = registro();
        for i in 0..2 {
            registro.registrar(&entrada(&format!("f{i}"))).expect("entra");
        }
        {
            let conexao = trava_estado(&registro.conexao);
            conexao
                .execute("UPDATE acoes SET veredicto = 'aprovadissima' WHERE seq = 1", [])
                .expect("escreve");
        }
        let corrente = registro.verificar().expect("conferência");
        assert_eq!(corrente.estado, Estado::Rompida, "{corrente:?}");
        assert_eq!(corrente.seq, Some(1));
        assert_eq!(corrente.motivo, Some("conteudo"));
    }
}
