//! Onde um efeito acontece e onde se decide sobre ele é o mesmo lugar.
//!
//! Uma ferramenta local pode ser pedida por duas portas: o laço de conversa do
//! aplicativo (`computador__ler_arquivo`) e o servidor MCP que o próprio
//! aplicativo publica (`aether__ler_arquivo`). As duas chegam aqui, e é aqui que
//! o gate decide, que a aprovação espera e que a ferramenta roda. Uma segunda
//! regra de permissão em cada porta seria duas respostas para o mesmo ato.

use super::approval::{
    ApprovalBroker, ApprovalOutcome, ApprovalRequest, wait_for_decision_cancelavel,
};
use super::manager::McpEvent;
use crate::ai::memoria::Custodio;
use crate::bancos;
use crate::connectors::Registry;
use crate::idiomas::tr;
use crate::local::{self, pastas::Pastas};
use crate::permissions::{Decision, PendingApproval, PermissionGate, ToolEffect};
use crate::registro::{self, Entrada, Registro, Veredicto};
use crate::state::{trava_estado, trava_leitura};
use anyhow::{Result, anyhow, bail};
use rmcp::model::{CallToolResult, ContentBlock};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

pub struct Execucao {
    gate: Arc<Mutex<PermissionGate>>,
    /// O cadastro com as allowlists do grafo, dividido com o gerente. O modo diz
    /// *como* uma ferramenta roda; isto diz *se ela existe*, e as duas portas
    /// precisam ler a mesma resposta.
    registry: Arc<RwLock<Registry>>,
    approvals: Arc<ApprovalBroker>,
    events: broadcast::Sender<McpEvent>,
    next_id: AtomicU64,
    pastas: Arc<RwLock<Pastas>>,
    /// A memória do assistente. Compartilhada pelo mesmo motivo das pastas:
    /// `buscar_memoria` é uma ferramenta local, e uma ferramenta local roda numa
    /// tarefa bloqueante que não pode prender o runtime.
    memoria: Arc<Custodio>,
    /// Onde está o cadastro de bancos de dados. A política por tabela é lida do
    /// disco na hora da chamada, dentro da tarefa bloqueante: o que a tela salvou
    /// agora vale na chamada seguinte, sem cache a invalidar.
    bancos_path: Arc<PathBuf>,
    /// A pasta do depósito de resultados longos. É do turno que ela veio, mas é
    /// daqui que `ler_resultado` a recebe: o corpo que o modelo lê foi guardado
    /// pelo laço de conversa, e ler por fora do laço é ler a mesma pasta.
    derrame: Arc<PathBuf>,
    /// Onde cada decisão deste portão deixa linha. Uma só instância, partilhada com
    /// a tela e com as ferramentas de leitura: dois registros abertos fariam duas
    /// correntes sobre a mesma pergunta «o que ele fez?».
    registro: Arc<Registro>,
}

/// O que o gate respondeu, com a linha aberta para o registro fechar mais tarde.
///
/// A entrada nasce aqui e não na chamada: o `ts` é o instante em que o pedido
/// chegou, e a duração que sai em [`Entrada::fechar`] cobre a espera do card. Uma
/// entrada reaberta depois da aprovação contaria o card como zero segundos e
/// deixaria exatamente o número que alguém consulta quando quer saber quanto o
/// assistente ficou parado na sua frente.
pub struct Decisao {
    pub veredicto: Veredicto,
    pub entrada: Entrada,
    inicio: Instant,
}

impl Decisao {
    /// Fecha a linha com o resultado da ferramenta e a grava. Uma chamada por
    /// linha: quem registra a recusa é [`Execucao::aprovar_cancelavel`], e quem
    /// registra a execução é este método — nenhum dos dois vê a linha do outro.
    ///
    /// O erro do acréscimo é entregue ao contador do próprio registro, e não à
    /// conversa: uma linha que não entrou não muda o que a ferramenta fez, e um
    /// histórico que falha por não conseguir falar de si mesmo tiraria do ar o
    /// ato que deveria estar gravado.
    pub fn registrar(self, registro: &Registro, falha: Option<&str>) {
        let mut entrada = self.entrada;
        entrada.fechar(self.inicio.elapsed().as_millis() as u64, falha.is_none(), falha);
        let _ = registro.registrar(&entrada);
    }
}

/// Uma chamada que o portão não deixou rodar. Carrega o motivo de máquina além da
/// frase traduzida: a pessoa lê `erros.acaoNegada`, a tabela grava `negada-card`,
/// e uma recusa que só soubesse a própria string congelaria o idioma do arquivo
/// — ou, pior, deixaria de existir.
#[derive(Debug)]
pub struct Recusa {
    pub veredicto: Veredicto,
    mensagem: String,
}

impl Recusa {
    fn nova(veredicto: Veredicto, mensagem: String) -> Self {
        Self { veredicto, mensagem }
    }
}

impl std::fmt::Display for Recusa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.mensagem.fmt(f)
    }
}

impl std::error::Error for Recusa {}

impl Execucao {
    pub fn nova(
        gate: Arc<Mutex<PermissionGate>>,
        registry: Arc<RwLock<Registry>>,
        events: broadcast::Sender<McpEvent>,
        pastas: Arc<RwLock<Pastas>>,
        memoria: Arc<Custodio>,
        bancos_path: Arc<PathBuf>,
        derrame: Arc<PathBuf>,
        registro: Arc<Registro>,
    ) -> Arc<Self> {
        Self::nova_com_aprovacoes(
            gate,
            registry,
            Arc::new(ApprovalBroker::new()),
            events,
            pastas,
            memoria,
            bancos_path,
            derrame,
            registro,
        )
    }

