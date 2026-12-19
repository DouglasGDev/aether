//! A árvore que o explorador desenha, e o texto que o editor abre.
//!
//! As duas coisas são preguiçosas de propósito: um repositório real tem
//! centenas de milhares de arquivos sob `node_modules` e `.git`, e varrer tudo
//! para responder «o que tem nesta pasta» é a IDE abrindo mais devagar que o
//! dono. Aqui só um nível é lido por vez, e a seta de expansão vem de «este
//! diretório tem filhos», não de uma varredura do subtree.
//!
//! A contenção é a mesma do agente: `Pastas::resolver` antes de qualquer
//! leitura. Um caminho forjado na barra lateral cai na mesma recusa.

use crate::idiomas::tr;
use crate::local::arquivos;
use crate::local::pastas::Pastas;
use crate::local::proprio;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use super::{epoch_ms, nome_de};

/// Pastas que a IDE não mostra por padrão. Não é julgamento sobre o
/// conteúdo: `.git` e `node_modules` têm, juntos, mais entradas que um
/// repositório inteiro de código, e a árvore deixaria de caber na tela.
/// O botão de «mostrar ignorados» na tela as devolve.
pub const IGNORADAS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "next",
    ".next",
    ".cache",
    ".venv",
    "__pycache__",
    ".idea",
    ".vscode",
];

/// Entradas por pasta. Acima disto a árvore vira paginação, e um diretório com
/// mais de duas mil entradas diretas não é algo que se lê rolando.
const LIMITE_NOS: usize = 2_000;

/// Bytes que o editor aceita abrir. Um arquivo maior que isto não é código que
/// alguém edita — é um despejo, e carregá-lo no editor custa a janela inteira.
const TETO_DE_ABERTURA: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct No {
    pub nome: String,
    /// O caminho completo, canônico: a tela devolve este texto tal e qual para
    /// abrir, renomear e apagar, sem remontar nada.
    pub caminho: String,
    pub pasta: bool,
    pub bytes: u64,
    pub modificado: Option<u64>,
    /// Começa com ponto.
    pub oculto: bool,
    /// Uma pasta que tem filhos: é o que desenha a seta sem ler o nível de baixo.
    pub ramificado: bool,
    /// Caiu em `IGNORADAS`. A tela só recebe um nó destes quando pediu os
    /// ignorados, mas o sinal vai junto para o cinza da linha.
    pub ignorada: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folha {
    /// A pasta lida, como caminho canônico.
    pub caminho: String,
    pub nos: Vec<No>,
    pub total: usize,
    pub truncado: bool,
}

pub(crate) fn eh_ignorada(nome: &str) -> bool {
    IGNORADAS.iter().any(|i| i.eq_ignore_ascii_case(nome))
}

fn eh_oculto(nome: &str) -> bool {
    nome.starts_with('.')
}

/// A pasta tem algum filho? Pergunta de um nível, com saída no primeiro sim: é
/// o custo de um `read_dir` interrompido, não o de uma varredura.
fn ramificada(pasta: &Path) -> bool {
    match fs::read_dir(pasta) {
        Ok(mut leitura) => leitura.next().is_some(),
        Err(_) => false,
    }
}

/// Um nível da árvore.
pub fn filhos(pastas: &Pastas, pedido: &str, mostrar_ignoradas: bool) -> Result<Folha> {
    let alvo = pastas.resolver(pedido)?;
    if !alvo.is_dir() {
        bail!(tr("erros.naoEPasta", &[("caminho", &alvo.display().to_string())]));
    }
    let leitura = fs::read_dir(&alvo).map_err(|e| {
        anyhow!(tr(
            "erros.falhaListar",
            &[("caminho", &alvo.display().to_string()), ("detalhe", &e.to_string())]
        ))
    })?;

    let mut nos: Vec<No> = Vec::new();
    let mut total = 0usize;
    let mut truncado = false;
    for item in leitura.flatten() {
        let nome = item.file_name().to_string_lossy().into_owned();
        // `file_type` no Windows vê o link, não o alvo: um symlink para fora da
        // concessão entraria aqui como arquivo e a leitura depois seguiria o
        // link. A recusa é no entry, antes de qualquer byte.
        let Ok(tipo) = item.file_type() else { continue };
        if tipo.is_symlink() {
            continue;
        }
        let ignorada = tipo.is_dir() && eh_ignorada(&nome);
        if ignorada && !mostrar_ignoradas {
            continue;
        }
        total += 1;
        if nos.len() >= LIMITE_NOS {
            truncado = true;
            continue;
        }
        let meta = item.metadata().ok();
        let pasta = tipo.is_dir();
        let caminho = item.path();
        nos.push(No {
            nome: nome.clone(),
            caminho: caminho.display().to_string(),
            pasta,
            bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            modificado: meta.and_then(|m| m.modified().ok()).and_then(epoch_ms),
            oculto: eh_oculto(&nome),
            ramificado: pasta && ramificada(&caminho),
            ignorada,
        });
    }
    nos.sort_by(|a, b| {
        b.pasta
            .cmp(&a.pasta)
            .then_with(|| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()))
    });
    Ok(Folha { caminho: alvo.display().to_string(), nos, total, truncado })
}

