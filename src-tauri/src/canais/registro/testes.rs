//! Os testes do registro de canais.
//!
//! A régua da casa é que todo teste novo sai com a mutação que o faz falhar dita no
//! próprio comentário. Ela está aqui, uma linha do [`super`] por vez.
//!
//! O que **não** se prova neste arquivo é a primeira linha do bloco da conversa — o
//! objetivo do agente ligado ao canal. Ela vem de `agentes::objetivo_do`, que lê o
//! global `BANDO`; `BANDO` é privado, não tem setter, e preenchê-lo aqui escreveria
//! no bando que os outros testes do pacote leem: o teste passaria e estragaria os
//! vizinhos. As outras duas linhas saem do registro que o teste constrói, e são
//! delas que os testes falam.
//!
//! As raízes ficam separadas de propósito — `canais.json` num lugar, as conversas em
//! outro — para que «nenhuma conversa órfã» seja uma contagem de arquivo, não uma
//! inferência sobre o que o código deveria ter feito.

use super::*;
use anyhow::Error;

struct Casa {
    canais: Canais,
    conversas: Conversas,
    raiz: PathBuf,
    conversas_dir: PathBuf,
    caminho: PathBuf,
}

fn casa(nome: &str) -> Casa {
    let raiz = std::env::temp_dir().join(format!("aether-canais-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let conversas_dir = raiz.join("conversas");
    let caminho = raiz.join("canais.json");
    let canais = Canais::novo();
    canais.carregar(caminho.clone()).expect("abre o registro vazio");
    Casa {
        canais,
        conversas: Conversas::novo(conversas_dir.clone()),
        raiz,
        conversas_dir,
        caminho,
    }
}

fn porta(casa: &Casa, id: &str, ordem: &str) {
    casa.canais
        .criar(id, &format!("Porta {id}"), Tipo::Http, ordem)
        .expect("cria o canal");
}

/// Quantas conversas existem no disco, sem contar o índice. `Conversas` grava um
/// arquivo por conversa **e** um `indice.json` ao lado, então contar tudo daria um a
/// mais por conversa — e «uma conversa por chave, não uma por mensagem» só se lê com
/// o índice de fora da conta.
fn conversas_no_disco(pasta: &Path) -> usize {
    let Ok(entradas) = std::fs::read_dir(pasta) else { return 0 };
    entradas
        .flatten()
        .filter(|e| e.path().is_file() && e.file_name().to_string_lossy() != "indice.json")
        .count()
}

/// A recusa tem texto de verdade, não o caminho da chave. `tr` devolve a própria
/// chave quando o catálogo não tem o texto, e isso passa verde em qualquer
/// comparação de «deu erro» — foi assim que `erros.motorEnvenenado` entrou no código
/// sem texto em lugar nenhum. Aqui a palavra na mão é a prova.
fn recusa_tem_texto(erro: &Error) -> bool {
    let texto = erro.to_string();
    !texto.trim().is_empty() && !texto.starts_with("erros.") && !texto.starts_with("conversa.")
}

/// O id do canal é um slug, e a recusa é o que impede um id de virar caminho. Nada
/// neste módulo abre arquivo por canal, mas a regra é a dos vizinhos: um id que
/// atravessa a barra é um id que aponta para outro lugar.
///
/// Mutação: apagar `!id.contains(crate::connectors::meta::SEPARATOR)` da lista de
/// [`Canal::id_valido`] — `"a__b"` passa a ser slug e o primeiro laço falha.
#[test]
fn o_slug_recusa_o_que_nao_e_slug() {
    for mau in ["", " ", "a b", "Porta", "a/b", "a\\b", "a__b", "a.b", ".a", "porta\n"] {
        assert!(!Canal::id_valido(mau), "«{mau}» passou como slug");
    }
    for bom in ["porta", "porta-1", "porta_1", "a1", "0"] {
        assert!(Canal::id_valido(bom), "«{bom}» foi recusado sem motivo");
    }
}

/// Mutação: trocar `nome.trim().is_empty()` por `false` em [`Canais::criar`] — o canal
/// sem nome passa, e a tela passa a listar uma porta sem nome.
#[test]
fn criar_recusa_o_que_nao_pode_ser_canal() {
    let casa = casa("recusas");
    let sem_id = casa.canais.criar("", "Porta Alfa", Tipo::Http, "");
    assert!(sem_id.is_err(), "id vazio passou");
    assert!(recusa_tem_texto(&sem_id.unwrap_err()));

    let sem_nome = casa.canais.criar("porta", "   ", Tipo::Http, "");
    assert!(sem_nome.is_err(), "nome só de espaço passou");
    assert!(recusa_tem_texto(&sem_nome.unwrap_err()));

    porta(&casa, "porta", "");
    let duplicado = casa.canais.criar("porta", "Porta Beta", Tipo::Http, "");
    assert!(duplicado.is_err(), "id repetido passou");
    assert!(recusa_tem_texto(&duplicado.unwrap_err()));
    assert_eq!(casa.canais.estado().len(), 1, "a recusa deixou o segundo entrar");
}

/// Mutação: trocar o `None => bail!(...)` de [`Canais::remover`] por `None => Ok(())` —
/// remover o que não existe passa e a tela jura que apagou uma porta.
#[test]
fn remover_so_tira_o_que_esta_la() {
    let casa = casa("remover");
    porta(&casa, "alfa", "");
    porta(&casa, "bravo", "");

    let desconhecido = casa.canais.remover("ninguem");
    assert!(desconhecido.is_err(), "remover o que não existe passou");
    assert!(recusa_tem_texto(&desconhecido.unwrap_err()));
    assert_eq!(casa.canais.estado().len(), 2, "a recusa mexeu na lista");

    casa.canais.remover("alfa").expect("remove o que existe");
    let ids: Vec<String> = casa.canais.estado().iter().map(|c| c.id.clone()).collect();
    assert_eq!(ids, vec!["bravo".to_string()]);
}

/// O arquivo é a verdade depois de reiniciar: o que não volta no `canais.json` não
/// existe para a próxima execução, e uma porta que a pessoa ligou e um agente que
/// ela escolheu não podem se perder entre um `start.bat` e outro.
///
/// Mutação: fazer [`Canais::persistir`] devolver `Ok(())` sem gravar — a segunda
/// metade deste teste acha o registro vazio.
#[test]
fn o_registro_volta_do_arquivo() {
    let casa = casa("persistente");
    porta(&casa, "alfa", "responda curto");
    casa.canais
        .vincular_agente("alfa", Some("agente-x".to_string()))
        .expect("liga o agente");
    casa.canais.definir_ativo("alfa", false).expect("desliga");
    let sessao = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("nasce a sessão");
    casa.canais
        .definir_instrucoes_sessao("alfa", "pessoa-1", "não use lista")
        .expect("grava a instrução");

    let volta = Canais::novo();
    volta.carregar(casa.caminho.clone()).expect("lê de volta");
    let canal = volta.get("alfa").expect("o canal não voltou");
    assert_eq!(canal.nome, "Porta alfa");
    assert_eq!(canal.instrucoes, "responda curto");
    assert_eq!(canal.agente.as_deref(), Some("agente-x"));
    assert!(!canal.ativo);
    assert_eq!(canal.sessoes.len(), 1);
    assert_eq!(canal.sessoes[0].chave, "pessoa-1");
    assert_eq!(canal.sessoes[0].conversa, sessao.conversa, "a conversa é a mesma, não outra");
    assert_eq!(canal.sessoes[0].instrucoes, "não use lista");
}

/// Mutação: trocar `if persistencia.versao != 1` por `if false` em [`Canais::carregar`] —
/// um arquivo de uma build futura entra e os campos que não existem viram silenciosos.
#[test]
fn versao_que_nao_se_le_recusa() {
    let casa = casa("versao");
    std::fs::create_dir_all(&casa.raiz).expect("cria a raiz");
    std::fs::write(&casa.caminho, r#"{"versao":2,"canais":[]}"#).expect("escreve o arquivo");
    let erro = Canais::novo().carregar(casa.caminho.clone()).unwrap_err();
    assert!(recusa_tem_texto(&erro), "a recusa voltou como chave crua ou vazia: {erro}");
}

/// Um arquivo de canal interrompido no meio não pode deixar meia lista: a escrita é
/// temporário e troca atômica, como nos vizinhos.
///
/// Mutação: trocar `fs::rename` por `fs::write` direto em [`Canais::salvar_em`] — o
/// teste do round trip continua passando, mas o `.tmp` fica para trás, e é isso que
/// a segunda metade mede.
#[test]
fn a_escrita_nao_deixa_temporario_para_tras() {
    let casa = casa("atomico");
    porta(&casa, "alfa", "");
    assert!(casa.caminho.exists(), "o arquivo foi gravado");
    let temporario = casa.caminho.with_extension("json.tmp");
    assert!(!temporario.exists(), "sobrou um .tmp ao lado do arquivo");
}

/// Uma chave, uma sessão, uma conversa. Cada mensagem da mesma pessoa continua na
/// mesma conversa — é isso que «sessões descrevem conversas, não execuções» quer
/// dizer —, e duas pessoas no mesmo canal são duas sessões.
///
/// Mutação: apagar o `if let Some(ja) = canal.sessoes.iter().position(...)` de dentro
/// do `alterar` **e** o retorno antecipado do começo da função: aí cada mensagem da
/// mesma chave cria uma conversa e o histórico da pessoa se perde no meio do caminho.
/// As duas remoções juntas são a mutação porque sozinha nenhuma quebra este teste. O
/// retorno antecipado tem um segundo motivo — não reescrever o `canais.json` a cada
/// mensagem —, e esse só se veria contando escritas no disco, o que aqui não se conta.
#[test]
fn uma_chave_tem_uma_sessao_e_uma_conversa() {
    let casa = casa("chaves");
    porta(&casa, "alfa", "");

    let primeira = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("nasce a primeira");
    let segunda = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("reaproveita a mesma");
    assert_eq!(primeira.id, segunda.id, "a sessão é a mesma, não outra com id novo");
    assert_eq!(primeira.conversa, segunda.conversa);
    assert_eq!(casa.canais.estado()[0].sessoes, 1);
    assert_eq!(
        conversas_no_disco(&casa.conversas_dir),
        1,
        "uma conversa por chave, não uma por mensagem"
    );

    let estado = casa.conversas.estado();
    let ficha = estado.conversas
        .iter()
        .find(|f| f.id == primeira.conversa)
        .expect("a ficha da conversa está no índice");
    assert_eq!(ficha.titulo, "Porta alfa", "a conversa leva o nome do canal, não um título inventado");

    let outra = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-2")
        .expect("nasce a segunda");
    assert_ne!(outra.conversa, primeira.conversa, "chave diferente é conversa diferente");
    assert_eq!(casa.canais.estado()[0].sessoes, 2);
    assert_eq!(conversas_no_disco(&casa.conversas_dir), 2);
}

/// Um pedido a uma porta que não existe não deixa conversa para trás. A conversa é
/// criada dentro da troca, com o canal já conferido: fora dela, um pedido a um id
/// removido entre uma leitura e outra deixaria um arquivo sem dono a cada vez.
///
/// Mutação: mover o `conversas.criar_sem_ativar()` para antes do `alterar` — a ordem
/// que o arquivo teve antes — e a conversa órfã aparece na pasta.
#[test]
fn porta_desconhecida_nao_deixa_conversa_para_tras() {
    let casa = casa("orfao");
    let erro = casa.canais
        .sessao_da(&casa.conversas, "ninguem", "pessoa-1")
        .unwrap_err();
    assert!(recusa_tem_texto(&erro), "a recusa voltou crua: {erro}");
    assert_eq!(conversas_no_disco(&casa.conversas_dir), 0, "conversa sem dono no disco");
    assert_eq!(casa.canais.estado().len(), 0);
}

/// A chave vem do lado de fora, então é conferida na fronteira: vazia não é sessão,
/// e uma chave com barra não é identidade, é caminho.
///
/// Mutação: trocar `!chave.contains('/')` por `false` em [`Canal::chave_valida`] —
/// `"a/b"` passa e cria uma sessão cujo id atravessa a pasta.
#[test]
fn a_chave_da_sessao_e_conferida() {
    let casa = casa("chave");
    porta(&casa, "alfa", "");
    for mau in ["", "   ", "a/b", "a\\b"] {
        assert!(!Canal::chave_valida(mau), "«{mau}» passou como chave");
        let sessao = casa.canais.sessao_da(&casa.conversas, "alfa", mau);
        assert!(sessao.is_err(), "sessão com «{mau}» passou");
        assert!(recusa_tem_texto(&sessao.unwrap_err()));
        let instrucao = casa.canais.definir_instrucoes_sessao("alfa", mau, "texto");
        assert!(instrucao.is_err(), "instrução para «{mau}» passou");
    }
    assert_eq!(conversas_no_disco(&casa.conversas_dir), 0, "a recusa criou conversa");
}

/// Mutação: trocar o `ok_or_else` de [`Canais::definir_instrucoes_sessao`] por um
/// `or_default` que crie a sessão — aí uma instrução escrita para uma chave que nunca
/// mandou mensagem passa a valer, e a pessoa acredita ter falado com uma sessão.
#[test]
fn instrucao_de_sessao_inexistente_recusa() {
    let casa = casa("sessao");
    porta(&casa, "alfa", "");
    let erro = casa.canais
        .definir_instrucoes_sessao("alfa", "ninguem", "texto")
        .unwrap_err();
    assert!(recusa_tem_texto(&erro), "a recusa voltou crua: {erro}");
    let canal = casa.canais.get("alfa").expect("o canal continua lá");
    assert!(canal.sessoes.is_empty(), "a recusa criou uma sessão do nada");

    let canal_desconhecido = casa.canais
        .definir_instrucoes_sessao("ninguem", "pessoa-1", "texto")
        .unwrap_err();
    assert!(recusa_tem_texto(&canal_desconhecido));
}

/// O bloco que o modelo lê numa conversa de canal traz a ordem do canal e a instrução
/// da sessão, nessa ordem. As partes são derivadas da ficha, nunca copiadas para o
/// histórico — a mesma razão dita em `agentes::bloco_do`: uma cópia dentro do
/// histórico divergiria da ficha quando a pessoa muda o que passou.
///
/// Mutação: trocar a ordem dos dois `linhas.push` de [`Canais::bloco_da_conversa`] — o
/// assert de posição falha.
#[test]
fn o_bloco_da_conversa_tem_a_ordem_do_canal_e_a_instrucao_da_sessao() {
    let casa = casa("bloco");
    porta(&casa, "alfa", "");
    let sessao = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("nasce");

    assert_eq!(
        casa.canais.bloco_da_conversa(&sessao.conversa),
        None,
        "canal sem ordem e sessão sem instrução não têm bloco a dar"
    );

    casa.canais
        .definir_instrucoes("alfa", "responda curto")
        .expect("dá a ordem do canal");
    casa.canais
        .definir_instrucoes_sessao("alfa", "pessoa-1", "não use lista")
        .expect("grava");
    let bloco = casa.canais
        .bloco_da_conversa(&sessao.conversa)
        .expect("tem bloco depois da ordem e da instrução");
    assert!(bloco.contains("responda curto"), "a ordem do canal entrou: {bloco}");
    assert!(bloco.contains("não use lista"), "a instrução da sessão entrou: {bloco}");
    let ordem = bloco.find("responda curto").expect("a ordem está no bloco");
    let propria = bloco.find("não use lista").expect("a instrução está no bloco");
    assert!(ordem < propria, "a ordem do canal vem antes da instrução da sessão");

    // Trocar a ordem do canal troca o que o modelo lê, com a porta de pé.
    casa.canais.definir_instrucoes("alfa", "responda em uma linha").expect("troca");
    let bloco = casa.canais
        .bloco_da_conversa(&sessao.conversa)
        .expect("tem bloco depois da troca");
    assert!(bloco.contains("responda em uma linha"), "a ordem nova entrou: {bloco}");
    assert!(!bloco.contains("responda curto"), "a ordem velha ficou no bloco");
}

/// Conversa que não é de canal nenhum não tem bloco: é a conversa da janela, e o
/// prompt é o de sempre. É o ramo que faz `agentes::bloco_da_conversa` cair para os
/// canais sem mudar o prompt de quem está na tela.
///
/// Mutação: devolver `Some(String::new())` no fim de [`Canais::bloco_da_conversa`] em
/// vez de `None` — o prompt da janela passaria a receber um bloco vazio.
#[test]
fn conversa_de_fora_do_canal_nao_tem_bloco() {
    let casa = casa("fora");
    porta(&casa, "alfa", "responda curto");
    assert_eq!(casa.canais.bloco_da_conversa("conversa-que-ninguem-tem"), None);
    assert_eq!(casa.canais.dono_da_conversa("conversa-que-ninguem-tem"), None);
}

/// Mutação: trocar o `.map(|canal| (canal.clone(), canal.agente.clone()))` de
/// [`Canais::dono_da_conversa`] por devolver `None` sempre.
#[test]
fn o_canal_dono_da_conversa_aparece_com_o_agente() {
    let casa = casa("dono");
    porta(&casa, "alfa", "");
    casa.canais
        .vincular_agente("alfa", Some("agente-x".to_string()))
        .expect("liga");
    let sessao = casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("nasce");
    let (canal, agente) = casa.canais
        .dono_da_conversa(&sessao.conversa)
        .expect("tem dono");
    assert_eq!(canal.id, "alfa");
    assert_eq!(agente.as_deref(), Some("agente-x"));
}

/// O cartão é índice: conta as sessões, não as traz. É o que a tela relê a cada turno
/// sem carregar o corpo de cada uma — e não tem campo para o corpo, o que é a prova
/// estrutural de que ele não vaza.
///
/// Mutação: trocar `sessoes: self.sessoes.len()` por `sessoes: 0` em [`Canal::cartao`].
#[test]
fn o_cartao_conta_as_sessoes_sem_trazer_o_corpo() {
    let casa = casa("cartao");
    porta(&casa, "alfa", "responda curto");
    casa.canais
        .sessao_da(&casa.conversas, "alfa", "pessoa-1")
        .expect("nasce");
    let cartao = casa.canais.estado()[0].clone();
    assert_eq!(cartao.sessoes, 1);
    assert_eq!(cartao.tipo, "http");
    assert_eq!(cartao.instrucoes, "responda curto");
    assert_eq!(cartao.nome, "Porta alfa");
    assert!(cartao.agente.is_none());
    assert!(cartao.ativo);
    assert!(cartao.criada > 0 && cartao.atualizada > 0);
}