    pub fn nova_com_aprovacoes(
        gate: Arc<Mutex<PermissionGate>>,
        registry: Arc<RwLock<Registry>>,
        approvals: Arc<ApprovalBroker>,
        events: broadcast::Sender<McpEvent>,
        pastas: Arc<RwLock<Pastas>>,
        memoria: Arc<Custodio>,
        bancos_path: Arc<PathBuf>,
        derrame: Arc<PathBuf>,
        registro: Arc<Registro>,
    ) -> Arc<Self> {
        Self {
            gate,
            registry,
            approvals,
            events,
            next_id: AtomicU64::new(1),
            pastas,
            memoria,
            bancos_path,
            derrame,
            registro,
        }
        .into()
    }

    pub fn aprovacoes(&self) -> Arc<ApprovalBroker> {
        Arc::clone(&self.approvals)
    }

    /// O mesmo registro que este portão escreve. A tela lê daqui, e não de um
    /// segundo `Registro::abrir` sobre o mesmo arquivo: é o contador de acréscimos
    /// recusados e a nota de quarentena deste processo que a conferência mostra.
    pub fn registro(&self) -> Arc<Registro> {
        Arc::clone(&self.registro)
    }

    /// Fecha a linha de uma decisão aprovada cujo trabalho aconteceu fora do
    /// portão — publicar o servidor MCP, chamar um servidor remoto. São as duas
    /// chamadas que o gate decide e `ferramenta_cancelavel` não roda; sem esta porta
    /// elas teriam recusa na folha e sucesso em lugar nenhum.
    pub fn gravar(&self, decisao: Decisao, falha: Option<&str>) {
        decisao.registrar(&self.registro, falha);
    }

    pub fn gate(&self) -> Arc<Mutex<PermissionGate>> {
        Arc::clone(&self.gate)
    }

    /// Se o grafo deixou esta ferramenta ligada no conector embutido. A allowlist
    /// é uma só, guardada no cadastro do `computador`, e quem a escreve é a tela
    /// do grafo (`ligacoes_aplicar`); o servidor publicado roda as mesmas
    /// ferramentas do laço de conversa, então é a mesma lista que ele tem de
    /// obedecer.
    ///
    /// Um cadastro onde o conector embutido não está responde "nada", igual a
    /// `manager::permitidas`: sem cadastro não há decisão registrada, e uma
    /// permissão não se deduz do silêncio de quem decide.
    pub fn permite_local(&self, nome: &str) -> bool {
        trava_leitura(&self.registry)
            .get(local::CONECTOR)
            .is_some_and(|c| c.allows_tool(nome))
    }

    /// As pastas concedidas, como um servidor de linha de comando as recebe: a
    /// lista vai na linha de comando do processo filho, então mudar a concessão
    /// obriga a relançar quem depende dela.
    pub fn pastas_concedidas(&self) -> Vec<String> {
        trava_leitura(&self.pastas)
            .raizes
            .iter()
            .map(|r| r.display().to_string())
            .collect()
    }

    /// Decide sobre um efeito e, quando o modo pede, espera a aprovação. É o
    /// pedaço da decisão que um servidor remoto também precisa: a ferramenta roda
    /// do outro lado, mas é aqui que se diz se ela pode rodar.
    ///
    /// `connector_id` é o dono do pedido: é por ele que a aprovação pergunta e é
    /// por ele que uma concessão de sessão vale. `efeito` vem da tabela do
    /// próprio aplicativo, não de uma anotação de servidor de terceiros.
    ///
    /// A porta sem turno existe uma vez: [`Execucao::ferramenta_cancelavel`] é o
    /// único caminho que roda uma ferramenta local, e uma segunda assinatura que
    /// aprovasse sem registrar seria o buraco que este módulo veio fechar.
    pub async fn aprovar_cancelavel(
        &self,
        connector_id: &str,
        ferramenta: &str,
        efeito: ToolEffect,
        argumentos: &serde_json::Map<String, serde_json::Value>,
        turn_id: Option<u64>,
        cancel: &CancellationToken,
    ) -> Result<Decisao, Recusa> {
        let (inicio, mut entrada) = self.abrir(connector_id, ferramenta, efeito, turn_id, argumentos);
        if cancel.is_cancelled() {
            return Err(self.recusa(&mut entrada, inicio, Veredicto::Cancelada, tr("erros.pedidoCancelado", &[])));
        }
        let compound = argumentos_contem_composto(argumentos);
        let decision = trava_estado(&self.gate).decide(connector_id, efeito, compound);
        let aprovou_card = match decision {
            Decision::Deny => {
                return Err(self.recusa(
                    &mut entrada,
                    inicio,
                    Veredicto::NegadaPeloModo,
                    tr("erros.negadaPeloModo", &[("nome", ferramenta)]),
                ));
            }
            Decision::Allow => false,
            Decision::Ask => {
                let request = ApprovalRequest {
                    id: format!("apr-{}", self.next_id.fetch_add(1, Ordering::Relaxed)),
                    connector_id: connector_id.to_string(),
                    tool: ferramenta.to_string(),
                    arguments: serde_json::Value::Object(argumentos.clone()),
                    turn_id,
                };
                let receiver = self.approvals.register(&request);
                trava_estado(&self.gate).insert_pending(
                    request.id.clone(),
                    PendingApproval {
                        connector_id: request.connector_id.clone(),
                        tool: request.tool.clone(),
                        effect: efeito,
                        compound,
                        created_at: Instant::now(),
                        turn_id,
                    },
                );
                let _ = self.events.send(McpEvent::ApprovalRequested {
                    request: request.clone(),
                });

                // A chamada fica suspensa aqui, não é executada para depois
                // voltar atrás. O token pode vencer mesmo uma aprovação simultânea.
                let mut outcome = wait_for_decision_cancelavel(receiver, cancel).await;
                if cancel.is_cancelled() {
                    outcome = ApprovalOutcome::Cancelled;
                    self.approvals.cancel(&request.id);
                }

                trava_estado(&self.gate).resolve_pending(&request.id);
                let _ = self.events.send(McpEvent::ApprovalSettled {
                    id: request.id.clone(),
                    approved: outcome.is_approved(),
                });
                if cancel.is_cancelled() {
                    return Err(self.recusa(
                        &mut entrada,
                        inicio,
                        Veredicto::Cancelada,
                        tr("erros.pedidoCancelado", &[]),
                    ));
                }
                match outcome {
                    ApprovalOutcome::Approved => true,
                    ApprovalOutcome::Denied => {
                        return Err(self.recusa(
                            &mut entrada,
                            inicio,
                            Veredicto::NegadaNaAprovacao,
                            tr("erros.acaoNegada", &[]),
                        ));
                    }
                    ApprovalOutcome::Cancelled => {
                        return Err(self.recusa(
                            &mut entrada,
                            inicio,
                            Veredicto::CaiuNaAprovacao,
                            tr("erros.servidorCaiuNaAprovacao", &[]),
                        ));
                    }
                }
            }
        };
        if cancel.is_cancelled() {
            return Err(self.recusa(&mut entrada, inicio, Veredicto::Cancelada, tr("erros.pedidoCancelado", &[])));
        }
        let veredicto = if aprovou_card { Veredicto::Aprovada } else { Veredicto::Permitida };
        entrada.veredicto = veredicto;
        Ok(Decisao { veredicto, entrada, inicio })
    }

