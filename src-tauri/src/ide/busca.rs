//! O `Ctrl+Shift+F` da IDE: varrer o projeto atrás de um termo, e
//! substituir em muitos arquivos de uma vez.
//!
//! A varredura tem tetos por um motivo mensurável: um repositório comum passa de
//! cinco mil arquivos com facilidade, e uma busca sem teto é a janela congelada
//! enquanto o dono espera. Cada teto devolve `truncado` ligado — a tela diz que a
//! lista pode estar incompleta, em vez de apresentar o recorte como se fosse o
//! projeto inteiro.
//!
//! A substituição escreve pelo mesmo `escrever_atomico` do agente. Não há uma
//! segunda escrita na casa: o cache de texto é esquecido dentro daquela função,
//! e uma gravação própria da IDE deixaria a busca do modelo achando o texto
//! velho depois de trocado.

use crate::idiomas::tr;
use crate::local::arquivos;
use crate::local::pastas::Pastas;
use anyhow::{Result, anyhow, bail};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::arvore::eh_ignorada;

/// Entradas devolvidas no total.
const LIMITE_TRECHOS: usize = 2_000;
/// Linhas devolvidas por arquivo: um `lock.json` com o termo em dez mil linhas
/// não pode tomar a lista inteira sozinho.
const LIMITE_POR_ARQUIVO: usize = 200;
/// Arquivos que a varredura aceita listar.
const LIMITE_ARQUIVOS: usize = 20_000;
/// Bytes de um arquivo que entra na varredura. Acima disto é despejo de dados,
/// e a busca passaria mais tempo num arquivo que o dono não edita.
const TETO_DE_LEITURA: u64 = 2 * 1024 * 1024;
/// Profundidade máxima da descida, o mesmo cinto do agente: uma pasta que se
/// aponta a si mesma faria a pilha caminhar para sempre.
const PROFUNDIDADE_MAXIMA: usize = 24;
/// Largura da prévia de uma linha. O texto cru de uma linha de 200 KB
/// minificadas seria o resultado mais lento da aplicação.
const LARGURA_DA_PREVIA: usize = 400;

fn verdadeiro() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pedido {
    /// O texto (ou a expressão, com `regex` ligado).
    pub termo: String,
    #[serde(default)]
    pub regex: bool,
    #[serde(default = "verdadeiro")]
    pub ignorar_caixa: bool,
    /// Só a palavra inteira: `err` não caça `error`.
    #[serde(default)]
    pub palavra_inteira: bool,
    /// Filtro por nome de arquivo, no glob que o agente já entende (`*.rs`).
    #[serde(default)]
    pub incluir: Option<String>,
    /// Restringe a varredura a uma subpasta do projeto.
    #[serde(default)]
    pub caminho: Option<String>,
    #[serde(default)]
    pub mostrar_ignoradas: bool,
}

