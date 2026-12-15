//! A IDE: o que o Aether é quando o dono abre um projeto, e não só uma
//! conversa.
//!
//! Este módulo é a camada da IDE. Ele não inventa uma segunda política de
//! acesso a disco: tudo passa pelas `local::pastas::Pastas`, que é o único
//! lugar que decide o que o aplicativo pode tocar. Abrir um projeto é, por
//! definição, conceder a pasta do projeto — assim o editor, a busca, o
//! terminal e o agente vêem exatamente o mesmo alcance, e não há uma janela
//! lateral que escreve onde a conversa está proibida de ler.
//!
//! Também não há aqui ferramenta para o modelo: as ferramentas do agente
//! continuam em `local/`. O que mora aqui é o que a tela pede.

pub mod arvore;
pub mod assistente;
pub mod busca;
pub mod contexto;
pub mod git;
pub mod problemas;
pub mod projeto;
pub mod terminal;
pub mod vigia;

pub use projeto::Projeto;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Milissegundos desde o epoch, para o carimbo de «aberto em».
pub(crate) fn agora_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Milissegundos desde o epoch a partir de um `SystemTime` de arquivo. A tela
/// formata a data no idioma escolhido, então é o número cru que viaja.
pub(crate) fn epoch_ms(tempo: SystemTime) -> Option<u64> {
    tempo.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// O nome de um caminho, para a árvore e para as abas.
pub(crate) fn nome_de(caminho: &Path) -> String {
    caminho
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| caminho.to_string_lossy().into_owned())
}

/// A linguagem de um arquivo pela extensão: a mesma resposta que o cartão do
/// agente dá, para o editor não chamar de `rust` o que a conversa já chamou.
pub fn linguagem(caminho: &Path) -> String {
    crate::local::vista::linguagem(caminho)
}

/// O caminho visto de dentro da raiz do projeto, ou `None` quando ele não está
/// lá. Git e portador de diagnóstico respondem com caminho absoluto, e o
/// prefixo verbatim do Windows não compare com um caminho comum — por isso os
/// dois lados são despidos antes da comparação. O que não é do projeto fica de
/// fora da lista: um erro numa dependência não é um problema da IDE.
pub fn relativo_da_raiz(raiz: &Path, arquivo: &str) -> Option<String> {
    let base = crate::local::pastas::sem_verbatim(raiz.canonicalize().ok()?);
    let cru = Path::new(arquivo);
    let absoluto = if cru.is_absolute() { cru.to_path_buf() } else { base.join(cru) };
    let resolvido =
        crate::local::pastas::sem_verbatim(absoluto.canonicalize().unwrap_or(absoluto));
    let relativo = resolvido.strip_prefix(&base).ok()?;
    (!relativo.as_os_str().is_empty()).then(|| relativo.display().to_string().replace('\\', "/"))
}

/// Tira do estado da IDE o projeto que é o checkout de onde o Aether roda.
///
/// A regra nova precisa de uma passagem no arranque: um `ide.json` gravado por
/// uma versão que ainda deixava abrir a própria casa traria de volta uma janela
/// apontando para o fonte do aplicativo, onde toda aba nasce somente-leitura.
/// Devolve `true` quando algo saiu — que é quando o arquivo merece ser regravado.
pub fn podar_proprio(projeto: &mut Projeto) -> bool {
    match crate::local::proprio::raiz() {
        Some(fonte) => podar_fonte(projeto, fonte),
        // Pacote instalado: não há checkout, e a guarda se desliga sozinha.
        None => false,
    }
}

/// O mesmo julgamento com a raiz na mão. Separado porque `proprio::raiz()` é o
/// checkout deste disco, e uma regra que só se prova onde ela é verdade não é
/// prova nenhuma. A comparação é a de `proprio::contida`, não uma refeita aqui:
/// dois vereditos sobre o mesmo caminho é como um estado divergente nasce.
pub(crate) fn podar_fonte(projeto: &mut Projeto, fonte: &Path) -> bool {
    let dentro = |caminho: &Path| crate::local::proprio::contida(fonte, caminho);
    let mut podado = false;
    if projeto.raiz.as_deref().is_some_and(dentro) {
        projeto.fechar();
        podado = true;
    }
    let antes = projeto.recentes.len();
    projeto.recentes.retain(|r| !dentro(&r.caminho));
    podado || projeto.recentes.len() != antes
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn o_estado_que_apontava_para_o_fonte_do_aplicativo_e_podado() {
        let fonte = Path::new(r"C:\Aether AI");
        let mut projeto = Projeto::default();
        projeto.abrir(fonte.to_path_buf());
        projeto.aba(fonte.join("src\\main.tsx"));
        projeto.abrir(PathBuf::from(r"C:\projetos\cliente"));
        // Reabrir o cliente deixou o fonte na lista de recentes.
        assert_eq!(projeto.recentes.len(), 2);

        assert!(podar_fonte(&mut projeto, fonte), "havia o que podar");
        assert_eq!(projeto.raiz.as_deref(), Some(Path::new(r"C:\projetos\cliente")));
        assert_eq!(projeto.recentes.len(), 1);
        assert_eq!(projeto.recentes[0].caminho, Path::new(r"C:\projetos\cliente"));
    }

    #[test]
    fn um_projeto_de_verdade_passa_inteiro_e_nao_e_regravado() {
        let mut projeto = Projeto::default();
        projeto.abrir(PathBuf::from(r"C:\projetos\cliente"));
        projeto.aba(PathBuf::from(r"C:\projetos\cliente\src\main.rs"));
        assert!(!podar_fonte(&mut projeto, Path::new(r"C:\Aether AI")));
        assert_eq!(projeto.raiz.as_deref(), Some(Path::new(r"C:\projetos\cliente")));
        assert_eq!(projeto.abertas.len(), 1);
        assert_eq!(projeto.recentes.len(), 1);
    }

    #[test]
    fn a_raiz_que_sai_leva_as_abas_junto() {
        // O dono estava no fonte: podar é fechar o projeto, e fechar o projeto é
        // ficar sem abas dele — uma aba do fonte viva numa IDE sem raiz seria a
        // janela mentindo sobre onde está.
        let fonte = Path::new(r"C:\Aether AI");
        let mut projeto = Projeto::default();
        projeto.abrir(fonte.to_path_buf());
        projeto.aba(fonte.join("src-tauri\\src\\lib.rs"));
        assert!(podar_fonte(&mut projeto, fonte));
        assert!(!projeto.aberto());
        assert!(projeto.abertas.is_empty());
        assert_eq!(projeto.ativa, None);
    }

    #[test]
    fn uma_pasta_que_parece_o_fonte_mas_nao_e_podada() {
        // `C:\Aether AI 2` começa com as mesmas letras e é outro projeto.
        let mut projeto = Projeto::default();
        projeto.abrir(PathBuf::from(r"C:\Aether AI 2"));
        assert!(!podar_fonte(&mut projeto, Path::new(r"C:\Aether AI")));
        assert!(projeto.aberto());
    }
}
