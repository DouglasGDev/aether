use crate::ai::adaptadores;
use crate::ai::base::{self, Nota};
use crate::ai::catalog::{self, ModelSpec, ModelStatus};
use crate::ai::compactacao;
use crate::ai::download;
use crate::ai::geracao;
use crate::ai::memoria::{self, Custodio, Resposta};
use crate::ai::router::{self, Choice, Request};
use crate::ai::session::{self, SessionEventKind, TurnConfig, TurnOutcome};
use crate::ai::chat::ChatTemplate;
use crate::ai::provedores::Fonte;
use crate::ai::{Alvo, ChatMessage, ToolCall, ToolSpec};
use crate::canais::{self, CanalCartao, Sessao, Tipo};
use crate::connectors::Connector;
use crate::conversas;
use crate::ide::{arvore, busca};
use crate::idiomas::{self, tr};
use crate::ligacoes;
use crate::local::{self, pastas::Pastas};
use crate::mcp::instalador::{self, ServidorEvent};
use crate::mcp::manager::McpManager;
use crate::mcp::{servidor, tool::ToolInfo};
use crate::permissions::{AgentMode, ToolEffect};
use crate::ai::engine::Gerador;
use crate::ai::opencode;
use crate::ai::ponte;
use crate::runtime;
use crate::state::{self, AiRuntime, AppState};
use crate::voz::{self, Ajustes, EstadoVoz, VozEvento};
use rmcp::model::CallToolResult;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, State};

fn report(error: anyhow::Error) -> String {
    format!("{error:#}")
}

struct RegistroTurnoMcp {
    manager: Arc<McpManager>,
    turn_id: u64,
}

impl RegistroTurnoMcp {
    fn novo(
        manager: Arc<McpManager>,
        turn_id: u64,
        token: tokio_util::sync::CancellationToken,
    ) -> Self {
        manager.register_turn(turn_id, token);
        Self { manager, turn_id }
    }
}

impl Drop for RegistroTurnoMcp {
    fn drop(&mut self) {
        self.manager.finish_turn(self.turn_id);
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApprovalView {
    pub id: String,
    pub connector_id: String,
    pub tool: String,
    pub effect: ToolEffect,
    pub compound: bool,
    pub age_seconds: u64,
    /// O que a ferramenta vai receber, em uma linha e sem segredo. O cartão usa
    /// isto quando o mapa de pedidos da tela não tem a entrada — é o snapshot que
    /// sobrevive ao reload, não o evento.
    pub resumo: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisionSettings {
    pub base: String,
    pub modelo: String,
    pub tem_chave: bool,
}

#[tauri::command]
pub fn visao_estado() -> Result<VisionSettings, String> {
    let caminho = crate::ai::provedores::arquivo().map_err(report)?;
    let (ajustes, _) = crate::ai::provedores::carregar(&caminho);
    let provedor = ajustes.encontrado(crate::ai::provedores::VISION_ID);
    Ok(VisionSettings {
        base: provedor.map(|p| p.base.clone()).unwrap_or_default(),
        modelo: provedor.map(|p| p.modelo.clone()).unwrap_or_default(),
        tem_chave: provedor
            .and_then(|p| p.chave_cifrada.as_deref())
            .is_some_and(|c| !c.is_empty()),
    })
}

#[tauri::command]
pub fn visao_salvar(base: String, modelo: String, chave: Option<String>) -> Result<(), String> {
    let caminho = crate::ai::provedores::arquivo().map_err(report)?;
    let (ajustes, _) = crate::ai::provedores::carregar(&caminho);
    let anterior = ajustes.encontrado(crate::ai::provedores::VISION_ID);
    let mut provedor = crate::ai::provedores::Provedor::novo("Visao online", &base, &modelo, 8192);
    provedor.id = crate::ai::provedores::VISION_ID.to_string();
    if let Some(chave) = chave.filter(|chave| !chave.trim().is_empty()) {
        provedor.chave_clara = Some(chave);
    } else if let Some(anterior) = anterior {
        provedor.chave_cifrada = anterior.chave_cifrada.clone();
    }
    crate::ai::provedores::upsert(&caminho, provedor, false).map_err(report)?;
    Ok(())
}

#[tauri::command]
pub async fn visao_descrever(imagem: String, mime: String, pergunta: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        crate::ai::provedores::descrever_imagem(&imagem, &mime, &pergunta)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(report)
}

#[tauri::command]
pub async fn imagem_ocr(imagem: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || crate::local::tela::ler_imagem_png(&imagem))
        .await
        .map_err(|error| error.to_string())?
        .map_err(report)
}

#[tauri::command]
pub fn list_connectors(state: State<'_, AppState>) -> Vec<Connector> {
    state.manager.registry_snapshot().all().to_vec()
}

#[tauri::command]
pub fn save_connector(state: State<'_, AppState>, connector: Connector) -> Result<(), String> {
    if connector.id == local::CONECTOR || connector.id == servidor::CONECTOR {
        return Err(tr("erros.conectorReservado", &[("id", &connector.id)]));
    }
    let mut config = crate::state::trava_estado(&state.config);
    config.upsert(connector);
    let registry = config.registry().map_err(|e| e.to_string())?;
    config.save(&state.config_path).map_err(report)?;
    state.manager.replace_registry(registry);
    Ok(())
}

#[tauri::command]
pub async fn remove_connector(state: State<'_, AppState>, id: String) -> Result<(), String> {
    if id == local::CONECTOR {
        return Err(tr("erros.conectorReservado", &[("id", &id)]));
    }
    // Feito pelo aplicativo, o servidor publicado se desliga — não se apaga por
    // fora: a porta e o token continuam vivos até alguém fechar.
    if id == servidor::CONECTOR {
        state.manager.despublicar().await.map_err(report)?;
    }
    if state.manager.connected_ids().contains(&id) {
        state.manager.disconnect(&id).await.map_err(report)?;
    }
    let mut config = crate::state::trava_estado(&state.config);
    config.remove(&id);
    let registry = config.registry().map_err(|e| e.to_string())?;
    config.save(&state.config_path).map_err(report)?;
    state.manager.replace_registry(registry);
    Ok(())
}

#[tauri::command]
pub async fn connect_connector(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<ToolInfo>, String> {
    state.manager.connect(&id).await.map_err(report)
}

#[tauri::command]
pub async fn disconnect_connector(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.manager.disconnect(&id).await.map_err(report)
}

#[tauri::command]
pub fn connected_connectors(state: State<'_, AppState>) -> Vec<String> {
    let mut ids = state.manager.connected_ids();
    ids.sort();
    ids
}

#[tauri::command]
pub fn all_tools(state: State<'_, AppState>) -> Vec<ToolInfo> {
    let mut tools: Vec<ToolInfo> = state
        .manager
        .connected_ids()
        .iter()
        .flat_map(|id| state.manager.tools(id))
        .collect();
    tools.sort_by(|a, b| a.qualified_name.cmp(&b.qualified_name));
    tools
}

#[tauri::command]
pub async fn call_tool(
    state: State<'_, AppState>,
    qualified_name: String,
    arguments: serde_json::Value,
) -> Result<CallToolResult, String> {
    state
        .manager
        .call_tool(&qualified_name, arguments)
        .await
        .map_err(report)
}

#[tauri::command]
pub fn pending_approvals(state: State<'_, AppState>) -> Vec<PendingApprovalView> {
    let now = Instant::now();
    let gate = crate::state::trava_estado(&state.gate);
    let mut pending: Vec<PendingApprovalView> = gate
        .pending()
        .map(|(id, approval)| PendingApprovalView {
            id: id.clone(),
            connector_id: approval.connector_id.clone(),
            tool: approval.tool.clone(),
            effect: approval.effect,
            compound: approval.compound,
            age_seconds: now.duration_since(approval.created_at).as_secs(),
            resumo: approval.resumo.clone(),
        })
        .collect();
    pending.sort_by(|a, b| a.id.cmp(&b.id));
    pending
}

#[tauri::command]
pub fn resolve_approval(state: State<'_, AppState>, id: String, approved: bool) -> bool {
    state.manager.approvals().resolve(&id, approved)
}

#[tauri::command]
pub fn permission_mode(state: State<'_, AppState>) -> AgentMode {
    crate::state::trava_estado(&state.gate).mode()
}

#[tauri::command]
pub fn set_permission_mode(state: State<'_, AppState>, mode: AgentMode) {
    crate::state::trava_estado(&state.gate).set_mode(mode);
}

#[tauri::command]
pub fn session_grants(state: State<'_, AppState>) -> Vec<String> {
    crate::state::trava_estado(&state.gate).session_grants()
}

#[tauri::command]
pub fn grant_session(state: State<'_, AppState>, connector_id: String) {
    crate::state::trava_estado(&state.gate).grant_session(&connector_id);
}

#[tauri::command]
pub fn revoke_session(state: State<'_, AppState>, connector_id: String) {
    crate::state::trava_estado(&state.gate).revoke_session(&connector_id);
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PastaView {
    pub caminho: String,
    pub nome: String,
}

/// O nome pelo qual a pessoa chama uma pasta concedida: o último trecho do
/// caminho, ou o caminho inteiro quando ele não tem último trecho (letra de
/// unidade, `/`). É a mesma função nos dois lados do `@` — a etiqueta que a
/// barra oferece e o handle que o prompt ensina — porque duas contas de um mesmo
/// nome é como a barra passa a escrever uma palavra que o modelo não conhece.
fn nome_da_raiz(raiz: &std::path::Path) -> String {
    raiz.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| raiz.display().to_string())
}

fn vista_pastas(pastas: &Pastas) -> Vec<PastaView> {
    pastas
        .raizes
        .iter()
        .map(|raiz| PastaView {
            nome: nome_da_raiz(raiz),
            caminho: raiz.display().to_string(),
        })
        .collect()
}

/// Como uma pasta concedida entra no prompt: o nome com que a pessoa a chama na
/// barra (`@nome`) e o caminho que a ferramenta aceita, na mesma linha. O `@`
/// escreve texto puro — se o prompt só tem o caminho, o nome que a pessoa
/// escolheu é uma palavra que o modelo nunca viu, e ele responde com um caminho
/// inventado que a contenção recusa.
fn pasta_nomendada(raiz: &std::path::Path) -> String {
    let caminho = raiz.display().to_string();
    let nome = nome_da_raiz(raiz);
    if nome == caminho {
        caminho
    } else {
        format!("{nome} ({caminho})")
    }
}

/// O bloco de pastas do pedido, puro: as raízes entram já nomeadas como a barra
/// as mostra, e a pasta da conversa é conferida contra elas antes de virar
/// palavra. A ordem é a do pedido — primeiro onde se trabalha, depois o que mais
/// está liberado — e `None` é o estado correto de quem não liberou nada: o modelo
/// não recebe caminho nenhum para inventar que escreve ali.
fn bloco_de_pastas(
    nomes: &[String],
    trabalho: Option<&std::path::Path>,
    liberadas: &[std::path::PathBuf],
) -> Option<String> {
    // A pasta só entra se ainda estiver liberada: mandar escrever num lugar que o
    // dono revogou é trocar de lugar a parede no meio do turno.
    let trabalho = trabalho
        .filter(|p| liberadas.iter().any(|r| p.starts_with(r)))
        .map(|p| tr("conversa.pastaDeTrabalho", &[("pasta", &pasta_nomendada(p))]));
    let lista = (!nomes.is_empty())
        .then(|| tr("conversa.pastasConcedidas", &[("lista", &nomes.join(", "))]));
    let bloco = trabalho.into_iter().chain(lista).collect::<Vec<_>>().join("\n");
    (!bloco.is_empty()).then_some(bloco)
}

/// O que vai colado no último pedido: a IDE primeiro, porque é o que a pessoa
/// está olhando, e a memória depois.
fn colado_no_pedido(memoria: Option<String>, ide: Option<String>) -> Option<String> {
    match (ide, memoria) {
        (Some(ide), Some(memoria)) => Some(format!("{ide}\n\n{memoria}")),
        (ide, memoria) => ide.or(memoria),
    }
}

#[tauri::command]
pub fn granted_folders(state: State<'_, AppState>) -> Vec<PastaView> {
    vista_pastas(&crate::state::trava_leitura(&state.pastas))
}

/// Conceder uma pasta é a única forma de o Aether enxergar arquivos. O caminho é
/// canonicalizado antes de guardado, para a contenção valer contra o alvo real.
#[tauri::command]
pub async fn grant_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    caminho: String,
) -> Result<Vec<PastaView>, String> {
    {
        let mut pastas = crate::state::trava_escrita(&state.pastas);
        pastas.conceder(&caminho).map_err(report)?;
        pastas.salvar(&state.pastas_path).map_err(report)?;
    }
    reacoplar_pastas(&app, &Arc::clone(&state.manager)).await;
    Ok(vista_pastas(&crate::state::trava_leitura(&state.pastas)))
}

#[tauri::command]
pub async fn revoke_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    caminho: String,
) -> Result<Vec<PastaView>, String> {
    {
        let mut pastas = crate::state::trava_escrita(&state.pastas);
        if !pastas.revogar(&caminho) {
            return Err(tr("erros.pastaNaoConcedida", &[("caminho", &caminho)]));
        }
        pastas.salvar(&state.pastas_path).map_err(report)?;
    }
    // O conteúdo da pasta saiu da busca neste instante: a política manda na
    // leitura, não no arquivo. Isto aqui só devolve o espaço que sobrou no
    // índice — se a regravação falhar, a próxima varredura re-apaga.
    let _ = state.memoria.revogar();
    reacoplar_pastas(&app, &Arc::clone(&state.manager)).await;
    Ok(vista_pastas(&crate::state::trava_leitura(&state.pastas)))
}

/// Um servidor de arquivos instalado roda com as pastas na linha de comando,
/// então a concessão nova só vale depois de relançá-lo. O que não relançou vai
/// para a mesma fila de eventos que a instalação: a interface mostra o motivo.
async fn reacoplar_pastas(app: &AppHandle, manager: &Arc<McpManager>) {
    for (id, erro) in manager.recarregar_pastas().await {
        let _ = app.emit("server-event", ServidorEvent::Falhou { id, erro });
    }
}

/// Uma linha do catálogo de servidores, já com o que só o aplicativo sabe: se o
/// pacote está em disco, se está cadastrado, se está conectado e quantas
/// ferramentas ele anunciou. Nada aqui é suposto.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServidorView {
    #[serde(flatten)]
    pub ficha: instalador::Ficha,
    pub instalando: bool,
    pub cadastrado: bool,
    pub conectado: bool,
    pub ferramentas: usize,
}

#[tauri::command]
pub fn mcp_catalog(state: State<'_, AppState>) -> Vec<ServidorView> {
    let instalando = state.instalacoes.em_curso();
    let conectados = state.manager.connected_ids();
    let registro = state.manager.registry_snapshot();
    instalador::fichas(&state.servidores_root)
        .into_iter()
        .map(|ficha| {
            let conectado = conectados.contains(&ficha.id);
            ServidorView {
                instalando: instalando.contains(&ficha.id),
                cadastrado: registro.get(&ficha.id).is_some(),
                conectado,
                ferramentas: if conectado {
                    state.manager.tools(&ficha.id).len()
                } else {
                    0
                },
                ficha,
            }
        })
        .collect()
}

/// Instala o servidor no diretório do aplicativo e o cadastra.
///
/// A espera acontece aqui de propósito: cadastrar um servidor cujo `npm install`
/// ainda não terminou é registrar um transporte que não existe. O comando
/// transmite cada linha do instalador por evento, e o cancelamento é pedido por
/// outro comando, porque o flag vive em `Instalacoes`, não neste `State`.
#[tauri::command]
pub async fn mcp_install(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let pronto = instalador::catalogado(&id).map_err(report)?;
    let cancel = state
        .instalacoes
        .iniciar(&id)
        .ok_or_else(|| tr("erros.instalacaoEmCurso", &[]))?;
    let raiz = state.servidores_root.clone();
    let _ = app.emit("server-event", ServidorEvent::Iniciou { id: id.clone(), instalando: true });
    let emissor = {
        let app = app.clone();
        let id = id.clone();
        move |linha: &str| {
            let _ = app.emit(
                "server-event",
                ServidorEvent::Linha { id: id.clone(), texto: linha.to_string() },
            );
        }
    };
    let resultado = instalador::instalar(pronto, &raiz, &cancel, emissor).await;
    state.instalacoes.encerrar(&id);

    let versao = match resultado {
        Ok(()) => instalador::versao_instalada(&raiz, pronto.pacote).unwrap_or_default(),
        Err(_) if cancel.load(std::sync::atomic::Ordering::Relaxed) => {
            let _ = app.emit("server-event", ServidorEvent::Cancelou { id });
            return Ok(());
        }
        Err(e) => {
            let erro = report(e);
            let _ = app.emit("server-event", ServidorEvent::Falhou { id, erro: erro.clone() });
            return Err(erro);
        }
    };

    // Só cadastramos o que provou estar em disco.
    let conector = instalador::conector(pronto, &raiz).map_err(report)?;
    {
        let mut config = crate::state::trava_estado(&state.config);
        config.upsert(conector);
        let registry = config.registry().map_err(|e| e.to_string())?;
        config.save(&state.config_path).map_err(report)?;
        state.manager.replace_registry(registry);
    }
    let _ = app.emit("server-event", ServidorEvent::Concluiu { id, versao });
    Ok(())
}

#[tauri::command]
pub fn mcp_install_cancel(state: State<'_, AppState>, id: String) -> bool {
    state.instalacoes.cancelar(&id)
}

/// Tira o servidor do cadastro e apaga o pacote. Primeiro o processo, depois o
/// arquivo: o contrário deixaria um cadastro apontando para nada.
#[tauri::command]
pub async fn mcp_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let pronto = instalador::catalogado(&id).map_err(report)?;
    if state.instalacoes.em_curso().contains(&id) {
        return Err(tr("erros.instalacaoEmCurso", &[]));
    }
    if state.manager.connected_ids().contains(&id) {
        state.manager.disconnect(&id).await.map_err(report)?;
    }
    let cancel = state
        .instalacoes
        .iniciar(&id)
        .ok_or_else(|| tr("erros.instalacaoEmCurso", &[]))?;
    let raiz = state.servidores_root.clone();
    let _ = app.emit("server-event", ServidorEvent::Iniciou { id: id.clone(), instalando: false });
    let emissor = {
        let app = app.clone();
        let id = id.clone();
        move |linha: &str| {
            let _ = app.emit(
                "server-event",
                ServidorEvent::Linha { id: id.clone(), texto: linha.to_string() },
            );
        }
    };
    let resultado = instalador::desinstalar(pronto, &raiz, &cancel, emissor).await;
    state.instalacoes.encerrar(&id);
    if let Err(e) = resultado {
        // Cancelar uma remoção não é um erro: o pacote fica como estava e o
        // cadastro também.
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = app.emit("server-event", ServidorEvent::Cancelou { id });
            return Ok(());
        }
        let erro = report(e);
        let _ = app.emit("server-event", ServidorEvent::Falhou { id, erro: erro.clone() });
        return Err(erro);
    }

    let mut config = crate::state::trava_estado(&state.config);
    config.remove(&id);
    let registry = config.registry().map_err(|e| e.to_string())?;
    config.save(&state.config_path).map_err(report)?;
    state.manager.replace_registry(registry);
    let _ = app.emit("server-event", ServidorEvent::Removeu { id });
    Ok(())
}

/// O estado do servidor MCP que o próprio aplicativo publica. Não levanta nada:
/// é o que a tela lê a cada aberto.
#[tauri::command]
pub fn mcp_servidor_estado(state: State<'_, AppState>) -> servidor::Estado {
    state.manager.estado_servidor()
}

/// Abrir a conexão pela tela é o mesmo caminho da ferramenta do agente: o
/// gerente publica, cadastra no `mcp.json` e conecta o cliente do aplicativo.
#[tauri::command]
pub async fn mcp_servidor_publicar(
    state: State<'_, AppState>,
) -> Result<servidor::Estado, String> {
    state.manager.publicar().await.map_err(report)
}

#[tauri::command]
pub async fn mcp_servidor_fechar(state: State<'_, AppState>) -> Result<bool, String> {
    state.manager.despublicar().await.map_err(report)
}

/// O token se copia, não se escreve na tela. Sem esta leitura não há como
/// apontar um cliente externo para o endereço publicado.
#[tauri::command]
pub fn mcp_servidor_token(state: State<'_, AppState>) -> Option<String> {
    state.manager.token_servidor()
}

// ---------------------------------------------------------------------------
// Ponte: o motor local na forma da OpenAI, publicado na placa de retorno.
// ---------------------------------------------------------------------------

/// Onde a porta está de pé, qual modelo ela serve e quantas recusas de estado ela
/// devolveu. O endereço é leitura; nada aqui levanta nada.
#[tauri::command]
pub fn ponte_estado(state: State<'_, AppState>) -> ponte::Estado {
    state.ponte.estado()
}

/// Levantar a porta é o mesmo caminho de publicar o servidor MCP: um ato registrado
/// na folha, com o endereço no lugar do corpo.
#[tauri::command]
pub async fn ponte_publicar(state: State<'_, AppState>) -> Result<ponte::Estado, String> {
    state.ponte.abrir().await.map(|(estado, _)| estado).map_err(report)
}

#[tauri::command]
pub async fn ponte_fechar(state: State<'_, AppState>) -> Result<bool, String> {
    state.ponte.fechar().await.map_err(report)
}

/// O token se copia, não se escreve na tela — o mesmo acordo do servidor MCP. É ele
/// que a rota externa recebe no cabeçalho, e sem esta leitura ninguém apontaria um
/// cliente para a porta.
#[tauri::command]
pub fn ponte_token(state: State<'_, AppState>) -> Option<String> {
    state.ponte.token()
}

// ---------------------------------------------------------------------------
// Rota opencode: o agente de fora gerando na placa do Aether.
// ---------------------------------------------------------------------------

/// Onde a rota está: ausente, quebrado ou pronto, com o binário que ela usaria.
/// A descoberta abre um processo por candidato, por isto é chamada pela tela — não a
/// cada pintura dela.
#[tauri::command]
pub async fn opencode_estado(state: State<'_, AppState>) -> Result<opencode::Descoberta, String> {
    Ok(state.opencode.descobrir().await)
}

/// O servidor filho de pé, se houver. Leitura barata: é o estado do processo que a
/// rota levantou, não uma pergunta ao processo.
#[tauri::command]
pub fn opencode_servindo(state: State<'_, AppState>) -> Option<opencode::Servindo> {
    state.opencode.servindo()
}

/// O que a rota guarda para si: qual braço responde, qual modelo grátis ficou e se há um
/// executável apontado. Nenhum segredo aqui — é escolha, e escolha pode aparecer na tela.
#[tauri::command]
pub fn opencode_preferencias(state: State<'_, AppState>) -> opencode::Preferencias {
    state.opencode.preferencias()
}

/// Escolhe o braço que responde pelos pedidos do `opencode`.
///
/// Grava e responde o estado inteiro, sem levantar nada: trocar de braço é uma decisão,
/// e o filho que atende a ela é levantado pela cadeia — não por um clique que pode
/// demorar o tempo de um modelo de fora responder.
#[tauri::command]
pub fn opencode_braco_escolher(
    state: State<'_, AppState>,
    braco: String,
) -> Result<opencode::Preferencias, String> {
    let Some(escolhido) = opencode::Braco::de_palavra(&braco) else {
        return Err(report(anyhow::anyhow!(tr(
            "erros.opencodeBracoDesconhecido",
            &[("braco", &braco)]
        ))));
    };
    state.opencode.escolher_braco(escolhido).map_err(report)
}

/// Aponta um `opencode` que já existe na máquina. A validação é por versão: a alternativa
/// a um executável que responde é baixar o pacote inteiro.
#[tauri::command]
pub async fn opencode_binario_apontar(
    state: State<'_, AppState>,
    caminho: String,
) -> Result<opencode::Descoberta, String> {
    state.opencode.apontar_binario(&caminho).await.map_err(report)
}

/// A cadeia automática: descobrir, levantar o filho e, no braço grátis, achar um modelo
/// que responda. Instalar fica com `garantir_opencode`, que roda na abertura.
#[tauri::command]
pub async fn opencode_cadeia(state: State<'_, AppState>) -> Result<opencode::Cadeia, String> {
    let ajustes = state.ai.ajustes();
    let janela = state
        .ai
        .janela()
        .unwrap_or_else(|| ajustes.contexto as usize);
    state
        .opencode
        .erguer(
            &state.ponte,
            ajustes.contexto as usize,
            ajustes.max_tokens as usize,
            janela,
        )
        .await
        .map_err(report)
}

/// Instala o pacote na pasta do aplicativo e devolve o que a procura achou depois.
/// As linhas do npm saem em `opencode-event` para a barra de trabalho da tela.
#[tauri::command]
pub async fn opencode_instalar(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<opencode::Descoberta, String> {
    let Some(cancel) = state.instalacoes.iniciar("opencode") else {
        return Err(report(anyhow::anyhow!(tr("erros.opencodeJaRodando", &[]))));
    };
    let maquina = Arc::clone(&state.opencode);
    let instalado = tauri::async_runtime::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| anyhow::anyhow!(e))?;
        runtime.block_on(maquina.instalar(&cancel, {
            let app = app.clone();
            move |linha| {
                let _ = app.emit("opencode-event", linha);
            }
        }))
    })
    .await
    .map_err(|e| report(anyhow::anyhow!(e)))?;
    state.instalacoes.encerrar("opencode");
    instalado.map_err(report)
}

/// Garante o `opencode`: procura e, faltando, instala. Roda na abertura do
/// aplicativo e pelo «Tentar de novo» da faixa; cada fase sai em
/// `opencode-garantia`, inclusive a última, que também é a resposta.
///
/// Partilha a trava de `opencode_instalar`: dois npm na mesma pasta brigam pelo
/// `node_modules`. Com uma instalação já em curso, a resposta é essa fase, e as
/// linhas dela continuam chegando pelo evento.
pub(crate) async fn garantir_opencode(app: AppHandle) -> opencode::Garantia {
    let state = app.state::<AppState>();
    let Some(cancel) = state.instalacoes.iniciar("opencode") else {
        return opencode::Garantia::Instalando { linha: String::new() };
    };
    let maquina = Arc::clone(&state.opencode);
    let avisos = app.clone();
    let fim = tauri::async_runtime::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        match runtime {
            Ok(runtime) => runtime.block_on(maquina.garantir(&cancel, |fase| {
                let _ = avisos.emit(opencode::EVENTO_GARANTIA, &fase);
            })),
            Err(e) => opencode::Garantia::Falhou { erro: e.to_string() },
        }
    })
    .await
    .unwrap_or_else(|e| opencode::Garantia::Falhou { erro: e.to_string() });
    state.instalacoes.encerrar("opencode");
    let _ = app.emit(opencode::EVENTO_GARANTIA, &fim);
    fim
}

#[tauri::command]
pub async fn opencode_garantir(app: AppHandle) -> Result<opencode::Garantia, String> {
    Ok(garantir_opencode(app).await)
}

/// Levanta o `opencode serve` apontado para a ponte, abrindo a ponte antes.
#[tauri::command]
pub async fn opencode_abrir(
    state: State<'_, AppState>,
) -> Result<opencode::Servindo, String> {
    let contexto = state.ai.ajustes().contexto as usize;
    let saida = state.ai.ajustes().max_tokens as usize;
    state
        .opencode
        .abrir(&state.ponte, contexto, saida)
        .await
        .map_err(report)
}

#[tauri::command]
pub async fn opencode_fechar(state: State<'_, AppState>) -> Result<bool, String> {
    state.opencode.fechar().await.map_err(report)
}

/// As últimas linhas que o filho do `opencode` escreveu. É o que a tela mostra quando
/// a rota para: sem isto um processo de fora morre calado e o erro do turno é a única
/// pista — o que nunca bastou para saber por que ele caiu.
#[tauri::command]
pub fn opencode_saida(state: State<'_, AppState>) -> Vec<String> {
    state.opencode.linhas()
}

