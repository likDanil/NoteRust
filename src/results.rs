use super::*;
use regex::Regex;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Current,
    Open,
    Folder,
}

#[derive(Clone)]
pub(super) struct Source {
    pub id: Option<EntityId>,
    pub path: Option<PathBuf>,
    pub label: String,
}

pub(super) enum Row {
    File(String),
    Hit {
        source: Arc<Source>,
        line: usize,
        offset: usize,
        length: usize,
        before: String,
        matched: String,
        after: String,
    },
}

#[derive(Default)]
pub(super) struct Results {
    pub visible: bool,
    pub rows: Vec<Row>,
    pub summary: String,
    pub selected: Option<usize>,
    pub scroll: UniformListScrollHandle,
    pattern: Option<Regex>,
    cancel: Arc<AtomicBool>,
}

impl Results {
    // The list belongs to the last "Find all", independently of the live query.
    fn locate(&self, index: usize, text: &str) -> Option<std::ops::Range<usize>> {
        let Row::Hit {
            offset,
            length,
            before,
            matched,
            after,
            ..
        } = self.rows.get(index)?
        else {
            return None;
        };
        let mut shifted = None;
        let mut ambiguous = false;
        for hit in self.pattern.as_ref()?.find_iter(text) {
            if hit.len() != *length
                || !hit
                    .as_str()
                    .chars()
                    .take(100)
                    .map(|c| if c == '\n' { '↵' } else { c })
                    .eq(matched.chars())
            {
                continue;
            }
            if hit.start() == *offset {
                return Some(hit.range());
            }
            // After edits, only follow a moved hit if its context is unique.
            if text[..hit.start()].ends_with(before) && text[hit.end()..].starts_with(after) {
                ambiguous |= shifted.is_some();
                shifted = Some(hit.range());
            }
        }
        if ambiguous { None } else { shifted }
    }

    pub fn clear(&mut self) {
        if !self.visible {
            return;
        }
        self.cancel.store(true, Ordering::Relaxed);
        *self = Self::default();
    }
}

#[derive(Default)]
struct Report {
    rows: Vec<Row>,
    hits: usize,
    files: usize,
    skipped: usize,
}

const LIMIT: usize = 10_000;

impl Report {
    fn scan(&mut self, source: Source, text: &str, re: &Regex, cancel: &AtomicBool) {
        let header = self.rows.len();
        let mut line = 1;
        let mut previous = 0;
        let source = Arc::new(source);
        for hit in re.find_iter(text) {
            if cancel.load(Ordering::Relaxed) || self.hits >= LIMIT {
                break;
            }
            if self.rows.len() == header {
                self.files += 1;
                self.rows.push(Row::File(String::new()));
            }
            self.hits += 1;
            line += text[previous..hit.start()]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            previous = hit.start();
            let prefix: Vec<_> = text[..previous]
                .chars()
                .rev()
                .take_while(|c| *c != '\n')
                .take(52)
                .collect();
            self.rows.push(Row::Hit {
                source: source.clone(),
                line,
                offset: previous,
                length: hit.len(),
                before: prefix.into_iter().rev().collect(),
                matched: hit
                    .as_str()
                    .chars()
                    .take(100)
                    .collect::<String>()
                    .replace('\n', "↵"),
                after: text[hit.end()..]
                    .chars()
                    .take_while(|c| *c != '\n')
                    .take(140)
                    .collect(),
            });
        }
        if self.rows.len() > header {
            let count = self.rows.len() - header - 1;
            self.rows[header] = Row::File(format!("{}    ·    {count}", source.label));
        }
    }
}

fn collect(
    re: Regex,
    docs: Vec<(Source, String)>,
    folder: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
) -> Report {
    let mut report = Report::default();
    let mut opened = HashMap::new();
    for (source, text) in docs {
        if folder.is_some() {
            if let Some(path) = &source.path {
                opened.insert(tabs::file_key(path), (source, text));
            }
        } else {
            report.scan(source, &text, &re, &cancel);
        }
        if cancel.load(Ordering::Relaxed) || report.hits >= LIMIT {
            return report;
        }
    }
    if let Some(root) = folder {
        for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
            if cancel.load(Ordering::Relaxed) || report.hits >= LIMIT {
                break;
            }
            let Ok(entry) = entry else {
                report.skipped += 1;
                continue;
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.into_path();
            if !opened.is_empty()
                && let Some((source, text)) = opened.remove(&tabs::file_key(&path))
            {
                report.scan(source, &text, &re, &cancel);
                continue;
            }
            if !path.metadata().is_ok_and(|m| m.len() <= 16 * 1024 * 1024) {
                report.skipped += 1;
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                report.skipped += 1;
                continue;
            };
            if text.contains('\0') {
                report.skipped += 1;
                continue;
            }
            let text = text
                .strip_prefix('\u{feff}')
                .unwrap_or(&text)
                .replace("\r\n", "\n");
            let source = Source {
                id: None,
                label: path.display().to_string(),
                path: Some(path),
            };
            report.scan(source, &text, &re, &cancel);
        }
    }
    report
}

