//! Os agentes de fundo: vários trabalhando, um motor só.
//!
//! O slot do motor é um — dois turnos decodificando juntos não são dois agentes
//! mais rápidos, são os tokens de um misturados com os do outro (`state.rs`).
//! Múltiplos agentes aqui, então, não são decodificação paralela: são voltas
//! entrelaçadas. Cada agente é uma conversa com um objetivo, um estado de vida e
//! uma fila própria de ordens; o agendador corre UMA volta de um agente por vez,
//! e entre as voltas de um entram as voltas dos outros, o chat digitado e a fila
//! de tarefas — quem digita sempre na frente, porque a reserva é disputada e o
//! turno digitado não espera.
//!
//! A autonomia mora nas ferramentas, e não num framework por cima: é o modelo da
//! conversa que chama `agente_criar` para abrir um trabalho de fundo, e é o
//! agendador que, quando o agente conclui, leva o resultado de volta à conversa
//! que o criou e lança lá o turno de decisão. LangChain é Python e o Aether é
//! dono de todo runtime; rig.rs fala com APIs remotas e não conhece o KV de uma
//! placa só. O que se aproveita deles — agente com ciclo de vida e um
//! orquestrador que decide — é o que este módulo faz com as peças que já valem:
//! `lancar_turno`, a reserva, o arquivo de conversa e o gate.
//!
//! O entrelaçamento tem preço medido: a cada troca de conversa o KV é esquecido e
//! o pré-fil é pago de novo (meio de conversa não reusa). Voltas seguidas do
//! MESMO agente não pagam — o marcador de `deslocado` diz que o buffer ainda é
//! dele, e o prefixo inteiro fica na placa. É por isso que o agendador roda as
//! voltas de um agente atrás das ordens dos outros, mas nunca troca o buffer à
//! toa.

use crate::idiomas::tr;
use crate::local::vista::{AgenteCartao, Vista};
use crate::local::{Ferramenta, Saida, campo, ferramenta as declaracao, objeto, obrigatorio};
use crate::permissions::ToolEffect;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::conversas::Conversas;
use crate::state::{AiRuntime, trava_estado};

/// Quantos agentes podem estar vivos (na fila ou correndo) ao mesmo tempo. Não é
/// um teto de desempenho: é o limite do que uma pessoa consegue acompanhar na
/// tela e do que cabe na janela de um turno de orquestração.
pub const MAX_VIVOS: usize = 8;

/// Voltas que um agente ganha desde a última ordem do dono sem chamar
/// `agente_concluir`. O número é medido nesta máquina, no modelo fixo de
/// `geracao.json`: dos agentes que concluíram, nenhum passou de DUAS voltas, e o
/// que ficou pedindo ferramenta atrás de ferramenta foi cortado na mão da pessoa
/// na quinta. Quatro dá folga de duas voltas sobre o melhor caso observado e
/// ainda corta o laço antes de ele comer o motor da máquina inteira. Uma ordem
/// nova do pai reabre a contagem: quem manda é o dono, e trabalho dirigido pelo
/// dono não é giro à toa.
pub const VOLTAS_SEM_CONCLUIR: u32 = 4;

/// Voltas da vida inteira do agente, somadas as de cada ordem. É o teto absoluto:
/// um pai que reabre o filho sem parar também não pode tomar o motor para sempre.
pub const TETO_DE_VOLTAS: u32 = 30;

/// O nome do canal de eventos da tela.
pub const CANAL: &str = "agente-evento";

/// O estado de vida de um agente. A tela mostra a palavra traduzida; o arquivo,
/// a máquina.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    Fila,
    Correndo,
    Pausado,
    Interrompido,
    Concluido,
    Parado,
    Erro,
}

impl Estado {
    pub fn em_palavra(&self) -> &'static str {
        match self {
            Estado::Fila => "fila",
            Estado::Correndo => "correndo",
            Estado::Pausado => "pausado",
            Estado::Interrompido => "interrompido",
            Estado::Concluido => "concluido",
            Estado::Parado => "parado",
            Estado::Erro => "erro",
        }
    }
}

/// Um agente do registro. A conversa é dele, e o que a tela abre é a conversa:
/// o trabalho do agente não é um log privado, é uma conversa como qualquer outra.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Agente {
    id: String,
    nome: String,
    objetivo: String,
    /// A conversa que criou o agente, e a quem o resultado volta. `None` é agente
    /// nascido de um turno sem conversa (agenda com recusa, teste): trabalha e
    /// ninguém é avisado — o resultado continua no arquivo dele.
    pai: Option<String>,
    conversa: String,
    estado: Estado,
    resultado: Option<String>,
    erro: Option<String>,
    voltas: u32,
    /// Voltas desde a última ordem do dono — o que o corte de falta de conclusão
    /// olha. `voltas` é a vida inteira e é o número da tela; os dois seriam o
    /// mesmo se uma ordem nova não reabrisse o orçamento, e reabre.
    sem_concluir: u32,
    #[serde(skip)]
    turno: Option<u64>,
    ordens: VecDeque<String>,
    ultima_volta_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Persistencia {
    versao: u32,
    contador: u64,
    agentes: Vec<Agente>,
}

impl Default for Persistencia {
    fn default() -> Self {
        Self { versao: 1, contador: 0, agentes: Vec::new() }
    }
}

impl Agente {
    fn ficha(&self) -> AgenteCartao {
        AgenteCartao {
            id: self.id.clone(),
            nome: self.nome.clone(),
            objetivo: self.objetivo.clone(),
            pai: self.pai.clone(),
            conversa: self.conversa.clone(),
            estado: self.estado.em_palavra().to_string(),
            resultado: self.resultado.clone(),
            erro: self.erro.clone(),
            voltas: self.voltas,
            ordens: self.ordens.len(),
        }
    }
}

/// O que sair de um `parar`: a ficha já escrita com o motivo, o turno que estava
/// na mão do motor (se havia) e o motivo, para quem publica o evento não
/// recomputar a frase em outro lugar.
pub struct Parou {
    pub ficha: AgenteCartao,
    pub turno: Option<u64>,
    pub motivo: String,
}

/// O que o agendador decidiu depois de uma volta. `Parado` traz o motivo dito e se
/// foi o dono que parou — teto e cancelamento são fatos diferentes para quem olha
/// a tela, e só o corte do aplicativo leva notícia à conversa que criou o agente:
/// quem clicou `Parar` já sabe que clicou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desfecho {
    Continua,
    Concluido,
    Pausado,
    Parado { motivo: String, do_dono: bool },
    Erro,
}

/// O que a fila publica para a interface, pelo canal `agente-evento`. A conversa
/// de `volta` é a do agente: é do arquivo dela que a tela relê o trabalho.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Evento {
    Criada {
        id: String,
        nome: String,
        objetivo: String,
        pai: Option<String>,
        conversa: String,
    },
    Ordem {
        id: String,
    },
    Volta {
        id: String,
        conversa: String,
        turno_id: u64,
        ok: bool,
        erro: String,
    },
    Concluida {
        id: String,
        pai: Option<String>,
        resultado: String,
    },
    Parada {
        id: String,
        motivo: String,
    },
    Pausada {
        id: String,
    },
    Retomada {
        id: String,
    },
    FalhaPersistencia {
        erro: String,
    },
    /// A conversa que criou um agente terminou o turno de decisão: a janela que
    /// estiver nela relê, porque o turno não foi pedido por ela.
    Aviso {
        conversa: String,
    },
}

/// O registro vivo dos agentes do aplicativo. O vetor muda inteiro atrás da trava
/// de estado puro; `pronto` é o desperte do fio que o drena.
pub struct Registro {
    agentes: std::sync::Mutex<Vec<Agente>>,
    contador: AtomicU64,
    pronto: Notify,
    caminho: std::sync::Mutex<Option<PathBuf>>,
}

impl Registro {
    pub fn novo() -> Self {
        Self {
            agentes: std::sync::Mutex::new(Vec::new()),
            contador: AtomicU64::new(0),
            pronto: Notify::new(),
            caminho: std::sync::Mutex::new(None),
        }
    }

