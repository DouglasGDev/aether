//! O projeto aberto na IDE, e a sessão de abas que o acompanha.
//!
//! Um IDE sem memória do que estava aberto é um visualizador de arquivos. Por
//! isto aqui mora em JSON, ao lado do `pastas.json`: a raiz do projeto, as
//! últimas pastas abertas e as abas que estavam na tela quando o aplicativo
//! fechou. Nada aqui é autorização — a autorização é a `Pastas`; este arquivo
//! só lembra onde o dono estava.

use crate::idiomas::tr;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::agora_ms;

/// Quantos projetos a lista de recentes guarda. Mais que isto é um menu que
/// ninguém rola; menos que isto faz o dono perder a pasta em que trabalha.
const TETO_RECENTES: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recente {
    pub caminho: PathBuf,
    /// Último instante em que este projeto foi aberto, em milissegundos.
    pub aberto: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Projeto {
    /// A raiz do projeto aberto agora. `None` é a IDE vazia — o aplicativo
    /// continua sendo assistente, só não tem projeto.
    #[serde(default)]
    pub raiz: Option<PathBuf>,
    /// Os arquivos abertos em aba, na ordem em que foram abertos.
    #[serde(default)]
    pub abertas: Vec<PathBuf>,
    /// A aba selecionada. `None` quando não há aba nenhuma.
    #[serde(default)]
    pub ativa: Option<PathBuf>,
    #[serde(default)]
    pub recentes: Vec<Recente>,
}

impl Projeto {
    /// Ler o estado da IDE. Arquivo ausente é IDE vazia, não erro: é a
    /// primeira vez do dono. Já um JSON corrompido é dito em voz alta — calar
    /// sobre ele significaria reescrever por cima a sessão de alguém.
    pub fn carregar(caminho: &Path) -> Result<Self> {
        let texto = match std::fs::read_to_string(caminho) {
            Ok(texto) => texto,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => {
                return Err(e).with_context(|| {
                    tr("erros.falhaLerPastas", &[("caminho", &caminho.display().to_string())])
                });
            }
        };
        let projeto: Self = serde_json::from_str(&texto).with_context(|| {
            tr("ide.erroInvalido", &[("caminho", &caminho.display().to_string())])
        })?;
        Ok(projeto)
    }

    /// Grava por temporário e renomeia, a mesma regra de `Pastas::salvar`: uma
    /// queda no meio da gravação não deixa um JSON pela metade que a próxima
    /// abertura teria de adivinhar.
    pub fn salvar(&self, caminho: &Path) -> Result<()> {
        if let Some(pai) = caminho.parent() {
            std::fs::create_dir_all(pai).map_err(|e| {
                anyhow::anyhow!(tr(
                    "erros.falhaCriarPasta",
                    &[("caminho", &pai.display().to_string()), ("detalhe", &e.to_string())]
                ))
            })?;
        }
        let texto = serde_json::to_string_pretty(self)
            .map_err(|e| anyhow::anyhow!(tr("ide.erroSalvar", &[("detalhe", &e.to_string())])))?;
        let temporario = caminho.with_extension("json.tmp");
        std::fs::write(&temporario, texto).with_context(|| {
            tr("erros.falhaEscreverConfig", &[("caminho", &temporario.display().to_string())])
        })?;
        std::fs::rename(&temporario, caminho).with_context(|| {
            tr("erros.falhaSubstituirConfig", &[("caminho", &caminho.display().to_string())])
        })?;
        Ok(())
    }

    /// Abre um projeto já canonicalizado. A antiga raiz sai das abas: as abas
    /// são do projeto, e uma aba apontando para fora do projeto aberto é a
    /// IDE mentindo sobre onde o dono está.
    pub fn abrir(&mut self, raiz: PathBuf) {
        if self.raiz.as_deref() != Some(raiz.as_path()) {
            self.abertas.clear();
            self.ativa = None;
        }
        self.raiz = Some(raiz.clone());
        self.registra_recente(raiz);
    }

    pub fn fechar(&mut self) {
        self.raiz = None;
        self.abertas.clear();
        self.ativa = None;
    }

    /// Anota que um projeto foi visto agora, sem duplicá-lo na lista.
    fn registra_recente(&mut self, raiz: PathBuf) {
        self.recentes.retain(|r| r.caminho != raiz);
        self.recentes.insert(0, Recente { caminho: raiz, aberto: agora_ms() });
        self.recentes.truncate(TETO_RECENTES);
    }

    pub fn aberto(&self) -> bool {
        self.raiz.is_some()
    }

    /// O nome do projeto, para a barra de título: a última peça da raiz.
    pub fn nome(&self) -> Option<String> {
        let raiz = self.raiz.as_ref()?;
        raiz.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| Some(raiz.to_string_lossy().into_owned()))
    }

    /// Abre uma aba: se já estava aberta, vira a ativa sem duplicar.
    pub fn aba(&mut self, caminho: PathBuf) {
        if !self.abertas.contains(&caminho) {
            if self.abertas.len() >= TETO_ABERTAS {
                // A mais antiga sai pela frente, nunca pela esquerda: quem está
                // sendo lido é o fim da lista, e soltar a ponta jogaria fora a
                // aba que o dono acabou de abrir.
                self.abertas.remove(0);
            }
            self.abertas.push(caminho.clone());
        }
        self.ativa = Some(caminho);
    }

    /// Fecha uma aba e escolhe a vizinha, como qualquer editor faz: o dono não
    /// deve cair em IDE vazia por fechar a aba do meio.
    pub fn fechar_aba(&mut self, caminho: &Path) {
        let Some(posicao) = self.abertas.iter().position(|c| c == caminho) else {
            return;
        };
        self.abertas.remove(posicao);
        if self.ativa.as_deref() == Some(caminho) {
            let vizinha = self
                .abertas
                .get(posicao)
                .or_else(|| posicao.checked_sub(1).and_then(|i| self.abertas.get(i)))
                .cloned();
            self.ativa = vizinha;
        }
    }

    /// Renomeia uma aba que mudou de nome na árvore, sem fechá-la.
    pub fn trocar_aba(&mut self, antes: &Path, depois: PathBuf) {
        for aba in self.abertas.iter_mut() {
            if aba == antes {
                *aba = depois.clone();
            }
        }
        if self.ativa.as_deref() == Some(antes) {
            self.ativa = Some(depois);
        }
    }

    pub fn ativa(&self) -> Option<&Path> {
        self.ativa.as_deref()
    }
}

