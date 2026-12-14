//! Git da IDE: status, diff e as mãos de sempre, pela CLI do sistema.
//!
//! Não há crate de libgit aqui de propósito: o `git` que o dono tem na máquina é
//! o que ele usa — com o `.gitconfig`, o credential helper e os hooks dele. Uma
//! biblioteca embutida reescreveria isso mal e mentiria sobre o repositório. Tudo
//! sai por argv, nunca por shell, e todo caminho passa pela raiz do projeto antes
//! de virar argumento.

use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

/// Uma linha do `git status --porcelain=v1 -z`: os dois códigos de estado e o
/// caminho, mais o caminho de origem quando o que houve foi uma renomeação.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mudanca {
    pub codigo: String,
    /// `I` no índice (encenado), `T` no trabalho, `?` ainda não rastreado.
    pub origem: char,
    pub caminho: String,
    /// O nome que a lista mostra: o fim do caminho.
    pub nome: String,
    /// O caminho de onde ele veio, quando `codigo` é `R` ou `C`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstadoGit {
    /// É repositório? A tela diz "isto não é um repositório" em vez de desenhar
    /// uma lista vazia, que é outra coisa.
    pub repo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ramo: Option<String>,
    /// O `HEAD` encurtado: o carimbo que a tela mostra ao lado do nome do ramo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cabeca: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub montante: Option<String>,
    pub adiante: usize,
    pub atras: usize,
    pub mudancas: Vec<Mudanca>,
    pub limpo: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fila {
    pub nome: String,
    pub atual: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remota: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub caminho: String,
    pub texto: String,
    /// Linhas `+` e `-`: é o número que a pessoa confere antes de commitar.
    pub somadas: usize,
    pub removidas: usize,
}

/// A saída crua de um `git`, com o código que ele devolveu.
pub struct Bruto {
    pub saida: String,
    pub erro: String,
    pub codigo: Option<i32>,
}

impl Bruto {
    pub fn deu_certo(&self) -> bool {
        self.codigo == Some(0)
    }
}

/// Roda `git` dentro do projeto. Sem shell: um caminho com `$` ou `;` é texto,
/// não comando. O stderr volta junto porque é ele que explica um commit recusado.
pub fn executar(raiz: &Path, args: &[&str]) -> anyhow::Result<Bruto> {
    let mut comando = Command::new("git");
    comando
        .current_dir(raiz)
        // `core.quotepath=false` é o que faz um arquivo com acento chegar escrito
        // na lista, e não como `\303\251`.
        .args(["-c", "core.quotepath=false", "--no-pager"])
        .args(args)
        .stdin(Stdio::null());
    let feito = comando.output().map_err(|falha| {
        anyhow::anyhow!("o git não rodou ({falha}) — instale o git ou ponha-o no PATH")
    })?;
    Ok(Bruto {
        saida: String::from_utf8_lossy(&feito.stdout).into_owned(),
        erro: String::from_utf8_lossy(&feito.stderr).into_owned(),
        codigo: feito.status.code(),
    })
}

fn nome_de(caminho: &str) -> String {
    caminho
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(caminho)
        .to_string()
}

/// O `--porcelain=v1 -z` é a única forma estável de ler um caminho com caractere
/// estranho: um registro por NUL, e uma renomeação traz o caminho velho logo
/// depois do novo — sem espaço nem aspas no meio.
pub fn ler_porcelain(bytes: &[u8]) -> Vec<Mudanca> {
    let mut saida = Vec::new();
    let mut partes = bytes.split(|b| *b == 0);
    while let Some(registro) = partes.next() {
        if registro.len() < 4 {
            continue;
        }
        let texto = String::from_utf8_lossy(registro).into_owned();
        // O cabeçalho de ramo (`## main...origin/main`, ou o `# branch.*` da
        // forma -z) não é mudança de arquivo.
        if texto.starts_with('#') {
            continue;
        }
        let bytes = texto.as_bytes();
        let indice = bytes[0] as char;
        let trabalho = bytes[1] as char;
        // O byte 2 é o espaço que separa o código do caminho.
        let caminho = texto[3..].to_string();
        let codigo = format!("{indice}{trabalho}");
        // `R`/`C` são os dois estados que gastam um segundo campo no registro.
        let antigo = (indice == 'R' || indice == 'C' || trabalho == 'R' || trabalho == 'C')
            .then(|| partes.next().map(|velho| String::from_utf8_lossy(velho).into_owned()))
            .flatten();
        let origem = if trabalho == '?' {
            '?'
        } else if indice != ' ' {
            'I'
        } else {
            'T'
        };
        saida.push(Mudanca {
          codigo,
          origem,
          nome: nome_de(&caminho),
          antigo,
          caminho,
        });
    }
    saida
}