    /// Restaura o registro local antes de iniciar o agendador. Uma volta que
    /// estava ativa não é repetida automaticamente: pode ter feito efeitos
    /// externos antes de o aplicativo fechar.
    pub fn carregar(&self, caminho: PathBuf) -> Result<()> {
        let texto = match std::fs::read_to_string(&caminho) {
            Ok(texto) => Some(texto),
            Err(erro) if erro.kind() == std::io::ErrorKind::NotFound => None,
            Err(erro) => {
                return Err(erro).with_context(|| {
                    tr(
                        "erros.agentesFalhaCarregar",
                        &[("caminho", &caminho.display().to_string())],
                    )
                });
            }
        };
        let mut persistencia = match texto {
            Some(texto) => serde_json::from_str::<Persistencia>(&texto).with_context(|| {
                tr(
                    "erros.agentesFalhaCarregar",
                    &[("caminho", &caminho.display().to_string())],
                )
            })?,
            None => Persistencia::default(),
        };
        if persistencia.versao != 1 {
            bail!(tr("erros.agentesVersaoIncompativel", &[]));
        }

        let mut recuperados = false;
        for agente in &mut persistencia.agentes {
            agente.turno = None;
            if agente.estado == Estado::Correndo {
                agente.estado = Estado::Interrompido;
                agente.erro = Some(tr("agentes.motivoInterrompido", &[]));
                recuperados = true;
            }
        }
        let maior_id = persistencia
            .agentes
            .iter()
            .filter_map(|agente| agente.id.strip_prefix("a-")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        persistencia.contador = persistencia.contador.max(maior_id);
        if recuperados {
            Self::salvar_em(&caminho, &persistencia)?;
        }

        *trava_estado(&self.agentes) = persistencia.agentes;
        self.contador.store(persistencia.contador, Ordering::Relaxed);
        *trava_estado(&self.caminho) = Some(caminho);
        Ok(())
    }

    fn salvar_em(caminho: &Path, persistencia: &Persistencia) -> Result<()> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow::anyhow!(tr(
                    "erros.falhaCriarPasta",
                    &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())],
                ))
            })?;
        }
        let temporario = caminho.with_extension("json.tmp");
        let texto = serde_json::to_string_pretty(persistencia)
            .context(tr("erros.falhaSalvarConfig", &[]))?;
        std::fs::write(&temporario, texto).with_context(|| {
            tr(
                "erros.falhaEscreverConfig",
                &[("caminho", &temporario.display().to_string())],
            )
        })?;
        std::fs::rename(&temporario, caminho).with_context(|| {
            tr(
                "erros.falhaSubstituirConfig",
                &[("caminho", &caminho.display().to_string())],
            )
        })?;
        Ok(())
    }

    fn persistir(&self, agentes: &[Agente]) -> Result<()> {
        let caminho = trava_estado(&self.caminho).clone();
        let Some(caminho) = caminho else { return Ok(()) };
        Self::salvar_em(
            &caminho,
            &Persistencia {
                versao: 1,
                contador: self.contador.load(Ordering::Relaxed),
                agentes: agentes.to_vec(),
            },
        )
    }

    fn alterar<T>(&self, mudar: impl FnOnce(&mut Vec<Agente>) -> Result<T>) -> Result<T> {
        let mut atuais = trava_estado(&self.agentes);
        let mut proximos = atuais.clone();
        let resultado = mudar(&mut proximos)?;
        self.persistir(&proximos)?;
        *atuais = proximos;
        Ok(resultado)
    }

    fn interromper_em_memoria(&self, id: &str, motivo: &str) {
        let mut agentes = trava_estado(&self.agentes);
        if let Some(agente) = agentes.iter_mut().find(|agente| agente.id == id) {
            agente.estado = Estado::Interrompido;
            agente.turno = None;
            agente.erro = Some(motivo.to_string());
        }
    }

    /// Abre um agente com conversa própria. A conversa não vira a ativa — a
    /// janela da pessoa continua onde ela deixou.
    pub fn criar(
        &self,
        conversas: &Conversas,
        nome: &str,
        objetivo: &str,
        pai: Option<String>,
    ) -> Result<AgenteCartao> {
        let nome = nome.trim();
        if nome.is_empty() {
            bail!(tr("erros.argumentoFaltando", &[("nome", "nome")]));
        }
        let objetivo = objetivo.trim();
        if objetivo.is_empty() {
            bail!(tr("erros.argumentoFaltando", &[("nome", "objetivo")]));
        }
        let cartao = self.alterar(|agentes| {
            let vivos = agentes
                .iter()
                .filter(|a| matches!(a.estado, Estado::Fila | Estado::Correndo))
                .count();
            if vivos >= MAX_VIVOS {
                let teto = MAX_VIVOS.to_string();
                bail!(tr("erros.agenteLotado", &[("maximo", &teto)]));
            }
            let ficha = conversas.criar_sem_ativar()?;
            let id = format!("a-{}", self.contador.fetch_add(1, Ordering::Relaxed) + 1);
            let agente = Agente {
                id,
                nome: nome.to_string(),
                objetivo: objetivo.to_string(),
                pai: pai.clone(),
                conversa: ficha.id,
                estado: Estado::Fila,
                resultado: None,
                erro: None,
                voltas: 0,
                sem_concluir: 0,
                turno: None,
                ordens: VecDeque::new(),
                ultima_volta_ms: 0,
            };
            let cartao = agente.ficha();
            agentes.push(agente);
            Ok(cartao)
        })?;
        self.pronto.notify_waiters();
        Ok(cartao)
    }

    pub fn listar(&self) -> Vec<AgenteCartao> {
        trava_estado(&self.agentes).iter().map(|a| a.ficha()).collect()
    }

    pub fn ficha_do(&self, id: &str) -> Option<AgenteCartao> {
        trava_estado(&self.agentes)
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.ficha())
    }

    pub fn ha_correndo(&self) -> bool {
        trava_estado(&self.agentes)
            .iter()
            .any(|a| a.estado == Estado::Correndo)
    }

    /// O objetivo gravado na conversa de um agente. É o que entra como bloco de
    /// sistema em toda volta dele — e não como mensagem: uma dobra de janela pode
    /// engolir a primeira volta, e o bloco nunca sai do prompt.
    pub fn objetivo_da(&self, conversa: &str) -> Option<String> {
        trava_estado(&self.agentes)
            .iter()
            .find(|a| a.conversa == conversa)
            .map(|a| a.objetivo.clone())
    }

    pub fn e_de_agente(&self, conversa: &str) -> bool {
        trava_estado(&self.agentes)
            .iter()
            .any(|a| a.conversa == conversa)
    }

    /// Manda uma ordem a um agente. Concluído ou em erro volta à fila: a ordem é
    /// o dono dizendo que o trabalho não acabou. Parado não volta — parar é
    /// definitivo, e reabrir um parado seria o app desdizendo o clique.
    pub fn mandar(&self, id: &str, ordem: &str) -> Result<AgenteCartao> {
        let ordem = ordem.trim();
        if ordem.is_empty() {
            bail!(tr("erros.argumentoFaltando", &[("nome", "mensagem")]));
        }
        let cartao = self.alterar(|agentes| {
            let Some(posicao) = agentes.iter().position(|a| a.id == id) else {
                let desconhecido = id.to_string();
                bail!(tr("erros.agenteIdDesconhecido", &[("id", &desconhecido)]));
            };
            match agentes[posicao].estado {
                Estado::Parado => {
                    let nome = agentes[posicao].nome.clone();
                    bail!(tr("erros.agenteParadoNaoRecebe", &[("nome", &nome)]));
                }
                Estado::Concluido | Estado::Erro => {
                    let vivos = agentes
                        .iter()
                        .filter(|a| matches!(a.estado, Estado::Fila | Estado::Correndo))
                        .count();
                    if vivos >= MAX_VIVOS {
                        let teto = MAX_VIVOS.to_string();
                        bail!(tr("erros.agenteLotado", &[("maximo", &teto)]));
                    }
                    agentes[posicao].estado = Estado::Fila;
                    agentes[posicao].erro = None;
                }
                _ => {}
            }
            let agente = &mut agentes[posicao];
            agente.ordens.push_back(ordem.to_string());
            agente.sem_concluir = 0;
            Ok(agente.ficha())
        })?;
        self.pronto.notify_waiters();
        Ok(cartao)
    }

    /// Para um agente. Devolve a ficha, o turno a cancelar — `Some` é "estava
    /// correndo", e é o chamador que conhece o motor e o gerente de aprovação — e
    /// o motivo escrito na ficha. Quem está na fila só sai da fila, e as duas
    /// saídas são fatos diferentes na tela: parado no meio de uma volta não é a
    /// mesma frase que parado antes de começar.
    pub fn parar(&self, id: &str) -> Result<Parou> {
        self.alterar(|agentes| {
            let Some(posicao) = agentes.iter().position(|a| a.id == id) else {
                let desconhecido = id.to_string();
                bail!(tr("erros.agenteIdDesconhecido", &[("id", &desconhecido)]));
            };
            let (turno, motivo) = match agentes[posicao].estado {
                Estado::Correndo => (
                    agentes[posicao].turno,
                    tr("agentes.motivoCancelado", &[]),
                ),
                Estado::Fila | Estado::Pausado | Estado::Interrompido => {
                    (None, tr("agentes.motivoPedida", &[]))
                }
                Estado::Concluido => {
                    let nome = agentes[posicao].nome.clone();
                    bail!(tr("erros.agenteJaConcluido", &[("nome", &nome)]));
                }
                Estado::Erro => {
                    let nome = agentes[posicao].nome.clone();
                    bail!(tr("erros.agenteEmErro", &[("nome", &nome)]));
                }
                Estado::Parado => {
                    let nome = agentes[posicao].nome.clone();
                    bail!(tr("erros.agenteJaParado", &[("nome", &nome)]));
                }
            };
            let agente = &mut agentes[posicao];
            agente.estado = Estado::Parado;
            agente.turno = None;
            agente.erro = Some(motivo.clone());
            Ok(Parou { ficha: agente.ficha(), turno, motivo })
        })
    }

    pub fn pausar(&self, id: &str) -> Result<(AgenteCartao, Option<u64>)> {
        self.alterar(|agentes| {
            let Some(posicao) = agentes.iter().position(|a| a.id == id) else {
                let desconhecido = id.to_string();
                bail!(tr("erros.agenteIdDesconhecido", &[("id", &desconhecido)]));
            };
            let turno = match agentes[posicao].estado {
                Estado::Fila => None,
                Estado::Correndo => agentes[posicao].turno,
                _ => {
                    let nome = agentes[posicao].nome.clone();
                    bail!(tr("erros.agenteNaoPodePausar", &[("nome", &nome)]));
                }
            };
            let agente = &mut agentes[posicao];
            agente.estado = Estado::Pausado;
            agente.turno = None;
            Ok((agente.ficha(), turno))
        })
    }

    pub fn retomar(&self, id: &str) -> Result<AgenteCartao> {
        let ficha = self.alterar(|agentes| {
            let Some(posicao) = agentes.iter().position(|a| a.id == id) else {
                let desconhecido = id.to_string();
                bail!(tr("erros.agenteIdDesconhecido", &[("id", &desconhecido)]));
            };
            if !matches!(
                agentes[posicao].estado,
                Estado::Pausado | Estado::Interrompido
            ) {
                let nome = agentes[posicao].nome.clone();
                bail!(tr("erros.agenteNaoPodeRetomar", &[("nome", &nome)]));
            }
            let vivos = agentes
                .iter()
                .filter(|a| matches!(a.estado, Estado::Fila | Estado::Correndo))
                .count();
            if vivos >= MAX_VIVOS {
                let teto = MAX_VIVOS.to_string();
                bail!(tr("erros.agenteLotado", &[("maximo", &teto)]));
            }
            let agente = &mut agentes[posicao];
            agente.estado = Estado::Fila;
            agente.erro = None;
            Ok(agente.ficha())
        })?;
        self.pronto.notify_waiters();
        Ok(ficha)
    }

    /// Esquece o registro de um agente. A conversa dele fica: é arquivo do dono,
    /// e apagar conversa é decisão na lista de conversas, não aqui.
    pub fn remover(&self, id: &str) -> Result<()> {
        self.alterar(|agentes| {
            let Some(pos) = agentes.iter().position(|a| a.id == id) else {
                let desconhecido = id.to_string();
                bail!(tr("erros.agenteIdDesconhecido", &[("id", &desconhecido)]));
            };
            if agentes[pos].estado == Estado::Correndo {
                bail!(tr("erros.agenteCorrendoNaoRemove", &[]));
            }
            agentes.remove(pos);
            Ok(())
        })
    }

    /// Fecha o agente que está correndo, com o resultado que ele escreveu. Sem
    /// agente correndo não há o que concluir: é a mesma razão que faz a chamada
    /// vir sem id — um segundo acordo sobre qual agente conclui seria uma segunda
    /// fila para o motor.
    pub fn concluir_corrente(&self, resultado: &str) -> Result<AgenteCartao> {
        let concluido = self.alterar(|agentes| {
            let Some(agente) = agentes.iter_mut().find(|a| a.estado == Estado::Correndo) else {
                bail!(tr("erros.agenteNenhumCorrendo", &[]));
            };
            agente.estado = Estado::Concluido;
            agente.resultado = Some(resultado.trim().to_string());
            Ok(agente.ficha())
        });
        match concluido {
            Ok(ficha) => Ok(ficha),
            Err(erro) => {
                let id = trava_estado(&self.agentes)
                    .iter()
                    .find(|agente| agente.estado == Estado::Correndo)
                    .map(|agente| agente.id.clone());
                if let Some(id) = id {
                    self.interromper_em_memoria(&id, &format!("{erro:#}"));
                }
                Err(erro)
            }
        }
    }

    /// Espera haver trabalho. Habilita o aviso antes de olhar, o padrão de
    /// `wait_stopped` do runtime: um `criar` ou `mandar` corrido entre o olhar e
    /// o `await` não perde o desperte.
    pub async fn esperar_pronto(&self) {
        loop {
            let aviso = self.pronto.notified();
            tokio::pin!(aviso);
            aviso.as_mut().enable();
            if self
                .agentes
                .lock()
                .unwrap_or_else(|envenenado| envenenado.into_inner())
                .iter()
                .any(|a| a.estado == Estado::Fila)
            {
                return;
            }
            aviso.await;
        }
    }

    /// A próxima volta do agente mais parado da fila, com o texto do turno.
    /// Roda atrás do agente com a volta mais antiga, e não do que chegou primeiro:
    /// um agente que nunca conclui não pode tomar o motor dos outros.
    ///
    /// Marca correndo e anota o turno na mesma trava: entre a escolha e a marca,
    /// um `parar` da tela veria o agente ainda na fila e o desfecho da volta
    /// perderia o cancelamento.
    pub fn marcar_correndo_proximo(
        &self,
        turno_id: u64,
        agora_ms: u64,
    ) -> Result<Option<(AgenteCartao, String)>> {
        self.alterar(|agentes| {
            let Some(melhor) = agentes
                .iter_mut()
                .filter(|a| a.estado == Estado::Fila)
                .min_by_key(|a| a.ultima_volta_ms)
            else {
                return Ok(None);
            };
            melhor.estado = Estado::Correndo;
            melhor.turno = Some(turno_id);
            melhor.erro = None;
            melhor.voltas += 1;
            melhor.sem_concluir += 1;
            melhor.ultima_volta_ms = agora_ms;
            let texto = match melhor.ordens.pop_front() {
                Some(ordem) => ordem,
                None if melhor.voltas == 1 => melhor.objetivo.clone(),
                None => tr("agentes.continuar", &[]),
            };
            Ok(Some((melhor.ficha(), texto)))
        })
    }

    /// O que fazer com o agente depois de uma volta. O estado manda: se a
    /// ferramenta concluiu ou a tela parou durante o turno, a volta só confirmou.
    pub fn apos_volta(&self, id: &str, ok: bool, erro: &str) -> Result<Desfecho> {
        let resultado = self.alterar(|agentes| {
            let Some(agente) = agentes.iter_mut().find(|a| a.id == id) else {
                return Ok(Desfecho::Continua);
            };
            agente.turno = None;
            let desfecho = match agente.estado {
                Estado::Concluido => Desfecho::Concluido,
                Estado::Pausado => Desfecho::Pausado,
                Estado::Interrompido => Desfecho::Continua,
                Estado::Parado => Desfecho::Parado {
                    motivo: tr("agentes.motivoCancelado", &[]),
                    do_dono: true,
                },
                Estado::Correndo => {
                    if !ok {
                        agente.estado = Estado::Erro;
                        agente.erro = Some(erro.to_string());
                        return Ok(Desfecho::Erro);
                    }
                    if !agente.ordens.is_empty() {
                        agente.estado = Estado::Fila;
                        return Ok(Desfecho::Continua);
                    }
                    if agente.sem_concluir >= VOLTAS_SEM_CONCLUIR {
                        let voltas = agente.sem_concluir.to_string();
                        let motivo = tr("agentes.motivoSemConclusao", &[("voltas", &voltas)]);
                        agente.estado = Estado::Parado;
                        agente.erro = Some(motivo.clone());
                        return Ok(Desfecho::Parado { motivo, do_dono: false });
                    }
                    if agente.voltas >= TETO_DE_VOLTAS {
                        let motivo = tr("agentes.motivoTeto", &[]);
                        agente.estado = Estado::Parado;
                        agente.erro = Some(motivo.clone());
                        return Ok(Desfecho::Parado { motivo, do_dono: false });
                    }
                    agente.estado = Estado::Fila;
                    Desfecho::Continua
                }
                _ => Desfecho::Continua,
            };
            Ok(desfecho)
        });
        match resultado {
            Ok(desfecho) => Ok(desfecho),
            Err(erro) => {
                self.interromper_em_memoria(id, &format!("{erro:#}"));
                Err(erro)
            }
        }
    }
}

