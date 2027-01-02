mod documents;
mod find;
mod save;
use super::*;
use gpui_component::{ElementExt, Icon, IconName, h_flex, input::Input, v_flex};
use gpui_component::{
    button::{Button, ButtonVariants},
    dialog::{Dialog, DialogEntrance},
    menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
};

impl Editor {
    fn language_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let editor = cx.weak_entity();
        let manual = self.tab().manual_language;
        let language = self.tab().body.read(cx).language_name();
        let label = syntax::MODES
            .iter()
            .find(|(id, _)| *id == language.as_str())
            .map(|(_, title)| (*title).to_owned())
            .unwrap_or_else(|| language.to_uppercase());
        Button::new("syntax-language")
            .ghost()
            .label(label)
            .cursor_pointer()
            .accessibility_label("Язык подсветки")
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(px(360.));
                for &(id, title) in syntax::MODES {
                    let editor = editor.clone();
                    menu = menu.item(
                        PopupMenuItem::new(title)
                            .checked(manual.unwrap_or("") == id)
                            .on_click(move |_, w, cx| {
                                let _ = editor.update(cx, |this, cx| {
                                    let tab = &mut this.tabs[this.active];
                                    tab.manual_language = (!id.is_empty()).then_some(id);
                                    if id.is_empty() {
                                        let language = syntax::automatic(
                                            tab.path.as_deref(),
                                            &tab.body.read(cx).value(),
                                        );
                                        tab.apply_language(&language, cx);
                                    } else {
                                        tab.apply_language(id, cx);
                                    }
                                    tab.body.focus_handle(cx).focus(w, cx);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn update_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = settings::palette(cx);
        let version = format!("v{}", update::VERSION);
        let (label, message) = match &self.update {
            UpdateStatus::Idle => (version, "Проверить обновления".to_string()),
            UpdateStatus::Checking => (
                "Обновления…".into(),
                "Проверка и загрузка из GitHub Releases".into(),
            ),
            UpdateStatus::Current => (
                version,
                "Новых релизов нет. Нажмите для повторной проверки".into(),
            ),
            UpdateStatus::Installed { version, .. } => (
                "Перезапустить".into(),
                format!("Запустить NoteRust v{version} с открытыми вкладками"),
            ),
            UpdateStatus::Failed(reason) => ("Повторить обновление".into(), reason.clone()),
        };
        div()
            .id("update")
            .role(Role::Button)
            .aria_label(format!("{label}. {message}"))
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(match self.update {
                UpdateStatus::Failed(_) => p.warning,
                _ => p.accent,
            }))
            .hover(move |el| el.bg(rgb(p.hover)))
            .hint(message, None)
            .on_click(cx.listener(|this, _, w, cx| {
                if matches!(this.update, UpdateStatus::Installed { .. }) {
                    this.restart_updated(w, cx);
                } else {
                    this.check_updates(cx);
                }
            }))
            .child(label)
    }

    fn update_banner(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let UpdateStatus::Installed {
            version,
            show_banner: true,
            ..
        } = &self.update
        else {
            return None;
        };
        let p = settings::palette(cx);
        let action = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .rounded_md()
                .px_3()
                .py_1()
                .hover(move |el| el.bg(rgb(p.hover)))
                .child(label)
        };
        Some(
            h_flex()
                .flex_shrink_0()
                .bg(rgb(p.tint))
                .px_4()
                .py_2()
                .gap_2()
                .text_sm()
                .child(
                    div()
                        .flex_1()
                        .child(format!("NoteRust v{version} готов к запуску"))
                        .child(div().text_xs().text_color(rgb(p.muted)).child(
                            "После перезапуска вкладки и несохранённые правки восстановятся.",
                        )),
                )
                .child(
                    action("update-later", "Позже").on_click(cx.listener(|this, _, _, cx| {
                        if let UpdateStatus::Installed { show_banner, .. } = &mut this.update {
                            *show_banner = false;
                            cx.notify();
                        }
                    })),
                )
                .child(
                    action("update-restart", "Перезапустить")
                        .bg(rgb(p.surface))
                        .text_color(rgb(p.accent))
                        .font_weight(FontWeight::SEMIBOLD)
                        .on_click(cx.listener(|this, _, w, cx| this.restart_updated(w, cx))),
                ),
        )
    }

    fn button(
        &self,
        id: &'static str,
        icon: Option<IconName>,
        label: &'static str,
        active: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        Self::button_base(id, icon, label, active, cx)
            .on_click(cx.listener(move |this, _, w, cx| this.command(id, w, cx)))
    }

    fn button_base(
        id: &'static str,
        icon: Option<IconName>,
        label: &'static str,
        active: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let p = settings::palette(cx);
        let (tip, keys) = match id {
            "settings" => ("Настройки", Some("Ctrl+,")),
            "new" => ("Новый документ", Some("Ctrl+N")),
            "open" => ("Открыть файл", Some("Ctrl+O")),
            "find" => ("Найти в документе", Some("Ctrl+F")),
            "find-tabs" => ("Все открытые вкладки", Some("Ctrl+Shift+F")),
            "find-folder" => ("Поиск в папке и подпапках", None),
            "folder" => ("Выбрать папку", None),
            "word" => ("Искать только целые слова", None),
            "prev-tab" => ("Предыдущая вкладка", Some("Ctrl+Shift+Tab")),
            "next-tab" => ("Следующая вкладка", Some("Ctrl+Tab")),
            "clear-results" => ("Закрыть результаты", None),
            "prev" => ("Предыдущее совпадение", Some("Shift+F3")),
            "next" => ("Следующее совпадение", Some("F3")),
            "case" => ("Учитывать регистр", None),
            "regex" => ("Регулярное выражение", None),
            _ => ("Закрыть поиск", Some("Esc")),
        };
        h_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(tip)
            .h(px(32.))
            .px_2()
            .gap_1p5()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if active { p.tint } else { p.surface }))
            .text_color(rgb(if active { p.accent } else { p.text }))
            .hover(move |el| {
                if matches!(id, "close" | "clear-results") {
                    close_hover(el)
                } else {
                    el.bg(rgb(p.hover))
                }
            })
            .when_some(icon, |el, i| el.child(Icon::new(i).size(px(16.))))
            .when(!label.is_empty(), |el| el.child(label))
            .hint(tip, keys)
    }

    fn save_button(&self, cx: &Context<Self>) -> Div {
        let editor = cx.weak_entity();
        let p = settings::palette(cx);
        let save = Button::new("save")
            .primary()
            .rounded(px(0.))
            .cursor_pointer()
            .label("Сохранить")
            .on_click(cx.listener(|this, _, w, cx| this.command("save", w, cx)));

        let options = Button::new("save-options")
            .primary()
            .rounded(px(0.))
            .cursor_pointer()
            .icon(IconName::ChevronDown)
            .accessibility_label("Варианты сохранения");

        let options = options.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let editor = editor.clone();
            menu.min_w(px(258.)).item(
                PopupMenuItem::element(move |_, _| {
                    h_flex()
                        .flex_1()
                        .gap_3()
                        .justify_between()
                        .cursor_pointer()
                        .child("Сохранить как…")
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child("Ctrl+Shift+S"),
                        )
                })
                .icon(IconName::File)
                .on_click(move |_, w, cx| {
                    let _ = editor.update(cx, |this, cx| this.command("as", w, cx));
                }),
            )
        });
        h_flex()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(p.primary))
            .cursor_pointer()
            .child(
                h_flex()
                    .id("save-hint")
                    .hint("Сохранить", Some("Ctrl+S"))
                    .child(save),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(rgba(0xffffff66)))
            .child(
                h_flex()
                    .id("options-hint")
                    .hint("Варианты сохранения", None)
                    .child(options),
            )
    }
}

