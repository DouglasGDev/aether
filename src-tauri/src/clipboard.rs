/// Clipboard: lê e escreve a área de transferência do Windows.
/// O histórico é uma lista em memória dos últimos itens copiados, com dedup
/// na entrada (item repetido vai para o topo). O frontend consome via Tauri
/// command e recebe eventos quando algo novo é copiado.

use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, Serialize)]
pub struct ClipboardItem {
    pub id: u64,
    pub kind: String,
    pub text: Option<String>,
    pub preview: String,
    pub timestamp_ms: u64,
    pub pinned: bool,
}

struct ClipboardState {
    historico: Vec<ClipboardItem>,
    ultimo_texto: String,
    proximo_id: u64,
}

static STATE: Mutex<Option<ClipboardState>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<ClipboardState>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init() {
    let mut s = state();
    if s.is_none() {
        *s = Some(ClipboardState {
            historico: Vec::new(),
            ultimo_texto: String::new(),
            proximo_id: 1,
        });
    }
}

pub fn ler_clipboard() -> Vec<ClipboardItem> {
    let s = state();
    s.as_ref().map(|s| s.historico.clone()).unwrap_or_default()
}

pub fn fixar_item(id: u64) -> bool {
    let mut s = state();
    if let Some(s) = s.as_mut() {
        if let Some(item) = s.historico.iter_mut().find(|i| i.id == id) {
            item.pinned = !item.pinned;
            return true;
        }
    }
    false
}

pub fn remover_item(id: u64) -> bool {
    let mut s = state();
    if let Some(s) = s.as_mut() {
        let antes = s.historico.len();
        s.historico.retain(|i| i.id != id);
        return s.historico.len() != antes;
    }
    false
}

pub fn limpar_historico() {
    let mut s = state();
    if let Some(s) = s.as_mut() {
        s.historico.retain(|i| i.pinned);
    }
}

pub fn escrever_clipboard(texto: &str) -> bool {
    #[cfg(windows)]
    {
        use clipboard_win::{formats, set_clipboard};
        set_clipboard(formats::Unicode, texto).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = texto;
        false
    }
}

pub fn ler_texto_atual() -> Option<String> {
    #[cfg(windows)]
    {
        use clipboard_win::{formats, get_clipboard};
        let texto: String = get_clipboard(formats::Unicode).ok()?;
        if texto.is_empty() { None } else { Some(texto) }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn verificar_novo(handle: &AppHandle) {
    let atual = match ler_texto_atual() {
        Some(t) => t,
        None => return,
    };

    let mut s = state();
    let s = match s.as_mut() {
        Some(s) => s,
        None => return,
    };

    if atual == s.ultimo_texto || atual.trim().is_empty() {
        return;
    }
    s.ultimo_texto = atual.clone();

    let id = s.proximo_id;
    s.proximo_id += 1;

    let kind = if atual.starts_with("http://") || atual.starts_with("https://") {
        "link"
    } else if atual.contains('@') && atual.contains('.') {
        "email"
    } else {
        "texto"
    };

    let preview = if atual.len() > 120 {
        format!("{}...", &atual[..120])
    } else {
        atual.clone()
    };

    let item = ClipboardItem {
        id,
        kind: kind.to_string(),
        text: Some(atual),
        preview,
        timestamp_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        pinned: false,
    };

    s.historico.insert(0, item.clone());
    if s.historico.len() > 200 {
        s.historico.retain(|i| i.pinned);
        if s.historico.len() > 200 {
            s.historico.truncate(200);
        }
    }

    let _ = handle.emit("clipboard-novo", &item);
}