/// Um turno de verdade pela rota, devolvendo o que o servidor foi dizendo. Existe
/// para a pessoa conferir a cadeia inteira — `opencode` → ponte → placa — sem ter de
/// trocar a conversa do aplicativo de roteador.
#[tauri::command]
pub async fn opencode_perguntar(
    app: AppHandle,
    state: State<'_, AppState>,
    texto: String,
) -> Result<String, String> {
    let janela = state
        .ai
        .janela()
        .unwrap_or_else(|| state.ai.ajustes().contexto as usize);
    let ai_ajustes = state.ai.ajustes();
    // Conferir a cadeia começa por levantar a cadeia. Cobrar a rota já aberta deste
    // comando era pedir à pessoa que abrisse duas portas para provar que uma só
    // funciona — e o turno de verdade já levanta sozinho (o `escalar` faz o mesmo
    // `abrir` antes de `rota`), porque um provedor apontando para porta morta não é
    // resposta, é erro de conexão.
    state
        .opencode
        .abrir(
            &state.ponte,
            ai_ajustes.contexto as usize,
            ai_ajustes.max_tokens as usize,
        )
        .await
        .map_err(report)?;
    let mut rota = state.opencode.rota(janela).map_err(report)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let pedindo = texto.clone();
    let vozes = app.clone();
    let rodado = tauri::async_runtime::spawn_blocking(move || {
        let prompt = crate::ai::engine::Prompt { texto: pedindo, ids: Vec::new() };
        // As escalas do dono, lidas de `geracao.json`. A rota não tem campo por
        // turno para elas — está dito no módulo —, mas um pedido fabricado com
        // números inventados seria pior que um pedido que ao menos nomeia os reais.
        let params = ai_ajustes.amostragem();
        let mut acumulado = String::new();
        let gerada = rota.gerar(
            &prompt,
            &params,
            &[],
            &cancel,
            &mut |emissao| match emissao {
                crate::ai::engine::Emission::Delta(novo) => {
                    acumulado.push_str(&novo);
                    let _ = vozes.emit("opencode-delta", &novo);
                }
                crate::ai::engine::Emission::Replace(novo) => {
                    acumulado = novo.clone();
                    let _ = vozes.emit("opencode-troca", &novo);
                }
            },
        )?;
        Ok::<String, anyhow::Error>(if gerada.text.is_empty() { acumulado } else { gerada.text })
    })
    .await
    .map_err(|e| report(anyhow::anyhow!(e)))?;
    rodado.map_err(report)
}

// ---------------------------------------------------------------------------
// Quem responde: o seletor que decide a fonte do turno
// ---------------------------------------------------------------------------

/// O painel das fontes: as que o turno sabe servir, os cadastrados e a escolha
/// gravada. Nenhum campo leva chave — `ProvedorView` é o que pode cruzar o IPC.
#[tauri::command]
pub fn fonte_painel(state: State<'_, AppState>) -> Result<crate::ai::provedores::Painel, String> {
    let caminho = crate::ai::provedores::arquivo().map_err(report)?;
    Ok(crate::ai::provedores::painel(&caminho, state.ai.ajustes().max_tokens as usize))
}

/// O que a tela manda para cadastrar ou editar um serviço com chave de API.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FonteCadastro {
    /// Vazio cria; um id existente edita.
    #[serde(default)]
    pub id: String,
    pub nome: String,
    pub base: String,
    pub modelo: String,
    pub contexto: usize,
    /// `auto` / `completions` / `chat` / `anthropic`.
    #[serde(default)]
    pub formato: String,
    /// A chave digitada agora. Vazia ao editar mantém a gravada.
    #[serde(default)]
    pub chave: Option<String>,
    /// Passar a responder por ele logo depois de salvar.
    #[serde(default)]
    pub escolher: bool,
}

/// Cadastra (ou edita) um serviço de IA com chave de API — OpenAI, Claude,
/// Gemini, Groq, OpenRouter, um servidor local — e devolve o painel.
///
/// A chave é cifrada (DPAPI) antes de tocar o disco, e nunca volta pela IPC: a
/// tela só fica sabendo que existe uma (`temChave`).
#[tauri::command]
pub fn fonte_salvar(
    state: State<'_, AppState>,
    cadastro: FonteCadastro,
) -> Result<crate::ai::provedores::Painel, String> {
    use crate::ai::provedores::{self, Formato, Provedor};
    let caminho = provedores::arquivo().map_err(report)?;
    let formato = Formato::de_palavra(&cadastro.formato)
        .ok_or_else(|| tr("erros.provedorFormato", &[("formato", &cadastro.formato)]))?;
    let (ajustes, _) = provedores::carregar(&caminho);
    let anterior = (!cadastro.id.is_empty())
        .then(|| ajustes.encontrado(&cadastro.id).cloned())
        .flatten();
    let mut provedor =
        Provedor::novo(&cadastro.nome, &cadastro.base, &cadastro.modelo, cadastro.contexto);
    provedor.formato = formato;
    match &anterior {
        Some(velho) => {
            provedor.id = velho.id.clone();
            provedor.template = velho.template.clone();
            provedor.chave_cifrada = velho.chave_cifrada.clone();
        }
        None if !cadastro.id.is_empty() => {
            return Err(tr("erros.provedorIdAusente", &[("id", &cadastro.id)]));
        }
        None => {}
    }
    if let Some(chave) = cadastro.chave.filter(|c| !c.trim().is_empty()) {
        provedor.chave_clara = Some(chave.trim().to_string());
    }
    provedores::upsert(&caminho, provedor, cadastro.escolher).map_err(report)?;
    Ok(provedores::painel(&caminho, state.ai.ajustes().max_tokens as usize))
}

/// Apaga um serviço cadastrado. Se era ele quem respondia, a placa volta a
/// responder.
#[tauri::command]
pub fn fonte_remover(
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::ai::provedores::Painel, String> {
    let caminho = crate::ai::provedores::arquivo().map_err(report)?;
    crate::ai::provedores::remover(&caminho, &id).map_err(report)?;
    Ok(crate::ai::provedores::painel(&caminho, state.ai.ajustes().max_tokens as usize))
}

/// O que a tela lê dos plugins de agente: os manifestos válidos, na ordem das
/// pastas, e as pastas quebradas com o motivo de cada uma. Nenhum campo leva
/// cifra nem chave — o manifesto é escolha, e escolha pode aparecer na tela.
#[tauri::command]
pub fn plugin_listar() -> Result<crate::plugins::Colecao, String> {
    Ok(crate::plugins::listar())
}

/// Escolhe quem responde o turno e grava a escolha.
///
/// É ato, e não preferência de tela: depois daqui os pedidos saem por outra porta.
/// A folha registra as duas pontas — o antes e o depois — porque a pergunta que
/// alguém faz meses depois é justamente «para onde foram as conversas daquele dia».
///
/// Escolhendo o `opencode`, a cadeia roda em seguida: descobrir, levantar o filho e, no
/// braço grátis, achar um modelo que responda. A escolha fica gravada mesmo se a cadeia
/// falhar — o que a tela mostra depois é o estado real da rota, e o turno seguinte tem
/// de poder funcionar sem alguém ter de escolher de novo.
#[tauri::command]
pub async fn fonte_escolher(
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::ai::provedores::Painel, String> {
    let caminho = crate::ai::provedores::arquivo().map_err(report)?;
    let resposta = state.ai.ajustes().max_tokens as usize;
    let antes = crate::ai::provedores::painel(&caminho, resposta).ativo;
    let inicio = Instant::now();
    let escolhido = crate::ai::provedores::escolher(&caminho, &id).map_err(report)?;
    let mut argumentos = serde_json::Map::new();
    argumentos.insert("antes".into(), serde_json::Value::String(antes));
    argumentos.insert("depois".into(), serde_json::Value::String(escolhido.ativo.clone()));
    let mut entrada = crate::registro::Entrada::abrir(
        "aether",
        "quem_responde",
        ToolEffect::Mutating,
        AgentMode::Default,
        crate::registro::Veredicto::Aprovada,
        None,
        &argumentos,
    );
    entrada.fechar(inicio.elapsed().as_millis() as u64, true, None);
    let _ = state.manager.registro().registrar(&entrada);
    if escolhido.ativo == crate::ai::provedores::OPENCODE {
        // O resultado da cadeia não é devolvido aqui de propósito: a tela o lê pelas
        // leituras de sempre (`opencode_estado`, `opencode_servindo`), e um erro de filho
        // não pode fazer a escolha gravada parecer recusada.
        let ajustes = state.ai.ajustes();
        let janela = state
            .ai
            .janela()
            .unwrap_or_else(|| ajustes.contexto as usize);
        let _ = state
            .opencode
            .erguer(&state.ponte, ajustes.contexto as usize, resposta, janela)
            .await;
    }
    Ok(crate::ai::provedores::painel(&caminho, resposta))
}

// ---------------------------------------------------------------------------
// Bancos de dados: o cadastro que a tela edita e o que as ferramentas cobram.
// ---------------------------------------------------------------------------

/// Uma conexão como a tela a vê: sem senha, nem cifra — `temSenha` diz apenas
/// que existe uma guardada. É o que a lista mostra e o que o formulário de
/// edição recebe de volta; a cifra nunca atravessa a fronteira de novo.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConexaoView {
    pub id: String,
    pub nome: String,
    pub tipo: String,
    pub host: String,
    pub porta: Option<u16>,
    pub usuario: String,
    pub banco: String,
    pub arquivo: String,
    pub tem_senha: bool,
    pub limite_linhas: u32,
    /// O prazo que o dono pediu, em segundos. `null` é sem prazo, e a tela
    /// mostra isso: o padrão não é um número escondido.
    pub prazo_segundos: Option<u32>,
    pub sql_livre: bool,
    /// Se o canal desta conexão é conferido. A tela mostra o estado porque o
    /// motor obedece a ele — sem este campo o interruptor não existiria.
    pub tls_verificado: bool,
    pub fontes: BTreeMap<String, crate::bancos::config::Fonte>,
}

fn vista_conexoes(config: &crate::bancos::config::Config) -> Vec<ConexaoView> {
    config
        .conexoes
        .iter()
        .map(|c| ConexaoView {
            id: c.id.clone(),
            nome: c.nome.clone(),
            tipo: c.tipo.rotulo().to_string(),
            host: c.host.clone(),
            porta: c.porta,
            usuario: c.usuario.clone(),
            banco: c.banco.clone(),
            arquivo: c.arquivo.clone(),
            tem_senha: c.senha_cifrada.as_ref().is_some_and(|s| !s.is_empty()),
            limite_linhas: c.limite_linhas,
            prazo_segundos: c.prazo_segundos,
            sql_livre: c.sql_livre,
            tls_verificado: c.tls_verificado,
            fontes: c.fontes.clone(),
        })
        .collect()
}

#[tauri::command]
pub fn bancos_listar(state: State<'_, AppState>) -> Result<Vec<ConexaoView>, String> {
    let config = crate::bancos::config::Config::load(&state.bancos_path).map_err(report)?;
    Ok(vista_conexoes(&config))
}

/// Salvar é o ato do dono: validar, cifrar a senha que chegou em claro e gravar.
/// A senha nunca volta para a tela — numa edição vazia vale a que já está.
#[tauri::command]
pub fn bancos_salvar(
    state: State<'_, AppState>,
    conexao: crate::bancos::config::Conexao,
    senha: Option<String>,
) -> Result<Vec<ConexaoView>, String> {
    let mut config = crate::bancos::config::Config::load(&state.bancos_path).map_err(report)?;
    let mut entrada = conexao;
    entrada.senha_clara = senha;
    config.upsert(&mut entrada).map_err(report)?;
    config.save(&state.bancos_path).map_err(report)?;
    Ok(vista_conexoes(&config))
}

#[tauri::command]
pub fn bancos_remover(state: State<'_, AppState>, id: String) -> Result<Vec<ConexaoView>, String> {
    let mut config = crate::bancos::config::Config::load(&state.bancos_path).map_err(report)?;
    config.remover(&id);
    config.save(&state.bancos_path).map_err(report)?;
    Ok(vista_conexoes(&config))
}

/// Descobrir é um ato do dono pela tela: abre o banco de verdade e lista todas
/// as tabelas, inclusive as que ainda não estão expostas — é desta lista que o
/// dono escolhe o que o modelo pode ver. Sem política aqui: a política é o que
/// se salva depois, e é o conector que a cobra na chamada.
#[tauri::command]
pub async fn bancos_descobrir(
    state: State<'_, AppState>,
    conexao: crate::bancos::config::Conexao,
    senha: Option<String>,
) -> Result<Vec<String>, String> {
    let caminho = state.bancos_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut entrada = conexao;
        if let Some(clara) = senha.filter(|s| !s.is_empty()) {
            entrada.senha_cifrada =
                Some(crate::bancos::sigilo::cifrar(&clara).map_err(report)?);
        } else if entrada.senha_cifrada.is_none() {
            // Edição sem senha nova: o que está cifrado e salvo é o que vale.
            let salvo = crate::bancos::config::Config::load(&caminho).map_err(report)?;
            let velha = salvo.conexoes.iter().find(|c| {
                if entrada.id.trim().is_empty() {
                    c.nome.eq_ignore_ascii_case(entrada.nome.trim())
                } else {
                    c.id == entrada.id
                }
            });
            if let Some(velha) = velha {
                entrada.senha_cifrada = velha.senha_cifrada.clone();
            }
        }
        let mut motor = crate::bancos::motor::abrir(&entrada).map_err(report)?;
        motor.fontes().map_err(report)
    })
    .await
    .map_err(|e| report(anyhow::anyhow!("{e}")))?
}