/// As duas formas pelas quais um ramo chega até aqui: o cabeçalho `-z` do
/// `status --branch` (git ≥ 2.11, quatro linhas `# branch.*`) e a linha humana
/// `## main...origin/main [ahead 1, behind 2]`.
pub fn ler_ramos(bytes: &[u8]) -> (Option<String>, Option<String>, usize, usize) {
    let texto = String::from_utf8_lossy(bytes).into_owned();
    let mut ramo = None;
    let mut montante = None;
    let mut adiante = 0usize;
    let mut atras = 0usize;
    // Com `-z` o git separa os registros por NUL, não por quebra de linha: ler o
    // bloco só por linhas faria o nome do ramo engolir todo o status atrás dele.
    for linha in texto.split(['\n', '\0']) {
        let linha = linha.trim_end_matches('\r');
        if let Some(nome) = linha.strip_prefix("# branch.head ") {
            if nome != "(detached)" {
                ramo = Some(nome.to_string());
            }
        } else if let Some(up) = linha.strip_prefix("# branch.upstream ") {
            montante = Some(up.to_string());
        } else if let Some(ab) = linha.strip_prefix("# branch.ab ") {
            // O formato é fixo: `+NUL` seguido de `-NUL`, separados por espaço.
            let mut pedacos = ab.split(' ');
            adiante = pedacos.next().and_then(numero).unwrap_or(0);
            atras = pedacos.next().and_then(numero).unwrap_or(0);
        } else if let Some(cabeca) = linha.strip_prefix("## ") {
            let cabeca = cabeca.trim_end();
            let (nome, resto) = match cabeca.find("...") {
                Some(corte) => (&cabeca[..corte], Some(&cabeca[corte + 3..])),
                None => (cabeca, None),
            };
            let nome = nome.trim_end_matches([' ', ':']);
            if !nome.is_empty() {
                ramo = Some(nome.to_string());
            }
            if let Some(resto) = resto {
                montante = resto
                    .split(' ')
                    .next()
                    .filter(|v| !v.is_empty())
                    .map(|v| v.to_string());
                if let Some(corte) = resto.find("ahead") {
                    adiante = numero(&resto[corte + 5..]).unwrap_or(0);
                }
                if let Some(corte) = resto.find("behind") {
                    atras = numero(&resto[corte + 6..]).unwrap_or(0);
                }
            }
        }
    }
    (ramo, montante, adiante, atras)
}

fn numero(texto: &str) -> Option<usize> {
    texto
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}

/// O estado do projeto numa chamada: a tela pinta isto e pronto.
pub fn estado(raiz: &Path) -> anyhow::Result<EstadoGit> {
    let dentro = executar(raiz, &["rev-parse", "--is-inside-work-tree"])?;
    if !dentro.deu_certo() || dentro.saida.trim() != "true" {
        return Ok(EstadoGit {
            repo: false,
            ramo: None,
            cabeca: None,
            montante: None,
            adiante: 0,
            atras: 0,
            mudancas: Vec::new(),
            limpo: false,
        });
    }
    let fotografia = executar(
        raiz,
        &["status", "--porcelain=v1", "-z", "--branch", "--untracked-files=all"],
    )?;
    let cabeca = executar(raiz, &["rev-parse", "--short", "HEAD"]);
    let (ramo, montante, adiante, atras) = ler_ramos(fotografia.saida.as_bytes());
    let mudancas = ler_porcelain(fotografia.saida.as_bytes());
    Ok(EstadoGit {
        cabeca: cabeca
            .ok()
            .filter(|b| b.deu_certo())
            .map(|b| b.saida.trim().to_string()),
        repo: true,
        ramo,
        montante,
        adiante,
        atras,
        limpo: fotografia.deu_certo() && mudancas.is_empty(),
        mudancas,
    })
}

