//! O que a interface desenha no lugar de um despejo técnico.
//!
//! Cada variante é derivada do resultado real da ferramenta: nada aqui é
//! estimado nem inventado. Uma ferramenta sem vista (um servidor MCP qualquer)
//! continua sendo mostrada como texto.

use serde::Serialize;

use crate::ai::memoria::{Fonte, Origem};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrada {
    pub nome: String,
    pub pasta: bool,
    pub bytes: u64,
    /// Milissegundos desde 1970; a interface formata na data do idioma escolhido.
    pub modificado: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Achado {
    pub caminho: String,
    pub nome: String,
    pub linha: usize,
    pub texto: String,
}

/// Um trecho que a memória devolve. Diferente de um achado de busca de texto
/// porque aqui o número que o coloca na lista é uma distância medida entre dois
/// vetores — mostrá-lo como se fosse uma correspondência literal seria um resultado
/// falso.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrechoMemoria {
    pub caminho: String,
    pub nome: String,
    pub linha: usize,
    pub texto: String,
    /// Proximidade do cosseno do trecho com a pergunta, entre 0 e 1.
    pub pontuacao: f64,
    /// O que trouxe o trecho: o vetor, a palavra escrita ou os dois. É a mesma
    /// origem que a tela de memória mostra, para o cartão da conversa não
    /// esconder como o trecho entrou.
    pub origem: Origem,
    /// De onde ele saiu: um arquivo das pastas concedidas ou uma conversa salva.
    /// As duas coisas não se citam do mesmo jeito — caminho e linha contra
    /// conversa e fala — e um cartão que não distingue está citando errado.
    pub fonte: Fonte,
    /// Instante da última fala da conversa, em milissegundos. `None` num arquivo:
    /// a data que importa ali é a do trecho, e o índice não a tem.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quando: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Troca {
    pub antes: String,
    pub depois: String,
    pub linha: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Par {
    pub rotulo: String,
    /// Texto já pronto, que também vai ao modelo.
    pub valor: String,
    /// Quando a linha é uma medida, o número cru vai junto: a interface formata
    /// com o separador decimal do idioma escolhido, em vez de receber um número
    /// formatado para outro idioma.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numero: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unidade: Option<String>,
}

/// Uma conexão como o cartão a mostra: sem senha, nem cifra — o que aqui está é
/// o que o dono já sabe que cadastrou.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConexaoCartao {
    pub nome: String,
    pub tipo: String,
    pub destino: String,
    pub fontes: usize,
    pub limite_linhas: u32,
    pub sql_livre: bool,
}

/// Uma tarefa da agenda como o cartão a mostra. A data vai crua, em
/// milissegundos: a tela formata no idioma escolhido, e `acao` é palavra de
/// máquina pela mesma razão — um cartão que embute texto traduzido congela a
/// língua do arquivo para toda as telas.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TarefaCartao {
    pub id: String,
    pub titulo: String,
    pub quando: u64,
    /// Minutos do passo; zero é uma vez só.
    pub repetir: u64,
    pub acao: String,
}

/// Um agente de fundo como a tela o vê. `estado` é palavra de máquina — "fila",
/// "correndo", "pausado", "interrompido", "concluido", "parado", "erro" — pela
/// mesma razão do `acao` da agenda: o rótulo legível sai do idioma, e um cartão
/// que embute texto traduzido congelaria a língua do arquivo para todas as telas.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgenteCartao {
    pub id: String,
    pub nome: String,
    pub objetivo: String,
    /// A conversa que criou o agente, e a quem o resultado volta. `None` é agente
    /// sem pai: nascido de um turno agendado ou da fila de tarefas.
    pub pai: Option<String>,
    /// A conversa própria do agente: é o arquivo dela que a tela abre para ver o
    /// trabalho turno a turno.
    pub conversa: String,
    pub estado: String,
    pub resultado: Option<String>,
    pub erro: Option<String>,
    pub voltas: u32,
    /// Ordens pendentes para as próximas voltas; zero é agente sem nada novo.
    pub ordens: usize,
}

