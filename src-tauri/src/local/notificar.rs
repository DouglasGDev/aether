//! A notificação do sistema: o aviso que sai da janela e aparece na máquina.
//!
//! Tudo o que o aplicativo anuncia hoje acontece dentro da própria janela — o fim
//! de um turno longo, a falha de um download, a rodada que a bancada fechou. Com
//! a janela atrás de outra coisa, nada disso chega. Este módulo é a única porta
//! para o toast do sistema: a ferramenta `notificar` e a agenda (`crate::agenda`)
//! escrevem pelo mesmo `enviar`, porque duas portas de aviso são duas políticas
//! que um dia divergem.
//!
//! O canal é um traço e não uma chamada direta, pelo mesmo motivo do `Coletor` de
//! `local/web.rs`: assim o teste lê o que saiu sem existir janela nenhuma, e o
//! aplicativo continua usando o toast de verdade — nada de aviso simulado no
//! lugar do real.
//!
//! O plugin oficial (`tauri-plugin-notification`) foi medido e descartado: ele
//! chama `TaskDialogIndirect`, que só existe no Common Controls **v6** — um
//! componente escolhido pelo manifesto embutido no executável. O `aether.exe` tem
//! esse manifesto; o binário de teste que o `cargo test --lib` gera não tem
//! recurso nenhum, e o Windows recusava a imagem com `0xc0000139` antes de rodar
//! um único teste. Falar com a central de notificações direto, pela API do próprio
//! sistema, tira o plugin, quatro subtrees de dependência e o runtime de janela
//! (`tao`/`wry`) do caminho de um aviso.

use super::vista::Vista;
use super::{Ferramenta, Saida, campo, objeto, obrigatorio};
use crate::idiomas::tr;
use crate::permissions::ToolEffect;
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

/// O nome pelo qual a ferramenta entra no catálogo e no despacho.
pub const FERRAMENTA: &str = "notificar";

/// O corpo que o toast comporta. Mais que isto o sistema corta por conta própria,
/// e a pessoa veria menos do que o cartão diz que foi enviado — o corte é nosso,
/// então ele pode ser medido e dito.
pub const LIMITE_CORPO: usize = 500;

/// Um aviso pronto para sair, com o corte já aplicado.
pub struct Aviso {
    pub titulo: String,
    pub corpo: String,
    /// Caracteres que ficaram de fora por causa de [`LIMITE_CORPO`]. Zero é o
    /// aviso inteiro.
    pub cortado: usize,
}

/// O por onde um aviso sai.
pub trait Canal {
    /// Devolve o motivo cru de quem escreveu no sistema, para a recusa citar a
    /// resposta real em vez de um «falhou» sem rosto.
    fn escrever(&self, titulo: &str, corpo: &str) -> std::result::Result<(), String>;
}

/// Quem avisa, para a central do Windows. É o identificador do aplicativo que o
/// instalador registra; sem ele o sistema não tem um nome para pôr no toast.
static IDENTIDADE: OnceLock<String> = OnceLock::new();

/// Chamado uma vez, na abertura, com o identificador do config. Uma segunda
/// chamada não troca de identidade — a primeira é a que o sistema anotou.
pub fn instalar(identificador: &str) {
    let _ = IDENTIDADE.set(identificador.to_string());
}

/// O canal real: o toast do sistema operacional.
struct Toast(&'static str);

/// Texto de aviso é dado de quem fala, não marcação. Sem escapar, um `<` viraria
/// elemento, o `LoadXml` recusaria o documento inteiro e nenhum aviso sairia — com
/// o motivo apontando para a central, não para o texto. Os caracteres de controle
/// que o XML não aceita em lugar nenhum saem do texto; tab, quebra e volta
/// continuam, porque o toast mostra as linhas que o modelo escreveu.
pub fn escapa(texto: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    for c in texto.chars() {
        match c {
            '&' => saida.push_str("&amp;"),
            '<' => saida.push_str("&lt;"),
            '>' => saida.push_str("&gt;"),
            '"' => saida.push_str("&quot;"),
            '\'' => saida.push_str("&apos;"),
            '\t' | '\n' | '\r' => saida.push(c),
            c if (c as u32) < 0x20 => {}
            c => saida.push(c),
        }
    }
    saida
}

/// O documento que a central de notificações lê: um toast genérico com os dois
/// textos que o aviso carrega.
pub fn xml_do_aviso(titulo: &str, corpo: &str) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escapa(titulo),
        escapa(corpo)
    )
}