/// As filas locais, com a que está no gancho marcada. `%09` é tab: o nome do
/// ramo não pode ser dividido por um espaço que ele talvez contenha.
pub fn filas(raiz: &Path) -> anyhow::Result<Vec<Fila>> {
    let atual = executar(raiz, &["rev-parse", "--abbrev-ref", "HEAD"])?
        .saida
        .trim()
        .to_string();
    let feito = executar(
        raiz,
        &["for-each-ref", "--format=%(refname)%09%(upstream)", "refs/heads"],
    )?;
    let mut saida = Vec::new();
    for linha in feito.saida.lines() {
        let (refname, montante) = match linha.split_once('\t') {
            Some((de, para)) => (de, para),
            None => (linha, ""),
        };
        let nome = refname.strip_prefix("refs/heads/").unwrap_or(refname);
        if nome.is_empty() {
            continue;
        }
        saida.push(Fila {
            remota: (!montante.trim().is_empty()).then(|| montante.trim().to_string()),
            atual: nome == atual,
            nome: nome.to_string(),
        });
    }
    Ok(saida)
}

/// Um diff para a tela. `encenado` pede `--cached`. Um arquivo que nunca entrou
/// na árvore não tem com o que comparar: ele é o que o git mostraria contra
/// `/dev/null` — tudo somado, nada removido.
pub fn diff(raiz: &Path, caminho: &str, encenado: bool) -> anyhow::Result<Diff> {
    let mut args: Vec<&str> = vec!["diff", "--unified=3"];
    if encenado {
        args.push("--cached");
    }
    args.extend(["--", caminho]);
    let feito = executar(raiz, &args)?;
    let texto = if !feito.saida.trim().is_empty() {
        feito.saida.clone()
    } else if !encenado && !esta_na_arvore(raiz, caminho)? {
        novo_como_diff(raiz, caminho)?
    } else {
        feito.saida.clone()
    };
    let (somadas, removidas) = contar_linhas(&texto);
    Ok(Diff {
        caminho: caminho.to_string(),
        texto,
        somadas,
        removidas,
    })
}

fn esta_na_arvore(raiz: &Path, caminho: &str) -> anyhow::Result<bool> {
    Ok(executar(raiz, &["ls-files", "--error-unmatch", "--", caminho])?.deu_certo())
}

/// O lado de lá do diff que a aba desenha: o arquivo como o git o tem.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub caminho: String,
    pub conteudo: String,
    /// `false` quando o arquivo ainda não entrou na árvore. Um novo é novo — a
    /// tela desenha o lado de lá vazio porque ele é vazio, não porque falhou.
    pub presente: bool,
    /// Bytes com `\0` não são texto e não têm diff de duas colunas.
    pub binario: bool,
}

/// A resposta de um `git show` lida em voz alta: saiu algo, não havia nada, ou
/// havia bytes que nenhuma coluna mostra.
fn ler_show(feito: &Bruto, caminho: &str) -> Original {
    if !feito.deu_certo() {
        // `does not exist` é o novo arquivo; o resto (repo sem commit, caminho
        // esquisito) também cai aqui porque a tela só precisa saber que o lado
        // de lá não existe.
        let _ = feito.erro;
        return Original { caminho: caminho.to_string(), conteudo: String::new(), presente: false, binario: false };
    }
    let binario = feito.saida.contains('\0');
    Original {
        caminho: caminho.to_string(),
        conteudo: if binario { String::new() } else { feito.saida.clone() },
        presente: true,
        binario,
    }
}

/// De onde o git tira o lado de lá de uma coluna. Não é o `encenado` do diff:
/// `git diff` compara índice e trabalho, `git diff --cached` compara cabeça e
/// índice — as duas colunas precisam nomer o lado que mostram, senão a tela
/// desenha um par que nenhum comando do git imprimiu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// `HEAD:caminho` — o último commit.
    Cabeca,
    /// `:caminho` — o índice, o que está encenado.
    Indice,
}

/// O conteúdo que o git tem deste arquivo numa base dada. Sem shell, com o
/// caminho já contido.
pub fn original(raiz: &Path, caminho: &str, base: Base) -> anyhow::Result<Original> {
    if caminho.starts_with('-') {
        anyhow::bail!("`{caminho}` não é um caminho");
    }
    let alvo = format!("{}{}", match base {
        Base::Cabeca => "HEAD:",
        Base::Indice => ":",
    }, caminho);
    let feito = executar(raiz, &["show", &alvo])?;
    Ok(ler_show(&feito, caminho))
}

