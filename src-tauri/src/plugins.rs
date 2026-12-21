//! Plugin de agente: uma pasta dentro da pasta de configuração com um
//! `manifesto.json`, e o manifesto declara um comando que responde ao turno.
//!
//! O plugin não é ferramenta e não entra no catálogo: ele morar no mesmo
//! seletor «quem responde» que a placa e o `opencode`, porque para o laço do
//! turno ele é um `Gerador` como os outros três. O contrato com o comando é
//! cru: o prompt renderizado entra pelo stdin e a resposta sai pelo stdout, em
//! pedaços, para a tela mostrar chegando.
//!
//! Confiar num plugin é confiar no executável que o manifesto aponta — assim
//! como instalar uma extensão em qualquer editor: quem copia a pasta para a
//! configuração é o dono da máquina. O que o aplicativo garante é o contorno:
//! o manifesto é lido e validado antes de virar escolha, um id torto ou repetido
//! fica de fora da lista com o motivo dito, e o turno nunca obedece um `ativo`
//! que não ache um manifesto válido por trás.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::ai::engine::{Emission, Gerador, Generation, Prompt, SamplingParams, StopReason};
use crate::idiomas::tr;

/// O prompt que o plugin recebe: as trocas da conversa, uma por linha, no
/// formato `papel: conteúdo`. Um comando cru não aprende uma gramática de
/// ferramenta sozinho, e prometer uma não é fatia desta.
pub const TEMPLATE: &str =
    "{%- for m in messages -%}{{ m.role }}: {{ m.content }}\n{%- endfor -%}";

fn janela_por_padrao() -> usize {
    8_192
}

fn prazo_por_padrao() -> u64 {
    120
}

/// O que um `manifesto.json` declara. Os campos desconhecidos derrubam a leitura
/// de propósito: um manifesto que cresce sem o aplicativo saber é um contrato
/// que ninguém conferiu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifesto {
    /// A identidade curta que o seletor cita: minúsculas, dígitos e traço.
    pub id: String,
    pub nome: String,
    /// O executável que responde: caminho absoluto ou nome no PATH.
    pub comando: String,
    #[serde(default)]
    pub argumentos: Vec<String>,
    /// Os tokens que o plugin declara caber na conversa.
    #[serde(default = "janela_por_padrao")]
    pub contexto: usize,
    /// Segundos até o plugin ser considerado mudo; depois disso o filho cai.
    #[serde(default = "prazo_por_padrao")]
    pub prazo: u64,
}

/// Um manifesto lido do disco, e onde ele mora.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Visto {
    pub manifesto: Manifesto,
    pub caminho: PathBuf,
}

/// Uma pasta de plugin que não virou escolha. O motivo é dito, porque o plugin
/// que some sem dizer é o que o dono reinstala sem entender.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quebrado {
    pub caminho: PathBuf,
    pub motivo: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Colecao {
    pub plugins: Vec<Visto>,
    pub quebrados: Vec<Quebrado>,
}

fn forma_ok(id: &str) -> bool {
    id.len() >= 2
        && id.len() <= 40
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && !id.ends_with('-')
}

/// O motivo de o manifesto não poder virar escolha, e `None` quando pode.
pub fn falha(manifesto: &Manifesto, vistos: &[Visto]) -> Option<String> {
    if !forma_ok(&manifesto.id) {
        return Some(tr("erros.pluginId", &[("id", &manifesto.id)]));
    }
    if manifesto.id == crate::ai::provedores::LOCAL || manifesto.id == crate::ai::provedores::OPENCODE
    {
        return Some(tr("erros.pluginIdReservado", &[("id", &manifesto.id)]));
    }
    if manifesto.nome.trim().is_empty() {
        return Some(tr("erros.pluginNome", &[]));
    }
    if manifesto.comando.trim().is_empty() {
        return Some(tr("erros.pluginComando", &[]));
    }
    if vistos.iter().any(|v| v.manifesto.id == manifesto.id) {
        return Some(tr("erros.pluginRepetido", &[("id", &manifesto.id)]));
    }
    None
}

