//! O registro dos canais: que portas existem, quem trabalha em cada uma e o que
//! cada sessão recebeu de instrução.
//!
//! Um arquivo só, `canais.json`, ao lado de `agentes.json` e `conversas/`. A
//! escrita é a mesma dos vizinhos — temporário e troca atômica — porque um canal
//! interrompido no meio da gravação não pode deixar meia lista de portas.
//!
//! O id do canal é um slug que a pessoa escreve, não um caminho: nada aqui abre
//! arquivo por canal. O que *é* caminho é a conversa da sessão, e ela só existe
//! passando pela casa das conversas, que já confere o próprio id.

use crate::conversas::Conversas;
use crate::idiomas::tr;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// De que lado vem a mensagem de um canal. `Http` é a única que nasce de pé: é a
/// porta genérica, a mesma que o LangBot chama de HTTP/WebSocket bot, e serve
/// qualquer plataforma que saiba mandar um POST — webhook do Telegram, do Discord,
/// do Slack, um n8n, uma ponte no telefone. As plataformas oficiais entrariam como
/// tipos novos aqui, cada uma com o seu adaptador, e nenhuma muda este arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tipo {
    Http,
}

/// Uma sessão definida pela pessoa: a chave que vem do lado de fora, a conversa
/// onde o trabalho acontece e as instruções que ela passou para este canal desta
/// sessão.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sessao {
    pub id: String,
    /// A identidade que o lado de fora traz (`chave`). É ela que diz «esta mensagem
    /// é desta sessão»: duas pessoas no mesmo canal são duas sessões, e cada uma
    /// tem as suas instruções e a sua conversa.
    pub chave: String,
    /// A conversa onde o agente trabalha. Criada pela casa das conversas no instante
    /// em que a sessão nasce — antes disso não haveria onde gravar o trabalho.
    pub conversa: String,
    /// O que a pessoa passou para esta sessão. Vazio é sessão sem instrução própria:
    /// vale a ordem do canal, que é a de todas.
    #[serde(default)]
    pub instrucoes: String,
    pub criada: u64,
    pub atualizada: u64,
}

/// Um canal ligado: a porta, a ordem que o agente cumpre nela e as sessões.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Canal {
    pub id: String,
    pub nome: String,
    pub tipo: Tipo,
    /// A ordem que o agente cumpre enquanto este canal estiver ligado. É a ordem do
    /// conector, no sentido do LangBot: vale para toda sessão, e a sessão pode
    /// acrescentar a sua por cima.
    #[serde(default)]
    pub instrucoes: String,
    /// O agente dono deste canal. `None` até alguém ligar um: um canal sem agente é
    /// uma porta aberta sem ninguém do outro lado, e a porta recusa em vez de
    /// deixar a mensagem cair no chão.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agente: Option<String>,
    #[serde(default = "sim")]
    pub ativo: bool,
    pub criada: u64,
    pub atualizada: u64,
    #[serde(default)]
    pub sessoes: Vec<Sessao>,
}

fn sim() -> bool {
    true
}

/// O que a tela recebe. Não traz as instruções inteiras de cada sessão: é índice,
/// e o corpo é lido na conversa, que é onde ele mora.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanalCartao {
    pub id: String,
    pub nome: String,
    pub tipo: String,
    pub instrucoes: String,
    pub agente: Option<String>,
    pub ativo: bool,
    pub criada: u64,
    pub atualizada: u64,
    pub sessoes: usize,
}

/// O arquivo inteiro.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Persistencia {
    pub versao: u32,
    pub canais: Vec<Canal>,
}

impl Default for Persistencia {
    fn default() -> Self {
        Self { versao: 1, canais: Vec::new() }
    }
}

impl Canal {
    pub fn cartao(&self) -> CanalCartao {
        CanalCartao {
            id: self.id.clone(),
            nome: self.nome.clone(),
            tipo: format!("{:?}", self.tipo).to_lowercase(),
            instrucoes: self.instrucoes.clone(),
            agente: self.agente.clone(),
            ativo: self.ativo,
            criada: self.criada,
            atualizada: self.atualizada,
            sessoes: self.sessoes.len(),
        }
    }

    /// A chave é a identidade que o lado de fora traz. Vazia não é sessão: é um
    /// pedido sem dono, e aceitar um criaria uma conversa que ninguém consegue
    /// achar depois.
    fn chave_valida(chave: &str) -> bool {
        !chave.trim().is_empty() && !chave.contains('/') && !chave.contains('\\')
    }

