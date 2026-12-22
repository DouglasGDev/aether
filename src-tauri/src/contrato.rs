//! O contrato de `CONTRIBUTING.md` sobre travas, conferido no próprio fonte.
//!
//! A regra diz que trava de dado puro recupera do envenenamento com `into_inner`
//! e que só a trava do motor devolve erro. Enquanto isso foi só frase no arquivo
//! de regras, cada frente nova pôde adicionar um `.expect("... envenenado")` sem
//! que nada reclamasse. O custo não é teórico: o panic de uma thread de fundo
//! deixa a trava envenenada para sempre, e todo comando que ler aquela trava
//! depois panica — a janela fecha com a conversa intacta no disco. Este módulo
//! não tem código de produção: é o guarda que impede a regra de virar alegação.

#[cfg(test)]
mod testes {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// As três formas de tomar uma trava de `std::sync`.
    const AQUISIÇÕES: [&str; 3] = [".lock()", ".read()", ".write()"];

    fn coletar_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entradas) = fs::read_dir(dir) else { return };
        for entrada in entradas.flatten() {
            let caminho = entrada.path();
            if caminho.is_dir() {
                coletar_rs(&caminho, out);
            } else if caminho.extension().is_some_and(|e| e == "rs") {
                out.push(caminho);
            }
        }
    }

    /// Um apóstrofo abre literal de `char`, não vida útil: `'a` numa assinatura é
    /// lifetime, e engolir o texto até o próximo `'` apagaria chaves de código.
    /// A checagem é curta de propósito — o que ela não reconhece (`'\u{1F600}'`)
    /// fica como está, e as chaves daquele literal são balanceadas.
    fn entre_chars(bytes: &[char], i: usize) -> bool {
        match bytes.get(i + 1).copied() {
            Some('\\') => matches!(bytes.get(i + 3).copied(), Some('\''))
                || matches!(bytes.get(i + 4).copied(), Some('\'')),
            _ => matches!(bytes.get(i + 2).copied(), Some('\'')),
        }
    }

    /// O texto com strings, chars e comentários trocados por espaço, na mesma
    /// medida: as chaves voltam a ser só as chaves do código. Sem isso um
    /// `format!("{{{}}}")` no meio de um doc move a borda do bloco de testes e o
    /// guarda deixa de ver — ou passa a ver de mais — o que está do lado de cá.
    /// Os offsets não mudam, então a linha de cada achado é a do arquivo.
    fn somente_codigo(texto: &str) -> String {
        let bytes: Vec<char> = texto.chars().collect();
        let mut saida = String::with_capacity(texto.len());
        let mut i = 0usize;
        while i < bytes.len() {
            let atual = bytes[i];
            let proximo = bytes.get(i + 1).copied();
            if atual == '/' && proximo == Some('/') {
                while i < bytes.len() && bytes[i] != '\n' {
                    saida.push(' ');
                    i += 1;
                }
                continue;
            }
            if atual == '/' && proximo == Some('*') {
                let mut profundidade = 1usize;
                saida.push(' ');
                i += 1;
                saida.push(' ');
                i += 1;
                while i < bytes.len() && profundidade > 0 {
                    match (bytes[i], bytes.get(i + 1).copied()) {
                        ('/', Some('*')) => {
                            profundidade += 1;
                            saida.push(' ');
                            i += 1;
                        }
                        ('*', Some('/')) => {
                            profundidade -= 1;
                            saida.push(' ');
                            i += 1;
                        }
                        _ => {}
                    }
                    if i >= bytes.len() {
                        break;
                    }
                    saida.push(if bytes[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
                continue;
            }
            if atual == 'r' && matches!(proximo, Some('"') | Some('#')) {
                let cerquilha = i + 2 < bytes.len() && bytes[i + 2] == '#';
                let m = if cerquilha {
                    let mut n = 1usize;
                    while bytes.get(i + 2 + n).copied() == Some('#') {
                        n += 1;
                    }
                    n
                } else {
                    0usize
                };
                let abre = i + 2 + m;
                let mut fecha = abre;
                loop {
                    if fecha >= bytes.len() {
                        break;
                    }
                    if bytes[fecha] == '"'
                        && (1..m).all(|k| bytes.get(fecha + k).copied() == Some('#'))
                        && bytes.get(fecha + m).copied() != Some('#')
                    {
                        break;
                    }
                    fecha += 1;
                }
                for _ in i..=fecha.min(bytes.len() - 1) {
                    saida.push(' ');
                }
                i = fecha + 1;
                continue;
            }
            if atual == '"' || (atual == '\'' && entre_chars(&bytes, i)) {
                let terminador = atual;
                saida.push(' ');
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        '\\' => {
                            saida.push(' ');
                            i += 1;
                            if i < bytes.len() {
                                saida.push(if bytes[i] == '\n' { '\n' } else { ' ' });
                                i += 1;
                            }
                        }
                        c if c == terminador => {
                            saida.push(' ');
                            i += 1;
                            break;
                        }
                        '\n' => {
                            // Um literal não cruza linha: o apóstrofo de
                            // "doesn't" num comentário já foi apagado acima, então
                            // aqui isto é código quebrado — não ande com ele.
                            saida.push('\n');
                            i += 1;
                            break;
                        }
                        c => {
                            saida.push(if c == '\n' { '\n' } else { ' ' });
                            i += 1;
                        }
                    }
                }
                continue;
            }
            saida.push(atual);
            i += 1;
        }
        saida
    }

    /// O texto de produção, linha por linha: tudo fora de todo bloco aberto logo
    /// depois de um `#[cfg(test)]`. Dentro de teste a trava tomada com `expect` é
    /// o instrumento do teste — é assim que ele segura o motor de propósito para
    /// provar que a UI não espera por ele.
    fn producao(texto: &str) -> Vec<(usize, String)> {
        let codigo = somente_codigo(texto);
        let linhas: Vec<&str> = codigo.lines().collect();
        let originais: Vec<&str> = texto.lines().collect();
        let mut fora = Vec::new();
        let mut profundidade = 0i32;
        let mut fim_de_testes: Option<i32> = None;
        let mut entrou = false;
        for (indice, linha) in linhas.iter().enumerate() {
            let abre = linha.matches('{').count() as i32;
            let fecha = linha.matches('}').count() as i32;
            let marcado = linha.contains("#[cfg(test)]");
            let escondida = fim_de_testes.is_some_and(|fim| profundidade >= fim);
            if marcado && fim_de_testes.is_none() {
                fim_de_testes = Some(profundidade + 1);
                entrou = false;
            }
            if !escondida {
                fora.push((indice + 1, originais[indice].to_string()));
            }
            profundidade += abre - fecha;
            if let Some(fim) = fim_de_testes {
                // A data de nascimento do bloco é a linha do `mod`, não a do
                // atributo: sem `entrou`, a profundidade ainda igual à do
                // marcador fecharia o bloco antes de ele existir, e o guarda
                // voltaria a ver o teste como produção.
                if profundidade >= fim {
                    entrou = true;
                } else if entrou {
                    fim_de_testes = None;
                    entrou = false;
                }
            }
        }
        fora
    }

    /// As aquisições cujo `.lock()`/`.read()`/`.write()` é seguido de
    /// `expect`/`unwrap` — o panic proibido. A busca é no texto emendado das
    /// linhas de produção, porque o `rustfmt` quebra a cadeia: o que importa é o
    /// primeiro token depois da aquisição. `.await` no meio é trava de
    /// `tokio::sync`, que não envenena, e `unwrap_or_else` é a recuperação que a
    /// regra pede.
    fn aquisicoes_que_panica(nome: &str, linhas: &[(usize, String)]) -> Vec<String> {
        let mut texto = String::new();
        let mut bordas = Vec::with_capacity(linhas.len() + 1);
        for (numero, linha) in linhas {
            bordas.push((*numero, texto.len()));
            texto.push_str(linha);
            texto.push('\n');
        }
        bordas.push((usize::MAX, texto.len()));

        let mut achadas = Vec::new();
        for aquisicao in AQUISIÇÕES {
            let mut cursor = 0usize;
            while let Some(achado) = texto[cursor..].find(aquisicao) {
                let inicio = cursor + achado;
                let fim = inicio + aquisicao.len();
                let depois = texto[fim..].trim_start();
                if depois.starts_with(".expect(") || depois.starts_with(".unwrap(") {
                    let numero = bordas
                        .windows(2)
                        .find(|janela| janela[0].1 <= inicio && inicio < janela[1].1)
                        .map(|janela| janela[0].0)
                        .unwrap_or(0);
                    let fonte = linhas
                        .iter()
                        .find(|(linha, _)| *linha == numero)
                        .map(|(_, conteudo)| conteudo.trim().to_string())
                        .unwrap_or_default();
                    achadas.push(format!("{nome}:{numero} → {fonte}"));
                }
                cursor = fim;
            }
        }
        achadas
    }

    /// O guarda do guarda: se o rastreio de blocos errar, o teste não falha — ele
    /// simplesmente deixa de ver o arquivo. Este caso segura uma trava numa thread
    /// que panica, do lado de cá do `#[cfg(test)]`, e exige que ela seja contada.
    #[test]
    fn o_guarda_ve_o_panic_na_trava_de_dado() {
        let fonte = "pub struct S;\n#[cfg(test)]\nmod testes {\n    fn x() {\n        m.lock().expect(\"envenenada\");\n    }\n}\nfn viva() {\n    m.lock().expect(\"envenenada\");\n}\n";
        let contadas = producao(fonte);
        assert!(
            !aquisicoes_que_panica("exemplo.rs", &contadas).is_empty(),
            "o guarda não viu a aquisição proibida escrita depois do bloco de testes"
        );
        assert_eq!(
            aquisicoes_que_panica("exemplo.rs", &contadas).len(),
            1,
            "a aquisição dentro do bloco de testes não devia contar"
        );
    }

    #[test]
    fn trava_de_dado_puro_recupera_do_envenenamento() {
        let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut arquivos = Vec::new();
        coletar_rs(&raiz, &mut arquivos);
        assert!(
            arquivos.len() > 30,
            "a varredura não achou o crate em {raiz:?} — o teste não vale nada sem os arquivos"
        );

        let mut violacoes = Vec::new();
        for arquivo in &arquivos {
            let Ok(texto) = fs::read_to_string(arquivo) else { continue };
            let nome = arquivo
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            violacoes.extend(aquisicoes_que_panica(&nome, &producao(&texto)));
        }
        assert!(
            violacoes.is_empty(),
            "{} travas de dado puro panicam no envenenamento, contra CONTRIBUTING.md. Tome \
             pela mesma política de `state::trava_estado`: o payload é escrito por atribuição \
             inteira, então atrás da trava fica o valor de antes ou o de depois, nunca um valor \
             partido.\n{}",
            violacoes.len(),
            violacoes.join("\n")
        );
    }

    /// `CONC2.md` abriu um item que pedia «decisão de design» para o `gate`
    /// envenenado: os comandos IPC travam `state.gate` e nenhum devolve `Result`,
    /// então uma trava que panicava não respondia à tela — fechava a janela no
    /// meio do clique. A decisão foi tomada, e é a de `CONTRIBUTING.md`:
    /// `state::trava_estado` (`src/state.rs:32`) recupera o payload com
    /// `into_inner`, os seis sítios do gate passam por ela, e a varredura de cima
    /// proíbe aquisição que panicke em qualquer arquivo do crate. O que a
    /// varredura de cima NÃO vê é a forma que engole o envenenamento em vez de
    /// panicar: `if let Ok(guarda) = state.gate.lock()` responde «nenhuma sessão
    /// liberada» com a trava quebrada, e isso é a mesma mentira com outra roupa —
    /// a tela recebe um vazio em vez de um «não sei». Este guarda corta a raiz do
    /// arquivo superficial: na produção de `commands.rs` não existe aquisição
    /// crua de trava, nem no `gate` nem em outro estado; toda travessa passa por
    /// um dos três helpers, e o piso de usos medidos prova que o leitor viu o
    /// arquivo em vez de varrer o nada. A agulha é a lista `AQUISIÇÕES` da
    /// varredura de cima: `.try_lock()` fica fora dela de propósito, porque um
    /// comando pode perguntar sem bloquear e responder «está ocupado» — isso é
    /// resposta honesta, não travas engolidas.
    ///
    /// Mutação provada (bateria H, seis casos, corrida de `src-tauri/`):
    /// (1) `state.gate.lock().unwrap()` no comando `permission_mode` → vermelho
    /// aqui **e** na varredura de cima, o que mostra que as duas se sobrepõem onde
    /// têm de se sobrepor; (2) `state.gate.lock().map(…).unwrap_or_default()` →
    /// vermelho só aqui: a varredura de cima procura panic depois da agulha e este
    /// não panica, é a forma que ela deixa passar; (3) a aquisição aberta em quatro
    /// linhas, com `.lock()` sozinho na de cima e `into_inner` embutido no comando
    /// em vez de no helper → vermelho só aqui, que prova as duas afirmações do
    /// guarda — a agulha não depende da linha vizinha, e a política mora num lugar
    /// só; (4) o caminho lido trocado por `src/comandos.rs` → vermelho com «não
    /// li», porque um leitor que não vê o arquivo não pode afirmar ausência de
    /// defeito; (5) contar apenas `trava_leitura`/`trava_escrita` → vermelho no piso
    /// de 40, que é o que impede (4) de virar verde por omissão; (6)
    /// `match state.gate.lock() { Ok(g) => g.mode(), Err(_) => AgentMode::Default }`
    /// → vermelho só aqui, e este é o pior dos casos: com a trava quebrada o comando
    /// responde «modo Seguro» — um degrau de permissão que some calado, invisível à
    /// varredura de cima porque não há panic nenhum. Nos seis o arquivo volta byte
    /// por byte (sha256 antes e depois).
    #[test]
    fn o_comando_nao_toca_em_trava_crua() {
        let alvo = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands.rs");
        let Ok(texto) = fs::read_to_string(&alvo) else {
            panic!("não li {alvo:?}: um guarda que não vê o arquivo passa verde sobre o defeito");
        };
        let mut crus = Vec::new();
        let mut travessas = 0usize;
        for (numero, linha) in producao(&texto) {
            for agulha in AQUISIÇÕES {
                if linha.contains(agulha) {
                    crus.push(format!("commands.rs:{numero} → {}", linha.trim()));
                }
            }
            if linha.contains("trava_estado(")
                || linha.contains("trava_leitura(")
                || linha.contains("trava_escrita(")
            {
                travessas += 1;
            }
        }
        assert!(
            travessas >= 40,
            "o leitor achou só {travessas} aquisições pelos helpers em commands.rs, e a varredura \
             de 2026-12-18 mediu 44: se ele parou de ver o arquivo, a ausência de trava crua \
             não prova nada"
        );
        assert!(
            crus.is_empty(),
            "{} linhas de commands.rs adquirem trava por conta própria, contra a política de \
             `state::trava_estado`. Uma que engole o envenenamento — `if let Ok(…) = …lock()` — \
             responde vazio quando devia responder quebrado:\n{}",
            crus.len(),
            crus.join("\n")
        );
    }

    /// `CONTRIBUTING.md:53-62` escreve duas metades da mesma regra: quem precisa do
    /// motor espera **fora** da thread da janela (`spawn_blocking`), e comando
    /// síncrono da UI nunca espera o motor — ou lê cache, ou tenta a trava e recusa
    /// com `erros.motorOcupado`. A folha `CONC.md` deixou isso como follow-up sem
    /// instrumento. Medido hoje, a regra vale: os sete sítios de `commands.rs` que
    /// alcançam o motor — quatro `acquire(`, um `crate::bancada::rodar(` e dois
    /// `preload(`, em seis blocos de comando — estão dentro de `spawn_blocking` de
    /// comandos `async` (`acoes_painel`, `ide_editar`, `chat_compactar`,
    /// `bancada_rodar`, `model_load`, `motor_aquecer`), e o que um clique síncrono
    /// alcança usa `trava_motor_sem_esperar` (`state.rs:930`). O que não havia era o que
    /// impede a volta: um comando síncrono novo que chame `ai.acquire(…)` congela a janela
    /// pelo tempo de uma carga de pesos — foi assim que `ai_status` travou a interface uma
    /// vez, e é a classe que a própria regra nomeia.
    ///
    /// A agulha inclui `bancada::rodar(` e `preload(` porque são os caminhos da superfície
    /// de IPC que chegam ao motor por função de outro módulo: um wrapper esconde a
    /// aquisição de quem só lê `acquire(`. Não é ornamento — `motor_aquecer` foi escrito
    /// síncrono, como `memoria_aquecer` é, e de `preload(` é a única agulha que ele toca.
    /// Medido com a mesma árvore nos dois sentidos (bateria J): com a agulha, o guarda nomeia
    /// `pub fn motor_aquecer` com a linha em que ele está — o que o guarda garante é o nome, não o
    /// número, que a linha deste comando já andou duas vezes com o comentário de cima; com a agulha
    /// trocada por uma que não casa, o MESMO comando síncrono sai `sincronos=[]` e a varredura acha
    /// quatro blocos que citam o motor, contra os seis da árvore inteira — o guarda olhou e não viu
    /// nada, e o vermelho que sobra é o piso de varredura: sintoma, não acusação.
    ///
    /// A varredura é do arquivo da superfície de IPC, bloco a bloco de
    /// `#[tauri::command]`. Exige quatro coisas: que o leitor veja os 179 comandos
    /// (sem isso, ausência não prova nada), que ao menos cinco citem o motor (senão o
    /// contrato virou nome morto), que nenhum bloco síncrono cite uma das agulhas, e
    /// que todo bloco assíncrono que cite tenha `spawn_blocking` antes da primeira
    /// citação.
    ///
    /// Mutação provada (bateria I, casos I1–I6, e bateria J da parte 28, casos J1–J3,
    /// corridas de `src-tauri/` com `python -u ../scratch/mut-motor.py` e
    /// `python -u ../scratch/_mut28.py`; os pisos imprimem a própria contagem, porque
    /// «vermelho» sem número é opinião, e os números abaixo são lidos de
    /// `scratch/_28_bateriaJ3.log` — a varredura da árvore inteira, em `scratch/_28_i8.log`):
    /// I1 comando síncrono chamando `state.ai.aplicar_adaptadores()` → vermelho na
    /// lista de síncronos; I2 comando síncrono chamando `crate::bancada::rodar(…)` →
    /// vermelho na mesma lista, e é este caso que paga a agulha extra; I3 a busca por
    /// `spawn_blocking` trocada por `spawn_blocking_ok` → vermelho na lista de async,
    /// onde o painel nomeia `acoes_painel`; I4 o marcador por `#[tauri::commando]` →
    /// vermelho no piso de 170; I5 o caminho lido por `src/comandos.rs` → vermelho em
    /// «não li»; I6 a agulha `acquire(` por `aquire(` → vermelho no piso de citando, com a
    /// varredura caindo de 6 blocos para 3 e `sincronos=[]` (o 3 é lido em J3, abaixo) — é o
    /// piso que acusa, e ele subiu de três para cinco quando a folha ganhou `model_load` e
    /// `motor_aquecer`; J1 o `async` de `motor_aquecer` saindo → vermelho nomeando o
    /// comando na lista de síncronos, com a árvore inteira citando 6 blocos
    /// (`scratch/_28_i8.log`); J2 o mesmo J1 com a agulha `preload(` cega → «achou 4 blocos
    /// que citam o motor em 179 comandos lidos» e `sincronos=[]`, nenhuma acusação; J3 a
    /// agulha `acquire(` cega → «3 blocos em 179», o mesmo piso segurando sozinho. O caso
    /// I3 foi refeito: a primeira versão trocava `spawn_blocking` por `spawn_blockin`,
    /// que é prefixo do original e continua casando — o painel saiu verde, e verde aqui
    /// não era o guarda aprovando, era a mutação que não existia. Agulha que casa por
    /// prefixo não prova nada.
    #[test]
    fn nenhum_comando_sincrono_espera_o_motor() {
        let alvo = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands.rs");
        let Ok(texto) = fs::read_to_string(&alvo) else {
            panic!("não li {alvo:?}: um guarda que não vê o arquivo não pode afirmar ausência");
        };
        let linhas = producao(&texto);
        let inicio: Vec<usize> = linhas
            .iter()
            .enumerate()
            .filter(|(_, (_, l))| l.trim() == "#[tauri::command]")
            .map(|(i, _)| i)
            .collect();
        assert!(
            inicio.len() >= 170,
            "o leitor achou só {} blocos de comando em commands.rs, e a varredura desta \
             árvore mediu 179: sem blocos vistos, «nenhum comando espera o motor» não prova \
             nada",
            inicio.len()
        );

        let mut esperando_dentro = 0usize;
        let mut sincronos = Vec::new();
        let mut sem_bloco = Vec::new();
        for (ordem, &ini) in inicio.iter().enumerate() {
            let fim = inicio.get(ordem + 1).copied().unwrap_or(linhas.len());
            let Some(assin) = (ini + 1..fim).find(|&i| linhas[i].1.contains("fn ")) else {
                continue;
            };
            let numero = linhas[assin].0;
            let async_ = linhas[assin].1.contains("async fn");
            let corpo = &linhas[(assin + 1)..fim];
            let Some(citada) = corpo.iter().position(|(_, l)| {
                l.contains("acquire(")
                    || l.contains("aplicar_adaptadores(")
                    || l.contains("bancada::rodar(")
                    || l.contains("preload(")
            }) else {
                continue;
            };
            esperando_dentro += 1;
            if !async_ {
                sincronos.push(format!(
                    "commands.rs:{numero} → {}",
                    linhas[assin].1.trim()
                ));
            } else if !corpo[..citada]
                .iter()
                .any(|(_, l)| l.contains("spawn_blocking"))
            {
                sem_bloco.push(format!(
                    "commands.rs:{numero} → {} espera o motor sem sair da thread da janela",
                    linhas[assin].1.trim()
                ));
            }
        }
        assert!(
            esperando_dentro >= 5,
            "nenhum bloco de comando alcança o motor: ou ele saiu da superfície de IPC, \
             ou o leitor parou de ver o arquivo — a varredura achou {} blocos que citam o \
             motor em {} comandos lidos, e o contrato espera ao menos cinco",
            esperando_dentro,
            inicio.len()
        );
        assert!(
            sincronos.is_empty(),
            "{} comando(s) síncrono(s) de commands.rs esperam o motor, contra \
             CONTRIBUTING.md:53-62: a carga de pesos corre na thread que desenha e a janela \
             para de responder até o modelo chegar.\n{}",
            sincronos.len(),
            sincronos.join("\n")
        );
        assert!(
            sem_bloco.is_empty(),
            "{} comando(s) assíncrono(s) seguram o motor sem `spawn_blocking` antes da \
             chamada, contra a mesma regra — `.await` num comando ainda corre no runtime da \
             janela.\n{}",
            sem_bloco.len(),
            sem_bloco.join("\n")
        );
    }

    /// O `clippy::missing_safety_doc` só reconhece o cabeçalho `# Safety` em
    /// inglês, e este crate escreve o invariante do chamador em português, sob
    /// `# Segurança`: as vinte funções `pub unsafe` do FFI (`ai/ggml/ffi.rs`,
    /// `voz/ffi.rs`) apareciam como "sem documento" mesmo com a seção escrita na
    /// linha de cima. A regra passa a ser conferida aqui, na língua do projeto, e
    /// o lint fica desligado nos dois módulos que o disparavam — desligado com
    /// substituto, não calado.
    #[test]
    fn todo_unsafe_publico_tem_o_invariante_escrito() {
        let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut arquivos = Vec::new();
        coletar_rs(&raiz, &mut arquivos);
        assert!(
            arquivos.len() > 30,
            "a varredura não achou o crate em {raiz:?} — o teste não vale nada sem os arquivos"
        );

        let mut conferidas = 0usize;
        let mut sem_invariante = Vec::new();
        for arquivo in &arquivos {
            let Ok(texto) = fs::read_to_string(arquivo) else { continue };
            let nome = arquivo
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let originais: Vec<&str> = texto.lines().collect();
            for (numero, linha) in producao(&texto) {
                if !linha.trim_start().starts_with("pub unsafe fn") {
                    continue;
                }
                conferidas += 1;
                // Sobe pelos atributos e para no primeiro `///` que já não é
                // contíguo: é o bloco que documenta esta assinatura.
                let documento = originais
                    .iter()
                    .take(numero - 1)
                    .rev()
                    .skip_while(|linha| linha.trim_start().starts_with("#["))
                    .take_while(|linha| linha.trim_start().starts_with("///"))
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n");
                if !documento.contains("# Segurança") {
                    sem_invariante.push(format!("{nome}:{numero} {}", linha.trim()));
                }
            }
        }
        assert!(
            conferidas > 0,
            "a varredura não achou nenhuma função `pub unsafe` no crate — ou o FFI saiu de \
             cena, ou o guarda parou de enxergar, e nenhuma das duas prova alguma coisa"
        );
        assert!(
            sem_invariante.is_empty(),
            "{} funções `pub unsafe` sem `# Segurança` no documento acima da assinatura. O \
             invariante do chamador é a única coisa que separa uma chamada legítima de um \
             ponteiro que a biblioteca vai dereferenciar.\n{}",
            sem_invariante.len(),
            sem_invariante.join("\n")
        );
    }
}
