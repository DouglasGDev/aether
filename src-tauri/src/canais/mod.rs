//! Canais: a porta de entrada. O resto do aplicativo só fala para fora; isto é o
//! que faz alguém falar com ele de fora.
//!
//! A ideia vem do LangBot (`langbot-app/LangBot`), lida no `ARCHITECTURE.md` dele:
//! um processo é dono de adaptadores de plataforma, e cada plataforma ligada tem o
//! seu próprio `RuntimeBot` com política e rotas próprias — o caminho de dentro é
//! «adaptador → bot → agregador → fila → controller → pipeline → agente». O que o
//! Aether já tem é a ponta de trás desse caminho (agentes com conversa, objetivo e
//! agendador) e a ponta de frente (conectores, que são de saída: servidores MCP e
//! o embutido). Falta o meio, e é o que este módulo é.
//!
//! Três decisões que vêm do que já existe, não de gosto:
//!
//! - **Um canal é uma porta, não um processo.** O LangBot mantém um adaptador por
//!   plataforma porque cada uma fala uma API diferente; aqui o canal é a *ligação*
//!   — quem é dono dela, que agente trabalha nela e que sessão recebe o quê. O
//!   tipo diz de que lado vem a mensagem e nada mais: `Http` é a única porta que
//!   nasce de pé, e é a mesma que o LangBot chama de HTTP/WebSocket bot.
//! - **A sessão é a conversa.** No LangBot, «sessões descrevem conversas, não
//!   execuções» (`ARCHITECTURE.md`, *Conversation summary boundary*). Aqui a
//!   sessão guarda a chave que vem do lado de fora (`chave`), a conversa onde o
//!   trabalho acontece (`conversa`) e as instruções que a pessoa passou para ela
//!   (`instrucoes`). Trocar de sessão é trocar de conversa, e o histórico que a
//!   tela relê é o da conversa.
//! - **As instruções são derivadas, não gravadas no histórico.** É a mesma razão
//!   de `agentes::bloco_do`: um bloco copiado para dentro do histórico seria uma
//!   segunda cópia da ordem, capaz de divergir da primeira quando a pessoa muda o
//!   que passou. O que o modelo lê vem da ficha, no turno.

pub mod porta;
pub mod registro;

pub use porta::{Estado, Webhook};
pub use registro::{
    Canal, CanalCartao, Canais, Persistencia, Sessao, Tipo, bloco_da_conversa, criar,
    definir_ativo, definir_instrucoes, definir_instrucoes_sessao, dono_da_conversa, get, listagem,
    remover, sessao_da, sessoes, vincular_agente,
};