/// Um arquivo como o editor o recebe: o texto inteiro, e o carimbo com que ele
/// volta na gravação.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Texto {
    pub caminho: String,
    pub nome: String,
    pub conteudo: String,
    pub linguagem: String,
    pub bytes: u64,
    pub linhas: usize,
    /// A data do arquivo lido, em milissegundos. É o que `gravar` compara antes
    /// de escrever; sem ela duas mãos no mesmo arquivo perdem uma.
    pub modificado: Option<u64>,
    /// O arquivo mora no projeto de onde o próprio Aether roda. A leitura veio
    /// inteira — é para ler que ele está aberto —, mas a tela não deixa digitar
    /// nele: gravaria por cima do código que está executando agora.
    pub somente_leitura: bool,
}

/// Abre um arquivo para edição. Recusa em voz alta o que o editor não pode
/// editar de verdade: binário, grande demais, ou UTF-8 inválido.
///
/// Não há leitura «melhorada» aqui: um texto reescrito com `from_utf8_lossy`
/// entraria no editor com os bytes errados trocados por `U+FFFD` e a gravação
/// publicaria a corrupção. Recusar é o único resultado honesto.
pub fn ler(pastas: &Pastas, pedido: &str) -> Result<Texto> {
    let alvo = pastas.resolver(pedido)?;
    if !alvo.is_file() {
        bail!(tr("erros.naoEArquivo", &[("caminho", &alvo.display().to_string())]));
    }
    let meta = fs::metadata(&alvo).map_err(|e| {
        anyhow!(tr(
            "erros.falhaLer",
            &[("caminho", &alvo.display().to_string()), ("detalhe", &e.to_string())]
        ))
    })?;
    if meta.len() > TETO_DE_ABERTURA {
        bail!(tr(
            "ide.erroGrande",
            &[("caminho", &alvo.display().to_string()), ("bytes", &meta.len().to_string())]
        ));
    }
    let bytes = fs::read(&alvo).map_err(|e| {
        anyhow!(tr(
            "erros.falhaLer",
            &[("caminho", &alvo.display().to_string()), ("detalhe", &e.to_string())]
        ))
    })?;
    if bytes.contains(&0) {
        bail!(tr("ide.erroBinario", &[("caminho", &alvo.display().to_string())]));
    }
    let conteudo = String::from_utf8(bytes).map_err(|_| {
        anyhow!(tr("ide.erroNaoUtf8", &[("caminho", &alvo.display().to_string())]))
    })?;
    let linhas = conteudo.split('\n').count().max(if conteudo.is_empty() { 0 } else { 1 });
    Ok(Texto {
        modificado: meta.modified().ok().and_then(epoch_ms),
        somente_leitura: proprio::dentro(&alvo),
        caminho: alvo.display().to_string(),
        nome: nome_de(&alvo),
        linguagem: super::linguagem(&alvo),
        bytes: meta.len(),
        linhas,
        conteudo,
    })
}

/// O que a gravação devolve: o novo carimbo, para a aba continuar sabendo de
/// qual versão do arquivo ela tem o texto.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gravado {
    pub caminho: String,
    pub bytes: u64,
    pub linhas: usize,
    pub modificado: Option<u64>,
    pub criado: bool,
}

/// Grava o texto do editor.
///
/// `esperado` é o carimbo com que o arquivo foi lido. Se o disco mudou desde
/// então — o agente escreveu no mesmo arquivo enquanto o dono digitava, ou o
/// git trocou o checkout — a gravação recusa em vez de passar por cima. Um IDE
/// que perde a edição do usuário calado é pior que um que grita.
pub fn gravar(pastas: &Pastas, pedido: &str, conteudo: &str, esperado: Option<u64>) -> Result<Gravado> {
    let alvo = pastas.resolver(pedido)?;
    if alvo.exists() && !alvo.is_file() {
        bail!(tr("erros.naoEArquivo", &[("caminho", &alvo.display().to_string())]));
    }
    let antes = alvo.metadata().ok();
    let criado = antes.is_none();
    if let (Some(esperado), Some(meta)) = (esperado, antes.as_ref()) {
        let atual = meta.modified().ok().and_then(epoch_ms);
        if atual != Some(esperado) {
            bail!(tr(
                "ide.erroConflito",
                &[("caminho", &alvo.display().to_string()), ("quando", &atual.unwrap_or(0).to_string())]
            ));
        }
    }
    // A régua do vigia entra antes da escrita, não depois: o rename publicado é
    // notícia no mesmo instante, e marcar só quando a função volta deixaria a
    // janela nascer alguns microsegundos depois do evento que ela existe para
    // cobrir. Escrita recusada acima não marca nada — não houve escrita.
    super::vigia::marcar_escrita(&alvo);
    arquivos::escrever_atomico(&alvo, conteudo)?;
    let meta = fs::metadata(&alvo).ok();
    Ok(Gravado {
        caminho: alvo.display().to_string(),
        bytes: meta.as_ref().map(|m| m.len()).unwrap_or(conteudo.len() as u64),
        linhas: conteudo.split('\n').count().max(if conteudo.is_empty() { 0 } else { 1 }),
        modificado: meta.and_then(|m| m.modified().ok()).and_then(epoch_ms),
        criado,
    })
}

