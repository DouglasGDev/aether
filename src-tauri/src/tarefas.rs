//! A fila de tarefas: o pedido que a pessoa manda agora e recebe depois.
//!
//! O slot do motor é um — um turno escreve no KV cache célula a célula, e dois
//! turnos sobre o mesmo motor não são dois turnos mais rápidos, é o prefixo de
//! um misturado com o do outro (`state.rs`). O chat direto recusa com o slot
//! tomado; a tarefa é a outra ponta do mesmo acordo: entra na fila e corre
//! quando o slot libera, com o turno que a pessoa digita sempre na frente —
//! quem perde a corrida pela reserva volta para a espera do próximo fim de
//! turno, não disputa o KV.
//!
//! O turno da tarefa é o mesmo corpo do chat: `lancar_turno` faz o pedido
//! entrar como entrada do usuário e a resposta sair como resposta, gravados no
//! arquivo da conversa. Uma segunda cópia do corpo seria um segundo acordo sobre
//! quando a conversa é gravada — é o mesmo motivo pelo qual a agenda usa a
//! mesma porta.
//!
//! A fila é estado de processo, não arquivo: ela sobrevive a trocas de conversa
//! (o turno corre na conversa que estiver aberta quando o slot libera, e o
//! evento `concluida` diz onde correu) e morre com o aplicativo. O que a agenda
//! guarda no disco é o que o relógio dispara; o que a pessoa mandou agora é da
//! vida da janela.

use crate::idiomas::tr;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};
use tokio::sync::Notify;

use crate::state::trava_estado;

/// Uma tarefa da fila. O id identifica a linha na faixa da interface e o
/// evento que ela emite, e nada mais: identidade de processo, não de disco.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tarefa {
    pub id: String,
    pub texto: String,
    /// Milissegundos desde 1970, a mesma unidade que a agenda usa para datas —
    /// a tela formata no idioma, não recebe texto de outro.
    pub criada_ms: u64,
}

/// O que a fila publica para a interface, pelo canal `tarefa-evento`. A
/// conversa de `iniciada` e `concluida` é onde o turno correu — pode não ser a
/// que estava aberta quando a tarefa entrou, e é do arquivo dela que a tela
/// lê o par pedido/resposta.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Evento {
    Enfileirada { id: String, texto: String, criada_ms: u64, total: usize },
    Iniciada { id: String, conversa: String, turno_id: u64 },
    Concluida { id: String, conversa: String, ok: bool, erro: String },
    Removida { id: String, total: usize },
}

/// A fila viva do aplicativo. Os vetores mudam por operação inteira atrás da
/// trava de estado puro; `chegou` é o desperte do fio que a drena.
pub struct Fila {
    pendentes: Mutex<VecDeque<Tarefa>>,
    correndo: Mutex<Option<Tarefa>>,
    contador: AtomicU64,
    chegou: Notify,
}

impl Fila {
    pub fn nova() -> Self {
        Self {
            pendentes: Mutex::new(VecDeque::new()),
            correndo: Mutex::new(None),
            contador: AtomicU64::new(0),
            chegou: Notify::new(),
        }
    }

    /// Enfileira e acorda o fio. A ordem é a de chegada: quem manda antes,
    /// corre antes.
    pub fn enviar(&self, texto: String, agora_ms: u64) -> Tarefa {
        let id = format!("t-{}", self.contador.fetch_add(1, Ordering::Relaxed) + 1);
        let tarefa = Tarefa { id, texto, criada_ms: agora_ms };
        trava_estado(&self.pendentes).push_back(tarefa.clone());
        self.chegou.notify_waiters();
        tarefa
    }

    pub fn pendentes(&self) -> Vec<Tarefa> {
        trava_estado(&self.pendentes).iter().cloned().collect()
    }

    pub fn correndo(&self) -> Option<Tarefa> {
        trava_estado(&self.correndo).clone()
    }