#[cfg(windows)]
impl Canal for Toast {
    fn escrever(&self, titulo: &str, corpo: &str) -> std::result::Result<(), String> {
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
        use windows::core::HSTRING;

        let documento = XmlDocument::new().map_err(|erro| erro.to_string())?;
        documento
            .LoadXml(&HSTRING::from(xml_do_aviso(titulo, corpo)))
            .map_err(|erro| erro.to_string())?;
        let aviso =
            ToastNotification::CreateToastNotification(&documento).map_err(|e| e.to_string())?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(self.0))
            .map_err(|erro| erro.to_string())?
            .Show(&aviso)
            .map_err(|erro| erro.to_string())
    }
}

/// O aplicativo é do Windows: fora dele não há central de notificações para
/// escrever, e a recusa diz isto em vez de fingir que avisou.
#[cfg(not(windows))]
impl Canal for Toast {
    fn escrever(&self, _titulo: &str, _corpo: &str) -> std::result::Result<(), String> {
        Err("este sistema não tem a central de notificações do Windows".to_string())
    }
}

/// O canal de verdade, se houver identidade instalada para o sistema reconhecer.
fn canal() -> Result<Toast> {
    let Some(identidade) = IDENTIDADE.get() else {
        bail!("{}", tr("erros.notificacaoSemIdentidade", &[]));
    };
    Ok(Toast(identidade))
}

/// Recorta o corpo no teto e conta o que ficou de fora. Separado do envio porque
/// o corte é um fato sobre o texto, e este é o único jeito de prová-lo sem
/// escrever na tela da pessoa.
///
/// A rubrica acontece aqui, antes do corte, porque o toast é o único texto do
/// aplicativo que aparece por cima das outras janelas: quem usa o Aether durante
/// uma transmissão não manda a conversa para a câmera, mas um aviso com a chave de
/// API no corpo vai embora no quadro. Fazer a limpeza antes do corte também é o
/// que garante que o teto não fatia um segredo ao meio e deixava metade visível.
pub fn preparar(titulo: &str, corpo: &str) -> Aviso {
    let titulo = crate::ai::segredo::redigir(titulo);
    let corpo = crate::ai::segredo::redigir(corpo);
    let caracteres = corpo.chars().count();
    if caracteres <= LIMITE_CORPO {
        return Aviso { titulo, corpo, cortado: 0 };
    }
    Aviso {
        titulo,
        corpo: corpo.chars().take(LIMITE_CORPO).collect(),
        cortado: caracteres - LIMITE_CORPO,
    }
}

/// Manda o aviso pelo canal dito. É por aqui que a ferramenta e a agenda passam,
/// e é por aqui que o teste olha.
pub fn enviar_pelo(canal: &dyn Canal, aviso: &Aviso) -> Result<()> {
    canal.escrever(&aviso.titulo, &aviso.corpo).map_err(|motivo| {
        anyhow::anyhow!(tr("erros.notificacaoFalhou", &[("motivo", &motivo)]))
    })
}

/// O aviso vai ao sistema. Sem identidade instalada não há a quem atribuí-lo, e
/// isto não é sucesso silencioso: devolve a recusa.
pub fn enviar(aviso: &Aviso) -> Result<()> {
    enviar_pelo(&canal()?, aviso)
}