    /// O slug que a pessoa escreve. Sem espaço, sem separador de pasta e sem o
    /// separador dos nomes qualificados de ferramenta (`__`), que é como o
    /// registro de conectores já recusa um id.
    fn id_valido(id: &str) -> bool {
        !id.is_empty()
            && !id.contains(char::is_whitespace)
            && !id.contains('/')
            && !id.contains('\\')
            && !id.contains(crate::connectors::meta::SEPARATOR)
            && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    }
}

/// O registro vivo. A lista muda inteira atrás da trava, como no registro de
/// agentes: é dado puro no sentido de `CONTRIBUTING.md`, e um leitor síncrono da
/// janela não pode panicar no meio de uma troca.
pub struct Canais {
    canais: Mutex<Vec<Canal>>,
    caminho: Mutex<Option<PathBuf>>,
}

fn agora() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Canais {
    pub fn novo() -> Self {
        Self { canais: Mutex::new(Vec::new()), caminho: Mutex::new(None) }
    }

    /// Restaura o arquivo antes de a porta subir. Uma sessão que estava no meio de
    /// um turno não é repetida: o que ela fez já aconteceu do lado de fora.
    pub fn carregar(&self, caminho: PathBuf) -> Result<()> {
        let texto = match std::fs::read_to_string(&caminho) {
            Ok(texto) => Some(texto),
            Err(erro) if erro.kind() == std::io::ErrorKind::NotFound => None,
            Err(erro) => {
                return Err(erro).with_context(|| {
                    tr(
                        "erros.canalFalhaCarregar",
                        &[("caminho", &caminho.display().to_string())],
                    )
                });
            }
        };
        let persistencia = match texto {
            Some(texto) => serde_json::from_str::<Persistencia>(&texto)
                .with_context(|| {
                    tr(
                        "erros.canalFalhaCarregar",
                        &[("caminho", &caminho.display().to_string())],
                    )
                })?,
            None => Persistencia::default(),
        };
        if persistencia.versao != 1 {
            bail!(tr("erros.canalVersaoIncompativel", &[]));
        }
        *self.canais.lock().unwrap_or_else(|e| e.into_inner()) = persistencia.canais;
        *self.caminho.lock().unwrap_or_else(|e| e.into_inner()) = Some(caminho);
        Ok(())
    }

    fn salvar_em(caminho: &Path, persistencia: &Persistencia) -> Result<()> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow::anyhow!(tr(
                    "erros.falhaCriarPasta",
                    &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
                ))
            })?;
        }
        let texto = serde_json::to_string_pretty(persistencia)
            .map_err(|e| {
                anyhow!(tr(
                    "erros.falhaSerializar",
                    &[("caminho", &caminho.display().to_string()), ("detalhe", &e.to_string())]
                ))
            })?;
        let temporario = caminho.with_extension("json.tmp");
        std::fs::write(&temporario, &texto).map_err(|e| {
            anyhow!(tr(
                "erros.falhaEscrever",
                &[("caminho", &temporario.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
        std::fs::rename(&temporario, caminho).with_context(|| {
            tr(
                "erros.falhaSubstituirConfig",
                &[("caminho", &caminho.display().to_string())],
            )
        })?;
        Ok(())
    }

    fn persistir(&self, canais: &[Canal]) -> Result<()> {
        let caminho = self
            .caminho
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(caminho) = caminho else { return Ok(()) };
        Self::salvar_em(&caminho, &Persistencia { versao: 1, canais: canais.to_vec() })
    }

    /// Toda mudança passa por aqui: clona, muda, grava e só então troca o vetor.
    /// Gravar antes de trocar é o que faz um disco que recusou não deixar a tela
    /// jurando uma porta que não existe.
    fn alterar<T>(&self, mudar: impl FnOnce(&mut Vec<Canal>) -> Result<T>) -> Result<T> {
        let atuais = self.canais.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut proximos = atuais.clone();
        let resultado = mudar(&mut proximos)?;
        self.persistir(&proximos)?;
        *self.canais.lock().unwrap_or_else(|e| e.into_inner()) = proximos;
        Ok(resultado)
    }

    pub fn estado(&self) -> Vec<CanalCartao> {
        self.canais
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(Canal::cartao)
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Canal> {
        self.canais
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|c| c.id == id)
            .cloned()
    }

    pub fn criar(&self, id: &str, nome: &str, tipo: Tipo, instrucoes: &str) -> Result<CanalCartao> {
        if !Canal::id_valido(id) {
            bail!(tr("erros.canalIdInvalido", &[("id", id)]));
        }
        if nome.trim().is_empty() {
            bail!(tr("erros.canalSemNome", &[]));
        }
        self.alterar(|canais| {
            if canais.iter().any(|c| c.id == id) {
                bail!(tr("erros.canalIdDuplicado", &[("id", id)]));
            }
            let agora = agora();
            let canal = Canal {
                id: id.to_string(),
                nome: nome.trim().to_string(),
                tipo,
                instrucoes: instrucoes.trim().to_string(),
                agente: None,
                ativo: true,
                criada: agora,
                atualizada: agora,
                sessoes: Vec::new(),
            };
            let cartao = canal.cartao();
            canais.push(canal);
            Ok(cartao)
        })
    }

    pub fn remover(&self, id: &str) -> Result<()> {
        self.alterar(|canais| {
            let achou = canais.iter().position(|c| c.id == id);
            match achou {
                Some(indice) => {
                    canais.remove(indice);
                    Ok(())
                }
                None => bail!(tr("erros.canalDesconhecido", &[("id", id)])),
            }
        })
    }

    /// A ordem do canal. Trocar a ordem é trocar o que o agente cumpre, e a pessoa
    /// tem de poder fazer isso com a porta de pé.
    pub fn definir_instrucoes(&self, id: &str, texto: &str) -> Result<CanalCartao> {
        self.alterar(|canais| {
            let canal = canais
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!(tr("erros.canalDesconhecido", &[("id", id)])))?;
            canal.instrucoes = texto.trim().to_string();
            canal.atualizada = agora();
            Ok(canal.cartao())
        })
    }

    pub fn definir_ativo(&self, id: &str, ativo: bool) -> Result<CanalCartao> {
        self.alterar(|canais| {
            let canal = canais
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!(tr("erros.canalDesconhecido", &[("id", id)])))?;
            canal.ativo = ativo;
            canal.atualizada = agora();
            Ok(canal.cartao())
        })
    }

    /// Liga um agente ao canal. É «um agente pra cada um que eu conectar»: a pessoa
    /// conecta a porta e escolhe quem trabalha nela.
    pub fn vincular_agente(&self, id: &str, agente: Option<String>) -> Result<CanalCartao> {
        self.alterar(|canais| {
            let canal = canais
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!(tr("erros.canalDesconhecido", &[("id", id)])))?;
            canal.agente = agente;
            canal.atualizada = agora();
            Ok(canal.cartao())
        })
    }

    /// As instruções de uma sessão, ou `None` se a sessão não tem instrução própria.
    pub fn definir_instrucoes_sessao(
        &self,
        canal_id: &str,
        chave: &str,
        texto: &str,
    ) -> Result<Sessao> {
        self.alterar(|canais| {
            let canal = canais
                .iter_mut()
                .find(|c| c.id == canal_id)
                .ok_or_else(|| anyhow!(tr("erros.canalDesconhecido", &[("id", canal_id)])))?;
            if !Canal::chave_valida(chave) {
                bail!(tr("erros.sessaoChaveInvalida", &[("chave", chave)]));
            }
            let sessao = canal
                .sessoes
                .iter_mut()
                .find(|s| s.chave == chave)
                .ok_or_else(|| anyhow!(tr("erros.sessaoDesconhecida", &[("chave", chave)])))?;
            sessao.instrucoes = texto.trim().to_string();
            sessao.atualizada = agora();
            canal.atualizada = sessao.atualizada;
            Ok(sessao.clone())
        })
    }

    /// A sessão que atende uma mensagem desta chave, criand-a se é a primeira vez.
    /// A conversa da sessão nasce aqui, pela casa das conversas: é ela que confere
    /// o id e que grava o arquivo, e um canal que criasse conversa por conta própria
    /// seria uma segunda verdade sobre onde o trabalho mora.
    pub fn sessao_da(
        &self,
        conversas: &Conversas,
        canal_id: &str,
        chave: &str,
    ) -> Result<Sessao> {
        if !Canal::chave_valida(chave) {
            bail!(tr("erros.sessaoChaveInvalida", &[("chave", chave)]));
        }
        // Primeiro olha o que já existe: uma chave que já tem sessão tem de continuar
        // com a mesma conversa, senão o histórico da pessoa se perde a cada mensagem.
        if let Some(existente) = self
            .get(canal_id)
            .and_then(|canal| canal.sessoes.into_iter().find(|s| s.chave == chave))
        {
            return Ok(existente);
        }
        let agora = agora();
        self.alterar(|canais| {
            // O canal é conferido dentro da troca, com a trava na mão. Fora dela um
            // pedido a uma porta que não existe — ou a uma que foi removida entre uma
            // leitura e outra — criava a conversa primeiro e só depois descobria o
            // canal, deixando um arquivo de conversa órfão no disco a cada pedido.
            let canal = canais
                .iter_mut()
                .find(|c| c.id == canal_id)
                .ok_or_else(|| anyhow!(tr("erros.canalDesconhecido", &[("id", canal_id)])))?;
            // Duas mensagens da mesma chave chegando juntas não podem criar duas
            // sessões: a segunda acha a primeira.
            if let Some(ja) = canal.sessoes.iter().position(|s| s.chave == chave) {
                canal.sessoes[ja].atualizada = agora;
                return Ok(canal.sessoes[ja].clone());
            }
            let titulo = canal.nome.clone();
            let ficha = conversas.criar_sem_ativar()?;
            if !titulo.is_empty() {
                // O nome vem de dado real — o canal e a chave que a mensagem trouxe —,
                // não de um exemplo inventado.
                let _ = conversas.renomear(&ficha.id, &titulo);
            }
            let sessao = Sessao {
                id: format!("{}-{}", canal_id, ficha.id),
                chave: chave.to_string(),
                conversa: ficha.id.clone(),
                instrucoes: String::new(),
                criada: agora,
                atualizada: agora,
            };
            canal.sessoes.push(sessao.clone());
            canal.atualizada = agora;
            Ok(sessao)
        })
    }

    /// O bloco de sistema da conversa de uma sessão de canal: o objetivo do agente
    /// ligado ao canal, a ordem do canal e a instrução que a pessoa passou para
    /// esta sessão. É o que `agentes::bloco_da_conversa` devolve quando a conversa
    /// não é de agente nenhum — e a conversa de sessão nunca é: ela nasce aqui,
    /// uma por chave, e o agente ligado ao canal trabalha nela.
    ///
    /// As três partes entram só quando existe alguma. Um canal sem ordem e uma
    /// sessão sem instrução não têm bloco a dar, e um bloco com cabeçalho vazio é o
    /// modelo lendo uma frase que não diz nada.
    pub fn bloco_da_conversa(&self, conversa: &str) -> Option<String> {
        // O canal é lido e solto antes de qualquer outra trava: `objetivo_do` toma a
        // trava do bando de agentes, e duas travas seguras ao mesmo tempo são o
        // caminho curto para um beco sem saída.
        let canal = self
            .canais
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|canal| canal.sessoes.iter().any(|s| s.conversa == conversa))
            .cloned()?;
        let propria = canal
            .sessoes
            .iter()
            .find(|s| s.conversa == conversa)
            .map(|s| s.instrucoes.clone());
        let mut linhas: Vec<String> = Vec::new();
        if let Some(agente) = canal.agente.as_deref() {
            if let Some(objetivo) = crate::agentes::objetivo_do(agente) {
                linhas.push(tr("conversa.blocoCanalObjetivo", &[("objetivo", &objetivo)]));
            }
        }
        if !canal.instrucoes.trim().is_empty() {
            linhas.push(tr("conversa.blocoCanalOrdem", &[
                ("canal", &canal.nome),
                ("ordens", &canal.instrucoes),
            ]));
        }
        if let Some(instrucoes) = propria.filter(|i| !i.trim().is_empty()) {
            linhas.push(tr("conversa.blocoCanalSessao", &[
                ("canal", &canal.nome),
                ("instrucoes", &instrucoes),
            ]));
        }
        (!linhas.is_empty()).then(|| linhas.join("\n\n"))
    }

    /// O canal que é dono de uma conversa, com o seu agente. É o que diz a uma
    /// mensagem de fora quem tem de trabalhar nela.
    pub fn dono_da_conversa(&self, conversa: &str) -> Option<(Canal, Option<String>)> {
        self.canais
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|canal| canal.sessoes.iter().any(|s| s.conversa == conversa))
            .map(|canal| (canal.clone(), canal.agente.clone()))
    }
}