/// Parâmetros de uma criação, do lado da IDE: o mesmo `Pais` que a árvore
/// usa é o que o agente usa, e as duas rotas caem na mesma contensão.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Novo {
    pub pasta: String,
    pub nome: String,
}

/// O caminho de uma criação a partir da pasta onde o dono clicou, recusando
/// nome vazio, separador no nome e alvo que já existe.
pub fn caminho_novo(pastas: &Pastas, pedido: &Novo) -> Result<PathBuf> {
    let pai = pastas.resolver(&pedido.pasta)?;
    if !pai.is_dir() {
        bail!(tr("erros.naoEPasta", &[("caminho", &pai.display().to_string())]));
    }
    let nome = pedido.nome.trim();
    if nome.is_empty() {
        bail!(tr("ide.erroNomeVazio", &[]));
    }
    if nome.contains('/') || nome.contains('\\') || nome.contains("..") {
        bail!(tr("ide.erroNomeRuim", &[("nome", nome)]));
    }
    let alvo = pai.join(nome);
    if alvo.exists() {
        bail!(tr("ide.erroJaExiste", &[("caminho", &alvo.display().to_string())]));
    }
    Ok(alvo)
}

/// Cria um arquivo vazio (ou uma pasta) na árvore. Um arquivo novo nasce com o
/// texto que o editor estava mostrando — o dono digitou o nome e o corpo.
pub fn criar(pastas: &Pastas, pedido: &Novo, conteudo: Option<&str>) -> Result<Gravado> {
    let alvo = caminho_novo(pastas, pedido)?;
    // Antes das duas pontas: arquivo novo sai por `escrever_atomico`, pasta nova
    // por `fs::create_dir`, e uma guarda só cobre as duas.
    proprio::recusar(&alvo)?;
    super::vigia::marcar_escrita(&alvo);
    if let Some(texto) = conteudo {
        arquivos::escrever_atomico(&alvo, texto)?;
    } else {
        fs::create_dir(&alvo).map_err(|e| {
            anyhow!(tr(
                "erros.falhaCriarPasta",
                &[("caminho", &alvo.display().to_string()), ("detalhe", &e.to_string())]
            ))
        })?;
    }
    let meta = fs::metadata(&alvo).ok();
    let texto = conteudo.unwrap_or("");
    Ok(Gravado {
        caminho: alvo.display().to_string(),
        bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        linhas: texto.split('\n').count(),
        modificado: meta.and_then(|m| m.modified().ok()).and_then(epoch_ms),
        criado: true,
    })
}

/// Renomeia dentro da árvore, sem sair da concessão: os dois lados passam pelo
/// `Pastas::resolver`, então `..` no caminho não leva nada para fora.
pub fn renomear(pastas: &Pastas, de: &str, para_nome: &str) -> Result<Gravado> {
    let origem = pastas.resolver(de)?;
    // A raiz concedida é a permissão, não um arquivo nela: renomeá-la pela
    // árvore revogaria o acesso por dentro, sem o dono ter dito.
    if pastas.raizes.contains(&origem) {
        bail!(tr("erros.raizProtegidaMover", &[("caminho", &origem.display().to_string())]));
    }
    // Trocar de nome é escrever na pasta: o nome novo nasce ao lado do velho,
    // então guardar um lado guarda os dois.
    proprio::recusar(&origem)?;
    if !origem.exists() {
        bail!(tr("erros.caminhoNaoExiste", &[("caminho", &origem.display().to_string())]));
    }
    let nome = para_nome.trim();
    if nome.is_empty() || nome.contains('/') || nome.contains('\\') || nome.contains("..") {
        bail!(tr("ide.erroNomeRuim", &[("nome", nome)]));
    }
    let pai = origem.parent().ok_or_else(|| {
        anyhow!(tr("ide.erroNomeRuim", &[("nome", &origem.display().to_string())]))
    })?;
    let destino = pai.join(nome);
    if destino.exists() {
        bail!(tr("ide.erroJaExiste", &[("caminho", &destino.display().to_string())]));
    }
    // Os dois lados: o rename do Windows chega como notícia do caminho que sumiu
    // e do que nasceu, e os dois são nossos.
    super::vigia::marcar_escrita(&origem);
    super::vigia::marcar_escrita(&destino);
    fs::rename(&origem, &destino).map_err(|e| {
        anyhow!(tr(
            "ide.erroRenomear",
            &[("caminho", &origem.display().to_string()), ("detalhe", &e.to_string())]
        ))
    })?;
    // O conteúdo mudou de endereço: a busca não pode continuar achando o nome
    // velho. `arquivos::mover` descarta os dois lados pelo prefixo porque um
    // `mover` de pasta leva a árvore inteira, e aqui é o mesmo cinto.
    arquivos::descartar_textos_sob(&origem);
    arquivos::descartar_textos_sob(&destino);
    let meta = fs::metadata(&destino).ok();
    Ok(Gravado {
        caminho: destino.display().to_string(),
        bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        linhas: 0,
        modificado: meta.and_then(|m| m.modified().ok()).and_then(epoch_ms),
        criado: false,
    })
}