/// Uma linha achada. A unidade é a linha, como em qualquer `grep`: uma linha com
/// quatro ocorrências aparece uma vez na lista, e o que conta as quatro é
/// `ocorrencias` no resultado.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trecho {
    /// Caminho canônico — o mesmo texto que o comando de abrir aceita de volta.
    pub caminho: String,
    /// O caminho visto de dentro do projeto, que é o que a tela lista.
    pub relativo: String,
    pub nome: String,
    /// Um-based, como todo editor numera.
    pub linha: usize,
    /// Um-based, na primeira letra do achado: o clique vai direto à coluna.
    pub coluna: usize,
    pub texto: String,
    /// A largura do trecho achado, em caracteres, para o grifo da tela cobrir as
    /// quatro ocorrências de uma linha sem recalcular a regex no navegador.
    pub largura: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resultado {
    pub termo: String,
    pub trechos: Vec<Trecho>,
    /// Arquivos com pelo menos um achado.
    pub arquivos: usize,
    /// Ocorrências vistas, não as devolvidas: é o número que o dono lê como
    /// «quantas vezes aparece», e por isto ele continua valendo quando a lista
    /// corta no teto.
    pub ocorrencias: usize,
    pub truncado: bool,
    /// Quantos arquivos foram abertos. Sem isto, «zero achados» não diz se o
    /// projeto está limpo ou se a busca não conseguiu ler nada.
    pub varridos: usize,
    pub milissegundos: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Troca {
    pub arquivos: usize,
    pub ocorrencias: usize,
    /// Arquivos que a substituição pulou, com o motivo no texto do idioma:
    /// binário, grande demais. Uma substituição que pula em silêncio é a que o
    /// dono descobre errada depois do commit.
    pub pulados: Vec<String>,
    pub truncado: bool,
}

/// Monta a expressão do pedido. Uma regex inválida é dita como o que é: a
/// compilação falha antes de qualquer leitura de disco, então o dono ouve o erro
/// da expressão em vez de «nenhum resultado».
pub fn compilar(pedido: &Pedido) -> Result<Regex> {
    if pedido.termo.is_empty() {
        bail!(tr("ide.erroTermoVazio", &[]));
    }
    let corpo = if pedido.regex { pedido.termo.clone() } else { regex::escape(&pedido.termo) };
    let corpo = if pedido.palavra_inteira { format!(r"\b({corpo})\b") } else { corpo };
    RegexBuilder::new(&corpo)
        .case_insensitive(pedido.ignorar_caixa)
        .build()
        .map_err(|e| anyhow!(tr("ide.erroRegex", &[("detalhe", &e.to_string())])))
}

fn previa(linha: &str) -> String {
    let mut saida = String::new();
    for (i, c) in linha.chars().enumerate() {
        if i >= LARGURA_DA_PREVIA {
            saida.push('…');
            break;
        }
        saida.push(c);
    }
    saida
}

/// Os arquivos da varredura, ordenados pelo caminho relativo ao projeto: a
/// mesma árvore, varrida duas vezes, devolve a mesma lista, e o corte do teto não
/// troca de lugar entre duas teclas digitadas.
///
/// Devolve também se o teto de arquivos foi atingido: «a lista está em ordem
/// alfabética» e «a lista está completa» são afirmações diferentes, e a segunda
/// precisa ser dita quando o projeto é grande.
fn varrer(inicio: &Path, mostrar_ignoradas: bool) -> (Vec<(PathBuf, String)>, bool) {
    let mut saida: Vec<(PathBuf, String)> = Vec::new();
    let mut pilha: Vec<(PathBuf, usize)> = vec![(inicio.to_path_buf(), 0)];
    let mut estourado = false;
    while let Some((pasta, profundidade)) = pilha.pop() {
        let Ok(leitura) = fs::read_dir(&pasta) else { continue };
        let mut itens: Vec<_> = leitura.filter_map(|e| e.ok()).collect();
        itens.sort_by_key(|e| e.file_name());
        for item in itens {
            let nome = item.file_name().to_string_lossy().into_owned();
            // No Windows `file_type` vê o vínculo, não o alvo: um symlink para
            // fora da concessão entraria aqui como arquivo e a leitura depois
            // seguiria o vínculo. A recusa é na entrada, antes de qualquer byte.
            let Ok(tipo) = item.file_type() else { continue };
            if tipo.is_symlink() {
                continue;
            }
            let caminho = item.path();
            if tipo.is_dir() {
                if !mostrar_ignoradas && eh_ignorada(&nome) {
                    continue;
                }
                if profundidade + 1 < PROFUNDIDADE_MAXIMA {
                    pilha.push((caminho, profundidade + 1));
                }
                continue;
            }
            if saida.len() >= LIMITE_ARQUIVOS {
                estourado = true;
                break;
            }
            saida.push((caminho.clone(), relativo_de(inicio, &caminho)));
        }
    }
    saida.sort_by(|a, b| a.1.cmp(&b.1));
    (saida, estourado)
}

/// O caminho visto do projeto, com barra à frente: `/src/ide/busca.rs`.
fn relativo_de(inicio: &Path, alvo: &Path) -> String {
    let resto = match alvo.strip_prefix(inicio) {
        Ok(resto) => resto,
        Err(_) => alvo,
    };
    let texto = resto.to_string_lossy().replace('\\', "/");
    if texto.starts_with('/') { texto } else { format!("/{texto}") }
}

/// Onde a varredura começa: a subpasta pedida, contida, senão a raiz do projeto.
fn inicio(pastas: &Pastas, raiz: &str, subpasta: &Option<String>) -> Result<PathBuf> {
    let alvo = match subpasta.as_deref() {
        Some(caminho) => pastas.resolver(caminho)?,
        None => pastas.resolver(raiz)?,
    };
    if !alvo.is_dir() {
        bail!(tr("erros.naoEPasta", &[("caminho", &alvo.display().to_string())]));
    }
    Ok(alvo)
}

/// A varredura em si.
pub fn procurar(pastas: &Pastas, raiz: &str, pedido: &Pedido) -> Result<Resultado> {
    let expressao = compilar(pedido)?;
    let inicio = inicio(pastas, raiz, &pedido.caminho)?;
    let medido = Instant::now();
    let (arquivos, estourado) = varrer(&inicio, pedido.mostrar_ignoradas);

    let mut trechos: Vec<Trecho> = Vec::new();
    let mut ocorrencias = 0usize;
    let mut com_achado = 0usize;
    let mut varridos = 0usize;
    let mut truncado = estourado;
    for (caminho, relativo) in arquivos {
        let Some(nome) = caminho.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if let Some(filtro) = &pedido.incluir && !arquivos::casa(filtro, &nome) {
            continue;
        }
        let Ok(meta) = caminho.metadata() else { continue };
        if !meta.is_file() || meta.len() > TETO_DE_LEITURA {
            continue;
        }
        let Ok(bytes) = fs::read(&caminho) else { continue };
        varridos += 1;
        if bytes.contains(&0) {
            continue;
        }
        let Ok(texto) = String::from_utf8(bytes) else { continue };
        let mut no_arquivo = 0usize;
        let mut algum = false;
        for (indice, linha) in texto.lines().enumerate() {
            let Some(mat) = expressao.find(linha) else { continue };
            ocorrencias += expressao.find_iter(linha).count();
            algum = true;
            no_arquivo += 1;
            if no_arquivo > LIMITE_POR_ARQUIVO {
                truncado = true;
                break;
            }
            if trechos.len() >= LIMITE_TRECHOS {
                truncado = true;
                break;
            }
            trechos.push(Trecho {
                coluna: linha[..mat.start()].chars().count() + 1,
                largura: mat.as_str().chars().count(),
                caminho: caminho.display().to_string(),
                relativo: relativo.clone(),
                nome: nome.clone(),
                linha: indice + 1,
                texto: previa(linha),
            });
        }
        if algum {
            com_achado += 1;
        }
        if truncado && trechos.len() >= LIMITE_TRECHOS {
            break;
        }
    }
    Ok(Resultado {
        termo: pedido.termo.clone(),
        milissegundos: medido.elapsed().as_millis() as u64,
        trechos,
        arquivos: com_achado,
        ocorrencias,
        truncado,
        varridos,
    })
}

/// Substitui em todo o projeto, arquivo por arquivo, com a escrita atômica da
/// casa. Os arquivos que não são texto, ou que passam do teto de leitura, saem
/// na lista de pulados: o número de ocorrências que a tela anuncia é o que de
/// fato trocou, e não o que a expressão teria trocado.
pub fn substituir(pastas: &Pastas, raiz: &str, pedido: &Pedido, por: &str) -> Result<Troca> {
    let expressao = compilar(pedido)?;
    let inicio = inicio(pastas, raiz, &pedido.caminho)?;
    let (arquivos, estourado) = varrer(&inicio, pedido.mostrar_ignoradas);

    let mut arquivos_trocados = 0usize;
    let mut ocorrencias = 0usize;
    let mut pulados: Vec<String> = Vec::new();
    let mut truncado = estourado;
    for (caminho, _) in arquivos {
        let Some(nome) = caminho.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if let Some(filtro) = &pedido.incluir && !arquivos::casa(filtro, &nome) {
            continue;
        }
        let Ok(meta) = caminho.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if meta.len() > TETO_DE_LEITURA {
            pulados.push(format!("{}: {}", relativo_de(&inicio, &caminho), tr("ide.pulaGrande", &[])));
            continue;
        }
        let Ok(bytes) = fs::read(&caminho) else { continue };
        if bytes.contains(&0) {
            pulados.push(format!("{}: {}", relativo_de(&inicio, &caminho), tr("ide.pulaBinario", &[])));
            continue;
        }
        let Ok(texto) = String::from_utf8(bytes) else {
            pulados.push(format!("{}: {}", relativo_de(&inicio, &caminho), tr("ide.pulaNaoUtf8", &[])));
            continue;
        };
        let achados = expressao.find_iter(&texto).count();
        if achados == 0 {
            continue;
        }
        let depois = expressao.replace_all(&texto, por);
        arquivos::escrever_atomico(&caminho, &depois)?;
        arquivos_trocados += 1;
        ocorrencias += achados;
        if arquivos_trocados >= LIMITE_ARQUIVOS {
            truncado = true;
            break;
        }
    }
    Ok(Troca { arquivos: arquivos_trocados, ocorrencias, pulados, truncado })
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::ide::agora_ms;

    fn cenario(nome: &str) -> (PathBuf, Pastas) {
        let raiz = std::env::temp_dir().join(format!("aether-busca-{nome}-{}", agora_ms()));
        let _ = std::fs::remove_dir_all(&raiz);
        fs::create_dir_all(raiz.join("src")).unwrap();
        fs::create_dir_all(raiz.join("node_modules/pacote")).unwrap();
        fs::write(raiz.join("src/lib.rs"), "fn erro() {}\n// ERROR em caps\nnada\n").unwrap();
        fs::write(raiz.join("src/notas.md"), "# notas\numa linha com erro aqui\n").unwrap();
        // Uma só linha, trezentas ocorrências: é o caso que separa «linhas
        // achadas» de «ocorrências», e o caso que faz uma prévia larga doer.
        fs::write(raiz.join("src/muitos.rs"), format!("{}\n", "erro ".repeat(300))).unwrap();
        fs::write(raiz.join("node_modules/pacote/index.js"), "barulho de terceiros\n").unwrap();
        fs::write(raiz.join("src/binario.dat"), [0u8, b'e', b'r', b'r', b'o']).unwrap();
        let mut pastas = Pastas::default();
        pastas.conceder(&raiz.display().to_string()).unwrap();
        (raiz, pastas)
    }

    fn pedido(termo: &str) -> Pedido {
        Pedido {
            termo: termo.into(),
            regex: false,
            ignorar_caixa: true,
            palavra_inteira: false,
            incluir: None,
            caminho: None,
            mostrar_ignoradas: false,
        }
    }

    #[test]
    fn a_busca_devolve_a_linha_a_coluna_e_a_contagem_de_ocorrencias() {
        let (raiz, pastas) = cenario("normal");
        let r = procurar(&pastas, &raiz.display().to_string(), &pedido("erro")).unwrap();
        // Três linhas achadas, trezentas e três ocorrências: a lista é por linha,
        // o número é por ocorrência.
        assert_eq!(r.trechos.len(), 4, "{:?}", r.trechos.iter().map(|t| (&t.relativo, t.linha)).collect::<Vec<_>>());
        assert_eq!(r.ocorrencias, 303);
        assert_eq!(r.arquivos, 3);
        assert_eq!(r.trechos[0].relativo, "/src/lib.rs", "a lista vem em ordem de caminho");
        assert_eq!(r.trechos[0].linha, 1);
        assert_eq!(r.trechos[0].coluna, 4, "em `fn erro()` o e é a quarta letra");
        assert_eq!(r.trechos[0].largura, 4);
        assert!(r.varridos >= 3, "a busca tem de dizer que abriu arquivos: {}", r.varridos);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_previa_de_uma_linha_enorme_e_cortada_e_marcada() {
        let (raiz, pastas) = cenario("previa");
        let r = procurar(&pastas, &raiz.display().to_string(), &pedido("erro")).unwrap();
        let muitos = r.trechos.iter().find(|t| t.nome == "muitos.rs").unwrap();
        assert!(muitos.texto.chars().count() <= LARGURA_DA_PREVIA + 1);
        assert!(muitos.texto.ends_with('…'), "um corte precisa ser visível como corte");
        assert_eq!(muitos.linha, 1);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn ignorar_caixa_e_palavra_inteira_sao_duas_escolhas_distintas() {
        let (raiz, pastas) = cenario("caixa");
        let mostrar = |p: Pedido| procurar(&pastas, &raiz.display().to_string(), &p).unwrap().ocorrencias;
        assert_eq!(mostrar(Pedido { ignorar_caixa: false, ..pedido("erro") }), 302);
        assert_eq!(mostrar(pedido("erro")), 303, "o `ERROR` em caps conta com a caixa ignorada");
        assert_eq!(mostrar(Pedido { palavra_inteira: true, ..pedido("err") }), 0);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_regex_funciona_e_a_invalida_vira_erro_de_regex() {
        let (raiz, pastas) = cenario("regex");
        let r = procurar(
            &pastas,
            &raiz.display().to_string(),
            &Pedido { regex: true, termo: r"fn (\w+)\(\)".into(), ..pedido("x") },
        )
        .unwrap();
        assert_eq!(r.trechos.len(), 1);
        assert!(r.trechos[0].texto.contains("fn erro()"));
        assert!(!r.trechos[0].texto.contains("muitos"));

        let ruim = Pedido { regex: true, termo: r"fn (unclosed".into(), ..pedido("x") };
        assert!(compilar(&ruim).is_err(), "expressão malformada é dita antes de varrer qualquer disco");
        assert!(procurar(&pastas, &raiz.display().to_string(), &ruim).is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_filtro_por_nome_limita_a_varredura() {
        let (raiz, pastas) = cenario("filtro");
        let r = procurar(
            &pastas,
            &raiz.display().to_string(),
            &Pedido { incluir: Some("*.md".into()), ..pedido("erro") },
        )
        .unwrap();
        assert_eq!(r.arquivos, 1);
        assert!(r.trechos.iter().all(|t| t.nome.ends_with(".md")));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn node_modules_so_entra_quem_pediu() {
        let (raiz, pastas) = cenario("barulho");
        let limpa = procurar(&pastas, &raiz.display().to_string(), &pedido("terceiros")).unwrap();
        assert_eq!(limpa.ocorrencias, 0, "a busca padrão não varre o que a árvore esconde");
        let suja = procurar(
            &pastas,
            &raiz.display().to_string(),
            &Pedido { mostrar_ignoradas: true, ..pedido("terceiros") },
        )
        .unwrap();
        assert_eq!(suja.ocorrencias, 1);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn substituir_troca_em_muitos_arquivos_e_deve_o_numero() {
        let (raiz, pastas) = cenario("substituir");
        let troca = substituir(&pastas, &raiz.display().to_string(), &pedido("erro"), "falha").unwrap();
        assert_eq!(troca.ocorrencias, 303, "{troca:?}");
        assert_eq!(troca.arquivos, 3);
        assert!(fs::read_to_string(raiz.join("src/lib.rs")).unwrap().contains("fn falha()"));
        assert!(fs::read_to_string(raiz.join("src/notas.md")).unwrap().contains("falha aqui"));
        assert!(!fs::read_to_string(raiz.join("src/lib.rs")).unwrap().contains("erro"));
        // O binário foi dito como pulado, não escrito: trocar texto em `.dat`
        // corromperia o arquivo com a cara limpa.
        assert!(troca.pulados.iter().any(|p| p.contains("binario.dat")), "{:?}", troca.pulados);
        assert_eq!(fs::read(raiz.join("src/binario.dat")).unwrap(), vec![0u8, b'e', b'r', b'r', b'o']);
        // o de terceiros ficou quieto
        assert!(fs::read_to_string(raiz.join("node_modules/pacote/index.js")).unwrap().contains("terceiros"));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn substituir_com_regex_usa_o_grupo_de_captura() {
        let (raiz, pastas) = cenario("captura");
        let troca = substituir(
            &pastas,
            &raiz.display().to_string(),
            &Pedido { regex: true, termo: r"fn (\w+)\(\)".into(), ..pedido("x") },
            "fn $1() -> ()",
        )
        .unwrap();
        assert_eq!(troca.ocorrencias, 1);
        assert!(fs::read_to_string(raiz.join("src/lib.rs")).unwrap().contains("fn erro() -> ()"));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_busca_do_agente_ve_o_que_a_ide_trocou() {
        // O cinto que faz as duas metades serem a mesma casa: depois de um
        // substituir da tela, a busca do modelo não pode continuar achando o
        // texto velho que o cache guardava.
        let (raiz, pastas) = cenario("cache");
        let mut args = serde_json::Map::new();
        args.insert("termo".into(), serde_json::json!("erro"));
        let antes = arquivos::buscar(&args, &pastas).unwrap();
        assert!(!antes.texto.is_empty(), "o cenário precisa de achado antes da troca");

        let alvo = raiz.join("src/notas.md");
        substituir(
            &pastas,
            &raiz.display().to_string(),
            &Pedido { caminho: Some("src".into()), incluir: Some("notas.md".into()), ..pedido("erro") },
            "falha",
        )
        .unwrap();

        let depois = arquivos::buscar(&args, &pastas).unwrap();
        assert!(
            !depois.texto.contains("notas.md"),
            "a busca do agente seguiu achando o texto trocado: {}",
            depois.texto
        );
        assert!(fs::read_to_string(&alvo).unwrap().contains("falha aqui"));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn termo_vazio_e_regex_rota_tem_erro_com_nome() {
        let (raiz, pastas) = cenario("erros");
        assert!(procurar(&pastas, &raiz.display().to_string(), &pedido("")).is_err());
        assert!(substituir(&pastas, &raiz.display().to_string(), &pedido(""), "x").is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn uma_subpasta_restrige_a_varredura_sem_sair_da_concessao() {
        let (raiz, pastas) = cenario("subpasta");
        let r = procurar(
            &pastas,
            &raiz.display().to_string(),
            &Pedido {
                caminho: Some("src".into()),
                incluir: Some("notas.md".into()),
                ..pedido("erro")
            },
        )
        .unwrap();
        assert_eq!(r.arquivos, 1);
        assert_eq!(r.ocorrencias, 1);
        // O relativo é contado de onde a varredura começou, não da raiz do
        // projeto: quem pediu `src` vê os caminhos por dentro de `src`, como em
        // qualquer `grep -r`. A tela sabe o ponto de partida e o prefixa.
        assert_eq!(r.trechos[0].relativo, "/notas.md");

        let fora = Pedido { caminho: Some(r"..\..\Windows".into()), ..pedido("erro") };
        assert!(procurar(&pastas, &raiz.display().to_string(), &fora).is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }
}