fn novo_como_diff(raiz: &Path, caminho: &str) -> anyhow::Result<String> {
    let lido = std::fs::read_to_string(raiz.join(caminho));
    let texto = match lido {
        Ok(texto) => texto,
        // Binário ou ilegível: sem diff para desenhar, e a tela diz isso com o
        // corpo vazio em vez de inventar linhas.
        Err(_) => return Ok(String::new()),
    };
    let linhas: Vec<&str> = texto.split('\n').collect();
    let corte = *linhas.last().unwrap_or(&"");
    let corpo = if corte.is_empty() { &linhas[..linhas.len().saturating_sub(1)] } else { &linhas[..] };
    let somadas = corpo
        .iter()
        .map(|l| format!("+{l}\n"))
        .collect::<String>();
    Ok(format!(
        "--- /dev/null\n+++ b/{caminho}\n@@ -0,0 +1,{} @@\n{somadas}",
        corpo.len()
    ))
}

/// Os cabeçalhos `+++`/`---` também começam com sinal: ficam fora da conta.
pub fn contar_linhas(texto: &str) -> (usize, usize) {
    let mut somadas = 0usize;
    let mut removidas = 0usize;
    for linha in texto.lines() {
        if linha.starts_with("+++") || linha.starts_with("---") {
            continue;
        }
        if linha.starts_with('+') {
            somadas += 1;
        } else if linha.starts_with('-') {
            removidas += 1;
        }
    }
    (somadas, removidas)
}

/// As mãos que a tela oferece. Uma enum fechada: não existe "roda qualquer
/// string" daqui, e é isso que impede a frente de chamar um `clean -fdx` que o
/// dono não pediu.
#[derive(Debug, Clone, PartialEq)]
pub enum Acao {
    Encenapar(Vec<String>),
    Desencenapar(Vec<String>),
    Comitar { mensagem: String },
    Descartar(Vec<String>),
    Trocar { nome: String, criar: bool },
    Trazer,
    Puxar,
    Empurrar,
}

impl Acao {
    /// Os argv crus da ação — o que seria executado, dito antes de executar,
    /// para o teste poder conferir sem encostar num repositório.
    pub fn argv(&self) -> Vec<String> {
        match self {
            Acao::Encenapar(caminhos) => {
                let mut v = vec!["add".to_string(), "--".to_string()];
                v.extend(caminhos.iter().cloned());
                v
            }
            Acao::Desencenapar(caminhos) => {
                let mut v = vec!["restore".to_string(), "--staged".to_string(), "--".to_string()];
                v.extend(caminhos.iter().cloned());
                v
            }
            Acao::Comitar { mensagem } => vec!["commit".to_string(), "-m".to_string(), mensagem.clone()],
            Acao::Descartar(caminhos) => {
                let mut v = vec![
                    "restore".to_string(),
                    "--source=HEAD".to_string(),
                    "--".to_string(),
                ];
                v.extend(caminhos.iter().cloned());
                v
            }
            Acao::Trocar { nome, criar } => {
                if *criar {
                    vec!["switch".to_string(), "-c".to_string(), nome.clone()]
                } else {
                    vec!["switch".to_string(), nome.clone()]
                }
            }
            Acao::Trazer => vec!["fetch".to_string()],
            Acao::Puxar => vec!["pull".to_string()],
            Acao::Empurrar => vec!["push".to_string()],
        }
    }
}

/// Roda a ação. O stderr do git é o que a tela mostra quando algo recusa — uma
/// mensagem vazia, um ramo que já existe, um push sem permissão.
pub fn agir(raiz: &Path, acao: &Acao) -> anyhow::Result<String> {
    let argv = acao.argv();
    let referencias: Vec<&str> = argv.iter().map(String::as_str).collect();
    let feito = executar(raiz, &referencias)?;
    if !feito.deu_certo() {
        let motivo = feito.erro.trim();
        anyhow::bail!(
            "{}",
            if motivo.is_empty() {
                format!("o git saiu com código {}", feito.codigo.unwrap_or(-1))
            } else {
                motivo.to_string()
            }
        );
    }
    Ok(feito.saida.trim().to_string())
}

