//! Os idiomas da aplicação, lidos da pasta `locales/` na raiz do projeto.
//!
//! O build embute cada JSON daquela pasta, então o núcleo e a interface leem
//! exatamente as mesmas chaves. Acrescentar um arquivo ali cria um idioma.

use crate::state::{trava_escrita, trava_leitura};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

include!(concat!(env!("OUT_DIR"), "/idiomas.rs"));

/// Idioma de referência: é contra ele que a paridade das chaves é conferida.
pub const REFERENCIA: &str = "pt-BR";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Idioma {
    pub id: String,
    pub nome: String,
}

struct Catalogo {
    nome: String,
    mensagens: HashMap<String, String>,
}

fn achatar(valor: &Value, prefixo: &str, saida: &mut HashMap<String, String>) {
    match valor {
        Value::Object(mapa) => {
            for (chave, filho) in mapa {
                let caminho = if prefixo.is_empty() {
                    chave.clone()
                } else {
                    format!("{prefixo}.{chave}")
                };
                achatar(filho, &caminho, saida);
            }
        }
        Value::String(texto) => {
            saida.insert(prefixo.to_string(), texto.clone());
        }
        _ => panic!("catálogo de idiomas só aceita texto e objetos, em {prefixo}"),
    }
}

fn catalogos() -> &'static HashMap<String, Catalogo> {
    static CATALOGOS: OnceLock<HashMap<String, Catalogo>> = OnceLock::new();
    CATALOGOS.get_or_init(|| {
        let mut todos = HashMap::new();
        for (id, json) in EMBUTIDOS {
            let valor: Value = serde_json::from_str(json)
                .unwrap_or_else(|e| panic!("locales/{id}.json não é JSON válido: {e}"));
            let mut mensagens = HashMap::new();
            achatar(&valor, "", &mut mensagens);
            let nome = mensagens
                .get("idioma.nome")
                .unwrap_or_else(|| panic!("locales/{id}.json não declara idioma.nome"))
                .clone();
            todos.insert(id.to_string(), Catalogo { nome, mensagens });
        }
        todos
    })
}

fn escolhido() -> &'static RwLock<String> {
    static ATUAL: OnceLock<RwLock<String>> = OnceLock::new();
    ATUAL.get_or_init(|| RwLock::new(REFERENCIA.to_string()))
}

pub fn disponiveis() -> Vec<Idioma> {
    let mut lista: Vec<Idioma> = catalogos()
        .iter()
        .map(|(id, catalogo)| Idioma { id: id.clone(), nome: catalogo.nome.clone() })
        .collect();
    lista.sort_by(|a, b| a.nome.cmp(&b.nome));
    lista
}

pub fn atual() -> String {
    trava_leitura(escolhido()).clone()
}

/// Devolve falso para um idioma que não existe, em vez de trocar por outro.
pub fn definir(id: &str) -> bool {
    if !catalogos().contains_key(id) {
        return false;
    }
    *trava_escrita(escolhido()) = id.to_string();
    true
}

fn interpolar(texto: &str, args: &[(&str, &str)]) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(abre) = resto.find('{') {
        saida.push_str(&resto[..abre]);
        let depois = &resto[abre + 1..];
        let Some(fecha) = depois.find('}') else {
            saida.push('{');
            resto = depois;
            continue;
        };
        let nome = &depois[..fecha];
        match args.iter().find(|(chave, _)| *chave == nome) {
            Some((_, valor)) => saida.push_str(valor),
            // Um argumento esquecido fica visível em vez de virar texto vazio.
            None => {
                saida.push('{');
                saida.push_str(nome);
                saida.push('}');
            }
        }
        resto = &depois[fecha + 1..];
    }
    saida.push_str(resto);
    saida
}

/// A chave tem texto em todo idioma publicado. Serve para as chaves montadas em
/// runtime (`bancada.caso.{id}`, `servidores.pronto.{id}.nome`), que o teste de
/// paridade não alcança: ele compara os arquivos entre si, e uma chave que falta
/// nos dois passa nele. Sem texto, a tela mostra o caminho da chave como palavra.
pub fn tem_texto(chave: &str) -> bool {
    catalogos().values().all(|c| c.mensagens.contains_key(chave))
}

