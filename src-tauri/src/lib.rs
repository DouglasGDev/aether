pub mod ai;
pub mod agentes;
pub mod agenda;
pub mod bancada;
pub mod bancos;
pub mod canais;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod connectors;
pub mod contrato;
pub mod conversas;
pub mod ide;
pub mod idiomas;
pub mod ligacoes;
pub mod local;
pub mod mcp;
pub mod permissions;
pub mod plugins;
pub mod registro;
pub mod runtime;
pub mod state;
pub mod system_utils;
pub mod tarefas;
pub mod voz;

use config::McpConfig;
use local::pastas::Pastas;
use mcp::manager::McpManager;
use permissions::{AgentMode, PermissionGate};
use state::AppState;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tauri::{Emitter, Manager};
use tokio::sync::broadcast::error::RecvError;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let config_path = Arc::new(app.path().app_config_dir()?.join("mcp.json"));
            let config = Arc::new(Mutex::new(McpConfig::load(&config_path)?));
            let registry = state::trava_estado(&config).registry()?;
            let segredos = Arc::new(crate::config::Segredos::default());
            let gate = Arc::new(Mutex::new(PermissionGate::new(AgentMode::Default)));
            let pastas_path = app.path().app_config_dir()?.join("pastas.json");
            let pastas = Arc::new(RwLock::new(Pastas::carregar(&pastas_path)?));
            // A IDE lembra onde o dono estava: o projeto aberto e as abas que
            // ficaram na tela. Não é uma segunda autorização de disco — a
            // autorização é `pastas.json` —, é só a memória da janela.
            let projeto_path = app.path().app_config_dir()?.join("ide.json");
            let mut projeto = ide::Projeto::carregar(&projeto_path)?;
            // O fonte do aplicativo não é projeto aberto. Um `ide.json` gravado
            // por uma versão que ainda deixava acordaria a IDE na própria casa do
            // Aether, onde toda aba nasce somente-leitura — a poda é no arranque
            // porque é ela que regravaria o arquivo.
            if ide::podar_proprio(&mut projeto) {
                projeto.salvar(&projeto_path)?;
            }
            let projeto = Arc::new(RwLock::new(projeto));
            let terminal = ide::terminal::mapa_vazio();
            // O vigia de disco entra vazio e é a tela que liga: uma thread por
            // raiz concedida, com o handle de vigilância do sistema na mão, não é
            // coisa que se abra escondido no arranque.
            let vigia = ide::vigia::mapa_vazio();
            // A rede é uma escolha gravada, não um estado de memória: lida antes
            // de o conector embutido se conectar, porque é ela que decide se
            // `buscar_na_web` entra no catálogo que o gerente publica. Arquivo
            // ausente é desligado — o estado de fábrica do aplicativo.
            let rede_path = app.path().app_config_dir()?.join(local::web::ARQUIVO);
            local::web::carregar(&rede_path);
            // A base de conhecimento nasce ao lado das escolhas de RAG: `rag.json`
            // diz como o índice é montado, `base/` é o material que ele lê. Um
            // caminho só, decidido aqui e entregue ao custódio — a ferramenta, os
            // comandos e a varredura leem todos o mesmo, porque um segundo
            // interruptor em memória é o que `CONTRIBUTING.md` proíbe. A pasta não
            // é criada na abertura, como em `conversas.rs`: pasta ausente é base
            // vazia, e a primeira escrita é quem a faz existir.
            let base_path = app.path().app_config_dir()?.join(ai::base::PASTA);
            let models_root_config_path = app.path().app_config_dir()?.join("model-library.json");
            let default_models_root = app.path().app_local_data_dir()?.join("models");
            let models_root =
                ai::biblioteca::carregar(&models_root_config_path, &default_models_root)?;
            // A mesma lista serve os dois motores nativos: é ao lado do
            // executável que `build.rs` publica a ggml e a sherpa-onnx.
            let dlls = pastas_de_dll(app);
            let runtime_dir = runtime::pasta(&app.path().app_local_data_dir()?);
            let geracao_path = app.path().app_config_dir()?.join("geracao.json");
            let adaptadores_path = app.path().app_config_dir()?.join("adaptadores.json");
            let ai = Arc::new(state::AiRuntime::new(
                models_root.clone(),
                dlls.clone(),
                geracao_path,
                adaptadores_path,
            ));
            let conversas = Arc::new(conversas::Conversas::novo(
                app.path().app_config_dir()?.join("conversas"),
            ));
            // Os canais de fora — a ponta de entrada do caminho do LangBot, que aqui
            // é uma porta e não um processo. O registro nasce neste ponto, e não no
            // bloco das outras `instalar` lá embaixo, porque `conversas` é movido para
            // o estado logo abaixo: uma sessão de canal nasce com conversa de verdade,
            // e a conversa é da casa das conversas.
            canais::registro::instalar(
                app.path().app_config_dir()?.join("canais.json"),
                Arc::clone(&conversas),
            )?;
            // O registro das compactações automáticas vai para a pasta padrão do
            // Aether (`~/.aether/compactacoes`), e não para dentro do dado do
            // aplicativo: é o arquivo que alguém abre de fora para conferir o que
            // o modelo leu e dobrou. A raiz é decidida aqui, uma vez — dois
            // cálculos fariam duas pastas.
            let compactacoes_path =
                ai::compactacao::casa()?.join(ai::compactacao::COMPACTACOES);
            let servidores_root = app.path().app_local_data_dir()?.join("mcp-servers");
            let ligacoes_path = app.path().app_config_dir()?.join("ligacoes.json");
            // O cadastro de conexões de banco: conexões, senhas cifradas e a
            // política por tabela que o dono escolheu.
            let bancos_path = Arc::new(app.path().app_config_dir()?.join("bancos.json"));
            // O depósito dos resultados longos de ferramenta. Fica no dado local,
            // ao lado dos modelos: é corpo de conversa, não escolha de configuração.
            let derrame_path = Arc::new(app.path().app_local_data_dir()?.join("resultados"));
            // A folha do que passou pelo portão de permissões. O mesmo dado local dos
            // resultados: é o registro do que a máquina fez, e não uma escolha de
            // configuração que alguém edita. Abrir é capaz de falhar quando o arquivo
            // é de um aplicativo mais novo, e o erro sobe: um Aether que começa sem
            // folha seria um Aether prometendo uma que não está escrevendo.
            let registro = Arc::new(crate::registro::Registro::abrir(
                &app.path().app_local_data_dir()?.join(crate::registro::ARQUIVO),
            )?);
            // A ponte — o motor local na forma da OpenAI — nasce fechada: levantar a
            // porta é ato que a tela decide, e o segredo dela vive só em memória,
            // como o do servidor MCP.
            let ponte = Arc::new(ai::ponte::Ponte::novo(
                Arc::clone(&ai),
                Arc::clone(&registro),
            ));
            let opencode_root = app.path().app_local_data_dir()?.join(ai::opencode::PASTA);
            // As escolhas da rota — braço, modelo grátis, binário apontado — moram na
            // pasta de configuração, junto das outras escolhas gravadas. A raiz é dada à
            // máquina porque é ela, e não a tela, que levanta o filho no turno.
            let opencode = Arc::new(ai::opencode::Maquina::novo(
                Arc::clone(&registro),
                opencode_root,
                app.path().app_config_dir()?.join(ai::opencode::ARQUIVO),
                Arc::clone(&pastas),
            ));
            // A memória tem pasta própria dentro de `models`: apagar um LLM de
            // conversa não leva o índice nem o codificador junto.
            let memoria = Arc::new(ai::memoria::Custodio::novo(
                &dlls,
                &models_root,
                &models_root.join("memoria"),
                app.path().app_config_dir()?.join("rag.json"),
                &base_path,
                Arc::clone(&pastas),
            ));
            let manager = Arc::new(McpManager::new(
                registry,
                Arc::clone(&gate),
                Arc::clone(&pastas),
                Arc::clone(&memoria),
                Arc::clone(&config),
                Arc::clone(&config_path),
                Arc::clone(&segredos),
                Arc::clone(&bancos_path),
                Arc::clone(&derrame_path),
                Arc::clone(&registro),
            ));
            // Os modelos de voz têm pasta própria dentro de `models`: apagar um
            // LLM não leva o Kokoro junto, e vice-versa.
            let voz = Arc::new(voz::MotorVoz::novo(
                &dlls,
                models_root.join("voz"),
                app.path().app_config_dir()?.join("voz.json"),
            ));

            // O conector embutido já entra conectado: não há processo filho nem
            // rede para esperar. Quem limita o que ele pode fazer são as pastas
            // concedidas e o gate de permissões, não um botão de conectar.
            tauri::async_runtime::block_on(manager.connect(local::CONECTOR))?;

            // A ferramenta `rota_perguntar` é despachada no mesmo fio síncrono das
            // outras, onde não há `State<AppState>` na mão. As três peças que ela usa
            // são entregues aqui, uma vez, dos mesmos `Arc` que entram na janela —
            // entregues antes de `manage` porque depois deste ponto o estado é da janela
            // e calcular uma segunda máquina seria criar um segundo filho.
            ai::opencode::ferramenta_instalar(&opencode, &ponte, &ai);
            app.manage(AppState {
                manager: Arc::clone(&manager),
                gate,
                config,
                config_path,
                segredos,
                ai,
                ponte,
                opencode,
                models_root_config_path,
                pastas,
                pastas_path,
                projeto,
                projeto_path,
                terminal,
                vigia,
                rede_path,
                base_path: base_path.clone(),
                memoria,
                servidores_root,
                instalacoes: mcp::instalador::Instalacoes::novo(),
                ligacoes_path,
                bancos_path: (*bancos_path).clone(),
                derrame_path: (*derrame_path).clone(),
                voz,
                runtime_dir,
                runtime_job: Mutex::new(None),
                conversas,
                compactacoes_path,
                tarefas: Arc::new(tarefas::Fila::nova()),
            });

            let handle = app.handle().clone();
            // A identidade do aplicativo é o que a central de notificações do
            // Windows procura para dizer quem avisou, e é ela que o instalador
            // NSIS registra. Entregada uma vez, aqui, porque nem a ferramenta nem
            // a agenda devem calcular um segundo identificador.
            local::notificar::instalar(&app.config().identifier);
            // O provedor opcional de visão usa o mesmo cadastro cifrado dos
            // provedores remotos e só é chamado quando a pessoa pede visão online.
            ai::provedores::instalar(app.path().app_config_dir()?.join(ai::provedores::ARQUIVO_VISAO));
            // A agenda mora na mesma pasta de configuração que as outras escolhas
            // gravadas, e a raiz é calculada aqui uma vez: duas contas fariam dois
            // arquivos e uma tela que mostra metade do que o relógio disparou.
            agenda::instalar(app.path().app_config_dir()?.join(agenda::ARQUIVO));
            // O fio da fila de tarefas: um para o aplicativo inteiro. Ele nasce
            // aqui e dorme até a primeira tarefa chegar — acordado pela chegada
            // e pelo fim de cada turno, sem relógio nenhum.
            tarefas::instalar(&handle);
            // O mesmo acordo dos agentes de fundo: um fio para o aplicativo, nascido
            // aqui, dormindo até o primeiro agente ser criado pela conversa.
            agentes::instalar(
                &handle,
                app.path().app_config_dir()?.join("agentes.json"),
            )?;
            // A porta de fora, com o mesmo acordo: um registro para o aplicativo
            // inteiro, nascido aqui. A folha do portão de permissões é entregue à mão
            // porque o estado não guarda registro nenhum — é o que `Ponte::novo`,
            // `McpManager::new` e `Maquina::novo` também recebem desta variável.
            canais::porta::instalar(&handle, Arc::clone(&registro))?;
            let mut events = manager.subscribe();
            let relogio = handle.clone();
            let clip_handle = handle.clone();
            let gs_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match events.recv().await {
                        Ok(event) => {
                            let _ = handle.emit("mcp-event", &event);
                        }
                        // A lagged receiver must not silently hide state from the
                        // UI: tell it how many events it missed so it can refetch.
                        Err(RecvError::Lagged(missed)) => {
                            let _ = handle.emit("mcp-events-lagged", missed);
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            });

            let expiry = Arc::clone(&manager);
            // O codificador descansa no mesmo relógio que expira aprovações e toca a
            // agenda: um ticker próprio seria um segundo acordo sobre quando o
            // aplicativo olha para si mesmo, e a folga de cinco minutos não pede um
            // relógio mais miúdo que este. A chamada não espera o motor, então o
            // passo de 30 s nunca é um turno parado na porta.
            let codificador = Arc::clone(&app.state::<AppState>().memoria);
            let conversa = Arc::clone(&app.state::<AppState>().ai);
            let voz = Arc::clone(&app.state::<AppState>().voz);
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(30));
                loop {
                    tick.tick().await;
                    expiry.expire_approvals();
                    // A agenda toca no mesmo relógio que expira as aprovações: um
                    // ticker por tarefa seria dois acordos sobre quando o aplicativo
                    // olha para si mesmo. O primeiro toque acontece já, na abertura,
                    // e é ele que dispara o que venceu com a janela fechada.
                    let relatorio = agenda::rodar(&relogio, agenda::agora_ms());
                    if !relatorio.mudo() {
                        let _ = relogio.emit("agenda-evento", &relatorio.evento());
                    }
                    // A olhada é barata e não espera nada; o que cai — os pesos do
                    // codificador, os do modelo de conversa saindo da placa e as
                    // instâncias da voz saindo da memória do processo — é trabalho de
                    // thread bloqueante, então vai para o mesmo lugar para onde vai uma
                    // carga. Os três no mesmo passo porque a casa tem uma noção de ocioso
                    // só, e uma memória só para devolver.
                    let casa = Arc::clone(&codificador);
                    let motor = Arc::clone(&conversa);
                    let moradora = Arc::clone(&voz);
                    tauri::async_runtime::spawn_blocking(move || {
                        casa.esfriar_se_ocioso(ai::memoria::FOLGA_CODIFICADOR);
                        motor.descansar_se_ocioso(state::FOLGA_MOTOR);
                        moradora.descansar_se_ocioso(voz::FOLGA_VOX);
                    });
                }
            });

            // Clipboard: inicializa o estado e começa a monitorar a área de
            // transferência. A cada segundo, compara o texto atual com o último
            // conhecido e emite evento quando algo novo é copiado.
            clipboard::init();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(1));
                loop {
                    tick.tick().await;
                    clipboard::verificar_novo(&clip_handle);
                }
            });

            // Global shortcut: Ctrl+Space invoca o Aether de qualquer lugar.
            // O handler é registrado aqui; o frontend escuta o evento
            // "global-shortcut" e abre a Command Palette.
            {
                use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
                let _ = app.global_shortcut().on_shortcut("CmdOrCtrl+Space", move |_id, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let _ = gs_handle.emit("global-shortcut", "toggle");
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_connectors,
            commands::save_connector,
            commands::remove_connector,
            commands::connect_connector,
            commands::disconnect_connector,
            commands::connected_connectors,
            commands::all_tools,
            commands::call_tool,
            commands::pending_approvals,
            commands::resolve_approval,
            commands::permission_mode,
            commands::set_permission_mode,
            commands::session_grants,
            commands::grant_session,
            commands::revoke_session,
            commands::granted_folders,
            commands::grant_folder,
            commands::revoke_folder,
            commands::ide_estado,
            commands::ide_abrir,
            commands::ide_seguir,
            commands::ide_fechar,
            commands::ide_abas,
            commands::arvore_filhos,
            commands::arquivo_abrir,
            commands::arquivo_gravar,
            commands::arquivo_criar,
            commands::arquivo_renomear,
            commands::arquivo_apagar,
            commands::arquivos_por_nome,
            commands::busca_no_projeto,
            commands::busca_substituir,
            commands::terminal_abrir,
            commands::terminal_escrever,
            commands::terminal_redimensionar,
            commands::terminal_fechar,
            commands::terminal_listar,
            commands::git_estado,
            commands::git_filas,
            commands::git_diff,
            commands::git_original,
            commands::git_acao,
            commands::problemas_portador,
            commands::problemas_rodar,
            commands::ide_vigia_ligar,
            commands::ide_vigia_desligar,
            commands::mcp_catalog,
            commands::mcp_install,
            commands::mcp_install_cancel,
            commands::mcp_uninstall,
            commands::mcp_servidor_estado,
            commands::mcp_servidor_publicar,
            commands::mcp_servidor_fechar,
            commands::mcp_servidor_token,
            commands::ponte_estado,
            commands::ponte_publicar,
            commands::ponte_fechar,
            commands::ponte_token,
            commands::opencode_estado,
            commands::opencode_servindo,
            commands::opencode_preferencias,
            commands::opencode_braco_escolher,
            commands::opencode_binario_apontar,
            commands::opencode_cadeia,
            commands::opencode_instalar,
            commands::opencode_garantir,
            commands::ide_editar,
            commands::opencode_abrir,
            commands::opencode_fechar,
            commands::opencode_saida,
            commands::opencode_perguntar,
            commands::fonte_painel,
            commands::fonte_escolher,
            commands::fonte_salvar,
            commands::fonte_remover,
            commands::plugin_listar,
            commands::bancos_listar,
            commands::bancos_salvar,
            commands::bancos_remover,
            commands::bancos_descobrir,
            commands::ligacoes_obter,
            commands::ligacoes_aplicar,
            commands::ligacoes_layout,
            commands::set_locale,
            commands::ai_status,
            commands::model_library_settings,
            commands::model_library_set,
            commands::vision_model_status,
            commands::vision_local_descrever,
            commands::ai_ajustar,
            commands::model_download,
            commands::model_download_cancel,
            commands::model_delete,
            commands::model_load,
            commands::model_solto,
            commands::chat_reset,
            commands::chat_cancel,
            commands::chat_compactar,
            commands::chat_send,
            commands::chat_tarefa,
            commands::tarefas_listar,
            commands::tarefa_remover,
            commands::agentes_listar,
            commands::agente_parar,
            commands::agente_pausar,
            commands::agente_retomar,
            commands::agente_remover,
            commands::agenda_listar,
            commands::agenda_criar,
            commands::agenda_cancelar,
            commands::acoes_painel,
            commands::conversas_listar,
            commands::conversa_nova,
            commands::conversa_criar_em_fundo,
            commands::visao_estado,
            commands::visao_salvar,
            commands::visao_descrever,
            commands::imagem_ocr,
            commands::conversa_abrir,
            commands::conversa_ler,
            commands::conversa_renomear,
            commands::conversa_apagar,
            commands::voz_estado,
            commands::voz_medidor,
            commands::voz_ajustar,
            commands::voz_falar,
            commands::voz_prever,
            commands::voz_parar,
            commands::voz_ouvir,
            commands::voz_transcrever,
            commands::voz_cancelar_escuta,
            commands::voz_baixar,
            commands::voz_baixar_cancelar,
            commands::voz_apagar,
            commands::rag_estado,
            commands::rag_ajustar,
            commands::rag_indexar,
            commands::rag_indexar_cancelar,
            commands::rag_apagar,
            commands::memoria_buscar,
            commands::memoria_aquecer,
            commands::motor_aquecer,
            commands::base_estado,
            commands::base_listar,
            commands::base_escrever,
            commands::base_apagar,
            commands::base_fixar,
            commands::adaptadores_estado,
            commands::adaptadores_ajustar,
            commands::adaptador_adicionar,
            commands::adaptador_apagar,
            commands::runtime_estado,
            commands::runtime_verificar,
            commands::runtime_instalar,
            commands::runtime_cancelar,
            commands::bancada_casos,
            commands::bancada_rodar,
            commands::bancada_cancelar,
            commands::rede_estado,
            commands::rede_ajustar,
            commands::clipboard_historico,
            commands::clipboard_fixar,
            commands::clipboard_remover,
            commands::clipboard_limpar,
            commands::clipboard_colar,
            commands::sistema_info,
            commands::sistema_rede,
            commands::sistema_processos,
            commands::canais_listar,
            commands::canais_sessoes,
            commands::canais_criar,
            commands::canais_remover,
            commands::canais_definir_instrucoes,
            commands::canais_definir_ativo,
            commands::canais_vincular_agente,
            commands::canais_definir_instrucoes_sessao,
            commands::canais_estado,
            commands::canais_publicar,
            commands::canais_derrubar,
        ])
        .build(tauri::generate_context!())
        .expect("failed to run Aether")
        .run(|app, event| {
            // Fechar a janela era o fim do arquivo para os servidores MCP: o
            // processo filho morre no `Drop` do transporte, e o transporte mora
            // no gerenciador — que nada segurava. Resto de `node.exe` escutando
            // uma porta com um token que ninguém mais conhece não é um detalhe
            // de encerramento, é um servidor vivo fora do app.
            //
            // O prazo é a despedida com teto: um servidor teimoso que não
            // responde ao `shutdown` não pode segurar a saída da janela.
            if let tauri::RunEvent::Exit = event {
                let manager = app.state::<AppState>().manager.clone();
                let ponte = app.state::<AppState>().ponte.clone();
                let state = app.state::<AppState>();
                tauri::async_runtime::block_on(async {
                    let _ = tokio::time::timeout(PRAZO_DESLIGAR, manager.desligar()).await;
                    // A ponte é a mesma espécie de resto: um endereço de escuta com
                    // um segredo que ninguém mais conhece. Sair sem derrubá-la é
                    // deixar o servidor de pé depois do aplicativo.
                    // O filho `opencode` é o mesmo resto, em tamanho maior: 213
                    // megabytes donos de uma porta e de uma senha que ninguém mais tem.
                    let _ = tokio::time::timeout(PRAZO_DESLIGAR, state.opencode.fechar()).await;
                    let _ = tokio::time::timeout(PRAZO_DESLIGAR, ponte.fechar()).await;
                    // A porta dos canais é o mesmo resto na ponta de entrada: uma
                    // escuta com um segredo que a tela já não conhece, e um turno de
                    // agente que pode estar no meio. `derrubar` espera o que já estava
                    // conectado, com o mesmo teto dos vizinhos.
                    let _ = tokio::time::timeout(PRAZO_DESLIGAR, canais::porta::derrubar()).await;
                // As cascas de terminal são o último tipo de resto: uma `pwsh`
                // aberta continua sendo um processo com o PATH e o histórico do
                // dono, vivo depois da janela que o chamou.
                ide::terminal::encerrar_tudo(&state.terminal);
                // O vigia é o mesmo tipo de resto, em forma de thread: largado sem
                // esta linha, o handle de vigilância do sistema sobrevive à janela
                // que o abriu e o laço continua acordando para ninguém.
                ide::vigia::encerrar_tudo(&state.vigia);
                });
            }
        });
}