/// Apaga uma entrada da árvore: arquivo direto, pasta vazia ou pasta com
/// conteúdo. A recusa de pasta cheia existe para o clique acidental não levar
/// um diretório inteiro sem uma palavra do dono.
pub fn apagar(pastas: &Pastas, pedido: &str, recursivo: bool) -> Result<String> {
    let alvo = pastas.resolver(pedido)?;
    if pastas.raizes.contains(&alvo) {
        bail!(tr("erros.raizProtegida", &[("caminho", &alvo.display().to_string())]));
    }
    proprio::recusar(&alvo)?;
    if !alvo.exists() {
        bail!(tr("erros.caminhoNaoExiste", &[("caminho", &alvo.display().to_string())]));
    }
    if alvo.is_dir() && !recursivo && fs::read_dir(&alvo).map(|mut l| l.next().is_some()).unwrap_or(false) {
        bail!(tr("ide.erroPastaCheia", &[("caminho", &alvo.display().to_string())]));
    }
    super::vigia::marcar_escrita(&alvo);
    let resultado = if alvo.is_dir() { fs::remove_dir_all(&alvo) } else { fs::remove_file(&alvo) };
    resultado.map_err(|e| {
        anyhow!(tr(
            "ide.erroApagar",
            &[("caminho", &alvo.display().to_string()), ("detalhe", &e.to_string())]
        ))
    })?;
    // O mesmo cinto do `apagar` do agente: apagada a árvore, o texto que ela
    // continha sai do cache junto, senão a busca acha linha de arquivo morto.
    arquivos::descartar_textos_sob(&alvo);
    Ok(alvo.display().to_string())
}

/// Quanto falta, em níveis de árvore, para o `Ctrl+P` parar de descer. Um
/// projeto fundo demais para o teto devolve os achados do que foi visitado, com
/// `truncado` ligado: a tela diz que a lista pode estar incompleta.
const PROFUNDIDADE_DO_NOME: usize = 12;
const TETO_DE_NOS_VARRIDOS: usize = 40_000;
pub const LIMITE_ACHADOS_NOME: usize = 100;

/// Um achado do seletor de arquivos: o nome que casou e onde ele caiu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NomeAchado {
    pub nome: String,
    pub caminho: String,
    /// O caminho relativo à raiz do projeto, que é o texto que a tela mostra:
    /// `src/ide/arvore.rs` diz mais que uma linha de disco repetida cem vezes.
    pub relativo: String,
    pub pasta: bool,
    /// Pontos da aderência ao termo, maior = mais perto do que o dono quis.
    pub pontuacao: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NomesEncontrados {
    pub achados: Vec<NomeAchado>,
    pub truncado: bool,
}

/// Casa o termo com o nome de um arquivo do mesmo jeito que um seletor de
/// IDE: o termo contíguo vale mais que as letras espalhadas, e a posição da
/// primeira letra importa porque «main» deve achar `main.rs` antes de
/// `domain_main.rs`.
///
/// Devolve `None` quando alguma letra do termo não aparece.
fn pontuar(termo: &str, nome: &str) -> Option<u32> {
    let termo = termo.to_lowercase();
    let nome = nome.to_lowercase();
    if termo.is_empty() {
        return Some(0);
    }
    // Substring direta: o caso melhor, e a pontuação cai conforme a letra some
    // para o meio do nome.
    if let Some(posicao) = nome.find(&termo) {
        return Some(1_000 - posicao.min(999) as u32);
    }
    let mut pontuacao = 0u32;
    let mut restante = nome.chars().peekable();
    let mut ultima_correspondencia: Option<usize> = None;
    let mut indice = 0usize;
    for letra in termo.chars() {
        let mut achou = false;
        while let Some(candidata) = restante.next() {
            indice += 1;
            if candidata == letra {
                // contiguous run earns more than a fresh jump.
                let salto = ultima_correspondencia.map(|u| indice - u - 1).unwrap_or(indice);
                pontuacao += if salto == 0 { 40 } else { 10u32.saturating_sub(salto.min(9) as u32) };
                if indice == 1 || nome.chars().nth(indice - 2).is_some_and(|a| !a.is_alphanumeric()) {
                    pontuacao += 25;
                }
                ultima_correspondencia = Some(indice - 1);
                achou = true;
                break;
            }
        }
        if !achou {
            return None;
        }
    }
    Some(pontuacao)
}