    /// A linha do registro nascendo no instante em que o pedido chegou, com o modo
    /// de agora. O veredicto do [`Entrada::abrir`] é lugar-comum: toda saída desta
    /// função — [`Execucao::recusa`] ou o [`Decisao`] devolvido — escreve o de
    /// verdade antes de a linha ser gravada.
    fn abrir(
        &self,
        connector_id: &str,
        ferramenta: &str,
        efeito: ToolEffect,
        turn_id: Option<u64>,
        argumentos: &serde_json::Map<String, serde_json::Value>,
    ) -> (Instant, Entrada) {
        let inicio = Instant::now();
        let modo = trava_estado(&self.gate).mode();
        (
            inicio,
            Entrada::abrir(
                connector_id,
                ferramenta,
                efeito,
                modo,
                Veredicto::Permitida,
                turn_id,
                argumentos,
            ),
        )
    }

    /// Grava a recusa e devolve o erro que a conversa lê. Os dois, e nesta ordem:
    /// a folha que só anota o que deu certo não responde «o que ele tentou?».
    fn recusa(
        &self,
        entrada: &mut Entrada,
        inicio: Instant,
        veredicto: Veredicto,
        mensagem: String,
    ) -> Recusa {
        entrada.veredicto = veredicto;
        entrada.fechar(inicio.elapsed().as_millis() as u64, false, Some(&mensagem));
        let _ = self.registro.registrar(entrada);
        Recusa::nova(veredicto, mensagem)
    }

    /// Roda uma ferramenta local depois de o gate decidir sobre ela. Ferramentas
    /// de banco seguem por aqui também, mas com o cadastro do dono no lugar das
    /// pastas: a política por tabela é conferida dentro, antes de o motor abrir.
    pub async fn ferramenta(
        &self,
        connector_id: &str,
        ferramenta: &str,
        efeito: ToolEffect,
        argumentos: serde_json::Value,
    ) -> Result<local::Saida> {
        self.ferramenta_cancelavel(
            connector_id,
            ferramenta,
            efeito,
            argumentos,
            None,
            &CancellationToken::new(),
        )
        .await
    }

    pub async fn ferramenta_cancelavel(
        &self,
        connector_id: &str,
        ferramenta: &str,
        efeito: ToolEffect,
        argumentos: serde_json::Value,
        turn_id: Option<u64>,
        cancel: &CancellationToken,
    ) -> Result<local::Saida> {
        let args = match argumentos {
            serde_json::Value::Object(map) => map,
            // Um corpo que não é objeto nunca chegou ao portão: não há decisão a
            // registrar, e inventar um veredicto para uma chamada que o gate não
            // viu seria escrever na folha um ato que não aconteceu.
            _ => bail!(tr("erros.argumentosInvalidos", &[])),
        };
        // O Parar conferido aqui é o mesmo conferido pela porta de decisão, e é ela
        // que grava a recusa: duas conferências dariam duas linhas para um ato.
        let decisao = match self
            .aprovar_cancelavel(connector_id, ferramenta, efeito, &args, turn_id, cancel)
            .await
        {
            Ok(decisao) => decisao,
            Err(recusa) => return Err(recusa.into()),
        };
        if cancel.is_cancelled() {
            let motivo = tr("erros.pedidoCancelado", &[]);
            decisao.registrar(&self.registro, Some(&motivo));
            return Err(anyhow!(motivo));
        }

        if registro::e_ferramenta(ferramenta) {
            let registro = Arc::clone(&self.registro);
            let nome = ferramenta.to_string();
            let saida = bloqueante_cancelavel(cancel, move || {
                registro::executar(&nome, serde_json::Value::Object(args), &registro)
            })
            .await;
            return self.concluir(decisao, saida);
        }

        if bancos::ferramentas::e_ferramenta(ferramenta) {
            let caminho = Arc::clone(&self.bancos_path);
            let nome = ferramenta.to_string();
            // O token emprestado como predicado, e não como token: o módulo de
            // bancos não conhece o turno. É ele que faz o Parar valer dentro do
            // laço do motor, não só na espera dele.
            let do_turno = cancel.clone();
            let parada: bancos::motor::Parada = Arc::new(move || do_turno.is_cancelled());
            let saida = bloqueante_cancelavel(cancel, move || {
                bancos::ferramentas::executar_com_parada(
                    &nome,
                    serde_json::Value::Object(args),
                    &caminho,
                    Some(parada),
                )
            })
            .await;
            return self.concluir(decisao, saida);
        }

        // Uma cópia das pastas, nunca o lock atravessando o await: a concessão de
        // uma pasta não pode ficar presa atrás de um comando.
        let pastas = trava_leitura(&self.pastas).clone();
        let memoria = Arc::clone(&self.memoria);
        let derrame = Arc::clone(&self.derrame);
        let nome = ferramenta.to_string();
        // O terminal é o ramo que sobrevive ao turno: sem a parada emprestada, o
        // `cmd` continuava até o próprio fim e escrevia na pasta concedida depois
        // de o Parar ter devolvido a conversa.
        let do_turno = cancel.clone();
        let parada: local::Parada = Arc::new(move || do_turno.is_cancelled());
        let saida = bloqueante_cancelavel(cancel, move || {
            local::executar(
                &nome,
                serde_json::Value::Object(args),
                &pastas,
                &memoria,
                &derrame,
                Some(parada),
            )
        })
        .await;
        self.concluir(decisao, saida)
    }