/// A pasta dos plugins: `<config>/plugins`, na mesma raiz que `visao.json`.
pub fn pasta() -> Result<PathBuf> {
    let config = crate::ai::provedores::arquivo()?;
    Ok(config.parent().unwrap_or(config.as_path()).join("plugins"))
}

/// Lê a pasta inteira na ordem dos nomes: a lista não pode dançar conforme o
/// sistema devolve as entradas, porque o seletor a mostra na mesma ordem.
pub fn listar() -> Colecao {
    let mut colecao = Colecao { plugins: Vec::new(), quebrados: Vec::new() };
    let Ok(pasta) = pasta() else { return colecao };
    let Ok(entradas) = std::fs::read_dir(&pasta) else { return colecao };
    let mut dirs: Vec<PathBuf> = entradas.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let manifesto = dir.join("manifesto.json");
        if !manifesto.is_file() {
            colecao
                .quebrados
                .push(Quebrado { caminho: manifesto, motivo: tr("erros.pluginSemManifesto", &[]) });
            continue;
        }
        let texto = match std::fs::read_to_string(&manifesto) {
            Ok(texto) => texto,
            Err(erro) => {
                colecao.quebrados.push(Quebrado { caminho: manifesto, motivo: erro.to_string() });
                continue;
            }
        };
        let lido: Manifesto = match serde_json::from_str(&texto) {
            Ok(lido) => lido,
            Err(erro) => {
                colecao.quebrados.push(Quebrado { caminho: manifesto, motivo: erro.to_string() });
                continue;
            }
        };
        if let Some(motivo) = falha(&lido, &colecao.plugins) {
            colecao.quebrados.push(Quebrado { caminho: manifesto, motivo });
            continue;
        }
        colecao.plugins.push(Visto { manifesto: lido, caminho: manifesto });
    }
    colecao
}

/// O manifesto válido que o `ativo` cita, se cite um.
pub fn buscar(ativo: &str) -> Option<Manifesto> {
    listar()
        .plugins
        .into_iter()
        .find(|v| v.manifesto.id == ativo)
        .map(|v| v.manifesto)
}

/// Se o `ativo` tem um manifesto válido por trás.
pub fn tem(ativo: &str) -> bool {
    buscar(ativo).is_some()
}

/// A conta de tokens de um plugin: ele não traz tokenizer, então a régua estima
/// e a tela diz «≈». Inventar uma contagem exata aqui seria mentir na medida.
fn estimar(texto: &str) -> usize {
    (texto.chars().count() / 4).max(1)
}

/// O gerador que fala com o comando do manifesto.
pub struct Agente {
    manifesto: Manifesto,
}

impl Agente {
    pub fn novo(manifesto: Manifesto) -> Self {
        Self { manifesto }
    }

    pub fn manifesto(&self) -> &Manifesto {
        &self.manifesto
    }
}

/// O desfecho da fala com o comando: o texto, ou o motivo de não ter texto.
enum Fala {
    Texto(String),
    Cancelado,
}

fn falha_filho(comando: &str, detalhe: &str) -> anyhow::Error {
    anyhow::anyhow!(tr("erros.pluginSpawn", &[("comando", comando), ("detalhe", detalhe)]))
}

impl Gerador for Agente {
    fn janela(&self) -> usize {
        self.manifesto.contexto.max(1)
    }

    /// Nenhum declarado: quem fecha a resposta é o fim do stdout do comando.
    fn paradas(&self) -> Vec<String> {
        Vec::new()
    }

    fn codificar(&self, texto: &str) -> Result<Vec<u32>> {
        Ok(vec![0; estimar(texto)])
    }

    fn conta_estimada(&self) -> bool {
        true
    }

    fn aceita_prefixo(&self) -> bool {
        false
    }