pub(super) fn centered_dialog(dialog: Dialog, title: &'static str, close: &'static str) -> Dialog {
    let header = h_flex().w_full().justify_between().child(title).child(
        h_flex()
            .id("close-dialog")
            .role(Role::Button)
            .aria_label(close)
            .size(px(28.))
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .hover(close_hover)
            .hint(close, Some("Esc"))
            .child(Icon::new(IconName::Close).size(px(16.)))
            .on_click(|_, w, cx| w.close_dialog(cx)),
    );
    dialog
        .centered()
        .entrance(DialogEntrance::Fade)
        .close_button(false)
        .title(header)
}

fn close_hover(style: StyleRefinement) -> StyleRefinement {
    style.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
}

struct Hint {
    target: Bounds<Pixels>,
    text: SharedString,
    keys: Option<&'static str>,
}

trait CenteredHint: StatefulInteractiveElement + ParentElement + Sized {
    fn hint(self, text: impl Into<SharedString>, keys: Option<&'static str>) -> Self {
        let text = text.into();
        let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let target = bounds.clone();
        self.on_prepaint(move |rect, _, _| bounds.set(rect))
            .tooltip_show_delay(std::time::Duration::from_millis(100))
            .tooltip(move |_, cx| {
                cx.new(|_| Hint {
                    target: target.get(),
                    text: text.clone(),
                    keys,
                })
                .into()
            })
    }
}