/// A chave tem texto no idioma atual, com a referência por baixo. Chave ausente
/// cai na referência; ausente nas duas, a própria chave volta — um defeito
/// visível, nunca um texto inventado.
pub fn tr(chave: &str, args: &[(&str, &str)]) -> String {
    let todos = catalogos();
    let idioma = trava_leitura(escolhido()).clone();
    let texto = todos
        .get(&idioma)
        .and_then(|c| c.mensagens.get(chave))
        .or_else(|| todos.get(REFERENCIA).and_then(|c| c.mensagens.get(chave)));
    match texto {
        Some(texto) => interpolar(texto, args),
        None => chave.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_os_idiomas_tem_exatamente_as_mesmas_chaves() {
        let todos = catalogos();
        let referencia = &todos[REFERENCIA].mensagens;
        for (id, catalogo) in todos {
            let faltando: Vec<&String> =
                referencia.keys().filter(|k| !catalogo.mensagens.contains_key(*k)).collect();
            let sobrando: Vec<&String> =
                catalogo.mensagens.keys().filter(|k| !referencia.contains_key(*k)).collect();
            assert!(faltando.is_empty(), "{id} não traduz: {faltando:?}");
            assert!(sobrando.is_empty(), "{id} tem chave a mais: {sobrando:?}");
        }
    }

    #[test]
    fn nenhuma_mensagem_fica_vazia() {
        for (id, catalogo) in catalogos() {
            for (chave, texto) in &catalogo.mensagens {
                assert!(!texto.trim().is_empty(), "{id}:{chave} está vazia");
            }
        }
    }

    /// Os `{buraco}` dum texto, na ordem sortida — o leitor que a paridade de
    /// placeholders e a guarda de argumentos dividem.
    fn marcadores(texto: &str) -> Vec<String> {
        let mut achados = Vec::new();
        let mut resto = texto;
        while let Some(abre) = resto.find('{') {
            let depois = &resto[abre + 1..];
            let Some(fecha) = depois.find('}') else { break };
            achados.push(depois[..fecha].to_string());
            resto = &depois[fecha + 1..];
        }
        achados.sort();
        achados
    }

    #[test]
    fn os_placeholders_de_uma_chave_sao_os_mesmos_em_todo_idioma() {
        let todos = catalogos();
        let referencia = &todos[REFERENCIA].mensagens;
        for (id, catalogo) in todos {
            for (chave, texto) in &catalogo.mensagens {
                assert_eq!(
                    marcadores(texto),
                    marcadores(&referencia[chave]),
                    "{id}:{chave} usa placeholders diferentes"
                );
            }
        }
    }

    #[test]
    fn a_referencia_existe_e_esta_entre_os_disponiveis() {
        assert!(catalogos().contains_key(REFERENCIA));
        assert!(disponiveis().iter().any(|i| i.id == REFERENCIA));
    }

    #[test]
    fn cada_idioma_declara_o_proprio_nome_nativo() {
        for idioma in disponiveis() {
            assert!(!idioma.nome.trim().is_empty());
            assert_ne!(idioma.nome, idioma.id);
        }
    }

    #[test]
    fn interpolar_substitui_todas_as_ocorrencias() {
        assert_eq!(
            interpolar("{n} de {n} em {pasta}", &[("n", "3"), ("pasta", "C:/x")]),
            "3 de 3 em C:/x"
        );
    }

    #[test]
    fn argumento_esquecido_permanece_visivel() {
        assert_eq!(interpolar("olá {nome}", &[]), "olá {nome}");
    }

    #[test]
    fn chave_inexistente_devolve_a_propria_chave() {
        assert_eq!(tr("nao.existe.em.lugar.nenhum", &[]), "nao.existe.em.lugar.nenhum");
    }

    /// A guarda existe para a chave montada em runtime, que a paridade não vê.
    /// Ela só vale se recusar o que não tem texto: aqui está a prova disso.
    #[test]
    fn tem_texto_recusa_o_que_nao_foi_escrito_e_aceita_o_que_esta_la() {
        assert!(
            !tem_texto("bancada.caso.quem-nunca-foi-escrito"),
            "chave sem texto passou na guarda"
        );
        assert!(tem_texto("idioma.nome"), "idioma.nome não está nos catálogos");
    }

    /// A paridade compara um catálogo com o outro e por isso não enxerga a chave
    /// que falta nos dois: foi assim que `erros.motorEnvenenado` entrou no código
    /// sem texto em lugar nenhum. Esta guarda parte do outro lado — lê o que o
    /// próprio código pede e cobra que todo idioma publicado tenha a palavra.
    #[test]
    fn toda_chave_pedida_pelo_codigo_existe_em_todo_idioma() {
        // Chaves montadas em runtime têm `{}` no meio e caem fora da varredura;
        // cada família composta tem guarda própria no módulo que a forma
        // (`bancada::testes`, `mcp::instalador::testes`).
        const EXCECOES: &[&str] = &[
            // não tem texto de propósito: prova que a chave sem catálogo devolve
            // o próprio caminho em vez de inventar palavra
            "nao.existe.em.lugar.nenhum",
        ];

        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut faltando: Vec<String> = Vec::new();
        let mut pedidas = 0usize;
        for arquivo in arquivos_rs(&raiz) {
            let codigo = std::fs::read_to_string(&arquivo)
                .unwrap_or_else(|e| panic!("não li {}: {e}", arquivo.display()));
            for chave in chaves_pedidas(&codigo) {
                pedidas += 1;
                if EXCECOES.contains(&chave.as_str()) || tem_texto(&chave) {
                    continue;
                }
                faltando.push(format!("{} → {chave}", arquivo.display()));
            }
        }
        // Um varredor que não acha nada passa verde sobre o defeito que existe
        // para impedir: o piso está aqui, medido, não é uma impressão.
        assert!(
            pedidas > 200,
            "a varredura achou só {pedidas} chaves: o leitor de `tr(\"...\")` quebrou"
        );
        assert!(
            faltando.is_empty(),
            "chaves pedidas pelo código sem texto em algum idioma:\n{}",
            faltando.join("\n")
        );
    }

    /// Caminha a árvore de código-fonte do núcleo procurando os `.rs`.
    fn arquivos_rs(pasta: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut saida = Vec::new();
        let mut pendentes = vec![pasta.to_path_buf()];
        while let Some(atual) = pendentes.pop() {
            let Ok(entradas) = std::fs::read_dir(&atual) else {
                continue;
            };
            for entrada in entradas.flatten() {
                let caminho = entrada.path();
                if caminho.is_dir() {
                    pendentes.push(caminho);
                } else if caminho.extension().is_some_and(|e| e == "rs") {
                    saida.push(caminho);
                }
            }
        }
        saida.sort();
        saida
    }

    /// Os dois lados do mesmo contrato nunca se cruzavam: a paridade compara um
    /// catálogo com o outro, e o varredor vizinho cobra só que a chave exista. Um
    /// argumento cujo nome não é o buraco da mensagem cai no caso que
    /// `argumento_esquecido_permanece_visivel` acabou de provar — o texto volta cru
    /// para a tela, verde em tudo. Foi exatamente assim que a recusa de pasta de
    /// download nasceu: o catálogo pedia um nome e o código passava outro.
    ///
    /// A conferência é **por chamado**, não por chave: somar os argumentos de todos
    /// os chamados de uma chave deixava um bom chamado tapar o buraco esquecido nos
    /// vizinhos, e foi assim que `erros.falhaCriarPasta` mostrou `{detalhe}` cru na
    /// tela em dezesseis lugares enquanto oito outros preenchiam direito.
    ///
    /// Mutação: devolver só a união dos nomes por chave em
    /// [`todo_argumento_do_codigo_e_um_buraco_da_mensagem`] — os dezesseis buracos
    /// esquecidos voltam a passar verdes.
    #[test]
    fn todo_argumento_do_codigo_e_um_buraco_da_mensagem() {
        use std::collections::BTreeSet;
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut chaves: BTreeSet<String> = BTreeSet::new();
        let mut chamadas = 0usize;
        let mut defeitos: Vec<String> = Vec::new();
        let todos = catalogos();
        for arquivo in arquivos_rs(&raiz) {
            let codigo = std::fs::read_to_string(&arquivo)
                .unwrap_or_else(|e| panic!("não li {}: {e}", arquivo.display()));
            for (chave, nomes, linha) in argumentos_pedidos(&codigo) {
                chamadas += 1;
                chaves.insert(chave.clone());
                let Some(referencia) = todos[REFERENCIA].mensagens.get(&chave) else {
                    continue;
                };
                // `{` também abre texto literal: `erros.filtroNuloSemComparacao`
                // mostra um JSON de exemplo entre chaves, e aquilo não é buraco de
                // nada. A paridade entre idiomas continua olhando o texto cru.
                let buracos: Vec<String> = marcadores(referencia)
                    .into_iter()
                    .filter(|marcador| parece_chave(marcador) && !marcador.contains('.'))
                    .collect();
                let onde = format!("{}:{linha}", arquivo.display());
                for nome in &nomes {
                    if !buracos.iter().any(|buraco| buraco == nome) {
                        defeitos.push(format!(
                            "{onde} passa o argumento {nome:?}, que a mensagem não tem"
                        ));
                    }
                }
                for buraco in &buracos {
                    if !nomes.iter().any(|nome| nome == buraco) {
                        defeitos.push(format!(
                            "{onde}: {chave} pede o buraco {buraco:?} e este chamado não o enche"
                        ));
                    }
                }
            }
        }
        // O mesmo piso do varredor de chaves: um leitor que devolve lista vazia
        // passa verde sobre o defeito que existe para impedir.
        assert!(
            chamadas > 300,
            "a varredura achou só {chamadas} chamadas de `tr`: o leitor de args quebrou"
        );
        // O alcance dito em voz alta, pelo mesmo motivo do teste do cabeçalho: um
        // "ok" sem número na mão não diz se a varredura cruzou alguma coisa.
        eprintln!(
            "{chamadas} chamadas de `tr` em {} chaves conferidas buraco a buraco, chamado a chamado",
            chaves.len()
        );
        assert!(
            defeitos.is_empty(),
            "argumentos fora do buraco da mensagem:\n{}",
            defeitos.join("\n")
        );
    }

    /// As chaves pedidas por `tr("...")` num texto-fonte, inclusive quando o
    /// argumento quebra linha depois do parêntese.
    fn chaves_pedidas(codigo: &str) -> Vec<String> {
        let bytes = codigo.as_bytes();
        let mut achadas = Vec::new();
        let mut from = 0usize;
        while let Some(relativo) = codigo[from..].find("tr(") {
            let inicio = from + relativo;
            let anterior = if inicio == 0 { b' ' } else { bytes[inicio - 1] };
            from = inicio + 3;
            // `traduzir(`, `contra(`: só conta o nome exato da função.
            if anterior.is_ascii_alphanumeric() || anterior == b'_' {
                continue;
            }
            let mut abre = from;
            while abre < bytes.len() && matches!(bytes[abre], b' ' | b'\n' | b'\t') {
                abre += 1;
            }
            if abre >= bytes.len() || bytes[abre] != b'"' {
                continue;
            }
            let Some(resto) = codigo[abre + 1..].find('"') else {
                continue;
            };
            let chave = &codigo[abre + 1..abre + 1 + resto];
            from = abre + 1 + resto;
            // runtime não é literal: `tr(&format!("servidores.pronto.{id}.nome"))`
            if chave.contains('{') || chave.contains('}') || !parece_chave(chave) {
                continue;
            }
            achadas.push(chave.to_string());
        }
        achadas
    }

    /// As chamadas de tradução dum texto-fonte: a chave literal, os nomes que o
    /// código promete preencher e a linha onde o chamado começa — a linha é o que
    /// permite cobrar buraco a buraco sem somar os chamados da chave inteira.
    /// Chave montada em runtime tem `{}` no meio e cai fora, como no varredor
    /// vizinho. Uma chamada dentro de outra é lida de novo quando o passo seguinte
    /// a encontra, então a cobertura não depende do balanceamento.
    fn argumentos_pedidos(codigo: &str) -> Vec<(String, Vec<String>, usize)> {
        let mut achadas = Vec::new();
        let mut from = 0usize;
        while let Some(relativo) = codigo[from..].find("tr(") {
            let inicio = from + relativo;
            let anterior = codigo[..inicio].as_bytes().last().copied().unwrap_or(b' ');
            from = inicio + 3;
            // `traduzir(`, `contra(`: só conta o nome exato da função.
            if anterior.is_ascii_alphanumeric() || anterior == b'_' {
                continue;
            }
            let abre = inicio + 2;
            let Some(fecha) = parenteses_feitos(&codigo[abre..]) else {
                continue;
            };
            let chamada = &codigo[abre + 1..abre + fecha];
            let Some(chave) = chave_da_chamada(chamada) else {
                continue;
            };
            if chave.contains('{') || chave.contains('}') || !parece_chave(chave) {
                continue;
            }
            achadas.push((
                chave.to_string(),
                nomes_de_args(chamada),
                codigo[..inicio].lines().count(),
            ));
        }
        achadas
    }

    /// A posição do `)` que devolve o `(` em que `texto` começa ao nível zero,
    /// pulando o que vive dentro de literal — de string e de caractere, porque
    /// `'( '` é um caractere, não a abertura dum par. `None` quando a chamada não
    /// fecha: um texto que não fecha não prova nada sobre argumentos.
    fn parenteses_feitos(texto: &str) -> Option<usize> {
        let bytes = texto.as_bytes();
        if bytes.first() != Some(&b'(') {
            return None;
        }
        let mut profundidade = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => {
                    i += 1;
                    while i < bytes.len() {
                        let letra = bytes[i];
                        i += 1;
                        if letra == b'\\' {
                            i += 1;
                        } else if letra == b'"' {
                            break;
                        }
                    }
                }
                b'\'' => {
                    // `'a'` e `'\n'` fecham em três ou quatro bytes; o que não fecha
                    // é ciclo de vida (`'static`) e não consome nada.
                    if bytes.get(i + 2) == Some(&b'\'') {
                        i += 3;
                    } else if bytes.get(i + 1) == Some(&b'\\') && bytes.get(i + 3) == Some(&b'\'') {
                        i += 4;
                    } else {
                        i += 1;
                    }
                }
                b'(' => {
                    profundidade += 1;
                    i += 1;
                }
                b')' => {
                    profundidade -= 1;
                    if profundidade == 0 {
                        return Some(i);
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        None
    }

    /// A chave, quando a chamada abre com um literal entre aspas.
    fn chave_da_chamada(chamada: &str) -> Option<&str> {
        let literal = chamada.trim_start().strip_prefix('"')?;
        let fim = literal.find('"')?;
        Some(&literal[..fim])
    }

    /// Os nomes do `&[("nome", …)]`: todo literal que abre um par e é seguido de
    /// vírgula. O ponto é o que os distingue da chave, que ocupa a mesma posição.
    fn nomes_de_args(chamada: &str) -> Vec<String> {
        let mut nomes = Vec::new();
        let mut resto = chamada;
        while let Some(abre) = resto.find("(\"") {
            let depois = &resto[abre + 2..];
            let Some(fecha) = depois.find('"') else { break };
            let nome = &depois[..fecha];
            let cauda = &depois[fecha + 1..];
            let parece_nome = !nome.contains('.')
                && nome.chars().next().is_some_and(|i| i.is_ascii_alphabetic() || i == '_')
                && nome
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if parece_nome && cauda.trim_start().starts_with(',') {
                nomes.push(nome.to_string());
            }
            resto = cauda;
        }
        nomes
    }

    /// Chave de catálogo é um caminho de identificadores separados por ponto. O
    /// filtro importa porque o texto-fonte também carrega `tr("...")` dentro de
    /// comentário e de mensagem de teste, e um texto assim não pede nada.
    fn parece_chave(chave: &str) -> bool {
        chave.split('.').all(|pedaco| {
            let mut letras = pedaco.chars();
            match letras.next() {
                Some(inicial) if inicial.is_ascii_alphabetic() || inicial == '_' => {
                    pedaco.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                }
                _ => false,
            }
        })
    }

    #[test]
    fn idioma_desconhecido_e_recusado_sem_trocar_o_atual() {
        let antes = atual();
        assert!(!definir("xx-YY"));
        assert_eq!(atual(), antes);
    }

    /// Vermelho-primeiro (CONTRATO): o `expect` na trava do idioma derrubava a
    /// thread que chamasse `tr`, e ela é chamada até por comando síncrono da
    /// tela — um panic ali fecha o aplicativo inteiro no meio de um clique. O
    /// escolhido só muda por atribuição inteira, então atrás da trava envenenada
    /// está a língua de sempre, nunca um texto partido.
    #[test]
    fn o_idioma_envenenado_devolve_a_escolha_em_vez_de_panicar() {
        let antes = atual();
        let envenenador = std::thread::spawn(|| {
            let _guard = escolhido().write().expect("idioma envenenado");
            panic!("um panic segurando a trava do idioma");
        });
        let _ = envenenador.join();
        assert!(escolhido().is_poisoned(), "o teste não envenenou a trava do idioma");

        assert_eq!(atual(), antes, "a escolha se perdeu no envenenamento");
        assert!(!tr("idioma.nome", &[]).is_empty(), "traduzir panicou na trava envenenada");
    }
}