/// A ferramenta tem efeito `Mutating`, e não `ReadOnly`: ela não lê nada, põe uma
/// coisa na tela da pessoa. E não é `Rede`: o aviso nasce e morre na máquina, sem
/// texto saindo dela — os modos que liberam a máquina sem perguntar o aprovam, que
/// é justamente o caso do turno longo que termina sozinho.
pub fn ferramenta() -> Ferramenta {
    super::ferramenta(
        FERRAMENTA,
        "notificar",
        ToolEffect::Mutating,
        objeto(
            json!({
                "aviso": campo("string", "aviso"),
                "mensagem": campo("string", "mensagem"),
            }),
            &["aviso", "mensagem"],
        ),
    )
}

/// A porta com o canal injetado.
pub fn notificar_pelo(canal: &dyn Canal, args: &Map<String, Value>) -> Result<Saida> {
    let aviso = preparar(&obrigatorio(args, "aviso")?, &obrigatorio(args, "mensagem")?);
    enviar_pelo(canal, &aviso)?;
    let caracteres = aviso.corpo.chars().count();
    let mut texto = tr(
        "notifica.enviado",
        &[("titulo", &aviso.titulo), ("caracteres", &caracteres.to_string())],
    );
    if aviso.cortado > 0 {
        texto.push_str(tr("notifica.cortado", &[("n", &aviso.cortado.to_string())]).as_str());
    }
    Ok(Saida::nova(
        texto,
        Vista::Notificacao {
            titulo: aviso.titulo.clone(),
            corpo: aviso.corpo,
            cortado: aviso.cortado,
        },
    ))
}