/// Trocar o idioma remonta o cadastro e o catálogo embutido: o nome e a
/// descrição que o modelo lê passam a vir na língua que o usuário escolheu.
#[tauri::command]
pub fn set_locale(state: State<'_, AppState>, id: String) -> Result<String, String> {
    if !idiomas::definir(&id) {
        return Err(tr("erros.idiomaDesconhecido", &[("id", &id)]));
    }
    let registry = {
        let config = crate::state::trava_estado(&state.config);
        config.registry().map_err(|e| e.to_string())?
    };
    state.manager.replace_registry(registry);
    state.manager.recarregar_embutido();

    let mut history = session::trava_historico(&state.ai.history);
    if let Some(primeira) = history.first_mut() && primeira.role == "system" {
        primeira.content = session::system_prompt();
    }
    Ok(idiomas::atual())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub models: Vec<ModelStatus>,
    pub vision_model: ModelStatus,
    pub loaded: Option<String>,
    /// Onde o modelo carregado roda: placa ou CPU, com o motivo da troca. É
    /// estado, não explicação — a interface mostra a placa, não um parágrafo.
    pub acelerador: Option<crate::ai::Acelerador>,
    /// As escalas que valem no próximo turno, lidas do disco pelo motor.
    pub ajustes: geracao::Ajustes,
    /// A janela que o backend aceitou para o modelo em memória — não a que foi
    /// pedida. Sem modelo, sem número.
    pub janela: Option<usize>,
    pub busy: bool,
    pub turns: usize,
    pub downloading: Vec<String>,
    /// O runtime nativo: sem ele o modelo baixa e não carrega. A tela mostra o
    /// que falta em vez de deixar o usuário descobrir no erro do motor.
    pub runtime: Vec<runtime::EstadoPacote>,
    /// Quem responde o turno: `local`, `opencode` ou o id do cadastrado escolhido.
    /// É o mesmo cadastro que o turno lê — a tela não anuncia um caminho que o
    /// pedido não segue.
    pub fonte: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLibrarySettings {
    pub active_root: String,
    pub next_root: String,
    pub restart_required: bool,
}

#[tauri::command]
pub fn model_library_settings(
    state: State<'_, AppState>,
) -> Result<ModelLibrarySettings, String> {
    let active_root = state.ai.models_root.display().to_string();
    let next = crate::ai::biblioteca::carregar(
        &state.models_root_config_path,
        &state.ai.models_root,
    )
    .map_err(report)?;
    let next_root = next.display().to_string();
    Ok(ModelLibrarySettings {
        restart_required: active_root != next_root,
        active_root,
        next_root,
    })
}

#[tauri::command]
pub fn model_library_set(
    state: State<'_, AppState>,
    path: String,
) -> Result<ModelLibrarySettings, String> {
    crate::ai::biblioteca::salvar(
        &state.models_root_config_path,
        Path::new(&path),
    )
    .map_err(report)?;
    model_library_settings(state)
}

#[tauri::command]
pub fn ai_status(state: State<'_, AppState>) -> AiStatus {
    let ai = &state.ai;
    let cadastro = crate::ai::provedores::arquivo()
        .map(|c| crate::ai::provedores::carregar(&c).0)
        .unwrap_or_default();
    AiStatus {
        models: catalog::all_status(&ai.models_root),
        vision_model: catalog::status(&ai.models_root, catalog::find_visao()),
        loaded: ai.loaded_id(),
        acelerador: ai.acelerador(),
        ajustes: ai.ajustes(),
        janela: ai.janela(),
        busy: ai.is_busy(),
        turns: session::trava_historico(&ai.history).len(),
        downloading: ai.downloading(),
        runtime: runtime::estado(&ai.dlls),
        fonte: fonte_do_cadastro(&cadastro),
    }
}

/// A palavra que a tela e a folha guardam como «quem respondeu»: a escolha
/// gravada, e o id do plugin quando a escolha cita um manifesto válido que a
/// placa não sabe servir — para ela, um id que não está na lista é a placa.
fn fonte_do_cadastro(cadastro: &crate::ai::provedores::Ajustes) -> String {
    let escolha = cadastro.escolha();
    match escolha {
        Fonte::Local if crate::plugins::tem(&cadastro.ativo) => cadastro.ativo.clone(),
        _ => escolha.id().to_string(),
    }
}

#[tauri::command]
pub fn vision_model_status(state: State<'_, AppState>) -> ModelStatus {
    catalog::status(&state.ai.models_root, catalog::find_visao())
}

/// Analisa imagens sem rede e devolve texto para ser incorporado à mensagem
/// enviada ao modelo de conversa que já está ativo.
#[tauri::command]
pub async fn vision_local_descrever(
    app: AppHandle,
    state: State<'_, AppState>,
    imagens: Vec<String>,
    pergunta: String,
) -> Result<String, String> {
    let ai = Arc::clone(&state.ai);
    if !catalog::status(&ai.models_root, catalog::find_visao()).complete {
        return Err(tr(
            "erros.modeloIncompleto",
            &[("nome", catalog::find_visao().display)],
        ));
    }

    let runtime_instalado = runtime::estado(&ai.dlls)
        .into_iter()
        .find(|pacote| pacote.id == "llama-cpp")
        .is_some_and(|pacote| pacote.completo);
    if !runtime_instalado {
        let cancel = {
            let mut job = crate::state::trava_estado(&state.runtime_job);
            if job.is_some() {
                return Err(tr("erros.runtimeEmCurso", &[]));
            }
            let novo = Arc::new(AtomicBool::new(false));
            *job = Some(Arc::clone(&novo));
            novo
        };
        let destino = state.runtime_dir.clone();
        let emit = {
            let app = app.clone();
            move |evento: runtime::Evento| {
                let _ = app.emit("runtime-evento", &evento);
            }
        };
        let resultado = runtime::instalar(
            &destino,
            &["llama-cpp".to_string()],
            &cancel,
            emit,
        )
        .await;
        *crate::state::trava_estado(&app.state::<AppState>().runtime_job) = None;
        resultado.map_err(report)?;
        let pronto = runtime::estado(&ai.dlls)
            .into_iter()
            .find(|pacote| pacote.id == "llama-cpp")
            .is_some_and(|pacote| pacote.completo);
        if !pronto {
            return Err(tr("erros.runtimeMultimodalAusente", &[]));
        }
    }

    let runtime_dirs = ai.dlls.clone();
    let models_root = ai.models_root.clone();
    tokio::task::spawn_blocking(move || {
        crate::ai::visao_local::descrever(&runtime_dirs, &models_root, &imagens, &pergunta)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(report)
}

/// Grava as escalas de geração e devolve o que valeu depois da faixa. A tela
/// mostra o número que o núcleo vai usar, não o número que o cursor marcou.
#[tauri::command]
pub fn ai_ajustar(state: State<'_, AppState>, ajustes: geracao::Ajustes) -> Result<geracao::Ajustes, String> {
    state.ai.ajustar(ajustes).map_err(report)
}

/// Inicia o download e devolve imediatamente: o progresso chega por evento, e a
/// UI não pode ficar presa num invoke de vários gigabytes.
#[tauri::command]
pub async fn model_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let spec = catalog::find(&id)
        .ok_or_else(|| tr("erros.modeloNaoCatalogado", &[("id", &id)]))?;
    let ai = Arc::clone(&state.ai);
    // O volume responde antes de o primeiro byte sair da máquina: uma remessa de
    // dezenas de gigabytes que morre por disco cheio no fim não perde só a espera,
    // perde também o `.part` que ela mesma escreveu. Sem medição — fora do Windows
    // — não há conta, e a ausência não vira recusa.
    if let Some((livre, precisa)) = download::recusa_de_remessa(
        &ai.models_root,
        spec,
        local::sistema::espaco_livre(&ai.models_root),
    ) {
        return Err(tr(
            "erros.discoCurto",
            &[
                ("nome", spec.display),
                ("livre", &crate::ai::alojamento::gibs(livre)),
                ("precisa", &crate::ai::alojamento::gibs(precisa)),
            ],
        ));
    }
    let remessa = ai.begin_download(&id, spec.dir).map_err(|recusa| match recusa {
        state::Recusa::EmCurso => tr("erros.modeloBaixando", &[]),
        state::Recusa::Pasta { por } => tr("erros.pastaEmCurso", &[("nome", &por)]),
    })?;
    let root = ai.models_root.clone();
    let done = Arc::clone(&ai);
    let job_id = id.clone();
    tauri::async_runtime::spawn(async move {
        let cancel = remessa.cancel();
        let emit = {
            let app = app.clone();
            move |event: download::DownloadEvent| {
                let _ = app.emit("model-event", &event);
            }
        };
        let outcome = download::fetch(spec, &root, &cancel, emit.clone()).await;
        // O disco mudou: o cartão da biblioteca (bytes do peso e do `.part`,
        // arquivos de apoio) e a ficha do roteador são os dois caches que medem
        // este modelo. Cada um é assinado e cairia sozinho na próxima leitura,
        // mas este é o ponto em que a verdade muda — e invalidação tem de estar
        // visível onde a escrita acontece, não depender de quem lembra. O
        // cabeçalho GGUF não tem cache próprio: ver a razão medida na doc de
        // `cabecalho::ler`.
        catalog::invalidar(&root, spec);
        done.descartar_ficha(spec);
        // A pasta volta a estar livre antes do evento terminal: a `refresh` que a
        // tela faz ao receber `done`/`failed` leria o slot ainda ocupado e
        // recusaria a tentativa que o usuário faz a seguir. Se este corpo morrer
        // por panic no meio, o `Drop` da remessa devolve a pasta do mesmo jeito —
        // é por isso que ela não é mais um `end_download` que alguém precisa
        // lembrar de chamar em cada saída.
        remessa.concluir();
        match outcome {
            Ok(()) => {}
            // O flag é a prova de que foi o usuário que parou, não uma falha de
            // rede: o `.part` fica em disco e a próxima tentativa continua.
            Err(_) if cancel.load(std::sync::atomic::Ordering::Relaxed) => {
                emit(download::DownloadEvent::Cancelled { id: job_id });
            }
            Err(error) => {
                emit(download::DownloadEvent::Failed { id: job_id, error: report(error) });
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub fn model_download_cancel(state: State<'_, AppState>, id: String) -> bool {
    state.ai.cancel_download(&id)
}

/// Apagar um modelo solta o codificador — que a varredura da memória segura
/// minutos inteiros — e risca gigabytes do disco. Nada disso é trabalho para a
/// thread que desenha: prender ela é prender a janela inteira, como em
/// `memoria_buscar`.
#[tauri::command]
pub async fn model_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let spec = catalog::find(&id)
        .ok_or_else(|| tr("erros.modeloNaoCatalogado", &[("id", &id)]))?;
    let ai = Arc::clone(&state.ai);
    let custodio = Arc::clone(&state.memoria);
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<()> {
        if ai.downloading().contains(&id) {
            anyhow::bail!(tr("erros.canceleDownload", &[]));
        }
        ai.unload(&id)?;
        // Um codificador em uso prende o `.gguf`: no Windows um arquivo mapeado não
        // sai do disco, e o llama.cpp mapeia. Solta a memória antes de apagar.
        custodio.soltar(&id)?;
        download::remove_weights(&ai.models_root, spec)?;
        // O peso saiu do disco e os dois caches que o medem não podem continuar
        // dizendo que ele está lá: mesmo motivo e mesmo lugar de
        // `model_download`.
        catalog::invalidar(&ai.models_root, spec);
        ai.descartar_ficha(spec);
        // O peso saiu do disco: um pino apontando para ele faria o próximo turno
        // falhar por escolha de um modelo que não existe mais.
        if ai.ajustes().modelo == spec.id {
            let ajustes = geracao::Ajustes { modelo: String::new(), ..ai.ajustes() };
            ai.ajustar(ajustes)?;
        }
        if custodio.ajustes().modelo == spec.id {
            let ajustes =
                memoria::Ajustes { modelo: String::new(), ..custodio.ajustes() };
            custodio.ajustar(ajustes)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| tr("erros.remocaoNaoTerminou", &[("detalhe", &e.to_string())]))?
    .map_err(report)
}

/// Carrega os pesos em memória e fixa o modelo: "Usar" é uma escolha do dono,
/// e escolha que o roteador atropela no próximo turno não é uma escolha. A
/// decisão vai para `geracao.json` e sobrevive à reinicialização.
#[tauri::command]
pub async fn model_load(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let spec = catalog::find(&id)
        .ok_or_else(|| tr("erros.modeloNaoCatalogado", &[("id", &id)]))?;
    let status = catalog::status(&state.ai.models_root, spec);
    if !status.complete {
        return Err(tr("erros.modeloIncompleto", &[("nome", spec.display)]));
    }
    if spec.genero == catalog::Genero::Visao {
        return Err(tr("erros.modeloSomenteVisao", &[("nome", spec.display)]));
    }
    let display = spec.display.to_string();
    // "Usar" num codificador não pode fixá-lo como cérebro da conversa: ele
    // produz vetor e não diz uma palavra. O que ele passa a ser é o modelo da
    // memória, e a escolha vai para `rag.json`. O aquecimento carrega os pesos
    // agora, para a primeira busca não pagar a carga sozinha.
    if spec.genero == catalog::Genero::Embeddings {
        let memoria = Arc::clone(&state.memoria);
        let ajustes = memoria::Ajustes { modelo: spec.id.to_string(), ..memoria.ajustes() };
        tauri::async_runtime::spawn_blocking(move || {
            memoria.ajustar(ajustes)?;
            memoria.aquecer()
        })
        .await
        .map_err(|e| tr("erros.cargaNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)?;
        return Ok(display);
    }
    let ai = Arc::clone(&state.ai);
    tauri::async_runtime::spawn_blocking(move || ai.preload(spec))
        .await
        .map_err(|e| tr("erros.cargaNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)?;
    let fixar = Arc::clone(&state.ai);
    let ajustes = geracao::Ajustes { modelo: spec.id.to_string(), ..fixar.ajustes() };
    fixar.ajustar(ajustes).map_err(report)?;
    Ok(display)
}

/// Solta o modelo: volta ao roteador, que decide por complexidade e RAM medida.
#[tauri::command]
pub fn model_solto(state: State<'_, AppState>) -> Result<geracao::Ajustes, String> {
    let ajustes = geracao::Ajustes { modelo: String::new(), ..state.ai.ajustes() };
    state.ai.ajustar(ajustes).map_err(report)
}

#[tauri::command]
pub async fn chat_reset(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(turno) = state.ai.active_turn() {
        state.ai.request_cancel(turno.id);
        state.manager.cancel_turn(turno.id);
        // O comando é async justamente para esperar sem prender a thread da janela.
        // Só depois de o turno soltar o motor é seguro apagar o que ele ainda usava.
        state.ai.wait_stopped(turno.id).await;
    }
    state
        .ai
        .troca_exclusiva(|| {
            session::trava_historico(&state.ai.history).clear();
            *session::trava_resumo(&state.ai.resumo) = None;
            // Limpa o buffer antes de tocar o motor: `esquecer_ou_adia` nunca recusa, e a
            // conversa na tela tem de dizer o mesmo que o arquivo no instante em que a
            // pessoa vê a lista vazia. O KV vazio é o que o próximo `acquire` paga.
            state.ai.esquecer_ou_adia(None);
            // O arquivo tem de dizer o mesmo que o buffer vivo: uma conversa limpa na
            // tela e cheia no disco voltaria cheia no próximo arranque.
            if let Some(id) = state.conversas.estado().ativa {
                state.conversas.gravar(&id, &[], None)?;
                // E limpar na tela tem de limpar na memória pelo mesmo motivo do
                // apagar: o texto que não está mais em lugar nenhum não pode ser o
                // que o índice responde para outra janela.
                let _ = state.memoria.esquecer_conversa(&id);
            }
            Ok(())
        })
        .map_err(report)
}

#[tauri::command]
pub fn chat_cancel(state: State<'_, AppState>) {
    if let Some(turno) = state.ai.active_turn() {
        state.ai.request_cancel(turno.id);
        state.manager.cancel_turn(turno.id);
    }
}

// ─── Conversas salvas ─────────────────────────────────────────────────────────

#[tauri::command]
pub fn conversas_listar(state: State<'_, AppState>) -> conversas::Estado {
    state.conversas.estado()
}

/// Uma conversa nova. Se a ativa ainda não tem mensagem, ela já é nova: criar
/// outra deixaria uma vazia na lista a cada clique. A troca inteira corre com o
/// lugar do turno reservado (`troca_exclusiva`): um turno que começasse no meio
/// dela disputaria o mesmo KV e o mesmo histórico, e o comando síncrono não pode
/// esperar o lock do motor — ele corre na thread da janela.
#[tauri::command]
pub fn conversa_nova(state: State<'_, AppState>) -> Result<conversas::Estado, String> {
    state
        .ai
        .troca_exclusiva(|| {
            let estado = state.conversas.estado();
            let vazia = estado
                .ativa
                .as_ref()
                .and_then(|id| estado.conversas.iter().find(|f| &f.id == id))
                .map(|f| f.mensagens == 0)
                .unwrap_or(false);
            if !vazia {
                state.conversas.criar()?;
            }
            // O disco primeiro porque é o passo que pode falhar; o KV depois porque não
            // falha mais. A placa em carga recusava este clique — medido às
            // 01:22:56 com a folha subindo de 40,5 para 718 MiB: barra de 405 ms e nenhuma
            // conversa nova. A dívida vai para o `acquire`.
            state.ai.esquecer_ou_adia(None);
            session::trava_historico(&state.ai.history).clear();
            *session::trava_resumo(&state.ai.resumo) = None;
            Ok(state.conversas.estado())
        })
        .map_err(report)
}

/// Cria uma conversa para a lista sem deslocar o buffer que um turno está
/// usando. A criação em segundo plano é só um arquivo vazio e não toca o motor.
#[tauri::command]
pub fn conversa_criar_em_fundo(state: State<'_, AppState>) -> Result<conversas::Ficha, String> {
    state.conversas.criar_sem_ativar().map_err(report)
}

/// Troca a conversa ativa: o histórico do arquivo entra no buffer vivo, com o
/// resumo que pertence a ele, e o motor esquece o KV — porque o cache da
/// conversa anterior não é prefixo desta. Tudo sob a reserva do turno: abrir no
/// meio de uma geração substituiria o histórico que o turno está escrevendo, e
/// esperar o lock do motor prenderia a thread da janela o turno inteiro.
#[tauri::command]
pub fn conversa_abrir(state: State<'_, AppState>, id: String) -> Result<Vec<ChatMessage>, String> {
    state
        .ai
        .troca_exclusiva(|| {
            // Abre primeiro, desloca depois: `abrir` é o passo que pode falhar (conversa que
            // não está no índice), a carga em curso não é — a limpeza do KV fica marcada e o
            // `acquire` a paga. Medido às 01:27:10, com a placa em 2 574,9 MiB: o clique numa
            // conversa da lista devolvia a barra de recusa 407 ms depois
            // (`scratch/_29_irmas_abrir_fria.log:5`), e o gesto tinha de ser repetido.
            let aberta = state.conversas.abrir(&id)?;
            state.ai.esquecer_ou_adia(Some(&id));
            *session::trava_historico(&state.ai.history) = aberta.mensagens.clone();
            *session::trava_resumo(&state.ai.resumo) = aberta.resumo.clone();
            Ok(aberta.mensagens)
        })
        .map_err(report)
}

/// Lê uma conversa sem trocar o buffer do motor. A navegação pode acompanhar
/// outros chats enquanto o turno ativo continua escrevendo no seu próprio.
#[tauri::command]
pub fn conversa_ler(state: State<'_, AppState>, id: String) -> Result<Vec<ChatMessage>, String> {
    state
        .conversas
        .ler(&id)
        .map(|aberta| aberta.mensagens)
        .map_err(report)
}

#[tauri::command]
pub fn conversa_renomear(
    state: State<'_, AppState>,
    id: String,
    titulo: String,
) -> Result<conversas::Ficha, String> {
    state.conversas.renomear(&id, &titulo).map_err(report)
}

/// Apagar uma conversa tira o arquivo, o buffer vivo e a **lembrança** dela. As
/// três pontas, porque as duas primeiras sem a terceira deixariam o texto
/// vectorizado respondendo em outras janelas: o índice é compartilhado, e ele não
/// sabe que conversa é apagada até alguém dizer.
///
/// Async de propósito: a regravação do índice é um arquivo de dezenas de
/// megabytes, e um comando síncrono faria esse trabalho na thread da janela — o
/// clique congelaria a tela exatamente enquanto ela espera a lista nova.
#[tauri::command]
pub async fn conversa_apagar(
    state: State<'_, AppState>,
    id: String,
) -> Result<conversas::Estado, String> {
    state
        .ai
        .troca_exclusiva(|| {
            let era_ativa = state.conversas.estado().ativa.as_deref() == Some(id.as_str());
            state.conversas.apagar(&id)?;
            if era_ativa {
                // O arquivo sai primeiro: apagar é a promessa que tem de valer mesmo com a
                // placa em carga, e o cache que apontava para ele fica devendo ao `acquire`.
                // Recusar aqui perdia o toque duplo da pessoa inteiro.
                state.ai.esquecer_ou_adia(None);
                session::trava_historico(&state.ai.history).clear();
                *session::trava_resumo(&state.ai.resumo) = None;
            }
            // Depois do arquivo: apagar é a promessa que tem de valer mesmo se o
            // índice estiver ocupado ou o disco recusar a regravação. O motivo da
            // regravação que não foi fica na tela de memória, onde os outros erros
            // dela já aparecem; o próximo turno, ou a varredura que estiver em
            // curso, re-apaga.
            let _ = state.memoria.esquecer_conversa(&id);
            Ok(state.conversas.estado())
        })
        .map_err(report)
}

/// Texto que o modelo recebe de uma ferramenta. Só o conteúdo textual: imagem e
/// áudio não significam nada para um modelo de texto, e inventar uma descrição
/// deles seria exatamente o tipo de resultado falso que o produto proíbe.
fn result_text(result: &CallToolResult) -> String {
    let mut out = String::new();
    for block in &result.content {
        if let Some(text) = block.as_text() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&text.text);
        }
    }
    if out.is_empty() {
        serde_json::to_string(result).unwrap_or_else(|_| tr("erros.semConteudoTextual", &[]))
    } else {
        out
    }
}

#[tauri::command]
pub async fn chat_send(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
    ide: Option<crate::ide::contexto::Contexto>,
) -> Result<TurnOutcome, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(tr("erros.pedidoVazio", &[]));
    }
    let ai = Arc::clone(&state.ai);
    let Some(reserva) = ai.reservar_dono() else {
        return Err(tr("erros.turnoEmAndamento", &[]));
    };
    // A conversa tem de existir antes do turno: é nela que este histórico fica,
    // e um pedido sem conversa seria um pedido perdido ao fechar a janela.
    let id = state.conversas.garantir().map_err(report)?;
    // O buffer volta a ser da conversa que a pessoa está usando. Um turno de
    // agente ou de tarefa trocou o histórico para a conversa dele no meio-tempo,
    // e escrever o pedido da pessoa ali dentro gravaria a frase dela no arquivo
    // errado. Sendo a mesma conversa, não custa nada: o prefixo fica na placa.
    // E a placa ocupada não devolve mais recusa aqui — media-se `erros.motorOcupado`
    // no clique quando a tecla ainda estava carregando os pesos; a limpeza do KV
    // é que espera, dentro do `acquire` do turno.
    ai.assumir_conversa(&state.conversas, &id).map_err(report)?;
    let voz = Arc::clone(&state.voz);
    let app_fala = app.clone();
    let joined = lancar_turno(
        app,
        ai,
        Arc::clone(&state.manager),
        Arc::clone(&state.memoria),
        Arc::clone(&state.pastas),
        Arc::clone(&state.conversas),
        state.derrame_path.clone(),
        state.compactacoes_path.clone(),
        Arc::clone(&state.ponte),
        Arc::clone(&state.opencode),
        id,
        text,
        ide,
        reserva,
    )
    .await;
    let resultado =
        joined.map_err(|e| tr("erros.turnoNaoTerminou", &[("detalhe", &e.to_string())]))?;

    // Ler a resposta é escolha do usuário, e o pedido de fala é barato: entra na
    // fila e sai no ritmo do alto-falante. Um erro de voz não pode estragar um
    // turno que deu certo — ele vira evento, e a tela mostra.
    if let Ok(desfecho) = &resultado && voz.ajustes().auto_falar {
        if let Err(erro) = voz.dizer(&desfecho.text) {
            let _ = app_fala.emit(
                "voz-evento",
                VozEvento::Falhou {
                    id: voz.ajustes().modelo_fala,
                    erro,
                },
            );
        }
    }
    resultado
}

/// O painel da fila de tarefas, para a faixa da interface. Pendentes na ordem
/// de chegada e a corrente, se houver — os mesmos números que os eventos dizem
/// ter mudado.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PainelTarefas {
    pub pendentes: Vec<crate::tarefas::Tarefa>,
    pub correndo: Option<crate::tarefas::Tarefa>,
}

/// O pedido que entra na fila agora e corre quando o slot do motor libera. A
/// barra da interface não prende: a resposta é um evento, e o par
/// pedido/resposta é gravado na conversa pelo mesmo `lancar_turno` do chat.
/// Um modelo ausente não é recusa aqui — a fila é o lugar honesto para o
/// trabalho esperar, e a falha do turno é o que o evento `concluida` conta.
#[tauri::command]
pub fn chat_tarefa(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<crate::tarefas::Tarefa, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(tr("erros.pedidoVazio", &[]));
    }
    let tarefa = state.tarefas.enviar(text, crate::agenda::agora_ms());
    let _ = app.emit(
        "tarefa-evento",
        &crate::tarefas::Evento::Enfileirada {
            id: tarefa.id.clone(),
            texto: tarefa.texto.clone(),
            criada_ms: tarefa.criada_ms,
            total: state.tarefas.pendentes().len(),
        },
    );
    Ok(tarefa)
}

#[tauri::command]
pub fn tarefas_listar(state: State<'_, AppState>) -> PainelTarefas {
    PainelTarefas {
        pendentes: state.tarefas.pendentes(),
        correndo: state.tarefas.correndo(),
    }
}

/// A remoção só alcança a fila: a corrente é um turno rodando, e quem para um
/// turno é o `chat_cancel` que a tela já conhece — um segundo cancelador seria
/// um segundo acordo sobre quem solta o slot.
#[tauri::command]
pub fn tarefa_remover(app: AppHandle, state: State<'_, AppState>, id: String) -> PainelTarefas {
    if state.tarefas.remover(&id) {
        let _ = app.emit(
            "tarefa-evento",
            &crate::tarefas::Evento::Removida {
                id,
                total: state.tarefas.pendentes().len(),
            },
        );
    }
    PainelTarefas {
        pendentes: state.tarefas.pendentes(),
        correndo: state.tarefas.correndo(),
    }
}

/// O painel dos agentes de fundo: cada ficha como o registro do aplicativo a
/// devolve. O estado chega em palavra de máquina e a tela traduz, pela mesma
/// razão do cartão da agenda.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PainelAgentes {
    pub itens: Vec<crate::local::vista::AgenteCartao>,
}

#[tauri::command]
pub fn agentes_listar() -> PainelAgentes {
    PainelAgentes { itens: crate::agentes::listagem() }
}

/// Parar um agente pela tela. É a mesma função que a ferramenta chama — uma
/// segunda porta de parada seria um segundo acordo sobre quem solta o turno em
/// curso, e o turno tem um dono só.
#[tauri::command]
pub fn agente_parar(id: String) -> Result<PainelAgentes, String> {
    crate::agentes::parar_pelo_id(&id).map_err(report)?;
    Ok(agentes_listar())
}

#[tauri::command]
pub fn agente_pausar(id: String) -> Result<PainelAgentes, String> {
    crate::agentes::pausar_pelo_id(&id).map_err(report)?;
    Ok(agentes_listar())
}

#[tauri::command]
pub fn agente_retomar(id: String) -> Result<PainelAgentes, String> {
    crate::agentes::retomar_pelo_id(&id).map_err(report)?;
    Ok(agentes_listar())
}

/// Tirar um agente da lista. A conversa dele fica: apagá-la é decisão que se toma
/// na lista de conversas.
#[tauri::command]
pub fn agente_remover(id: String) -> Result<PainelAgentes, String> {
    crate::agentes::remover_pelo_id(&id).map_err(report)?;
    Ok(agentes_listar())
}

/// O corpo de um turno: a identidade publicada antes de qualquer trabalho e o
/// trabalho movido para um `spawn_blocking` que é dono da reserva. Chamado pelo
/// pedido digitado, pelo que a agenda dispara e pelo que a fila de tarefas
/// drena — os três são o mesmo turno, e uma segunda cópia do corpo seria um
/// segundo acordo sobre quando a conversa é gravada.
pub(crate) fn lancar_turno(
    app: AppHandle,
    ai: Arc<AiRuntime>,
    manager: Arc<McpManager>,
    memoria: Arc<Custodio>,
    pastas: Arc<RwLock<Pastas>>,
    conversas: Arc<conversas::Conversas>,
    derrame: std::path::PathBuf,
    compactacoes: std::path::PathBuf,
    ponte: Arc<crate::ai::ponte::Ponte>,
    opencode: Arc<crate::ai::opencode::Maquina>,
    id: String,
    text: String,
    // O que a IDE mostra agora. Só o pedido digitado traz: a agenda, a fila e o
    // agente de fundo não são a pessoa olhando para um arquivo.
    ide: Option<crate::ide::contexto::Contexto>,
    reserva: crate::state::ReservaDona,
) -> tauri::async_runtime::JoinHandle<Result<TurnOutcome, String>> {
    let turn_id = reserva.id();
    // A identidade do turno é publicada antes de qualquer trabalho. Um `started`
    // emitido lá dentro do corpo bloqueante chega depois de a tela ter vinculado
    // outro turno — e os deltas deste iriam para a bolha errada.
    let _ = app.emit(
        "chat-event",
        &session::SessionEvent::new(turn_id, &id, SessionEventKind::Started),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let cancel = reserva.cancel();
        let token = reserva.token();
        let registro = RegistroTurnoMcp::novo(Arc::clone(&manager), turn_id, token.clone());
        let resultado = run_chat_turn(
            &app, &ai, &manager, &memoria, &pastas, &conversas, &derrame, &compactacoes, &ponte,
            &opencode, &id, &text, ide.as_ref(), turn_id, &cancel, &token,
        );
        // Grava mesmo quando o turno falhou: o que o modelo já disse e as
        // ferramentas que já rodaram aconteceram, e a conversa é o registro
        // disso. Só este turno pode publicar no buffer que ele reservou.
        let resultado = if ai.active_turn().map(|t| t.id) == Some(turn_id) {
            let mensagens = session::trava_historico(&ai.history).clone();
            let resumo = session::trava_resumo(&ai.resumo).clone();
            // Um turno que não deixou linha também não deixa fileira. O desfazimento
            // acima já tirou o pedido e a linha de sistema que ele semeou; gravar o
            // vazio aqui é que fazia a lista crescer com «Sem título / 0 mensagens» de
            // uma conversa em que nada foi dito — o resto do rastro de um turno que não
            // aconteceu. A poda é pela conversa *deste* turno, e `podar_casca` recusa
            // nome, pasta e arquivo com linhas: a pessoa não perde o que escreveu.
            let gravado = if mensagens.is_empty() {
                match conversas.podar_casca(&id) {
                    Err(erro) => Err(erro),
                    Ok(true) => {
                        // Casca não tem trecho no índice de memória — `para_memoria`
                        // pula o que nada foi dito — então isto é de graça na prática.
                        // Vai chamado mesmo assim: se um dia a casca tiver linha lembrada,
                        // ela sai junto com o arquivo.
                        let _ = memoria.esquecer_conversa(&id);
                        Ok(())
                    }
                    Ok(false) => conversas.gravar(&id, &mensagens, resumo.as_ref()).map(|_| ()),
                }
            } else {
                conversas.gravar(&id, &mensagens, resumo.as_ref()).map(|_| ())
            };
            match (resultado, gravado) {
                (Ok(desfecho), Ok(_)) => Ok(desfecho),
                // A causa do turno vem primeiro: ela é o que a pessoa precisa ver.
                (Err(erro), _) => Err(erro),
                (Ok(_), Err(erro)) => Err(report(erro)),
            }
        } else {
            resultado
        };
        drop(registro);
        drop(reserva);
        resultado
    })
}

/// O turno que a agenda dispara, pela mesma porta do `chat_send`.
///
/// A reserva do slot acontece aqui, no fio do toque, e não dentro do corpo: se já
/// há um turno em curso a recusa volta na hora, na frase que `rodar_com` reconhece
/// como adiamento, e a tarefa fica na lista para o próximo toque. O que não pode
/// acontecer é a agenda esperar sentada dentro do relógio de 30 segundos.
///
/// Ninguém espera o desfecho — a pessoa não está olhando. Ele volta como
/// `agenda-evento`, com a conversa, para a janela que estiver aberta reler.
pub fn turno_agendado(app: &AppHandle, tarefa: &str, pedido: &str) -> Result<(), String> {
    let text = pedido.trim().to_string();
    if text.is_empty() {
        return Err(tr("erros.pedidoVazio", &[]));
    }
    let state = app.state::<AppState>();
    let ai = Arc::clone(&state.ai);
    let Some(reserva) = ai.reservar_dono() else {
        return Err(tr("erros.agendaSlotOcupado", &[]));
    };
    let id = state.conversas.garantir().map_err(report)?;
    // Pela mesma razão do `chat_send`: o turno da agenda fala na conversa ativa, e
    // o buffer pode estar deslocado para a conversa de um agente.
    ai.assumir_conversa(&state.conversas, &id).map_err(report)?;
    let handle = lancar_turno(
        app.clone(),
        ai,
        Arc::clone(&state.manager),
        Arc::clone(&state.memoria),
        Arc::clone(&state.pastas),
        Arc::clone(&state.conversas),
        state.derrame_path.clone(),
        state.compactacoes_path.clone(),
        Arc::clone(&state.ponte),
        Arc::clone(&state.opencode),
        id.clone(),
        text,
        None,
        reserva,
    );
    drop(state);
    let tarefa = tarefa.to_string();
    let app_evento = app.clone();
    tauri::async_runtime::spawn(async move {
        let (ok, erro) = match handle.await {
            Ok(Ok(_)) => (true, String::new()),
            Ok(Err(erro)) => (false, erro),
            Err(erro) => (
                false,
                tr("erros.turnoNaoTerminou", &[("detalhe", &erro.to_string())]),
            ),
        };
        let _ = app_evento.emit(
            "agenda-evento",
            &crate::agenda::Evento::Turno { tarefa, conversa: id, ok, erro },
        );
    });
    Ok(())
}

#[tauri::command]
pub fn agenda_listar() -> Result<crate::agenda::Painel, String> {
    let caminho = crate::agenda::arquivo().map_err(report)?;
    Ok(crate::agenda::painel(&caminho))
}

/// A tela marca a tarefa pela mesma função que a ferramenta usa: uma segunda
/// validação na porta da janela é um acordo que a ferramenta não assina.
#[tauri::command]
pub fn agenda_criar(
    titulo: String,
    em_minutos: i64,
    recorrer_minutos: Option<i64>,
    acao: String,
    texto: String,
) -> Result<crate::agenda::Painel, String> {
    let tarefa =
        crate::agenda::nova(&titulo, em_minutos, recorrer_minutos.unwrap_or(0), &acao, &texto)
            .map_err(report)?;
    let caminho = crate::agenda::arquivo().map_err(report)?;
    crate::agenda::marcar(&caminho, &tarefa).map_err(report)
}

#[tauri::command]
pub fn agenda_cancelar(id: String) -> Result<crate::agenda::Painel, String> {
    let caminho = crate::agenda::arquivo().map_err(report)?;
    crate::agenda::desmarcar(&caminho, &id).map_err(report)
}

/// A folha de ações como a tela a lê: as linhas, o total da tabela e a conferência da
/// corrente numa chamada só. Separar em duas leituras daria ao selo um instante
/// diferente do da lista que ele descreve — a corrente contaria linhas que ainda não
/// estavam na tela.
///
/// A porta da janela não passa pelo gate: é o dono do arquivo olhando o que foi feito
/// nele, e uma consulta sua não é um ato do assistente. O recorte, esse é o mesmo da
/// ferramenta — mesmo teto, mesma recusa de veredicto que não existe — para que a
/// pergunta «o que ele fez?» tenha uma só resposta possível.
///
/// `async` com `spawn_blocking` porque a conferência percorre a tabela toda
/// recomputando cada hash: são dezenas de milhões de bytes de sha256 no pior caso, e
/// a tela relê a folha enquanto está aberta. Na thread da janela isso seria um
/// travamento periódico causado por uma pergunta que só quer informar.
#[tauri::command]
pub async fn acoes_painel(
    state: State<'_, AppState>,
    conector: Option<String>,
    ferramenta: Option<String>,
    veredicto: Option<String>,
    minutos: Option<usize>,
    limite: Option<usize>,
) -> Result<crate::registro::Painel, String> {
    let filtro = crate::registro::recorte(
        conector,
        ferramenta,
        veredicto.as_deref(),
        minutos,
        limite,
    )
    .map_err(report)?;
    let registro = state.manager.registro();
    tauri::async_runtime::spawn_blocking(move || registro.painel_filtrado(&filtro).map_err(report))
        .await
        .map_err(|e| report(anyhow::anyhow!("{e}")))?
}

/// Quem responde ao pedido, e com que gramática.
///
/// Os dois saem juntos de uma mão só porque o laço precisa do gerador mutável e do
/// template imutável na mesma chamada — dois métodos, um `&mut self` e um `&self`, é
/// a mesma mão nos dois bolsos.
enum Respondente<'a> {
    /// A placa nesta thread. O guard é o motor na mão, e ele segura até o último
    /// token: dois turnos sobre o mesmo motor não são dois turnos mais rápidos, são
    /// os tokens de um pedido misturados com os do outro.
    Motor(std::sync::MutexGuard<'a, Option<state::LoadedModel>>),
    /// A volta pelo `opencode`. Sem motor na mão de propósito: quem o pega é a ponte,
    /// no pedido de volta, e um guard desta thread a prenderia do lado errado de um
    /// mutex. O template é o clone dos pesos que acabaram de entrar — a rota não tem
    /// gramática própria, e é por isso que a chamada de ferramenta que ela escreve é
    /// a que estes pesos aprenderam.
    ///
    /// `_rota_viva` não se lê: ele é o slot que diz à ponte que a chamada de volta
    /// é a chegada do próprio turno, e fecha por `Drop` quando este valor morre —
    /// inclusive no caminho de erro e no panic.
    Rota {
        rota: opencode::Rota,
        template: ChatTemplate,
        _rota_viva: crate::state::RotaAberta<'a>,
    },
    /// Um serviço cadastrado (chave de API), pela rede. O template é o da forma
    /// que o serviço fala: JSON para as APIs de chat, ChatML ou o do cadastro
    /// para o prompt cru.
    Remoto {
        remoto: crate::ai::provedores::Remoto,
        template: ChatTemplate,
    },
    /// Um plugin de agente: o comando do manifesto, sem placa e sem rede. O
    /// template é o de sempre, uma troca por linha — o comando não aprende
    /// gramática de ferramenta sozinho.
    Plugin {
        agente: crate::plugins::Agente,
        template: ChatTemplate,
    },
}

/// O template que o turno usa com um serviço cadastrado.
fn template_do_remoto(
    provedor: &crate::ai::provedores::Provedor,
    dialeto: crate::ai::provedores::Dialeto,
) -> anyhow::Result<ChatTemplate> {
    if dialeto.por_mensagens() {
        return ChatTemplate::from_string(crate::ai::api_chat::TEMPLATE_JSON, "api-chat");
    }
    match &provedor.template {
        crate::ai::provedores::Template::Jinja { fonte } => {
            ChatTemplate::from_string(fonte, &provedor.nome)
        }
        crate::ai::provedores::Template::Chatml => {
            ChatTemplate::from_string(crate::ai::api_chat::TEMPLATE_CHATML, "chatml")
        }
    }
}

impl Respondente<'_> {
    fn ponta(&mut self) -> (&mut dyn Gerador, &ChatTemplate) {
        match self {
            Respondente::Motor(guard) => {
                let loaded = guard.as_mut().expect("o turno não solta o motor no meio");
                (&mut loaded.engine, &loaded.template)
            }
            Respondente::Rota { rota, template, .. } => (rota, template),
            Respondente::Remoto { remoto, template } => (remoto, template),
            Respondente::Plugin { agente, template } => (agente, template),
        }
    }
}

/// A rota do turno: o filho de pé, se estiver; levantado agora se o dono escolheu
/// responder por ele. Instalar não é daqui, é da garantia que roda na abertura — um
/// pedido de chat não pode gastar minutos de npm para responder uma frase.
///
/// `abrir` é chamado em todo turno e não só quando falta servidor: é ele que testa a
/// vida do filho e levanta outro no lugar do que morreu. O slot preenchido não é prova
/// de porta aberta, e um turno herdando a porta morta erraria sempre no mesmo lugar.
fn rota_do_turno(
    opencode: &opencode::Maquina,
    ponte: &crate::ai::ponte::Ponte,
    runtime: &tokio::runtime::Handle,
    ajustes: &geracao::Ajustes,
    janela: usize,
    continuidade: opencode::Continuidade,
) -> anyhow::Result<opencode::Rota> {
    runtime.block_on(opencode.abrir(
        ponte,
        ajustes.contexto as usize,
        ajustes.max_tokens as usize,
    ))?;
    opencode.rota_da_conversa(janela, continuidade)
}

/// Trocas que uma sessão nova do `opencode` recebe da conversa, e o teto de cada uma.
/// É o bastante para o filho que acabou de nascer saber do que se falava; o resto mora
/// no resumo e, dali em diante, na própria sessão.
const TROCAS_NA_ABERTURA: usize = 6;
const TETO_DA_TROCA: usize = 1_500;

/// O que a rota manda ao `opencode` neste turno: o pedido com os blocos vivos colados e,
/// para uma sessão nova, a abertura. `history` já traz o pedido de agora no fim.
fn continuidade_do_turno(
    conversa: &str,
    text: &str,
    colado: Option<&str>,
    pastas: Option<&str>,
    resumo: Option<&str>,
    history: &[ChatMessage],
) -> opencode::Continuidade {
    let pedido = match colado.filter(|b| !b.trim().is_empty()) {
        Some(bloco) => format!("{bloco}\n\n{text}"),
        None => text.to_string(),
    };
    // Uma resposta que é eco de outra anterior não vai para a abertura: medido em
    // 2026-12-14, a sessão nova recebeu como «últimas trocas» a cadeia do ROTAGRATIS e
    // respondeu mais um elo dela. É a mesma regra da guarda de `session.rs`.
    let mut respostas: Vec<String> = Vec::new();
    let conversadas: Vec<&ChatMessage> = history
        .iter()
        .filter(|m| matches!(m.role.as_str(), "user" | "assistant") && !m.content.trim().is_empty())
        .filter(|m| {
            if m.role != "assistant" {
                return true;
            }
            let texto = m.content.trim().to_string();
            let repete = session::eco(&texto, &respostas);
            respostas.push(texto);
            !repete
        })
        .collect();
    let anteriores = &conversadas[..conversadas.len().saturating_sub(1)];
    let recentes = &anteriores[anteriores.len().saturating_sub(TROCAS_NA_ABERTURA)..];
    let trocas = recentes
        .iter()
        .map(|m| {
            let quem = if m.role == "user" {
                tr("conversa.rotaPessoa", &[])
            } else {
                tr("conversa.rotaAssistente", &[])
            };
            let corpo: String = m.content.trim().chars().take(TETO_DA_TROCA).collect();
            format!("{quem}: {corpo}")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let abertura = [
        pastas.filter(|p| !p.trim().is_empty()).map(str::to_string),
        resumo
            .filter(|r| !r.trim().is_empty())
            .map(|r| tr("conversa.rotaResumo", &[("texto", r)])),
        (!trocas.is_empty()).then(|| tr("conversa.rotaTrocas", &[("trocas", &trocas)])),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n");
    opencode::Continuidade { conversa: conversa.to_string(), pedido, abertura }
}

/// O nome e o motivo que a folha do turno mostra.
///
/// A folha nomeia quem respondeu, não o que está carregado na placa. Os três casos são
/// os três que a tela pode ter: o braço de fora responde por um par que nenhuma
/// etiqueta da placa nomeia; o braço da placa responde pela ponte servindo o modelo
/// fixado — aí o nome do modelo continua sendo a verdade, mas o motivo diz que foi de
/// fora que ele foi chamado; e sem rota o turno é da placa sozinha.
fn etiqueta_da_folha(rota: Option<opencode::Alvo>, motor: &str) -> (String, String) {
    match rota {
        Some(alvo) if alvo != opencode::Alvo::placa() => (
            format!("{}/{}", alvo.provedor, alvo.modelo),
            tr("roteador.opencodeGratis", &[]),
        ),
        Some(_) => (motor.to_string(), tr("roteador.opencodePlaca", &[])),
        None => (motor.to_string(), tr("roteador.fixado", &[("nome", motor)])),
    }
}

/// Quantas voltas a reserva tem antes de devolver a causa de não ter respondido.
///
/// O número é de uma medida viva de 2026-12-16: o braço grátis pediu ao gateway
/// `openrouter/auto` e voltou 404 («Publisher could not be found for model id …») numa volta,
/// e respondeu em 3,3 s na seguinte, sem nada ter mudado aqui. Queimar a única reserva num
/// capricho do gateway é perder a ajuda por nada; mais de duas voltas é teimosia com a rede.
const TENTATIVAS_RESERVA: usize = 2;
const ESPERA_RESERVA: std::time::Duration = std::time::Duration::from_millis(400);

/// Pergunta a reserva e traz o parecer, ou o motivo de ele não ter vindo.
///
/// É a mesma chamada nas duas reservas que existem — o `opencode` e um serviço cadastrado —
/// então o retry mora aqui: espalhá-lo pelos dois ramos é escrever a regra duas vezes e
/// deixar a segunda divergir sem ninguém olhar. A resposta em branco conta como volta
/// perdida: parecer vazio não muda o turno, e o cartão dele diria só que não houve ajuda.
///
/// `pub(crate)` porque a ferramenta `rota_perguntar` (`ai/opencode.rs`) é a terceira boca
/// desta mesma regra: um pedido do modelo à rota tem de gastar as duas voltas pelas mesmas
/// razões — o gateway que oscila vale para quem pergunta na tela e para quem pergunta no
/// laço.
pub(crate) fn reserva_perguntada(
    rotulo: String,
    gerador: &mut dyn Gerador,
    briefing: String,
    amostragem: &crate::ai::engine::SamplingParams,
    gate: &std::sync::atomic::AtomicBool,
) -> session::Escala {
    use std::sync::atomic::Ordering;
    let mut causa = tr("erros.reservaEmBranco", &[]);
    for tentativa in 0..TENTATIVAS_RESERVA {
        if gate.load(Ordering::SeqCst) {
            return session::Escala::Vazio { por_que: tr("erros.pedidoCancelado", &[]) };
        }
        let prompt = crate::ai::engine::Prompt { texto: briefing.clone(), ids: Vec::new() };
        let mut acumulado = String::new();
        let volta = gerador.gerar(&prompt, amostragem, &[], gate, &mut |emissao| {
            match emissao {
                crate::ai::engine::Emission::Delta(novo) => acumulado.push_str(&novo),
                crate::ai::engine::Emission::Replace(novo) => acumulado = novo,
            }
        });
        match volta {
            Ok(gerada) => {
                let texto = if gerada.text.is_empty() { acumulado } else { gerada.text };
                if !texto.trim().is_empty() {
                    return session::Escala::Parecer { quem: rotulo, texto };
                }
            }
            Err(erro) => causa = erro.to_string(),
        }
        if tentativa + 1 < TENTATIVAS_RESERVA {
            std::thread::sleep(ESPERA_RESERVA);
        }
    }
    session::Escala::Vazio { por_que: causa }
}

/// O que um turno malsucedido devolve no buffer: cai até o tamanho que o buffer
/// tinha antes do pedido, e só faz isso enquanto a última linha for o pedido — depois
/// que o modelo falou, ou uma ferramenta rodou, aquilo aconteceu e fica.
///
/// Cortar até `antes`, e não uma linha só, é o que fecha o buraco que a medição
/// abriu: numa conversa nova, o pedido e a linha de sistema entram juntos no buffer,
/// e devolver só o pedido deixava o arquivo gravado com o prompt de casa e nada mais
/// — um registro de um turno que não aconteceu, contando uma mensagem na lista.
fn desfazer_pedido(history: &mut Vec<ChatMessage>, antes: usize) -> bool {
    if history.last().map(|m| m.role.as_str()) != Some("user") {
        return false;
    }
    history.truncate(antes);
    true
}

fn run_chat_turn(
    app: &AppHandle,
    ai: &AiRuntime,
    manager: &Arc<McpManager>,
    memoria: &Custodio,
    pastas: &Arc<RwLock<Pastas>>,
    conversas: &Arc<conversas::Conversas>,
    // A pasta do depósito de resultados longos, vinda do estado. O turno escreve
    // nela e a ferramenta `ler_resultado` lê dela: as duas pontas têm de ser a
    // mesma pasta, senão o id que o modelo recebe não leva a lugar nenhum.
    derrame: &std::path::Path,
    // `<casa>/.aether/compactacoes`: onde cada dobra automática deixa o registro
    // dela. É parâmetro e não cálculo aqui dentro porque a raiz é uma decisão da
    // abertura, e uma dobra escrita em outro lugar seria um segundo arquivo que
    // ninguém procura.
    compactacoes: &std::path::Path,
    // Os dois lados da rota: a máquina que tem o filho de pé e a porta que ele
    // chama de volta. Só a fonte `opencode` os usa; os outros braços nem olham.
    ponte: &crate::ai::ponte::Ponte,
    opencode: &opencode::Maquina,
    conversa: &str,
    text: &str,
    ide: Option<&crate::ide::contexto::Contexto>,
    turn_id: u64,
    cancel: &Arc<AtomicBool>,
    token: &tokio_util::sync::CancellationToken,
) -> Result<TurnOutcome, String> {
    let emit = |kind: session::SessionEventKind| {
        if cancel.load(Ordering::SeqCst) || token.is_cancelled() {
            return;
        }
        let event = session::SessionEvent::new(turn_id, conversa, kind);
        let _ = app.emit("chat-event", &event);
    };

    // Quem responde é decisão do cadastro de fontes, lida antes de qualquer peso
    // entrar na placa: uma fonte que o turno não sabe servir tem de dizer isso na
    // hora, e não depois de trinta segundos de carregamento.
    let cadastro = crate::ai::provedores::arquivo()
        .map(|c| crate::ai::provedores::carregar(&c).0)
        .unwrap_or_default();
    let fonte = cadastro.escolha();
    // Um serviço cadastrado responde pela rede: nenhum peso entra na placa. O
    // cliente abre aqui, antes de o histórico mudar — uma chave errada ou um
    // endereço que não atende é dito agora, e não no meio do turno.
    let remoto_pronto = match fonte {
        Fonte::Remoto(provedor) => {
            emit(SessionEventKind::Loading { model: provedor.nome.clone() });
            let remoto =
                crate::ai::provedores::Remoto::novo(provedor.clone()).map_err(report)?;
            let template = template_do_remoto(provedor, remoto.dialeto()).map_err(report)?;
            let rotulo = format!("{} · {}", provedor.nome, provedor.modelo);
            emit(SessionEventKind::Choice {
                choice: Choice {
                    model_id: provedor.modelo.clone(),
                    display: rotulo.clone(),
                    complexity: router::Complexity::Media,
                    reason: tr("roteador.remoto", &[("nome", &provedor.nome)]),
                    signals: Vec::new(),
                },
            });
            Some((remoto, template, rotulo))
        }
        _ => None,
    };

    // O plugin de agente responde sem placa e sem rede: o comando do manifesto
    // recebe o prompt renderizado e devolve a resposta pelo stdout. Igual ao
    // remoto, nenhum peso entra na placa para ele.
    let plugin_pronto = match fonte {
        Fonte::Local => match crate::plugins::buscar(&cadastro.ativo) {
            Some(manifesto) => {
                let rotulo = manifesto.nome.clone();
                match ChatTemplate::from_string(crate::plugins::TEMPLATE, &manifesto.id) {
                    Ok(template) => Some((
                        crate::plugins::Agente::novo(manifesto),
                        template,
                        rotulo,
                    )),
                    Err(erro) => return Err(report(erro)),
                }
            }
            None => None,
        },
        _ => None,
    };

    // Só as ferramentas realmente conectadas entram no prompt. Um bloco de
    // ferramentas vazio custa tokens e não oferece nada ao modelo.
    //
    // O turno de um agente não orquestra: as cinco ferramentas de orquestração
    // saem da lista dele, e sobra `agente_concluir`. Um agente que abre agente é
    // uma fila paralela que ninguém vê na tela, e o teto de vivos perderia o
    // sentido.
    let de_agente = crate::agentes::e_da_conversa(conversa);
    // Ordem fixa: os ids saem de um `HashMap`, e a ordem dele muda quando um
    // servidor reconecta. O bloco de ferramentas abre o prompt, então qualquer
    // troca de ordem ali invalida o cache de prefixo da conversa inteira.
    let mut conectados = manager.connected_ids();
    conectados.sort();
    let tools: Vec<ToolInfo> = conectados
        .iter()
        .flat_map(|id| manager.tools(id))
        .filter(|t| {
            !de_agente || !crate::agentes::ferramenta_de_orquestrador(&t.qualified_name)
        })
        .collect();
    let specs: Vec<ToolSpec> = tools
        .iter()
        .map(|t| ToolSpec {
            name: t.qualified_name.clone(),
            description: t.description.clone(),
            parameters: t.input_schema.clone(),
            alvo: Alvo::do_esquema(&t.input_schema),
        })
        .collect();

    // O efeito chega ao laço de ferramentas por aqui, e não pelo `ToolSpec`: este
    // é o único ponto onde o `ToolInfo` (o cadastro, com o efeito declarado pela
    // ferramenta) ainda existe inteiro. O `alvo` já era o índice do esquema, e um
    // campo de política dentro do que é serializado ao modelo mudaria o prompt.
    //
    // Só `ReadOnly` entra: `tool::classify_effect` dá o efeito do laço interno e
    // teto `Mutating` a qualquer servidor de terceiros, e `buscar_na_web` se
    // declara `Rede` (`local/web.rs:320`) — nenhum dos dois chega aqui, então o
    // que se sobrepõe é a leitura que o próprio aplicativo sabe executar. O que
    // escreve, apaga ou fala com o mundo continua uma por vez: o gate Ask é uma
    // aprovação por vez, e o efeito de uma chamada pode ser justamente o que a
    // próxima ia ler.
    let somente_leitura: std::collections::HashSet<String> = tools
        .iter()
        .filter(|t| t.effect == ToolEffect::ReadOnly)
        .map(|t| t.qualified_name.clone())
        .collect();

    // Quem responde sem placa — o plugin do manifesto e o serviço cadastrado — não
    // percorre o catálogo nem é recusado por ele: modelo baixado não é o que esses
    // dois braços usam. Medido antes da correção: com a biblioteca vazia e um plugin
    // ativo, o turno recusava em 85 ms mandando baixar um modelo.
    let na_placa = remoto_pronto.is_none() && plugin_pronto.is_none();
    let available: Vec<&'static ModelSpec> = if na_placa {
        catalog::CATALOG
            .iter()
            .filter(|m| catalog::status(&ai.models_root, m).complete)
            .collect()
    } else {
        Vec::new()
    };
    if na_placa && available.is_empty() {
        return Err(tr("erros.semModelo", &[]));
    }

    let ajustes = ai.ajustes();

    // O modelo não enxerga o disco do dono da máquina: o que ele sabe do sistema
    // de arquivos é o que está escrito aqui. Sem as pastas concedidas no prompt,
    // a primeira chamada de arquivo inventa um caminho, a contenção recusa, e a
    // pessoa vê o assistente esbarrar três vezes na mesma parede — medido no app
    // real. É estado do pedido, não memória: entra na renderização e nunca no
    // histórico, então revogar uma pasta muda o prompt no turno seguinte.
    // Cada uma entra com o nome ao lado do caminho porque a barra de pedido
    // oferece o nome: `@Documentos` tem de ser algo que ele leu aqui.
    let (bloco_pastas, bloco_ide) = {
        let liberadas = crate::state::trava_leitura(pastas);
        let nomes: Vec<String> =
            liberadas.raizes.iter().map(|r| pasta_nomendada(r)).collect();
        let trabalho = conversas.pasta_da(conversa);
        (
            bloco_de_pastas(&nomes, trabalho.as_deref(), &liberadas.raizes),
            ide.and_then(|c| crate::ide::contexto::bloco(c, &liberadas)),
        )
    };

    // A memória entra antes do primeiro token, e antes de o modelo de conversa
    // ocupar a placa: o codificador tem a placa inteiro para ele por alguns
    // milissegundos. O fio dela no grafo é a mesma política que governa a
    // ferramenta `buscar_memoria`, então desligar a ligação no grafo desliga a
    // injeção no mesmo instante — sem segundo interruptor a divergir.
    let sinapse = format!("{}__{}", local::CONECTOR, "buscar_memoria");
    // O interruptor do turno, olhado por quem faz trabalho longo. Medido antes
    // disto: com o Parar apertado em 306 ms, o bloco da memória foi até o fim e o
    // log do codificador cresceu 229 649 B e mais 2 419 ms depois da parada. A tela
    // não dizia nada porque a barra libera de imediato e `emit` descarta o resto.
    let parou = || cancel.load(Ordering::SeqCst) || token.is_cancelled();
    let bloco = if !parou() && manager.ferramenta_ativa(local::CONECTOR, "buscar_memoria") {
        // O codificador é um modelo de duzentos milhões de parâmetros e, a primeira
        // vez da execução, ele carrega dentro deste bloco: medido em 2 774 ms e
        // 4 035 ms até a primeira peça da tela com um filho que responde sozinho em
        // 291 ms. O rótulo entra só quando os pesos ainda não estão de pé — um que
        // pisca por cinquenta milissegundos é ruído, não informação.
        let frio = memoria.ajustes().trechos > 0 && !memoria.codificador_vivo();
        let rotulo = frio
            .then(|| memoria.spec().map(|s| s.display.to_string()))
            .flatten();
        if let Some(rotulo) = rotulo.as_deref() {
            emit(SessionEventKind::Loading { model: rotulo.to_string() });
        }
        // As conversas salvas entram no índice antes de a busca rodar: é isto que
        // faz "sobre o que falamos antes?" ter resposta numa sessão que começou
        // vazia. Um turno sem conversa nova não paga vetor nenhum — a prova de
        // cada conversa mora no próprio índice — e o que mudou cabe no orçamento
        // de `TOKENS_POR_TURNO`, com o resto entrando no varrer.
        let _ = memoria.revalidar_conversas(&conversas.para_memoria());
        let inicio = Instant::now();
        // A conversa em curso fica de fora da injeção: o que ela já disse está no
        // buffer do modelo, e reler isso custa as células que faltam para a
        // lembrança que ele realmente não tem. A ferramenta, quando o modelo
        // chama, responde por ela também — aí a pergunta é sobre o que a janela
        // já perdeu.
        let ignorar = vec![conversa.to_string()];
        // O bloco do turno, e não a busca crua: é aqui que a nota presa entra, na
        // frente e sem precisar ser achada, dividindo com o resto o mesmo teto de
        // `trechos`. Chamar `buscar` diretamente deixaria o marcador do dono como
        // um enfeite gravado no arquivo — e "preso" só é real se mudar o prompt.
        // A revalidação é o passo longo e já passou; o que ainda pode ser poupado a
        // um turno parado é vetorizar a consulta e buscar. Medido num turno frio com
        // o Parar em 306 ms: a carga do codificador ainda corre — ela mora dentro da
        // revalidação — e a consulta deixa de rodar.
        let resposta = if parou() { None } else { Some(memoria.bloco_do_turno(text, &ignorar)) };
        let achado = match resposta {
            Some(Resposta { achados, alcancados, modo }) if !achados.is_empty() => {
                let texto = Custodio::texto_do_bloco(&achados);
                emit(SessionEventKind::Memoria {
                    ferramenta: sinapse,
                    consulta: text.to_string(),
                    modo,
                    achados,
                    total: alcancados,
                    ms: inicio.elapsed().as_millis() as u64,
                });
                Some(texto)
            }
            _ => None,
        };
        // O carregamento acabou, o rótulo sai com ele. Sem isto a tela seguiria
        // dizendo que carrega um modelo enquanto o filho já está falando.
        if rotulo.is_some() {
            emit(SessionEventKind::Loading { model: String::new() });
        }
        achado
    } else {
        None
    };

    // O motor local só carrega quando é ele (ou a rota do opencode) que responde.
    let guard_local = if remoto_pronto.is_some() || plugin_pronto.is_some() {
        None
    } else {
    // Fixado pelo usuário: o roteador não passa na frente de uma escolha. O
    // pedido ainda é classificado — os sinais são reais e continuam visíveis —
    // mas o motivo diz quem escolheu.
    let fixo = ajustes.modelo.trim().to_string();
    let (spec, escolha) = if fixo.is_empty() {
        // O menor modelo completo é o ponto de partida: é preciso um tokenizer
        // real para contar os tokens do pedido, e o motivo exibido cita essa
        // contagem.
        //
        // Mas só quando nada está carregado: com um modelo já na memória, o
        // tokenizer dele conta o pedido sem trocar os pesos. Carregar o menor a
        // cada turno, com outro modelo escolhido depois, eram duas cargas por
        // mensagem e o cache de prefixo perdido — a lentidão que aparecia assim
        // que havia mais de um modelo baixado.
        let prompt_tokens = match ai.contar_com_carregado(text) {
            Some(contagem) => contagem.map_err(report)?,
            None => {
                let starter = *available
                    .iter()
                    .min_by_key(|m| m.weights_bytes)
                    .expect("available não é vazio");
                emit(SessionEventKind::Loading { model: starter.display.to_string() });
                let mut guard = ai.acquire(starter).map_err(report)?;
                guard
                    .as_mut()
                    .expect("acquire acabou de carregar")
                    .engine
                    .count_tokens(text)
                    .map_err(report)?
            }
        };
        let request = Request {
            text: text.to_string(),
            prompt_tokens,
            needs_tools: !specs.is_empty(),
            janela: ajustes.contexto as usize,
        };
        // A escolha é pela placa medida agora, não pela RAM livre do sistema:
        // cada candidato entra com o próprio cabeçalho lido, e o veredito de
        // alojamento é o que ordena.
        let hardware = router::hardware_agora(&ai.dlls).map_err(report)?;
        let candidatos = ai.candidatos(&available);
        let escolha = router::choose(&request, hardware, &candidatos)
            .ok_or_else(|| tr("erros.semModeloParaPedido", &[]))?;
        // Aderência ao modelo carregado. A placa é medida com ele ainda dentro,
        // então no turno seguinte ele "não cabe" e o roteador alternava entre
        // modelos a cada mensagem; e um "oi" depois de uma pergunta difícil
        // trocava o modelo pesado pelo leve. Cada troca é uma recarga de pesos e
        // o cache de prefixo perdido. O carregado fica enquanto servir ao nível
        // pedido: só um pedido que exige o pesado tira o leve do lugar.
        let escolha = match ai
            .loaded_id()
            .and_then(|id| available.iter().copied().find(|m| m.id == id))
        {
            Some(carregado)
                if carregado.id != escolha.model_id
                    && (carregado.tier == catalog::Tier::Pesado
                        || matches!(escolha.complexity, router::Complexity::Trivial | router::Complexity::Media)) =>
            {
                Choice {
                    model_id: carregado.id.to_string(),
                    display: carregado.display.to_string(),
                    reason: tr("roteador.mantido", &[("nome", carregado.display)]),
                    ..escolha
                }
            }
            _ => escolha,
        };
        emit(SessionEventKind::Choice { choice: escolha.clone() });
        let spec = catalog::find(&escolha.model_id).ok_or_else(|| {
            tr("erros.modeloForaDoCatalogo", &[("modelo", &escolha.model_id)])
        })?;
        (spec, Some(escolha))
    } else {
        let spec = catalog::find(&fixo)
            .ok_or_else(|| tr("erros.modeloNaoCatalogado", &[("id", &fixo)]))?;
        if !catalog::status(&ai.models_root, spec).complete {
            return Err(tr("erros.modeloFixoIncompleto", &[("nome", spec.display)]));
        }
        (spec, None)
    };

    // Só há o que anunciar se os pesos daquele modelo ainda não estão de pé — a
    // mesma regra que o rótulo do codificador segue. Medido ao vivo com a placa
    // quente, o rótulo passou 34 ms com o nome do motor (`t=4101` a `t=4135`,
    // scratch/_29_antes_quente.log:133-134) sobre uma carga que não aconteceu: um
    // aviso falso na cara de quem espera, e apagado antes de qualquer leitura.
    let frio = ai.loaded_id().as_deref() != Some(spec.id);
    if frio {
        emit(SessionEventKind::Loading { model: spec.display.to_string() });
    }
    // O guard abaixo é segurado até o fim desta função — geração, rodadas de
    // ferramenta e a espera do gate incluídas — e é ele que serializa um turno por
    // vez sobre o KV cache do modelo em memória. Não é descuido: dois turnos no
    // mesmo motor não são dois turnos mais rápidos, são os tokens de um pedido
    // misturados com os do outro. Quem não pode esperar por ele é a thread da
    // janela, e é por isso que `ai_status` lê os caches do `state.rs`, que a
    // `esquecer`/`unload`/esta liberação de janela tentam a trava em vez de
    // bloquear, e que `chat_send` responde `erros.turnoEmAndamento` no CAS de
    // `begin` antes de chegar aqui. Ver `CONTRIBUTING.md` e `docs/melhorias/CONC2.md`.
    let mut guard = ai.acquire(spec).map_err(report)?;
    let loaded = guard.as_mut().expect("acquire acabou de carregar");
    // A carga acabou, o rótulo sai aqui — e não fica esperando um `Choice` que neste
    // ramo já passou. Medido ao vivo no braço do roteador: aceso 2 981 ms pela
    // testemunha de dentro (`scratch/_29_antes_roteiro.log:53`) e, lido de fora, ainda
    // aceso 355 ms depois de o primeiro token ter saído (fora=4 855 ms contra
    // primeiro_token=4 500 ms, `:51`), porque o único
    // `Choice` depois desta carga mora dentro de `if escolha.is_none()`. O `model`
    // vazio é a convenção que a frente já lê como «a carga acabou», a mesma do
    // rótulo do codificador.
    if frio {
        emit(SessionEventKind::Loading { model: String::new() });
    }

    // Com o modelo fixado a contagem de tokens sai do tokenizer dele, que é o
    // mesmo que vai ler o prompt: o sinal citado no motivo é medido, nunca
    // suposto.
    if escolha.is_none() {
        let prompt_tokens = loaded.engine.count_tokens(text).map_err(report)?;
        let pedido = Request {
            text: text.to_string(),
            prompt_tokens,
            needs_tools: !specs.is_empty(),
            janela: ajustes.contexto as usize,
        };
        let (complexidade, signals) = router::classify(&pedido);
        let rota = matches!(fonte, Fonte::Opencode).then(|| opencode.alvo().ok()).flatten();
        let (display, motivo) = etiqueta_da_folha(rota, &spec.display);
        emit(SessionEventKind::Choice {
            choice: Choice {
                model_id: display.clone(),
                display,
                complexity: complexidade,
                reason: motivo,
                signals,
            },
        });
    }
    Some(guard)
    };
    let params = ajustes.amostragem();
    let resumo = session::trava_resumo(&ai.resumo).clone();
    let config = TurnConfig {
        tools: &specs,
        params: &params,
        // O bloco de pensamento é escolha do dono da máquina, guardada em
        // `geracao.json`. Medido no Granite 4.2 3B: com ele aberto o modelo
        // entra em laço mesmo num prompt curto que responde certo sem ele.
        enable_thinking: ajustes.pensamento,
        max_rounds: ajustes.rodadas as usize,
        // A IDE vai pelo mesmo trilho da memória, colada no último pedido: o
        // cursor muda a cada turno, e no topo do prompt isso derrubaria o cache
        // de prefixo da conversa inteira.
        memoria: colado_no_pedido(bloco, bloco_ide),
        // O objetivo do agente dono desta conversa, em bloco de sistema. Numa
        // conversa da janela ele é `None` e o prompt é o de sempre.
        objetivo: crate::agentes::bloco_da_conversa(conversa),
        pastas: bloco_pastas,
        derrame: Some(derrame.to_path_buf()),
        resumo,
    };

    // O tamanho do buffer antes deste pedido. É até aqui — e não uma linha só — que
    // um turno malsucedido desfaz: a linha de sistema desta conversa foi semeada por
    // este mesmo turno, e devolvê-la junto é o que evita a conversa ficar gravada com
    // o prompt de sistema e nenhum pedido.
    let antes_do_pedido = session::trava_historico(&ai.history).len();
    {
        let mut history = session::trava_historico(&ai.history);
        if history.is_empty() {
            history.push(ChatMessage::new("system", session::system_prompt()));
        }
        history.push(ChatMessage::new("user", text));
    }

    let runtime = tokio::runtime::Handle::current();
    let run_tool = |call: &ToolCall| -> anyhow::Result<session::ToolOutcome> {
        let result = runtime.block_on(manager.call_tool_cancellable(
            &call.name,
            call.arguments.clone(),
            token.clone(),
        ))?;
        let text = result_text(&result);
        if result.is_error.unwrap_or(false) {
            anyhow::bail!("{text}");
        }
        Ok(session::ToolOutcome { text, vista: result.structured_content.clone() })
    };
    // Quem responde, decidido uma vez aqui. `Local` segura o motor na mão até o
    // último token; a rota devolve o motor de propósito, porque quem o pega é a
    // ponte quando o agente de fora chama de volta; o remoto nem toca no motor.
    let (mut respondente, janela, modelo) = if let Some((agente, template, rotulo)) = plugin_pronto
    {
        let janela = Gerador::janela(&agente);
        (Respondente::Plugin { agente, template }, janela, rotulo)
    } else if let Some((remoto, template, rotulo)) = remoto_pronto
    {
        let janela = Gerador::janela(&remoto);
        (Respondente::Remoto { remoto, template }, janela, rotulo)
    } else {
        let mut guard = guard_local.expect("sem fonte remota o motor foi carregado");
        let loaded = guard.as_mut().expect("acquire acabou de carregar");
        let janela = loaded.engine.context();
        let modelo = loaded.spec.id.to_string();
        let respondente = match fonte {
            Fonte::Opencode => {
                let template = loaded.template.clone();
                drop(guard);
                let continuidade = continuidade_do_turno(
                    conversa,
                    text,
                    config.memoria.as_deref(),
                    config.pastas.as_deref(),
                    config.resumo.as_ref().map(|r| r.texto.as_str()),
                    &session::trava_historico(&ai.history).clone(),
                );
                let rota = rota_do_turno(opencode, ponte, &runtime, &ajustes, janela, continuidade)
                    .map_err(report)?;
                // O turno só empresta a placa para a volta que ele mesmo abriu: o
                // sigilo é o do filho que está de pé, e a reserva continua do dono.
                let viva = ai
                    .abrir_rota(turn_id, rota.sigilo_da_ponte())
                    .ok_or_else(|| tr("erros.pedidoCancelado", &[]))?;
                Respondente::Rota {
                    rota,
                    template,
                    _rota_viva: viva,
                }
            }
            _ => Respondente::Motor(guard),
        };
        (respondente, janela, modelo)
    };
    let mut persistir_resumo =
        |novo: &crate::ai::compactacao::Resumo, feito: &session::FeitoDeDobra| -> anyhow::Result<()>
            {
                if ai.active_turn().map(|t| t.id) != Some(turn_id) {
                    anyhow::bail!(tr("erros.pedidoCancelado", &[]));
                }
                *session::trava_resumo(&ai.resumo) = Some(novo.clone());
                let mensagens = session::trava_historico(&ai.history).clone();
                conversas.gravar(conversa, &mensagens, Some(novo))?;
                // A cópia da conversa é o que o prompt lê; esta é o que a pessoa
                // lê depois. Uma dobra só chega aqui depois de gravada na
                // conversa, senão o registro contaria uma memória que o motor
                // ainda não tem.
                let dobra = crate::ai::compactacao::Dobra {
                    conversa: conversa.to_string(),
                    ordem: crate::ai::compactacao::Dobra::ordem_anterior(
                        compactacoes, conversa,
                    ) + 1,
                    modelo: modelo.clone(),
                    janela,
                    texto: novo.texto.clone(),
                    ate: novo.ate,
                    lidas: feito.lidas,
                    descartadas: feito.descartadas,
                    tokens: feito.tokens,
                    quando: crate::ai::compactacao::agora(),
                };
                dobra.gravar(compactacoes)?;
                Ok(())
            };

    // A reserva do turno. Quando a fonte que responde atola — três chamadas que não
    // rodaram, ou a mesma chamada pedida pela terceira vez — o mesmo problema vai a um
    // cérebro diferente, uma vez só, e o parecer dele entra no prompt como bloco de
    // topo. O que é decidido aqui, e não no laço, é quem responde: o laço sabe que
    // esbarrou, só esta função sabe quais fontes existem nesta máquina.
    //
    // A ordem é a mais boba que resolve: `opencode` antes de um serviço cadastrado, e
    // nenhuma das duas é a fonte que acabou de atolar — perguntar ao que falhou seria
    // rodar o mesmo dado duas vezes. `Vazio` não é falha do turno: numa máquina sem
    // fora nenhum o turno termina exatamente como terminava antes disto existir, com o
    // cartão dizendo por que não houve ajuda.
    let mut escalar = |atolamento: &session::Atolamento| -> session::Escala {
        if cancel.load(Ordering::SeqCst) || token.is_cancelled() {
            return session::Escala::Vazio { por_que: tr("erros.pedidoCancelado", &[]) };
        }
        let briefing = tr(
            "conversa.escaladaPedido",
            &[
                ("pedido", text),
                ("motivo", &atolamento.motivo),
                ("rodadas", &atolamento.rodadas.to_string()),
                ("tentativas", &atolamento.falhas.join(", ")),
            ],
        );
        let amostragem = ajustes.amostragem();
        let gate = &**cancel;
        if !matches!(fonte, Fonte::Opencode) {
            let janela = ai.janela().unwrap_or_else(|| ajustes.contexto as usize);
            let rotulo = match opencode.alvo() {
                Ok(alvo) => format!("opencode · {}/{}", alvo.provedor, alvo.modelo),
                Err(_) => "opencode".to_string(),
            };
            // `abrir` é chamado de novo, e não só quando falta servidor: é ele que testa
            // a vida do filho. Um slot herdado de porta morta erraria no mesmo lugar.
            if let Err(erro) = runtime.block_on(opencode.abrir(
                ponte,
                ajustes.contexto as usize,
                ajustes.max_tokens as usize,
            )) {
                return session::Escala::Vazio { por_que: erro.to_string() };
            }
            let mut rota = match opencode.rota(janela) {
                Ok(rota) => rota,
                Err(erro) => return session::Escala::Vazio { por_que: erro.to_string() },
            };
            return reserva_perguntada(rotulo, &mut rota, briefing, &amostragem, gate);
        }
        // O `opencode` foi justamente quem atolou: a reserva é um serviço cadastrado que
        // não é o escolhido, porque o escolhido é o que já está respondendo agora.
        let Some(provedor) = cadastro.provedores.iter().find(|p| p.id != cadastro.ativo)
        else {
            return session::Escala::Vazio { por_que: tr("conversa.escaladaSemReserva", &[]) };
        };
        let rotulo = format!("{} · {}", provedor.nome, provedor.modelo);
        let mut remoto = match crate::ai::provedores::Remoto::novo(provedor.clone()) {
            Ok(remoto) => remoto,
            Err(erro) => return session::Escala::Vazio { por_que: erro.to_string() },
        };
        let template = match template_do_remoto(provedor, remoto.dialeto()) {
            Ok(template) => template,
            Err(erro) => return session::Escala::Vazio { por_que: erro.to_string() },
        };
        let prompt_renderido = match template
            .render(&[ChatMessage::new("user", briefing)], &[], false)
        {
            Ok(texto) => texto,
            Err(erro) => return session::Escala::Vazio { por_que: erro.to_string() },
        };
        return reserva_perguntada(rotulo, &mut remoto, prompt_renderido, &amostragem, gate);
    };

    let (gerador, template) = respondente.ponta();
    let turno = session::run_turn(
        gerador,
        template,
        &ai.history,
        &config,
        turn_id,
        cancel,
        &somente_leitura,
        emit,
        run_tool,
        &mut persistir_resumo,
        &mut escalar,
    );
    if let Ok(desfecho) = &turno {
        // O resumo que o turno escreveu é do buffer vivo, como o histórico: sem
        // isto o próximo pedido dobraria de novo os mesmos turnos, na placa, para
        // chegar ao mesmo texto.
        *session::trava_resumo(&ai.resumo) = desfecho.resumo.clone();
    }
    if turno.is_err() {
        // O turno acima pôs o pedido no histórico antes de medir a janela, e
        // pode ter morrido antes do primeiro token: sem este desfazimento, cada
        // tentativa malsucedida soma uma linha igual e empurra a janela para
        // frente. Só desfaz enquanto a última linha for o pedido — depois que o
        // modelo falou (ou uma ferramenta rodou), aquilo aconteceu e fica.
        let mut history = session::trava_historico(&ai.history);
        desfazer_pedido(&mut history, antes_do_pedido);
        // O que o Aether recusou a sessão do `opencode` já guardou como resposta dela:
        // um eco recusado aqui seria o último exemplo que ela lê na pergunta seguinte.
        // A próxima pergunta abre sessão nova, com a abertura sem ecos.
        if matches!(fonte, Fonte::Opencode) {
            opencode.esquecer_sessao(conversa);
        }
    }
    turno.map_err(report)
}

/// Reescreve um trecho do editor pelo motor local e devolve a proposta. Quem decide o
/// que entra no arquivo é a revisão na tela; daqui não sai escrita nenhuma.
///
/// Segura o motor como um turno (o `chat_cancel` para os dois), e não passa pela rota
/// do `opencode`: um trecho curto sem ferramentas pelo laço de agente de fora custaria
/// dezenas de segundos para devolver o mesmo bloco.
#[tauri::command]
pub async fn ide_editar(
    state: State<'_, AppState>,
    pedido: crate::ide::assistente::PedidoDeEdicao,
) -> Result<String, String> {
    let ai = Arc::clone(&state.ai);
    let Some(reserva) = ai.reservar_dono() else {
        return Err(tr("erros.turnoEmAndamento", &[]));
    };
    let cancel = reserva.cancel();
    tauri::async_runtime::spawn_blocking(move || {
        let resultado = (|| -> anyhow::Result<String> {
            let spec = modelo_para_ferramenta(&ai)?;
            let mut guard = ai.acquire(spec)?;
            let loaded = guard.as_mut().expect("acquire acabou de carregar");
            let params = ai.ajustes().amostragem();
            crate::ide::assistente::editar(
                &mut loaded.engine,
                &loaded.template,
                &params,
                &pedido,
                &cancel,
            )
        })();
        drop(reserva);
        resultado.map_err(report)
    })
    .await
    .map_err(|e| tr("erros.turnoNaoTerminou", &[("detalhe", &e.to_string())]))?
}

/// O modelo de um pedido de ferramenta da tela: o que já está na placa (trocar pesos
/// para reescrever cinco linhas seria o pedido mais caro do dia), senão o fixado nas
/// Escalas, senão o menor modelo de conversa completo no disco.
fn modelo_para_ferramenta(ai: &AiRuntime) -> anyhow::Result<&'static ModelSpec> {
    if let Some(spec) = ai.loaded_id().and_then(|id| catalog::find(&id)) {
        return Ok(spec);
    }
    let fixo = ai.ajustes().modelo.trim().to_string();
    if let Some(spec) = (!fixo.is_empty()).then(|| catalog::find(&fixo)).flatten() {
        if catalog::status(&ai.models_root, spec).complete {
            return Ok(spec);
        }
    }
    catalog::CATALOG
        .iter()
        .filter(|m| catalog::status(&ai.models_root, m).complete)
        .min_by_key(|m| m.weights_bytes)
        .ok_or_else(|| anyhow::anyhow!(tr("erros.semModelo", &[])))
}

/// O que a dobra pedida devolve: os números que o modelo produziu, e a
/// identidade do turno que a tela já atrelou pelo `started`. O texto volta aqui e
/// no evento de propósito: o evento pinta a bolha em curso, e este é o que a
/// promessa usa para assentar a mesma bolha quando o turno acaba.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compactacao {
    pub turn_id: u64,
    pub conversa: String,
    pub texto: String,
    pub lidas: usize,
    pub descartadas: usize,
    pub tokens: usize,
    pub ordem: usize,
}

/// Dobra a conversa agora, sem esperar a janela apertar. Não é um segundo
/// mecanismo: é o mesmo `compactacao::dobrar`, o mesmo evento `resumo`, a mesma
/// gravação na conversa e o mesmo registro em `<casa>/.aether/compactacoes` que o
/// turno usa. O que muda é só o gatilho — e o quanto se dobra, que aqui é o
/// máximo que o resumo consegue carregar em vez do mínimo que faz caber.
#[tauri::command]
pub async fn chat_compactar(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Compactacao, String> {
    let ai = Arc::clone(&state.ai);
    let conversas = Arc::clone(&state.conversas);
    let compactacoes = state.compactacoes_path.clone();
    // A dobra é um turno: ela segura o motor e escreve no histórico. Começá-la
    // durante uma geração leria um histórico mudando sob o resumo.
    let Some(reserva) = ai.reservar_dono() else {
        return Err(tr("erros.turnoEmAndamento", &[]));
    };
    let turn_id = reserva.id();
    let cancel = reserva.cancel();
    let id = conversas.garantir().map_err(report)?;
    // Pela mesma razão de `chat_send`: o `started` é o que vincula a bolha ao
    // turno, e precisa existir antes de o corpo bloqueante começar.
    let _ = app.emit(
        "chat-event",
        &session::SessionEvent::new(turn_id, &id, SessionEventKind::Started),
    );
    let joined = tauri::async_runtime::spawn_blocking(move || {
        let resultado =
            run_dobra(&app, &ai, &conversas, &compactacoes, &id, turn_id, &cancel);
        drop(reserva);
        resultado
    })
    .await;
    joined.map_err(|e| tr("erros.turnoNaoTerminou", &[("detalhe", &e.to_string())]))?
}

fn run_dobra(
    app: &AppHandle,
    ai: &Arc<AiRuntime>,
    conversas: &Arc<conversas::Conversas>,
    compactacoes: &Path,
    conversa: &str,
    turn_id: u64,
    cancel: &Arc<AtomicBool>,
) -> Result<Compactacao, String> {
    let emit = |kind: session::SessionEventKind| {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let event = session::SessionEvent::new(turn_id, conversa, kind);
        let _ = app.emit("chat-event", &event);
    };
    // O modelo que está em memória é o que resume. Escolher outro aqui trocaria os
    // pesos e o KV da conversa, e a pessoa pediu que comprimisse o que ela vê, não
    // que ligasse outra máquina.
    let id = ai.loaded_id().ok_or_else(|| tr("erros.nenhumModeloEmMemoria", &[]))?;
    let spec =
        catalog::find(&id).ok_or_else(|| tr("erros.modeloNaoCatalogado", &[("id", &id)]))?;
    let mut guard = ai.acquire(spec).map_err(report)?;
    let loaded = guard.as_mut().expect("acquire acabou de carregar");
    // A conversa inteira fora do lock: medir e escrever o resumo são geração, e
    // segurar o histórico enquanto a placa trabalha prende a tela que o lê.
    let history = session::trava_historico(&ai.history).clone();
    let resumo = session::trava_resumo(&ai.resumo).clone();
    let Some((desde, ate)) =
        session::dobras_pedidas(&loaded.engine, &loaded.template, &history, resumo.as_ref())
            .map_err(report)?
    else {
        return Err(tr("erros.nadaParaCompactar", &[]));
    };
    let params = ai.ajustes().amostragem();
    let (texto, gasto, lidas) = compactacao::dobrar(
        &mut loaded.engine,
        &loaded.template,
        &params,
        resumo.as_ref().map(|r| r.texto.as_str()),
        &history[desde..ate],
        cancel,
    )
    .map_err(report)?;
    let feito = session::FeitoDeDobra {
        lidas,
        descartadas: (ate - desde).saturating_sub(lidas),
        tokens: gasto.generated_tokens,
    };
    let novo = compactacao::Resumo { texto, ate: desde + lidas };
    emit(SessionEventKind::Resumo {
        texto: novo.texto.clone(),
        mensagens: feito.lidas,
        descartadas: feito.descartadas,
        tokens: feito.tokens,
    });
    // O Parar já soltou o turno e outro pode ter começado: nada de escrever o
    // resumo de um pedido desistido no buffer vivo de quem chegou depois.
    if ai.active_turn().map(|t| t.id) != Some(turn_id) {
        return Err(tr("erros.pedidoCancelado", &[]));
    }
    *session::trava_resumo(&ai.resumo) = Some(novo.clone());
    let mensagens = session::trava_historico(&ai.history).clone();
    conversas.gravar(conversa, &mensagens, Some(&novo)).map_err(report)?;
    let ordem = compactacao::Dobra::ordem_anterior(compactacoes, conversa) + 1;
    let dobra = compactacao::Dobra {
        conversa: conversa.to_string(),
        ordem,
        modelo: spec.id.to_string(),
        janela: loaded.engine.context(),
        texto: novo.texto.clone(),
        ate: novo.ate,
        lidas: feito.lidas,
        descartadas: feito.descartadas,
        tokens: feito.tokens,
        quando: compactacao::agora(),
    };
    dobra.gravar(compactacoes).map_err(report)?;
    Ok(Compactacao {
        turn_id,
        conversa: conversa.to_string(),
        texto: novo.texto,
        lidas: feito.lidas,
        descartadas: feito.descartadas,
        tokens: feito.tokens,
        ordem,
    })
}

// ─── Grafo de ligações ────────────────────────────────────────────────────────

/// O que a tela de ligações desenha. Vem todo do estado vivo: um nó para cada
/// conector cadastrado, uma porta para cada ferramenta que ele anunciou, e as
/// pastas que valem para todos. Nada aqui é inventado para a tela ficar bonita.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoLigacoes {
    pub nos: Vec<ligacoes::No>,
    pub pastas: Vec<PastaView>,
    pub posicoes: Vec<ligacoes::Posicao>,
}

fn estado_ligacoes(state: &AppState) -> EstadoLigacoes {
    let registry = state.manager.registry_snapshot();
    let conectados = state.manager.connected_ids();
    let nos = registry
        .all()
        .iter()
        .map(|conector| {
            let anunciadas = state.manager.anunciadas(&conector.id);
            let portas = anunciadas
                .iter()
                .map(|ferramenta| ligacoes::Porta {
                    nome: ferramenta.name.clone(),
                    chave: ferramenta.qualified_name.clone(),
                    titulo: ferramenta
                        .titulo
                        .clone()
                        .unwrap_or_else(|| ferramenta.name.clone()),
                    descricao: ferramenta.description.clone(),
                    efeito: ferramenta.effect,
                    ligada: conector.allows_tool(&ferramenta.name),
                })
                .collect();
            ligacoes::No {
                portas,
                id: conector.id.clone(),
                nome: conector.name.clone(),
                descricao: conector.description.clone(),
                conectado: conectados.contains(&conector.id),
            }
        })
        .collect();
    EstadoLigacoes {
        nos,
        pastas: vista_pastas(&crate::state::trava_leitura(&state.pastas)),
        posicoes: ligacoes::Layout::de(&state.ligacoes_path).posicoes,
    }
}

#[tauri::command]
pub fn ligacoes_obter(state: State<'_, AppState>) -> EstadoLigacoes {
    estado_ligacoes(&state)
}

/// Compila o grafo na política que o núcleo cobra. A política de cada conector vai
/// para `mcp.json` e as pastas para `pastas.json`; o que o grafo guarda é só o
/// desenho das posições.
#[tauri::command]
pub async fn ligacoes_aplicar(
    app: AppHandle,
    state: State<'_, AppState>,
    plano: ligacoes::Plano,
) -> Result<EstadoLigacoes, String> {
    let registry = state.manager.registry_snapshot();
    let compilado = {
        let manager = &state.manager;
        let anunciadas = |id: &str| {
            manager
                .anunciadas(id)
                .into_iter()
                .map(|ferramenta| ferramenta.name)
                .collect()
        };
        ligacoes::recortar(&plano, &registry, &anunciadas)?
    };

    // O plano é a lista completa do que fica concedido. A lista nova é montada e
    // conferida antes de qualquer arquivo: um caminho que não existe derruba o
    // pedido inteiro em vez de deixar a política de ferramentas gravada com as
    // pastas pela metade — meio grafo aplicado é pior que o grafo não aplicado.
    let mut novas = Pastas::default();
    for caminho in &plano.pastas {
        novas.conceder(caminho).map_err(report)?;
    }

    if !compilado.is_empty() {
        let mut config = crate::state::trava_estado(&state.config);
        for politica in &compilado {
            // `recortar` já decidiu a forma: recusa por recusa para as ferramentas
            // do aplicativo, lista fechada para um servidor de terceiros. Guardar
            // a foto do que estava ligado no lugar da recusa é o que fazia uma
            // versão mais nova do Aether esconder suas ferramentas próprias.
            let id = politica.id.as_str();
            match config.servers.iter_mut().find(|c| c.id == *id) {
                Some(servidor) => {
                    servidor.tool_allowlist = politica.allowlist.clone();
                    servidor.tools_off = politica.off.clone();
                }
                None => {
                    // O conector embutido é o próprio aplicativo e costuma não
                    // estar no arquivo: para guardar a política dele, ele entra.
                    let mut novo = registry.get(id).cloned().ok_or_else(|| {
                        tr("erros.servidorNaoRegistrado", &[("id", id)])
                    })?;
                    novo.tool_allowlist = politica.allowlist.clone();
                    novo.tools_off = politica.off.clone();
                    config.upsert(novo);
                }
            }
        }
        config.save(&state.config_path).map_err(report)?;
        let novo = config.registry().map_err(|e| e.to_string())?;
        state.manager.replace_registry(novo);
    }

    let mudancas = {
        let mut pastas = crate::state::trava_escrita(&state.pastas);
        let mudou = novas.raizes != pastas.raizes;
        if mudou {
            *pastas = novas;
            pastas.salvar(&state.pastas_path).map_err(report)?;
        }
        mudou
    };
    if mudancas {
        // O grafo é a única forma de conceder e revogar pastas em lote, então é
        // aqui também que a memória perde o que deixou de estar concedido.
        let _ = state.memoria.revogar();
        reacoplar_pastas(&app, &Arc::clone(&state.manager)).await;
    }
    Ok(estado_ligacoes(&state))
}

/// Guardar o desenho. As posições não são política: apagá-las não tira
/// ferramenta nenhuma do assistente.
#[tauri::command]
pub fn ligacoes_layout(
    state: State<'_, AppState>,
    posicoes: Vec<ligacoes::Posicao>,
) -> Result<(), String> {
    ligacoes::Layout { posicoes }
        .guardar(&state.ligacoes_path)
        .map_err(report)
}

// ---------------------------------------------------------------------------
// Voz
// ---------------------------------------------------------------------------

/// Tudo que a tela de voz precisa numa chamada: se a voz existe, o que está
/// escolhido, o que está instalado, se está falando e o que o microfone ouve.
#[tauri::command]
pub fn voz_estado(state: State<'_, AppState>) -> EstadoVoz {
    state.voz.estado()
}

/// O pulso da voz: se está falando, se está ouvindo e o nível do microfone
/// agora. São três atômicos lidos do motor — é o que a tela pergunta a cada
/// quadro, e por isso não paga a leitura de disco do estado inteiro.
#[tauri::command]
pub fn voz_medidor(state: State<'_, AppState>) -> voz::Medidor {
    voz::Medidor {
        falando: state.voz.falando(),
        ouvindo: state.voz.ouvindo(),
        nivel: state.voz.nivel(),
    }
}

/// Grava as escolhas do usuário. Um modelo que não existe no catálogo é
/// recusado com motivo, nunca trocado por um parecido.
#[tauri::command]
pub fn voz_ajustar(state: State<'_, AppState>, ajustes: Ajustes) -> Result<Ajustes, String> {
    state.voz.ajustar(ajustes)
}

/// Manda falar. Devolve quando o pedido entra na fila: a voz começa a sair
/// enquanto o resto ainda está sendo gerado.
#[tauri::command]
pub fn voz_falar(state: State<'_, AppState>, texto: String) -> Result<(), String> {
    state.voz.dizer(&texto)
}

/// Amostra uma voz da lista sem mudar o que está guardado.
#[tauri::command]
pub fn voz_prever(
    state: State<'_, AppState>,
    texto: String,
    id_voz: String,
    sid: i32,
    velocidade: f32,
) -> Result<(), String> {
    state.voz.prever(&texto, &id_voz, sid, velocidade)
}

#[tauri::command]
pub fn voz_parar(state: State<'_, AppState>) {
    state.voz.parar_fala();
}

/// Liga o microfone. Fica ligado até `voz_transcrever`, até `voz_cancelar_escuta` ou
/// até a escuta acabar sozinha — o teto de 60 s ou um microfone que não abriu — e o
/// botão apaga junto nesses três caminhos.
#[tauri::command]
pub fn voz_ouvir(state: State<'_, AppState>) -> Result<(), String> {
    state.voz.ouvir()
}

/// Solta o microfone e devolve o texto. O Whisper é pesado o bastante para não
/// rodar na thread do comando: ela travaria a interface.
#[tauri::command]
pub async fn voz_transcrever(state: State<'_, AppState>) -> Result<String, String> {
    let voz = Arc::clone(&state.voz);
    tauri::async_runtime::spawn_blocking(move || voz.transcrever())
        .await
        .map_err(|e| tr("erros.vozTranscricaoNaoTerminou", &[("detalhe", &e.to_string())]))?
}

#[tauri::command]
pub fn voz_cancelar_escuta(state: State<'_, AppState>) {
    state.voz.descartar_escuta();
}

/// Inicia a busca de um modelo de voz e devolve na hora: o progresso chega por
/// evento, como no download dos pesos do LLM.
#[tauri::command]
pub async fn voz_baixar(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let espec = voz::modelo_de(&id, espec_servico(&id)?)?;
    let voz = Arc::clone(&state.voz);
    let cancel = voz
        .iniciar_download(&id)
        .ok_or_else(|| tr("erros.vozDownloadEmCurso", &[]))?;
    let raiz = voz.raiz().to_path_buf();
    let job = id.clone();
    tauri::async_runtime::spawn(async move {
        let emit = {
            let app = app.clone();
            move |event: VozEvento| {
                let _ = app.emit("voz-evento", &event);
            }
        };
        let outcome = voz::baixar::baixar(espec, &raiz, &cancel, emit.clone()).await;
        voz.encerrar_download(&job);
        match outcome {
            Ok(()) => {}
            // O flag é a prova de que foi o usuário que parou, não a rede.
            Err(_) if cancel.load(Ordering::Relaxed) => {
                emit(VozEvento::Cancelou { id: job });
            }
            Err(error) => {
                emit(VozEvento::Falhou { id: job, erro: report(error) });
            }
        }
    });
    Ok(())
}

/// O serviço de uma entrada do catálogo, lido da própria ficha: a UI não
/// precisa dizer se é fala ou escuta para baixar.
fn espec_servico(id: &str) -> Result<voz::Servico, String> {
    voz::modelos::encontrar(id)
        .map(|e| e.servico)
        .ok_or_else(|| tr("erros.vozModeloNaoCatalogado", &[("id", id)]))
}

#[tauri::command]
pub fn voz_baixar_cancelar(state: State<'_, AppState>, id: String) -> bool {
    state.voz.cancelar_download(&id)
}

/// Apaga um modelo de voz. Primeiro se solta a instância aberta — no Windows um
/// `.onnx` em uso não sai do disco — depois se remove a pasta.
#[tauri::command]
pub async fn voz_apagar(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let espec = voz::modelos::encontrar(&id)
        .ok_or_else(|| tr("erros.vozModeloNaoCatalogado", &[("id", &id)]))?;
    let voz = Arc::clone(&state.voz);
    if voz.baixando().contains(&id) {
        return Err(tr("erros.canceleDownload", &[]));
    }
    tauri::async_runtime::spawn_blocking(move || {
        voz.liberar(espec)?;
        voz::baixar::apagar(espec, voz.raiz()).map_err(report)
    })
    .await
    .map_err(|e| tr("erros.vozRemocaoNaoTerminou", &[("detalhe", &e.to_string())]))?
}

// ---------------------------------------------------------------------------
// Memória (RAG)
// ---------------------------------------------------------------------------

/// Tudo que a tela de memória pergunta de uma vez: o estado do motor e do
/// índice, mais as quants do codificador com o que o disco diz de cada uma. A
/// tela não precisa saber id nenhum para oferecer o download.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoMemoria {
    #[serde(flatten)]
    pub estado: memoria::Estado,
    pub codificadores: Vec<ModelStatus>,
}

#[tauri::command]
pub fn rag_estado(state: State<'_, AppState>) -> EstadoMemoria {
    // O fio decide a injeção; a tela mostra o que o núcleo realmente está
    // fazendo com ela, lido do grafo aplicado, não de um interruptor próprio.
    let fio = state.manager.ferramenta_ativa(local::CONECTOR, "buscar_memoria");
    EstadoMemoria {
        estado: state.memoria.estado(fio),
        codificadores: catalog::status_embeddings(&state.ai.models_root),
    }
}

/// Grava as escalas da memória e devolve o que valeu depois das faixas: o
/// número que a tela mostra é o número que o núcleo usou.
#[tauri::command]
pub fn rag_ajustar(
    state: State<'_, AppState>,
    ajustes: memoria::Ajustes,
) -> Result<memoria::Ajustes, String> {
    state.memoria.ajustar(ajustes).map_err(report)
}

/// Manda ler as pastas concedidas e as conversas salvas, e vectorizar o que
/// mudou. Devolve na hora: a varredura é longa e o progresso chega por evento,
/// como no download dos pesos. O erro já saiu como `Evento::Falhou` e ficou
/// guardado no estado, por isso aqui só o fio que não terminou é erro deste
/// comando.
#[tauri::command]
pub async fn rag_indexar(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let memoria = Arc::clone(&state.memoria);
    let conversas = Arc::clone(&state.conversas);
    tauri::async_runtime::spawn_blocking(move || {
        let emit = move |evento: memoria::Evento| {
            let _ = app.emit("memoria-evento", &evento);
        };
        // O leitor, e não a lista: a varredura é longa, e ela relê o histórico no
        // fim — o que foi apagado durante ela não volta pelo texto velho.
        let leitor = {
            let conversas = Arc::clone(&conversas);
            move || conversas.para_memoria()
        };
        let _ = memoria.indexar(leitor, emit);
    })
    .await
    .map_err(|e| tr("erros.memoriaIndexacaoNaoTerminou", &[("detalhe", &e.to_string())]))?;
    Ok(())
}

/// Pede a parada da varredura em curso. `false` é "não havia nada para parar",
/// e a tela distingue as duas coisas.
#[tauri::command]
pub fn rag_indexar_cancelar(state: State<'_, AppState>) -> bool {
    state.memoria.cancelar()
}

/// Apaga o índice. Os pesos do codificador ficam onde estão: o que sai é o
/// trabalho de ler as pastas, e ele é refeito a qualquer momento.
#[tauri::command]
pub fn rag_apagar(state: State<'_, AppState>) -> Result<(), String> {
    state.memoria.apagar().map_err(report)
}

/// Adianta a carga dos pesos do codificador para o tempo que a pessoa leva
/// digitando o primeiro pedido. O turno frio pagava a carga inteira antes da
/// primeira peça: medida em 3 089 ms e 3 178 ms de `modelo_de` dentro do bloco de
/// memória, contra 19 ms de busca com os pesos já de pé. É a primeira tecla do campo
/// que chama, e ela não toca na placa quando há turno em curso — gerar é o trabalho da
/// vez. O serviço é o de sempre, por `carregado()`, então um pedido que chega no meio
/// do aquecimento espera o mesmo carregamento em vez de abrir um segundo.
#[tauri::command]
pub fn memoria_aquecer(state: State<'_, AppState>) {
    if state.ai.active_turn().is_some() || state.memoria.ajustes().trechos == 0 {
        return;
    }
    if !state.memoria.tomar_aquecimento() {
        return;
    }
    let memoria = Arc::clone(&state.memoria);
    tauri::async_runtime::spawn_blocking(move || {
        // O erro morre aqui de propósito: aquecer é adiantar um trabalho que o turno
        // faria igual. Uma casa sem codificador instalado continua dizendo isso pela
        // tela de memória e pelo turno, não estourando na tecla de quem digita.
        let _ = memoria.aquecer();
        memoria.devolver_aquecimento();
    });
}

/// Adianta a carga dos pesos do modelo de conversa para o tempo que a pessoa leva
/// digitando o pedido. É o acordo que `memoria_aquecer` já tem com o codificador, aplicado
/// ao motor: a folga da casa devolve a placa quando ninguém procura os pesos, e o preço de
/// tê-la devolvido aparece no primeiro envio — medido nesta máquina, 15 483 ms para
/// levantar um 9B e 18 239 ms para responder uma palavra depois do descanso. Digitar é o
/// intervalo que existe de sobra entre a intenção e o clique, e escondê-lo atrás dele é o
/// que faz a folga sair de graça.
///
/// As recusas têm motivo cada. Um serviço cadastrado responde pela rede e um plugin de
/// agente responde pelo próprio binário: nenhum peso entra na placa, e adiantar uma carga de
/// gigabytes para um turno que não a usa é pagar pelo desperdício. É a mesma conta que
/// `run_chat_turn` faz no seu `na_placa` — se a rota de lá mudar, esta muda junto. O modelo é
/// o que a ponte serviria, `ponte::modelo_da`: o fixado do dono resolvido em ficha, não uma
/// segunda opinião sobre a rota: sem modelo fixado e sem nada na placa a ponte não escolhe (quem escolhe é o
/// roteador, dentro do turno), e um codificador, um id fora do catálogo ou uns pesos pela
/// metade não têm o que adiantar — é o turno que diz isso à pessoa. E turno em curso é a
/// placa trabalhando: a pessoa digita a resposta seguinte enquanto o modelo ainda escreve a
/// anterior, e o direito volta quando o turno acaba.
///
/// Um Enviar que chegue no meio da carga espera o motor terminar, e é o turno quem espera,
/// na thread de bloqueio — pela mesma carga que ele mesmo faria: os dois partem do modelo
/// fixado em `geracao.json` e da mesma conferência de pesos inteiros, a tecla por
/// `ponte::modelo_da` e o turno pelo seu próprio ramo (`commands.rs`, no `fixo` não vazio),
/// então os pesos que ela levanta são os que ele usaria. Mudou o fixado entre a
/// tecla e o clique, o turno troca os pesos depois, que é o que ele faria de qualquer jeito.
///
/// Assíncrono, e por contrato: a carga de gigabytes não pode correr na thread que desenha
/// — `contrato.rs::nenhum_comando_sincrono_espera_o_motor` nomeia este comando se a palavra
/// `async` sair daqui. O erro morre dentro da carga de propósito, como em `memoria_aquecer`:
/// aquecer é adiantar um trabalho que o turno faria igual, e uma casa sem os pesos inteiros
/// diz isso pela tela de modelos e pelo turno, não estourando na tecla de quem digita. Por
/// isso a resposta é sempre `Ok`: recusa não é falha, e a tecla não tem o que reportar.
#[tauri::command]
pub async fn motor_aquecer(state: State<'_, AppState>) -> Result<(), String> {
    let cadastro = crate::ai::provedores::arquivo()
        .map(|c| crate::ai::provedores::carregar(&c).0)
        .unwrap_or_default();
    let na_placa = match cadastro.escolha() {
        // O cliente abre e a resposta vem de fora: nenhum peso entra na placa.
        Fonte::Remoto(_) => false,
        // O plugin de agente recebe o prompt renderizado e devolve pelo stdout. A varredura
        // do diretório de plugins só acontece aqui, no braço que ela decide.
        Fonte::Local => crate::plugins::buscar(&cadastro.ativo).is_none(),
        // A rota do `opencode` carrega o motor antes de o filho falar, mesmo no braço grátis:
        // é dele que vêm o template, a janela e o tokenizer do turno.
        Fonte::Opencode => true,
    };
    if !na_placa {
        return Ok(());
    }
    let ai = Arc::clone(&state.ai);
    let Some(spec) = ponte::modelo_da(&ai) else {
        return Ok(());
    };
    if !ai.tomar_aquecimento(spec.id) {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = ai.preload(spec);
        ai.devolver_aquecimento();
    });
    Ok(())
}