/// Um caminho que a frente mandou, visto de dentro do projeto. Fora dele, a
/// resposta é recusa: `git -- ../Windows` não roda.
pub fn dentro_do_projeto(raiz: &Path, pedido: &str) -> anyhow::Result<String> {
    let base = raiz
        .canonicalize()
        .map_err(|_| anyhow::anyhow!("a raiz do projeto não existe"))?;
    let cru = Path::new(pedido);
    let alvo = if cru.is_absolute() {
        cru.to_path_buf()
    } else {
        base.join(cru)
    };
    let resolvido = alvo.canonicalize().unwrap_or(alvo);
    if !resolvido.starts_with(&base) {
        anyhow::bail!("`{pedido}` está fora do projeto aberto");
    }
    Ok(resolvido
        .strip_prefix(&base)
        .map(|relativo| relativo.display().to_string().replace('\\', "/"))
        .unwrap_or_default())
}

#[cfg(test)]
mod testes {
    use super::*;

    fn z(partes: &[&str]) -> Vec<u8> {
        let mut saida = Vec::new();
        for parte in partes {
            saida.extend(parte.as_bytes());
            saida.push(0);
        }
        saida
    }

    #[test]
    fn porcelain_lê_os_três_estados() {
        let mudancas = ler_porcelain(&z(&[" M src/lib.rs", "?? scratch/nota.md", "A  novo.rs"]));
        assert_eq!(mudancas.len(), 3);
        assert_eq!(mudancas[0].caminho, "src/lib.rs");
        assert_eq!(mudancas[0].codigo, " M");
        assert_eq!(mudancas[0].origem, 'T');
        assert_eq!(mudancas[0].nome, "lib.rs");
        assert_eq!(mudancas[1].origem, '?');
        assert_eq!(mudancas[2].origem, 'I');
    }

    #[test]
    fn show_que_falhou_não_inventa_o_lado_de_lá() {
        let bruto =
            Bruto { saida: String::new(), erro: "fatal: path 'novo.rs' does not exist".into(), codigo: Some(128) };
        let lido = ler_show(&bruto, "novo.rs");
        assert!(!lido.presente, "sem commit com esse caminho é arquivo novo");
        assert!(lido.conteudo.is_empty());
        assert!(!lido.binario);
    }

    #[test]
    fn show_com_nulo_é_binário_e_não_vira_coluna() {
        let bruto = Bruto { saida: "ab\0cd".into(), erro: String::new(), codigo: Some(0) };
        let lido = ler_show(&bruto, "logo.png");
        assert!(lido.presente, "o arquivo está na árvore; o que não existe é diff");
        assert!(lido.binario);
        assert_eq!(lido.conteudo, "", "nenhuma coluna recebe caracteres de controle");
    }

    #[test]
    fn show_de_texto_volé_inteiro() {
        let bruto = Bruto { saida: "let x = 1\n".into(), erro: String::new(), codigo: Some(0) };
        let lido = ler_show(&bruto, "a.ts");
        assert_eq!((lido.presente, lido.binario, lido.conteudo.as_str()), (true, false, "let x = 1\n"));
    }

    #[test]
    fn caminho_que_parece_opção_não_rola() {
        // A recusa é antes de qualquer `git`: um `-c` vindo da tela seria um
        // argumento, não um arquivo, e o teste prova que ele não chega lá.
        let recusa = original(std::path::Path::new("."), "--output=/tmp/pwn", Base::Cabeca);
        assert!(recusa.is_err(), "traço na frente é opção");
    }

    #[test]
    fn renomeação_vem_nova_e_traz_a_velha() {
        // O git põe o destino primeiro e a origem no campo extra: se a tela
        // listar o nome velho, o clique abre um arquivo que não existe.
        let mudancas = ler_porcelain(&z(&["R  src/novo.rs", "src/velho.rs"]));
        assert_eq!(mudancas.len(), 1, "o caminho antigo não vira uma segunda linha");
        assert_eq!(mudancas[0].caminho, "src/novo.rs");
        assert_eq!(mudancas[0].nome, "novo.rs");
        assert_eq!(mudancas[0].antigo.as_deref(), Some("src/velho.rs"));
    }

    #[test]
    fn cópia_também_gasta_o_segundo_campo() {
        let mudancas = ler_porcelain(&z(&["A  a.rs", "b.rs"]));
        assert_eq!(mudancas[0].antigo, None, "A não é estado de cópia");
        let copias = ler_porcelain(&z(&["C  a.rs", "b.rs"]));
        assert_eq!(copias[0].antigo.as_deref(), Some("b.rs"));
    }

    #[test]
    fn porcelain_ignora_o_cabeçalho() {
        let mudancas = ler_porcelain(&z(&["## main...origin/main", " M a.rs"]));
        assert_eq!(mudancas.len(), 1);
        assert_eq!(mudancas[0].caminho, "a.rs");
    }