    /// Tira da fila a tarefa com este id. `false` é "não está mais aqui":
    /// correu, foi removida antes ou o id é de outra vida do processo — a
    /// recusa na tela é o motivo real, não um cancelamento fingido.
    pub fn remover(&self, id: &str) -> bool {
        let mut pendentes = trava_estado(&self.pendentes);
        let antes = pendentes.len();
        pendentes.retain(|tarefa| tarefa.id != id);
        pendentes.len() != antes
    }

    /// Espera a fila ter trabalho. Habilita o aviso antes de olhar, pelo mesmo
    /// padrão do `wait_stopped` do runtime: um `enviar` corrido entre o olhar e
    /// o `await` não perde o desperte.
    pub async fn esperar_trabalho(&self) {
        loop {
            let aviso = self.chegou.notified();
            tokio::pin!(aviso);
            aviso.as_mut().enable();
            if !trava_estado(&self.pendentes).is_empty() {
                return;
            }
            aviso.await;
        }
    }

    /// A próxima da fila, com a marca de correndo. Entre o `pop` e a marca a
    /// tarefa não está em lugar nenhum que a tela veja — é o instante mínimo, e
    /// o evento `iniciada` chega logo depois.
    fn pegar_proxima(&self) -> Option<Tarefa> {
        let proxima = trava_estado(&self.pendentes).pop_front()?;
        *trava_estado(&self.correndo) = Some(proxima.clone());
        Some(proxima)
    }

    fn concluir_corrente(&self) {
        *trava_estado(&self.correndo) = None;
    }
}

