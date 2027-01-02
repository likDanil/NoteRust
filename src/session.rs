use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Cache {
    scheduled: bool,
    changed: bool,
    pub failed: bool,
    revision: Arc<Mutex<u64>>,
    preserve_previous: Arc<AtomicBool>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    active: usize,
    tabs: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    path: Option<PathBuf>,
    text: String,
    // Only drafts need a separate baseline to detect external changes.
    baseline: Option<String>,
    crlf: bool,
    bom: bool,
    recovered: bool,
}

fn path() -> io::Result<PathBuf> {
    dirs::data_local_dir()
        .map(|dir| dir.join("NoteRust").join("session-v1.json"))
        .ok_or_else(|| io::Error::other("Нет папки для сессии"))
}

impl Entry {
    fn reconcile(&mut self, disk: Option<String>) {
        if self.path.is_none() {
            return;
        }
        let Some(raw) = disk else {
            self.recovered = true;
            return;
        };
        let (text, crlf, bom) = tabs::decode(&raw);
        if (!self.recovered && self.baseline.is_none()) || self.text == text {
            self.text = text;
            self.crlf = crlf;
            self.bom = bom;
            self.baseline = None;
            self.recovered = false;
        } else if self.baseline.as_ref() != Some(&text) || self.crlf != crlf || self.bom != bom {
            self.recovered = true;
        }
    }

    fn into_tab(mut self, w: &mut Window, cx: &mut App) -> Tab {
        let disk = self.path.as_ref().and_then(|p| fs::read_to_string(p).ok());
        self.reconcile(disk);
        Tab {
            body: document(&self.text, self.path.as_deref(), w, cx),
            manual_language: None,
            path: self.path,
            dirty: self.recovered || self.baseline.is_some(),
            saved: self.baseline.unwrap_or(self.text).into(),
            recovered: self.recovered,
            crlf: self.crlf,
            bom: self.bom,
        }
    }
}

fn preserve(file: &Path) -> io::Result<PathBuf> {
    let backup = tempfile::Builder::new()
        .prefix("session-backup-")
        .tempfile_in(file.parent().unwrap())?;
    let mut original = fs::File::open(file)?;
    io::copy(&mut original, &mut backup.as_file())?;
    backup.as_file().sync_all()?;
    Ok(backup.keep()?.1)
}

fn read(file: &Path) -> io::Result<Session> {
    let bytes = fs::read(file)?;
    match serde_json::from_slice::<Session>(&bytes) {
        Ok(session) if !session.tabs.is_empty() => Ok(session),
        _ => Err(io::Error::other("Повреждён файл сессии")),
    }
}

pub(super) fn restore(w: &mut Window, cx: &mut App) -> (Vec<Tab>, usize, Cache) {
    let cache = Cache::default();
    match path().and_then(|file| read(&file)) {
        Ok(session) => {
            let active = session.active.min(session.tabs.len() - 1);
            let tabs = session
                .tabs
                .into_iter()
                .map(|entry| entry.into_tab(w, cx))
                .collect();
            return (tabs, active, cache);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => {
            cache.preserve_previous.store(true, Ordering::Relaxed);
            error(
                format!(
                    "Не удалось открыть сессию. {e}. Перед записью новой сессии будет создана резервная копия в папке NoteRust."
                ),
                w,
                cx,
            );
        }
    }
    (vec![Tab::new(None, String::new(), w, cx)], 0, cache)
}

impl Session {
    fn write(
        &self,
        file: &Path,
        revision: &Mutex<u64>,
        id: u64,
        preserve_previous: &AtomicBool,
    ) -> io::Result<()> {
        let dir = file.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut writer = io::BufWriter::new(&mut temp);
            serde_json::to_writer(&mut writer, self)?;
            writer.flush()?;
        }
        temp.as_file().sync_all()?;
        // A slow background save must never replace a newer snapshot on exit.
        let current = revision.lock().unwrap();
        if *current == id {
            if preserve_previous.load(Ordering::Relaxed) {
                if file.try_exists()? {
                    preserve(file)?;
                }
                preserve_previous.store(false, Ordering::Relaxed);
            }
            temp.persist(file)?;
        }
        Ok(())
    }
}