/// O registro do aplicativo. Global como a raiz da agenda: é a única maneira de a
/// porta síncrona das ferramentas locais (`local::executar`) chegar aos agentes
/// sem um estado paralelo que a tela e o motor veriam diferente.
static BANDO: OnceLock<Registro> = OnceLock::new();

fn bando() -> &'static Registro {
    BANDO.get_or_init(Registro::novo)
}

/// A casa das conversas, para as ferramentas abrirem a conversa de um agente.
static CONVERSAS: OnceLock<Arc<Conversas>> = OnceLock::new();

/// A janela que escuta, para o registro publicar onde está correndo o quê.
static EVENTOS: OnceLock<AppHandle> = OnceLock::new();

fn notificar(evento: &Evento) {
    if let Some(app) = EVENTOS.get() {
        let _ = app.emit(CANAL, evento);
    }
}

/// O bloco de sistema do agente, no turno dele. Curto e na língua do arquivo,
/// pela razão medida do prompt global: um bloco longo desvia o modelo pequeno da
/// instrução que importa.
///
/// Ele é derivado e não gravado: a dona do objetivo é a ficha, e um bloco copiado
/// para dentro do histórico seria uma segunda cópia do pedido capaz de divergir da
/// primeira quando o dono manda outra coisa.
pub fn bloco_do(registro: &Registro, conversa: &str) -> Option<String> {
    let objetivo = registro.objetivo_da(conversa)?;
    Some(tr("conversa.objetivoAgente", &[("objetivo", &objetivo)]))
}

