#![cfg_attr(
    all(windows, not(all(debug_assertions, feature = "hot-reload"))),
    windows_subsystem = "windows"
)]
#[cfg(all(debug_assertions, feature = "hot-reload"))]
mod hmr;
#[cfg(all(windows, not(all(debug_assertions, feature = "hot-reload"))))]
mod instance;
mod placement;
mod results;
mod search;
mod session;
mod settings;
mod startup;
mod syntax;
mod tabs;
use results::{Results, Scope};
use tabs::Tab;
mod ui;
mod update;
mod words;
mod zoom;
use gpui_component::{TitleBar, WindowExt};

use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{EditorState, InputEvent, InputState, RopeExt},
};
use gpui_kit_assets::AllAssets;
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageLevel};
use search::Search;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn write_document(path: &Path, text: &str, crlf: bool, bom: bool, replace: bool) -> io::Result<()> {
    let target = if path.is_symlink() {
        path.canonicalize()?
    } else {
        path.to_owned()
    };
    let mut file = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
    if bom {
        file.write_all(b"\xef\xbb\xbf")?;
    }
    let mut output = text.replace("\r\n", "\n");
    if crlf {
        output = output.replace('\n', "\r\n");
    }
    file.write_all(output.as_bytes())?;
    file.as_file().sync_all()?;
    if !replace {
        file.persist_noclobber(target)?;
        return Ok(());
    }
    if let Ok(meta) = fs::metadata(&target) {
        if meta.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Файл доступен только для чтения",
            ));
        }
        file.as_file().set_permissions(meta.permissions())?;
    }
    file.persist(target)?;
    Ok(())
}

#[::core::prelude::v1::test]
fn save_utf8_and_replace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("тест.txt");
    write_document(&path, "Привет\n🌍", true, true, false).unwrap();
    assert!(write_document(&path, "замена", false, false, false).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}Привет\r\n🌍");
    write_document(&path, "Я\r\n", false, false, true).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "Я\n");
}

#[derive(Clone, Copy)]
enum AfterSave {
    Stay,
    Tab,
}

static RESTART_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

enum UpdateStatus {
    Idle,
    Checking,
    Current,
    Installed {
        version: String,
        exe: PathBuf,
        show_banner: bool,
    },
    Failed(String),
}

struct Editor {
    update: UpdateStatus,
    dialog_open: bool,
    logo: std::sync::Arc<Image>,
    tabs: Vec<Tab>,
    session: session::Cache,
    active: usize,
    tab_scroll: ScrollHandle,
    results: Results,
    scope: Scope,
    folder: Option<PathBuf>,
    query: SharedString,
    show_search: bool,
    find_window: Option<AnyWindowHandle>,
    find_highlight: Option<gpui_component::input::RangeDecorationCollection>,
    wrap: bool,
    zoom: zoom::Zoom,
    search: Search,
    words: words::Highlights,
    watchers: Vec<Subscription>,
}

fn error(message: impl ToString, w: &Window, cx: &mut App) {
    let dialog = AsyncMessageDialog::new()
        .set_parent(w)
        .set_title("NoteRust")
        .set_level(MessageLevel::Error)
        .set_description(message.to_string());
    cx.spawn(async move |_| {
        dialog.show().await;
    })
    .detach();
}
fn document(
    text: &str,
    path: Option<&Path>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(window, cx)
            .language(syntax::automatic(path, text))
            .line_number(true)
            .searchable(false)
            .soft_wrap(false)
            .default_value(text.to_owned())
    })
}