/// Teto de abas vivas. O número é o de uma janela que ainda se lê de um olhar;
/// passar disto é o editor guardando arquivos que o dono não está vendo.
pub const TETO_ABERTAS: usize = 24;

#[cfg(test)]
mod testes {
    use super::*;

    fn pasta_de_teste(nome: &str) -> PathBuf {
        let mut raiz = std::env::temp_dir();
        let mut nome = nome.to_string();
        nome.push('-');
        nome.push_str(&crate::ide::agora_ms().to_string());
        raiz.push(nome);
        std::fs::create_dir_all(&raiz).unwrap();
        raiz
    }

    #[test]
    fn abrir_uma_pasta_vira_o_projeto_e_o_primeiro_recente() {
        let mut projeto = Projeto::default();
        projeto.abrir(PathBuf::from(r"C:\projetos\um"));
        assert_eq!(projeto.nome().as_deref(), Some("um"));
        assert_eq!(projeto.recentes.len(), 1);

        projeto.abrir(PathBuf::from(r"C:\projetos\dois"));
        // O mais recente vai à frente, e o anterior não some: é a lista de
        // onde o dono esteve.
        assert_eq!(projeto.recentes[0].caminho, PathBuf::from(r"C:\projetos\dois"));
        assert_eq!(projeto.recentes.len(), 2);

        // Reabrir o mesmo não cria linha duplicada na lista.
        projeto.abrir(PathBuf::from(r"C:\projetos\um"));
        assert_eq!(projeto.recentes.len(), 2);
        assert_eq!(projeto.recentes[0].caminho, PathBuf::from(r"C:\projetos\um"));
    }

    #[test]
    fn trocar_de_projeto_esvazia_as_abas() {
        let mut projeto = Projeto::default();
        projeto.abrir(PathBuf::from(r"C:\a"));
        projeto.aba(PathBuf::from(r"C:\a\src\lib.rs"));
        assert_eq!(projeto.abertas.len(), 1);

        projeto.abrir(PathBuf::from(r"C:\b"));
        assert!(projeto.abertas.is_empty(), "aba do projeto anterior não pode ficar aberta no novo");
        assert_eq!(projeto.ativa, None);
    }