    #[test]
    fn repo_limpo_devolve_lista_vazia() {
        assert!(ler_porcelain(&[]).is_empty());
        assert!(ler_porcelain(&z(&[""])).is_empty());
        assert!(ler_porcelain(&z(&["## main"])).is_empty());
    }

    #[test]
    fn ramo_vem_do_cabeçalho_z() {
        let (ramo, montante, adiante, atras) = ler_ramos(&z(&[
            "# branch.oid 1a2b3c4",
            "# branch.head feature/ide",
            "# branch.upstream origin/feature/ide",
            "# branch.ab +3 -1",
            " M a.rs",
        ]));
        assert_eq!(ramo.as_deref(), Some("feature/ide"));
        assert_eq!(montante.as_deref(), Some("origin/feature/ide"));
        assert_eq!((adiante, atras), (3, 1));
    }

    #[test]
    fn ramo_vem_da_forma_humana() {
        let (ramo, montante, adiante, atras) =
            ler_ramos("## main...origin/main [ahead 12, behind 4]\n M a.rs\n".as_bytes());
        assert_eq!(ramo.as_deref(), Some("main"));
        assert_eq!(montante.as_deref(), Some("origin/main"));
        assert_eq!((adiante, atras), (12, 4));
    }

    #[test]
    fn ramo_novo_sem_montante_nao_inventa_nada() {
        let (ramo, montante, adiante, atras) = ler_ramos("## sem-remoto\n".as_bytes());
        assert_eq!(ramo.as_deref(), Some("sem-remoto"));
        assert_eq!(montante, None);
        assert_eq!((adiante, atras), (0, 0));
    }

    #[test]
    fn detached_nao_inventa_um_ramo() {
        let (ramo, _, _, _) = ler_ramos(&z(&["# branch.oid 1a2b", "# branch.head (detached)"]));
        assert_eq!(ramo, None);
    }

    #[test]
    fn contar_nao_confunde_cabeçalho_com_conteúdo() {
        let texto = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-velho\n+novo\n+outro\n";
        assert_eq!(contar_linhas(texto), (2, 1));
    }

    #[test]
    fn ação_nunca_passa_por_shell() {
        // Um `;` na mensagem de commit é texto: a argv tem três entradas e o
        // ponto-e-vírgula está inteiro dentro da terceira.
        let argv = Acao::Comitar { mensagem: "x; rm -rf /".to_string() }.argv();
        assert_eq!(argv, vec!["commit", "-m", "x; rm -rf /"]);
    }

    #[test]
    fn caminhos_sempre_depois_do_traço_traço() {
        // Um arquivo chamado `-C` não pode virar opção do git.
        assert_eq!(Acao::Encenapar(vec!["-C".to_string()]).argv(), vec!["add", "--", "-C"]);
        assert_eq!(
            Acao::Descartar(vec!["a.rs".to_string()]).argv(),
            vec!["restore", "--source=HEAD", "--", "a.rs"]
        );
    }

    #[test]
    fn trocar_de_ramo_cria_ou_muda() {
        assert_eq!(Acao::Trocar { nome: "x".into(), criar: true }.argv(), vec!["switch", "-c", "x"]);
        assert_eq!(Acao::Trocar { nome: "x".into(), criar: false }.argv(), vec!["switch", "x"]);
    }

