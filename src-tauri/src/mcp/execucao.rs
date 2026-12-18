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
use crate::permissions::{
    Decision, PendingApproval, PermissionGate, ReservaEmVoo, ToolEffect, chave_do_pedido,
};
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

/// Quando uma chamada precisa de reserva em voo. Só a porta **sem turno** reserva: é
/// a única onde o transporte reentrega — `commands.rs` chama `call_tool_inner` com
/// `None` e um token novo, e foi ali que a reentrega foi medida. O motor reserva o
/// token do turno antes de rodar (`register_turn`, um único criador), então as
/// chamadas dele têm turno e não passam pela guarda: duas escritas idênticas de dois
/// agentes ao mesmo tempo continuam podendo rodar, cada uma com o seu cartão.
///
/// Leitura fica de fora: não há efeito a duplicar, e recusar duas leituras iguais em
/// paralelo custaria mais do que deixar rodar duas vezes.
fn reserva_em_voo(efeito: ToolEffect, turn_id: Option<u64>) -> bool {
    turn_id.is_none() && efeito != ToolEffect::ReadOnly
}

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
                let empreonta =
                    crate::permissions::chave_do_pedido(connector_id, ferramenta, &request.arguments, turn_id);
                let receiver = self.approvals.register(&request);
                let duplicada = trava_estado(&self.gate).pendurar(
                    request.id.clone(),
                    PendingApproval {
                        connector_id: request.connector_id.clone(),
                        tool: request.tool.clone(),
                        effect: efeito,
                        compound,
                        created_at: Instant::now(),
                        turn_id,
                        resumo: crate::permissions::resumo_dos_argumentos(&request.arguments),
                        empreonta,
                    },
                );
                if let Some(original) = duplicada {
                    // Recarga de janela reentrega a mensagem que o núcleo já tinha lido:
                    // medido em `scratch/cdp-posta-contagem.mjs`, um `postMessage` da página
                    // e duas fichas penduradas. Dois cartões aprovados são dois efeitos no
                    // disco, então a cópia é recusa e não cartão — quem espera é o que já
                    // está na tela.
                    self.approvals.cancel(&request.id);
                    return Err(self.recusa(
                        &mut entrada,
                        inicio,
                        Veredicto::Duplicada,
                        tr("erros.chamadaDuplicada", &[("id", original.as_str())]),
                    ));
                }
                let _ = self.events.send(McpEvent::ApprovalRequested {
                    request: request.para_tela(),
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

        // A guarda do cartão cobre o caminho que **pede** cartão. O caminho que não
        // pede — `auto-accept`, ou efeito que o modo deixa passar — chega aqui sem
        // cartão nenhum, e uma reentrega do transporte executaria o mesmo efeito duas
        // vezes com duas linhas `permitida` na folha e nada avisando. A reentrega foi
        // medida em `scratch/cdp-posta-contagem.mjs`: um `postMessage` da página e duas
        // fichas penduradas, quando o que o transporte entrega é o cartão; sem cartão,
        // ninguém via. Quem vale, e por quê, está em [`reserva_em_voo`].
        let _reserva = if reserva_em_voo(efeito, turn_id) {
            let empreonta = chave_do_pedido(
                connector_id,
                ferramenta,
                &serde_json::Value::Object(args.clone()),
                turn_id,
            );
            if !trava_estado(&self.gate).reservar_em_voo(&empreonta) {
                let Decisao {
                    mut entrada,
                    inicio,
                    ..
                } = decisao;
                return Err(
                    self.recusa(
                        &mut entrada,
                        inicio,
                        Veredicto::Duplicada,
                        tr("erros.chamadaEmVoo", &[]),
                    )
                    .into(),
                );
            }
            Some(ReservaEmVoo::nova(&self.gate, empreonta))
        } else {
            None
        };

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
            // aconteceu e falhou, que é outra coisa de o portão ter negado. O comando que
            // não chegou a fim é do mesmo tipo: a ferramenta respondeu certa, e o ato não
            // se completou — a folha não pode dizer «feito» de um processo que o prazo
            // derrubou.
            Ok(saida) if saida.erro || saida.vista.sem_fim() => {
                decisao.registrar(&self.registro, Some(&saida.texto))
            }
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

    /// O cartão é a última barreira antes de o pedido tocar a máquina, e a janela
    /// pode abri-lo sem o evento que traz os argumentos — reload no meio do turno,
    /// ou aprovação que nasceu antes de o front ouvir. A linha então tem de vir no
    /// snapshot, senão a pessoa autoriza `escrever_arquivo` sem saber em qual
    /// caminho, e o segredo do pedido não pode vir junto com ela.
    #[tokio::test]
    async fn o_cartao_pendente_carrega_a_linha_dos_argumentos_sem_o_segredo() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("cartao-com-resumo.txt");
        let args = json!({
            "caminho": alvo.to_string_lossy(),
            "conteudo": "linha",
            "token": "segredo-que-nao-entra-na-janela",
        });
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
                        Some(11),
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
        let resumo = trava_estado(&execucao.gate())
            .pending()
            .find(|(id, _)| **id == request.id)
            .map(|(_, aprovacao)| aprovacao.resumo.clone())
            .expect("o pending carrega a linha do pedido");
        assert!(resumo.contains("caminho="), "{resumo}");
        assert!(resumo.contains("token=•"), "{resumo}");
        assert!(!resumo.contains("segredo-que-nao-entra-na-janela"), "{resumo}");
        // A outra porta do mesmo cartão: o evento que o front desenha chave por chave
        // também não pode levar a credencial escrita — era por aqui que ela aparecia na
        // tela diante do botão de aprovar.
        let janela = request.arguments.to_string();
        assert_eq!(request.arguments["token"], "•", "{janela}");
        assert!(!janela.contains("segredo-que-nao-entra-na-janela"), "{janela}");
        assert_eq!(request.arguments["conteudo"], "linha", "{janela}");

        assert!(execucao.aprovacoes().resolve(&request.id, false));
        tarefa.await.expect("a tarefa do turno conclui").expect_err("negada");
        assert!(!alvo.exists(), "o cartão lido não é cartão aprovado");
    }

    /// O par do teste acima, e é o que segura a tentação de mascarar no lugar errado.
    /// A janela vê `•` e `[redigido]`; a ferramenta tem de receber o byte original, ou
    /// o cartão deixaria de ser uma proteção para virar um corruptor do que foi aprovado.
    #[tokio::test]
    async fn a_janela_ve_mascarado_e_a_ferramenta_recebe_o_bruto() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("cartao-aprovado.txt");
        let caminho = alvo.to_string_lossy().to_string();
        let linha_crua = "a frase que tem de sair inteira do outro lado";
        let args = json!({
            "caminho": &caminho,
            "conteudo": linha_crua,
            "token": "segredo-que-nao-entra-na-janela",
            "notas": "a chave sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789 mora aqui",
        });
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
                        Some(21),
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
        let janela = request.arguments.to_string();
        assert_eq!(request.arguments["token"], "•", "{janela}");
        assert!(!janela.contains("sk-proj-Ab3d"), "forma de chave na janela: {janela}");
        assert!(
            janela.contains(crate::ai::segredo::MARCA),
            "a janela precisa mostrar que havia algo rubricado: {janela}"
        );
        assert_eq!(request.arguments["caminho"], caminho.as_str(), "{janela}");

        assert!(execucao.aprovacoes().resolve(&request.id, true));
        tarefa.await.expect("a tarefa do turno conclui").expect("aprovada roda");
        let escrito = std::fs::read_to_string(&alvo).expect("o arquivo foi escrito");
        assert_eq!(escrito, linha_crua, "mascarar a janela não pode mascarar a execução");
    }

    /// Recarregar a janela com um pedido no ar reentrega a mesma chamada ao núcleo — não é
    /// artefato do instrumento: `scratch/cdp-posta-contagem.mjs` contou um `postMessage` da
    /// página e duas fichas abertas. Duas fichas aprovadas são duas escritas, e a pessoa
    /// que aprovou uma autorizou uma. A cópia então é recusada ainda no gate, sem cartão e
    /// sem tocar na ferramenta; a chamada original continua esperando, e repetir depois de
    /// resolvida volta a ser uma chamada nova.
    #[tokio::test]
    async fn a_entrega_repetida_nao_abre_segundo_cartao_nem_segunda_escrita() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, mut eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::Default, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("recarga-de-janela.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "uma vez só" });

        let primeira = {
            let execucao = Arc::clone(&execucao);
            let cancel_tarefa = cancel.clone();
            let args = args.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        Some(31),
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

        let copia = timeout(
            Duration::from_secs(2),
            {
                let execucao = Arc::clone(&execucao);
                let cancel_copia = cancel.clone();
                let args_copia = args.clone();
                async move {
                    execucao
                        .ferramenta_cancelavel(
                            local::CONECTOR,
                            "escrever_arquivo",
                            ToolEffect::Mutating,
                            args_copia,
                            Some(31),
                            &cancel_copia,
                        )
                        .await
                }
            },
        )
        .await
        .expect("a cópia responde em vez de ficar pendurada");
        let erro = copia.expect_err("a mesma entrega não pode virar segunda execução");
        let dito = erro.to_string();
        assert!(dito.contains(&request.id), "a recusa tem de dizer qual cartão espera: {dito}");
        assert!(
            matches!(
                eventos.try_recv(),
                Err(broadcast::error::TryRecvError::Empty)
            ),
            "a cópia abriu cartão próprio, então rodaria de novo"
        );
        assert_eq!(
            trava_estado(&execucao.gate()).pending().count(),
            1,
            "um pedido, uma ficha"
        );
        // A folha conta a recusa com o veredicto certo. Sem esta linha a pessoa que
        // abrir o histórico veria uma chamada a menos — exatamente a que o núcleo
        // deixou de rodar por já estar pendurada.
        let folha = execucao.registro().painel(1).expect("folha");
        assert_eq!(folha.itens.len(), 1, "{:?}", folha.itens);
        assert_eq!(folha.itens[0].ferramenta, "escrever_arquivo", "{:?}", folha.itens[0]);
        assert_eq!(
            folha.itens[0].veredicto, "duplicada",
            "a recusa tem de chegar à folha pelo nome certo: {:?}",
            folha.itens[0]
        );

        assert!(execucao.aprovacoes().resolve(&request.id, true));
        primeira.await.expect("a primeira conclui").expect("aprovada roda");
        assert_eq!(
            std::fs::read_to_string(&alvo).expect("o arquivo foi escrito"),
            "uma vez só"
        );
        assert_eq!(
            trava_estado(&execucao.gate()).pending().count(),
            0,
            "resolvida a ficha tem de sair da lista"
        );

        // Depois de resolvida, a mesma chamada é uma chamada nova: recusar para sempre
        // seria a guarda virar buraco — o modelo não conseguiria repetir uma escrita
        // legítima depois de a primeira ter acabado. O laço come o `ApprovalSettled` da
        // ficha resolvida antes de cobrar o cartão novo.
        let reeditada = {
            let execucao = Arc::clone(&execucao);
            let cancel_rede = cancel.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "escrever_arquivo",
                        ToolEffect::Mutating,
                        args,
                        Some(31),
                        &cancel_rede,
                    )
                    .await
            })
        };
        let mut novo = None;
        for _ in 0..8 {
            let Ok(evento) = timeout(Duration::from_secs(1), eventos.recv()).await else {
                break;
            };
            if let Ok(evento) = evento {
                if let McpEvent::ApprovalRequested { request: r } = evento {
                    novo = Some(r);
                    break;
                }
            }
        }
        let novo = novo.expect("a repetição pede aprovação de novo");
        assert_ne!(novo.id, request.id, "o cartão novo herdou o id do velho");
        assert!(execucao.aprovacoes().resolve(&novo.id, false));
        reeditada.await.expect("a repetição conclui").expect_err("negada");
        assert_eq!(trava_estado(&execucao.gate()).pending().count(), 0);
        // A recusa da cópia tem de desamarrar o waiter que ela mesma registrou: um
        // `Sender` órfão no broker é uma ficha que ninguém vê e que alguém ainda
        // pode resolver por acidente.
        assert_eq!(
            execucao.aprovacoes().cancel_turn(31),
            0,
            "a entrega recusada deixou espera pendurada"
        );
    }

    // -----------------------------------------------------------------------
    // A guarda do ramo que não pede cartão
    // -----------------------------------------------------------------------
    //
    // O teste acima cobre a entrega repetida que **pede** cartão: `pendurar` recusa a
    // cópia antes de ela virar ficha. O ramo que não pede — `auto-accept`, ou um efeito
    // que o modo deixa passar — não passa por lá, e era ali que a reentrega do transporte
    // rodava o mesmo efeito duas vezes com duas linhas `permitida` na folha e nada
    // avisando. Os quatro abaixo fecham esse buraco e provam o recorte que o evita: a
    // guarda vale em voo, só na porta sem turno, e só para efeito que não é leitura.

    #[test]
    fn a_guarda_em_voo_cobre_a_porta_sem_turno_e_deixa_fora_a_leitura() {
        assert!(reserva_em_voo(ToolEffect::Mutating, None));
        assert!(reserva_em_voo(ToolEffect::Destructive, None));
        assert!(reserva_em_voo(ToolEffect::Rede, None));
        assert!(
            !reserva_em_voo(ToolEffect::ReadOnly, None),
            "leitura não tem efeito a duplicar, e recusar duas leituras iguais em paralelo custaria mais do que deixar rodar duas vezes"
        );
        assert!(
            !reserva_em_voo(ToolEffect::Mutating, Some(31)),
            "o lote do motor tem turno: reservar aqui mataria duas escritas idênticas de dois agentes ao mesmo tempo"
        );
        assert!(!reserva_em_voo(ToolEffect::ReadOnly, Some(31)));
    }

    #[tokio::test]
    async fn depois_que_a_chamada_acaba_a_mesma_escrita_rola_de_novo() {
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, _eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let cancel = CancellationToken::new();
        let alvo = raiz.join("repetida.txt");
        let args = json!({ "caminho": alvo.to_string_lossy(), "conteudo": "uma vez só" });

        // Sem turno e sem cartão: o modo deixa passar, então as duas chamadas seguem pelo
        // mesmo portão. A segunda só roda se a reserva soltou a chave quando a primeira
        // acabou — com a reserva permanente esta seria recusa para sempre, e o modelo não
        // conseguiria repetir uma escrita legítima depois de a primeira ter terminado.
        for vez in 1..=2 {
            let saida = execucao
                .ferramenta_cancelavel(
                    local::CONECTOR,
                    "escrever_arquivo",
                    ToolEffect::Mutating,
                    args.clone(),
                    None,
                    &cancel,
                )
                .await;
            saida.unwrap_or_else(|e| panic!("a vez {vez} foi recusada: {e}"));
            assert_eq!(
                trava_estado(&execucao.gate()).chamadas_em_voo(),
                0,
                "a vez {vez} deixou a chave presa"
            );
        }
        assert_eq!(
            std::fs::read_to_string(&alvo).expect("o arquivo foi escrito"),
            "uma vez só"
        );
    }

    #[tokio::test]
    #[cfg(windows)]
    async fn a_chamada_sem_turno_repetida_enquanto_rola_e_recusada() {
        use tokio::time::timeout;
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, _eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let cancel = CancellationToken::new();
        let nasceu = raiz.join("em-voo-nasceu.txt");
        let args = json!({
            "comando": "echo nasci > em-voo-nasceu.txt & cmd /C \"for /L %i in (1,1,600) do @(echo t >> em-voo-tique.txt & ping -n 1 127.0.0.1 >nul)\"",
            "tempoLimite": 30,
        });

        // A porta sem turno é a da janela: `commands.rs` chama `call_tool_inner` com
        // `None` e um token novo, e foi ali que a reentrega foi medida. O comando é lento
        // de propósito porque a guarda só se prova com as duas chamadas ao mesmo tempo — o
        // laço com `ping` é o que o teste do job object já usa, e o teto de 600 é o que
        // impede uma corrida mutante de deixar o laço escrevendo para sempre na pasta
        // temporária.
        let primeira = {
            let execucao = Arc::clone(&execucao);
            let c = cancel.clone();
            let args = args.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "executar_comando",
                        ToolEffect::Destructive,
                        args,
                        None,
                        &c,
                    )
                    .await
            })
        };
        for _ in 0..80 {
            if nasceu.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(nasceu.exists(), "o comando da primeira chamada não nasceu em 4 s");
        assert_eq!(
            trava_estado(&execucao.gate()).chamadas_em_voo(),
            1,
            "a chamada lenta não reservou a chave: a guarda não está no caminho de execução"
        );

        // A cópia é a reentrega: mesma ferramenta, mesmos argumentos, mesma porta sem
        // turno e token próprio, como a janela faz. Sem a guarda ela entraria no mesmo laço
        // e ficaria pendurada; com a guarda responde na hora e grava a recusa.
        let copia = timeout(
            Duration::from_secs(3),
            {
                let execucao = Arc::clone(&execucao);
                let args_copia = args.clone();
                async move {
                    execucao
                        .ferramenta_cancelavel(
                            local::CONECTOR,
                            "executar_comando",
                            ToolEffect::Destructive,
                            args_copia,
                            None,
                            &CancellationToken::new(),
                        )
                        .await
                }
            },
        )
        .await
        .expect("a cópia responde em vez de entrar no mesmo laço");
        let dito = copia
            .expect_err("a reentrega não pode virar segunda execução")
            .to_string();
        assert_eq!(
            dito,
            tr("erros.chamadaEmVoo", &[]),
            "a recusa tem de dizer o motivo certo: {dito}"
        );

        // A folha conta a recusa com o veredicto certo. Sem esta linha a pessoa que abre o
        // histórico veria uma chamada a menos — exatamente a que o núcleo deixou de rodar
        // porque a primeira ainda estava no meio.
        let linhas = execucao
            .registro()
            .recentes(&crate::registro::Filtro::default())
            .expect("a folha lê");
        assert_eq!(linhas.len(), 1, "a recusa é a única linha: {:?}", linhas);
        assert_eq!(linhas[0].ferramenta, "executar_comando", "{:?}", linhas[0]);
        assert_eq!(linhas[0].veredicto, "duplicada", "{:?}", linhas[0]);
        assert_eq!(
            trava_estado(&execucao.gate()).chamadas_em_voo(),
            1,
            "a recusa soltou a chave da primeira, que continua rodando"
        );

        cancel.cancel();
        primeira
            .await
            .expect("a tarefa conclui")
            .expect_err("parada devolve erro, não saída");
        assert_eq!(
            trava_estado(&execucao.gate()).chamadas_em_voo(),
            0,
            "a chamada acabada deixou a chave presa"
        );
    }

    #[tokio::test]
    #[cfg(windows)]
    async fn o_lote_com_turno_nao_passa_pela_guarda_em_voo() {
        use tokio_util::sync::CancellationToken;

        let (execucao, raiz, _eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let cancel = CancellationToken::new();
        let cancel_copia = CancellationToken::new();
        let nasceu = raiz.join("lote-nasceu.txt");
        let args = json!({
            "comando": "echo nasci > lote-nasceu.txt & cmd /C \"for /L %i in (1,1,600) do @(echo t >> lote-tique.txt & ping -n 1 127.0.0.1 >nul)\"",
            "tempoLimite": 30,
        });

        // `roda_em_lote` dispara as chamadas de um turno uma dentro da outra, todas com o
        // mesmo token do turno — e por isso todas com turno. Duas escritas idênticas de
        // dois agentes ao mesmo tempo têm de poder rodar: é exatamente o custo que a
        // extensão sem este recorte teria, e é o que `SEC.md` reservou para decisão do
        // dono. Este teste é o que prova que o recorte existe na porta de verdade, e não só
        // no predicado.
        let primeira = {
            let execucao = Arc::clone(&execucao);
            let c = cancel.clone();
            let args = args.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "executar_comando",
                        ToolEffect::Destructive,
                        args,
                        Some(77),
                        &c,
                    )
                    .await
            })
        };
        for _ in 0..80 {
            if nasceu.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(nasceu.exists(), "o comando do turno não nasceu em 4 s");
        assert_eq!(
            trava_estado(&execucao.gate()).chamadas_em_voo(),
            0,
            "uma chamada com turno reservou a chave: a guarda está cobrindo o motor"
        );

        // A cópia igual, também com turno, entra no mesmo laço. A prova é negativa e
        // temporizada: sem recorte ela voltaria com `erros.chamadaEmVoo` e a folha ganharia
        // uma linha `duplicada` antes de os 500 ms acabarem.
        let copia = {
            let execucao = Arc::clone(&execucao);
            let c = cancel_copia.clone();
            let args_copia = args.clone();
            tokio::spawn(async move {
                execucao
                    .ferramenta_cancelavel(
                        local::CONECTOR,
                        "executar_comando",
                        ToolEffect::Destructive,
                        args_copia,
                        Some(77),
                        &c,
                    )
                    .await
            })
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        let linhas = execucao
            .registro()
            .recentes(&crate::registro::Filtro::default())
            .expect("a folha lê");
        assert!(
            !linhas
                .iter()
                .any(|i| i.ferramenta == "executar_comando" && i.veredicto == "duplicada"),
            "a cópia com turno foi recusada pela guarda: o lote paralelo morreu. Folha: {:?}",
            linhas
        );

        // As duas voltam pelo Parar, com o token de cada uma: o laço de 600 tiques não pode
        // ficar escrevendo na pasta temporária depois do teste.
        cancel.cancel();
        cancel_copia.cancel();
        primeira
            .await
            .expect("a tarefa do turno conclui")
            .expect_err("parada devolve erro, não saída");
        copia
            .await
            .expect("a tarefa da cópia conclui")
            .expect_err("parada devolve erro, não saída");
        assert_eq!(trava_estado(&execucao.gate()).chamadas_em_voo(), 0);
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
    /// turno precisa chegar até o `cmd`. O que bate mora num `cmd` filho, então
    /// cortar só o pai direto o deixaria continuar trabalhando.
    ///
    /// A régua é a cadência do neto, não o relógio da parede. Ele acrescenta uma
    /// linha em `tique.txt` enquanto vive; o teste lê o tamanho logo depois de o corte
    /// devolver, espera um segundo e meio e exige o mesmo tamanho. Uma fixture que
    /// espera a marca tardia de um `ping -n 6` fica na mão do escalonador: com a
    /// máquina ocupada, o laço de espiada atrasa, a marca nasce antes do Parar e o
    /// vermelho minte — foi duas vezes em cinco corridas cheias, verde em separado.
    /// Medindo cadência, o atraso só troca *quando* o tamanho de referência é lido, e a
    /// frase que sobra para provar é a única que importa: depois de morto, não escreve.
    #[tokio::test]
    #[cfg(windows)]
    async fn o_parar_derruba_o_processo_do_comando() {
        use tokio_util::sync::CancellationToken;
        let (execucao, raiz, _eventos, _guarda) =
            execucao_com_eventos(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let nasceu = raiz.join("nasceu.txt");
        let tique = raiz.join("tique.txt");
        let linhas = || {
            std::fs::read_to_string(&tique)
                .map(|t| t.lines().count())
                .unwrap_or(0)
        };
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
                            "comando": "echo nasci > nasceu.txt & cmd /C \"for /L %i in (1,1,1200) do @(echo t >> tique.txt & ping -n 1 127.0.0.1 >nul)\"",
                            "tempoLimite": 30
                        }),
                        Some(42),
                        &c,
                    )
                    .await
            })
        };
        for _ in 0..80 {
            if nasceu.exists() && linhas() > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(nasceu.exists(), "o `cmd` do turno não chegou a nascer em 4 s");
        assert!(linhas() > 0, "o neto não escreveu nenhum tique: não houve árvore a cortar");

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

        // A referência é lida com o pó assentado: o último `echo` pode estar em voo no
        // instante exato em que o job cai, e um tique a mais ali não é sobrevivência — o
        // sobrevivente de verdade escreve dezenas por segundo (medido: cento e vinte e
        // seis em dois segundos e meio com o `taskkill /T` pela metade). Os 1200 tiques
        // duram dezenas de segundos, então a cadência não para sozinha dentro da janela
        // — e o teto existe para uma corrida mutante não deixar um laço escrevendo para
        // sempre na pasta temporária.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let apos_corte = linhas();
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        assert_eq!(
            linhas(),
            apos_corte,
            "o neto continuou escrevendo depois do corte: a árvore não caiu"
        );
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

    /// Um comando que o prazo derrubou deixa linha de **falha**. A ferramenta respondeu
    /// certinho — `Saida.erro` é falso e o cartão existe — mas o ato não se completou, e
    /// a folha é justamente o lugar onde alguém procura, depois, o que parou. Antes desta
    /// costura a linha dizia «feito» sobre um processo morto, porque a folha só lia
    /// `Saida.erro`.
    #[tokio::test]
    #[cfg(windows)]
    async fn o_comando_que_o_prazo_derruba_deixa_falha_na_folha() {
        let (execucao, _raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        execucao
            .ferramenta(
                local::CONECTOR,
                "executar_comando",
                ToolEffect::Mutating,
                json!({ "comando": "ping -n 30 127.0.0.1", "tempoLimite": 1 }),
            )
            .await
            .expect("o prazo é resultado da ferramenta, não recusa do portão");
        let linha = ultima(&execucao);
        assert_eq!(linha.ferramenta, "executar_comando", "{linha:?}");
        assert_eq!(linha.veredicto, "permitida", "o portão deixou passar: {linha:?}");
        assert!(!linha.ok, "comando interrompido não é ação concluída: {linha:?}");
    }

    /// O outro lado, escrito para não virar «melhoria» amanhã por engano: código diferente
    /// de zero é **resultado**. O ato se completou — o comando rodou e saiu — e a folha não
    /// tem nada a dizer de um `grep` que não achou. Confundir os dois encheria a folha de
    /// falhas falsas, que é o jeito certo de fazer ninguém ler a folha.
    #[tokio::test]
    #[cfg(windows)]
    async fn um_codigo_nao_zero_deixa_linha_de_ato_concluido() {
        let (execucao, _raiz, _guarda) =
            execucao_com(crate::permissions::AgentMode::FullAccess, cadastro(None));
        let saida = execucao
            .ferramenta(
                local::CONECTOR,
                "executar_comando",
                ToolEffect::Mutating,
                json!({ "comando": "cmd /c exit 3", "tempoLimite": 30 }),
            )
            .await
            .expect("exit 3 é resposta, não erro de chamada");
        assert!(!saida.erro, "a ferramenta não falhou: {:?}", saida.texto);
        let linha = ultima(&execucao);
        assert!(linha.ok, "código não-zero não é o ato ter falhado: {linha:?}");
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