impl CenteredHint for Stateful<Div> {}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = settings::palette(cx);
        let bubble = h_flex()
            .gap_3()
            .rounded_lg()
            .px_3()
            .py_2()
            .shadow_lg()
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(px(13.))
            .font_family("Segoe UI")
            .text_color(rgb(p.text))
            .child(div().max_w(px(320.)).min_w_0().child(self.text.clone()))
            .when_some(self.keys, |el, keys| {
                el.child(h_flex().gap_1().children(keys.split('+').map(|key| {
                    div()
                        .px_1()
                        .py_0p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted))
                        .child(key)
                })))
            });
        anchored()
            .anchor(Anchor::TopCenter)
            .attach(self.target, Anchor::BottomCenter)
            .offset(point(px(0.), px(6.)))
            .snap_to_window_with_margin(px(6.))
            .child(bubble)
    }
}

fn window_controls(window: &Window, cx: &App) -> Div {
    let p = settings::palette(cx);
    use WindowControlArea::{Close, Max, Min};
    let maximize = if window.is_maximized() {
        (Max, "Восстановить", "\u{e923}")
    } else {
        (Max, "Развернуть", "\u{e922}")
    };
    let controls = [
        (Min, "Свернуть", "\u{e921}"),
        maximize,
        (Close, "Закрыть", "\u{e8bb}"),
    ];
    let color = if window.is_window_active() {
        p.text
    } else {
        p.muted
    };
    h_flex()
        .flex_none()
        .h_full()
        .children(controls.map(|(area, name, glyph)| {
            h_flex()
                .id(name)
                .role(Role::Button)
                .aria_label(name)
                .window_control_area(area)
                .justify_center()
                .w(px(46.))
                .h_full()
                .font_family("Segoe MDL2 Assets")
                .text_size(px(10.))
                .text_color(rgb(color))
                .hover(move |el| {
                    el.bg(rgb(if area == Close { 0xc42b1c } else { p.hover }))
                        .text_color(rgb(if area == Close { 0xffffff } else { p.text }))
                })
                .child(glyph)
        }))
}

impl Editor {
    #[cfg_attr(all(debug_assertions, feature = "hot-reload"), inline(never))]
    pub(super) fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = settings::palette(cx);
        let body = self.tab().body.read(cx);
        let pos = body.cursor_position();
        let lines = body.text().lines_len();
        let menu_target = self.tab().body.clone();