    #[test]
    fn um_arquivo_novo_entra_todo_somado() {
        let raiz = std::env::temp_dir().join("ide-git-novo");
        std::fs::create_dir_all(&raiz).unwrap();
        std::fs::write(raiz.join("novo.txt"), "um\ndois\n").unwrap();
        let texto = novo_como_diff(&raiz, "novo.txt").unwrap();
        assert_eq!(contar_linhas(&texto), (2, 0), "{texto}");
        assert!(texto.starts_with("--- /dev/null"));
        // Sem o último segmento vazio o contador diria que há três linhas.
        assert!(!texto.ends_with("\n+\n"));
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn caminho_fora_da_raiz_e_recusado() {
        let raiz = std::env::temp_dir().join("ide-git-raiz");
        std::fs::create_dir_all(raiz.join("sub")).unwrap();
        let dentro = dentro_do_projeto(&raiz, "sub").unwrap();
        assert!(dentro.replace('\\', "/").ends_with("sub"), "{dentro}");
        assert!(dentro_do_projeto(&raiz, "..").is_err(), "escapar da raiz não vira argumento");
        assert!(dentro_do_projeto(&raiz, "sub/../..").is_err());
        std::fs::remove_dir_all(&raiz).ok();
    }

    #[test]
    fn git_real_roda_e_a_tela_lê_o_que_ele_fez() {
        // A CLI do sistema é a dependência. Sem ela, a tela tem de dizer isso —
        // um repositório vazio desenhado seria a mentira mais cara do painel.
        let raiz = std::env::temp_dir().join("ide-git-real");
        std::fs::remove_dir_all(&raiz).ok();
        std::fs::create_dir_all(&raiz).unwrap();
        if executar(&raiz, &["init", "-q"]).is_err() {
            std::fs::remove_dir_all(&raiz).ok();
            return;
        }
        std::fs::write(raiz.join("a.txt"), "1\n").unwrap();
        agir(&raiz, &Acao::Encenapar(vec!["a.txt".to_string()])).unwrap();
        // A identidade mora no repositório de teste: sem ela o `commit` recusa
        // pela razão certa, e a recusa não é o que este teste quer medir.
        executar(&raiz, &["config", "user.email", "teste@aether"]).unwrap();
        executar(&raiz, &["config", "user.name", "teste"]).unwrap();

        let antes = estado(&raiz).unwrap();
        assert!(antes.repo);
        assert!(!antes.limpo);
        assert_eq!(antes.mudancas.len(), 1, "{:?}", antes.mudancas);
        assert_eq!(antes.mudancas[0].origem, 'I');

        let encenado = diff(&raiz, "a.txt", true).unwrap();
        assert_eq!((encenado.somadas, encenado.removidas), (1, 0), "{}", encenado.texto);

        agir(
            &raiz,
            &Acao::Comitar { mensagem: "nasci\n\nassinado por teste".to_string() },
        )
        .unwrap();

        let depois = estado(&raiz).unwrap();
        assert!(depois.limpo, "{:?}", depois.mudancas);
        assert!(depois.cabeca.is_some());
        assert_eq!(depois.adiante, 0);

        std::fs::write(raiz.join("a.txt"), "2\n").unwrap();
        let sujo = estado(&raiz).unwrap();
        assert_eq!(sujo.mudancas[0].codigo, " M");

        std::fs::write(raiz.join("novo.txt"), "x\n").unwrap();
        let com_novo = estado(&raiz).unwrap();
        assert!(com_novo.mudancas.iter().any(|m| m.origem == '?'));
        let novo = diff(&raiz, "novo.txt", false).unwrap();
        assert_eq!((novo.somadas, novo.removidas), (1, 0), "{}", novo.texto);

        // As duas colunas da aba pedem cada base pelo nome: a cabeça guarda o
        // commit, o índice guarda o que foi encenado, e um arquivo novo não tem
        // nenhuma das duas. Trocar uma pela outra desenha um diff que nenhum
        // `git diff` imprimiu.
        let cabeca = original(&raiz, "a.txt", Base::Cabeca).unwrap();
        assert!(cabeca.presente && !cabeca.binario, "{cabeca:?}");
        assert_eq!(cabeca.conteudo, "1\n", "a cabeça guarda o commit, não o 2 do disco");
        let sem_passado = original(&raiz, "novo.txt", Base::Cabeca).unwrap();
        assert!(!sem_passado.presente, "{sem_passado:?}");
        let sem_indice = original(&raiz, "novo.txt", Base::Indice).unwrap();
        assert!(!sem_indice.presente, "não encenado não tem índice: {sem_indice:?}");

        agir(&raiz, &Acao::Encenapar(vec!["a.txt".to_string()])).unwrap();
        let indice = original(&raiz, "a.txt", Base::Indice).unwrap();
        assert_eq!(indice.conteudo, "2\n", "encenado é o índice, que já levou o 2");
        assert_eq!(
            original(&raiz, "a.txt", Base::Cabeca).unwrap().conteudo,
            "1\n",
            "a cabeça não se moveu com o encenar"
        );

        let r = filas(&raiz).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].atual);

        agir(&raiz, &Acao::Trocar { nome: "segunda".into(), criar: true }).unwrap();
        assert_eq!(estado(&raiz).unwrap().ramo.as_deref(), Some("segunda"));

        std::fs::remove_dir_all(&raiz).ok();
    }
}