/// Uma ação registrada como a tela a vê. `efeito`, `modo` e `veredicto` são palavra
/// de máquina — "somente-leitura", "destructivo", "padrao", "negada-card" — pela mesma
/// razão do `acao` da agenda: o rótulo legível sai do idioma na tela, e um cartão que
/// embutisse texto traduzido congelaria a língua do arquivo para todos os idiomas.
///
/// Não há corpo de argumento aqui, e é de propósito: o cartão traz o esqueleto
/// (chaves e valores curtos, com o segredo redigido) e o tamanho em bytes do que foi
/// enviado. Quem precisa do texto integral é o dono do arquivo, não a janela.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcaoCartao {
    /// A posição na corrente, que é a chave primária do histórico.
    pub seq: i64,
    /// Milissegundos desde a época, crus: a data sai do idioma na tela.
    pub ts: i64,
    pub conector: String,
    pub ferramenta: String,
    pub efeito: String,
    pub modo: String,
    pub veredicto: String,
    /// `None` é chamada manual, fora de turno de conversa.
    pub turno: Option<i64>,
    pub duracao_ms: i64,
    pub ok: bool,
    /// O esqueleto dos argumentos, sem segredo nenhum.
    pub alvo: String,
    /// As classes de segredo que houve nos argumentos — nunca o byte.
    pub segredos: Vec<String>,
    /// Bytes do argumento integral, medida honesta do que passou por ali.
    pub bytes: i64,
}

/// Uma fonte exposta e a política de cada ato nela. Os quatro flags são o que a
/// tela de configuração mostra e o que a chamada conferiu de fato.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FonteCartao {
    pub nome: String,
    pub ler: bool,
    pub inserir: bool,
    pub atualizar: bool,
    pub apagar: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColunaCartao {
    pub nome: String,
    pub tipo: String,
}

impl Par {
    pub fn texto(rotulo: impl Into<String>, valor: impl Into<String>) -> Self {
        Self { rotulo: rotulo.into(), valor: valor.into(), numero: None, unidade: None }
    }