    /// A linha do que a ferramenta devolveu, escrita antes de o resultado seguir
    /// para a conversa. O erro dito ao modelo é o mesmo texto que fica na folha,
    /// rubricado e cortado pelo próprio registro.
    fn concluir(&self, decisao: Decisao, saida: Result<local::Saida>) -> Result<local::Saida> {
        match &saida {
            // Uma ferramenta que respondeu com cartão de erro devolve `Ok`: o ato
            // aconteceu e falhou, que é outra coisa de o portão ter negado.
            Ok(saida) if saida.erro => decisao.registrar(&self.registro, Some(&saida.texto)),
            Ok(_) => decisao.registrar(&self.registro, None),
            Err(e) => decisao.registrar(&self.registro, Some(&e.to_string())),
        }
        saida
    }
}

/// `spawn_blocking` não mata `std::process::Command` quando o `JoinHandle` é
/// dropado. O token corta a espera do turno e é conferido antes de o runner
/// começar; trabalho já iniciado pode terminar até seu próprio timeout, mas seu
/// resultado não tem destinatário e a sessão suprime eventos posteriores ao
/// cancelamento.
async fn bloqueante_cancelavel<T, F>(cancel: &CancellationToken, trabalho: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    if cancel.is_cancelled() {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    let cancel_tarefa = cancel.clone();
    let tarefa = tokio::task::spawn_blocking(move || {
        if cancel_tarefa.is_cancelled() {
            return Err(anyhow!(tr("erros.pedidoCancelado", &[])));
        }
        trabalho()
    });
    let resultado = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!(tr("erros.pedidoCancelado", &[])),
        resultado = tarefa => resultado,
    };
    concluir_bloqueante(cancel, resultado)
}

/// O `select!` pode escolher um `JoinHandle` já pronto e o token ser cancelado
/// logo depois. Este ponto único reconfere o token antes de deixar qualquer
/// resultado (inclusive um erro) escapar para o turno.
fn concluir_bloqueante<T>(
    cancel: &CancellationToken,
    resultado: Result<Result<T>, tokio::task::JoinError>,
) -> Result<T> {
    if cancel.is_cancelled() {
        bail!(tr("erros.pedidoCancelado", &[]));
    }
    match resultado {
        Ok(feito) => feito,
        Err(e) => bail!(tr("erros.falhaExecutar", &[("detalhe", &e.to_string())])),
    }
}

/// O cartão e o texto do modelo saem do mesmo resultado: uma ferramenta local
/// responde para o laço de conversa e para um cliente MCP com o que ela fez.
pub fn resultado_local(saida: local::Saida) -> CallToolResult {
    let mut resultado = CallToolResult::success(vec![ContentBlock::text(saida.texto)]);
    resultado.structured_content = Some(saida.vista.para_json());
    resultado.is_error = Some(saida.erro);
    resultado
}

