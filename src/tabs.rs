use super::*;

pub(super) struct Tab {
    pub body: Entity<EditorState>,
    pub manual_language: Option<&'static str>,
    pub path: Option<PathBuf>,
    pub saved: std::sync::Arc<str>,
    pub crlf: bool,
    pub bom: bool,
    pub dirty: bool,
    pub recovered: bool,
}

pub(super) fn decode(text: &str) -> (String, bool, bool) {
    let bom = text.starts_with('\u{feff}');
    let crlf = text.contains("\r\n") || (!text.contains('\n') && cfg!(windows));
    let saved = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n");
    (saved, crlf, bom)
}

impl Tab {
    pub fn apply_language(&self, language: &str, cx: &mut App) {
        if self.body.read(cx).language_name().as_str() != language {
            self.body.update(cx, |state, cx| {
                state.set_highlighter(language.to_owned(), cx)
            });
        }
    }

    pub fn new(path: Option<PathBuf>, text: String, w: &mut Window, cx: &mut App) -> Self {
        let (saved, crlf, bom) = decode(&text);
        Self {
            body: document(&saved, path.as_deref(), w, cx),
            manual_language: None,
            path,
            saved: saved.into(),
            crlf,
            bom,
            dirty: false,
            recovered: false,
        }
    }

    pub fn unavailable(&self) -> bool {
        self.path.as_ref().is_some_and(|p| !p.is_file())
    }

    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Без имени".into())
    }

    pub fn label(&self) -> String {
        self.path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| self.name())
    }
}

pub(super) fn file_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

impl Editor {
    pub(super) fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub(super) fn open_index(&self, path: &Path) -> Option<usize> {
        let key = file_key(path);
        self.tabs
            .iter()
            .position(|tab| tab.path.as_deref().is_some_and(|p| file_key(p) == key))
    }

    pub(super) fn activate(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open || index >= self.tabs.len() {
            return;
        }
        self.active = index;
        self.tab_scroll.scroll_to_item(index);
        self.tab()
            .body
            .update(cx, |state, cx| state.set_soft_wrap(self.wrap, w, cx));
        self.watch(w, cx);
        self.schedule_session(cx);
        self.refresh(false, w, cx);
    }

    pub(super) fn load(
        &mut self,
        path: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dialog_open {
            return false;
        }
        if let Some(i) = path.as_deref().and_then(|p| self.open_index(p)) {
            self.activate(i, w, cx);
            return true;
        }
        let text = match &path {
            Some(p) => match fs::read_to_string(p) {
                Ok(s) => s,
                Err(e) => {
                    error(
                        format!("Не удалось открыть «{}» в UTF-8.\n{e}", p.display()),
                        w,
                        cx,
                    );
                    return false;
                }
            },
            None => String::new(),
        };
        let reuse = path.is_some()
            && self.tabs.len() == 1
            && self.tab().path.is_none()
            && !self.tab().dirty
            && self.tab().body.read(cx).value().is_empty();
        let tab = Tab::new(path, text, w, cx);
        if reuse {
            self.tabs[0] = tab;
        } else {
            self.tabs.push(tab);
        }
        self.activate(self.tabs.len() - 1, w, cx);
        true
    }

    pub(super) fn remove_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tabs.remove(self.active);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(None, String::new(), w, cx));
        }
        self.activate(self.active.min(self.tabs.len() - 1), w, cx);
    }
}