/// Busca direta do usuário para a memória, sem passar pelo modelo: o mesmo `k`,
/// o mesmo piso e a mesma política de pastas da ferramenta. A primeira busca
/// carrega o codificador, por isso não roda na thread do comando.
#[tauri::command]
pub async fn memoria_buscar(
    state: State<'_, AppState>,
    consulta: String,
    trechos: u32,
) -> Result<Resposta, String> {
    let memoria = Arc::clone(&state.memoria);
    let conversas = Arc::clone(&state.conversas);
    tauri::async_runtime::spawn_blocking(move || {
        // O teste procura como o turno procura, e isso inclui estar atrás do
        // histórico: sem esta linha a tela mostraria "nada encontrado" para uma
        // conversa que o turno de agora já lembraria.
        let _ = memoria.revalidar_conversas(&conversas.para_memoria());
        memoria.buscar(&consulta, trechos, &[])
    })
        .await
        .map_err(|e| tr("erros.memoriaBuscaNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)
}

// ---------------------------------------------------------------------------
// Base de conhecimento
// ---------------------------------------------------------------------------

/// O censo da pasta `base/` com o que o índice hoje sabe dela. Os dois números
/// não se igualam por acaso: nota escrita com o codificador descarregado está na
/// pasta e fora do índice, e é a tela dizendo isso em voz alta que evita o
/// "escrevi e ele não lembra".
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoBase {
    /// Notas no disco agora, contidas na pasta.
    pub notas: usize,
    /// Bytes somados desses arquivos.
    pub bytes: u64,
    pub fixadas: usize,
    /// Peças de nota que têm vetor no índice. Menor que `notas` é a base escrita
    /// e ainda não aprendida, e é este par que a tela mostra junto.
    pub trechos_notas: usize,
    /// A varredura está segurando o índice: uma sincronização agora devolveria
    /// zero peças sem que nada esteja errado.
    pub indexando: bool,
    /// Por que a injeção automática vale ou não. A mesma palavra de `rag_estado`,
    /// porque é o mesmo motor decidindo.
    pub auto: &'static str,
}

/// O que o disco respondeu e o que o índice aprendeu, juntos de propósito: uma
/// escrita pela tela é o ciclo inteiro, e devolver só a primeira metade deixaria
/// a interface dizer "salvo" quando nenhuma peça entrou.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sincronizada {
    pub registro: base::Registro,
    pub sincronia: memoria::Sincronia,
    /// `true` só quando o id não estava na pasta antes da escrita. Prender uma
    /// nota que já estava lá responde `false`, e a tela não anuncia novidade.
    pub nova: bool,
}

#[tauri::command]
pub fn base_estado(state: State<'_, AppState>) -> Result<EstadoBase, String> {
    let lista = state.memoria.notas().map_err(report)?;
    let fio = state.manager.ferramenta_ativa(local::CONECTOR, "buscar_memoria");
    let estado = state.memoria.estado(fio);
    Ok(EstadoBase {
        notas: lista.notas,
        bytes: lista.bytes,
        fixadas: lista.fixadas,
        trechos_notas: estado.trechos_notas,
        indexando: estado.indexando,
        auto: estado.auto,
    })
}

/// As notas com o corpo delas, da mais mexida para a menos. É a lista que a tela
/// mostra e o editor abre; o censo vem junto, medido na mesma leitura.
#[tauri::command]
pub fn base_listar(state: State<'_, AppState>) -> Result<base::Lista, String> {
    state.memoria.notas().map_err(report)
}

/// O ciclo completo de uma nota escrita pela tela: grava o arquivo e põe o índice
/// atrás dele. Roda fora da thread do comando porque a segunda metade pode
/// carregar o codificador — a mesma razão de `memoria_buscar` ser assim.
#[tauri::command]
pub async fn base_escrever(
    state: State<'_, AppState>,
    titulo: String,
    corpo: String,
    nota: Option<String>,
    fixar: Option<bool>,
) -> Result<Sincronizada, String> {
    let memoria = Arc::clone(&state.memoria);
    tauri::async_runtime::spawn_blocking(move || -> Result<Sincronizada, String> {
        let raiz = memoria.raiz_base();
        // Lido antes da escrita: depois de o arquivo existir não há mais como
        // saber se a pasta já o conhecia.
        let antes = base::ids(raiz).map_err(report)?;
        let registro =
            base::escrever(raiz, &titulo, &corpo, nota.as_deref(), fixar).map_err(report)?;
        let nova = !antes.iter().any(|id| *id == registro.nota.id);
        let itens = lista_de_notas(&memoria)?;
        let sincronia = memoria.sincronizar_base(&itens).map_err(report)?;
        Ok(Sincronizada { registro, sincronia, nova })
    })
    .await
    .map_err(|e| tr("erros.baseNaoTerminou", &[("detalhe", &e.to_string())]))?
}

/// Apaga uma nota e tira as peças dela do índice na mesma viagem. Sem a
/// segunda metade, apagar o arquivo deixaria o texto lembrado — e memória que o
/// dono mandou esquecer não pode voltar na busca seguinte.
#[tauri::command]
pub async fn base_apagar(state: State<'_, AppState>, id: String) -> Result<base::Removida, String> {
    let memoria = Arc::clone(&state.memoria);
    tauri::async_runtime::spawn_blocking(move || -> Result<base::Removida, String> {
        let raiz = memoria.raiz_base();
        let removida = base::apagar(raiz, &id).map_err(report)?;
        let itens = lista_de_notas(&memoria)?;
        // A lista que entra já não tem o arquivo, e é por diferença que a peça sai.
        memoria.sincronizar_base(&itens).map_err(report)?;
        Ok(removida)
    })
    .await
    .map_err(|e| tr("erros.baseNaoTerminou", &[("detalhe", &e.to_string())]))?
}

/// Prende ou solta uma nota. Presa, ela entra no turno sem ser buscada, e é o
/// índice quem carrega essa decisão junto com a ficha da nota — por isso a
/// fixação sincroniza também, em vez de mexer só no arquivo.
#[tauri::command]
pub async fn base_fixar(
    state: State<'_, AppState>,
    id: String,
    fixada: bool,
) -> Result<Sincronizada, String> {
    let memoria = Arc::clone(&state.memoria);
    tauri::async_runtime::spawn_blocking(move || -> Result<Sincronizada, String> {
        let registro = base::fixar(memoria.raiz_base(), &id, fixada).map_err(report)?;
        let itens = lista_de_notas(&memoria)?;
        let sincronia = memoria.sincronizar_base(&itens).map_err(report)?;
        Ok(Sincronizada { registro, sincronia, nova: false })
    })
    .await
    .map_err(|e| tr("erros.baseNaoTerminou", &[("detalhe", &e.to_string())]))?
}

/// As notas como o disco as responde agora. Uma função só para os três comandos
/// acima porque a lista que entra no índice tem de ser a lida depois da escrita,
/// e não a que o pedido trouxe.
fn lista_de_notas(memoria: &Custodio) -> Result<Vec<Nota>, String> {
    Ok(memoria.notas().map_err(report)?.itens)
}

// ---------------------------------------------------------------------------
// Ajuste fino (adaptadores LoRA)
// ---------------------------------------------------------------------------

/// Os três comandos que mudam estado devolvem o estado inteiro, e não um "ok":
/// entre clicar e ver a resposta há uma cópia de arquivo e uma leitura de pesos
/// na placa, e o que a tela tem de mostrar é o que o motor respondeu depois
/// disso — não a intenção que tinha antes.
#[tauri::command]
pub fn adaptadores_estado(state: State<'_, AppState>) -> adaptadores::Estado {
    state.ai.estado_adaptadores()
}

/// Grava ligados e forças e põe os deltas sobre o modelo em memória. Um turno
/// em curso recusa: trocar pesos no meio de uma resposta entregaria um texto
/// escrito por dois modelos.
#[tauri::command]
pub async fn adaptadores_ajustar(
    state: State<'_, AppState>,
    ajustes: adaptadores::Ajustes,
) -> Result<adaptadores::Estado, String> {
    let ai = Arc::clone(&state.ai);
    tauri::async_runtime::spawn_blocking(move || ai.ajustar_adaptadores(ajustes))
        .await
        .map_err(|e| tr("erros.adaptadorOperacaoNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)
}

/// Importa um GGUF de adaptador para a pasta do aplicativo e já o liga na força
/// cheia. A cópia pode ser de duzentos megabytes, por isso não roda na thread do
/// comando.
#[tauri::command]
pub async fn adaptador_adicionar(
    state: State<'_, AppState>,
    caminho: String,
) -> Result<adaptadores::Estado, String> {
    let ai = Arc::clone(&state.ai);
    tauri::async_runtime::spawn_blocking(move || ai.importar_adaptador(Path::new(&caminho)))
        .await
        .map_err(|e| tr("erros.adaptadorOperacaoNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)
}

/// Apaga um adaptador: o arquivo da pasta e o pin que o ligava. Um arquivo da
/// placa em uso não sai do disco, daí a recusa quando há turno em curso.
#[tauri::command]
pub async fn adaptador_apagar(
    state: State<'_, AppState>,
    caminho: String,
) -> Result<adaptadores::Estado, String> {
    let ai = Arc::clone(&state.ai);
    tauri::async_runtime::spawn_blocking(move || ai.apagar_adaptador(Path::new(&caminho)))
        .await
        .map_err(|e| tr("erros.adaptadorOperacaoNaoTerminou", &[("detalhe", &e.to_string())]))?
        .map_err(report)
}
// ─── Runtime nativo ───────────────────────────────────────────────────────────

/// O que está instalado e o que falta, nas pastas que o carregador procura. É
/// presença, não conteúdo: a conferência de hash é `runtime_verificar`, porque
/// ler 46 MB a cada consulta de estado prenderia a interface.
#[tauri::command]
pub fn runtime_estado(state: State<'_, AppState>) -> Vec<runtime::EstadoPacote> {
    runtime::estado(&state.ai.dlls)
}

/// Confere o conteúdo de cada DLL contra o SHA256SUMS.txt versionado. Roda fora
/// da thread da janela: são dezenas de megabytes de hash.
#[tauri::command]
pub async fn runtime_verificar(state: State<'_, AppState>) -> Result<Vec<runtime::Veredito>, String> {
    let dlls = state.ai.dlls.clone();
    tauri::async_runtime::spawn_blocking(move || runtime::verificar(&dlls))
        .await
        .map_err(|e| tr("erros.runtimeOperacaoNaoTerminou", &[("detalhe", &e.to_string())]))
}

/// Instala o que falta e devolve imediatamente: o progresso chega por evento, e
/// a UI não pode ficar presa num invoke de 46 MB.
#[tauri::command]
pub async fn runtime_instalar(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<(), String> {
    let cancel = {
        let mut job = crate::state::trava_estado(&state.runtime_job);
        if job.is_some() {
            return Err(tr("erros.runtimeEmCurso", &[]));
        }
        let novo = Arc::new(AtomicBool::new(false));
        *job = Some(Arc::clone(&novo));
        novo
    };
    let destino = state.runtime_dir.clone();
    tauri::async_runtime::spawn(async move {
        let emit = {
            let app = app.clone();
            move |evento: runtime::Evento| {
                let _ = app.emit("runtime-evento", &evento);
            }
        };
        let _ = runtime::instalar(&destino, &ids, &cancel, emit).await;
        // O slot tem de ser devolvido mesmo quando a instalação falha: sem isto
        // a segunda tentativa diria "já em curso" para sempre.
        let estado = app.state::<AppState>();
        *crate::state::trava_estado(&estado.runtime_job) = None;
    });
    Ok(())
}

#[tauri::command]
pub fn runtime_cancelar(state: State<'_, AppState>) -> Result<(), String> {
    let job = crate::state::trava_estado(&state.runtime_job);
    match job.as_ref() {
        Some(cancel) => {
            cancel.store(true, Ordering::Relaxed);
            Ok(())
        }
        None => Err(tr("erros.runtimeNadaEmCurso", &[])),
    }
}

// ─── Bancada ──────────────────────────────────────────────────────────────────

/// Os casos da suíte, para a tela desenhar a lista antes de a primeira medida
/// existir. Um caso que ainda não rodou não é um caso aprovado.
#[tauri::command]
pub fn bancada_casos() -> Vec<&'static str> {
    crate::bancada::CASOS.to_vec()
}

/// O modelo que a bancada vai usar: o fixado pelo dono, senão o que já está em
/// memória, senão o menor que a máquina tem inteiro. É a ordem do turno de
/// conversa sem o roteador por meio — a bancada mede um modelo, não uma escolha.
fn bancada_spec(ai: &AiRuntime) -> Option<&'static ModelSpec> {
    let fixo = ai.ajustes().modelo;
    let fixo = fixo.trim();
    if !fixo.is_empty() {
        if let Some(spec) = catalog::find(fixo) {
            if catalog::status(&ai.models_root, spec).complete {
                return Some(spec);
            }
        }
    }
    if let Some(id) = ai.loaded_id() {
        if let Some(spec) = catalog::find(&id) {
            if catalog::status(&ai.models_root, spec).complete {
                return Some(spec);
            }
        }
    }
    catalog::CATALOG
        .iter()
        .filter(|m| m.genero != crate::ai::catalog::Genero::Embeddings)
        .filter(|m| catalog::status(&ai.models_root, m).complete)
        .min_by_key(|m| m.weights_bytes)
}

/// Roda a suíte e devolve na hora: as medidas chegam por evento, uma por caso,
/// porque a bancada gera texto de verdade e isso leva segundos.
#[tauri::command]
pub async fn bancada_rodar(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let ai = Arc::clone(&state.ai);
    let Some(reserva) = ai.reservar_dono() else {
        return Err(tr("erros.turnoEmAndamento", &[]));
    };
    let spec = bancada_spec(&ai);
    let cancel = reserva.cancel();
    let gerente = Arc::clone(&state.manager);
    let resultado = tauri::async_runtime::spawn_blocking(move || {
        let emit = {
            let app = app.clone();
            move |evento: crate::bancada::Evento| {
                let _ = app.emit("bancada-evento", &evento);
            }
        };
        let resultado = crate::bancada::rodar(&ai, &gerente, spec, &cancel, emit);
        drop(reserva);
        resultado
    })
    .await;
    resultado
        .map_err(|e| tr("erros.turnoNaoTerminou", &[("detalhe", &e.to_string())]))?;
    Ok(())
}

/// A bancada toma o motor como um turno toma, então é o mesmo cancelador que a
/// para. Não há segundo interruptor a divergir do primeiro.
#[tauri::command]
pub fn bancada_cancelar(state: State<'_, AppState>) -> Result<(), String> {
    let Some(turno) = state.ai.active_turn() else {
        return Err(tr("erros.nadaEmCurso", &[]));
    };
    state.ai.request_cancel(turno.id);
    state.manager.cancel_turn(turno.id);
    Ok(())
}

// ---------------------------------------------------------------------------
// Rede
// ---------------------------------------------------------------------------

/// O estado da porta, como a tela o vê: se a busca existe e de quais hosts ela
/// aceita voltar. Não há texto explicativo aqui de propósito — a política desta
/// casa é que um interruptor se nomeia sozinho. Os hosts são dados, não prosa: é
/// a allowlist real de `web.rs`, lida da mesma lista que o validador usa.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoRede {
    pub ativa: bool,
    pub hosts: Vec<&'static str>,
    /// Quantas consultas o cache desta sessão segura agora. É um estado lido, não
    /// uma promessa: um número que ninguém lê é o cache que pode estar morto sem
    /// que a tela diga.
    pub consultas: usize,
}

fn estado_rede() -> EstadoRede {
    EstadoRede {
        ativa: local::web::habilitada(),
        hosts: local::web::hosts_permitidos(),
        consultas: local::web::consultas_guardadas(),
    }
}

#[tauri::command]
pub fn rede_estado() -> EstadoRede {
    estado_rede()
}

/// Liga ou desliga a busca. Escreve no arquivo que o catálogo leu na abertura —
/// `state.rede_path` — e não em segunda cópia nenhuma: dois lugares a marcar a
/// mesma escolha é a escolha que diverge no próximo boot.
///
/// Síncrono como `set_locale` e pelo mesmo motivo: gravar um JSON de uma chave e
/// remontar o catálogo embutido não espera motor nem rede, e um comando de tela
/// que espera o motor é a janela que congela.
#[tauri::command]
pub fn rede_ajustar(state: State<'_, AppState>, ativa: bool) -> Result<EstadoRede, String> {
    local::web::definir(&state.rede_path, ativa).map_err(report)?;
    // O catálogo é montado com a escolha em memória: sem isto a ferramenta
    // continuaria anunciada (ou ausente) até o próximo idioma trocado.
    state.manager.recarregar_embutido();
    Ok(estado_rede())
}

// ═══════════════════════════════════════════════════════════════════════════
// CLIPBOARD — histórico, fixar, remover, colar
// ═══════════════════════════════════════════════════════════════════════════

#[tauri::command]
pub fn clipboard_historico() -> Vec<crate::clipboard::ClipboardItem> {
    crate::clipboard::ler_clipboard()
}

#[tauri::command]
pub fn clipboard_fixar(id: u64) -> bool {
    crate::clipboard::fixar_item(id)
}

#[tauri::command]
pub fn clipboard_remover(id: u64) -> bool {
    crate::clipboard::remover_item(id)
}

#[tauri::command]
pub fn clipboard_limpar() {
    crate::clipboard::limpar_historico();
}

#[tauri::command]
pub fn clipboard_colar(texto: String) -> bool {
    crate::clipboard::escrever_clipboard(&texto)
}

// ═══════════════════════════════════════════════════════════════════════════
// SYSTEM UTILS — info sistema, rede, processos
// ═══════════════════════════════════════════════════════════════════════════

#[tauri::command]
pub fn sistema_info() -> crate::system_utils::InfoSistema {
    crate::system_utils::info_sistema()
}

#[tauri::command]
pub fn sistema_rede() -> crate::system_utils::InfoRede {
    crate::system_utils::info_rede()
}

#[tauri::command]
pub fn sistema_processos() -> Vec<crate::system_utils::ProcessoInfo> {
    crate::system_utils::lista_processos()
}

// ---------------------------------------------------------------------------
// O IDE: o projeto aberto, a árvore, o editor e a busca da tela
//
// Nada aqui decide alcance de disco: os caminhos passam todos por
// `Pastas::resolver`, a mesma porta por onde o agente entra. Abrir um projeto é
// conceder a pasta dele — e quando a pasta já está dentro de uma concedida, não
// há concessão nova a pedir.
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecenteView {
    pub caminho: String,
    pub nome: String,
    pub aberto: u64,
}

/// O que a janela pergunta ao abrir: onde o dono estava, e onde ele esteve.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeEstado {
    pub raiz: Option<String>,
    pub nome: Option<String>,
    pub abertas: Vec<String>,
    pub ativa: Option<String>,
    pub recentes: Vec<RecenteView>,
}

fn estado_de(projeto: &crate::ide::Projeto) -> IdeEstado {
    IdeEstado {
        raiz: projeto.raiz.as_ref().map(|p| p.display().to_string()),
        nome: projeto.nome(),
        abertas: projeto.abertas.iter().map(|p| p.display().to_string()).collect(),
        ativa: projeto.ativa.as_ref().map(|p| p.display().to_string()),
        recentes: projeto
            .recentes
            .iter()
            .map(|r| RecenteView {
                caminho: r.caminho.display().to_string(),
                nome: r
                    .caminho
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| r.caminho.display().to_string()),
                aberto: r.aberto,
            })
            .collect(),
    }
}

/// A raiz do projeto aberto, dita em texto para os comandos que varrem o
/// projeto. Sem projeto não há varredura: a recusa é a mesma de `semPastas`,
/// porque a causa é a mesma — o aplicativo não tem onde procurar.
fn raiz_do_projeto(state: &AppState) -> Result<String, String> {
    let projeto = crate::state::trava_leitura(&state.projeto);
    projeto
        .raiz
        .as_ref()
        .map(|p| p.display().to_string())
        .ok_or_else(|| tr("erros.semPastas", &[]))
}

#[tauri::command]
pub fn ide_estado(state: State<'_, AppState>) -> IdeEstado {
    estado_de(&crate::state::trava_leitura(&state.projeto))
}

/// Quem manda abrir uma pasta, e com que direito.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Abertura {
    /// Um pedido do dono na tela da IDE. Abrir é conceder: a pasta entra em
    /// `pastas.json` e os conectores locais reataam nela, para o agente enxergar
    /// o mesmo alcance que a janela.
    Pedida,
    /// A IDE indo atrás da conversa que abriu na tela. Não concede nada: uma
    /// pasta que o dono revogou na tela de pastas não volta a estar liberada
    /// porque um arquivo de conversa lembra do caminho dela.
    Seguindo,
}