/// A conversa pertence a um agente do registro do aplicativo? É o que diz ao turno
/// se ele orquestra ou trabalha.
pub fn e_da_conversa(conversa: &str) -> bool {
    bando().e_de_agente(conversa)
}

/// O bloco, pelo registro do aplicativo.
///
/// A conversa de uma sessão de canal não é de agente nenhum — a sessão tem a sua
/// própria conversa, criada quando a primeira mensagem daquela chave chega —, então
/// o ramo do registro devolve `None` e a palavra passa para os canais, que compõem
/// o bloco com o objetivo do agente ligado ao canal, a ordem do canal e a instrução
/// que a pessoa passou para esta sessão. As duas metades são derivadas da ficha
/// pela mesma razão dita em [`bloco_do`]: nada aqui é copiado para o histórico.
pub fn bloco_da_conversa(conversa: &str) -> Option<String> {
    bloco_do(bando(), conversa).or_else(|| crate::canais::bloco_da_conversa(conversa))
}

/// O objetivo de um agente pelo **id** dele. A ficha é chaveada por conversa, e um
/// canal tem uma conversa por sessão: o id é a chave que serve para as duas, e é o
/// que a porta de um canal lê para saber o que o agente ligado a ele cumpre.
pub fn objetivo_do(agente: &str) -> Option<String> {
    bando().ficha_do(agente).map(|ficha| ficha.objetivo)
}

/// A conversa que criou agentes é a conversa ativa da vez: todo turno que pode
/// orquestrar corre nela (o digitado, o da fila, o da agenda). O turno de um
/// agente não orquestra — ele não está na conversa ativa — e a recusa abaixo
/// fecha a porta para o agente que alucinar o nome da ferramenta.
fn conversa_pai() -> Option<String> {
    CONVERSAS.get().and_then(|c| c.estado().ativa)
}

/// ─── As ferramentas ───────────────────────────────────────────────────────────
///
/// Cinco para quem orquestra, uma para quem trabalha. As cinco de orquestração
/// somem do catálogo quando o turno é de agente: ele não abre agente, não fecha
/// agente e não se manda ordem a si mesmo — o que ele faz é trabalhar e concluir.

const ORQUESTRADOR: [&str; 5] = [
    "agente_criar",
    "agente_listar",
    "agente_resultado",
    "agente_mandar",
    "agente_parar",
];

/// A ferramenta qualificada pertence ao conjunto de orquestração? A checagem é no
/// nome completo (`computador__agente_criar`) porque é assim que o laço vê a
/// ferramenta, e um servidor de terceiros com nome igual não passa por aqui.
pub fn ferramenta_de_orquestrador(qualificada: &str) -> bool {
    let prefixo = format!("{}__", crate::local::CONECTOR);
    let Some(nome) = qualificada.strip_prefix(&prefixo) else {
        return false;
    };
    ORQUESTRADOR.contains(&nome)
}

pub fn ferramentas() -> Vec<Ferramenta> {
    vec![
        declaracao(
            "agente_criar",
            "agenteCriar",
            ToolEffect::Mutating,
            objeto(
                serde_json::json!({
                    "nome": campo("string", "nomeAgente"),
                    "objetivo": campo("string", "objetivoAgente"),
                }),
                &["nome", "objetivo"],
            ),
        ),
        declaracao(
            "agente_listar",
            "agenteListar",
            ToolEffect::ReadOnly,
            objeto(serde_json::json!({}), &[]),
        ),
        declaracao(
            "agente_resultado",
            "agenteResultado",
            ToolEffect::ReadOnly,
            objeto(
                serde_json::json!({ "id": campo("string", "idAgente") }),
                &["id"],
            ),
        ),
        declaracao(
            "agente_mandar",
            "agenteMandar",
            ToolEffect::Mutating,
            objeto(
                serde_json::json!({
                    "id": campo("string", "idAgente"),
                    "mensagem": campo("string", "mensagemAgente"),
                }),
                &["id", "mensagem"],
            ),
        ),
        declaracao(
            "agente_parar",
            "agenteParar",
            ToolEffect::Mutating,
            objeto(
                serde_json::json!({ "id": campo("string", "idAgente") }),
                &["id"],
            ),
        ),
        declaracao(
            "agente_concluir",
            "agenteConcluir",
            ToolEffect::ReadOnly,
            objeto(
                serde_json::json!({ "resultado": campo("string", "resultadoAgente") }),
                &["resultado"],
            ),
        ),
    ]
}

fn saida_de(itens: Vec<AgenteCartao>) -> Vista {
    Vista::Agentes { itens }
}

pub fn ferramenta_criar(args: &Map<String, Value>) -> Result<Saida> {
    if bando().ha_correndo() {
        bail!(tr("erros.agenteNaoCriaAgentes", &[]));
    }
    let Some(conversas) = CONVERSAS.get() else {
        bail!(tr("erros.agentesSemCadastro", &[]));
    };
    let nome = obrigatorio(args, "nome")?;
    let objetivo = obrigatorio(args, "objetivo")?;
    let pai = conversa_pai();
    let ficha = bando().criar(conversas, &nome, &objetivo, pai.clone())?;
    notificar(&Evento::Criada {
        id: ficha.id.clone(),
        nome: ficha.nome.clone(),
        objetivo: ficha.objetivo.clone(),
        pai,
        conversa: ficha.conversa.clone(),
    });
    let id = ficha.id.clone();
    let nome = ficha.nome.clone();
    Ok(Saida::nova(
        tr("agentes.textoCriado", &[("id", &id), ("nome", &nome)]),
        saida_de(bando().listar()),
    ))
}