/// Quanto o aplicativo espera a despedida dos servidores MCP antes de sair do
/// jeito bruto. Cinco segundos é o teto visível para quem fecha a janela.
const PRAZO_DESLIGAR: Duration = Duration::from_secs(5);

/// Onde o carregador pode achar as DLLs nativas — `sherpa-onnx-c-api.dll` para a
/// voz e `llama.dll`/`ggml*.dll` para a inferência. É ao lado do executável que
/// o `build.rs` as publica, que é como o `cargo tauri dev` e o instalador as
/// distribui, e na pasta de recursos do pacote. A ordem importa — a primeira que
/// existir vence, e é dela que o `onnxruntime.dll` tem de vir junto.
///
/// A pasta do runtime baixado pelo aplicativo entra no meio: num PC onde o
/// instalador não levou as DLLs, é ela que atende, e o conjunto tem de estar
/// inteiro numa pasta só — a `ggml.dll` carrega os próprios backends da pasta de
/// onde foi aberta.
fn pastas_de_dll(app: &tauri::App) -> Vec<PathBuf> {
    let mut pastas = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(pai) = exe.parent() {
            pastas.push(pai.to_path_buf());
        }
    }
    if let Ok(dados) = app.path().app_local_data_dir() {
        pastas.push(runtime::pasta(&dados));
    }
    if let Ok(recursos) = app.path().resource_dir() {
        pastas.push(recursos);
    }
    pastas
}