/// As duas cercas antes de abrir um projeto, ditas antes de qualquer escrita.
///
/// A raiz do aplicativo entra como parâmetro porque ela é o checkout deste
/// disco: numa instalação de pacote não há checkout nenhum (`None`) e a guarda se
/// desliga sozinha, e um teste que dependesse do executável estar onde a
/// developing está não provaria a regra, provaria a máquina.
fn recusa_da_abertura(
    real: &std::path::Path,
    fonte: Option<&std::path::Path>,
    concedida: bool,
    modo: Abertura,
) -> Option<String> {
    // O fonte do aplicativo não é projeto. A guarda antiga deixava abrir e
    // marcava cada aba como somente-leitura — o resultado medido foi a janela
    // inteira caindo no checkout de onde o Aether roda, um editor em que nada se
    // edita. Ler o fonte continua livre (as ferramentas de arquivo e a busca não
    // pedem projeto); o que passou a ser recusado é ele ser a raiz da IDE.
    if fonte.is_some_and(|fonte| crate::local::proprio::contida(fonte, real)) {
        return Some(report(anyhow::anyhow!(tr(
            "ide.raizEFonte",
            &[("caminho", &real.display().to_string())]
        ))));
    }
    // A IDE indo atrás da conversa não concede nada: o dono pode ter revogado a
    // pasta na tela de pastas, e um arquivo de conversa não anula uma revogação.
    if !concedida && modo == Abertura::Seguindo {
        return Some(report(anyhow::anyhow!(tr(
            "erros.foraDasPastas",
            &[("caminho", &real.display().to_string())]
        ))));
    }
    None
}