// Qualquer argumento textual pode chegar a um shell, então um separador ou uma
// substituição revoga o benefício de uma concessão de sessão. O `&` simples
// (que cobre o `&&`), a quebra de linha e o `<` também separam/redirecionam no
// cmd.exe, e `^`/`%` são escape e expansão dele: ficar só nos separadores do
// sh deixaria `cmd /C "echo ok & payload"` passar como comando único.
pub(crate) fn argumentos_contem_composto(
    argumentos: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    fn scan(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(texto) => {
                texto.contains('|')
                    || texto.contains(';')
                    || texto.contains('&')
                    || texto.contains("$(")
                    || texto.contains('`')
                    || texto.contains('>')
                    || texto.contains('<')
                    || texto.contains('\n')
                    || texto.contains('\r')
                    || texto.contains('^')
                    || texto.contains('%')
            }
            serde_json::Value::Array(itens) => itens.iter().any(scan),
            serde_json::Value::Object(map) => map.values().any(scan),
            _ => false,
        }
    }
    argumentos.values().any(scan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    static CONTADOR: AtomicUsize = AtomicUsize::new(0);

    /// A pasta do fixture vive o tempo do teste e morre com ele: o `Drop` do
    /// guarda remove a raiz, então nada órfão fica no Temp da máquina.
    struct Temporaria(PathBuf);

    impl Drop for Temporaria {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// O nome leva pid **e** contador, e é preciso os dois. Só o pid daria a
    /// mesma raiz a dois testes do mesmo processo — um apagaria a pasta enquanto
    /// o outro ainda lê — e a raiz da corrida anterior, feita sob outro pid,
    /// jamais seria alcançada por uma limpeza de entrada. Varredura por idade
    /// está fora: dois binários de teste simultâneos apagariam um ao outro o
    /// fixture, a colisão registrada em `docs/melhorias/CONC3.md` §7.
    fn raiz_de_teste() -> (PathBuf, Temporaria) {
        let n = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let raiz =
            std::env::temp_dir().join(format!("aether-execucao-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(&raiz).expect("pasta de teste");
        (raiz.clone(), Temporaria(raiz))
    }

    fn mapa(valor: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        match valor {
            serde_json::Value::Object(mapa) => mapa,
            _ => panic!("a fixture precisa ser um objeto"),
        }
    }

    /// O cadastro do conector embutido como a tela do grafo o escreve: `None` é
    /// o catálogo todo ligado, `Some` é o recorte que o usuário deixou.
    fn cadastro(allowlist: Option<Vec<&str>>) -> Arc<RwLock<Registry>> {
        let mut embutido = local::conector();
        embutido.tool_allowlist = allowlist.map(|v| v.into_iter().map(String::from).collect());
        Arc::new(RwLock::new(
            Registry::new(vec![embutido]).expect("o conector embutido é registrável"),
        ))
    }

    /// A execução de verdade — gate, pastas e memória montados como no
    /// aplicativo — sobre o cadastro que a teste quiser.
    fn execucao_com(
        modo: crate::permissions::AgentMode,
        registry: Arc<RwLock<Registry>>,
    ) -> (Arc<Execucao>, PathBuf, Temporaria) {
        let (execucao, raiz, _, guarda) = execucao_com_eventos(modo, registry);
        (execucao, raiz, guarda)
    }

    fn execucao_com_eventos(
        modo: crate::permissions::AgentMode,
        registry: Arc<RwLock<Registry>>,
    ) -> (Arc<Execucao>, PathBuf, broadcast::Receiver<McpEvent>, Temporaria) {
        let (eventos, receber) = broadcast::channel(8);
        let (raiz, guarda) = raiz_de_teste();
        let pastas = Arc::new(RwLock::new(Pastas {
            raizes: vec![raiz.clone()],
        }));
        let execucao = Execucao::nova(
            Arc::new(Mutex::new(PermissionGate::new(modo))),
            registry,
            eventos,
            Arc::clone(&pastas),
            Arc::new(Custodio::novo(
                &[],
                &raiz.join("modelos"),
                &raiz.join("memoria"),
                raiz.join("rag.json"),
                &raiz.join(crate::ai::base::PASTA),
                pastas,
            )),
            Arc::new(raiz.join("bancos.json")),
            Arc::new(raiz.join("resultados")),
            // Na memória: uma suíte que escrevesse `acoes.sqlite` na pasta de dados
            // de quem corre os testes falsificaria justamente a folha que ela
            // deveria estar conferindo.
            Registro::em_memoria().expect("registro de teste"),
        );
        (execucao, raiz, receber, guarda)
    }

    #[test]
    fn argumentos_simples_nao_sao_compostos() {
        assert!(!argumentos_contem_composto(&mapa(
            json!({ "caminho": "/tmp/arquivo.txt" })
        )));
    }

    #[test]
    fn pipe_torna_os_argumentos_compostos() {
        assert!(argumentos_contem_composto(&mapa(
            json!({ "comando": "cat a | grep b" })
        )));
    }

    #[test]
    fn substituicao_torna_os_argumentos_compostos() {
        assert!(argumentos_contem_composto(&mapa(
            json!({ "comando": "echo $(whoami)" })
        )));
        assert!(argumentos_contem_composto(&mapa(
            json!({ "comando": "echo `whoami`" })
        )));
    }

    #[test]
    fn a_deteccao_de_composto_entra_em_listas_e_objetos() {
        assert!(argumentos_contem_composto(&mapa(
            json!({ "passos": [{ "run": "a && b" }] })
        )));
        assert!(!argumentos_contem_composto(&mapa(
            json!({ "passos": [{ "run": "a" }], "contagem": 3, "ligado": true })
        )));
    }

    #[test]
    fn argumentos_vazios_nao_sao_compostos() {
        assert!(!argumentos_contem_composto(&mapa(json!({}))));
    }

    /// O cmd.exe separa comandos com `&` simples e quebra de linha, redireciona
    /// entrada com `<`, escapa com `^` e expande `%VAR%`: nenhum deles pode
    /// passar como comando único, ou o grant de sessão deixa de reperguntar
    /// diante de `cmd /C "echo ok & payload"`.
    #[test]
    fn separadores_do_cmd_tambem_tornam_composto() {
        for comando in [
            "echo ok & payload",
            "echo ok\npayload",
            "echo ok\rpayload",
            "type saida < entrada.txt",
            "echo ^escapado",
            "echo %PATH%",
        ] {
            assert!(
                argumentos_contem_composto(&mapa(json!({ "comando": comando }))),
                "deveria ser composto: {comando:?}"
            );
        }
    }

    #[test]
    fn comando_unico_sem_separadores_continua_simples() {
        assert!(!argumentos_contem_composto(&mapa(
            json!({ "comando": "git status --short" })
        )));
    }

    /// A recusa do modo não depende do que a ferramenta escreve no disco: um
    /// `Plan` nega a escrita antes de ela chegar ao arquivo. A leitura ele deixa,
    /// e é por isso que o caso testado é o de escrever.
    #[tokio::test]
    async fn o_gate_decide_antes_de_a_ferramenta_rodar() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::Plan, cadastro(None));
        let alvo = raiz.join("proibido.txt");
        let erro = execucao
            .ferramenta(
                "aether",
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" }),
            )
            .await
            .expect_err("Plan não escreve");
        assert_eq!(
            erro.to_string(),
            tr("erros.negadaPeloModo", &[("nome", "escrever_arquivo")])
        );
        assert!(!alvo.exists(), "negada é não escrita");
    }

    /// O recorte do grafo, lido pela execução que atende as duas portas:
    /// desligada é `false`; sem recorte é o catálogo todo.
    #[test]
    fn a_allowlist_do_grafo_decide_o_que_a_execucao_aceita() {
        let (recortada, _, _guarda_recorte) = execucao_com(
            crate::permissions::AgentMode::FullAccess,
            cadastro(Some(vec!["ler_arquivo"])),
        );
        assert!(recortada.permite_local("ler_arquivo"), "ligada está");
        assert!(
            !recortada.permite_local("escrever_arquivo"),
            "desligada no grafo não passa aqui também"
        );

        let (inteira, _, _guarda_inteira) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        assert!(
            inteira.permite_local("escrever_arquivo"),
            "sem recorte é o catálogo que o aplicativo sabe rodar"
        );
    }

    /// Cadastro vazio não é cadastro aberto: sem o conector embutido não houve
    /// decisão, e permissão não se deduz do silêncio — a mesma resposta de
    /// `manager::permitidas`, para o mesmo ato não ter duas.
    #[test]
    fn sem_cadastro_nao_ha_permicao() {
        let vazio = Arc::new(RwLock::new(Registry::new(vec![]).expect("cadastro vazio")));
        let (execucao, _, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, vazio);
        assert!(
            !execucao.permite_local("ler_arquivo"),
            "um cadastro sem o conector embutido não autoriza nada"
        );
    }

    #[tokio::test]
    async fn token_ja_cancelado_nao_cria_card_nem_executa() {
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        cancel.cancel();
        let alvo = raiz.join("cancelado-antes.txt");
        let erro = execucao
            .ferramenta_cancelavel(
                local::CONECTOR,
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": "não pode existir" }),
                Some(7),
                &cancel,
            )
            .await
            .expect_err("token cancelado recusa a chamada");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(!alvo.exists(), "execução não começa com token já cancelado");
        assert!(execucao.aprovacoes().pending_ids().is_empty());
        assert!(trava_estado(&execucao.gate()).pending().count() == 0);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), eventos.recv())
                .await
                .is_err(),
            "chamada já cancelada não publica aprovação"
        );
    }

    #[tokio::test]
    async fn cancelar_a_espera_nega_o_card_e_impede_a_escrita() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("aprovacao-cancelada.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "tardia" });
        let tarefa = {
            let execucao = Arc::clone(&execucao);
            let cancel_tarefa = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        Some(9),
                        &cancel_tarefa,
                    )
                    .await
            })
        };
        let McpEvent::ApprovalRequested { request } =
            timeout(Duration::from_secs(1), eventos.recv())
                .await
                .expect("card chega")
                .expect("canal de eventos aberto")
        else {
            panic!("era um pedido de aprovação");
        };
        assert_eq!(request.turn_id, Some(9));

        cancel.cancel();
        let resultado = timeout(Duration::from_secs(1), tarefa)
            .await
            .expect("espera termina com o turno")
            .expect("tarefa do turno conclui")
            .expect_err("cancelamento nega a chamada");
        assert_eq!(resultado.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(!alvo.exists(), "cancelada não escreve");
        assert!(execucao.aprovacoes().pending_ids().is_empty());
        assert!(!execucao.aprovacoes().resolve(&request.id, true));
        assert!(trava_estado(&execucao.gate()).pending().count() == 0);
    }

    #[tokio::test]
    async fn aprovacao_seguida_de_cancelamento_nao_autoriza_execucao() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("aprovada-e-cancelada.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "tardia" });
        let tarefa = {
            let execucao = Arc::clone(&execucao);
            let cancel_tarefa = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        Some(10),
                        &cancel_tarefa,
                    )
                    .await
            })
        };
        let McpEvent::ApprovalRequested { request } =
            timeout(Duration::from_secs(1), eventos.recv())
                .await
                .expect("card chega")
                .expect("canal de eventos aberto")
        else {
            panic!("era um pedido de aprovação");
        };

        // Sem yield entre os dois fatos: a aprovação acorda o waiter, mas o token
        // já está cancelado antes de ele voltar a executar.
        assert!(execucao.aprovacoes().resolve(&request.id, true));
        cancel.cancel();
        let resultado = timeout(Duration::from_secs(1), tarefa)
            .await
            .expect("espera termina com o turno")
            .expect("tarefa do turno conclui")
            .expect_err("aprovação/cancelamento nega a chamada");
        assert_eq!(resultado.to_string(), tr("erros.pedidoCancelado", &[]));
        assert!(!alvo.exists(), "resolver não reabre uma chamada cancelada");
    }

    #[test]
    fn resultado_bloqueante_pronto_com_cancelamento_posterior_e_descartado() {
        use tokio_util::sync::CancellationToken;

        let cancel = CancellationToken::new();
        // O select já escolheu o ramo do resultado; o cancelamento chegou
        // depois. A conclusão precisa vencer esse Ok tardio.
        cancel.cancel();
        let resultado = Ok::<_, tokio::task::JoinError>(Ok::<_, anyhow::Error>(42));
        let erro = concluir_bloqueante(&cancel, resultado)
            .expect_err("resultado tardio não pode voltar ao turno");
        assert_eq!(erro.to_string(), tr("erros.pedidoCancelado", &[]));
    }

    #[tokio::test]
    async fn cancelamento_encerra_a_espera_do_spawn_blocking_sem_matar_o_processo() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::mpsc;
        use tokio::sync::mpsc as tokio_mpsc;
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (iniciou_tx, mut iniciou_rx) = tokio_mpsc::unbounded_channel();
        let (soltar_tx, soltar_rx) = mpsc::channel();
        let terminou = Arc::new(AtomicU64::new(0));
        let cancel = CancellationToken::new();
        let tarefa = {
            let cancel = cancel.clone();
            let terminou = Arc::clone(&terminou);
            tokio::spawn(async move {
                bloqueante_cancelavel(&cancel, move || {
                    iniciou_tx.send(()).expect("aviso de início");
                    soltar_rx
                        .recv_timeout(Duration::from_secs(5))
                        .expect("tarefa bloqueante é solta pelo teste");
                    terminou.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, anyhow::Error>(())
                })
                .await
            })
        };
        timeout(Duration::from_secs(1), iniciou_rx.recv())
            .await
            .expect("tarefa bloqueante começou")
            .expect("aviso de início");

        cancel.cancel();
        assert!(
            timeout(Duration::from_millis(250), tarefa)
                .await
                .expect("o futuro do turno não espera o processo")
                .expect("tarefa do turno conclui")
                .is_err()
        );
        assert_eq!(
            terminou.load(Ordering::SeqCst),
            0,
            "o processo ainda rodava"
        );

        // A limitação é real: dropar o JoinHandle não mata std::process::Command.
        // O resultado tardio fica sem destinatário; a sessão do turno também já
        // suprime resultados depois do cancelamento.
        soltar_tx.send(()).expect("solta o trabalho tardio");
        timeout(Duration::from_secs(1), async {
            while terminou.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("trabalho bloqueante termina depois");
    }

    /// A prova pela porta da ferramenta, não pela função: é aqui que a parada do
    /// turno precisa chegar até o `cmd`. O comando escolhe um tempo natural maior
    /// que a espera do teste, então a marca ausente depois dele só se explica por
    /// uma árvore derrubada — medir só a volta do futuro não distinguiria
    /// "cortou a espera" de "cortou o processo".
    #[tokio::test]
    #[cfg(windows)]
    async fn o_parar_derruba_o_processo_do_comando() {
        use tokio_util::sync::CancellationToken;
        let (execucao, raiz, _eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let marca = raiz.join("marca-parar.txt");
        let cancel = CancellationToken::new();
        let tarefa = {
            let execucao = Arc::clone(&execucao);
            let c = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "executar_comando",
                        ToolEffect::Destructive,
                        json!({
                            "comando": "ping -n 2 127.0.0.1 >nul & echo vive > marca-parar.txt",
                            "tempoLimite": 30
                        }),
                        Some(42),
                        &c,
                    )
                    .await
            })
        };
        tokio::time::sleep(Duration::from_millis(120)).await;
        let inicio = std::time::Instant::now();
        cancel.cancel();
        let voltou = tokio::time::timeout(Duration::from_secs(3), tarefa)
            .await
            .expect("o Parar devolve o turno")
            .expect("a tarefa do turno conclui");
        assert_eq!(
            voltou.expect_err("parada devolve erro, não saída").to_string(),
            tr("erros.pedidoCancelado", &[]),
            "a porta da ferramenta não devolveu o erro de parada"
        );
        assert!(inicio.elapsed() < Duration::from_secs(2), "{:?}", inicio.elapsed());

        // Mais que o tempo natural do `ping`: se o filho tivesse continuado, a
        // marca estaria escrita.
        tokio::time::sleep(Duration::from_millis(1_600)).await;
        assert!(!marca.exists(), "o comando sobreviveu ao Parar e escreveu a marca");
    }

    // -----------------------------------------------------------------------
    // A folha
    // -----------------------------------------------------------------------
    //
    // Os testes abaixo não conferem a tabela — isso é do módulo `registro` — e sim
    // a costura: que cada porta deste portão deixa exatamente uma linha, com o
    // veredicto que ele de fato deu. Uma folha que só ganha linha quando a
    // ferramenta roda é marketing, e nada neste arquivo prova o contrário tão
    // barato quanto contar as linhas depois de uma recusa.

    /// A última linha da folha, lida pelo mesmo `recentes` que a ferramenta usa. Um
    /// `SELECT` próprio no teste provaria o `SELECT`, e não o registro.
    fn ultima(execucao: &Execucao) -> crate::registro::Acao {
        execucao
            .registro()
            .recentes(&crate::registro::Filtro::default())
            .expect("a folha lê")
            .into_iter()
            .next()
            .expect("havia linha para conferir")
    }

    async fn primeiro_card(eventos: &mut broadcast::Receiver<McpEvent>) -> ApprovalRequest {
        let McpEvent::ApprovalRequested { request } =
            tokio::time::timeout(Duration::from_secs(1), eventos.recv())
                .await
                .expect("card chega")
                .expect("canal de eventos aberto")
        else {
            panic!("o primeiro evento era um pedido de aprovação");
        };
        request
    }

    #[tokio::test]
    async fn o_que_rodou_deixa_uma_linha_e_nao_duas() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let alvo = raiz.join("folha.txt");
        execucao
            .ferramenta(
                local::CONECTOR,
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" }),
            )
            .await
            .expect("FullAccess escreve");
        let linha = ultima(&execucao);
        assert_eq!(linha.ferramenta, "escrever_arquivo", "{linha:?}");
        assert_eq!(linha.conector, local::CONECTOR, "{linha:?}");
        assert_eq!(linha.veredicto, "permitida", "{linha:?}");
        assert_eq!(linha.efeito, "mutating", "{linha:?}");
        assert_eq!(linha.modo, "full-access", "{linha:?}");
        assert!(linha.ok, "o que rodou não é uma falha: {linha:?}");
        assert!(
            linha.alvo.contains("folha.txt"),
            "o esqueleto do argumento tem de estar na folha: {:?}",
            linha.alvo
        );
        assert_eq!(
            execucao.registro().total().expect("conta"),
            1,
            "uma chamada, uma linha"
        );
    }

    /// A recusa do modo é a linha que uma folha de marketing apagaria, e é justamente
    /// a que alguém procura depois. O arquivo não existe e a linha existe: as duas
    /// metades do mesmo fato.
    #[tokio::test]
    async fn o_modo_que_negara_deixa_a_recusa_escrita() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::Plan, cadastro(None));
        let alvo = raiz.join("folha-proibida.txt");
        let erro = execucao
            .ferramenta(
                local::CONECTOR,
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" }),
            )
            .await
            .expect_err("Plan não escreve");
        assert!(!alvo.exists(), "negada é não escrita");
        let linha = ultima(&execucao);
        assert_eq!(linha.veredicto, "negada-modo", "{linha:?}");
        assert_eq!(linha.modo, "plan", "{linha:?}");
        assert!(!linha.ok, "recusa não é sucesso: {linha:?}");
        assert!(
            linha.alvo.contains(&erro.to_string()),
            "a folha diz outra coisa além do que a conversa leu: {:?}",
            linha.alvo
        );
    }

    #[tokio::test]
    async fn o_card_negado_deixa_a_recusa_e_o_turno() {
        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("folha-negada.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" });
        let tarefa = {
            let execucao = Arc::clone(&execucao);
            let cancel_tarefa = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        Some(3),
                        &cancel_tarefa,
                    )
                    .await
            })
        };
        let request = primeiro_card(&mut eventos).await;
        assert!(execucao.aprovacoes().resolve(&request.id, false));
        tarefa.await.expect("a tarefa do turno conclui").expect_err("negada");
        assert!(!alvo.exists(), "negada no card não escreve");
        let linha = ultima(&execucao);
        assert_eq!(linha.veredicto, "negada-card", "{linha:?}");
        assert_eq!(linha.turno, Some(3), "o turno de quem pediu fica na linha");
        assert!(!linha.ok, "{linha:?}");
    }

    /// O Parar durante a espera é uma recusa com motivo próprio, e não um card
    /// negado: quem apertou Parar não disse «não faça», disse «parei de esperar».
    #[tokio::test]
    async fn o_parar_na_espera_deixa_linha_de_cancelamento() {
        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("folha-cancelada.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" });
        let tarefa = {
            let execucao = Arc::clone(&execucao);
            let cancel_tarefa = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        None,
                        &cancel_tarefa,
                    )
                    .await
            })
        };
        let request = primeiro_card(&mut eventos).await;
        cancel.cancel();
        tarefa.await.expect("a tarefa do turno conclui").expect_err("cancelada");
        assert!(!alvo.exists(), "cancelada não escreve");
        assert!(
            !execucao.aprovacoes().resolve(&request.id, true),
            "o Parar fecha o card, e uma resposta tardia não o reabre"
        );
        let linha = ultima(&execucao);
        assert_eq!(linha.veredicto, "cancelada", "{linha:?}");
        assert!(!linha.ok, "{linha:?}");
    }

    /// Um segredo que passa pelo portão não pode ficar na folha, e não basta o
    /// módulo conferir a própria redação: é aqui que o argumento chega cru, antes de
    /// virar esqueleto. O caso é o de um arquivo escrito com uma chave JSON dentro —
    /// o formato que a redação por rótulo já viu e ainda assim deixava passar.
    #[tokio::test]
    async fn a_folha_nao_fica_com_a_chave_da_chamada() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let chave = "sk-proj-Abc123Xyz999Qqq";
        let alvo = raiz.join("folha-chave.txt");
        let corpo = format!(r#"{{"api_key": "{chave}"}}"#);
        let _ = execucao
            .ferramenta(
                local::CONECTOR,
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": corpo }),
            )
            .await;
        let linha = ultima(&execucao);
        let json = serde_json::to_string(&linha).expect("a linha serializa");
        assert!(!json.contains(chave), "a chave atravessou a folha: {json}");
        assert!(
            !linha.alvo.contains("Abc123Xyz999"),
            "o miúdo da chave ficou no esqueleto: {}",
            linha.alvo
        );
        assert!(
            linha.segredos.iter().any(|f| f == "chave-provedor"),
            "a classe do segredo tem de aparecer: {json}"
        );
        assert!(linha.bytes > 0, "o tamanho real da chamada é um número: {json}");
    }

    /// A ferramenta de ler a folha é uma chamada como outra qualquer e passa pelo
    /// portão: se ela não rotear, «o que você fez?» vira erro de ferramenta
    /// inexistente na frente do modelo. E ela mesma deixa linha — a consulta também
    /// é um ato sobre a máquina.
    #[tokio::test]
    async fn a_folha_se_lee_pela_porta_de_ferramenta() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let alvo = raiz.join("folha-lida.txt");
        execucao
            .ferramenta(
                local::CONECTOR,
                "escrever_arquivo",
                ToolEffect::Mutating,
                json!({ "caminho": alvo.to_string_lossy(), "conteudo": "x" }),
            )
            .await
            .expect("escreve");
        let saida = execucao
            .ferramenta(
                local::CONECTOR,
                "acoes_recentes",
                ToolEffect::ReadOnly,
                json!({ "limite": 5 }),
            )
            .await
            .expect("ler a folha é leitura");
        assert!(!saida.erro, "{}", saida.texto);
        assert!(
            saida.texto.contains("escrever_arquivo"),
            "a consulta não mostrou a chamada feita: {}",
            saida.texto
        );
        // A própria leitura ainda não está na resposta que ela devolveu: a linha do
        // ato de ler é escrita depois de a leitura acontecer.
        assert!(
            !saida.texto.contains("acoes_recentes"),
            "a consulta registrou a si mesma antes de responder: {}",
            saida.texto
        );
        let lida = &ultima(&execucao);
        assert_eq!(lida.ferramenta, "acoes_recentes", "{lida:?}");
        assert_eq!(lida.veredicto, "permitida", "{lida:?}");
        assert_eq!(
            execucao.registro().total().expect("conta"),
            2,
            "a leitura não se registra duas vezes"
        );
    }

    /// A corrente tem de fechar depois de uma série real de decisões — permitida,
    /// negada, cancelada, falha — e não só das linhas fabricadas do módulo. É o
    /// custo de verdade: dois `BEGIN IMMEDIATE` por chamada, e a cauda que eles
    /// deixam atrás.
    #[tokio::test]
    async fn uma_serie_de_decisoes_deixa_a_corrente_fechada() {
        let (execucao, raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let ausencia = raiz.join("nao-existe.txt");
        for _ in 0..6 {
            let _ = execucao
                .ferramenta(
                    local::CONECTOR,
                    "ler_arquivo",
                    ToolEffect::ReadOnly,
                    json!({ "caminho": ausencia.to_string_lossy() }),
                )
                .await;
        }
        let corrente = execucao.registro().verificar().expect("conferência lê");
        assert_eq!(execucao.registro().total().expect("conta"), 6);
        assert_eq!(corrente.estado, crate::registro::Estado::Integra, "{corrente:?}");
        assert_eq!(corrente.falhas, 0, "{corrente:?}");
        assert_eq!(execucao.registro().falhas(), 0, "a folha não recusou acréscimo");
    }
}