    pub fn medida(rotulo: impl Into<String>, numero: f64, unidade: impl Into<String>) -> Self {
        let unidade = unidade.into();
        Self {
            rotulo: rotulo.into(),
            valor: format!("{numero:.1} {unidade}"),
            numero: Some(numero),
            unidade: Some(unidade),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Vista {
    Arquivo {
        caminho: String,
        nome: String,
        linhas: usize,
        bytes: u64,
        previa: String,
        linguagem: String,
        inicio: usize,
        truncado: bool,
    },
    Lista {
        caminho: String,
        entradas: Vec<Entrada>,
        total: usize,
        truncado: bool,
    },
    Busca {
        termo: String,
        caminho: String,
        achados: Vec<Achado>,
        total: usize,
        truncado: bool,
    },
    /// A memória recuperada. É variante própria, e não um reaproveitamento
    /// de `busca`, porque o critério é outro: a ordem sai de uma medida entre
    /// vetores e de uma lista de palavras, não do texto igual.
    Memoria {
        consulta: String,
        /// O modo que ordenou a lista, em palavra de máquina.
        modo: &'static str,
        achados: Vec<TrechoMemoria>,
        total: usize,
        truncado: bool,
    },
    /// A nota escrita na base de conhecimento e o que o índice aprendeu dela.
    /// Variante própria, e não um `escrita` com sobrenome: aqui o número que
    /// importa não é o do arquivo, é o das peças que entraram — e o arquivo é só
    /// o depósito de uma nota que tem id, título e decisão de ficar presa.
    Base {
        /// O nome do arquivo sem a extensão: a identidade da nota.
        id: String,
        /// O arquivo da nota, `id.md`, como ele está na pasta `base/`.
        arquivo: String,
        titulo: String,
        /// Bytes do arquivo, medidos pelo disco depois da escrita.
        bytes: u64,
        caracteres: usize,
        linhas: usize,
        /// Notas na pasta, contadas depois desta escrita.
        notas: usize,
        fixada: bool,
        /// `false` quando a chamada reescreveu uma nota que já estava lá.
        nova: bool,
        /// Peças que o índice aprendeu nesta sincronização — zero é o índice
        /// parado (varredura em curso, sem codificador, ou nada pendente).
        pecas: usize,
        /// Peças soltas de notas que saíram da pasta.
        removidas: usize,
        tokens: usize,
        ms: u64,
    },
    Escrita {
        caminho: String,
        nome: String,
        bytes: u64,
        linhas: usize,
        criado: bool,
    },
    Edicao {
        caminho: String,
        nome: String,
        trocas: Vec<Troca>,
        aplicadas: usize,
    },
    Pasta {
        caminho: String,
        nome: String,
    },
    Movido {
        origem: String,
        destino: String,
        nome: String,
    },
    Apagado {
        caminho: String,
        nome: String,
        pasta: bool,
    },
    Comando {
        comando: String,
        pasta: String,
        codigo: Option<i32>,
        saida: String,
        erro: String,
        duracao_ms: u64,
        estourou: bool,
        truncado: bool,
    },
    /// Um pedaço de um resultado que o laço guardou no depósito. O cartão diz o
    /// intervalo lido e quanto sobrou depois dele, porque um recorte mostrado sem
    /// essas duas números parece o corpo inteiro.
    Resultado {
        id: String,
        total: usize,
        desde: usize,
        ate: usize,
        sobrou: usize,
        texto: String,
    },
    Sistema {
        linhas: Vec<Par>,
    },
    /// O aviso que saiu para a central do sistema. Variante própria porque o
    /// cartão não descreve um texto lido: ele confirma que algo apareceu fora da
    /// janela, e diz quantos caracteres o teto do toast deixou de fora.
    Notificacao {
        titulo: String,
        corpo: String,
        cortado: usize,
    },
    /// As tarefas marcadas na agenda. Variante própria porque o que a tela precisa
    /// ordenar é um prazo, e um prazo mostrado como texto de lista não pode ser
    /// formatado na data do idioma.
    Agenda {
        itens: Vec<TarefaCartao>,
        /// Entradas do arquivo que não são tarefa nenhuma: o cartão diz que o
        /// corpo está torto em vez de fingir uma agenda vazia.
        ilegiveis: usize,
    },
    /// Os agentes de fundo. Variante própria porque o que a tela desenha é o
    /// ciclo de vida — estado, voltas, o resultado quando houver — e nenhum
    /// cartão de lista de arquivos conta essa história.
    Agentes {
        itens: Vec<AgenteCartao>,
    },
    /// O parecer de uma cabeça de fora, pedida pelo laço. Variante própria porque o
    /// cartão tem de dizer *quem* respondeu e quanto demorou: um texto sem dono na
    /// folha seria indistinguível de uma frase que o modelo escreveu sozinho — e é
    /// justamente a prova que a rota deve deixar atrás de si.
    Parecer {
        /// O par que respondeu, como a máquina o rótula (`opencode · provedor/modelo`).
        quem: String,
        /// O que a reserva devolveu, ou a causa de não ter devolvido nada.
        texto: String,
        /// Milissegundos da volta conferida, medida antes de o cartão nascer.
        ms: u64,
    },
    /// As conexões de banco cadastradas. Nada de segredo aqui: o cartão mostra o
    /// que o dono já sabe que cadastrou.
    BancoConexoes {
        itens: Vec<ConexaoCartao>,
    },
    /// As fontes que uma conexão expõe, com a política de cada uma.
    BancoFontes {
        conexao: String,
        itens: Vec<FonteCartao>,
    },
    /// As colunas de uma fonte, na ordem que o banco declara.
    BancoEsquema {
        conexao: String,
        fonte: String,
        colunas: Vec<ColunaCartao>,
    },
    /// As linhas de uma consulta. Cada linha segue a ordem de `colunas`, e
    /// `truncado` diz que o teto de linhas cortou antes do fim — leitura
    /// limitada, não incompleta por erro.
    BancoConsulta {
        conexao: String,
        fonte: String,
        colunas: Vec<String>,
        linhas: Vec<Vec<serde_json::Value>>,
        total: usize,
        truncado: bool,
        duracao_ms: u64,
    },
    /// O número de linhas que o banco reportou numa operação: contadas,
    /// inseridas, atualizadas, apagadas ou afetadas por um SQL livre. A fonte
    /// fica de fora quando a operação não tem uma (SQL que o modelo escreveu).
    BancoLinhas {
        conexao: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        fonte: Option<String>,
        operacao: String,
        linhas: u64,
        duracao_ms: u64,
    },
    /// A tela capturada e o que o reconhecedor óptico leu nela. Variante própria,
    /// e não um `sistema` com a imagem pendurada: o que a pessoa confere aqui é o
    /// par — a imagem que saiu da tela e o texto que saiu da imagem. O cartão
    /// mostra as duas, e `textoOcr` é o que o modelo recebeu, já truncado.
    Tela {
        largura: u32,
        altura: u32,
        /// O PNG da captura em base64, para a interface desenhar.
        imagem: String,
        texto_ocr: String,
        linhas_ocr: usize,
        duracao_ms: u64,
    },
    /// O histórico de ações que o assistente praticou. Variante própria porque o que a
    /// tela ordena é uma linha de auditoria — decisão, efeito, duração, tamanho — e
    /// nenhum cartão de arquivo conta isso. `corrente` é a palavra de máquina do estado
    /// da corrente no momento da consulta, para a tela pintar o selo sem uma segunda
    /// chamada; `falhas` são os acréscimos que o banco recusou, o único indício de que
    /// existe um buraco onde a corrente continua parecendo fechar.
    Acoes {
        itens: Vec<AcaoCartao>,
        /// Linhas na tabela toda, não só as mostradas: o recorte pode caber e o
        /// histórico não.
        total: i64,
        corrente: String,
        falhas: u64,
    },
    /// A conferência da corrente, sem as linhas. É a resposta de `acoes_verificar` e o
    /// que o selo da tela lê.
    Corrente {
        estado: String,
        linhas: i64,
        /// Linhas que a poda retirou do começo do histórico.
        podadas: i64,
        /// A linha onde o defeito apareceu; `None` quando não há defeito.
        seq: Option<i64>,
        /// "elo" (a linha não nasce da anterior) ou "conteudo" (ela não bate consigo
        /// mesma). Os dois são buracos diferentes e pedem frases diferentes.
        motivo: Option<String>,
        falhas: u64,
        /// O arquivo posto de lado, quando um banco ilegível foi isolado para este
        /// abrir limpo.
        quarentena: Option<String>,
    },
}

impl Vista {
    pub fn para_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("vista é sempre serializável")
    }

    /// A carta declara que o processo não chegou a fim. É a mesma regra de
    /// `comando_sem_fim`, dita sobre o tipo antes de serializar — porque o registro de
    /// ações decide isto com a carta na mão, e pedir um `para_json` só para ler um campo
    /// copiaria a saída inteira do comando à toa. Os dois lados são amarrados por teste.
    pub fn sem_fim(&self) -> bool {
        matches!(self, Vista::Comando { codigo: None, .. })
    }
}

/// Extensão do arquivo, para o cartão mostrar de que tipo de código se trata.
pub fn linguagem(caminho: &std::path::Path) -> String {
    caminho
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn nome(caminho: &std::path::Path) -> String {
    caminho
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| caminho.display().to_string())
}

/// A carta de um comando que não chegou a fim. A régua é o **código de saída**, não o
/// `estourou`: os dois caminhos que dão `codigo: null` ainda como resultado são o prazo e
/// um `try_wait` ruim — o cancelamento sai por `Err` e nem chega a ter carta. Uma
/// ferramenta sem vista, uma vista de outra espécie, ou um JSON onde o campo não existe
/// não declaram nada: `false`. O portão do `type` é o que segura isso: o JSON vem do
/// `structured_content` clonado em `commands.rs:2567`, que é de **qualquer** servidor MCP
/// de fora, e um campo `codigo` de terceiro não tem o direito de contar como comando. A
/// mesma regra mora em `Vista::sem_fim`, que a lê do tipo antes de serializar; os dois
/// lados são amarrados por teste.
///
/// A pergunta é «a chamada terminou?», não «o trabalho deu certo». Um código diferente de
/// zero é **resultado** — é o que `terminal.rs:358` decide ao devolver `Ok`, e contar
/// `grep` sem correspondência como parede fecharia a escada no meio de um turno saudável
/// de busca. Essa porta é decisão do dono, não remendo; está em `ROTA.md` §14.8.
pub fn comando_sem_fim(vista: Option<&serde_json::Value>) -> bool {
    vista.is_some_and(|carta| {
        carta.get("type").and_then(serde_json::Value::as_str) == Some("comando")
            && carta.get("codigo").is_some_and(serde_json::Value::is_null)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vista_chega_na_interface_com_os_campos_em_camel_case() {
        let vista = Vista::Comando {
            comando: "git status".into(),
            pasta: "C:/projeto".into(),
            codigo: Some(0),
            saida: "nada a fazer".into(),
            erro: String::new(),
            duracao_ms: 42,
            estourou: false,
            truncado: false,
        };
        let json = vista.para_json();
        assert_eq!(json["type"], "comando");
        assert_eq!(json["duracaoMs"], 42);
        assert_eq!(json["codigo"], 0);
        assert!(json.get("duracao_ms").is_none());
    }

    /// A régua que a escada de falhas lê. O caso que a criou é o do meio: um prazo que
    /// derruba o processo devolve `codigo: null`, e a ferramenta continua tendo
    /// respondido — só a carta sabe que aquilo não terminou.
    #[test]
    fn a_carta_de_comando_diz_quando_o_processo_nao_chegou_a_fim() {
        let carta = |codigo: Option<i32>, estourou: bool| {
            Vista::Comando {
                comando: "npm run build".into(),
                pasta: "C:/projeto".into(),
                codigo,
                saida: String::new(),
                erro: String::new(),
                duracao_ms: 30_000,
                estourou,
                truncado: false,
            }
            .para_json()
        };
        assert!(
            comando_sem_fim(Some(&carta(None, true))),
            "prazo estourado sem código não é um comando que rodou"
        );
        assert!(
            comando_sem_fim(Some(&carta(None, false))),
            "um `try_wait` ruim também deixa a carta sem código"
        );
        // Os dois abaixo são a fronteira, e ela é deliberada: código diferente de zero é
        // resultado lido pelo modelo, não parede. `grep` sem correspondência sai com `1`.
        assert!(!comando_sem_fim(Some(&carta(Some(0), false))));
        assert!(
            !comando_sem_fim(Some(&carta(Some(1), false))),
            "código não-nulo não é «não terminou»: a escada não conta isto"
        );
    }

    #[test]
    fn uma_carta_que_nao_e_de_comando_nao_declara_nada() {
        // Sem vista (um servidor MCP qualquer), vista de outra espécie, e — o caso que
        // importa — uma carta de comando **sem o campo**: ausência não é declaração de
        // null, e inventar falha aqui derrubaria um turno que foi bem.
        assert!(!comando_sem_fim(None));
        let apagado = Vista::Apagado {
            caminho: "C:/projeto/x.txt".into(),
            nome: "x.txt".into(),
            pasta: false,
        }
        .para_json();
        assert!(!comando_sem_fim(Some(&apagado)));
        let sem_campo = serde_json::json!({ "type": "comando", "estourou": true });
        assert!(!comando_sem_fim(Some(&sem_campo)));
        // O nome da chave é o serializado, não o do campo Rust.
        let em_snake = serde_json::json!({ "type": "comando", "codigo_de_saida": null });
        assert!(!comando_sem_fim(Some(&em_snake)));
        // Aqui mora o motivo de o portão do `type` não ser decoração. O JSON que chega em
        // `session.rs:1770` não é só o nosso `para_json`: é o `structured_content`
        // clonado de `commands.rs:2567`, ou seja, de qualquer servidor MCP de fora. Uma
        // ferramenta de terceiro com um campo `codigo` que significa outra coisa — código
        // de país, código de status de voo — não tem o direito de contar como comando que
        // o prazo derrubou. Somente a carta que se declara `comando` declara fim.
        let estrangeira = serde_json::json!({ "codigo": null });
        assert!(
            !comando_sem_fim(Some(&estrangeira)),
            "carta de fora sem tipo declarou um comando incompleto"
        );
        let outro_tipo = serde_json::json!({ "type": "consulta", "codigo": null });
        assert!(
            !comando_sem_fim(Some(&outro_tipo)),
            "carta de outro tipo declarou um comando incompleto"
        );
        // E a mesma chave, com o tipo certo, continua valendo — o portão não engoliu a
        // regra que deveria deixar passar.
        assert!(comando_sem_fim(Some(&serde_json::json!(
            { "type": "comando", "codigo": null }
        ))));
    }

    /// As duas leituras da mesma regra — o tipo antes de serializar, e o JSON depois —
    /// não podem discordar: uma alimenta a folha de ações, a outra alimenta a escada do
    /// turno. Um dia elas descreveriam o mesmo comando de dois jeitos.
    #[test]
    fn a_regra_do_tipo_e_a_do_json_dizem_o_mesmo() {
        for codigo in [None, Some(0), Some(1), Some(127), Some(-1)] {
            for estourou in [false, true] {
                let vista = Vista::Comando {
                    comando: "cargo test".into(),
                    pasta: "C:/a".into(),
                    codigo,
                    saida: "s".into(),
                    erro: "e".into(),
                    duracao_ms: 7,
                    estourou,
                    truncado: true,
                };
                assert_eq!(
                    vista.sem_fim(),
                    comando_sem_fim(Some(&vista.para_json())),
                    "codigo={codigo:?} estourou={estourou}"
                );
            }
        }
        // E a vista que não é de comando não declara nada pelos dois caminhos.
        let apagado = Vista::Apagado {
            caminho: "C:/x".into(),
            nome: "x".into(),
            pasta: false,
        };
        assert!(!apagado.sem_fim());
        assert!(!comando_sem_fim(Some(&apagado.para_json())));
    }

    /// A régua do "não chegou a fim" mora em três lugares — o pré-serializado
    /// `Vista::sem_fim`, o JSON do turno `comando_sem_fim`, e a frente — e a
    /// frente já teve duas contas próprias que discordavam na tela: o chip da
    /// lista lia `tool.ok`, que quer dizer "devolveu sem Err", e pintava verde o
    /// comando que o prazo derrubou enquanto o cartão de dentro mostrava a cruz.
    ///
    /// É guarda de fonte, não de comportamento: nenhum teste desta suíte abre o
    /// WebView, e a alternativa a ela é deixar cada tela refazer a conta — que é
    /// exatamente como as duas se separaram da primeira vez.
    #[test]
    fn a_frente_tem_uma_regua_so_para_o_comando_que_parou() {
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let carta = std::fs::read_to_string(raiz.join("src/components/ToolCard.tsx"))
            .expect("li src/components/ToolCard.tsx");
        let lista = std::fs::read_to_string(raiz.join("src/components/Conversation.tsx"))
            .expect("li src/components/Conversation.tsx");
        assert!(
            carta.len() > 5_000 && lista.len() > 5_000,
            "os dois cartões têm mais de 5 000 bytes: {} / {}",
            carta.len(),
            lista.len()
        );

        // A função única, com as três peças da régua do núcleo.
        let abre = carta
            .find("export function cartaSemFim")
            .expect("sumiu o `cartaSemFim` do ToolCard");
        let corpo = &carta[abre..abre + carta[abre..].find("\n}\n").expect("o fim da função") + 3];
        for agulha in ["type === \"comando\"", "codigo === null", "estourou"] {
            assert!(corpo.contains(agulha), "a régua da frente perdeu {agulha}: {corpo}");
        }

        // O cartão passa a consultar a própria função, em vez de contar de novo.
        assert!(
            carta.contains("!cartaSemFim(vista) && vista.codigo === 0"),
            "o cartão voltou a calcular o `ok` por conta"
        );

        // A lista consulta, importa, e não escolhe o estado só pelo `tool.ok`.
        assert!(lista.contains("const parado = cartaSemFim(tool.vista)"), "a lista não pergunta ao cartão se o comando parou");
        assert!(
            lista.contains("from \"./ToolCard\"") && lista.contains("cartaSemFim"),
            "a lista parou de importar a régua"
        );
        assert!(
            lista.contains("tool.ok && !parado"),
            "o chip da lista voltou a acreditar no `tool.ok` cru"
        );

        // Uma segunda conta da mesma régua é o defeito original de volta.
        let fora = lista.matches("codigo === null").count() + lista.matches(".estourou").count();
        assert_eq!(fora, 0, "a lista refez a régua do cartão em vez de chamar `cartaSemFim`");
    }

    #[test]
    fn cada_variante_tem_um_rotulo_de_uma_palavra_so() {
        let vistas = [
            Vista::Pasta { caminho: "a".into(), nome: "a".into() },
            Vista::Movido { origem: "a".into(), destino: "b".into(), nome: "a".into() },
            Vista::Apagado { caminho: "a".into(), nome: "a".into(), pasta: false },
            Vista::Sistema { linhas: vec![Par::texto("r", "v")] },
        ];
        for vista in vistas {
            let rotulo = vista.para_json()["type"].as_str().expect("rótulo textual").to_string();
            assert!(!rotulo.is_empty());
            assert!(!rotulo.contains(char::is_whitespace), "{rotulo}");
        }
    }

    #[test]
    fn a_extensao_vira_linguagem_em_minusculas() {
        assert_eq!(linguagem(std::path::Path::new("C:/x/Main.RS")), "rs");
        assert_eq!(linguagem(std::path::Path::new("C:/x/Makefile")), "");
    }

    #[test]
    fn uma_medida_manda_o_numero_cru_para_a_interface_formatar() {
        let vista = Vista::Sistema { linhas: vec![Par::medida("Memória", 31.94, "GiB")] };
        let json = vista.para_json();
        let linha = &json["linhas"][0];
        assert_eq!(linha["numero"], 31.94);
        assert_eq!(linha["unidade"], "GiB");
        assert_eq!(linha["valor"], "31.9 GiB");
    }

    #[test]
    fn um_texto_comum_nao_carrega_numero() {
        let json = Vista::Sistema { linhas: vec![Par::texto("Núcleos", "16")] }.para_json();
        assert!(json["linhas"][0].get("numero").is_none());
        assert_eq!(json["linhas"][0]["valor"], "16");
    }

    #[test]
    fn a_consulta_do_banco_chega_com_a_duracao_em_camel_case() {
        let vista = Vista::BancoConsulta {
            conexao: "Estoque".into(),
            fonte: "clientes".into(),
            colunas: vec!["id".into(), "nome".into()],
            linhas: vec![vec![serde_json::json!(1), serde_json::json!("Ana")]],
            total: 1,
            truncado: false,
            duracao_ms: 12,
        };
        let json = vista.para_json();
        assert_eq!(json["type"], "bancoConsulta");
        assert_eq!(json["duracaoMs"], 12);
        assert_eq!(json["linhas"][0][1], "Ana");
        assert!(json.get("duracao_ms").is_none());
    }

    #[test]
    fn a_tarefa_da_agenda_chega_com_o_prazo_cru_para_a_tela_formatar() {
        let vista = Vista::Agenda {
            itens: vec![TarefaCartao {
                id: "t1".into(),
                titulo: "Revisar a nota".into(),
                quando: 1_700_000_000_000,
                repetir: 90,
                acao: "executar".into(),
            }],
            ilegiveis: 2,
        };
        let json = vista.para_json();
        assert_eq!(json["type"], "agenda");
        assert_eq!(json["itens"][0]["quando"], 1_700_000_000_000u64);
        assert_eq!(json["itens"][0]["acao"], "executar");
        assert_eq!(json["ilegiveis"], 2);
    }

    #[test]
    fn as_linhas_do_banco_guardam_a_fonte_so_quando_ha_uma() {
        let com_fonte = Vista::BancoLinhas {
            conexao: "Estoque".into(),
            fonte: Some("clientes".into()),
            operacao: "inserir".into(),
            linhas: 1,
            duracao_ms: 3,
        };
        assert_eq!(com_fonte.para_json()["fonte"], "clientes");

        let sem_fonte = Vista::BancoLinhas {
            conexao: "Estoque".into(),
            fonte: None,
            operacao: "sql".into(),
            linhas: 0,
            duracao_ms: 3,
        };
        assert!(sem_fonte.para_json().get("fonte").is_none());
    }
}