/// O caminho de uma pasta para o projeto da IDE, e a conversa que o acompanha.
///
/// Uma função só porque são uma coisa só: o projeto aberto é o da conversa que
/// está na tela, e a conversa na tela é a dona do projeto aberto. Os dois comandos
/// abaixo diferem apenas na `Abertura`.
async fn abrir_pasta(
    app: &AppHandle,
    state: &State<'_, AppState>,
    pedido: &str,
    modo: Abertura,
) -> Result<IdeEstado, String> {
    let real = Pastas::real(pedido).map_err(report)?;
    let concedida = {
        let pastas = crate::state::trava_leitura(&state.pastas);
        pastas.raizes.iter().any(|r| real.starts_with(r))
    };
    if let Some(recusa) =
        recusa_da_abertura(&real, crate::local::proprio::raiz(), concedida, modo)
    {
        return Err(recusa);
    }
    if !concedida {
        {
            let mut pastas = crate::state::trava_escrita(&state.pastas);
            pastas.conceder(&real.display().to_string()).map_err(report)?;
            pastas.salvar(&state.pastas_path).map_err(report)?;
        }
        reacoplar_pastas(app, &Arc::clone(&state.manager)).await;
    }
    // A conversa primeiro, o projeto depois: se apontar a pasta falhar, nada da
    // janela mudou e a recusa é verdadeira. Na ordem inversa ficaria um projeto
    // aberto que nenhuma conversa reconhece.
    let ativa = state.conversas.estado().ativa;
    if let Some(id) = ativa.as_deref() {
        state.conversas.definir_pasta(id, Some(real.clone())).map_err(report)?;
    }
    let saida = {
        let mut projeto = crate::state::trava_escrita(&state.projeto);
        projeto.abrir(real);
        projeto.salvar(&state.projeto_path).map_err(report)?;
        estado_de(&projeto)
    };
    Ok(saida)
}

/// Abre um projeto e o adota como pasta da conversa ativa.
#[tauri::command]
pub async fn ide_abrir(
    app: AppHandle,
    state: State<'_, AppState>,
    caminho: String,
) -> Result<IdeEstado, String> {
    abrir_pasta(&app, &state, &caminho, Abertura::Pedida).await
}

/// A IDE acompanhando a conversa: abre a pasta dela sem conceder nada de novo.
/// Recusa dizendo o motivo — a tela mostra a recusa em vez de deixar o editor
/// mudo apontando para o projeto de outra conversa.
#[tauri::command]
pub async fn ide_seguir(
    app: AppHandle,
    state: State<'_, AppState>,
    caminho: String,
) -> Result<IdeEstado, String> {
    abrir_pasta(&app, &state, &caminho, Abertura::Seguindo).await
}

/// Fecha o projeto. As pastas concedidas ficam onde o dono as deixou: fechar a
/// janela não é revogar a permissão que ele deu — revogar é botao da tela de
/// pastas, e tem o comando próprio dele.
#[tauri::command]
pub fn ide_fechar(state: State<'_, AppState>) -> Result<IdeEstado, String> {
    let (saida, raiz) = {
        let mut projeto = crate::state::trava_escrita(&state.projeto);
        let raiz = projeto.raiz.clone();
        projeto.fechar();
        projeto.salvar(&state.projeto_path).map_err(report)?;
        (estado_de(&projeto), raiz)
    };
    // Fechado o projeto, fechada a escuta: um vigia da raiz que não está mais na
    // tela é uma thread lendo disco por uma janela que já desistiu dele. As pastas
    // concedidas continuam de pé — o que acaba é a vigilância.
    crate::ide::vigia::desligar(&state.vigia, raiz.as_deref());
    Ok(saida)
}

/// A sessão de abas, gravada quando a tela muda. O texto vai inteiro porque a
/// ordem das abas é do dono, e reordenar aba é uma escolha que sobrevive à janela.
#[tauri::command]
pub fn ide_abas(
    state: State<'_, AppState>,
    abertas: Vec<String>,
    ativa: Option<String>,
) -> Result<IdeEstado, String> {
    let mut projeto = crate::state::trava_escrita(&state.projeto);
    projeto.abertas = abertas.into_iter().map(std::path::PathBuf::from).collect();
    projeto.ativa = ativa.map(std::path::PathBuf::from);
    projeto.salvar(&state.projeto_path).map_err(report)?;
    Ok(estado_de(&projeto))
}

#[tauri::command]
pub fn arvore_filhos(
    state: State<'_, AppState>,
    caminho: String,
    mostrar_ignoradas: bool,
) -> Result<arvore::Folha, String> {
    let pastas = crate::state::trava_leitura(&state.pastas);
    arvore::filhos(&pastas, &caminho, mostrar_ignoradas).map_err(report)
}

#[tauri::command]
pub fn arquivo_abrir(state: State<'_, AppState>, caminho: String) -> Result<arvore::Texto, String> {
    let pastas = crate::state::trava_leitura(&state.pastas);
    arvore::ler(&pastas, &caminho).map_err(report)
}

/// Grava o texto do editor. `esperado` é o carimbo com que o arquivo foi lido:
/// trocado por outra mão no meio tempo, a gravação recusa em vez de passar por
/// cima do agente ou do git.
#[tauri::command]
pub fn arquivo_gravar(
    state: State<'_, AppState>,
    caminho: String,
    conteudo: String,
    esperado: Option<u64>,
) -> Result<arvore::Gravado, String> {
    let pastas = crate::state::trava_leitura(&state.pastas);
    // A invalidação do cache de busca acontece dentro de `escrever_atomico`, no
    // ponto exato do rename: é por isso que a tela grava por aquela função e
    // não por um `fs::write` próprio.
    arvore::gravar(&pastas, &caminho, &conteudo, esperado).map_err(report)
}