// ---------------------------------------------------------------------------
// A casa do aplicativo
// ---------------------------------------------------------------------------

/// O registro do aplicativo. Global como a raiz da agenda e o bando de agentes: é
/// a única maneira de a porta de fora e as ferramentas síncronas chegarem aos
/// canais sem um estado paralelo que a tela e o motor veriam diferente.
static CASA: OnceLock<Arc<Canais>> = OnceLock::new();

/// A casa das conversas, para as sessões nascerem com conversa de verdade.
static CONVERSAS: OnceLock<Arc<Conversas>> = OnceLock::new();

pub fn instalar(caminho: PathBuf, conversas: Arc<Conversas>) -> Result<()> {
    let canais = Arc::new(Canais::novo());
    canais.carregar(caminho)?;
    CONVERSAS.set(conversas).ok();
    CASA.set(canais).ok();
    Ok(())
}

/// Um canal pelo id, com as suas sessões. É o que a porta lê antes de atender: o id
/// vem do caminho do pedido, e um id que não está no registro não é uma porta.
pub fn get(canal_id: &str) -> Option<Canal> {
    CASA.get()?.get(canal_id)
}

/// Os cartões da lista da tela, pelo registro do aplicativo. Cartão e não canal: a
/// lista é relida a cada pintura e não precisa do corpo de cada sessão, e é o cartão
/// que não tem campo para ele.
pub fn listagem() -> Vec<CanalCartao> {
    CASA.get().map(|canais| canais.estado()).unwrap_or_default()
}