    fn gerar(
        &mut self,
        prompt: &Prompt,
        _params: &SamplingParams,
        _paradas: &[String],
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(Emission),
    ) -> Result<Generation> {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Generation::cancelada(prompt.ids.len()));
        }
        let inicio = Instant::now();
        match falar(&self.manifesto, &prompt.texto, cancel, emit)? {
            Fala::Texto(texto) => Ok(Generation {
                prompt_tokens: prompt.ids.len(),
                reused_tokens: 0,
                recorte_recusado: false,
                generated_tokens: estimar(&texto),
                prompt_ms: 0,
                decode_ms: inicio.elapsed().as_millis() as u64,
                stop: StopReason::Eos,
                text: texto,
            }),
            Fala::Cancelado => Ok(Generation::cancelada(prompt.ids.len())),
        }
    }
}

/// Escreve o prompt no stdin do filho, lê o stdout em pedaços e espera o fim. O
/// stderr é lido junto porque um filho que encha o pipe de erro para sempre
/// prende a leitura do stdout no mesmo lugar.
///
/// Nada aqui depende de um agendador: o `gerar` é síncrono e roda numa thread
/// bloqueante do aplicativo, então as duas pontas que não são o stdout andam em
/// threads do `std` e o relógio do Parar é um sono curto entre uma leitura e
/// outra. Um `read` preso só desperta quando o pipe fecha — por isso o Parar e o
/// prazo agem matando o filho, em vez de esperar por ele.
fn falar(
    manifesto: &Manifesto,
    prompt: &str,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Emission),
) -> Result<Fala> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    let comando = manifesto.comando.clone();
    let mut filho = Command::new(&comando)
        .args(&manifesto.argumentos)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|erro| falha_filho(&comando, &erro.to_string()))?;

    let Some(entrada) = filho.stdin.take() else {
        let _ = filho.kill();
        return Err(falha_filho(&comando, "sem stdin"));
    };
    let Some(mut saida) = filho.stdout.take() else {
        let _ = filho.kill();
        return Err(falha_filho(&comando, "sem stdout"));
    };
    let Some(mut erros) = filho.stderr.take() else {
        let _ = filho.kill();
        return Err(falha_filho(&comando, "sem stderr"));
    };

    let pedido = prompt.to_string();
    // Desanexadas de propósito: matar o filho não fecha o pipe que um neto herdou.
    std::thread::spawn(move || {
        let mut entrada = entrada;
        let _ = entrada.write_all(pedido.as_bytes());
        let _ = entrada.flush();
        // Soltar a entrada fecha o stdin: o plugin que lê até o fim vê EOF.
    });

    let (envia, recebe) = mpsc::channel();
    std::thread::spawn(move || {
        let mut peca = [0u8; 4096];
        loop {
            match saida.read(&mut peca) {
                Ok(0) => break,
                Ok(n) => {
                    if envia.send(peca[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    let (envia_erro, recebe_erro) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bruto = Vec::new();
        let _ = erros.read_to_end(&mut bruto);
        let _ = envia_erro.send(bruto);
    });

    let prazo = Duration::from_secs(manifesto.prazo.max(1));
    let limite = Instant::now() + prazo;
    let passo = Duration::from_millis(60);
    let inicio = Instant::now();
    let mut texto = String::new();
    let mut cancelado = false;
    let mut mudo = false;
    loop {
        match recebe.recv_timeout(passo) {
            Ok(peca) => {
                let fatia = String::from_utf8_lossy(&peca).to_string();
                texto.push_str(&fatia);
                emit(Emission::Delta(fatia));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = filho.kill();
            cancelado = true;
            break;
        }
        if inicio.elapsed() >= prazo {
            let _ = filho.kill();
            mudo = true;
            break;
        }
    }
    if cancelado {
        let _ = filho.wait();
        return Ok(Fala::Cancelado);
    }
    if mudo {
        let _ = filho.wait();
        bail!(tr("erros.pluginPrazo", &[("prazo", &prazo.as_secs().to_string())]));
    }

    // O prazo conta a fala inteira: um filho que feche o stdout e siga vivo não
    // pode segurar o turno depois de a resposta já ter chegado.
    let status = loop {
        match filho.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(erro) => return Err(falha_filho(&comando, &erro.to_string())),
        }
        if Instant::now() >= limite {
            let _ = filho.kill();
            bail!(tr("erros.pluginPrazo", &[("prazo", &prazo.as_secs().to_string())]));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Um neto que segurou o pipe de erro custa o detalhe, não o turno.
    let brutos = recebe_erro.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
    if status.success() {
        if texto.trim().is_empty() {
            bail!(tr("erros.pluginSilencioso", &[]));
        }
        return Ok(Fala::Texto(texto));
    }
    let detalhe = String::from_utf8_lossy(&brutos).trim().to_string();
    bail!(tr(
        "erros.pluginFalhou",
        &[
            ("comando", &comando),
            ("detalhe", &if detalhe.is_empty() { status.to_string() } else { detalhe }),
        ],
    ))
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::ai::chat::ChatTemplate;

    fn manifesto(id: &str) -> Manifesto {
        Manifesto {
            id: id.to_string(),
            nome: "Agente de teste".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec!["/c".to_string(), "echo".to_string()],
            contexto: janela_por_padrao(),
            prazo: prazo_por_padrao(),
        }
    }

    fn visto(id: &str) -> Visto {
        Visto { manifesto: manifesto(id), caminho: PathBuf::from("/x/manifesto.json") }
    }

    #[test]
    fn manifesto_completo_passa_na_régua() {
        assert_eq!(falha(&manifesto("eco"), &[]), None);
    }

    #[test]
    fn id_fora_da_forma_fica_fora_da_lista() {
        for id in ["E", "Eco", "eco_ok", "-eco", "eco-", "local", "opencode", &"a".repeat(41)] {
            assert!(falha(&manifesto(id), &[]).is_some(), "id {id} deveria falhar");
        }
    }

    #[test]
    fn id_repetido_fica_fora_da_lista() {
        let vistos = vec![visto("eco")];
        assert!(falha(&manifesto("eco"), &vistos).is_some());
        assert_eq!(falha(&manifesto("outro"), &vistos), None);
    }

    #[test]
    fn nome_e_comando_vazios_ficam_fora_da_lista() {
        let mut sem_nome = manifesto("eco");
        sem_nome.nome = "  ".to_string();
        assert!(falha(&sem_nome, &[]).is_some());
        let mut sem_comando = manifesto("eco");
        sem_comando.comando = String::new();
        assert!(falha(&sem_comando, &[]).is_some());
    }

    #[test]
    fn campo_desconhecido_derruba_a_leitura() {
        let erro = serde_json::from_str::<Manifesto>(
            r#"{"id":"eco","nome":"E","comando":"cmd","extra":1}"#,
        );
        assert!(erro.is_err());
    }

    #[test]
    fn template_renderiza_as_trocas_em_linhas() {
        let template = ChatTemplate::from_string(TEMPLATE, "plugin").expect("compila");
        use crate::ai::chat::ChatMessage;
        let texto = template
            .render(
                &[ChatMessage::new("system", "seja breve"), ChatMessage::new("user", "oi")],
                &[],
                false,
            )
            .expect("renderiza");
        assert!(texto.contains("system: seja breve"), "{texto}");
        assert!(texto.contains("user: oi"), "{texto}");
    }

    #[cfg(windows)]
    #[test]
    fn o_agente_traz_o_stdout_do_comando() {
        let manifesto = Manifesto {
            id: "eco".to_string(),
            nome: "Eco".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec!["/c".to_string(), "echo".to_string(), "resposta-do-eco".to_string()],
            contexto: 1_024,
            prazo: 30,
        };
        let mut agente = Agente::novo(manifesto);
        let cancel = AtomicBool::new(false);
        let prompt = Prompt { texto: "pede".to_string(), ids: vec![0, 1] };
        let geracao = agente
            .gerar(&prompt, &SamplingParams::default(), &[], &cancel, &mut |_| {})
            .expect("o comando responde");
        assert!(geracao.text.contains("resposta-do-eco"), "{}", geracao.text);
        assert_eq!(geracao.stop, StopReason::Eos);
    }

    #[cfg(windows)]
    #[test]
    fn o_comando_que_faz_ruido_devolve_o_motivo() {
        let manifesto = Manifesto {
            id: "ruim".to_string(),
            nome: "Ruim".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec![
                "/c".to_string(),
                "echo".to_string(),
                "deu-errado".to_string(),
                "1>&2".to_string(),
                "&&".to_string(),
                "exit".to_string(),
                "/b".to_string(),
                "3".to_string(),
            ],
            contexto: 1_024,
            prazo: 30,
        };
        let mut agente = Agente::novo(manifesto);
        let cancel = AtomicBool::new(false);
        let prompt = Prompt { texto: "pede".to_string(), ids: vec![0] };
        let erro = agente
            .gerar(&prompt, &SamplingParams::default(), &[], &cancel, &mut |_| {})
            .expect_err("o filho sai com código");
        assert!(erro.to_string().contains("deu-errado"), "{erro}");
    }

    #[cfg(windows)]
    #[test]
    fn o_filho_que_fala_e_trava_cai_no_prazo() {
        let manifesto = Manifesto {
            id: "trava".to_string(),
            nome: "Trava".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec!["/c".to_string(), "echo pedaco & ping -n 13 127.0.0.1".to_string()],
            contexto: 1_024,
            prazo: 2,
        };
        let mut agente = Agente::novo(manifesto);
        let cancel = AtomicBool::new(false);
        let prompt = Prompt { texto: "pede".to_string(), ids: vec![0] };
        let inicio = Instant::now();
        let erro = agente
            .gerar(&prompt, &SamplingParams::default(), &[], &cancel, &mut |_| {})
            .expect_err("o prazo corta o filho que fala e trava");
        let decorrido = inicio.elapsed();
        assert_eq!(erro.to_string(), tr("erros.pluginPrazo", &[("prazo", "2")]));
        assert!(decorrido < Duration::from_secs(8), "o turno demorou {decorrido:?}");
    }

    #[cfg(windows)]
    #[test]
    fn o_parar_no_meio_da_fala_corta_o_filho() {
        let manifesto = Manifesto {
            id: "fala".to_string(),
            nome: "Fala".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec!["/c".to_string(), "echo pedaco & ping -n 13 127.0.0.1".to_string()],
            contexto: 1_024,
            prazo: 30,
        };
        let mut agente = Agente::novo(manifesto);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let liga = {
            let cancel = std::sync::Arc::clone(&cancel);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1_200));
                cancel.store(true, Ordering::Relaxed);
            })
        };
        let prompt = Prompt { texto: "pede".to_string(), ids: vec![0] };
        let inicio = Instant::now();
        let geracao = agente
            .gerar(&prompt, &SamplingParams::default(), &[], &cancel, &mut |_| {})
            .expect("o filho responde");
        let decorrido = inicio.elapsed();
        liga.join().expect("a thread do parar");
        assert_eq!(geracao.stop, StopReason::Cancelled);
        assert!(decorrido < Duration::from_secs(8), "o turno demorou {decorrido:?} com o filho vivo");
    }

    #[cfg(windows)]
    #[test]
    fn um_turno_ja_parado_nao_abre_nenhum_filho() {
        let marca = std::env::temp_dir()
            .join(format!("aether-filho-parado-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&marca);
        let manifesto = Manifesto {
            id: "marca".to_string(),
            nome: "Marca".to_string(),
            comando: "cmd.exe".to_string(),
            argumentos: vec![
                "/c".to_string(),
                format!("echo filho>{}", marca.display()),
            ],
            contexto: 1_024,
            prazo: 30,
        };
        let mut agente = Agente::novo(manifesto);
        // O Parar chegou antes de o `gerar` ser chamado: o turno frio ainda estava no
        // bloco da memória. Ao vivo, a conta de filhos ficou em zero por 11 s contra
        // um filho vivo por 7 s na mesma corrida sem o Parar.
        let cancel = AtomicBool::new(true);
        let prompt = Prompt { texto: "pede".to_string(), ids: vec![0] };
        let geracao = agente
            .gerar(&prompt, &SamplingParams::default(), &[], &cancel, &mut |_| {})
            .expect("o turno para sem erro");
        assert_eq!(geracao.stop, StopReason::Cancelled);
        assert!(!marca.exists(), "turno parado não pode abrir filho: {}", marca.display());
        let _ = std::fs::remove_file(&marca);
    }
}