/// A porta da ferramenta, no canal de verdade.
pub fn notificar(args: &Map<String, Value>) -> Result<Saida> {
    notificar_pelo(&canal()?, args)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::ai::segredo::MARCA;
    use std::sync::Mutex;

    /// Um canal que guarda o que recebeu. Não é o toast: é a prova de que o texto
    /// que a ferramenta montou é o texto que saiu, e nenhum aviso falso é escrito
    /// na tela de quem roda os testes.
    struct Poco(Mutex<Vec<(String, String)>>);

    impl Poco {
        fn novo() -> Self {
            Self(Mutex::new(Vec::new()))
        }
        fn vistos(&self) -> Vec<(String, String)> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Canal for Poco {
        fn escrever(&self, titulo: &str, corpo: &str) -> std::result::Result<(), String> {
            self.0.lock().unwrap().push((titulo.to_string(), corpo.to_string()));
            Ok(())
        }
    }

    /// Um canal que nunca aceitou nada, para a recusa ter motivo de verdade.
    struct Recusa(&'static str);

    impl Canal for Recusa {
        fn escrever(&self, _titulo: &str, _corpo: &str) -> std::result::Result<(), String> {
            Err(self.0.to_string())
        }
    }

    fn mapa(valor: Value) -> Map<String, Value> {
        valor.as_object().expect("objeto").clone()
    }

    #[test]
    fn a_ferramenta_escreve_no_canal_o_titulo_e_a_mensagem_do_pedido() {
        let pouco = Poco::novo();
        let saida = notificar_pelo(
            &pouco,
            &mapa(json!({ "aviso": "Backup acabou", "mensagem": "3 arquivos copiados." })),
        )
        .expect("avisou");
        assert_eq!(
            pouco.vistos(),
            vec![("Backup acabou".to_string(), "3 arquivos copiados.".to_string())]
        );
        let Vista::Notificacao { titulo, corpo, cortado } = &saida.vista else {
            panic!("o cartão errado: {:?}", saida.vista)
        };
        assert_eq!(titulo, "Backup acabou");
        assert_eq!(corpo, "3 arquivos copiados.");
        assert_eq!(*cortado, 0);
        assert!(saida.texto.contains("Backup acabou"), "{}", saida.texto);
    }

    /// O corpo longo é cortado por nós, no limite dito, e o cartão conta o que
    /// ficou de fora: um toast que a pessoa vê pela metade sem o cartão avisar é o
    /// número torto que a casa proíbe.
    #[test]
    fn o_corpo_passa_do_teto_e_o_cartao_confessa_o_corte() {
        let pouco = Poco::novo();
        let corpo = "a".repeat(LIMITE_CORPO + 120);
        let saida =
            notificar_pelo(&pouco, &mapa(json!({ "aviso": "Relatório", "mensagem": corpo })))
                .expect("avisou");
        let vistos = pouco.vistos();
        let [(_, enviado)] = vistos.as_slice() else {
            panic!("uma escrita só, e saíram {}", vistos.len())
        };
        assert_eq!(enviado.chars().count(), LIMITE_CORPO);
        let Vista::Notificacao { corpo, cortado, .. } = &saida.vista else { panic!() };
        assert_eq!(*cortado, 120);
        assert_eq!(corpo.chars().count(), LIMITE_CORPO);
        assert!(saida.texto.contains("120"), "{}", saida.texto);
    }

    #[test]
    fn o_corte_e_na_unidade_de_caracteres_e_nao_de_bytes() {
        // Acento: contado em bytes, o corte abriria uma letra no meio.
        let aviso = preparar("t", &"çã".repeat(300));
        assert_eq!(aviso.corpo.chars().count(), LIMITE_CORPO);
        assert!(aviso.corpo.chars().all(|c| c == 'ç' || c == 'ã'));
        assert_eq!(aviso.cortado, 600 - LIMITE_CORPO);
    }

    /// O toast é o único texto do aplicativo que aparece por cima das outras
    /// janelas — e portanto o único que uma transmissão pega sem que ninguém
    /// tenha decidido mostrar. O segredo sai rubricado antes de chegar ao corte,
    /// ao cartão e à central, e a contagem de caracteres é a da frase limpa.
    #[test]
    fn o_toast_nao_mostra_o_que_a_janela_esconde() {
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let aviso = preparar("Deploy", &format!("a chave é {chave} e terminou"));
        assert_eq!(aviso.corpo, format!("a chave é {MARCA} e terminou"), "{}", aviso.corpo);
        assert!(!aviso.corpo.contains(chave), "{}", aviso.corpo);
        assert_eq!(aviso.cortado, 0);

        let pouco = Poco::novo();
        notificar_pelo(
            &pouco,
            &mapa(json!({ "aviso": "Deploy", "mensagem": format!("terminei com {chave}") })),
        )
        .expect("avisou");
        let vistos = pouco.vistos();
        let [(_, enviado)] = vistos.as_slice() else {
            panic!("uma escrita só");
        };
        assert!(!enviado.contains(chave), "{enviado}");
    }

    /// Rubricar antes de cortar é o que impede o teto de partir uma chave ao meio:
    /// cortado primeiro, o miolo de uma `sk-` que cai em 500 vira um corpo mais
    /// curto que o piso da forma, escapa da rubrica e aparece inteiro no toast.
    #[test]
    fn a_rubrica_acontece_antes_do_corte() {
        const ANTES: usize = 480;
        const DEPOIS: usize = 200;
        let chave = "sk-proj-Ab3dEfGhIjKlMnOpQrStUvWxYz0123456789";
        let corpo = format!("{} {} {}", "x".repeat(ANTES), chave, "z".repeat(DEPOIS));
        let aviso = preparar("t", &corpo);
        assert!(!aviso.corpo.contains("sk-proj"), "{}", aviso.corpo);
        assert_eq!(&aviso.corpo[ANTES + 1..ANTES + 1 + MARCA.len()], MARCA);
        assert_eq!(aviso.corpo.chars().count(), LIMITE_CORPO);
        // O que se perdeu é medido sobre o texto rubricado, que é o texto que o
        // toast comportaria: a chave de 44 virou uma marca de 10 antes do corte.
        assert_eq!(
            aviso.cortado,
            ANTES + 1 + MARCA.chars().count() + 1 + DEPOIS - LIMITE_CORPO
        );
        assert!(aviso.corpo.ends_with(&"z".repeat(LIMITE_CORPO - ANTES - MARCA.len() - 2)));
    }

    /// O texto vem do modelo e vira XML. Escapado errado, o `<` de um trecho de
    /// código abriria um elemento, o `LoadXml` recusaria o documento e nenhum
    /// aviso sairia — com o motivo apontando para a central, não para o texto.
    #[test]
    fn o_texto_do_aviso_nao_vira_marca_do_toast() {
        let xml = xml_do_aviso("A <b> & \"d\" 'e'", "linha 1\nlinha 2\u{0}\u{7}");
        assert!(
            xml.contains("<text>A &lt;b&gt; &amp; &quot;d&quot; &apos;e&apos;</text>"),
            "{xml}"
        );
        assert!(xml.contains("linha 1\nlinha 2"), "{xml}");
        assert!(!xml.contains('\u{0}') && !xml.contains('\u{7}'), "{xml}");
        assert_eq!(xml.matches("<text>").count(), 2, "{xml}");
        assert!(xml.contains("template=\"ToastGeneric\""), "{xml}");
    }

    /// Falta o título ou a mensagem, a recusa nomeia o campo — a mesma porta das
    /// outras ferramentas, sem exceção para o aviso.
    #[test]
    fn falta_um_dos_dois_e_a_recusa_nomeia_o_campo() {
        let pouco = Poco::novo();
        for (chave, args) in [
            ("aviso", json!({ "mensagem": "sem título" })),
            ("mensagem", json!({ "aviso": "sem corpo" })),
        ] {
            let erro = notificar_pelo(&pouco, &mapa(args)).unwrap_err().to_string();
            assert_eq!(erro, tr("erros.argumentoFaltando", &[("nome", chave)]));
        }
        assert!(pouco.vistos().is_empty(), "recusou e escreveu mesmo assim");
    }

    /// O motivo do sistema chega na recusa. Um «não deu» sem rosto mandaria o
    /// modelo procurar outra porta.
    #[test]
    fn a_recusa_do_canal_devolve_o_motivo_que_o_sistema_deu() {
        let motivo = "a central recusou o documento";
        let erro = enviar_pelo(&Recusa(motivo), &preparar("x", "y")).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.notificacaoFalhou", &[("motivo", &motivo.to_string())]));
        assert!(erro.contains(motivo), "{erro}");
    }

    /// Sem identidade o sistema não sabe quem avisou: a ferramenta recusa em vez
    /// de fingir que avisou. Vale nos testes porque `instalar` só é chamado no
    /// `setup` do aplicativo.
    #[test]
    fn sem_identidade_instalada_o_aviso_recusa_e_nao_finge_sucesso() {
        let erro = enviar(&preparar("t", "c")).unwrap_err().to_string();
        assert_eq!(erro, tr("erros.notificacaoSemIdentidade", &[]));
        let erro = notificar(&mapa(json!({ "aviso": "t", "mensagem": "c" })))
            .unwrap_err()
            .to_string();
        assert_eq!(erro, tr("erros.notificacaoSemIdentidade", &[]));
    }

    /// Os rótulos que chegam ao modelo e à tela. Metade é montada em tempo de
    /// execução por `ferramenta()` e `campo()`, e cai fora da varredura de
    /// `idiomas.rs` — para estas o censo abaixo é o único censo.
    const CHAVES: &[&str] = &[
        "ferramentas.notificar.titulo",
        "ferramentas.notificar.descricao",
        "argumentos.aviso",
        "argumentos.avisoDescricao",
        "argumentos.mensagem",
        "argumentos.mensagemDescricao",
    ];

    #[test]
    fn toda_chave_do_aviso_tem_texto_em_todo_idioma() {
        for chave in CHAVES {
            assert!(crate::idiomas::tem_texto(chave), "{chave} apareceria na tela como chave");
        }
    }
}