/// Instala o fio da fila: um para o aplicativo inteiro, chamado uma vez na
/// abertura. Cada ciclo espera ter tarefa, disputa a reserva com quem digita e
/// corre o turno pela mesma porta do `chat_send` — inclusive a gravação da
/// conversa, que é do `lancar_turno`.
pub fn instalar(app: &tauri::AppHandle) {
    let state = app.state::<crate::state::AppState>();
    let fila = Arc::clone(&state.tarefas);
    let ai = Arc::clone(&state.ai);
    let manager = Arc::clone(&state.manager);
    let memoria = Arc::clone(&state.memoria);
    let pastas = Arc::clone(&state.pastas);
    let conversas = Arc::clone(&state.conversas);
    let derrame = state.derrame_path.clone();
    let compactacoes = state.compactacoes_path.clone();
    let (ponte, opencode) = (Arc::clone(&state.ponte), Arc::clone(&state.opencode));
    drop(state);
    let eventos = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            fila.esperar_trabalho().await;
            let reserva = loop {
                if let Some(reserva) = ai.reservar_dono() {
                    break reserva;
                }
                ai.wait_free().await;
            };
            let Some(tarefa) = fila.pegar_proxima() else {
                drop(reserva);
                continue;
            };
            // A conversa é a que estiver aberta quando o slot libera — é dela
            // que o buffer vivo tem de ser, e o `lancar_turno` grava o par no
            // arquivo dela. Um turno de agente deslocou o buffer para a conversa
            // do agente: restaurar antes de escrever, senão a tarefa da pessoa
            // entra no arquivo do agente. A recusa é a falha da tarefa: a tela vê
            // o motivo no evento.
            let (ok, erro, conversa) = match conversas
                .garantir()
                .and_then(|id| ai.assumir_conversa(&conversas, &id).map(|()| id))
            {
                Ok(id) => {
                    let _ = eventos.emit(
                        "tarefa-evento",
                        &Evento::Iniciada {
                            id: tarefa.id.clone(),
                            conversa: id.clone(),
                            turno_id: reserva.id(),
                        },
                    );
                    let handle = crate::commands::lancar_turno(
                        eventos.clone(),
                        Arc::clone(&ai),
                        Arc::clone(&manager),
                        Arc::clone(&memoria),
                        Arc::clone(&pastas),
                        Arc::clone(&conversas),
                        derrame.clone(),
                        compactacoes.clone(),
                        Arc::clone(&ponte),
                        Arc::clone(&opencode),
                        id.clone(),
                        tarefa.texto.clone(),
                        None,
                        reserva,
                    );
                    match handle.await {
                        Ok(Ok(_)) => (true, String::new(), id),
                        Ok(Err(erro)) => (false, erro, id),
                        Err(erro) => (
                            false,
                            tr(
                                "erros.turnoNaoTerminou",
                                &[("detalhe", &erro.to_string())],
                            ),
                            id,
                        ),
                    }
                }
                Err(erro) => (false, erro.to_string(), String::new()),
            };
            let _ = eventos.emit(
                "tarefa-evento",
                &Evento::Concluida { id: tarefa.id, conversa, ok, erro },
            );
            fila.concluir_corrente();
        }
    });
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_fila_corre_na_ordem_de_chegada() {
        let fila = Fila::nova();
        let primeira = fila.enviar("primeiro".to_string(), 1_000);
        let segunda = fila.enviar("segundo".to_string(), 2_000);
        assert_eq!(primeira.id, "t-1");
        assert_eq!(segunda.id, "t-2");
        assert_eq!(primeira.criada_ms, 1_000);
        assert_eq!(fila.pendentes().len(), 2);
        let corrente = fila.pegar_proxima().expect("a primeira saiu");
        assert_eq!(corrente.texto, "primeiro");
        assert_eq!(
            fila.correndo().map(|t| t.texto),
            Some("primeiro".to_string()),
            "a marca de correndo acompanha o pop"
        );
        assert_eq!(fila.pendentes().len(), 1);
        fila.concluir_corrente();
        assert_eq!(fila.correndo(), None);
        let outra = fila.pegar_proxima().expect("a segunda saiu");
        assert_eq!(outra.texto, "segundo");
        fila.concluir_corrente();
        assert_eq!(fila.pegar_proxima(), None);
        assert_eq!(fila.correndo(), None, "sem próxima, ninguém vira corrente");
    }

    #[test]
    fn remover_tira_so_a_tarefa_pedida() {
        let fila = Fila::nova();
        fila.enviar("a".to_string(), 0);
        let b = fila.enviar("b".to_string(), 0);
        fila.enviar("c".to_string(), 0);
        assert!(fila.remover(&b.id), "a tarefa na fila sai");
        assert!(!fila.remover(&b.id), "a segunda remoção é recusa, não sucesso");
        let restantes: Vec<String> =
            fila.pendentes().into_iter().map(|t| t.texto).collect();
        assert_eq!(restantes, vec!["a".to_string(), "c".to_string()]);
    }

    #[test]
    fn o_id_nao_se_repete_nem_depois_de_remover() {
        let fila = Fila::nova();
        let a = fila.enviar("a".to_string(), 0);
        assert!(fila.remover(&a.id));
        let b = fila.enviar("b".to_string(), 0);
        assert_ne!(a.id, b.id, "o contador é monótono: um id removido não volta");
    }

    /// A espera de trabalho é o mesmo padrão do `wait_stopped`: habilita antes
    /// de olhar. A fila vazia é pendente; a chegada depois do `enable` acorda.
    #[tokio::test]
    async fn a_espera_de_trabalho_nao_perde_a_chegada() {
        let fila = Arc::new(Fila::nova());
        let mut espera = Box::pin(fila.esperar_trabalho());
        assert!(
            futures_util::poll!(espera.as_mut()).is_pending(),
            "a fila vazia não tem trabalho"
        );
        fila.enviar("chegou".to_string(), 0);
        assert!(
            futures_util::poll!(espera.as_mut()).is_ready(),
            "a chegada depois do enable não acordou a espera"
        );
    }

    #[tokio::test]
    async fn a_espera_de_trabalho_devolve_na_hora_com_a_fila_cheia() {
        let fila = Fila::nova();
        fila.enviar("pronto".to_string(), 0);
        tokio::time::timeout(Duration::from_millis(100), fila.esperar_trabalho())
            .await
            .expect("a fila cheia não deixou o fio esperando");
    }
}