        let accent = rgb(p.accent);
        let muted = rgb(p.muted);
        let border = rgb(p.border);
        v_flex()
            .size_full()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .font_family("Segoe UI")
            .capture_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                if this.dialog_open || w.has_active_dialog(cx) {
                    return;
                }
                for path in paths.paths().iter().filter(|p| p.is_file()) {
                    this.load(Some(path.clone()), w, cx);
                }
            }))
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
                            .child(div().mx_2().w(px(1.)).h(px(18.)).bg(rgb(p.border)))
                            .when(self.tab().dirty, |el| {
                                el.child(
                                    div().size(px(7.)).flex_shrink_0().rounded_full().bg(accent),
                                )
                            })
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(p.muted))
                                    .child(self.tab_name(self.active)),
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
                            .child(self.save_button(cx))
                            .child(self.button(
                                "settings",
                                Some(IconName::Settings),
                                "",
                                false,
                                cx,
                            )),
                    )
                    .when(!window.is_fullscreen(), |el| {
                        el.child(window_controls(window, cx))
                    }),
            )
            .child(self.tab_bar(cx))
            .children(self.update_banner(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(rgb(p.canvas))
                    .py_2()
                    .relative()
                    .child(self.zoom_listener(cx))
                    .child(
                        gpui_component::input::Editor::new(&self.tab().body)
                            .aria_label(self.tab_name(self.active))
                            .appearance(false)
                            // Keep the editor's right-click selection handling, skip the native menu.
                            .context_menu(|menu, _, _| menu)
                            .font_family("Consolas")
                            .text_size(self.zoom.size())
                            .h_full(),
                    )
                    .context_menu(move |menu, _, cx| {
                        use gpui_component::input::{Copy, Cut, Paste, SelectAll};

                        let caps = menu_target.read(cx).context_menu_capabilities();
                        let editable = !caps.is_disabled() && !caps.is_readonly();
                        let copyable = caps.is_copyable();
                        menu.action_context(menu_target.focus_handle(cx))
                            .min_w(px(220.))
                            .menu_with_disabled("Вырезать", Box::new(Cut), !editable || !copyable)
                            .menu_with_disabled("Копировать", Box::new(Copy), !copyable)
                            .menu_with_disabled("Вставить", Box::new(Paste), !editable)
                            .separator()
                            .menu("Выделить всё", Box::new(SelectAll))
                    }),
            )
            .when(self.results.visible, |el| {
                el.child(self.results_panel(window, cx))
            })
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
                    .when(cfg!(all(debug_assertions, feature = "hot-reload")), |el| {
                        el.child("HMR")
                    })
                    .when(!cfg!(all(debug_assertions, feature = "hot-reload")), |el| {
                        el.child(self.update_button(cx))
                    })
                    .when(self.session.failed, |el| {
                        el.child(
                            div()
                                .text_color(rgb(p.warning))
                                .child("Ошибка записи сессии"),
                        )
                    })
                    .when(self.tab().recovered, |el| {
                        el.child(
                            div()
                                .text_color(rgb(p.warning))
                                .child("Из кэша · Сохранить как…"),
                        )
                    })
                    .when(self.tab().dirty, |el| {
                        el.child(div().text_color(accent).child("● Изменён"))
                    })
                    .child(div().flex_1())
                    .child(self.language_button(cx))
                    .child(format!(
                        "Стр {} из {}    Стлб {}",
                        pos.line + 1,
                        lines,
                        pos.character + 1
                    ))
                    .child(
                        div()
                            .id("wrap")
                            .role(Role::CheckBox)
                            .aria_label("Перенос строк")
                            .aria_toggled(if self.wrap {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .hint("Переносить длинные строки по ширине окна", None)
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(if self.wrap { accent } else { muted })
                            .hover(move |el| el.bg(rgb(p.hover)))
                            .on_click(cx.listener(|this, _, w, cx| this.command("wrap", w, cx)))
                            .child(if self.wrap {
                                "Перенос строк вкл."
                            } else {
                                "Перенос строк выкл."
                            }),
                    )
                    .child(if self.tab().crlf { "CRLF" } else { "LF" })
                    .child(if self.tab().bom { "UTF-8 BOM" } else { "UTF-8" }),
            )
    }
}