impl Editor {
    fn new(zoom: zoom::Zoom, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tabs, active, session) = session::restore(window, cx);
        cx.observe_window_activation(window, |this, w, cx| {
            this.highlight_inactive_match(w, cx);
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            placement::save(w);
            weak.update(cx, |this, cx| {
                if this.dialog_open {
                    return false;
                }
                if !this.flush_session(w, cx) {
                    return false;
                }
                this.close_find(cx);
                true
            })
            .unwrap_or(true)
        });
        let mut editor = Self {
            update: UpdateStatus::Idle,
            dialog_open: false,
            logo: std::sync::Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../assets/header.png").to_vec(),
            )),
            tabs,
            active,
            session,
            tab_scroll: ScrollHandle::new(),
            results: Results::default(),
            scope: Scope::Current,
            folder: None,
            query: SharedString::default(),
            show_search: false,
            find_window: None,
            find_highlight: None,
            wrap: false,
            zoom,
            search: Search::default(),
            words: words::Highlights::default(),
            watchers: vec![],
        };
        editor.activate(active, window, cx);
        #[cfg(all(
            windows,
            target_arch = "x86_64",
            not(all(debug_assertions, feature = "hot-reload"))
        ))]
        cx.on_next_frame(window, |_, _, cx| {
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3));
            cx.spawn(async move |editor, cx| {
                delay.await;
                let _ = editor.update(cx, |this, cx| {
                    if matches!(this.update, UpdateStatus::Idle) {
                        this.check_updates(cx);
                    }
                });
            })
            .detach();
        });
        editor
    }

    #[cfg(all(debug_assertions, feature = "hot-reload"))]
    fn can_restart(&self, cx: &App) -> bool {
        !self.dialog_open && self.write_session(cx).is_ok()
    }

    fn restart_updated(&mut self, w: &Window, cx: &mut Context<Self>) {
        let UpdateStatus::Installed { exe, .. } = &self.update else {
            return;
        };
        if self.dialog_open || !self.flush_session(w, cx) {
            return;
        }
        placement::save(w);
        if RESTART_EXE.set(exe.clone()).is_ok() {
            self.close_find(cx);
            cx.quit();
        }
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if cfg!(all(debug_assertions, feature = "hot-reload")) {
            return;
        }
        if matches!(
            self.update,
            UpdateStatus::Checking | UpdateStatus::Installed { .. }
        ) {
            return;
        }
        self.update = UpdateStatus::Checking;
        cx.notify();
        let request = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |editor, cx| {
            let result = request.await;
            let _ = editor.update(cx, |this, cx| {
                this.update = match result.and_then(|download| {
                    download
                        .map(|d| {
                            let version = d.version.to_string();
                            let exe = d.install()?;
                            Ok(UpdateStatus::Installed {
                                version,
                                exe,
                                show_banner: true,
                            })
                        })
                        .transpose()
                }) {
                    Ok(Some(status)) => status,
                    Ok(None) => UpdateStatus::Current,
                    Err(e) => UpdateStatus::Failed(format!("{e:#}")),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn watch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.watchers.clear();
        self.words.attach(&self.tabs[self.active].body, cx);
        self.watchers = vec![
            cx.observe(&self.tab().body, |this, body, cx| {
                this.words.update(&body, false, cx);
                cx.notify();
            }),
            cx.subscribe_in(&self.tab().body, w, |this, _, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    let tab = &mut this.tabs[this.active];
                    let text = tab.body.read(cx).value();
                    tab.dirty = tab.recovered || text.as_str() != tab.saved.as_ref();
                    if tab.path.is_none() && tab.manual_language.is_none() {
                        tab.apply_language(syntax::detect(&text), cx);
                    }
                    this.words.update(&tab.body, true, cx);
                    this.schedule_session(cx);
                    this.title(w);
                    if this.show_search {
                        this.refresh(false, w, cx);
                    }
                }
            }),
        ];
        self.tab().body.focus_handle(cx).focus(w, cx);
        self.title(w);
    }

    fn title(&self, w: &mut Window) {
        w.set_window_title(&format!(
            "{}{} — NoteRust",
            if self.tab().dirty { "• " } else { "" },
            self.tab_name(self.active)
        ));
    }

    // Native dialogs must not run a nested Windows message loop inside a GPUI update.
    fn dialog<T: 'static>(
        &mut self,
        future: impl Future<Output = T> + 'static,
        w: &Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.dialog_open = true;
        cx.spawn_in(w, async move |editor, cx| {
            let answer = future.await;
            let _ = editor.update_in(cx, |this, w, cx| {
                this.dialog_open = false;
                finish(this, answer, w, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn proceed(&mut self, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        match next {
            AfterSave::Stay => (),
            AfterSave::Tab => self.remove_tab(w, cx),
        }
    }

    fn close_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tab().dirty && !self.tab().unavailable() {
            return self.remove_tab(w, cx);
        }
        self.confirm_tab_close(w, cx);
    }

    fn save(&mut self, as_new: bool, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        if !as_new
            && !self.tab().recovered
            && !self.tab().unavailable()
            && let Some(path) = self.tab().path.clone()
        {
            return match self.save_to(path, true, w, cx) {
                Ok(()) => self.proceed(next, w, cx),
                Err(e) => error(e, w, cx),
            };
        }
        self.open_save_dialog(next, w, cx);
    }

    fn save_to(
        &mut self,
        path: PathBuf,
        replace: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        if self.open_index(&path).is_some_and(|i| i != self.active) {
            return Err(io::Error::other("Файл уже открыт в другой вкладке."));
        }
        let text = self.tab().body.read(cx).value().to_string();
        write_document(&path, &text, self.tab().crlf, self.tab().bom, replace)?;
        let tab = &mut self.tabs[self.active];
        if tab.path.as_deref() != Some(path.as_path()) {
            tab.manual_language = None;
            tab.apply_language(&syntax::language(Some(&path)), cx);
        }
        tab.path = Some(path);
        tab.saved = text.into();
        tab.dirty = false;
        tab.recovered = false;
        self.schedule_session(cx);
        self.title(w);
        cx.notify();
        Ok(())
    }
    fn refresh(&mut self, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        let body = self.tabs[self.active].body.read(cx);
        let query = self.query.clone();
        if self.show_search && self.scope == Scope::Current && !query.is_empty() {
            self.search
                .refresh(&body.value(), &query, body.selected_range().start);
        } else {
            self.search.refresh("", "", 0);
            if self.show_search && !query.is_empty() {
                self.search.error = self
                    .search
                    .compile(&query)
                    .err()
                    .map(|e| e.to_string().lines().last().unwrap_or_default().to_owned());
            }
        }
        self.mark(jump, w, cx);
    }

    fn select_match(&self, range: std::ops::Range<usize>, w: &mut Window, cx: &mut App) {
        self.tab().body.update(cx, |state, cx| {
            let position = state.text().offset_to_position(range.start);
            state.set_cursor_position(position, w, cx);
            state.set_selected_range(range, cx);
        });
    }

    fn mark(&mut self, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        if jump && let Some(range) = self.search.matches.get(self.search.index) {
            self.select_match(range.clone(), w, cx);
        }
        self.highlight_inactive_match(w, cx);
        cx.notify();
    }
    fn command(&mut self, cmd: &str, w: &mut Window, cx: &mut Context<Self>) {
        let dialog_active = self.dialog_open || w.has_active_dialog(cx);
        // The separate search window must still be dismissible over a modal.
        if dialog_active && cmd != "close" {
            return;
        }
        match cmd {
            "settings" => {
                if self.show_search {
                    self.close_find(cx);
                    self.refresh(false, w, cx);
                }
                settings::open(w, cx);
            }
            "reset-zoom" => self.zoom.reset(),
            "wrap" => {
                self.wrap = !self.wrap;
                self.tab()
                    .body
                    .update(cx, |b, cx| b.set_soft_wrap(self.wrap, w, cx));
                self.tab().body.focus_handle(cx).focus(w, cx);
            }
            "new" => {
                self.load(None, w, cx);
            }
            "close-tab" => self.close_tab(w, cx),
            "next-tab" | "prev-tab" => {
                let n = self.tabs.len();
                let step = if cmd == "next-tab" { 1 } else { n - 1 };
                self.activate((self.active + step) % n, w, cx);
            }
            "open" => {
                let dialog = AsyncFileDialog::new().set_parent(w);
                self.dialog(dialog.pick_files(), w, cx, |this, files, w, cx| {
                    for file in files.unwrap_or_default() {
                        this.load(Some(file.path().to_owned()), w, cx);
                    }
                });
            }
            "save" | "as" => self.save(cmd == "as", AfterSave::Stay, w, cx),
            "folder" => self.pick_folder(None, w, cx),
            "all" => self.find_all(w, cx),
            "clear-results" => self.results.clear(),
            "find" | "find-tabs" | "find-folder" => {
                self.scope = match cmd {
                    "find-tabs" => Scope::Open,
                    "find-folder" => Scope::Folder,
                    _ => Scope::Current,
                };
                self.open_find(w, cx);
                self.refresh(true, w, cx);
            }
            "close" => {
                self.close_find(cx);
                if !dialog_active {
                    w.activate_window();
                    self.tab().body.focus_handle(cx).focus(w, cx);
                }
                self.refresh(false, w, cx);
            }
            "case" | "regex" | "word" => {
                if cmd == "case" {
                    self.search.case = !self.search.case;
                } else if cmd == "word" {
                    self.search.word = !self.search.word;
                } else {
                    self.search.pattern = !self.search.pattern;
                }
                self.refresh(true, w, cx);
            }
            "next" | "prev" => {
                if !self.show_search || self.scope != Scope::Current {
                    self.command("find", w, cx);
                    return;
                }
                self.search.step(cmd == "prev");
                self.mark(true, w, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if w.has_active_dialog(cx) {
            return;
        }
        let k = &event.keystroke;
        let cmd = match (k.modifiers.control, k.key.as_str()) {
            (true, "," | "б") => "settings",
            (true, "0") => "reset-zoom",
            (true, "n" | "т") => "new",
            (true, "o" | "щ") => "open",
            (true, "s" | "ы") => {
                if k.modifiers.shift {
                    "as"
                } else {
                    "save"
                }
            }
            (true, "w" | "ц") => "close-tab",
            (true, "tab") => {
                if k.modifiers.shift {
                    "prev-tab"
                } else {
                    "next-tab"
                }
            }
            (true, "f" | "а") if k.modifiers.shift => "find-tabs",
            (true, "f" | "а") => "find",
            (false, "escape") if self.show_search => "close",
            (false, "escape") if self.results.visible => "clear-results",
            (false, "f3") => {
                if k.modifiers.shift {
                    "prev"
                } else {
                    "next"
                }
            }
            _ => return,
        };
        cx.stop_propagation();
        w.prevent_default();
        self.command(cmd, w, cx);
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(debug_assertions, feature = "hot-reload"))]
        return hmr::render(Self::render_content, self, window, cx);
        #[cfg(not(all(debug_assertions, feature = "hot-reload")))]
        self.render_content(window, cx)
    }
}

fn main() {
    let mut startup = startup::Trace::new();
    #[cfg(all(windows, not(all(debug_assertions, feature = "hot-reload"))))]
    let instance_guard = match instance::acquire() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_title("NoteRust")
                .set_description(e.to_string())
                .show();
            return;
        }
    };
    startup.mark("instance");
    gpui_platform::application()
        .with_assets(AllAssets)
        .run(move |cx| {
            startup.mark("platform");
            cx.set_app_identity("likDanil.NoteRust", "NoteRust");
            gpui_component::init(cx);
            startup.mark("components");
            settings::init(cx);
            startup.mark("settings");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let (bounds, display_id) = placement::restore(cx);
            let opening = cx.open_window(
                WindowOptions {
                    app_id: Some("likDanil.NoteRust".into()),
                    titlebar: Some(TitleBar::title_bar_options()),
                    window_bounds: Some(bounds),
                    display_id,
                    window_min_size: Some(placement::minimum()),
                    // Follow native VSync even on battery. Keep thermal and idle limits.
                    low_power_frame_interval: None,
                    ..Default::default()
                },
                move |w, cx| {
                    startup.mark("window");
                    #[cfg(all(windows, not(all(debug_assertions, feature = "hot-reload"))))]
                    if let Err(e) = instance::register(w) {
                        error(e, w, cx);
                    }
                    let zoom = zoom::Zoom::load();
                    startup.mark("font_setting");
                    let view = cx.new(|cx| Editor::new(zoom, w, cx));
                    startup.mark("editor");
                    for path in std::env::args_os().skip(1) {
                        view.update(cx, |v, cx| {
                            v.load(Some(path.into()), w, cx);
                        });
                    }
                    #[cfg(all(debug_assertions, feature = "hot-reload"))]
                    hmr::init(cx, w, view.downgrade());
                    startup.mark("files");
                    let root = cx.new(|cx| Root::new(view, w, cx));
                    // GPUI draws synchronously after this callback returns.
                    cx.spawn(async move |cx| {
                        startup.mark("first_draw");
                        cx.background_executor()
                            .spawn(async move { startup.save() })
                            .detach();
                    })
                    .detach();
                    root
                },
            );
            cx.spawn(async move |cx| {
                if let Err(e) = opening.await {
                    eprintln!("{e:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
    // Release the single-instance mutex before the updated process starts.
    #[cfg(all(windows, not(all(debug_assertions, feature = "hot-reload"))))]
    drop(instance_guard);
    if let Some(exe) = RESTART_EXE.get()
        && let Err(e) = std::process::Command::new(exe).spawn()
    {
        rfd::MessageDialog::new()
            .set_title("NoteRust")
            .set_level(MessageLevel::Error)
            .set_description(format!(
                "Не удалось перезапустить NoteRust. Откройте приложение вручную.\n{e}"
            ))
            .show();
    }
    #[cfg(all(debug_assertions, feature = "hot-reload"))]
    if hmr::restart_requested() {
        std::process::exit(75);
    }
}