impl Editor {
    pub(super) fn pick_folder(
        &mut self,
        pending_query: Option<SharedString>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut dialog = AsyncFileDialog::new().set_parent(w);
        if let Some(dir) = self
            .folder
            .as_deref()
            .or_else(|| self.tab().path.as_deref().and_then(Path::parent))
        {
            dialog = dialog.set_directory(dir);
        }
        self.dialog(dialog.pick_folder(), w, cx, move |this, dir, w, cx| {
            if let Some(dir) = dir {
                this.folder = Some(dir.path().to_owned());
                this.scope = Scope::Folder;
                this.open_find(w, cx);
                if pending_query.as_ref() == Some(&this.query) {
                    this.find_all(w, cx);
                }
            }
        });
    }

    pub(super) fn find_all(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self.query.clone();
        if query.is_empty() {
            self.open_find(w, cx);
            return;
        }
        let Ok(re) = self.search.compile(&query) else {
            return;
        };
        let folder = if self.scope == Scope::Folder {
            if self.folder.is_none() {
                return self.pick_folder(Some(query), w, cx);
            }
            self.folder.clone()
        } else {
            None
        };
        let docs = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, tab)| match self.scope {
                Scope::Current => *i == self.active,
                Scope::Open => true,
                Scope::Folder => tab.path.is_some(),
            })
            .map(|(i, tab)| {
                (
                    Source {
                        id: Some(tab.body.entity_id()),
                        path: tab.path.clone(),
                        label: if tab.path.is_none() {
                            self.tab_name(i)
                        } else {
                            tab.label()
                        },
                    },
                    tab.body.read(cx).text().to_string(),
                )
            })
            .collect();
        self.results.clear();
        self.results.visible = true;
        self.results.pattern = Some(re.clone());
        self.results.summary = format!("Поиск «{}»…", query);
        self.tab().body.focus_handle(cx).focus(w, cx);
        let token = self.results.cancel.clone();
        let cancel = token.clone();
        let task = cx
            .background_executor()
            .spawn(async move { collect(re, docs, folder, cancel) });
        cx.spawn(async move |editor, cx| {
            let report = task.await;
            let _ = editor.update(cx, |this, cx| {
                if token.load(Ordering::Relaxed) {
                    return;
                }
                let results = &mut this.results;
                results.summary = format!(
                    "«{}»    ·    Совпадений: {}{}    ·    Файлов: {}",
                    query,
                    report.hits,
                    if report.hits >= LIMIT { "+" } else { "" },
                    report.files
                );
                if report.skipped > 0 {
                    results
                        .summary
                        .push_str(&format!("    ·    Пропущено: {}", report.skipped));
                }
                results.rows = report.rows;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn jump_result(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open || w.has_active_dialog(cx) {
            return;
        }
        let Some(Row::Hit { source, .. }) = self.results.rows.get(i) else {
            return;
        };
        let source = source.clone();
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| Some(tab.body.entity_id()) == source.id)
        {
            self.activate(index, w, cx);
        } else if let Some(path) = source.path.clone() {
            if !self.load(Some(path), w, cx) {
                return;
            }
        } else {
            return error("Вкладка уже закрыта.", w, cx);
        }
        let body = &self.tabs[self.active].body;
        let Some(range) = self.results.locate(i, &body.read(cx).value()) else {
            return error("Файл изменился. Повторите поиск.", w, cx);
        };
        if let Ok(index) = self
            .search
            .matches
            .binary_search_by_key(&range.start, |m| m.start)
        {
            self.search.index = index;
        }
        self.results.selected = Some(i);
        self.select_match(range, w, cx);
        body.focus_handle(cx).focus(w, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Results, Row, Source, collect};
    use std::{
        fs,
        sync::{Arc, atomic::AtomicBool},
    };

    #[test]
    fn saved_results_follow_unique_matches_after_utf8_edits() {
        let pattern = regex::Regex::new(r"(?i)лис\w+").unwrap();
        let source = Source {
            id: None,
            label: "a".into(),
            path: None,
        };
        let report = collect(
            pattern.clone(),
            vec![(source, "a Лиса!".into())],
            None,
            Arc::new(AtomicBool::new(false)),
        );
        let results = Results {
            pattern: Some(pattern),
            rows: report.rows,
            ..Results::default()
        };
        assert_eq!(results.locate(1, "a Лиса!"), Some(2..10));
        assert_eq!(results.locate(1, "Я\na Лиса!"), Some(5..13));
        assert_eq!(results.locate(1, "a Лисы!"), None);
        assert_eq!(results.locate(1, "Я\na Лиса!\na Лиса!"), None);
    }

    #[test]
    fn folder_uses_open_text_and_normalizes_utf8_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "old").unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("b.txt"), "\u{feff}Я\r\nлис").unwrap();
        fs::write(sub.join("binary"), [0xff]).unwrap();
        let source = Source {
            id: None,
            label: "a".into(),
            path: Some(file),
        };
        let report = collect(
            regex::Regex::new("лис").unwrap(),
            vec![(source, "лис лис".into())],
            Some(dir.path().into()),
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!((report.files, report.hits, report.skipped), (2, 3, 1));
        assert!(matches!(
            report.rows.last(),
            Some(Row::Hit {
                line: 2,
                offset: 3,
                ..
            })
        ));
    }
}