/// O seletor de arquivos (`Ctrl+P`). Varre o projeto pulando as pastas
/// ignoradas e ordena pela aderência do nome.
pub fn procurar_nomes(pastas: &Pastas, raiz: &str, termo: &str) -> Result<NomesEncontrados> {
    let inicio = pastas.resolver(raiz)?;
    if !inicio.is_dir() {
        bail!(tr("erros.naoEPasta", &[("caminho", &inicio.display().to_string())]));
    }
    let mut pilha: Vec<(PathBuf, usize)> = vec![(inicio.clone(), 0)];
    let mut varridos = 0usize;
    let mut truncado = false;
    let mut achados: Vec<NomeAchado> = Vec::new();
    while let Some((pasta, profundidade)) = pilha.pop() {
        let Ok(leitura) = fs::read_dir(&pasta) else { continue };
        let mut itens: Vec<_> = leitura.filter_map(|e| e.ok()).collect();
        itens.sort_by_key(|e| e.file_name());
        for item in itens {
            let nome = item.file_name().to_string_lossy().into_owned();
            let Ok(tipo) = item.file_type() else { continue };
            if tipo.is_symlink() {
                continue;
            }
            let caminho = item.path();
            if tipo.is_dir() {
                if eh_ignorada(&nome) {
                    continue;
                }
                if profundidade + 1 < PROFUNDIDADE_DO_NOME {
                    pilha.push((caminho.clone(), profundidade + 1));
                }
                if let Some(p) = pontuar(termo, &nome) {
                    achados.push(NomeAchado {
                        pontuacao: p.saturating_sub(5),
                        nome: nome.clone(),
                        caminho: caminho.display().to_string(),
                        relativo: relativo(&inicio, &caminho),
                        pasta: true,
                    });
                }
                continue;
            }
            varridos += 1;
            if varridos > TETO_DE_NOS_VARRIDOS {
                truncado = true;
                break;
            }
            if let Some(p) = pontuar(termo, &nome) {
                achados.push(NomeAchado {
                    pontuacao: p,
                    nome,
                    caminho: caminho.display().to_string(),
                    relativo: relativo(&inicio, &caminho),
                    pasta: false,
                });
            }
        }
    }
    achados.sort_by(|a, b| {
        b.pontuacao.cmp(&a.pontuacao).then_with(|| a.relativo.len().cmp(&b.relativo.len()))
    });
    if achados.len() > LIMITE_ACHADOS_NOME {
        truncado = true;
        achados.truncate(LIMITE_ACHADOS_NOME);
    }
    Ok(NomesEncontrados { achados, truncado })
}

/// O caminho visto de dentro do projeto, com barra à frente — a forma que a
/// tela mostra e que `resolver` aceita de volta. `pub(crate)` porque o vigia
/// responde com o mesmo texto: duas contas de caminho relativo dariam duas
/// respostas para o mesmo arquivo, e a árvore não acharia o nó.
pub(crate) fn relativo(inicio: &Path, alvo: &Path) -> String {
    let resto = match alvo.strip_prefix(inicio) {
        Ok(resto) => resto,
        Err(_) => alvo,
    };
    let texto = resto.to_string_lossy().replace('\\', "/");
    if texto.starts_with('/') { texto } else { format!("/{texto}") }
}

/// A data de um arquivo em milissegundos, para a comparação de conflito quando
/// a tela reabre o que já tinha.
pub fn carimbo(caminho: &str) -> Option<u64> {
    Path::new(caminho).metadata().ok().and_then(|m| m.modified().ok()).and_then(epoch_ms)
}