impl Editor {
    fn snapshot(&self, cx: &App) -> impl FnOnce() -> io::Result<()> + Send + use<> {
        let revision = self.session.revision.clone();
        let preserve_previous = self.session.preserve_previous.clone();
        let id = {
            let mut current = revision.lock().unwrap();
            *current += 1;
            *current
        };
        let active = self.active;
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                let text = tab.body.read(cx).text().clone();
                let path = tab.path.clone();
                let (crlf, bom, recovered) = (tab.crlf, tab.bom, tab.recovered);
                let saved = tab.saved.clone();
                move || {
                    let text = text.to_string();
                    let baseline = (text != *saved).then(|| saved.to_string());
                    Entry {
                        path,
                        text,
                        baseline,
                        crlf,
                        bom,
                        recovered,
                    }
                }
            })
            .collect();
        move || {
            let tabs = tabs.into_iter().map(|entry| entry()).collect();
            Session { active, tabs }.write(&path()?, &revision, id, &preserve_previous)
        }
    }

    pub(super) fn schedule_session(&mut self, cx: &mut Context<Self>) {
        self.session.changed = true;
        if self.session.scheduled {
            return;
        }
        self.session.scheduled = true;
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(750));
        cx.spawn(async move |editor, cx| {
            timer.await;
            let Ok(write) = editor.update(cx, |this, cx| {
                this.session.changed = false;
                this.snapshot(cx)
            }) else {
                return;
            };
            let result = cx.background_executor().spawn(async move { write() }).await;
            let _ = editor.update(cx, |this, cx| {
                this.session.scheduled = false;
                if this.session.failed != result.is_err() {
                    this.session.failed = result.is_err();
                    cx.notify();
                }
                if this.session.changed {
                    this.schedule_session(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn write_session(&self, cx: &App) -> io::Result<()> {
        self.snapshot(cx)()
    }

    pub(super) fn flush_session(&self, w: &Window, cx: &mut App) -> bool {
        if let Err(e) = self.write_session(cx) {
            error(
                format!("Не удалось сохранить сессию. Окно оставлено открытым.\n{e}"),
                w,
                cx,
            );
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{AtomicBool, Entry, Session, read};
    use std::{fs, sync::Mutex};

    fn file() -> Entry {
        Entry {
            path: Some("заметка.txt".into()),
            text: "текст\n".into(),
            baseline: None,
            crlf: true,
            bom: true,
            recovered: false,
        }
    }

    #[test]
    fn missing_file_survives_multiple_restarts() {
        let mut tab = file();
        tab.reconcile(None);
        assert!(tab.recovered);
        tab.reconcile(Some("другой файл".into()));
        assert_eq!(tab.text, "текст\n");
        assert!(tab.recovered && tab.bom && tab.crlf);
    }

    #[test]
    fn reload_clean_files_but_keep_drafts_on_conflict() {
        let mut tab = file();
        tab.reconcile(Some("новый\n".into()));
        assert_eq!(tab.text, "новый\n");
        assert!(!tab.crlf && !tab.bom);
        tab.baseline = Some(tab.text.clone());
        tab.text.clear();
        tab.reconcile(Some("новый\n".into()));
        assert!(!tab.recovered && tab.baseline.is_some());
        tab.reconcile(Some("изменён извне".into()));
        assert!(tab.recovered && tab.text.is_empty());
    }

    #[test]
    fn older_write_cannot_replace_newer_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let revision = Mutex::new(2);
        let mut draft = file();
        draft.path = None;
        draft.baseline = Some(String::new());
        let mut session = Session {
            active: 1,
            tabs: vec![file(), draft],
        };
        let protect = AtomicBool::new(false);
        session.write(&path, &revision, 2, &protect).unwrap();
        session.tabs.pop();
        session.active = 0;
        session.write(&path, &revision, 1, &protect).unwrap();
        let saved = read(&path).unwrap();
        assert_eq!(saved.active, 1);
        assert_eq!(saved.tabs.len(), 2);
        assert!(saved.tabs[1].path.is_none());
        assert_eq!(saved.tabs[1].text, "текст\n");
        assert_eq!(saved.tabs[1].baseline.as_deref(), Some(""));
        session.write(&path, &revision, 2, &protect).unwrap();
        assert_eq!(read(&path).unwrap().tabs.len(), 1);
    }

    #[test]
    fn damaged_cache_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        fs::write(&path, b"broken").unwrap();
        assert!(read(&path).is_err());
        let session = Session {
            active: 0,
            tabs: vec![file()],
        };
        session
            .write(&path, &Mutex::new(1), 1, &AtomicBool::new(true))
            .unwrap();
        assert!(read(&path).is_ok());
        let backup = fs::read_dir(dir.path())
            .unwrap()
            .find(|f| f.as_ref().unwrap().path() != path)
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(backup).unwrap(), b"broken");
    }
}