#[tauri::command]
pub fn arquivo_criar(
    state: State<'_, AppState>,
    pasta: String,
    nome: String,
    conteudo: Option<String>,
) -> Result<arvore::Gravado, String> {
    let pedido = arvore::Novo { pasta, nome };
    let pastas = crate::state::trava_leitura(&state.pastas);
    arvore::criar(&pastas, &pedido, conteudo.as_deref()).map_err(report)
}

#[tauri::command]
pub fn arquivo_renomear(
    state: State<'_, AppState>,
    caminho: String,
    nome: String,
) -> Result<arvore::Gravado, String> {
    let saida = {
        let mut projeto = crate::state::trava_escrita(&state.projeto);
        let antes = std::path::PathBuf::from(&caminho);
        let pastas = crate::state::trava_leitura(&state.pastas);
        let gravado = arvore::renomear(&pastas, &caminho, &nome).map_err(report)?;
        // A aba acompanha o nome: fechar e reabrir por causa de um F2 faria o
        // dono perder o ponto do texto em que estava.
        projeto.trocar_aba(&antes, std::path::PathBuf::from(&gravado.caminho));
        let _ = projeto.salvar(&state.projeto_path);
        gravado
    };
    Ok(saida)
}

#[tauri::command]
pub fn arquivo_apagar(
    state: State<'_, AppState>,
    caminho: String,
    recursivo: bool,
) -> Result<String, String> {
    let alvo = {
        let pastas = crate::state::trava_leitura(&state.pastas);
        arvore::apagar(&pastas, &caminho, recursivo).map_err(report)?
    };
    {
        let mut projeto = crate::state::trava_escrita(&state.projeto);
        let apagado = std::path::Path::new(&alvo);
        let restantes: Vec<std::path::PathBuf> = projeto
            .abertas
            .iter()
            .filter(|aba| !aba.starts_with(apagado))
            .cloned()
            .collect();
        projeto.abertas = restantes;
        if projeto.ativa.as_ref().is_some_and(|a| a.starts_with(apagado)) {
            projeto.ativa = projeto.abertas.last().cloned();
        }
        let _ = projeto.salvar(&state.projeto_path);
    }
    Ok(alvo)
}

/// O `Ctrl+P`: o dono digita parte do nome e a lista aparece.
#[tauri::command]
pub fn arquivos_por_nome(
    state: State<'_, AppState>,
    termo: String,
) -> Result<arvore::NomesEncontrados, String> {
    let raiz = raiz_do_projeto(&state)?;
    let pastas = crate::state::trava_leitura(&state.pastas);
    arvore::procurar_nomes(&pastas, &raiz, &termo).map_err(report)
}

#[tauri::command]
pub fn busca_no_projeto(
    state: State<'_, AppState>,
    pedido: busca::Pedido,
) -> Result<busca::Resultado, String> {
    let raiz = raiz_do_projeto(&state)?;
    let pastas = crate::state::trava_leitura(&state.pastas);
    busca::procurar(&pastas, &raiz, &pedido).map_err(report)
}

#[tauri::command]
pub fn busca_substituir(
    state: State<'_, AppState>,
    pedido: busca::Pedido,
    por: String,
) -> Result<busca::Troca, String> {
    let raiz = raiz_do_projeto(&state)?;
    let pastas = crate::state::trava_leitura(&state.pastas);
    busca::substituir(&pastas, &raiz, &pedido, &por).map_err(report)
}

/// O terminal da IDE: uma casca real por aba, com os bytes indo e vindo por
/// evento. A sessão vive no estado do aplicativo e morre com ele.
#[tauri::command]
pub fn terminal_abrir(
    app: AppHandle,
    state: State<'_, AppState>,
    colunas: u16,
    linhas: u16,
) -> Result<crate::ide::terminal::Abertura, String> {
    let raiz = raiz_do_projeto(&state)?;
    crate::ide::terminal::abrir(&app, &state.terminal, std::path::Path::new(&raiz), colunas, linhas)
        .map_err(report)
}

#[tauri::command]
pub fn terminal_escrever(
    state: State<'_, AppState>,
    sessao: String,
    dados: String,
) -> Result<(), String> {
    // O front manda os bytes que a pessoa digitou em base64: um Enter é um
    // byte, e um acento são dois — nenhum dos dois cabe num `char`.
    use base64::Engine as _;
    let crus = base64::engine::general_purpose::STANDARD
        .decode(dados.as_bytes())
        .map_err(|e| report(anyhow::anyhow!("o terminal recebeu bytes que não são base64: {e}")))?;
    crate::ide::terminal::escrever(&state.terminal, &sessao, &crus).map_err(report)
}

#[tauri::command]
pub fn terminal_redimensionar(
    state: State<'_, AppState>,
    sessao: String,
    colunas: u16,
    linhas: u16,
) -> Result<(), String> {
    crate::ide::terminal::redimensionar(&state.terminal, &sessao, colunas, linhas).map_err(report)
}