/// As sessões de um canal, com as instruções que a pessoa passou para cada uma. É a
/// leitura que a tela faz quando alguém escolhe um canal para ver as suas sessões —
/// sob demanda, não na lista, pelo mesmo motivo do cartão: corpo só quando se pede.
pub fn sessoes(canal_id: &str) -> Vec<Sessao> {
    CASA.get()
        .and_then(|canais| canais.get(canal_id))
        .map(|canal| canal.sessoes)
        .unwrap_or_default()
}

/// O registro do aplicativo para quem vai escrever nele. Recusa em vez de inventar
/// um registro vazio, como faz o `bando()` dos agentes: um canal criado sem cadastro
/// não volta no arquivo, e a pessoa veria a porta na tela e a perderia no reinício.
fn casa() -> Result<&'static Canais> {
    CASA.get()
        .map(Arc::as_ref)
        .ok_or_else(|| anyhow!(tr("erros.canalSemCadastro", &[])))
}

/// Um canal novo, pelo registro do aplicativo.
pub fn criar(id: &str, nome: &str, tipo: Tipo, instrucoes: &str) -> Result<CanalCartao> {
    casa()?.criar(id, nome, tipo, instrucoes)
}

/// Tira um canal. As conversas das sessões dele ficam no disco: apagar conversa é
/// decisão tomada na lista de conversas, e dois lugares apagando o mesmo arquivo é
/// dois lugares que podem discordar.
pub fn remover(id: &str) -> Result<()> {
    casa()?.remover(id)
}

