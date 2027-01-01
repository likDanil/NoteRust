#![windows_subsystem = "windows"]
#[cfg(windows)]
mod instance;
mod search;
mod update;
use gpui_component::{TitleBar, tooltip::Tooltip};

use gpui::{prelude::*, *};
use gpui_component::{
    Icon, IconName, Root, Theme, ThemeMode, h_flex,
    highlighter::{Diagnostic, DiagnosticSeverity},
    input::{Input, InputEvent, InputState, RopeExt},
    v_flex,
};
use gpui_component_assets::Assets;
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use search::Search;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn write_document(path: &Path, text: &str, crlf: bool, bom: bool) -> io::Result<()> {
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
    write_document(&path, "Привет\n🌍", true, true).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}Привет\r\n🌍");
    write_document(&path, "Я\r\n", false, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "Я\n");
}

enum AfterSave {
    Stay,
    Load(Option<PathBuf>),
    Close,
}

enum UpdateStatus {
    Idle,
    Checking,
    Current,
    Installed(String),
    Failed(String),
}

struct Editor {
    update: UpdateStatus,
    dialog_open: bool,
    logo: std::sync::Arc<Image>,
    body: Entity<InputState>,
    query: Entity<InputState>,
    path: Option<PathBuf>,
    saved: String,
    crlf: bool,
    bom: bool,
    dirty: bool,
    show_search: bool,
    wrap: bool,
    search: Search,
    watchers: Vec<Subscription>,
}

// GPUI 0.2.2 implements HWND but panics in WindowsWindow::display_handle.
// Windows display handles carry no borrowed data.
#[cfg(windows)]
fn dialog_parent(
    w: &Window,
) -> impl raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle + '_ {
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };
    struct Parent<'a>(&'a Window);
    impl HasWindowHandle for Parent<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            HasWindowHandle::window_handle(self.0)
        }
    }
    impl HasDisplayHandle for Parent<'_> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::windows())
        }
    }
    Parent(w)
}

#[cfg(not(windows))]
fn dialog_parent(w: &Window) -> &Window {
    w
}

fn error(message: impl ToString, w: &Window, cx: &mut App) {
    let dialog = AsyncMessageDialog::new()
        .set_parent(&dialog_parent(w))
        .set_title("NoteRust")
        .set_level(MessageLevel::Error)
        .set_description(message.to_string());
    cx.spawn(async move |_| {
        dialog.show().await;
    })
    .detach();
}
fn document(text: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .code_editor("plain")
            .line_number(true)
            .searchable(false)
            .soft_wrap(false)
            .default_value(text.to_owned())
    })
}