/// Um carimbo de referência para o teste de conflito: o disco anda em tiques, e
/// comparar dois `agora_ms()` de duas threads é a forma de nunca ver igual.
#[cfg(test)]
fn carimbo_de(caminho: &Path) -> Option<u64> {
    caminho.metadata().ok().and_then(|m| m.modified().ok()).and_then(epoch_ms)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::ide::agora_ms;
    use crate::local::pastas::Pastas;

    fn cenario(nome: &str) -> (PathBuf, Pastas) {
        let raiz = std::env::temp_dir().join(format!("aether-arvore-{nome}-{}", agora_ms()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(raiz.join("src")).unwrap();
        std::fs::create_dir_all(raiz.join("node_modules/pacote")).unwrap();
        std::fs::create_dir_all(raiz.join("vazio")).unwrap();
        std::fs::write(raiz.join("src/lib.rs"), "fn main() {}\n").unwrap();
        std::fs::write(raiz.join("src/notas.md"), "# notas\n").unwrap();
        std::fs::write(raiz.join("LEIA-ME.txt"), "oi\n").unwrap();
        std::fs::write(raiz.join(".esqueleto"), "oculto\n").unwrap();
        std::fs::write(raiz.join("node_modules/pacote/index.js"), "x\n").unwrap();
        std::fs::write(raiz.join("binario.dat"), [0u8, 159, 146, 150]).unwrap();
        let mut pastas = Pastas::default();
        pastas.conceder(&raiz.display().to_string()).unwrap();
        (raiz, pastas)
    }

    #[test]
    fn um_nivel_da_arvore_vem_pastas_primeiro_e_sem_o_barulho() {
        let (raiz, pastas) = cenario("nivel");
        let folha = filhos(&pastas, &raiz.display().to_string(), false).unwrap();
        let nomes: Vec<&str> = folha.nos.iter().map(|n| n.nome.as_str()).collect();
        // pastas vêm antes dos arquivos, e `node_modules` não está na lista
        assert_eq!(nomes[0], "src");
        assert_eq!(nomes[1], "vazio");
        assert!(!nomes.contains(&"node_modules"), "a pasta ignorada não aparece sem o pedido");
        assert!(folha.nos.iter().any(|n| n.nome == "LEIA-ME.txt" && !n.pasta));
        // a seta: `src` tem filhos, `vazio` não
        assert!(folha.nos.iter().find(|n| n.nome == "src").unwrap().ramificado);
        assert!(!folha.nos.iter().find(|n| n.nome == "vazio").unwrap().ramificado);
        // o ponto é o sinal do oculto, não uma remoção
        let esqueleto = folha.nos.iter().find(|n| n.nome == ".esqueleto").unwrap();
        assert!(esqueleto.oculto && !esqueleto.pasta);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn mostrar_ignoradas_devolve_o_barulho_com_o_sinal_ligado() {
        let (raiz, pastas) = cenario("ignoradas");
        let folha = filhos(&pastas, &raiz.display().to_string(), true).unwrap();
        let no = folha.nos.iter().find(|n| n.nome == "node_modules").expect("pedida, tem de vir");
        assert!(no.ignorada && no.pasta);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn caminho_forjado_fora_da_concessao_e_recusado() {
        let (raiz, pastas) = cenario("foragido");
        let fora = raiz.join("..").join("Windows");
        assert!(filhos(&pastas, &fora.display().to_string(), false).is_err());
        assert!(ler(&pastas, &fora.display().to_string()).is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_editor_recebe_o_texto_e_o_carimbo_com_que_volta() {
        let (raiz, pastas) = cenario("texto");
        let alvo = raiz.join("src/lib.rs");
        let texto = ler(&pastas, &alvo.display().to_string()).unwrap();
        assert_eq!(texto.conteudo, "fn main() {}\n");
        // A mesma resposta que o cartão do agente dá para o mesmo arquivo: a
        // extensão. O editor mapeia daqui para a gramática, e a conversa e a tela
        // têm de nomear a linguagem do mesmo jeito.
        assert_eq!(texto.linguagem, "rs");
        assert_eq!(texto.linhas, 2);
        assert!(texto.modificado.is_some(), "sem carimbo não há como detectar o conflito");

        // Gravar com o carimbo certo passa, e devolve o carimbo novo.
        let gravado = gravar(&pastas, &alvo.display().to_string(), "fn main() { 1 }\n", texto.modificado).unwrap();
        assert!(!gravado.criado);
        assert_eq!(gravado.linhas, 2);
        assert_eq!(std::fs::read_to_string(&alvo).unwrap(), "fn main() { 1 }\n");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn gravar_por_cima_de_quem_mexeu_no_arquivo_e_recusado() {
        let (raiz, pastas) = cenario("conflito");
        let alvo = raiz.join("src/notas.md");
        let lido = ler(&pastas, &alvo.display().to_string()).unwrap();

        // Alguém escreveu no disco depois da leitura: um agente, o git, o editor
        // de outra janela. O carimbo muda, e a gravação com o carimbo velho tem
        // de recusar em vez de apagar a mão do outro.
        std::fs::write(&alvo, "# notas de outra mao\n").unwrap();
        let depois = carimbo_de(&alvo);
        assert_ne!(lido.modificado, depois, "o cenario precisa de carimbos diferentes para valer");

        let erro = gravar(&pastas, &alvo.display().to_string(), "# por cima\n", lido.modificado)
            .err()
            .expect("gravar por cima do que mudou não pode ser aceite");
        assert!(
            std::fs::read_to_string(&alvo).unwrap() == "# notas de outra mao\n",
            "a recusa tem de deixar o disco intacto: {erro}"
        );

        // Sem carimbo esperado (arquivo recém-criado na tela) a gravação vai.
        gravar(&pastas, &alvo.display().to_string(), "# por cima\n", None).unwrap();
        assert_eq!(std::fs::read_to_string(&alvo).unwrap(), "# por cima\n");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn binario_e_nao_utf8_nao_entram_no_editor() {
        let (raiz, pastas) = cenario("binario");
        assert!(ler(&pastas, &raiz.join("binario.dat").display().to_string()).is_err());
        let torto = raiz.join("torto.txt");
        std::fs::write(&torto, [b'o', b'i', 0xff, 0xfe]).unwrap();
        assert!(ler(&pastas, &torto.display().to_string()).is_err(), "lossy corromperia na volta");
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn criar_recusa_nome_com_separador_e_alvo_existente() {
        let (raiz, pastas) = cenario("criar");
        let pedido = Novo { pasta: raiz.display().to_string(), nome: "../escape".into() };
        assert!(criar(&pastas, &pedido, Some("x")).is_err());
        let pedido = Novo { pasta: raiz.display().to_string(), nome: "  ".into() };
        assert!(criar(&pastas, &pedido, Some("x")).is_err());
        let pedido = Novo { pasta: raiz.display().to_string(), nome: "LEIA-ME.txt".into() };
        assert!(criar(&pastas, &pedido, Some("x")).is_err());

        let pedido = Novo { pasta: raiz.display().to_string(), nome: "novo.rs".into() };
        let gravado = criar(&pastas, &pedido, Some("fn n() {}\n")).unwrap();
        assert!(gravado.criado);
        assert_eq!(std::fs::read_to_string(&pedido_caminho(&raiz, "novo.rs")).unwrap(), "fn n() {}\n");

        let pasta = Novo { pasta: raiz.display().to_string(), nome: "nova".into() };
        criar(&pastas, &pasta, None).unwrap();
        assert!(raiz.join("nova").is_dir());
        std::fs::remove_dir_all(&raiz).ok();
    }

    fn pedido_caminho(raiz: &Path, nome: &str) -> PathBuf {
        raiz.join(nome)
    }

    #[test]
    fn renomear_fica_na_pasta_e_esquece_o_nome_velho() {
        let (raiz, pastas) = cenario("renomear");
        let alvo = raiz.join("LEIA-ME.txt");
        let gravado = renomear(&pastas, &alvo.display().to_string(), "LEIA-ME.md").unwrap();
        assert!(!alvo.exists());
        assert!(raiz.join("LEIA-ME.md").is_file());
        assert_eq!(gravado.caminho, raiz.join("LEIA-ME.md").display().to_string());
        // o nome do lado não muda: renomear não atravessa a concessão
        assert!(renomear(&pastas, &raiz.join("LEIA-ME.md").display().to_string(), "../../fora.md").is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }

    /// A raiz concedida é a permissão, não conteúdo: nem muda de nome, nem sai
    /// da árvore. Cada recusa fala o verbo da própria operação — um `renomear`
    /// que responde "não pode ser apagada" manda a pessoa procurar um botão de
    /// apagar que ela nunca apertou.
    #[test]
    fn a_raiz_do_projeto_nao_sai_nem_muda_de_nome_pela_arvore() {
        let (raiz, pastas) = cenario("raiz");
        let pedido = raiz.display().to_string();
        let nome = renomear(&pastas, &pedido, "outra-coisa")
            .expect_err("renomear a raiz revogaria a permissão por dentro")
            .to_string();
        assert!(nome.contains("renomeada"), "{nome}");
        assert!(!nome.contains("apagada"), "o renomear vestiu a mensagem do apagar: {nome}");
        let apaga = apagar(&pastas, &pedido, true)
            .expect_err("apagar a raiz revogaria a permissão por dentro")
            .to_string();
        assert!(apaga.contains("apagada"), "{apaga}");
        assert!(raiz.is_dir());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn renomear_pela_ide_tira_o_nome_velho_da_busca_do_agente() {
        // O cinto que importa não é o `fs::rename`, é o cache que a busca do
        // agente usa: trocado o nome pela tela, uma busca que ainda devolve o
        // caminho morto faz o modelo citar um arquivo que não existe.
        let (raiz, pastas) = cenario("cache");
        let alvo = raiz.join("original.rs");
        std::fs::write(&alvo, "marca-unica-no-texto\n").unwrap();

        let mut args = serde_json::Map::new();
        args.insert("termo".into(), serde_json::json!("marca-unica-no-texto"));
        let antes = arquivos::buscar(&args, &pastas).unwrap();
        let achados_antes = match &antes.vista {
            crate::local::vista::Vista::Busca { achados, .. } => achados.clone(),
            outra => panic!("a busca devia devolver um cartão de busca, veio {outra:?}"),
        };
        assert_eq!(achados_antes.len(), 1, "o cenário precisa achar a marca antes da troca");

        renomear(&pastas, &alvo.display().to_string(), "renomeado.rs").unwrap();
        let depois = arquivos::buscar(&args, &pastas).unwrap();
        let achados_depois = match &depois.vista {
            crate::local::vista::Vista::Busca { achados, .. } => achados.clone(),
            outra => panic!("veio {outra:?}"),
        };
        assert!(
            achados_depois.iter().all(|a| !a.caminho.contains("original.rs")),
            "a busca seguiu achando o caminho que não existe mais: {:?}",
            achados_depois.iter().map(|a| &a.caminho).collect::<Vec<_>>()
        );
        // e o conteúdo continua achado pelo nome novo: o cache foi esquecido, não
        // perdido.
        assert!(achados_depois.iter().any(|a| a.caminho.contains("renomeado.rs")));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn apagar_pede_a_palavra_do_dono_para_pasta_cheia() {
        let (raiz, pastas) = cenario("apagar");
        let cheia = raiz.join("src");
        assert!(apagar(&pastas, &cheia.display().to_string(), false).is_err(), "pasta cheia não sai num clique");
        assert!(cheia.is_dir());
        apagar(&pastas, &cheia.display().to_string(), true).unwrap();
        assert!(!cheia.exists());
        // pasta vazia sai sem a palavra
        apagar(&pastas, &raiz.join("vazio").display().to_string(), false).unwrap();
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn o_seletor_de_arquivos_prioriza_o_nome_e_o_comeco() {
        let (raiz, pastas) = cenario("nome");
        std::fs::write(raiz.join("src/main.rs"), "fn main(){}\n").unwrap();
        std::fs::write(raiz.join("src/dominio_main.rs"), "x\n").unwrap();

        let achados = procurar_nomes(&pastas, &raiz.display().to_string(), "main").unwrap();
        let nomes: Vec<&str> = achados.achados.iter().map(|a| a.nome.as_str()).collect();
        assert!(nomes.contains(&"main.rs"), "{nomes:?}");
        let primeira = &achados.achados[0];
        assert_eq!(primeira.nome, "main.rs", "o nome que começa com o termo vem antes");
        assert_eq!(primeira.relativo, "/src/main.rs", "a tela mostra o caminho do projeto, não o do disco");

        // As letras espalhadas ainda acham, e o que não tem as letras não entra.
        let soltos = procurar_nomes(&pastas, &raiz.display().to_string(), "lr").unwrap();
        assert!(soltos.achados.iter().any(|a| a.nome == "lib.rs"));
        let nenhum = procurar_nomes(&pastas, &raiz.display().to_string(), "zzzz").unwrap();
        assert!(nenhum.achados.is_empty());

        // `node_modules` fica de fora mesmo varrendo por nome.
        let pacotes = procurar_nomes(&pastas, &raiz.display().to_string(), "index").unwrap();
        assert!(!pacotes.achados.iter().any(|a| a.caminho.contains("node_modules")));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn uma_pasta_escondida_pode_ser_aberta_por_caminho() {
        // O que a árvore não mostra por padrão o editor ainda alcança quando o
        // dono escreve o caminho: a ignorância é do desenho, não da política.
        let (raiz, pastas) = cenario("escondida");
        let texto = ler(&pastas, &raiz.join(".esqueleto").display().to_string()).unwrap();
        assert_eq!(texto.conteudo, "oculto\n");
        std::fs::remove_dir_all(&raiz).ok();
    }

    /// A recusa que a casa espera ouvir, montada pela mesma chave que o
    /// comando devolve: comparar com o texto em português aqui trocaria a
    /// política pela língua escolhida na tela.
    fn recusa_de(caminho: &Path) -> String {
        tr("erros.raizDoAplicativo", &[("caminho", &caminho.display().to_string())])
    }

    /// O projeto de onde este processo roda, quando há um. Num pacote
    /// instalado não há checkout acima do executável e a guarda se desliga por
    /// contrato; a política em si é provada em `proprio.rs`, que monta um
    /// checkout de verdade na pasta temporária.
    fn checkout_do_aplicativo() -> Option<(PathBuf, Pastas)> {
        let repo = crate::local::proprio::raiz()?.to_path_buf();
        let mut pastas = Pastas::default();
        pastas.conceder(&repo.display().to_string()).ok()?;
        Some((repo, pastas))
    }

    #[test]
    fn o_proprio_projeto_abre_para_leitura_marcado_como_somente_leitura() {
        let Some((repo, pastas)) = checkout_do_aplicativo() else { return };
        // O marco da descoberta é um arquivo real do checkout: se ele não
        // existisse, `raiz()` não teria devolvido nada.
        let alvo = repo.join("src-tauri/Cargo.toml");
        let texto = ler(&pastas, &alvo.display().to_string()).expect("ler o próprio fonte é lícito");
        assert!(!texto.conteudo.is_empty(), "o marco tem de ter texto");
        assert!(texto.somente_leitura, "a aba do próprio projeto não pode abrir editável");
    }

    #[test]
    fn um_arquivo_de_fora_do_proprio_projeto_abre_editavel() {
        // O contrário da guarda: marcada toda leitura do checkout, o resto do
        // mundo tem de continuar editável, senão a IDE perdeu o dono.
        let (raiz, pastas) = cenario("editavel");
        let texto = ler(&pastas, &raiz.join("src/lib.rs").display().to_string()).unwrap();
        assert!(!texto.somente_leitura);
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn a_arvore_nao_grava_nem_apaga_no_proprio_projeto() {
        let Some((repo, pastas)) = checkout_do_aplicativo() else { return };
        // `src-tauri/target` é a pasta que o próprio build enche e o git ignora:
        // se uma das guardas fosse arrancada, o estrago cai ali e não no fonte.
        let obras = repo.join("src-tauri").join("target");
        let sujo = obras.join("aether-guarda-arvore.txt");
        std::fs::remove_file(&sujo).ok();
        let pedido = sujo.display().to_string();
        let recusa = recusa_de(&sujo);

        let erro = gravar(&pastas, &pedido, "escrito pela IDE\n", None)
            .err()
            .expect("gravar no próprio projeto tem de recusar");
        assert_eq!(erro.to_string(), recusa);
        assert!(!sujo.exists(), "a recusa tem de chegar antes do byte no disco");

        let criado = criar(&pastas, &novo_na_arvore(&obras), Some("novo\n"))
            .err()
            .expect("criar arquivo dentro recusa");
        assert_eq!(criado.to_string(), recusa);
        let pasta = criar(&pastas, &novo_na_arvore(&obras), None)
            .err()
            .expect("criar pasta dentro recusa");
        assert_eq!(pasta.to_string(), recusa);
        assert!(!sujo.exists() && !sujo.is_dir(), "nenhum dos dois lados toca o disco");

        // A recusa da guarda vem antes de olhar se o alvo existe: trocado o nome
        // de um arquivo do próprio projeto, o motivo não é ele não estar lá.
        let renomeado = renomear(&pastas, &pedido, "outro.txt").err().expect("renomear dentro recusa");
        assert_eq!(renomeado.to_string(), recusa);
        let sumido = apagar(&pastas, &pedido, true).err().expect("apagar dentro recusa");
        assert_eq!(sumido.to_string(), recusa);
        assert!(repo.join("src-tauri/Cargo.toml").is_file(), "o checkout tem de continuar inteiro");
        std::fs::remove_file(&sujo).ok();
    }

    fn novo_na_arvore(obras: &Path) -> Novo {
        Novo { pasta: obras.display().to_string(), nome: "aether-guarda-arvore.txt".into() }
    }
}