/// A ordem do canal, pelo registro do aplicativo.
pub fn definir_instrucoes(id: &str, texto: &str) -> Result<CanalCartao> {
    casa()?.definir_instrucoes(id, texto)
}

/// Ligar e desligar um canal, pelo registro do aplicativo. Desligar é a recusa na
/// porta, não a remoção: as sessões e as conversas continuam lá.
pub fn definir_ativo(id: &str, ativo: bool) -> Result<CanalCartao> {
    casa()?.definir_ativo(id, ativo)
}

/// Ligar um agente ao canal, pelo registro do aplicativo. `None` desliga o agente:
/// um canal sem agente recusa em vez de deixar a mensagem cair no chão.
pub fn vincular_agente(id: &str, agente: Option<String>) -> Result<CanalCartao> {
    casa()?.vincular_agente(id, agente)
}

/// As instruções de uma sessão, pelo registro do aplicativo.
pub fn definir_instrucoes_sessao(canal_id: &str, chave: &str, texto: &str) -> Result<Sessao> {
    casa()?.definir_instrucoes_sessao(canal_id, chave, texto)
}

/// A sessão que atende uma mensagem desta chave, criá-la se é a primeira vez. É a
/// mesma função do registro, pelo registro do aplicativo: a conversa da sessão nasce
/// aqui, e a porta não tem segunda maneira de achar onde o trabalho mora.
pub fn sessao_da(conversas: &Conversas, canal_id: &str, chave: &str) -> Result<Sessao> {
    let canais = CASA.get().ok_or_else(|| anyhow!(tr("erros.canalSemCadastro", &[])))?;
    canais.sessao_da(conversas, canal_id, chave)
}

/// O bloco de uma conversa de canal, pelo registro do aplicativo. `None` quando a
/// conversa não pertence a nenhum canal — é o caso da conversa da janela, e o prompt
/// é o de sempre — e também quando o canal não tem ordem, a sessão não tem
/// instrução e o agente ligado não tem objetivo.
pub fn bloco_da_conversa(conversa: &str) -> Option<String> {
    CASA.get()?.bloco_da_conversa(conversa)
}

/// O canal dono de uma conversa, com o agente dele.
pub fn dono_da_conversa(conversa: &str) -> Option<(Canal, Option<String>)> {
    CASA.get()?.dono_da_conversa(conversa)
}

#[cfg(test)]
mod testes;