pub fn ferramenta_listar(_args: &Map<String, Value>) -> Result<Saida> {
    let itens = bando().listar();
    let texto = if itens.is_empty() {
        tr("agentes.textoVazio", &[])
    } else {
        itens
            .iter()
            .map(|ficha| {
                let voltas = ficha.voltas.to_string();
                tr(
                    "agentes.linha",
                    &[
                        ("id", &ficha.id),
                        ("nome", &ficha.nome),
                        ("estado", &ficha.estado),
                        ("voltas", &voltas),
                    ],
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(Saida::nova(texto, saida_de(itens)))
}

pub fn ferramenta_resultado(args: &Map<String, Value>) -> Result<Saida> {
    let id = obrigatorio(args, "id")?;
    let Some(ficha) = bando().ficha_do(&id) else {
        bail!(tr("erros.agenteIdDesconhecido", &[("id", &id)]));
    };
    let texto = match ficha.estado.as_str() {
        "concluido" => tr(
            "agentes.textoResultado",
            &[("nome", &ficha.nome), ("resultado", ficha.resultado.as_deref().unwrap_or(""))],
        ),
        "erro" => tr(
            "agentes.textoErro",
            &[("nome", &ficha.nome), ("motivo", ficha.erro.as_deref().unwrap_or(""))],
        ),
        "parado" => tr(
            "agentes.textoParado",
            &[("nome", &ficha.nome), ("motivo", ficha.erro.as_deref().unwrap_or(""))],
        ),
        "pausado" => tr("agentes.textoPausado", &[("nome", &ficha.nome)]),
        "interrompido" => tr(
            "agentes.textoInterrompido",
            &[
                ("nome", &ficha.nome),
                ("motivo", ficha.erro.as_deref().unwrap_or("")),
            ],
        ),
        _ => {
            let voltas = ficha.voltas.to_string();
            tr("agentes.textoRodando", &[("nome", &ficha.nome), ("voltas", &voltas)])
        }
    };
    Ok(Saida::nova(texto, saida_de(vec![ficha])))
}

pub fn ferramenta_mandar(args: &Map<String, Value>) -> Result<Saida> {
    let id = obrigatorio(args, "id")?;
    let mensagem = obrigatorio(args, "mensagem")?;
    let ficha = bando().mandar(&id, &mensagem)?;
    notificar(&Evento::Ordem { id: ficha.id.clone() });
    Ok(Saida::nova(
        tr("agentes.textoMandado", &[("nome", &ficha.nome)]),
        saida_de(vec![ficha]),
    ))
}

pub fn ferramenta_parar(args: &Map<String, Value>) -> Result<Saida> {
    let id = obrigatorio(args, "id")?;
    let ficha = parar_pelo_id(&id)?;
    Ok(Saida::nova(
        tr("agentes.textoParei", &[("nome", &ficha.nome)]),
        saida_de(vec![ficha]),
    ))
}

pub fn ferramenta_concluir(args: &Map<String, Value>) -> Result<Saida> {
    let resultado = obrigatorio(args, "resultado")?;
    let ficha = bando().concluir_corrente(&resultado)?;
    Ok(Saida::nova(
        tr("agentes.textoConcluido", &[("nome", &ficha.nome)]),
        saida_de(vec![ficha]),
    ))
}

/// As fichas do registro do aplicativo, na ordem em que chegaram. É a porta da
/// tela para o mesmo vetor que as ferramentas lêem.
pub fn listagem() -> Vec<AgenteCartao> {
    bando().listar()
}

/// Tira o agente da lista. A conversa dele continua no disco: apagar conversa é
/// decisão tomada na lista de conversas, e dois lugares apagando o mesmo arquivo
/// é dois lugares que podem discordar.
pub fn remover_pelo_id(id: &str) -> Result<()> {
    bando().remover(id)
}

/// Para pelo id, com o motor na mão: quem estava correndo tem o turno cancelado
/// pelas mesmas duas portas do `chat_cancel` — a do laço de conversa e a do
/// card de aprovação pendurado. É a porta da tela e a da ferramenta; uma segunda
/// maneira de parar seria um segundo acordo sobre quem solta o slot.
pub fn parar_pelo_id(id: &str) -> Result<AgenteCartao> {
    let Parou {
        ficha,
        turno,
        motivo,
    } = bando().parar(id)?;
    if let Some(turno) = turno {
        if let Some(app) = EVENTOS.get() {
            let state = app.state::<crate::state::AppState>();
            state.ai.request_cancel(turno);
            state.manager.cancel_turn(turno);
        }
    }
    notificar(&Evento::Parada {
        id: id.to_string(),
        motivo,
    });
    Ok(ficha)
}

pub fn pausar_pelo_id(id: &str) -> Result<AgenteCartao> {
    let (ficha, turno) = bando().pausar(id)?;
    if let Some(turno) = turno {
        if let Some(app) = EVENTOS.get() {
            let state = app.state::<crate::state::AppState>();
            state.ai.request_cancel(turno);
            state.manager.cancel_turn(turno);
        }
    }
    notificar(&Evento::Pausada { id: id.to_string() });
    Ok(ficha)
}

pub fn retomar_pelo_id(id: &str) -> Result<AgenteCartao> {
    let ficha = bando().retomar(id)?;
    notificar(&Evento::Retomada { id: id.to_string() });
    Ok(ficha)
}

/// ─── O agendador ──────────────────────────────────────────────────────────────

/// Instala o fio dos agentes: um para o aplicativo inteiro, chamado uma vez na
/// abertura. Cada volta espera ter agente, disputa a reserva com quem digita,
/// troca o buffer vivo para a conversa do escolhido e corre `lancar_turno` — a
/// mesma porta do chat, com a gravação do arquivo e a injeção de memória que o
/// chat tem.
pub fn instalar(app: &AppHandle, caminho: PathBuf) -> Result<()> {
    bando().carregar(caminho)?;
    let state = app.state::<crate::state::AppState>();
    let ai = Arc::clone(&state.ai);
    let manager = Arc::clone(&state.manager);
    let memoria = Arc::clone(&state.memoria);
    let pastas = Arc::clone(&state.pastas);
    let conversas = Arc::clone(&state.conversas);
    let derrame = state.derrame_path.clone();
    let compactacoes = state.compactacoes_path.clone();
    let (ponte, opencode) = (Arc::clone(&state.ponte), Arc::clone(&state.opencode));
    drop(state);
    let _ = CONVERSAS.set(Arc::clone(&conversas));
    let eventos = app.clone();
    let _ = EVENTOS.set(eventos.clone());
    tauri::async_runtime::spawn(async move {
        loop {
            // Drena enquanto houver fila: trocar de agente custa o buffer, e duas
            // voltas seguidas do mesmo não custam nada — o prefixo fica na placa.
            loop {
                let reserva = loop {
                    if let Some(reserva) = ai.reservar_dono() {
                        break reserva;
                    }
                    ai.wait_free().await;
                };
                let turno_id = reserva.id();
                let proxima =
                    match bando().marcar_correndo_proximo(turno_id, crate::agenda::agora_ms()) {
                        Ok(proxima) => proxima,
                        Err(erro) => {
                            let _ = eventos.emit(
                                CANAL,
                                &Evento::FalhaPersistencia { erro: format!("{erro:#}") },
                            );
                            drop(reserva);
                            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                            continue;
                        }
                    };
                let Some((cartao, texto)) = proxima else {
                    drop(reserva);
                    break;
                };
                let (ok, erro) = match ai.assumir_conversa(&conversas, &cartao.conversa) {
                    Err(erro) => {
                        drop(reserva);
                        (false, format!("{erro:#}"))
                    }
                    Ok(()) => {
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
                            cartao.conversa.clone(),
                            texto,
                            None,
                            reserva,
                        );
                        match handle.await {
                            Ok(Ok(_)) => (true, String::new()),
                            Ok(Err(erro)) => (false, erro),
                            Err(erro) => (
                                false,
                                tr("erros.turnoNaoTerminou", &[("detalhe", &erro.to_string())]),
                            ),
                        }
                    }
                };
                let _ = eventos.emit(
                    CANAL,
                    &Evento::Volta {
                        id: cartao.id.clone(),
                        conversa: cartao.conversa.clone(),
                        turno_id,
                        ok,
                        erro: erro.clone(),
                    },
                );
                let desfecho = match bando().apos_volta(&cartao.id, ok, &erro) {
                    Ok(desfecho) => desfecho,
                    Err(erro) => {
                        let _ = eventos.emit(
                            CANAL,
                            &Evento::FalhaPersistencia { erro: format!("{erro:#}") },
                        );
                        continue;
                    }
                };
                match desfecho {
                    Desfecho::Concluido => {
                        let Some(ficha) = bando().ficha_do(&cartao.id) else { continue };
                        let resultado = ficha.resultado.clone().unwrap_or_default();
                        let _ = eventos.emit(
                            CANAL,
                            &Evento::Concluida {
                                id: ficha.id.clone(),
                                pai: ficha.pai.clone(),
                                resultado: resultado.clone(),
                            },
                        );
                        let Some(pai) = ficha.pai.clone() else { continue };
                        let nome = ficha.nome.clone();
                        lancar_aviso(
                            &pai,
                            &nome,
                            &tr("agentes.avisoConclusao", &[
                                ("nome", &nome),
                                ("resultado", &resultado),
                            ]),
                        );
                    }
                    Desfecho::Parado { motivo, do_dono } => {
                        let _ = eventos.emit(
                            CANAL,
                            &Evento::Parada { id: cartao.id.clone(), motivo: motivo.clone() },
                        );
                        // O corte do aplicativo é notícia para quem espera o
                        // resultado; o clique da pessoa não é — ela acabou de
                        // clicar, e um turno no pai custaria o motor que ela
                        // quis recuperar.
                        if !do_dono {
                            avisar_parada(&cartao.id, &motivo);
                        }
                    }
                    Desfecho::Erro => {
                        // O turno não rodou (modelo ausente, laço de ferramentas):
                        // o agente está em `erro` e ninguém vai esperar por ele. O
                        // motivo é o que a ficha guarda, escrito pelo próprio turno.
                        let Some(motivo) =
                            bando().ficha_do(&cartao.id).and_then(|f| f.erro.clone())
                        else {
                            continue;
                        };
                        avisar_parada(&cartao.id, &motivo);
                    }
                    Desfecho::Pausado => {}
                    Desfecho::Continua => {}
                }
            }
            bando().esperar_pronto().await;
        }
    });
    Ok(())
}

/// ─── O aviso à conversa que criou ─────────────────────────────────────────────

/// Publica na conversa pai o turno que leva o desfecho de um agente de volta a
/// quem o criou. As peças vêm do estado do aplicativo, pelo mesmo caminho de
/// `parar_pelo_id`: o agendador não precisa segurar oito clones por chamada, e o
/// aviso não tem uma segunda fonte de verdade sobre o motor.
fn lancar_aviso(pai: &str, nome: &str, aviso: &str) {
    let Some(app) = EVENTOS.get() else { return };
    let state = app.state::<crate::state::AppState>();
    let (ai, manager, memoria, pastas, conversas) = (
        Arc::clone(&state.ai),
        Arc::clone(&state.manager),
        Arc::clone(&state.memoria),
        Arc::clone(&state.pastas),
        Arc::clone(&state.conversas),
    );
    let (derrame, compactacoes) =
        (state.derrame_path.clone(), state.compactacoes_path.clone());
    let (ponte, opencode) = (Arc::clone(&state.ponte), Arc::clone(&state.opencode));
    drop(state);
    let (eventos, pai, nome, aviso) =
        (app.clone(), pai.to_string(), nome.to_string(), aviso.to_string());
    tauri::async_runtime::spawn(async move {
        avisar_o_pai(
            eventos,
            ai,
            manager,
            memoria,
            pastas,
            conversas,
            derrame,
            compactacoes,
            ponte,
            opencode,
            pai,
            nome,
            aviso,
        )
        .await;
    });
}

/// O aviso de que o agente não vai trazer resultado — cortado pelo aplicativo na
/// volta erro. Um agente sem pai (turno sem conversa) não tem a dizer.
fn avisar_parada(id: &str, motivo: &str) {
    let Some(ficha) = bando().ficha_do(id) else { return };
    let Some(pai) = ficha.pai.as_deref() else { return };
    let aviso = tr("agentes.avisoParada", &[("nome", &ficha.nome), ("motivo", motivo)]);
    lancar_aviso(pai, &ficha.nome, &aviso);
}

/// O turno que leva o aviso de volta a quem criou o agente. Ninguém espera o
/// desfecho: é o mesmo acordo do turno da agenda — a janela relê pelo evento, e o
/// par pedido/resposta fica gravado no arquivo da conversa pai.
async fn avisar_o_pai(
    app: AppHandle,
    ai: Arc<AiRuntime>,
    manager: Arc<crate::mcp::manager::McpManager>,
    memoria: Arc<crate::ai::memoria::Custodio>,
    pastas: Arc<std::sync::RwLock<crate::local::pastas::Pastas>>,
    conversas: Arc<Conversas>,
    derrame: std::path::PathBuf,
    compactacoes: std::path::PathBuf,
    ponte: Arc<crate::ai::ponte::Ponte>,
    opencode: Arc<crate::ai::opencode::Maquina>,
    pai: String,
    nome: String,
    texto: String,
) {
    let reserva = loop {
        if let Some(reserva) = ai.reservar_dono() {
            break reserva;
        }
        ai.wait_free().await;
    };
    if let Err(erro) = ai.assumir_conversa(&conversas, &pai) {
        // O desfecho do agente é fato — a tela já o sabe pelo evento. O que falhou
        // aqui foi só o aviso: a conversa pai pode ter sido apagada no meio-tempo.
        // Fingir uma parada nova mentiria sobre o estado do agente, então o
        // registro do que aconteceu fica no log e o slot volta.
        eprintln!("agente {nome}: aviso ao pai {pai} não saiu — {erro:#}");
        return;
    }
    let handle = crate::commands::lancar_turno(
        app.clone(),
        ai,
        manager,
        memoria,
        pastas,
        conversas,
        derrame,
        compactacoes,
        ponte,
        opencode,
        pai.clone(),
        texto,
        None,
        reserva,
    );
    let _ = handle.await;
    let _ = app.emit(CANAL, &Evento::Aviso { conversa: pai });
}

#[cfg(test)]
mod testes {
    use super::*;

    struct Casa {
        registro: Registro,
        conversas: Conversas,
    }

    fn casa(nome: &str) -> Casa {
        let raiz = std::env::temp_dir().join(format!(
            "aether-agentes-{nome}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&raiz);
        Casa { registro: Registro::novo(), conversas: Conversas::novo(raiz) }
    }

    fn criar(casa: &Casa, nome: &str) -> AgenteCartao {
        casa.registro
            .criar(&casa.conversas, nome, &format!("objetivo de {nome}"), Some("pai".to_string()))
            .expect("cria")
    }

    fn casa_com_arquivo(nome: &str) -> (Casa, PathBuf) {
        let raiz = std::env::temp_dir().join(format!(
            "aether-agentes-persistentes-{nome}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&raiz);
        let registro = Registro::novo();
        let caminho = raiz.join("agentes.json");
        registro.carregar(caminho.clone()).expect("abre o registro persistente");
        (Casa { registro, conversas: Conversas::novo(raiz) }, caminho)
    }

    fn marcar(
        registro: &Registro,
        turno_id: u64,
        agora_ms: u64,
    ) -> Option<(AgenteCartao, String)> {
        registro
            .marcar_correndo_proximo(turno_id, agora_ms)
            .expect("persiste a próxima volta")
    }

    fn apos(registro: &Registro, id: &str, ok: bool, erro: &str) -> Desfecho {
        registro.apos_volta(id, ok, erro).expect("persiste o desfecho")
    }

    /// A fila de agentes é a mais parada primeiro, e não a que chegou primeiro: um
    /// agente que roda em voltas seguidas não pode tomar o motor dos vizinhos.
    #[test]
    fn o_agente_mais_parado_roda_primeiro() {
        let casa = casa("ordem");
        let a = criar(&casa, "alfa");
        let b = criar(&casa, "bravo");
        let (primeiro, _) = marcar(&casa.registro, 1, 10).expect("alfa roda");
        assert_eq!(primeiro.id, a.id);
        apos(&casa.registro, &a.id, true, "");
        let (segundo, _) = marcar(&casa.registro, 2, 20).expect("bravo roda");
        assert_eq!(segundo.id, b.id, "quem esperou mais roda antes");
    }

    /// A primeira volta fala o objetivo — é ele que abre a conversa do agente, e
    /// o que a tela lê como primeiro pedido. As seguintes pedem continuação.
    #[test]
    fn a_primeira_volta_e_o_objetivo_as_outras_sao_continuacao() {
        let casa = casa("texto");
        let a = criar(&casa, "alfa");
        let (_, texto) = marcar(&casa.registro, 1, 10).expect("roda");
        assert_eq!(texto, a.objetivo);
        apos(&casa.registro, &a.id, true, "");
        let (_, texto) = marcar(&casa.registro, 2, 20).expect("continua");
        assert_eq!(texto, tr("agentes.continuar", &[]));
        assert_ne!(texto, a.objetivo, "a continuação não é o objetivo repetido");
    }

    #[test]
    fn a_ordem_pendente_manda_na_proxima_volta() {
        let casa = casa("pendente");
        let a = criar(&casa, "alfa");
        marcar(&casa.registro, 1, 10).expect("primeira");
        apos(&casa.registro, &a.id, true, "");
        casa.registro.mandar(&a.id, "refaz do zero").expect("manda");
        let (ficha, texto) = marcar(&casa.registro, 2, 20).expect("roda");
        assert_eq!(texto, "refaz do zero");
        assert_eq!(ficha.ordens, 0, "a ordem saiu da fila do agente");
    }

    #[test]
    fn a_fila_e_as_ordens_sobrevivem_a_reabertura() {
        let (casa, caminho) = casa_com_arquivo("fila");
        let agente = criar(&casa, "alfa");
        casa.registro.mandar(&agente.id, "continue a pesquisa").expect("enfileira");
        drop(casa);

        let registro = Registro::novo();
        registro.carregar(caminho.clone()).expect("recupera o arquivo");
        let restaurado = registro.ficha_do(&agente.id).expect("o agente voltou");
        assert_eq!(restaurado.estado, "fila");
        assert_eq!(restaurado.ordens, 1);
        let (_, ordem) = marcar(&registro, 9, 10).expect("a tarefa voltou para a fila");
        assert_eq!(ordem, "continue a pesquisa");

        let conversas = Conversas::novo(caminho.parent().expect("pasta").to_path_buf());
        let proximo = registro
            .criar(&conversas, "bravo", "objetivo de bravo", None)
            .expect("cria outro agente");
        assert_ne!(agente.id, proximo.id, "o contador também sobreviveu");
    }

    #[test]
    fn volta_em_execucao_vira_interrompida_e_exige_retomada_manual() {
        let (casa, caminho) = casa_com_arquivo("retomada");
        let agente = criar(&casa, "alfa");
        marcar(&casa.registro, 1, 10).expect("inicia");
        drop(casa);

        let registro = Registro::novo();
        registro.carregar(caminho).expect("recupera o arquivo");
        let interrompido = registro.ficha_do(&agente.id).expect("o agente voltou");
        assert_eq!(interrompido.estado, "interrompido");
        assert!(interrompido.erro.is_some());
        assert!(marcar(&registro, 2, 20).is_none(), "não retoma efeitos externos sozinho");

        let retomado = registro.retomar(&agente.id).expect("retoma manualmente");
        assert_eq!(retomado.estado, "fila");
        let (_, texto) = marcar(&registro, 3, 30).expect("continua a conversa");
        assert_eq!(texto, tr("agentes.continuar", &[]));
    }

    #[test]
    fn pausar_preserva_o_agente_e_retomar_recoloca_na_fila() {
        let casa = casa("pausar");
        let agente = criar(&casa, "alfa");
        marcar(&casa.registro, 7, 10).expect("inicia");
        let (pausado, turno) = casa.registro.pausar(&agente.id).expect("pausa");
        assert_eq!(turno, Some(7));
        assert_eq!(pausado.estado, "pausado");
        assert_eq!(
            apos(&casa.registro, &agente.id, false, "cancelado"),
            Desfecho::Pausado
        );
        assert_eq!(
            casa.registro.retomar(&agente.id).expect("retoma").estado,
            "fila"
        );
    }

    #[test]
    fn concluir_fecha_quem_corre_e_nao_outra_coisa() {
        let casa = casa("concluir");
        let a = criar(&casa, "alfa");
        let _b = criar(&casa, "bravo");
        assert!(casa.registro.concluir_corrente("antes de rodar").is_err());
        marcar(&casa.registro, 1, 10).expect("alfa corre");
        let ficha = casa.registro.concluir_corrente("pronto").expect("conclui");
        assert_eq!(ficha.id, a.id);
        assert_eq!(ficha.estado, "concluido");
        assert_eq!(ficha.resultado.as_deref(), Some("pronto"));
        assert!(casa.registro.concluir_corrente("de novo").is_err(), "não há quem corra");
    }

    /// Concluir encerra a volta, e a volta encerrada não renfileira: o
    /// `apos_volta` lê o estado que a ferramenta pôs, e não o `ok` do turno.
    #[test]
    fn a_volta_que_concluiu_para_de_ser_agendada() {
        let casa = casa("apos");
        let a = criar(&casa, "alfa");
        marcar(&casa.registro, 1, 10).expect("corre");
        casa.registro.concluir_corrente("feito").expect("concluiu");
        assert_eq!(apos(&casa.registro, &a.id, true, ""), Desfecho::Concluido);
        assert!(marcar(&casa.registro, 2, 20).is_none());
    }

    #[test]
    fn parar_um_correndo_devolve_o_turno_para_cancelar() {
        let casa = casa("parar");
        let a = criar(&casa, "alfa");
        marcar(&casa.registro, 7, 10).expect("corre");
        let parada = casa.registro.parar(&a.id).expect("para");
        assert_eq!(parada.turno, Some(7), "é este turno que tem de ser cortado");
        assert_eq!(parada.ficha.estado, "parado");
        assert_eq!(
            parada.ficha.erro.as_deref(),
            Some(parada.motivo.as_str()),
            "o motivo publicado é o mesmo que a ficha carrega"
        );
        assert!(casa.registro.parar(&a.id).is_err(), "parar duas vezes é engano");
    }

    #[test]
    fn quem_sai_da_fila_tem_motivo_diferente_de_quem_rodava() {
        let casa = casa("parar-fila");
        let a = criar(&casa, "alfa");
        let parada = casa.registro.parar(&a.id).expect("para na fila");
        assert_eq!(parada.turno, None, "na fila não há turno a cortar");
        assert_eq!(parada.motivo, tr("agentes.motivoPedida", &[]));
        assert_eq!(parada.ficha.erro.as_deref(), Some(parada.motivo.as_str()));
        let b = criar(&casa, "beta");
        marcar(&casa.registro, 4, 20).expect("corre");
        let correndo = casa.registro.parar(&b.id).expect("para no meio");
        assert_eq!(correndo.motivo, tr("agentes.motivoCancelado", &[]));
        assert_eq!(correndo.ficha.erro.as_deref(), Some(correndo.motivo.as_str()));
    }

    #[test]
    fn a_volta_cancelada_nao_vira_erro() {
        let casa = casa("cancelada");
        let a = criar(&casa, "alfa");
        marcar(&casa.registro, 1, 10).expect("corre");
        casa.registro.parar(&a.id).expect("parou no meio");
        let desfecho = apos(&casa.registro, &a.id, false, "cancelado");
        assert!(matches!(desfecho, Desfecho::Parado { .. }), "{desfecho:?}");
        assert_eq!(
            casa.registro.ficha_do(&a.id).expect("está").erro.as_deref(),
            Some(tr("agentes.motivoCancelado", &[]).as_str()),
            "a ficha guarda o motivo da parada, não o texto que o laço devolveu"
        );
    }

    /// O caso que a pessoa viu na tela: o agente pede ferramenta, recebe, pede
    /// outra, e nada de `agente_concluir`. Quatro voltas disso é o corte, e o
    /// motivo na ficha é o número que ele gastou — não "erro".
    #[test]
    fn quatro_voltas_sem_concluir_cortam_o_giro() {
        let casa = casa("giro");
        let a = criar(&casa, "alfa");
        let mut desfecho = Desfecho::Continua;
        for volta in 1..=VOLTAS_SEM_CONCLUIR as u64 {
            marcar(&casa.registro, volta, volta * 1_000).expect("roda");
            desfecho = apos(&casa.registro, &a.id, true, "");
            if desfecho != Desfecho::Continua {
                assert_eq!(volta, VOLTAS_SEM_CONCLUIR as u64, "cortou fora do orçamento");
                break;
            }
        }
        let esperado =
            tr("agentes.motivoSemConclusao", &[("voltas", &VOLTAS_SEM_CONCLUIR.to_string())]);
        assert_eq!(
            desfecho,
            Desfecho::Parado { motivo: esperado.clone(), do_dono: false },
            "o corte é do aplicativo, não de um clique"
        );
        let ficha = casa.registro.ficha_do(&a.id).expect("está");
        assert_eq!(ficha.estado, "parado");
        assert_eq!(ficha.voltas, VOLTAS_SEM_CONCLUIR);
        assert_eq!(
            ficha.erro.as_deref(),
            Some(esperado.as_str()),
            "a ficha diz quantas voltas ele girou"
        );
        // Parado é definitivo: o corte não vira uma fila infinita de ordens.
        assert!(casa.registro.mandar(&a.id, "anda").is_err());
    }

    /// A ordem do pai é trabalho dirigido, não giro à toa: ela reabre o orçamento.
    /// Sem o reset, o agente morre na quarta volta mesmo com o dono mandando.
    #[test]
    fn a_ordem_reabre_o_orcamento_de_voltas() {
        let casa = casa("orcamento");
        let a = criar(&casa, "alfa");
        for volta in 1..=3 {
            marcar(&casa.registro, volta, volta * 1_000).expect("roda");
            assert_eq!(apos(&casa.registro, &a.id, true, ""), Desfecho::Continua);
        }
        casa.registro.mandar(&a.id, "agora escreve").expect("manda");
        for volta in 4..=6 {
            marcar(&casa.registro, volta, volta * 1_000).expect("roda");
            assert_eq!(
                apos(&casa.registro, &a.id, true, ""),
                Desfecho::Continua,
                "três voltas depois de uma ordem ainda é trabalho do dono"
            );
        }
        assert_eq!(casa.registro.ficha_do(&a.id).expect("está").voltas, 6);
        // E o orçamento reaberto tem fim: a quarta volta sem conclusão corta.
        marcar(&casa.registro, 7, 7_000).expect("roda");
        assert!(matches!(
            apos(&casa.registro, &a.id, true, ""),
            Desfecho::Parado { .. }
        ));
    }

    #[test]
    fn o_teto_da_vida_para_quem_recebe_ordens_sem_fim() {
        let casa = casa("teto");
        let a = criar(&casa, "alfa");
        let mut desfecho = Desfecho::Continua;
        for volta in 1..=TETO_DE_VOLTAS as u64 {
            // Uma ordem a cada três voltas: o orçamento curto nunca estoura, e só
            // o teto de vida inteira pode parar o agente.
            if volta % (u64::from(VOLTAS_SEM_CONCLUIR) - 1) == 1 {
                casa.registro.mandar(&a.id, "anda").expect("reabre");
            }
            marcar(&casa.registro, volta, volta * 1_000).expect("roda");
            desfecho = apos(&casa.registro, &a.id, true, "");
            if desfecho != Desfecho::Continua {
                break;
            }
        }
        assert_eq!(
            desfecho,
            Desfecho::Parado { motivo: tr("agentes.motivoTeto", &[]), do_dono: false }
        );
        let ficha = casa.registro.ficha_do(&a.id).expect("está");
        assert_eq!(ficha.voltas, TETO_DE_VOLTAS);
        assert_eq!(ficha.estado, "parado");
        // A ordem do dono reabre o que o teto parou? Não: parado é definitivo.
        assert!(casa.registro.mandar(&a.id, "anda").is_err());
    }

    #[test]
    fn a_ordem_reabre_o_agente_em_erro() {
        let casa = casa("reabre");
        let a = criar(&casa, "alfa");
        marcar(&casa.registro, 1, 10).expect("corre");
        assert_eq!(apos(&casa.registro, &a.id, false, "sem modelo"), Desfecho::Erro);
        assert_eq!(casa.registro.ficha_do(&a.id).expect("está").estado, "erro");
        let ficha = casa.registro.mandar(&a.id, "tenta de novo").expect("reabre");
        assert_eq!(ficha.estado, "fila");
        assert_eq!(ficha.erro, None);
    }

    #[test]
    fn oito_agentes_vivos_e_o_teto() {
        let casa = casa("lotado");
        for n in 0..MAX_VIVOS {
            criar(&casa, &format!("a{n}"));
        }
        let erro = casa
            .registro
            .criar(&casa.conversas, "outro", "algo", None)
            .err()
            .map(|e| format!("{e:#}"))
            .expect("o teto recusa a nona ficha");
        assert!(erro.contains(&MAX_VIVOS.to_string()), "{erro}");
        // Concluído e parado não contam para o teto: o vivo é o que ainda pode
        // pedir motor.
        marcar(&casa.registro, 1, 10).expect("corre");
        casa.registro.concluir_corrente("feito").expect("conclui");
        casa.registro
            .criar(&casa.conversas, "outro", "algo", None)
            .expect("hÁ lugar para o próximo");
    }

    #[test]
    fn remover_esquece_o_registro_e_deixa_a_conversa() {
        let casa = casa("remover");
        let a = criar(&casa, "alfa");
        let b = criar(&casa, "bravo");
        marcar(&casa.registro, 1, 10).expect("alfa corre");
        assert!(casa.registro.remover(&a.id).is_err(), "correndo não some da tela");
        casa.registro.remover(&b.id).expect("quem está na fila sai");
        assert_eq!(casa.registro.listar().len(), 1);
        assert_eq!(casa.registro.listar()[0].id, a.id);
        // Tirar o registro não apaga o trabalho: a conversa é arquivo do dono, e
        // apagá-la é decisão na lista de conversas.
        assert!(casa.conversas.ler(&a.conversa).is_ok());
        assert!(casa.conversas.ler(&b.conversa).is_ok());
        assert_eq!(casa.registro.objetivo_da(&b.conversa), None, "sem ficha, sem dono");
    }

    #[test]
    fn o_bloco_de_sistema_so_sai_na_conversa_de_agente() {
        let casa = casa("bloco");
        let a = criar(&casa, "alfa");
        assert_eq!(
            bloco_do(&casa.registro, &a.conversa),
            Some(tr("conversa.objetivoAgente", &[("objetivo", &a.objetivo)]))
        );
        assert_eq!(bloco_do(&casa.registro, "conversa-da-janela"), None);
        assert!(casa.registro.e_de_agente(&a.conversa));
        assert!(!casa.registro.e_de_agente("conversa-da-janela"));
    }

    /// A espera é o padrão `wait_stopped`: habilita antes de olhar. Fila vazia é
    /// pendente; um `criar` depois do `enable` acorda na hora.
    #[tokio::test]
    async fn a_espera_pronto_nao_perde_a_chegada() {
        let casa = casa("desperte");
        let mut espera = Box::pin(casa.registro.esperar_pronto());
        assert!(
            futures_util::poll!(espera.as_mut()).is_pending(),
            "sem agente na fila não há trabalho"
        );
        casa.registro
            .criar(&casa.conversas, "alfa", "algo", None)
            .expect("cria");
        assert!(
            futures_util::poll!(espera.as_mut()).is_ready(),
            "a chegada depois do enable não acordou a espera"
        );
    }

    #[tokio::test]
    async fn a_espera_pronto_devolve_na_hora_com_a_fila_cheia() {
        let casa = casa("cheia");
        criar(&casa, "alfa");
        tokio::time::timeout(std::time::Duration::from_millis(100), casa.registro.esperar_pronto())
            .await
            .expect("a fila cheia não deixou o fio esperando");
    }

    /// A recusa de orquestração dentro de um agente é a checagem de que há alguém
    /// correndo — a mesma porta que fecha o `concluir` sem agente.
    #[test]
    fn ha_correndo_so_enquanto_a_volta_esta_de_pe() {
        let casa = casa("correndo");
        let a = criar(&casa, "alfa");
        assert!(!casa.registro.ha_correndo());
        marcar(&casa.registro, 1, 10).expect("corre");
        assert!(casa.registro.ha_correndo(), "quem cria agora é agente");
        apos(&casa.registro, &a.id, true, "");
        assert!(!casa.registro.ha_correndo());
    }

    #[test]
    fn as_cinco_de_orquestracao_sao_so_as_cinco() {
        for nome in ORQUESTRADOR {
            let qualificada = format!("{}__{nome}", crate::local::CONECTOR);
            assert!(ferramenta_de_orquestrador(&qualificada), "{nome}");
        }
        assert!(!ferramenta_de_orquestrador("computador__agente_concluir"));
        assert!(!ferramenta_de_orquestrador("computador__ler_arquivo"));
        // Um servidor de terceiros com o mesmo nome não é a ferramenta local.
        assert!(!ferramenta_de_orquestrador("outro__agente_criar"));
    }

    #[test]
    fn o_registro_vazio_nao_tem_donos() {
        let registro = Registro::novo();
        assert!(registro.listar().is_empty());
        assert!(!registro.ha_correndo());
        assert_eq!(registro.objetivo_da("qualquer"), None);
        assert!(!registro.e_de_agente("qualquer"));
    }
}