impl Editor {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let body = document("", window, cx);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Найти в документе"));
        cx.subscribe_in(&query, window, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh(true, w, cx);
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |this, cx| {
                if this.dialog_open {
                    return false;
                }
                if !this.dirty {
                    return true;
                }
                this.confirm(AfterSave::Close, w, cx);
                false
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
            body,
            query,
            path: None,
            saved: String::new(),
            crlf: cfg!(windows),
            bom: false,
            dirty: false,
            show_search: false,
            wrap: false,
            search: Search::default(),
            watchers: vec![],
        };
        editor.watch(window, cx);
        editor.check_updates(cx);
        editor
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update,
            UpdateStatus::Checking | UpdateStatus::Installed(_)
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
                            d.install()?;
                            Ok(version)
                        })
                        .transpose()
                }) {
                    Ok(Some(v)) => UpdateStatus::Installed(v),
                    Ok(None) => UpdateStatus::Current,
                    Err(e) => UpdateStatus::Failed(format!("{e:#}")),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn update_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let version = format!("v{}", update::VERSION);
        let (label, hint) = match &self.update {
            UpdateStatus::Idle => (version, "Проверить обновления".to_string()),
            UpdateStatus::Checking => (
                "Обновления…".into(),
                "Проверка и загрузка из GitHub Releases".into(),
            ),
            UpdateStatus::Current => (
                version,
                "Новых релизов нет. Нажмите для повторной проверки".into(),
            ),
            UpdateStatus::Installed(v) => (
                format!("v{v} при перезапуске"),
                "Обновление установлено. Откройте NoteRust заново, когда закончите работу".into(),
            ),
            UpdateStatus::Failed(reason) => ("Повторить обновление".into(), reason.clone()),
        };
        div()
            .id("update")
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(match self.update {
                UpdateStatus::Failed(_) => 0xf8b377,
                UpdateStatus::Installed(_) => 0x78dfb1,
                _ => 0x85b8ff,
            }))
            .hover(|el| el.bg(rgb(0x303030)))
            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
            .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)))
            .child(label)
    }

    fn watch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.watchers = vec![
            cx.observe(&self.body, |_, _, cx| cx.notify()),
            cx.subscribe_in(&self.body, w, |this, _, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    this.dirty = this.body.read(cx).value().as_str() != this.saved;
                    this.title(w);
                    if this.show_search {
                        this.refresh(false, w, cx);
                    }
                }
            }),
        ];
        self.body.read(cx).focus_handle(cx).focus(w);
        self.title(w);
    }

    fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Без имени".into())
    }

    fn title(&self, w: &mut Window) {
        w.set_window_title(&format!(
            "{}{} — NoteRust",
            if self.dirty { "• " } else { "" },
            self.name()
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
            AfterSave::Load(path) => self.load(path, w, cx),
            AfterSave::Close => w.remove_window(),
        }
    }

    fn confirm(&mut self, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
            return self.proceed(next, w, cx);
        }
        let dialog = AsyncMessageDialog::new()
            .set_parent(&dialog_parent(w))
            .set_title("NoteRust")
            .set_description(format!("Сохранить изменения в «{}»?", self.name()))
            .set_buttons(MessageButtons::YesNoCancel);
        self.dialog(
            dialog.show(),
            w,
            cx,
            move |this, result, w, cx| match result {
                MessageDialogResult::Yes => this.save(false, next, w, cx),
                MessageDialogResult::No => this.proceed(next, w, cx),
                _ => (),
            },
        );
    }

    fn load(&mut self, path: Option<PathBuf>, w: &mut Window, cx: &mut Context<Self>) {
        let text = match &path {
            Some(p) => match fs::read_to_string(p) {
                Ok(s) => s,
                Err(e) => return error(format!("Не удалось открыть файл в UTF-8.\n{e}"), w, cx),
            },
            None => String::new(),
        };
        self.bom = text.starts_with('\u{feff}');
        self.crlf = text.contains("\r\n") || (!text.contains('\n') && cfg!(windows));
        self.saved = text
            .strip_prefix('\u{feff}')
            .unwrap_or(&text)
            .replace("\r\n", "\n");
        self.path = path;
        self.dirty = false;
        self.body = document(&self.saved, w, cx);
        self.body
            .update(cx, |b, cx| b.set_soft_wrap(self.wrap, w, cx));
        self.watch(w, cx);
        self.refresh(false, w, cx);
    }

    fn save(&mut self, as_new: bool, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        if !as_new && let Some(path) = self.path.clone() {
            return self.save_to(path, next, w, cx);
        }
        let name = if self.path.is_some() {
            self.name()
        } else {
            "Заметка.txt".into()
        };
        let dialog = AsyncFileDialog::new()
            .set_parent(&dialog_parent(w))
            .set_file_name(name);
        self.dialog(dialog.save_file(), w, cx, move |this, file, w, cx| {
            if let Some(file) = file {
                this.save_to(file.path().to_owned(), next, w, cx);
            }
        });
    }

    fn save_to(&mut self, path: PathBuf, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        let text = self.body.read(cx).value().to_string();
        if let Err(e) = write_document(&path, &text, self.crlf, self.bom) {
            return error(e, w, cx);
        }
        self.path = Some(path);
        self.saved = text;
        self.dirty = false;
        self.title(w);
        cx.notify();
        self.proceed(next, w, cx);
    }
    fn refresh(&mut self, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        let body = self.body.read(cx);
        let query = self.query.read(cx).value();
        if self.show_search && !query.is_empty() {
            self.search.refresh(&body.value(), &query, body.cursor());
        } else {
            self.search.refresh("", "", 0);
        }
        self.mark(jump, w, cx);
    }

    fn mark(&self, jump: bool, w: &mut Window, cx: &mut Context<Self>) {
        let range = self.search.matches.get(self.search.index);
        self.body.update(cx, |state, cx| {
            let rope = state.text().clone();
            if let Some(set) = state.diagnostics_mut() {
                set.reset(&rope);
                if let Some(m) = range {
                    let start = rope.offset_to_position(m.start);
                    let end = rope.offset_to_position(m.end);
                    if start != end {
                        set.push(
                            Diagnostic::new(start..end, "Совпадение")
                                .with_severity(DiagnosticSeverity::Info),
                        );
                    }
                    if jump {
                        state.set_cursor_position(start, w, cx);
                    }
                }
            }
            cx.notify();
        });
        if jump {
            self.query.read(cx).focus_handle(cx).focus(w);
        }
        cx.notify();
    }
    fn command(&mut self, cmd: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open {
            return;
        }
        match cmd {
            "wrap" => {
                self.wrap = !self.wrap;
                self.body
                    .update(cx, |b, cx| b.set_soft_wrap(self.wrap, w, cx));
                self.body.read(cx).focus_handle(cx).focus(w);
            }
            "new" => self.confirm(AfterSave::Load(None), w, cx),
            "open" => {
                let dialog = AsyncFileDialog::new().set_parent(&dialog_parent(w));
                self.dialog(dialog.pick_file(), w, cx, |this, file, w, cx| {
                    if let Some(file) = file {
                        this.confirm(AfterSave::Load(Some(file.path().to_owned())), w, cx);
                    }
                });
            }
            "save" | "as" => self.save(cmd == "as", AfterSave::Stay, w, cx),
            "find" => {
                self.show_search = true;
                self.query.read(cx).focus_handle(cx).focus(w);
                self.refresh(true, w, cx);
            }
            "close" => {
                self.show_search = false;
                self.body.read(cx).focus_handle(cx).focus(w);
                self.refresh(false, w, cx);
            }
            "case" | "regex" => {
                if cmd == "case" {
                    self.search.case = !self.search.case;
                } else {
                    self.search.pattern = !self.search.pattern;
                }
                self.refresh(true, w, cx);
            }
            "next" | "prev" => {
                if !self.show_search {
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
        let k = &event.keystroke;
        let cmd = match (k.modifiers.control, k.key.as_str()) {
            (true, "n" | "т") => "new",
            (true, "o" | "щ") => "open",
            (true, "s" | "ы") => {
                if k.modifiers.shift {
                    "as"
                } else {
                    "save"
                }
            }
            (true, "f" | "а") => "find",
            (false, "escape") if self.show_search => "close",
            (false, "enter") if self.query.read(cx).focus_handle(cx).is_focused(w) => {
                if k.modifiers.shift { "prev" } else { "next" }
            }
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

    fn button(
        &self,
        id: &'static str,
        icon: Option<IconName>,
        label: &'static str,
        active: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let primary = id == "save";
        let tip = match id {
            "new" => "Новый документ   Ctrl+N",
            "open" => "Открыть файл   Ctrl+O",
            "save" => "Сохранить   Ctrl+S",
            "as" => "Сохранить как…   Ctrl+Shift+S",
            "find" => "Найти   Ctrl+F",
            "prev" => "Предыдущее совпадение   Shift+F3",
            "next" => "Следующее совпадение   F3",
            "case" => "Учитывать регистр",
            "regex" => "Регулярное выражение",
            "wrap" => "Перенос длинных строк",
            _ => "Закрыть поиск   Esc",
        };
        h_flex()
            .id(id)
            .h(px(32.))
            .px_2()
            .gap_1p5()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if primary {
                0x2563d4
            } else if active {
                0x1b304e
            } else {
                0x242424
            }))
            .text_color(rgb(if primary {
                0xffffff
            } else if active {
                0x9dc6ff
            } else {
                0xe0e0e0
            }))
            .hover(move |el| el.bg(rgb(if primary { 0x3577ef } else { 0x353535 })))
            .when_some(icon, |el, i| el.child(Icon::new(i).size(px(16.))))
            .when(!label.is_empty(), |el| el.child(label))
            .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
            .on_click(cx.listener(move |this, _, w, cx| this.command(id, w, cx)))
    }
}

fn caption(id: &'static str, icon: IconName, area: WindowControlArea) -> impl IntoElement {
    h_flex()
        .id(id)
        .window_control_area(area)
        .w(px(46.))
        .h_full()
        .flex_shrink_0()
        .justify_center()
        .text_color(rgb(0xcccccc))
        .hover(move |el| {
            el.bg(rgb(if id == "exit" { 0xc42b3a } else { 0x333333 }))
                .text_color(rgb(0xffffff))
        })
        .child(Icon::new(icon).size(px(12.)))
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.body.read(cx);
        let pos = body.cursor_position();
        let lines = body.text().lines_len();
        let s = &self.search;
        let count = if s.error.is_some() {
            "Ошибка RegExp".into()
        } else if !s.matches.is_empty() {
            format!("{} из {}", s.index + 1, s.matches.len())
        } else if self.query.read(cx).text().len() > 0 {
            "Не найдено".into()
        } else {
            "Ctrl+F".into()
        };
        let accent = rgb(0x78afff);
        let muted = rgb(0xababab);
        let border = rgb(0x292929);
        v_flex()
            .size_full()
            .bg(rgb(0x141414))
            .text_color(rgb(0xe4e9f2))
            .font_family("Segoe UI")
            .capture_key_down(cx.listener(Self::key))
            .child(
                h_flex()
                    .h(px(52.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .id("drag")
                            .window_control_area(WindowControlArea::Drag)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl_4()
                            .pr_3()
                            .gap_2()
                            .child(img(self.logo.clone()).size(px(34.)).flex_shrink_0())
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("NoteRust"),
                            )
                            .child(div().mx_2().w(px(1.)).h(px(18.)).bg(rgb(0x373737)))
                            .when(self.dirty, |el| {
                                el.child(
                                    div().size(px(7.)).flex_shrink_0().rounded_full().bg(accent),
                                )
                            })
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(0xc8c8c8))
                                    .child(self.name()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .mr_3()
                            .flex_shrink_0()
                            .child(self.button("new", Some(IconName::Plus), "Создать", false, cx))
                            .child(self.button(
                                "open",
                                Some(IconName::FolderOpen),
                                "Открыть",
                                false,
                                cx,
                            ))
                            .child(self.button(
                                "find",
                                Some(IconName::Search),
                                "Поиск",
                                self.show_search,
                                cx,
                            ))
                            .child(self.button("save", None, "Сохранить", false, cx))
                            .child(self.button("as", Some(IconName::Ellipsis), "", false, cx)),
                    )
                    .child(caption(
                        "min",
                        IconName::WindowMinimize,
                        WindowControlArea::Min,
                    ))
                    .child(caption(
                        "max",
                        if window.is_maximized() {
                            IconName::WindowRestore
                        } else {
                            IconName::WindowMaximize
                        },
                        WindowControlArea::Max,
                    ))
                    .child(caption(
                        "exit",
                        IconName::WindowClose,
                        WindowControlArea::Close,
                    )),
            )
            .when(self.show_search, |el| {
                el.child(
                    h_flex()
                        .px_4()
                        .gap_2()
                        .h(px(54.))
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .h(px(34.))
                                .px_2()
                                .gap_2()
                                .rounded_md()
                                .border_1()
                                .border_color(border)
                                .bg(rgb(0x1e1e1e))
                                .child(Icon::new(IconName::Search).size(px(16.)).text_color(muted))
                                .child(div().flex_1().min_w_0().child(
                                    Input::new(&self.query).appearance(false).cleanable(true),
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if s.error.is_some() {
                                            rgb(0xff9393)
                                        } else {
                                            muted
                                        })
                                        .child(count),
                                ),
                        )
                        .child(self.button("case", None, "Aa", s.case, cx))
                        .child(self.button("regex", None, ".*  RegExp", s.pattern, cx))
                        .child(self.button("prev", Some(IconName::ArrowUp), "", false, cx))
                        .child(self.button("next", Some(IconName::ArrowDown), "", false, cx))
                        .child(self.button("close", Some(IconName::Close), "", false, cx)),
                )
            })
            .when_some(s.error.clone(), |el, msg| {
                el.child(
                    div()
                        .px_4()
                        .py_1()
                        .text_sm()
                        .text_color(rgb(0xff9393))
                        .child(msg),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(rgb(0x0d0d0d))
                    .py_2()
                    .font_family("Consolas")
                    .text_size(px(16.))
                    .child(Input::new(&self.body).appearance(false).h_full()),
            )
            .child(
                h_flex()
                    .h(px(32.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::File).size(px(14.)).text_color(accent))
                    .child(self.update_button(cx))
                    .when(self.dirty, |el| {
                        el.child(div().text_color(accent).child("● Изменён"))
                    })
                    .child(div().flex_1())
                    .child(format!(
                        "Стр {} из {}    Стлб {}",
                        pos.line + 1,
                        lines,
                        pos.character + 1
                    ))
                    .child(
                        div()
                            .id("wrap")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(if self.wrap { accent } else { muted })
                            .hover(|el| el.bg(rgb(0x303030)))
                            .on_click(cx.listener(|this, _, w, cx| this.command("wrap", w, cx)))
                            .child(if self.wrap {
                                "Перенос строк вкл."
                            } else {
                                "Перенос строк выкл."
                            }),
                    )
                    .child(if self.crlf { "CRLF" } else { "LF" })
                    .child(if self.bom { "UTF-8 BOM" } else { "UTF-8" }),
            )
    }
}

fn main() {
    #[cfg(windows)]
    let _instance = match instance::acquire() {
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
    Application::new().with_assets(Assets).run(|cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::global_mut(cx).mono_font_family = "Consolas".into();
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitleBar::title_bar_options()),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1050.), px(720.)),
                    cx,
                ))),
                window_min_size: Some(size(px(750.), px(360.))),
                ..Default::default()
            },
            |w, cx| {
                #[cfg(windows)]
                if let Err(e) = instance::register(w) {
                    error(e, w, cx);
                }
                let view = cx.new(|cx| Editor::new(w, cx));
                if let Some(path) = std::env::args_os().nth(1) {
                    view.update(cx, |v, cx| v.load(Some(path.into()), w, cx));
                }
                cx.new(|cx| Root::new(view, w, cx))
            },
        )
        .expect("Не удалось создать окно NoteRust");
        cx.activate(true);
    });
}