#[tauri::command]
pub fn terminal_fechar(state: State<'_, AppState>, sessao: String) -> bool {
    crate::ide::terminal::fechar(&state.terminal, &sessao)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessaoDeTerminal {
    pub sessao: String,
    pub pid: Option<u32>,
    pub viva: bool,
}

#[tauri::command]
pub fn terminal_listar(state: State<'_, AppState>) -> Vec<SessaoDeTerminal> {
    crate::ide::terminal::listar(&state.terminal)
        .into_iter()
        .map(|(sessao, pid, viva)| SessaoDeTerminal { sessao, pid, viva })
        .collect()
}

// ---------------------------------------------------------------------------
// O git da IDE
//
// A CLI do sistema é quem responde: o `.gitconfig`, o credential helper e os
// hooks do dono continuam valendo. Os caminhos são todos relativos à raiz e
// passam por `dentro_do_projeto` antes de virar argumento.
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn git_estado(state: State<'_, AppState>) -> Result<crate::ide::git::EstadoGit, String> {
    let raiz = raiz_do_projeto(&state)?;
    crate::ide::git::estado(std::path::Path::new(&raiz)).map_err(report)
}

#[tauri::command]
pub fn git_filas(state: State<'_, AppState>) -> Result<Vec<crate::ide::git::Fila>, String> {
    let raiz = raiz_do_projeto(&state)?;
    crate::ide::git::filas(std::path::Path::new(&raiz)).map_err(report)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoDeDiff {
    pub caminho: String,
    #[serde(default)]
    pub encenado: bool,
}

#[tauri::command]
pub fn git_diff(
    state: State<'_, AppState>,
    pedido: PedidoDeDiff,
) -> Result<crate::ide::git::Diff, String> {
    let raiz = raiz_do_projeto(&state)?;
    let base = std::path::Path::new(&raiz);
    let dentro = crate::ide::git::dentro_do_projeto(base, &pedido.caminho).map_err(report)?;
    crate::ide::git::diff(base, &dentro, pedido.encenado).map_err(report)
}

/// A ação que a tela pede, em forma de texto. Uma enum fechada: não há comando
/// livre vindo do front, e é isso que impede a janela de chamar um `clean -fdx`.
#[derive(Deserialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub enum PedidoDeAcao {
    Encenar { caminhos: Vec<String> },
    Desencenar { caminhos: Vec<String> },
    Comitar { mensagem: String },
    Descartar { caminhos: Vec<String> },
    Trocar { nome: String, #[serde(default)] criar: bool },
    Trazer,
    Puxar,
    Empurrar,
}

/// O lado de lá do diff: o mesmo caminho que `git_diff` recebe, mas devolvido
/// inteiro, porque a aba de duas colunas compara documentos, não hunks. A base é
/// nomeada e não um `encenado`: o `git diff` da linha suja compara índice e
/// trabalho, o `--cached` da linha encenada compara cabeça e índice.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PedidoDeOriginal {
    pub caminho: String,
    pub base: BaseDoOriginal,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BaseDoOriginal {
    Cabeca,
    Indice,
}

#[tauri::command]
pub fn git_original(
    state: State<'_, AppState>,
    pedido: PedidoDeOriginal,
) -> Result<crate::ide::git::Original, String> {
    let raiz = raiz_do_projeto(&state)?;
    let base = std::path::Path::new(&raiz);
    let dentro = crate::ide::git::dentro_do_projeto(base, &pedido.caminho).map_err(report)?;
    let origem = match pedido.base {
        BaseDoOriginal::Cabeca => crate::ide::git::Base::Cabeca,
        BaseDoOriginal::Indice => crate::ide::git::Base::Indice,
    };
    crate::ide::git::original(base, &dentro, origem).map_err(report)
}

#[tauri::command]
pub fn git_acao(state: State<'_, AppState>, acao: PedidoDeAcao) -> Result<String, String> {
    let raiz = raiz_do_projeto(&state)?;
    let base = std::path::Path::new(&raiz);
    let contido = |lista: Vec<String>| -> Result<Vec<String>, String> {
        lista
            .iter()
            .map(|c| crate::ide::git::dentro_do_projeto(base, c).map_err(report))
            .collect()
    };
    let pedida = match acao {
        PedidoDeAcao::Encenar { caminhos } => crate::ide::git::Acao::Encenapar(contido(caminhos)?),
        PedidoDeAcao::Desencenar { caminhos } => {
            crate::ide::git::Acao::Desencenapar(contido(caminhos)?)
        }
        PedidoDeAcao::Comitar { mensagem } => {
            if mensagem.trim().is_empty() {
                return Err(report(anyhow::anyhow!("o commit precisa de uma mensagem")));
            }
            crate::ide::git::Acao::Comitar { mensagem }
        }
        PedidoDeAcao::Descartar { caminhos } => crate::ide::git::Acao::Descartar(contido(caminhos)?),
        PedidoDeAcao::Trocar { nome, criar } => {
            if nome.trim().is_empty() {
                return Err(report(anyhow::anyhow!("o ramo precisa de um nome")));
            }
            crate::ide::git::Acao::Trocar { nome, criar }
        }
        PedidoDeAcao::Trazer => crate::ide::git::Acao::Trazer,
        PedidoDeAcao::Puxar => crate::ide::git::Acao::Puxar,
        PedidoDeAcao::Empurrar => crate::ide::git::Acao::Empurrar,
    };
    // `fetch`, `pull` e `push` falam com a máquina de outra gente: são lentos, e
    // rodar na thread do comando não trava a janela — os outros comandos da IDE
    // seguem respondendo enquanto a rede trabalha.
    crate::ide::git::agir(base, &pedida).map_err(report)
}

#[tauri::command]
pub fn problemas_portador(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let raiz = raiz_do_projeto(&state)?;
    Ok(crate::ide::problemas::Portador::detectar(std::path::Path::new(&raiz))
        .map(|p| p.chave().to_string()))
}

#[tauri::command]
pub fn problemas_rodar(
    app: AppHandle,
    state: State<'_, AppState>,
    portador: Option<String>,
) -> Result<String, String> {
    use crate::ide::problemas::Portador;
    let raiz = raiz_do_projeto(&state)?;
    let base = std::path::Path::new(&raiz);
    let escolhido = match portador.as_deref() {
        Some("cargo") => Portador::Cargo,
        Some("clippy") => Portador::Clippy,
        Some("tsc") => Portador::Tsc,
        Some(outro) => {
            return Err(report(anyhow::anyhow!("não há portador chamado `{outro}`")));
        }
        None => Portador::detectar(base)
            .ok_or_else(|| report(anyhow::anyhow!("a raiz não tem Cargo.toml nem package.json")))?,
    };
    crate::ide::problemas::rodar(&app, base, escolhido).map_err(report)?;
    Ok(escolhido.chave().to_string())
}

/// O vigia de disco da IDE: liga a escuta da raiz do projeto, recursiva, com um
/// watcher por raiz.
///
/// Vigiar é ler, então o caminho passa pelo portão de `Pastas::resolver` antes de
/// o `notify` encostar em qualquer diretório: a janela não pode escutar uma pasta
/// que o dono não concedeu — nem descobrir, pelo evento, o que a árvore esconde.
#[tauri::command]
pub fn ide_vigia_ligar(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::ide::vigia::Situacao, String> {
    let raiz = raiz_do_projeto(&state)?;
    let pedida = {
        let pastas = crate::state::trava_leitura(&state.pastas);
        pastas.resolver(&raiz).map_err(report)?
    };
    crate::ide::vigia::ligar(&app, &state.vigia, &pedida).map_err(report)
}

/// Desliga a escuta da raiz do projeto. Parar é devolver ao sistema o handle de
/// vigilância e derrubar a thread do laço: feito pela metade, o vigia continua
/// acordado depois que a tela desistiu dele.
#[tauri::command]
pub fn ide_vigia_desligar(state: State<'_, AppState>) -> Result<crate::ide::vigia::Situacao, String> {
    let raiz = raiz_do_projeto(&state)?;
    Ok(crate::ide::vigia::desligar(&state.vigia, Some(std::path::Path::new(&raiz))))
}

// ---------------------------------------------------------------------------
// Os canais de fora: a ponta de entrada
//
// Um canal é uma porta, não um processo: a escuta é única para todos os canais, como
// a da ponte, e publicar um canal é dar a ele um endereço e um segredo. Nada aqui
// abre um processo por plataforma — as plataformas oficiais entrariam como tipos
// novos de canal, e nenhuma muda estas linhas.
// ---------------------------------------------------------------------------

/// Os canais ligados, em cartão: conta as sessões, não as traz. A tela relê isto a
/// cada pintura, e cartão é índice — não tem campo para o corpo de uma sessão.
#[tauri::command]
pub fn canais_listar() -> Vec<CanalCartao> {
    canais::listagem()
}

/// As sessões de um canal, com as instruções de cada uma. Sob demanda: é a leitura
/// que a tela faz quando alguém escolhe um canal para ver quem fala com ele.
#[tauri::command]
pub fn canais_sessoes(id: String) -> Vec<Sessao> {
    canais::sessoes(&id)
}

/// Um canal novo. O id é escrito pela pessoa e conferido no registro: é um slug, e
/// um id que atravessa a barra apontaria para outro lugar no disco.
#[tauri::command]
pub fn canais_criar(
    id: String,
    nome: String,
    tipo: Tipo,
    instrucoes: String,
) -> Result<CanalCartao, String> {
    canais::criar(&id, &nome, tipo, &instrucoes).map_err(report)
}

#[tauri::command]
pub fn canais_remover(id: String) -> Result<(), String> {
    canais::remover(&id).map_err(report)
}

/// A ordem do canal: o que o agente cumpre em toda sessão dele.
#[tauri::command]
pub fn canais_definir_instrucoes(id: String, texto: String) -> Result<CanalCartao, String> {
    canais::definir_instrucoes(&id, &texto).map_err(report)
}

/// Ligar e desligar um canal. Desligar fecha a porta da recusa, não apaga nada: as
/// sessões e as conversas continuam lá.
#[tauri::command]
pub fn canais_definir_ativo(id: String, ativo: bool) -> Result<CanalCartao, String> {
    canais::definir_ativo(&id, ativo).map_err(report)
}

/// Ligar um agente ao canal. `None` desliga o agente: um canal sem agente recusa em
/// vez de deixar a mensagem de fora cair no chão.
#[tauri::command]
pub fn canais_vincular_agente(id: String, agente: Option<String>) -> Result<CanalCartao, String> {
    canais::vincular_agente(&id, agente).map_err(report)
}

/// As instruções que a pessoa passou para uma sessão do canal. A sessão tem de já
/// existir: uma instrução escrita para uma chave que nunca mandou mensagem valeria
/// para uma conversa que ninguém teve.
#[tauri::command]
pub fn canais_definir_instrucoes_sessao(
    canal_id: String,
    chave: String,
    texto: String,
) -> Result<Sessao, String> {
    canais::definir_instrucoes_sessao(&canal_id, &chave, &texto).map_err(report)
}

/// Onde a porta está de pé, para onde ela escuta e quantas recusas de estado
/// devolveu. Leitura: nada aqui levanta nada.
#[tauri::command]
pub fn canais_estado() -> canais::Estado {
    canais::porta::estado()
}

/// Dar um endereço a um canal, com o segredo que a plataforma de fora precisa
/// trazer. O segredo só existe enquanto a porta está de pé, e se copia uma vez — o
/// mesmo acordo do token da ponte e do servidor MCP.
#[tauri::command]
pub async fn canais_publicar(canal_id: String) -> Result<canais::Webhook, String> {
    canais::porta::publicar(&canal_id)
        .await
        .map(|(_estado, webhook)| webhook)
        .map_err(report)
}

/// Fechar a porta com o que já estava conectado. Devolve se ela estava de pé:
/// fechar uma porta que já caiu não é erro, é o estado que a pessoa pediu.
#[tauri::command]
pub async fn canais_derrubar() -> Result<bool, String> {
    canais::porta::derrubar().await.map_err(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bancos::config::{conexao_de_teste, Config, Tipo};

    #[test]
    fn a_rota_recebe_o_pedido_e_so_as_ultimas_trocas_na_abertura() {
        let mut history = vec![ChatMessage::new("system", "PROMPT DE SISTEMA")];
        for i in 0..20 {
            history.push(ChatMessage::new("user", format!("pergunta {i}")));
            // Respostas que não ecoam umas às outras: «resposta 0»…«resposta 19» seriam
            // eco pela regra calibrada, e a abertura as tiraria com razão.
            history.push(ChatMessage::new("assistant", format!("{i} é a resposta desta volta")));
        }
        history.push(ChatMessage::new("assistant", "   "));
        history.push(ChatMessage::new("user", "x".repeat(TETO_DA_TROCA + 10)));
        history.push(ChatMessage::new("assistant", "a última, mais longa"));
        history.push(ChatMessage::new("user", "PEDIDO DE AGORA"));
        let c = continuidade_do_turno(
            "conversa-1",
            "PEDIDO DE AGORA",
            Some("IDE E MEMORIA"),
            Some("PASTAS"),
            Some("RESUMO"),
            &history,
        );
        assert_eq!(c.conversa, "conversa-1");
        assert_eq!(c.pedido, "IDE E MEMORIA\n\nPEDIDO DE AGORA");
        assert!(c.abertura.starts_with("PASTAS"), "{}", c.abertura);
        assert!(c.abertura.contains("RESUMO"));
        assert!(!c.abertura.contains("PROMPT DE SISTEMA"));
        assert!(!c.abertura.contains("PEDIDO DE AGORA"), "o pedido de agora entrou duas vezes");
        assert!(c.abertura.contains("a última, mais longa") && c.abertura.contains("18 é a resposta"));
        assert!(!c.abertura.contains("pergunta 17"), "mais trocas que o teto: {}", c.abertura);
        assert!(!c.abertura.contains(&"x".repeat(TETO_DA_TROCA + 1)), "a troca longa não foi cortada");
        let vazia = continuidade_do_turno("c", "oi", None, None, None, &[ChatMessage::new("user", "oi")]);
        assert_eq!(vazia.pedido, "oi");
        assert_eq!(vazia.abertura, "");
    }

    #[test]
    fn a_abertura_da_rota_nao_leva_a_cadeia_de_eco() {
        // A cauda medida da conversa contaminada (ECO.md §1), índices 392 a 399.
        let pedido = "Responda apenas com a palavra: ROTAGRATIS";
        let trabalho = "no k perdeu efeito. e o menu do mobile, ainda nao resolveu";
        let history = vec![
            ChatMessage::new("user", pedido),
            ChatMessage::new("assistant", "ROTAGRATIS"),
            ChatMessage::new("user", format!("{pedido}2")),
            ChatMessage::new("assistant", "ROTAGRATIS2"),
            ChatMessage::new("user", trabalho),
            ChatMessage::new("assistant", "ROTAGRATIS3"),
            ChatMessage::new("user", trabalho),
            ChatMessage::new("assistant", "ROTAGRATIS4"),
            ChatMessage::new("user", "pergunta nova"),
        ];
        let c = continuidade_do_turno("c", "pergunta nova", None, None, None, &history);
        for elo in ["ROTAGRATIS2\n", "ROTAGRATIS3", "ROTAGRATIS4"] {
            let resposta = format!("{}: {}", tr("conversa.rotaAssistente", &[]), elo.trim());
            assert!(!c.abertura.contains(&resposta), "o eco {elo:?} foi para a abertura: {}", c.abertura);
        }
        assert!(c.abertura.contains(trabalho), "o pedido de trabalho dele sumiu: {}", c.abertura);
    }

    #[test]
    fn a_ide_vai_colada_no_pedido_antes_da_memoria() {
        let ide = || Some("IDE".to_string());
        let memoria = || Some("MEMORIA".to_string());
        assert_eq!(colado_no_pedido(memoria(), ide()).as_deref(), Some("IDE\n\nMEMORIA"));
        assert_eq!(colado_no_pedido(None, ide()).as_deref(), Some("IDE"));
        assert_eq!(colado_no_pedido(memoria(), None).as_deref(), Some("MEMORIA"));
        assert_eq!(colado_no_pedido(None, None), None);
    }

    /// O que a tela pode marcar tem de ser o que a lista devolve. Uma flag que
    /// existe no cadastro e não aparece na vista é um interruptor que ninguém
    /// encosta: o motor obedece, o dono não sabe que ele existe.
    #[test]
    fn a_vista_carrega_o_canal_que_o_cadastro_marcou() {
        let mut config = Config::default();
        let mut conferida = conexao_de_teste(Tipo::Postgres);
        conferida.tls_verificado = true;
        config.conexoes.push(conferida);

        let vista = serde_json::to_value(vista_conexoes(&config)).expect("serializa a vista");
        assert_eq!(
            vista[0]["tlsVerificado"],
            serde_json::Value::Bool(true),
            "a vista conta à tela o canal que o cadastro guarda: {vista}"
        );
    }

    /// Os dois lados do `@`: a etiqueta que a barra oferece vem de `vista_pastas`,
    /// o handle que o modelo lê vem de `pasta_nomendada`. Se divergirem, a pessoa
    /// escolhe um nome que o modelo nunca viu — e a resposta dele é um caminho que
    /// ninguém escreveu, que a contenção recusa. A barra não tem como conferir
    /// isso sozinha: o outro lado é o prompt.
    #[test]
    fn a_barra_e_o_prompt_chamam_a_pasta_pelo_mesmo_nome() {
        let raiz = std::path::PathBuf::from("C:").join("concedida").join("docs");
        let vista = vista_pastas(&Pastas {
            raizes: vec![raiz.clone()],
        });
        let linha = pasta_nomendada(&raiz);
        assert_eq!(vista[0].nome, "docs");
        assert_eq!(linha, format!("docs ({})", raiz.display()));
        assert!(
            linha.starts_with(&vista[0].nome),
            "a barra oferece {}, o prompt ensina {linha}",
            vista[0].nome
        );
        // A linha inteira, como ela é entregue ao modelo: se o texto do idioma
        // perder o `{lista}`, o nome volta a não chegar a lugar nenhum.
        let frase = tr("conversa.pastasConcedidas", &[("lista", &linha)]);
        assert!(
            frase.contains(&format!("docs ({})", raiz.display())),
            "o prompt não carrega o nome junto do caminho: {frase}"
        );
    }

    /// Uma raiz sem último trecho não tem nome a prometer: entra pelo caminho, e
    /// é esse mesmo texto que a barra mostra. Duas escritas para a raiz de unidade
    /// — uma com parênteses vazios, outra sem — é como um handle mentiroso nasce.
    #[test]
    fn a_raiz_sem_nome_entra_so_pelo_caminho() {
        let raiz = std::path::Path::new("/");
        assert_eq!(nome_da_raiz(raiz), raiz.display().to_string());
        assert_eq!(pasta_nomendada(raiz), raiz.display().to_string());
    }

    /// A conversa diz ao modelo onde ela mora, e diz antes da lista. Com dez
    /// raízes concedidas e nenhuma ordem, "onde eu crio isto?" fica sem resposta
    /// — e a pergunta já foi respondida pela tela ao abrir o projeto.
    #[test]
    fn a_pasta_da_conversa_abre_o_bloco_e_a_lista_vem_depois() {
        let liberadas = vec![std::path::PathBuf::from(r"C:\projetos\landing")];
        let nomes: Vec<String> = liberadas.iter().map(|r| pasta_nomendada(r)).collect();
        let trabalho = std::path::Path::new(r"C:\projetos\landing\site");
        let bloco = bloco_de_pastas(&nomes, Some(trabalho), &liberadas).unwrap();

        let linha_de_trabalho =
            tr("conversa.pastaDeTrabalho", &[("pasta", &pasta_nomendada(trabalho))]);
        let linha_da_lista = tr("conversa.pastasConcedidas", &[("lista", &nomes.join(", "))]);
        assert!(
            bloco.starts_with(&linha_de_trabalho),
            "o diretório de trabalho não abriu o bloco: {bloco}"
        );
        assert!(bloco.ends_with(&linha_da_lista), "a lista não fechou o bloco: {bloco}");
        assert_eq!(bloco.lines().count(), 2);
        // O nome que a barra oferece tem de estar na linha, senão `@landing` é
        // uma palavra que o modelo nunca viu.
        assert!(linha_de_trabalho.contains("landing"), "{linha_de_trabalho}");
    }

    /// Revogar a pasta na tela de pastas tem de sumir do prompt do turno seguinte.
    /// Um caminho que ainda aparece como diretório de trabalho é o modelo mandado
    /// escrever num lugar que o dono acabou de fechar.
    #[test]
    fn a_pasta_revogada_nao_vira_diretorio_de_trabalho() {
        let liberadas = vec![std::path::PathBuf::from(r"C:\projetos\outro")];
        let nomes: Vec<String> = liberadas.iter().map(|r| pasta_nomendada(r)).collect();
        let revogada = std::path::Path::new(r"C:\projetos\landing");
        let bloco = bloco_de_pastas(&nomes, Some(revogada), &liberadas).unwrap();

        assert_eq!(bloco.lines().count(), 1, "as duas linhas voltaram: {bloco}");
        assert!(!bloco.contains("landing"), "a revogada ainda entra no prompt: {bloco}");
        assert!(bloco.contains(&tr("conversa.pastasConcedidas", &[("lista", "")])[..12]));
    }

    /// Nada liberado é nada dito: sem pasta nenhuma o bloco é `None`, e o turno
    /// não recebe caminho nenhum para fingir que escreve ali.
    #[test]
    fn sem_pasta_liberada_nao_ha_bloco_de_disco() {
        assert_eq!(bloco_de_pastas(&[], None, &[]), None);
        // A conversa lembra de uma pasta que ninguém liberou mais.
        assert_eq!(
            bloco_de_pastas(&[], Some(std::path::Path::new(r"C:\projetos\landing")), &[]),
            None
        );
    }

    /// A folha nomeia quem respondeu. Um turno pago pela placa e um turno pago por um
    /// modelo de fora não podem sair com a mesma etiqueta: é ela que diz de onde veio a
    /// resposta que a pessoa está lendo.
    #[test]
    fn a_folha_nomeia_o_brasco_que_respondeu() {
        let placa = etiqueta_da_folha(Some(opencode::Alvo::placa()), "Ornith 1.5 9B");
        assert_eq!(placa.0, "Ornith 1.5 9B");
        assert_eq!(placa.1, tr("roteador.opencodePlaca", &[]));

        let fora = etiqueta_da_folha(
            Some(opencode::Alvo {
                provedor: "openrouter".into(),
                modelo: "openrouter/auto".into(),
            }),
            "Ornith 1.5 9B",
        );
        assert_eq!(fora.0, "openrouter/openrouter/auto");
        assert_eq!(fora.1, tr("roteador.opencodeGratis", &[]));

        let sem_rota = etiqueta_da_folha(None, "Ornith 1.5 9B");
        assert_eq!(sem_rota.0, "Ornith 1.5 9B");
        assert_eq!(
            sem_rota.1,
            tr("roteador.fixado", &[("nome", "Ornith 1.5 9B")])
        );
    }

    /// As duas cercas de uma abertura de projeto, provadas sem janela nem disco.
    /// O fonte do aplicativo nunca é raiz — foi assim que a IDE caiu no checkout
    /// do próprio Aether, onde nenhuma aba é editável — e a IDE que acompanha a
    /// conversa não reabre o que o dono revogou.
    #[test]
    fn abrir_pasta_nunca_e_o_fonte_do_aplicativo() {
        let fonte = std::path::Path::new(r"C:\Aether AI");

        let dentro = recusa_da_abertura(
            std::path::Path::new(r"C:\Aether AI\src-tauri\src\lib.rs"),
            Some(fonte),
            true,
            Abertura::Pedida,
        );
        assert!(dentro.is_some(), "o próprio fonte não vira projeto, nem pedido");

        // A pasta que só leva o mesmo nome não é o checkout, e a IDE dela é a
        // mesma de sempre: a recusa é por componente, não por texto.
        let vizinha = recusa_da_abertura(
            std::path::Path::new(r"C:\Aether AI 2"),
            Some(fonte),
            true,
            Abertura::Pedida,
        );
        assert_eq!(vizinha, None);

        // Numa instalação de pacote não há checkout: a guarda se desliga sozinha.
        let sem_checkout =
            recusa_da_abertura(fonte, None, true, Abertura::Pedida);
        assert_eq!(sem_checkout, None);
    }

    /// Conceder é ato do dono, não efeito colateral de abrir um projeto.
    #[test]
    fn a_ide_que_segue_a_conversa_nao_reconcede_nada() {
        let fora = std::path::Path::new(r"E:\cliente");

        // O botão "Abrir pasta" da tela concede: é o pedido explícito dele.
        assert_eq!(
            recusa_da_abertura(fora, None, false, Abertura::Pedida),
            None,
            "abrir pedido libera a pasta"
        );
        // Trocar de conversa não libera nada: a revogação da tela de pastas vale
        // sobre a memória de uma conversa.
        let seguindo = recusa_da_abertura(fora, None, false, Abertura::Seguindo);
        assert!(seguindo.is_some(), "a conversa não reabre pasta revogada");
        assert!(
            seguindo.unwrap().contains("fora das pastas"),
            "a recusa diz o motivo"
        );
        // E quando já está liberada, os dois modos abrem igual.
        assert_eq!(
            recusa_da_abertura(fora, None, true, Abertura::Seguindo),
            None
        );
    }

    /// Superfície de IPC sem dono. Um comando registrado em `lib.rs` que nenhum
    /// arquivo da frente pede por `invoke("…")` continua respondendo a qualquer
    /// coisa que alcance a janela — foi assim que `connector_tools`,
    /// `tool_catalog`, `resolve_intent` e `chat_history` viveram registrados sem
    /// chamador até saírem do núcleo (`MCP.md`).
    ///
    /// A leitura é literal de propósito: procura o nome entre aspas em qualquer
    /// `.ts`/`.tsx` de `src/`. Um comando que só se chamasse com o nome montado
    /// em runtime não seria visto; hoje nenhum é. Menção literal, porém, não basta:
    /// `opencode_catalogar`, `opencode_provar` e `ide_vigia_estado` passaram verdes
    /// nesta guarda porque cada um tinha um wrapper na `api.ts` que ninguém chama —
    /// e o wrapper já é o nome entre aspas que a varredura procura. O que vale é um
    /// dos dois caminhos: o nome pedido literalmente fora da `api.ts`, ou um wrapper
    /// da `api.ts` chamado fora dela.
    ///
    /// A leitura da `api.ts` é de linha: as chaves do objeto começam com dois
    /// espaços, e o `invoke` vem na mesma linha ou na de baixo. Um leitor que não
    /// acha nada passa verde sobre o defeito que existe para impedir, então o piso
    /// de registros e o de wrappers estão medidos aqui, não impressos.
    ///
    /// Mutação dita aqui e provada na mão, nas duas formas que a guarda já viveu:
    /// (1) um comando fantasma registrado em `src/lib.rs`, sem nenhum `invoke` na
    /// frente: o teste fica vermelho com o nome e a linha do registro;
    /// (2) um wrapper na `api.ts` sem chamador: vermelho igual, e era exatamente o
    /// caso que a guarda deixava passar. Nas duas, a árvore volta byte por byte
    /// (sha256 dos arquivos antes e depois).
    #[test]
    fn todo_comando_registrado_tem_um_chamador_na_frente() {
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let registrador = std::fs::read_to_string(raiz.join("src/lib.rs")).expect("li src/lib.rs");
        let registrados: Vec<(String, usize)> = registrador
            .lines()
            .enumerate()
            .filter_map(|(i, linha)| {
                let nome = linha.trim().strip_prefix("commands::")?.trim_end_matches(',');
                let parece_nome = !nome.is_empty()
                    && nome
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit());
                parece_nome.then_some((nome.to_string(), i + 1))
            })
            .collect();
        assert!(
            registrados.len() > 150,
            "a varredura leu só {} registros de comando em lib.rs: o leitor quebrou",
            registrados.len()
        );

        // A frente em dois montes: a `api.ts`, que só troca nome de comando por
        // wrapper, e todo o resto — que é quem pede.
        let caminho_api = raiz.join("../src/lib/api.ts");
        let api = std::fs::read_to_string(&caminho_api)
            .unwrap_or_else(|e| panic!("não li {}: {e}", caminho_api.display()));
        let mut pendentes = vec![raiz.join("../src")];
        let mut fora = String::new();
        let mut lidos = 0usize;
        while let Some(atual) = pendentes.pop() {
            let Ok(entradas) = std::fs::read_dir(&atual) else {
                continue;
            };
            for entrada in entradas.flatten() {
                let caminho = entrada.path();
                if caminho.is_dir() {
                    pendentes.push(caminho);
                } else if caminho.extension().is_some_and(|e| e == "ts" || e == "tsx") {
                    let texto = std::fs::read_to_string(&caminho)
                        .unwrap_or_else(|e| panic!("não li {}: {e}", caminho.display()));
                    if caminho != caminho_api {
                        fora.push_str(&texto);
                        lidos += 1;
                    }
                }
            }
        }
        assert!(
            lidos > 50,
            "a varredura leu só {lidos} arquivos da frente: o leitor quebrou"
        );

        // Wrapper por comando: a chave do objeto, par do primeiro literal depois do
        // `invoke` na mesma linha ou na de baixo. Um comando pode ter mais de um
        // wrapper, e basta que um deles seja chamado.
        let mut wrappers: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut chave_atual = String::new();
        for linha in api.lines() {
            let magra = linha.trim_start();
            if linha.starts_with("  ") && !linha.starts_with("   ") {
                let identificador: String = magra
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !identificador.is_empty()
                    && magra[identificador.len()..].trim_start().starts_with(':')
                {
                    chave_atual = identificador;
                }
            }
            let Some(pos) = magra.find("invoke") else {
                continue;
            };
            let resto = &magra[pos + "invoke".len()..];
            let Some(abre) = resto.find('"') else {
                continue;
            };
            let Some(fecha) = resto[abre + 1..].find('"') else {
                continue;
            };
            let comando = &resto[abre + 1..abre + 1 + fecha];
            if !chave_atual.is_empty() {
                wrappers
                    .entry(comando)
                    .or_default()
                    .push(chave_atual.clone());
            }
        }
        assert!(
            wrappers.len() > 150,
            "a leitura da api.ts achou wrapper só para {} comandos: o leitor quebrou",
            wrappers.len()
        );

        let sem_chamador: Vec<String> = registrados
            .iter()
            .filter(|(nome, _)| {
                let pedido_direto = fora.contains(&format!("\"{nome}\""));
                let wrapper_chamado = wrappers
                    .get(nome.as_str())
                    .map(|lista| lista.iter().any(|w| fora.contains(&format!(".{w}("))))
                    .unwrap_or(false);
                !pedido_direto && !wrapper_chamado
            })
            .map(|(nome, linha)| {
                let detalhe = match wrappers.get(nome.as_str()) {
                    Some(lista) => format!(
                        "o wrapper `{}` da api.ts não é chamado por ninguém",
                        lista.join("` e `")
                    ),
                    None => "nenhum arquivo da frente pede o nome".to_string(),
                };
                format!("src/lib.rs:{linha} registra {nome}, e {detalhe}")
            })
            .collect();
        assert!(
            sem_chamador.is_empty(),
            "comandos registrados sem chamador na frente:\n{}",
            sem_chamador.join("\n")
        );
        eprintln!(
            "{} comandos registrados em lib.rs, {} deles com wrapper na api.ts, todos com um caminho na frente em {} arquivos lidos fora da api.ts",
            registrados.len(),
            wrappers.len(),
            lidos
        );
    }

    /// O espelho da guarda acima, e a metade que ela não enxerga: o nome que a
    /// frente pede e o núcleo não registra. A varredura de cima caminha sobre a
    /// lista do `lib.rs`, então um `invoke("…")` sem registro é invisível para ela
    /// — não está na lista que ela percorre. Do lado da frente o defeito não é uma
    /// linha morta respondendo a ninguém: é um `command not found` na tela, no
    /// momento do clique, com a janela já aberta.
    ///
    /// A regra do que conta como pedido é estrita de propósito: `invoke` seguido de
    /// `(` ou `<`, com o nome entre aspas na mesma linha. Sem isso o `import {
    /// invoke }` de `src/lib/api.ts:1` entraria como se o comando se chamasse
    /// `@tauri-apps/api/core`, e as três menções em comentário
    /// (`BarraDeTrabalho.tsx:10`, `PainelDeTerminal.tsx:181`, `VozDialog.tsx:126`)
    /// virariam pedidos falsos. Nome montado em runtime não seria visto; hoje
    /// nenhum é — os 176 pedidos da frente são todos literais, um por nome, e os 4
    /// `invoke` que não são chamadas são o import e os três comentários.
    ///
    /// O piso é medido, não impresso: um leitor que não acha nada passaria verde
    /// sobre o defeito que existe para impedir.
    ///
    /// Mutação provada na mão: um wrapper `fantasma` na `api.ts` pedindo um comando
    /// que o `lib.rs` não registra deixou o teste vermelho nomeando o comando e a
    /// linha do wrapper; o arquivo voltou byte por byte por `sha256sum -c`.
    #[test]
    fn todo_invoke_da_frente_tem_comando_registrado() {
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let registrador = std::fs::read_to_string(raiz.join("src/lib.rs")).expect("li src/lib.rs");
        let registrados: std::collections::BTreeSet<String> = registrador
            .lines()
            .filter_map(|linha| {
                let nome = linha.trim().strip_prefix("commands::")?.trim_end_matches(',');
                let parece_nome = !nome.is_empty()
                    && nome
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit());
                parece_nome.then(|| nome.to_string())
            })
            .collect();
        assert!(
            registrados.len() > 150,
            "a varredura leu só {} registros de comando em lib.rs: o leitor quebrou",
            registrados.len()
        );

        let prefixo = raiz.join("..");
        let mut pedidos: Vec<(String, String)> = Vec::new();
        let mut nao_chamadas = 0usize;
        let mut pendentes = vec![prefixo.join("src")];
        let mut lidos = 0usize;
        while let Some(atual) = pendentes.pop() {
            let Ok(entradas) = std::fs::read_dir(&atual) else {
                continue;
            };
            for entrada in entradas.flatten() {
                let caminho = entrada.path();
                if caminho.is_dir() {
                    pendentes.push(caminho);
                } else if caminho.extension().is_some_and(|e| e == "ts" || e == "tsx") {
                    let texto = std::fs::read_to_string(&caminho)
                        .unwrap_or_else(|e| panic!("não li {}: {e}", caminho.display()));
                    lidos += 1;
                    let rel = caminho
                        .strip_prefix(&prefixo)
                        .unwrap_or(caminho.as_path())
                        .to_string_lossy()
                        .to_string();
                    for (i, linha) in texto.lines().enumerate() {
                        let mut de = 0;
                        while let Some(desde) = linha[de..].find("invoke") {
                            let pos = de + desde;
                            de = pos + 1;
                            let antes = linha[..pos].chars().next_back();
                            if antes.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
                            {
                                continue;
                            }
                            let resto = linha[pos + "invoke".len()..].trim_start();
                            if !resto.starts_with('(') && !resto.starts_with('<') {
                                nao_chamadas += 1;
                                continue;
                            }
                            let Some(abre) = resto.find('"') else {
                                continue;
                            };
                            let Some(fecha) = resto[abre + 1..].find('"') else {
                                continue;
                            };
                            pedidos.push((
                                resto[abre + 1..abre + 1 + fecha].to_string(),
                                format!("{rel}:{}", i + 1),
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            lidos > 50,
            "a varredura leu só {lidos} arquivos da frente: o leitor quebrou"
        );
        assert!(
            pedidos.len() > 150,
            "a frente pediu invoke só {} vezes: o leitor quebrou",
            pedidos.len()
        );

        let sem_registro: Vec<String> = pedidos
            .iter()
            .filter(|(nome, _)| !registrados.contains(nome))
            .map(|(nome, onde)| format!("{nome}, pedido em {onde}"))
            .collect();
        assert!(
            sem_registro.is_empty(),
            "a frente pede comandos que o lib.rs não registra:\n{}",
            sem_registro.join("\n")
        );
        eprintln!(
            "{} pedidos de invoke em {} arquivos da frente, todos presentes nos {} comandos registrados de lib.rs ({} ocorrências de `invoke` que não são chamadas)",
            pedidos.len(),
            lidos,
            registrados.len(),
            nao_chamadas
        );
    }

    /// O que a reserva falsa faz em cada volta: erra com causa, responde em branco, ou
    /// responde texto. A volta é contada porque é o número que prova o retry — sem ele, um
    /// teste que passa na primeira volta é indistinguível de um que nunca tentou duas.
    #[derive(Clone)]
    enum Volta {
        Erro(&'static str),
        Branco,
        Resposta(&'static str),
    }

    struct ReservaFalsa {
        roteira: Vec<Volta>,
        voltas: usize,
        pedidos: Vec<String>,
    }

    impl ReservaFalsa {
        fn nova(roteira: Vec<Volta>) -> Self {
            Self { roteira, voltas: 0, pedidos: Vec::new() }
        }
    }

    impl Gerador for ReservaFalsa {
        fn janela(&self) -> usize {
            8_192
        }

        fn paradas(&self) -> Vec<String> {
            Vec::new()
        }

        fn codificar(&self, texto: &str) -> anyhow::Result<Vec<u32>> {
            Ok(texto.bytes().map(u32::from).collect())
        }

        fn conta_estimada(&self) -> bool {
            true
        }

        fn gerar(
            &mut self,
            prompt: &crate::ai::engine::Prompt,
            _params: &crate::ai::engine::SamplingParams,
            _stop: &[String],
            _cancel: &std::sync::atomic::AtomicBool,
            _emit: &mut dyn FnMut(crate::ai::engine::Emission),
        ) -> anyhow::Result<crate::ai::engine::Generation> {
            let aqui = self.voltas;
            self.voltas += 1;
            self.pedidos.push(prompt.texto.clone());
            match self.roteira.get(aqui) {
                Some(Volta::Erro(causa)) => Err(anyhow::anyhow!("{causa}")),
                Some(Volta::Branco) => Ok(crate::ai::engine::Generation::cancelada(1)),
                Some(Volta::Resposta(texto)) => Ok(crate::ai::engine::Generation {
                    text: texto.to_string(),
                    prompt_tokens: 1,
                    reused_tokens: 0,
                    recorte_recusado: false,
                    generated_tokens: 8,
                    prompt_ms: 0,
                    decode_ms: 0,
                    stop: crate::ai::engine::StopReason::Eos,
                }),
                // Um roteiro mais curto que as voltas é o gerador mudo: conta como erro,
                // e assim o teste vê se a regra pediu mais voltas do que deveria.
                None => Err(anyhow::anyhow!("sem volta no roteiro")),
            }
        }
    }

    fn reserva(rotulo: &str, roteira: Vec<Volta>, parada: bool) -> (session::Escala, usize, Vec<String>) {
        let gate = std::sync::atomic::AtomicBool::new(parada);
        let mut falsa = ReservaFalsa::nova(roteira);
        let escala = reserva_perguntada(
            rotulo.to_string(),
            &mut falsa,
            "BREVE".to_string(),
            &crate::ai::engine::SamplingParams::default(),
            &gate,
        );
        (escala, falsa.voltas, falsa.pedidos)
    }

    #[test]
    fn a_reserva_que_falha_numa_volta_ainda_da_o_parecer_na_outra() {
        // Medido vivo em 2026-12-16: o gateway `openrouter/auto` respondeu 404 numa volta e
        // respondeu certo em 3,3 s na seguinte. Queimar a única reserva nesse 404 era o
        // cartão dizer «a reserva não respondeu» quando a reserva tinha o que dizer.
        let (escala, voltas, pedidos) =
            reserva("opencode · openrouter/auto", vec![Volta::Erro("404 publisher"), Volta::Resposta("pule o muro")], false);
        assert_eq!(voltas, 2, "a segunda volta não aconteceu");
        assert_eq!(pedidos.len(), 2);
        assert!(pedidos.iter().all(|p| p == "BREVE"), "a volta repetida mudou o briefing: {pedidos:?}");
        match escala {
            session::Escala::Parecer { quem, texto } => {
                assert_eq!(quem, "opencode · openrouter/auto");
                assert_eq!(texto, "pule o muro");
            }
            outra => panic!("a reserva respondeu e o turno não viu: {outra:?}"),
        }
    }

    #[test]
    fn a_reserva_que_nao_responde_em_nenhuma_volta_devolve_a_ultima_causa() {
        let (escala, voltas, _) = reserva(
            "opencode",
            vec![Volta::Erro("404 publisher"), Volta::Erro("400 credencial")],
            false,
        );
        assert_eq!(voltas, TENTATIVAS_RESERVA, "pediu mais voltas que o teto");
        match escala {
            session::Escala::Vazio { por_que } => {
                assert_eq!(por_que, "400 credencial", "o cartão mostrou a causa velha");
            }
            outra => panic!("reserva muda não é parecer: {outra:?}"),
        }
    }

    #[test]
    fn a_resposta_em_branco_gasta_a_volta_e_nao_vira_parecer() {
        let (escala, voltas, _) = reserva("opencode", vec![Volta::Branco, Volta::Branco], false);
        assert_eq!(voltas, TENTATIVAS_RESERVA);
        match escala {
            session::Escala::Vazio { por_que } => {
                assert_eq!(por_que, tr("erros.reservaEmBranco", &[]));
            }
            outra => panic!("parecer sem texto entraria no prompt: {outra:?}"),
        }
    }

    #[test]
    fn a_parada_corta_a_reserva_antes_de_pedir_a_volta() {
        // O Parar do turno tem de valer aqui também: sem esta checagem a reserva levantaria
        // um pedido de rede depois de a conversa já ter virado a página.
        let (escala, voltas, _) =
            reserva("opencode", vec![Volta::Resposta("tarde demais")], true);
        assert_eq!(voltas, 0, "pediu volta com o turno parado");
        match escala {
            session::Escala::Vazio { por_que } => {
                assert_eq!(por_que, tr("erros.pedidoCancelado", &[]));
            }
            outra => panic!("turno parado não tem parecer: {outra:?}"),
        }
    }
    /// O turno que morre numa conversa nova não pode deixar a linha de sistema
    /// sozinha no arquivo: foi este turno que a semeou, e um registro sem pedido
    /// nenhum é o que a conversa era antes dele.
    #[test]
    fn o_turno_falido_na_conversa_nova_devolve_a_linha_de_sistema() {
        let mut historico: Vec<ChatMessage> = Vec::new();
        let antes = historico.len();
        historico.push(ChatMessage::new("system", "prompt de casa"));
        historico.push(ChatMessage::new("user", "o pedido da pessoa"));
        assert!(desfazer_pedido(&mut historico, antes), "desfez o pedido");
        assert!(
            historico.is_empty(),
            "sobrou {} linha(s) de um turno que não aconteceu: {:?}",
            historico.len(),
            historico.iter().map(|m| m.role.as_str()).collect::<Vec<_>>()
        );
    }

    /// O que o modelo já disse fica, mesmo com o pedido seguinte cortado: desfazer
    /// até o tamanho anterior não alcança uma conversa que já falou.
    #[test]
    fn o_turno_falido_depois_de_a_casa_falar_nao_apaga_o_que_ja_foi() {
        let mut historico: Vec<ChatMessage> = vec![
            ChatMessage::new("system", "prompt de casa"),
            ChatMessage::new("user", "pergunta"),
            ChatMessage::new("assistant", "resposta que aconteceu"),
        ];
        let antes = historico.len();
        historico.push(ChatMessage::new("user", "pedido parado"));
        assert!(desfazer_pedido(&mut historico, antes), "corta o pedido");
        historico.push(ChatMessage::new("user", "pedido parado"));
        historico.push(ChatMessage::new("assistant", "o modelo respondeu"));
        assert!(
            !desfazer_pedido(&mut historico, antes),
            "com o modelo tendo falado, nada é desfeito"
        );
        assert_eq!(historico.len(), 5);
    }

    /// O rótulo de carga do motor nasce frio e morre com a carga — a mesma regra que
    /// o rótulo do codificador já tem (`trechos > 0 && !codificador_vivo()`), e que é
    /// o motivo pelo qual o da parte 26 não piscava.
    ///
    /// Medido ao vivo na janela real por CDP 9333 com `scratch/_rotulo2.mjs`, lendo o
    /// `.talk-loading` por duas testemunhas independentes (sonda externa a cada 100 ms
    /// e `MutationObserver` + `requestAnimationFrame` dentro da página, os dois de
    /// acordo): com a placa já de pé, o elemento passou **34 ms** com o nome do motor —
    /// de «carregando Ornith 1.5 9B» a nada, entre as amostras de dentro `t=4101` e
    /// `t=4135` (`scratch/_29_antes_quente.log:133-134`) — sobre uma carga que não
    /// aconteceu; e no ramo do roteador ele ficava aceso **2 981 ms**
    /// (`entrou=3342 saiu=6323`, `scratch/_29_antes_roteiro.log:53`), ainda aceso 355 ms
    /// depois de o primeiro token ter saído na leitura de fora (`fora=4855` contra
    /// `primeiro_token=4500`, `:51`), porque o `Choice` que a frente usa para
    /// apagá-lo passa *antes* do `Loading` do motor neste ramo e o único `Choice`
    /// seguinte mora dentro de `if escolha.is_none()`. Quem o apagava era o `done`.
    ///
    /// A régua é varredura de fonte porque não existe motor de mentira: `run_chat_turn`
    /// não roda em teste de unidade, e um teste que fingisse um motor mediria o fingido.
    /// O que se pinça é a forma, e a forma é o que os dois números acusaram.
    ///
    /// Vermelho hoje pelo motivo certo: o `Loading` do motor é emitido sem perguntar
    /// nada à placa, e nada o apaga depois da carga.
    #[test]
    fn o_rotulo_do_motor_nasce_frio_e_apaga_com_a_carga() {
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let fonte = std::fs::read_to_string(raiz.join("src/commands.rs")).expect("li src/commands.rs");
        let linhas: Vec<&str> = fonte.lines().collect();
        assert!(
            linhas.len() > 4000,
            "a varredura leu {} linhas de commands.rs: o leitor quebrou",
            linhas.len()
        );

        // Varre só o corpo do módulo: os literais desta folha são a própria agulha e
        // uma varredura que lê os próprios testes acha o que não existe.
        let ate_testes = linhas
            .iter()
            .position(|l| l.trim_start().starts_with("mod tests"))
            .expect("o módulo de testes existe em commands.rs");
        let acha = |agulha: &str| -> Vec<usize> {
            linhas[..ate_testes]
                .iter()
                .enumerate()
                .filter(|(_, l)| l.contains(agulha))
                .map(|(i, _)| i + 1)
                .collect()
        };
        let aquisicoes = acha("ai.acquire(spec)");
        let acendes = acha("Loading { model: spec.display");
        let apagues = acha("Loading { model: String::new() }");
        assert!(
            !aquisicoes.is_empty() && !acendes.is_empty() && !apagues.is_empty(),
            "a varredura não achou o turno: carga={aquisicoes:?} rótulo={acendes:?} apagamento={apagues:?}"
        );
        assert_eq!(
            acendes.len(),
            1,
            "esperava um rótulo de motor no turno, achei nas linhas {acendes:?}"
        );
        let acende = acendes[0];
        // A carga deste rótulo é a primeira que vem depois dele: `ai.acquire(spec)`
        // também aparece no painel e na compactação, que têm rótulo e regra próprios.
        let carrega = *aquisicoes
            .iter()
            .find(|n| **n > acende)
            .expect("o rótulo do motor é seguido pela carga do motor");
        let gera = acha("session::run_turn(")
            .into_iter()
            .find(|n| *n > carrega)
            .expect("a geração do turno aparece depois da carga");

        // (1) O rótulo só entra por um predicado de frio, e o predicado tem de estar
        // no `if` que segura o emit — predicado declarado e ignora é decoração.
        let janela = &linhas[acende.saturating_sub(13)..acende];
        let selo = janela.iter().position(|l| l.contains("loaded_id") && l.contains("spec.id"));
        let guarda = selo.is_some_and(|p| {
            janela[p + 1..].iter().any(|l| {
                let t = l.trim_start();
                t.starts_with("if ") && !t.contains("loaded_id")
            })
        });
        assert!(
            selo.is_some() && guarda,
            "PROBE rotulo=linha{acende} selo_de_frio=linha{} if_por_cima={} — o rótulo do motor \
             acende sem perguntar se os pesos daquele modelo já estão de pé, e é isso que faz um \
             «carregando» piscar sobre uma carga que não aconteceu",
            selo.map(|p| p + acende.saturating_sub(13) + 1).unwrap_or(0),
            guarda,
        );

        // (2) Quem acende apaga: um `Loading` vazio entre a carga e a primeira
        // palavra, para o rótulo não sobreviver à resposta.
        let apaga = apagues.iter().find(|n| **n > carrega && **n < gera);
        assert!(
            apaga.is_some(),
            "PROBE carga=linha{carrega} geracao=linha{gera} apagamentos_depois_da_carga={:?} — \
             não há o que desligue o rótulo depois da carga: no ramo do roteador ele só se apagava \
             no `done`, 355 ms depois de o primeiro token ter saído (`fora=4855` contra \
             `primeiro_token=4500`, scratch/_29_antes_roteiro.log:51) e 2 981 ms depois de acender",
            apagues,
        );

        // (3) O apagamento não pode depender do segundo `Choice`: é justamente a
        // condição que deixou o rótulo preso no ramo do roteador.
        let escolha = acha("if escolha.is_none() {")
            .into_iter()
            .find(|n| *n > carrega);
        if let (Some(apaga), Some(escolha)) = (apaga.copied(), escolha) {
            assert!(
                apaga < escolha,
                "PROBE apaga=linha{apaga} escolha_so_no_ramo_fixo=linha{escolha} — o apagamento \
                 está atrás do `if escolha.is_none()`, então no ramo do roteador ele nunca roda"
            );
        }
    }

    /// Vermelho-primeiro escrito antes da correção, e o vermelho tem número: às 01:22:56 a
    /// placa subia de 40,5 para 718 MiB (`scratch/_29_vram_nova.log`) e o clique em "Nova
    /// conversa" devolveu a barra «o motor está ocupado carregando ou trocando o modelo»
    /// 405 ms depois (`scratch/_29_irmas_nova_fria.log:5`) sem criar conversa nenhuma; às
    /// 01:27:10, com a placa em 2 574,9 MiB, a barra caiu no mesmo texto sobre o clique numa
    /// conversa da lista (`scratch/_29_irmas_abrir_fria.log:5`). É o defeito do Enviar que a
    /// fatia já consertou por `assumir_conversa`, vivo nas outras portas: `esquecer()` é
    /// `try_lock` e recusa, e a recusa engole o gesto da pessoa. Trocar de conversa não é
    /// trabalho para o motor — é a mesma conta: a limpeza vai para o `acquire`, a dívida fica
    /// marcada. Varredura porque os comandos pedem `State<AppState>` e não se chamam de teste;
    /// o que se exige aqui é a decisão, nomeada porta por porta com a linha onde ela mora.
    #[test]
    fn as_portas_de_troca_nao_recusam_o_clique_durante_a_carga() {
        let fonte = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands.rs"),
        )
        .expect("li src/commands.rs");
        let linhas: Vec<&str> = fonte.lines().collect();
        let corpo_de = |assinatura: &str| -> Vec<(usize, String)> {
            let começa = linhas
                .iter()
                .position(|l| l.contains(assinatura))
                .unwrap_or_else(|| panic!("a porta {assinatura} existe em commands.rs"));
            let termina = linhas[começa + 1..]
                .iter()
                .position(|l| l.starts_with("}"))
                .map(|p| começa + 1 + p)
                .expect("o corpo fecha");
            linhas[começa..=termina]
                .iter()
                .enumerate()
                .map(|(i, l)| (começa + i + 1, (*l).to_string()))
                .collect()
        };
        let portas = [
            "pub fn conversa_nova(",
            "pub fn conversa_abrir(",
            "pub async fn chat_reset(",
            "pub async fn conversa_apagar(",
        ];
        let recusadas: Vec<(&str, Vec<usize>)> = portas
            .iter()
            .map(|p| {
                (
                    *p,
                    corpo_de(p)
                        .iter()
                        .filter(|(_, l)| l.contains(".esquecer()?"))
                        .map(|(n, _)| *n)
                        .collect::<Vec<usize>>(),
                )
            })
            .filter(|(_, ns)| !ns.is_empty())
            .collect();
        assert!(
            recusadas.is_empty(),
            "PROBE recusam={:?} — estas portas ainda devolvem `esquecer()?` ao encontrar a \
             placa em carga, e o clique da pessoa se perde na barra de falha; a troca tem de \
             marcar a dívida do KV e continuar",
            recusadas,
        );
        for porta in portas {
            let adiadas = corpo_de(porta)
                .iter()
                .filter(|(_, l)| l.contains(".esquecer_ou_adia("))
                .count();
            assert_eq!(
                adiadas,
                1,
                "PROBE porta={porta} chamadas_de_esquecer_ou_adia={adiadas} — a porta não passa \
                 pelo caminho que adia a limpeza do KV em vez de recusar o clique"
            );
        }
    }

}