    #[test]
    fn fechar_aba_passa_a_vizinha_para_frente() {
        let mut projeto = Projeto::default();
        for nome in ["um", "dois", "tres"] {
            projeto.aba(PathBuf::from(format!(r"C:\p\{nome}.rs")));
        }
        assert_eq!(projeto.abertas.len(), 3);

        projeto.fechar_aba(Path::new(r"C:\p\dois.rs"));
        assert_eq!(projeto.abertas.len(), 2);
        // A ativa era `dois`, que saiu: a que estava depois assume.
        assert_eq!(projeto.ativa().unwrap(), Path::new(r"C:\p\tres.rs"));

        // Fechar a última não deixa uma ativa apontando para o nada.
        projeto.fechar_aba(Path::new(r"C:\p\tres.rs"));
        projeto.fechar_aba(Path::new(r"C:\p\um.rs"));
        assert_eq!(projeto.ativa, None);
        assert!(projeto.abertas.is_empty());
    }

    #[test]
    fn reabrir_a_mesma_aba_nao_duplica_e_a_deixa_ativa() {
        let mut projeto = Projeto::default();
        let a = PathBuf::from(r"C:\p\a.rs");
        let b = PathBuf::from(r"C:\p\b.rs");
        projeto.aba(a.clone());
        projeto.aba(b.clone());
        projeto.aba(a.clone());
        assert_eq!(projeto.abertas, vec![a.clone(), b]);
        assert_eq!(projeto.ativa(), Some(a.as_path()));
    }

    #[test]
    fn a_lista_de_abas_tem_teto_e_sai_pela_frente() {
        let mut projeto = Projeto::default();
        for i in 0..(TETO_ABERTAS + 5) {
            projeto.aba(PathBuf::from(format!(r"C:\p\{i}.rs")));
        }
        assert_eq!(projeto.abertas.len(), TETO_ABERTAS);
        // As primeiras caem; a última aberta, que é a que o dono lê, fica.
        assert_eq!(
            projeto.ativa().unwrap(),
            Path::new(&format!(r"C:\p\{}.rs", TETO_ABERTAS + 4))
        );
    }

    #[test]
    fn renomear_na_arvore_renomeia_a_aba() {
        let mut projeto = Projeto::default();
        projeto.aba(PathBuf::from(r"C:\p\velho.rs"));
        projeto.trocar_aba(Path::new(r"C:\p\velho.rs"), PathBuf::from(r"C:\p\novo.rs"));
        assert_eq!(projeto.abertas, vec![PathBuf::from(r"C:\p\novo.rs")]);
        assert_eq!(projeto.ativa().unwrap(), Path::new(r"C:\p\novo.rs"));
    }

    #[test]
    fn recentes_nao_passam_do_teto() {
        let mut projeto = Projeto::default();
        for i in 0..(TETO_RECENTES + 6) {
            projeto.abrir(PathBuf::from(format!(r"C:\p\{i}")));
        }
        assert_eq!(projeto.recentes.len(), TETO_RECENTES);
    }

    #[test]
    fn o_estado_sobrevive_a_um_vao_e_volta_pelo_disco() {
        let pasta = pasta_de_teste("aether-projeto");
        let arquivo = pasta.join("ide.json");

        // Ausente é IDE vazia, não erro: a primeira vez do dono.
        let vazio = Projeto::carregar(&arquivo).unwrap();
        assert!(!vazio.aberto());

        let mut projeto = Projeto::default();
        projeto.abrir(PathBuf::from(r"C:\p\meu"));
        projeto.aba(PathBuf::from(r"C:\p\meu\src\lib.rs"));
        projeto.salvar(&arquivo).unwrap();

        let lido = Projeto::carregar(&arquivo).unwrap();
        assert_eq!(lido.raiz, Some(PathBuf::from(r"C:\p\meu")));
        assert_eq!(lido.abertas.len(), 1);
        assert_eq!(lido.recentes.len(), 1);

        std::fs::remove_dir_all(&pasta).ok();
    }

    #[test]
    fn json_corrompido_e_dito_em_voz_alta() {
        let pasta = pasta_de_teste("aether-projeto-ruim");
        let arquivo = pasta.join("ide.json");
        std::fs::write(&arquivo, "{ isto não é json").unwrap();
        assert!(Projeto::carregar(&arquivo).is_err(), "calar sobre JSON torto reescreveria por cima");
        std::fs::remove_dir_all(&pasta).ok();
    }
}
