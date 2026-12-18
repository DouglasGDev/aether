use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT_APPROVAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentMode {
    Plan,
    Default,
    AutoAccept,
    Auto,
    FullAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolEffect {
    ReadOnly,
    Mutating,
    Destructive,
    /// Tira bytes da máquina. Não é um degrau acima de `Destructive`: é outro
    /// eixo, e por isso não se graduou junto com os três de sempre. O
    /// `Destructive` mexe no que está aqui, e o que estava aqui continua sendo
    /// da pessoa que apaga; o que sai pela rede já está do outro lado no momento
    /// em que a pessoa veria o cartão, e não há volta para o texto enviado.
    /// Nenhum modo autoriza este efeito em silêncio — ver `evaluate`.
    Rede,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

pub fn evaluate(
    mode: AgentMode,
    effect: ToolEffect,
    compound: bool,
    session_granted: bool,
) -> Decision {
    match mode {
        AgentMode::Plan => {
            if effect == ToolEffect::ReadOnly {
                Decision::Allow
            } else {
                Decision::Deny
            }
        }
        // Os dois modos que liberam o resto da máquina sem perguntar param na
        // porta de saída. O que um `Auto` compra é efeito sobre o que está aqui:
        // apagar um arquivo admite arrependimento e a máquina continua sendo da
        // pessoa, enquanto o texto enviado para fora já está do outro lado antes
        // de qualquer cartão. A rede não entra nesse pacote — ela é o único
        // efeito que todo modo ainda tem de aprovar a olho.
        AgentMode::Auto | AgentMode::FullAccess => {
            if effect == ToolEffect::Rede {
                Decision::Ask
            } else {
                Decision::Allow
            }
        }
        AgentMode::AutoAccept => match effect {
            ToolEffect::ReadOnly | ToolEffect::Mutating => Decision::Allow,
            ToolEffect::Destructive | ToolEffect::Rede => Decision::Ask,
        },
        AgentMode::Default => {
            // A prefix allowlist cannot verify what a pipe or substitution does,
            // so a compound command always earns a fresh prompt.
            if compound {
                Decision::Ask
            } else if matches!(effect, ToolEffect::Destructive | ToolEffect::Rede) {
                // Apagar e sair pela rede exigem um prompt novo mesmo com a
                // confiança da sessão: o Default é mais cauteloso que o
                // AutoAccept, que já pergunta para os dois. Um grant não pode
                // tornar o modo padrão menos seguro.
                Decision::Ask
            } else if session_granted {
                Decision::Allow
            } else {
                // ToolEffect comes from the server's own annotations, which the
                // MCP SDK warns are untrusted hints. Letting a read-only claim
                // skip approval would let a server grant itself trust, so the
                // default mode asks for everything until the user grants it.
                Decision::Ask
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub connector_id: String,
    pub tool: String,
    pub effect: ToolEffect,
    pub compound: bool,
    pub created_at: Instant,
    /// `None` é chamada manual/externa. O gate usa isto só para remover o pending
    /// do turno cancelado; grants de sessão não pertencem a um turno.
    pub turn_id: Option<u64>,
    /// Uma linha dizendo o que a ferramenta vai receber, já mascarada. Nasce no
    /// pedido e viaja no `pending_approvals` porque os argumentos completos só
    /// chegam ao front pela janela do evento: reload, ou aprovação aberta sem o
    /// evento visto, e o cartão ficaria mudo diante de um `run` que apaga disco.
    pub resumo: String,
    /// Identidade da chamada (conector + ferramenta + turno + argumentos). Serve só
    /// para dizer se o cartão que chega é o mesmo que já está esperando — o reload da
    /// janela entrega a mensagem outra vez pelo caminho do WebView2, e dois cartões
    /// aprovados são dois efeitos no disco.
    pub empreonta: String,
}

/// Até onde vai a linha que o cartão mostra. O argumento inteiro mora no pedido,
/// mas a janela é estreita e um `command` de três páginas não ajuda quem decide.
pub const LIMITE_RESUMO: usize = 220;

/// O teto de um valor dentro da linha. Um segredo mascarado não tem o que
/// estourar, e um caminho longo perde o fim antes de perder o começo.
const LIMITE_PEDACO: usize = 60;

/// Quem fala de credencial tem o valor trocado por `•`. A lista é por
/// substring porque a casa escreve `chave_cifrada`, `api_key` e `accessToken`
/// no mesmo pedido, e o nome é o que distingue o dado que sobra na tela do que
/// não pode sobrar.
const CHAVES_DE_SEGREGO: &[&str] = &[
    "chave",
    "senha",
    "password",
    "passwd",
    "token",
    "secret",
    "segredo",
    "key",
    "credential",
    "credencial",
];

fn fala_de_segredo(chave: &str) -> bool {
    let miudo = chave.to_lowercase();
    CHAVES_DE_SEGREGO.iter().any(|prefixo| miudo.contains(prefixo))
}

fn pedaco_da_valor(valor: &serde_json::Value) -> String {
    let texto = match valor {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => "nulo".to_string(),
        outro => outro.to_string(),
    };
    // Rubricar antes de cortar: um segredo partido ao meio deixa de ter formato e
    // passaria inteiro pela régua que procura o formato.
    deixa_na_medida(&crate::ai::segredo::redigir(&texto), LIMITE_PEDACO)
}

/// Os argumentos como a janela os vê: mesma estrutura, mesmas chaves, valores sem
/// segredo. Duas portas, dois motivos — `•` onde o **nome** da chave fala de
/// credencial, e a rubrica de [`crate::ai::segredo`] onde o segredo não tem nome mas
/// tem formato (uma `sk-…` dentro de um campo `dados`, um cartão dentro de um array).
///
/// Isto existe porque o cartão é um sumidouro como qualquer outro: o registro já sai
/// esqueletizado, o prompt já passa por [`crate::ai::segredo::redigir`], e a janela de
/// aprovação mostrava o `Chave sk-…` cru na tela enquanto o snapshot do mesmo pedido
/// dizia `chave=•`. O que roda é o pedido bruto — mascarar aqui não muda nada do que a
/// ferramenta recebe, só do que o dono lê antes de decidir.
pub fn argumentos_mascarados(argumentos: &serde_json::Value) -> serde_json::Value {
    varre_valor(argumentos)
}

/// Desce por objeto e array. Um token dentro de `{"auth":{"bearer":"…"}}` é tão
/// credencial quanto um na raiz, e parar no primeiro andar deixaria o cartão mudo
/// justo no formato que um servidor MCP externo costuma usar.
fn varre_valor(valor: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match valor {
        Value::Object(mapa) => {
            let mut saida = serde_json::Map::with_capacity(mapa.len());
            for (chave, filho) in mapa {
                let mascarado = if fala_de_segredo(chave) {
                    Value::String("•".to_string())
                } else {
                    varre_valor(filho)
                };
                saida.insert(chave.clone(), mascarado);
            }
            Value::Object(saida)
        }
        Value::Array(itens) => Value::Array(itens.iter().map(varre_valor).collect()),
        Value::String(texto) => Value::String(crate::ai::segredo::redigir(texto)),
        outra => outra.clone(),
    }
}

/// A linha que o cartão mostra quando ninguém lhe trouxe os argumentos. Ordenada
/// por chave para a mesma chamada dar a mesma linha, e cortada no teto para o
/// cartão continuar cabendo na tela.
pub fn resumo_dos_argumentos(argumentos: &serde_json::Value) -> String {
    let linha = match argumentos {
        serde_json::Value::Object(mapa) => {
            // Ordenar à mão: o `Map` do serde está com `preserve_order` neste
            // projeto, então ele devolve a ordem em que o modelo escreveu as
            // chaves — e dois cartões do mesmo pedido sairiam com linhas trocadas.
            let mut pares: Vec<(String, String)> = mapa
                .iter()
                .map(|(k, v)| {
                    let valor = if fala_de_segredo(k) {
                        "•".to_string()
                    } else {
                        pedaco_da_valor(v)
                    };
                    (k.clone(), format!("{k}={valor}"))
                })
                .collect();
            pares.sort();
            pares
                .iter()
                .map(|(_, par)| par.clone())
                .collect::<Vec<String>>()
                .join(" · ")
        }
        outra => pedaco_da_valor(outra),
    };
    deixa_na_medida(&linha, LIMITE_RESUMO)
}

/// A identidade de um pedido: o mesmo conector, a mesma ferramenta, o mesmo turno e
/// os mesmos argumentos. O turno entra para que dois agentes chamando a mesma escrita
/// ao mesmo tempo tenham cada um o seu cartão; `None` é a chamada vinda da janela ou de
/// fora, que não tem turno próprio.
///
/// Os argumentos saem em forma canônica porque a régua é igualdade de texto: sem ordenar
/// as chaves, `{a,b}` e `{b,a}` — o mesmo pedido reescrito — abririam dois cartões.
pub fn chave_do_pedido(
    connector_id: &str,
    ferramenta: &str,
    argumentos: &serde_json::Value,
    turn_id: Option<u64>,
) -> String {
    let mut dito = String::new();
    escrita_canonica(argumentos, &mut dito);
    format!(
        "{connector_id}\u{1}{ferramenta}\u{1}{}\u{1}{dito}",
        turn_id.map(|t| t.to_string()).unwrap_or_default()
    )
}

/// JSON reescrito com as chaves em ordem em cada andar. Não é para a tela nem para o
/// disco: é o texto que a `chave_do_pedido` compara, então ele só precisa dar a mesma
/// saída para o mesmo objeto, não ser bonito.
fn escrita_canonica(valor: &serde_json::Value, saida: &mut String) {
    match valor {
        serde_json::Value::Object(mapa) => {
            let mut chaves: Vec<&String> = mapa.keys().collect();
            chaves.sort();
            saida.push('{');
            for (i, chave) in chaves.iter().enumerate() {
                if i > 0 {
                    saida.push(',');
                }
                saida.push_str(chave);
                saida.push(':');
                escrita_canonica(&mapa[*chave], saida);
            }
            saida.push('}');
        }
        serde_json::Value::Array(itens) => {
            // Array é ordem-significativa: `[a, b]` e `[b, a]` são pedidos diferentes.
            saida.push('[');
            for (i, item) in itens.iter().enumerate() {
                if i > 0 {
                    saida.push(',');
                }
                escrita_canonica(item, saida);
            }
            saida.push(']');
        }
        outra => saida.push_str(&outra.to_string()),
    }
}

/// Corte por caractere, não por byte: a linha vai com acento, e fatiar no meio de
/// um `ç` trocaria o cartão por um caractere de substituição.
fn deixa_na_medida(texto: &str, teto: usize) -> String {
    let chars: Vec<char> = texto.chars().collect();
    if chars.len() <= teto {
        return texto.to_string();
    }
    let mut corto: String = chars[..teto].iter().collect();
    corto.push('…');
    corto
}

#[derive(Debug)]
pub struct PermissionGate {
    mode: AgentMode,
    timeout: Duration,
    session_grants: HashSet<String>,
    pending: HashMap<String, PendingApproval>,
    /// As chamadas que estão rodando agora, pela sua chave de pedido. É a guarda
    /// do caminho que **não** pede cartão: `pending` só cobre o que espera uma
    /// resposta na tela, e uma chamada que o modo deixa passar (`auto-accept`, ou
    /// efeito de leitura) não passa por lá — então uma reentrega do transporte a
    /// executaria duas vezes sem que nada avisasse. Diferente de `pending`, o que
    /// está aqui não é permanente: a chave volta embora quando a chamada acaba,
    /// ver [`ReservaEmVoo`].
    em_voo: HashSet<String>,
}

impl PermissionGate {
    pub fn new(mode: AgentMode) -> Self {
        Self {
            mode,
            timeout: DEFAULT_APPROVAL_TIMEOUT,
            session_grants: HashSet::new(),
            pending: HashMap::new(),
            em_voo: HashSet::new(),
        }
    }

    pub fn mode(&self) -> AgentMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: AgentMode) {
        self.mode = mode;
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    pub fn grant_session(&mut self, connector_id: &str) {
        self.session_grants.insert(connector_id.to_string());
    }

    pub fn revoke_session(&mut self, connector_id: &str) {
        self.session_grants.remove(connector_id);
    }

    pub fn session_grants(&self) -> Vec<String> {
        let mut grants: Vec<String> = self.session_grants.iter().cloned().collect();
        grants.sort();
        grants
    }

    pub fn decide(&self, connector_id: &str, effect: ToolEffect, compound: bool) -> Decision {
        evaluate(
            self.mode,
            effect,
            compound,
            self.session_grants.contains(connector_id),
        )
    }

    pub fn insert_pending(&mut self, id: String, approval: PendingApproval) {
        self.pending.insert(id, approval);
    }

    /// Põe o cartão na lista só se não houver outro exatamente igual esperando, e devolve
    /// o id desse outro quando havia — sem registrar nada nesse caso. Conferir e registrar
    /// dentro da mesma trava é o que fecha a janela entre o «não tem» e o «põe»: duas
    /// entregas da mesma mensagem chegariam juntas e cada uma abriria ficha própria.
    pub fn pendurar(&mut self, id: String, approval: PendingApproval) -> Option<String> {
        if let Some((antigo, _)) = self
            .pending
            .iter()
            .find(|(_, p)| p.empreonta == approval.empreonta)
        {
            return Some(antigo.clone());
        }
        self.pending.insert(id, approval);
        None
    }

    pub fn pending(&self) -> impl Iterator<Item = (&String, &PendingApproval)> {
        self.pending.iter()
    }

    pub fn resolve_pending(&mut self, id: &str) -> Option<PendingApproval> {
        self.pending.remove(id)
    }

    /// Reserva a chave só se ela não estiver em voo, e devolve `true` quando
    /// reservou; `false` quer dizer que outra chamada igual já está rodando e que
    /// nada foi tocado. Conferir e reservar dentro da mesma trava é a mesma regra
    /// do [`pendurar`]: duas entregas simultâneas da mesma mensagem não podem
    /// passar ambas pelo «não tem».
    pub fn reservar_em_voo(&mut self, chave: &str) -> bool {
        if self.em_voo.contains(chave) {
            return false;
        }
        self.em_voo.insert(chave.to_string());
        true
    }

    pub fn soltar_em_voo(&mut self, chave: &str) {
        self.em_voo.remove(chave);
    }

    /// Quantas chamadas estão reservadas. Só para as guardas: o portão não usa
    /// este número para decidir nada.
    pub fn chamadas_em_voo(&self) -> usize {
        self.em_voo.len()
    }

    /// Apaga somente os cards do turno. Diferente de `flush_connector`, não
    /// revoga a confiança da sessão nem toca em chamadas manuais/outros turnos.
    pub fn cancel_turn(&mut self, turn_id: u64) -> Vec<String> {
        let stale: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, approval)| approval.turn_id == Some(turn_id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &stale {
            self.pending.remove(id);
        }
        stale
    }

    /// Um conector que para não pode deixar aprovações apontando para um
    /// processo morto.
    ///
    /// A confiança cai antes das aprovações, e a ordem é o que permite recuperar a
    /// trava: os dois conjuntos são mutados um depois do outro, então um panic no
    /// meio deixa um estado que não é o de antes nem o de depois. Escolhido o
    /// meio que sobra, sobra o restrito — sem a confiança, uma aprovação órfã não
    /// autoriza chamada nenhuma, e ela morre sozinha no `expire_pending`. Pelo
    /// caminho contrário a aprovação apagada deixaria o conector reconectado
    /// decidido como `Allow` sem card, e o motor nem saberia perguntar.
    pub fn flush_connector(&mut self, connector_id: &str) -> Vec<String> {
        self.session_grants.remove(connector_id);
        let stale: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, a)| a.connector_id == connector_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &stale {
            self.pending.remove(id);
        }
        stale
    }

    pub fn expire_pending(&mut self, now: Instant) -> Vec<String> {
        if self.timeout.is_zero() {
            return Vec::new();
        }
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, a)| now.duration_since(a.created_at) >= self.timeout)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &expired {
            self.pending.remove(id);
        }
        expired
    }
}

/// A chave reservada enquanto a chamada dela está rodando. Quem solta a chave é o
/// [`Drop`], e é isso que faz a reserva ser **em voo** e não permanente: um pedido
/// igual que chega depois de o primeiro ter acabado é pedido novo, e tem de poder
/// rodar. É o que separa esta guarda do cartão — o cartão só solta a chave quando a
/// pessoa responde, e por isso pode bloquear uma repetição legítima depois de
/// resolvido; a reserva solta quando a chamada acaba.
///
/// Ela vive dentro da tarefa que executa a chamada, então volta junto quando a
/// tarefa é descartada: inclusive quando o futuro é solto no meio da espera, e
/// inclusive por panic. Sem isto uma chamada que nunca terminasse deixaria a chave
/// presa, e toda repetição futura dela seria recusa para sempre.
pub struct ReservaEmVoo<'a> {
    gate: &'a Mutex<PermissionGate>,
    chave: String,
}

impl<'a> ReservaEmVoo<'a> {
    pub fn nova(gate: &'a Mutex<PermissionGate>, chave: String) -> Self {
        Self { gate, chave }
    }
}

impl Drop for ReservaEmVoo<'_> {
    fn drop(&mut self) {
        // A mesma política do resto do estado do aplicativo: lock envenenado não é
        // motivo para perder a chave. Um panic em outra chamada não pode prender
        // todas as repetições futuras dela.
        crate::state::trava_estado(self.gate).soltar_em_voo(&self.chave);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::trava_estado;
    use std::sync::Arc;

    fn approval(connector_id: &str) -> PendingApproval {
        approval_turn(connector_id, None)
    }

    fn approval_turn(connector_id: &str, turn_id: Option<u64>) -> PendingApproval {
        PendingApproval {
            connector_id: connector_id.to_string(),
            tool: "run".into(),
            effect: ToolEffect::Mutating,
            compound: false,
            created_at: Instant::now(),
            turn_id,
            resumo: "nada=•".into(),
            empreonta: chave_do_pedido(connector_id, "run", &serde_json::Value::Null, turn_id),
        }
    }

    #[test]
    fn cancelar_turno_remove_so_os_pendings_dele_e_preserva_o_grant() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.grant_session("browser");
        gate.insert_pending("a".into(), approval_turn("browser", Some(7)));
        gate.insert_pending("b".into(), approval_turn("device", Some(7)));
        gate.insert_pending("c".into(), approval_turn("browser", Some(8)));
        gate.insert_pending("d".into(), approval_turn("browser", None));

        let mut cancelados = gate.cancel_turn(7);
        cancelados.sort();
        assert_eq!(cancelados, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(gate.pending().count(), 2);
        assert!(
            gate.cancel_turn(7).is_empty(),
            "segundo cancelamento é vazio"
        );
        assert_eq!(
            gate.decide("browser", ToolEffect::Mutating, false),
            Decision::Allow,
            "cancelar um turno não revoga a confiança da sessão"
        );
        assert!(gate.resolve_pending("c").is_some());
        assert!(gate.resolve_pending("d").is_some());
    }

    #[test]
    fn plan_mode_is_read_only() {
        assert_eq!(
            evaluate(AgentMode::Plan, ToolEffect::ReadOnly, false, true),
            Decision::Allow
        );
        assert_eq!(
            evaluate(AgentMode::Plan, ToolEffect::Mutating, false, true),
            Decision::Deny
        );
        assert_eq!(
            evaluate(AgentMode::Plan, ToolEffect::Destructive, false, true),
            Decision::Deny
        );
        // O plano não executa nada que altere a máquina, e a rede altera mais do
        // que a máquina: manda fora o que aqui está.
        assert_eq!(
            evaluate(AgentMode::Plan, ToolEffect::Rede, false, true),
            Decision::Deny
        );
    }

    #[test]
    fn auto_and_full_access_bypass_prompts() {
        for mode in [AgentMode::Auto, AgentMode::FullAccess] {
            assert_eq!(
                evaluate(mode, ToolEffect::Destructive, true, false),
                Decision::Allow
            );
            // A exceção é uma só, e ela é o motivo deste efeito existir: o modo
            // que libera o disco inteiro ainda pergunta antes de mandar um byte
            // para fora da máquina.
            assert_eq!(
                evaluate(mode, ToolEffect::Rede, false, false),
                Decision::Ask,
                "{mode:?} liberou a rede sem perguntar"
            );
        }
    }

    /// A régua inteira, num só lugar: todo modo, comando composto ou não, com ou
    /// sem a confiança da sessão. Nenhum dos vinte cruzamentos devolve `Allow`
    /// para a rede — e é isto que impede um modo novo de herdar egresso de
    /// silêncio, porque a lista de modos é o que o teste percorre.
    #[test]
    fn nenhum_modo_aprova_a_rede() {
        for mode in [
            AgentMode::Plan,
            AgentMode::Default,
            AgentMode::AutoAccept,
            AgentMode::Auto,
            AgentMode::FullAccess,
        ] {
            for compound in [false, true] {
                for granted in [false, true] {
                    assert_ne!(
                        evaluate(mode, ToolEffect::Rede, compound, granted),
                        Decision::Allow,
                        "{mode:?} composto={compound} concedido={granted} aprovou a rede"
                    );
                }
            }
        }
        // O plano recusa (não executa nada que não leia); os outros quatro
        // perguntam — e perguntar é a decisão explícita que o efeito exige.
        assert_eq!(
            evaluate(AgentMode::Plan, ToolEffect::Rede, false, false),
            Decision::Deny
        );
        for mode in [
            AgentMode::Default,
            AgentMode::AutoAccept,
            AgentMode::Auto,
            AgentMode::FullAccess,
        ] {
            assert_eq!(
                evaluate(mode, ToolEffect::Rede, false, false),
                Decision::Ask
            );
        }
    }

    #[test]
    fn a_confianca_da_sessao_nao_compra_a_porta_de_saida() {
        // O grant de sessão é a pessoa dizendo "confio neste conector" uma vez.
        // Ele cobre o que acontece dentro da máquina; um pedido que sai dela
        // continua tendo de ser aprovado a cada vez, no modo mais cauteloso que
        // existe e no mais liberado que existe.
        for mode in [AgentMode::Default, AgentMode::FullAccess] {
            let mut gate = PermissionGate::new(mode);
            gate.grant_session("computador");
            assert_eq!(
                gate.decide("computador", ToolEffect::Rede, false),
                Decision::Ask,
                "{mode:?} deixou a rede passar pela confiança da sessão"
            );
            // A mesma confiança continua valendo para o que é daqui — sem isto o
            // teste não provaria que foi a rede que mudou a resposta.
            assert_eq!(
                gate.decide("computador", ToolEffect::Mutating, false),
                Decision::Allow
            );
        }
    }

    #[test]
    fn o_efeito_da_rede_serdeja_como_a_palavra_rede() {
        // O efeito viaja para a interface como texto: uma chave nova aqui é uma
        // chave que a tela e o `mcp.json` vão ler.
        assert_eq!(
            serde_json::to_value(ToolEffect::Rede).unwrap(),
            serde_json::json!("rede")
        );
    }

    #[test]
    fn auto_accept_still_asks_for_destructive() {
        assert_eq!(
            evaluate(AgentMode::AutoAccept, ToolEffect::Mutating, false, false),
            Decision::Allow
        );
        assert_eq!(
            evaluate(AgentMode::AutoAccept, ToolEffect::Destructive, false, false),
            Decision::Ask
        );
        assert_eq!(
            evaluate(AgentMode::AutoAccept, ToolEffect::Rede, false, true),
            Decision::Ask
        );
    }

    #[test]
    fn compound_command_overrides_session_grant() {
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::Mutating, false, true),
            Decision::Allow
        );
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::Mutating, true, true),
            Decision::Ask
        );
    }

    #[test]
    fn session_grant_does_not_skip_destructive_prompt() {
        // O Default é mais cauteloso que o AutoAccept, que já pergunta para
        // destrutivo. Um grant de sessão não pode tornar o modo padrão menos
        // seguro: apagar exige um prompt novo mesmo com a confiança da sessão.
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::Destructive, false, true),
            Decision::Ask
        );
    }

    #[test]
    fn default_mode_asks_without_grant() {
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::Mutating, false, false),
            Decision::Ask
        );
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::ReadOnly, false, false),
            Decision::Ask
        );
    }

    #[test]
    fn a_server_read_only_claim_cannot_grant_itself_trust() {
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::ReadOnly, false, false),
            Decision::Ask
        );
        assert_eq!(
            evaluate(AgentMode::Default, ToolEffect::ReadOnly, false, true),
            Decision::Allow
        );
    }

    #[test]
    fn session_grant_is_scoped_to_one_connector() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.grant_session("filesystem");
        assert_eq!(
            gate.decide("filesystem", ToolEffect::Mutating, false),
            Decision::Allow
        );
        assert_eq!(
            gate.decide("github", ToolEffect::Mutating, false),
            Decision::Ask
        );
        gate.revoke_session("filesystem");
        assert_eq!(
            gate.decide("filesystem", ToolEffect::Mutating, false),
            Decision::Ask
        );
    }

    #[test]
    fn flushing_a_connector_revokes_grant_and_pending() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.grant_session("browser");
        gate.insert_pending("a".into(), approval("browser"));
        gate.insert_pending("b".into(), approval("device"));

        let flushed = gate.flush_connector("browser");
        assert_eq!(flushed, vec!["a".to_string()]);
        assert_eq!(gate.pending().count(), 1);
        assert_eq!(
            gate.decide("browser", ToolEffect::Mutating, false),
            Decision::Ask
        );
    }

    #[test]
    fn unanswered_approval_expires() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.set_timeout(Duration::from_secs(900));
        gate.insert_pending("a".into(), approval("browser"));

        let now = Instant::now();
        assert!(gate.expire_pending(now).is_empty());
        assert_eq!(
            gate.expire_pending(now + Duration::from_secs(901)),
            vec!["a".to_string()]
        );
        assert_eq!(gate.pending().count(), 0);
    }

    #[test]
    fn zero_timeout_never_expires() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.set_timeout(Duration::ZERO);
        gate.insert_pending("a".into(), approval("browser"));
        let expired = gate.expire_pending(Instant::now() + Duration::from_secs(86_400));
        assert!(expired.is_empty());
        assert_eq!(gate.pending().count(), 1);
    }

    #[test]
    fn resolving_pending_removes_it() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        gate.insert_pending("a".into(), approval("browser"));
        assert!(gate.resolve_pending("a").is_some());
        assert!(gate.resolve_pending("a").is_none());
    }

    /// O cartão é a última coisa que a pessoa lê antes de deixar um comando tocar
    /// na máquina dela, e a linha que ele mostra nasce aqui, não na tela: o mapa
    /// de pedidos do front vem de um evento que não sobrevive a reload. Um resumo
    /// que escrevesse `chave=sk-…` transformaria a janela de aprovação no lugar
    /// onde o segredo aparece.
    #[test]
    fn o_resumo_do_pedido_mascara_quem_fala_de_credencial() {
        let pedido = serde_json::json!({
            "comando": "ipconfig /all",
            "chave_cifrada": "sk-VAI-QUEMAR-SE-APARECER",
            "api_key": "outro-que-nao-pode-sair",
        });
        let linha = resumo_dos_argumentos(&pedido);
        assert!(linha.contains("comando=ipconfig /all"), "{linha}");
        assert!(linha.contains("api_key=•"), "{linha}");
        assert!(linha.contains("chave_cifrada=•"), "{linha}");
        assert!(!linha.contains("sk-VAI-QUEMAR"), "{linha}");
        assert!(!linha.contains("outro-que-nao-pode-sair"), "{linha}");
    }

    /// Duas chamadas iguais têm de dar a mesma linha, senão a pessoa compara dois
    /// cartões e vê dois pedidos diferentes. Daí a ordem por chave (o `Object` do
    /// serde é um mapa sem ordem) e o teto, que é o que mantém o cartão na tela em
    /// vez de empurrar os botões para fora dela.
    #[test]
    fn o_resumo_do_pedido_ordena_as_chaves_e_cabe_na_tela() {
        let mut pedido = serde_json::Map::new();
        for i in 0..40 {
            pedido.insert(format!("zz_{i:02}"), serde_json::json!("valor-{i}"));
            pedido.insert(format!("aa_{i:02}"), serde_json::json!([i, i + 1]));
        }
        let linha = resumo_dos_argumentos(&serde_json::Value::Object(pedido));
        assert!(
            linha.starts_with("aa_00=[0,1] · aa_01=[1,2] · aa_02="),
            "{linha}"
        );
        assert_eq!(linha.chars().count(), LIMITE_RESUMO + 1, "{linha}");
        assert!(linha.ends_with('…'), "{linha}");
        let curto = resumo_dos_argumentos(&serde_json::json!({ "b": 2, "a": 1 }));
        assert_eq!(curto, "a=1 · b=2");
        assert_eq!(
            resumo_dos_argumentos(&serde_json::json!({})),
            String::new(),
            "pedido sem argumento não enche o cartão de nada"
        );
    }

    /// Nome de chave é um jeito de esconder; formato de valor é outro, e os dois não
    /// se cobrem. Um `sk-…` dentro de um campo chamado `dados` não tem nada que o
    /// entregue — e a linha precisa passar pela rubrica canônica, a mesma que protege
    /// o prompt e o registro, senão o cartão viraria o buraco por onde a casa olha o
    /// segredo que ela mesma esconde em todo o resto.
    #[test]
    fn o_resumo_rubrica_o_que_nao_tem_nome_de_segredo() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let linha = resumo_dos_argumentos(&serde_json::json!({
            "dados": format!("a chave boa é {chave}"),
        }));
        assert!(!linha.contains(chave), "{linha}");
        assert!(
            linha.contains(crate::ai::segredo::MARCA),
            "rubricar sem dizer que havia algo é apagar em silêncio: {linha}"
        );
    }

    /// A outra porta: os argumentos que vão no evento e o cartão desenha chave por
    /// chave. Aqui não há linha com teto — há a estrutura, então o que tem de valer é
    /// descer por objeto e array, trocar por `•` o que tem nome de credencial e rubricar
    /// o que tem forma, sem tocar no pedido bruto de quem decide executar.
    #[test]
    fn a_janela_recebe_os_argumentos_sem_segredo_em_cada_andar() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let bruto = serde_json::json!({
            "caminho": "C:\\temp\\a.txt",
            "token": "abc123",
            "auth": { "bearer": chave },
            "extra": [{ "senha": chave }, "sem-nada"],
            "dados": format!("liga depois em {chave}"),
            "tentativas": 3,
        });
        let antes = bruto.clone();
        let tela = argumentos_mascarados(&bruto);
        assert_eq!(tela["token"], "•");
        assert_eq!(tela["caminho"], "C:\\temp\\a.txt", "o que decide não é segredo");
        assert_eq!(tela["tentativas"], 3, "número não é texto para rubricar");
        assert_eq!(
            tela["auth"]["bearer"],
            crate::ai::segredo::MARCA,
            "segredo com formato e chave sem nome sai rubricado, não apagado: {}",
            tela["auth"]["bearer"]
        );
        assert_eq!(tela["extra"][0]["senha"], "•");
        assert_eq!(tela["extra"][1], "sem-nada");
        let texto = tela["dados"].as_str().expect("string");
        assert!(!texto.contains(chave), "{texto}");
        assert!(texto.contains(crate::ai::segredo::MARCA), "{texto}");
        assert_eq!(bruto, antes, "mascarar é cópia: o pedido de quem roda não muda");
    }

    /// O relógio da aprovação é a régua do cartão velho, não desta guarda: um pedido
    /// igual que chega depois de o primeiro ter resolvido é uma chamada nova, e tem de
    /// abrir ficha própria.
    #[test]
    fn a_mesma_chamada_nao_pende_duas_vezes() {
        let mut gate = PermissionGate::new(AgentMode::Default);
        let mesma = || {
            let mut a = approval("browser");
            a.empreonta = chave_do_pedido(
                "browser",
                "run",
                &serde_json::json!({ "caminho": "C:/x", "n": 1 }),
                None,
            );
            a
        };
        assert_eq!(gate.pendurar("a".into(), mesma()), None, "o primeiro é novo");
        assert_eq!(
            gate.pendurar("b".into(), mesma()),
            Some("a".to_string()),
            "a mesma entrega abriu ficha nova"
        );
        assert_eq!(gate.pending().count(), 1, "ficaram dois cartões de um pedido");
    }

    /// Desligar a duplicata sem ligar o radar: tudo o que diferencia dois pedidos de
    /// verdade tem de continuar abrindo dois cartões. Conector, ferramenta, turno e cada
    /// andar do argumento estão aqui de propósito.
    #[test]
    fn pedido_diferente_tem_cartao_novo() {
        let bruto = serde_json::json!({ "caminho": "C:/x" });
        let base = chave_do_pedido("browser", "run", &bruto, None);
        let virgem = PermissionGate::new(AgentMode::Default);
        let mut um = PermissionGate::new(AgentMode::Default);
        let mut dois = PermissionGate::new(AgentMode::Default);
        let por = |dito: String| {
            let mut a = approval("browser");
            a.empreonta = dito;
            a
        };
        assert_eq!(um.pendurar("a".into(), por(base.clone())), None);
        assert_eq!(
            dois.pendurar("a".into(), por(base.clone())),
            None,
            "gate novo não conhecia o pedido"
        );
        for dito in [
            chave_do_pedido("device", "run", &bruto, None),
            chave_do_pedido("browser", "escrever", &bruto, None),
            chave_do_pedido("browser", "run", &bruto, Some(7)),
            chave_do_pedido("browser", "run", &serde_json::json!({ "caminho": "C:/y" }), None),
            chave_do_pedido("browser", "run", &serde_json::json!({ "caminho": "C:/x", "n": 0 }), None),
        ] {
            assert_ne!(dito, base, "{dito} é o mesmo pedido disfarçado");
            assert_eq!(
                um.pendurar(dito.clone(), por(dito.clone())),
                None,
                "diferente foi tomado por duplicata"
            );
        }
        assert_eq!(
            virgem.pending().count(),
            0,
            "consultar duplicata não pode mexer em gate alheio"
        );
        assert_eq!(um.pending().count(), 6);
    }

    /// A chave é igualdade de texto, então a ordem que o modelo escreveu não pode
    /// mudar a resposta. Array é o contrário: `[a,b]` e `[b,a]` são pedidos distintos,
    /// e tratá-los como iguais recusaria uma chamada legítima.
    #[test]
    fn a_chave_canonica_ordena_objeto_e_preserva_array() {
        let um = chave_do_pedido(
            "browser",
            "run",
            &serde_json::json!({ "b": { "y": 2, "x": 1 }, "a": [1, 2] }),
            Some(3),
        );
        let dois = chave_do_pedido(
            "browser",
            "run",
            &serde_json::json!({ "a": [1, 2], "b": { "x": 1, "y": 2 } }),
            Some(3),
        );
        assert_eq!(um, dois, "o mesmo objeto em outra ordem é outro pedido");
        let trocado = chave_do_pedido(
            "browser",
            "run",
            &serde_json::json!({ "a": [2, 1], "b": { "x": 1, "y": 2 } }),
            Some(3),
        );
        assert_ne!(um, trocado, "inverter a ordem de um array é outra chamada");
        assert_ne!(
            um,
            chave_do_pedido(
                "browser",
                "run",
                &serde_json::json!({ "b": { "y": 2, "x": 1 }, "a": [1, 2] }),
                Some(4),
            ),
            "turno não pode ser surdo"
        );
    }

    // -----------------------------------------------------------------------
    // A reserva em voo
    // -----------------------------------------------------------------------
    //
    // O cartão (`pendurar`) só cobre o que espera resposta na tela. Uma chamada que o
    // modo deixa passar não passa por lá, e uma reentrega do transporte a executaria
    // duas vezes sem que nada avisasse — é o buraco que `SEC.md` anotou como medido e
    // não corrigido. O que fecha é esta reserva, e ela só vale enquanto a chamada
    // roda: soltar a chave é o que separa «já está rodando» de «já rodou».

    fn chave_de_prova() -> String {
        chave_do_pedido(
            "computador",
            "escrever_arquivo",
            &serde_json::json!({ "caminho": "a.txt", "conteudo": "uma vez só" }),
            None,
        )
    }

    #[test]
    fn a_reserva_em_voo_recusa_a_igual_e_devolve_a_chave_quando_solta() {
        let mut gate = PermissionGate::new(AgentMode::FullAccess);
        let chave = chave_de_prova();

        assert!(gate.reservar_em_voo(&chave), "a primeira reserva é livre");
        assert_eq!(gate.chamadas_em_voo(), 1);
        assert!(
            !gate.reservar_em_voo(&chave),
            "a segunda entrega da mesma mensagem não pode reservar de novo"
        );
        assert_eq!(
            gate.chamadas_em_voo(),
            1,
            "a recusa não pode ter acrescentado nada à lista"
        );
        // Mesmo conector e mesma ferramenta, outros argumentos: é outro pedido, e
        // recusá-lo seria a guarda virar um só para a ferramenta inteira.
        assert!(gate.reservar_em_voo(&chave_do_pedido(
            "computador",
            "escrever_arquivo",
            &serde_json::json!({ "caminho": "b.txt", "conteudo": "uma vez só" }),
            None,
        )));
        assert_eq!(gate.chamadas_em_voo(), 2);

        gate.soltar_em_voo(&chave);
        assert_eq!(gate.chamadas_em_voo(), 1);
        assert!(
            gate.reservar_em_voo(&chave),
            "depois de acabar, a mesma chamada é chamada nova"
        );
    }

    #[tokio::test]
    async fn a_reserva_devolve_a_chave_quando_a_tarefa_e_descartada_no_meio() {
        let gate = Arc::new(Mutex::new(PermissionGate::new(AgentMode::FullAccess)));
        let chave = chave_de_prova();

        // A reserva vive dentro da tarefa, como na execução de verdade. Descartar a
        // tarefa no meio da espera tem de soltar a chave: sem isto uma chamada que
        // nunca terminasse prenderia a chave para sempre, e toda repetição futura dela
        // seria recusa — a guarda virando buraco em vez de guarda.
        let tarefa = tokio::spawn({
            let gate = Arc::clone(&gate);
            let chave = chave.clone();
            async move {
                assert!(trava_estado(&gate).reservar_em_voo(&chave));
                let _reserva = ReservaEmVoo::nova(&gate, chave);
                std::future::pending::<()>().await;
            }
        });
        while trava_estado(&gate).chamadas_em_voo() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        tarefa.abort();
        let _ = tarefa.await;
        assert_eq!(
            trava_estado(&gate).chamadas_em_voo(),
            0,
            "a tarefa descartada deixou a chave presa"
        );
    }

    #[test]
    fn lock_envenenado_nao_prende_a_chave_reservada() {
        let gate = Arc::new(Mutex::new(PermissionGate::new(AgentMode::FullAccess)));
        let chave = chave_de_prova();
        assert!(trava_estado(&gate).reservar_em_voo(&chave));

        // Envenenar de propósito: um panic com a trava na mão é o estado que o `Drop`
        // encontra se outra chamada morrer no meio. O `Drop` usa a mesma política do
        // resto do estado (`trava_estado` recupera o dado), e a chave tem de voltar
        // embora — senão o panic de uma chamada prendesse todas as repetições futuras
        // dela, e um `Drop` que panique durante a desmontagem fecharia o processo.
        let envenenou = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _trava = trava_estado(&gate);
            panic!("panic com a trava na mão");
        }));
        assert!(envenenou.is_err(), "sem panic não há lock envenenado");

        {
            let _reserva = ReservaEmVoo::nova(&gate, chave);
        }
        assert_eq!(
            trava_estado(&gate).chamadas_em_voo(),
            0,
            "o Drop travou ou deixou a chave presa com a trava envenenada"
        );
    }
}
