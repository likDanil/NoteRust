use super::*;

struct FindWindow {
    editor: WeakEntity<Editor>,
    main: AnyWindowHandle,
    query: Entity<InputState>,
    button_press: Option<Point<Pixels>>,
}

fn save_bounds(w: &Window) {
    if let Err(e) = settings::save_find_bounds(w.window_bounds().get_bounds()) {
        eprintln!("Не удалось сохранить положение поиска. {e}");
    }
}

#[cfg(windows)]
fn hwnd(w: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(w).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(raw)) => raw.hwnd.get(),
        _ => 0,
    }
}

#[cfg(windows)]
fn set_owner(w: &Window, owner: isize) {
    use windows_sys::Win32::{Graphics::Dwm::*, UI::WindowsAndMessaging::*};
    let handle = hwnd(w) as windows_sys::Win32::Foundation::HWND;
    if owner != 0 && !handle.is_null() {
        // Both windows belong to the same UI thread. Ownership keeps search above
        // its document without making it modal or topmost over other apps.
        unsafe {
            SetWindowLongPtrW(handle, GWLP_HWNDPARENT, owner);
            // The owned window already stays off the taskbar. A tool caption
            // would leave native controls visible through the transparent surface.
            let ex = GetWindowLongW(handle, GWL_EXSTYLE) as u32;
            SetWindowLongW(
                handle,
                GWL_EXSTYLE,
                (ex & !(WS_EX_APPWINDOW | WS_EX_TOOLWINDOW)) as i32,
            );
            let style = GetWindowLongW(handle, GWL_STYLE) as u32;
            SetWindowLongW(
                handle,
                GWL_STYLE,
                (style & !(WS_CAPTION | WS_SYSMENU | WS_MAXIMIZEBOX)) as i32,
            );
            // GPUI paints the rounded border and handles resizing. Keep the
            // resizable frame style, but suppress DWM's full window shadow.
            let policy = DWMNCRP_DISABLED;
            let result = DwmSetWindowAttribute(
                handle,
                DWMWA_NCRENDERING_POLICY as u32,
                std::ptr::from_ref(&policy).cast(),
                size_of_val(&policy) as u32,
            );
            if result < 0 {
                eprintln!("Не удалось отключить тень окна поиска: {result:#x}");
            }
            SetWindowPos(
                handle,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    }
}

impl Editor {
    // GPUI only paints the native selection while the document window is active.
    pub(crate) fn highlight_inactive_match(&mut self, w: &Window, cx: &mut App) {
        use gpui_component::input::{RangeDecoration, RangeDecorationStyle};
        if let Some(old) = self.find_highlight.take() {
            old.dispose(cx);
        }
        if w.is_window_active() || !self.show_search || self.scope != Scope::Current {
            return;
        }
        let Some(range) = self.search.matches.get(self.search.index) else {
            return;
        };
        let body = &self.tab().body;
        if range.is_empty() || body.read(cx).selected_range() != *range {
            return;
        }
        let mark = RangeDecoration::new(range.clone())
            .with_style(RangeDecorationStyle::Fill)
            .with_color(Hsla::from(rgb(settings::palette(cx).accent)).opacity(0.35));
        self.find_highlight = Some(body.update(cx, |state, cx| {
            state.create_range_decorations_collection(vec![mark], cx)
        }));
    }

    pub(crate) fn close_find(&mut self, cx: &mut App) {
        self.show_search = false;
        if let Some(handle) = self.find_window.take() {
            let _ = handle.update(cx, |_, w, _| {
                save_bounds(w);
                w.remove_window();
            });
        }
    }

    pub(crate) fn open_find(&mut self, w: &Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.find_window {
            if handle.update(cx, |_, w, _| w.activate_window()).is_ok() {
                return;
            }
        } else if self.show_search {
            return; // Window creation is already queued.
        }
        self.show_search = true;
        self.find_window = None;
        let min = size(px(440.), px(166.));
        let saved = settings::find_bounds();
        let display = saved.and_then(|b| {
            cx.displays()
                .into_iter()
                .find(|d| d.bounds().contains(&b.center()))
        });
        let mut bounds = saved.filter(|_| display.is_some()).unwrap_or_else(|| {
            Bounds::centered_at(w.bounds().center(), size(px(500.), min.height))
        });
        let display = display.or_else(|| w.display(cx));
        if let Some(d) = &display {
            let area = d.visible_bounds();
            bounds.size.width = bounds.size.width.max(min.width).min(area.size.width);
            bounds.size.height = bounds.size.height.max(min.height).min(area.size.height);
            bounds.origin.x = bounds
                .origin
                .x
                .clamp(area.left(), area.right() - bounds.size.width);
            bounds.origin.y = bounds
                .origin
                .y
                .clamp(area.top(), area.bottom() - bounds.size.height);
        }
        let main = w.window_handle();
        #[cfg(windows)]
        let owner = hwnd(w);
        let editor = cx.weak_entity();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: display.map(|d| d.id()),
                window_min_size: Some(min),
                window_background: WindowBackgroundAppearance::Transparent,
                titlebar: None,
                is_minimizable: false,
                is_resizable: true,
                is_movable: true,
                app_owns_titlebar_drag: true,
                ..Default::default()
            },
            move |w, cx| {
                w.set_window_title("Поиск — NoteRust");
                let handle = w.window_handle();
                let view = cx.new(|cx| {
                    let initial = editor
                        .upgrade()
                        .map(|e| e.read(cx).query.clone())
                        .unwrap_or_default();
                    let query = cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder("Введите текст для поиска")
                            .default_value(initial)
                    });
                    query.focus_handle(cx).focus(w, cx);
                    let view = FindWindow {
                        editor,
                        main,
                        query,
                        button_press: None,
                    };
                    view.listen(w, cx);
                    view
                });
                let opened = view.read(cx).editor.clone().update(cx, |this, cx| {
                    if !this.show_search || this.find_window.is_some() {
                        return false;
                    }
                    this.find_window = Some(handle);
                    cx.notify();
                    true
                });
                if matches!(opened, Ok(true)) {
                    #[cfg(windows)]
                    set_owner(w, owner);
                } else {
                    w.remove_window();
                }
                cx.new(|cx| Root::new(view, w, cx).bg(transparent_black()))
            },
        );
        cx.spawn_in(w, async move |editor, cx| {
            if let Err(e) = opening.await {
                let _ = editor.update_in(cx, |this, w, cx| {
                    this.show_search = false;
                    error(e, w, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl FindWindow {
    fn draggable(&self, button: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        button.occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.button_press = Some(event.position)
            }),
        )
    }

    // Ordinary clicks stay with the buttons. Hand a drag to the OS even if
    // the pointer has already left the original button or the window.
    fn drag_listener(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                let reset = view.clone();
                w.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = reset.update(cx, |this, _| this.button_press = None);
                    }
                });
                w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                    if !phase.capture() || !event.dragging() {
                        return;
                    }
                    let _ = view.update(cx, |this, cx| {
                        let Some(start) = this.button_press else {
                            return;
                        };
                        let delta = event.position - start;
                        if delta.x.abs().max(delta.y.abs()) < px(5.) {
                            return;
                        }
                        this.button_press = None;
                        cx.stop_propagation();
                        #[cfg(windows)]
                        {
                            use windows_sys::Win32::UI::{
                                Input::KeyboardAndMouse::ReleaseCapture, WindowsAndMessaging::*,
                            };
                            let handle = hwnd(w) as windows_sys::Win32::Foundation::HWND;
                            if !handle.is_null() {
                                // Queue the native move loop outside GPUI's input callback.
                                unsafe {
                                    ReleaseCapture();
                                    PostMessageW(
                                        handle,
                                        WM_SYSCOMMAND,
                                        (SC_MOVE | HTCAPTION) as usize,
                                        GetMessagePos() as isize,
                                    );
                                }
                            }
                        }
                        #[cfg(not(windows))]
                        w.start_window_move();
                    });
                });
            },
        )
        .absolute()
    }

    fn dispatch(
        &self,
        cx: &mut App,
        action: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) {
        let main = self.main;
        let editor = self.editor.clone();
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, w, cx| {
                let _ = editor.update(cx, |this, cx| action(this, w, cx));
            });
        });
    }

    fn listen(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.upgrade() {
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        }
        cx.observe_window_activation(w, |_, _, cx| cx.notify())
            .detach();
        cx.subscribe(&self.query, |this, query, event, cx| {
            if matches!(event, InputEvent::Change) {
                let value = query.read(cx).value();
                this.dispatch(cx, move |editor, w, cx| {
                    editor.query = value;
                    editor.refresh(true, w, cx);
                });
            }
        })
        .detach();
        let editor = self.editor.clone();
        w.on_window_should_close(cx, move |w, cx| {
            save_bounds(w);
            let _ = editor.update(cx, |this, cx| {
                if this.find_window == Some(w.window_handle()) {
                    this.find_window = None;
                    this.show_search = false;
                    cx.notify();
                }
            });
            true
        });
    }

    fn command(&self, id: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if id != "close" {
            self.query.focus_handle(cx).focus(w, cx);
        }
        self.dispatch(cx, move |editor, w, cx| editor.command(id, w, cx));
    }

    fn button(
        &self,
        id: &'static str,
        icon: Option<IconName>,
        label: &'static str,
        active: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = settings::palette(cx);
        let button = Editor::button_base(id, icon, label, active, cx)
            .bg(transparent_black())
            .text_size(px(13.))
            .flex_shrink_0()
            .when(matches!(id, "find" | "find-tabs" | "find-folder"), |tab| {
                tab.role(Role::Tab)
                    .aria_selected(active)
                    .relative()
                    .rounded(px(4.))
                    .when(active, |tab| {
                        tab.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(8.))
                                .right(px(8.))
                                .h(px(2.))
                                .rounded_full()
                                .bg(rgb(p.accent)),
                        )
                    })
            })
            .when(matches!(id, "prev" | "next" | "close"), |b| {
                b.size(px(32.)).px_0().text_color(rgb(p.text))
            })
            .when(id == "folder", |b| b.h(px(28.)).bg(rgb(p.surface)));
        let button = if id == "close" {
            button.occlude()
        } else {
            self.draggable(button, cx)
        };
        button.on_click(cx.listener(move |this, _, w, cx| this.command(id, w, cx)))
    }

    fn option(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = settings::palette(cx);
        let control = h_flex()
            .id(id)
            .role(Role::CheckBox)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .aria_label(label)
            .h(px(26.))
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .hover(move |el| el.text_color(rgb(p.accent)))
            .child(
                h_flex()
                    .size(px(16.))
                    .rounded(px(4.))
                    .justify_center()
                    .border_1()
                    .border_color(rgb(if checked { p.primary } else { p.muted }))
                    .bg(rgb(if checked { p.primary } else { p.canvas }))
                    .when(checked, |el| {
                        el.child(
                            Icon::new(IconName::Check)
                                .size(px(13.))
                                .text_color(rgb(0xffffff)),
                        )
                    }),
            )
            .child(label);
        self.draggable(control, cx)
            .on_click(cx.listener(move |this, _, w, cx| this.command(id, w, cx)))
    }
}

impl Render for FindWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            w.remove_window();
            return div();
        };
        let editor = editor.read(cx);
        let p = settings::palette(cx);
        let s = &editor.search;
        let local = editor.scope == Scope::Current;
        let status = if let Some(err) = &s.error {
            err.clone()
        } else if self.query.read(cx).text().len() == 0 {
            "Введите текст".into()
        } else if !local {
            "Enter — найти все".into()
        } else if s.matches.is_empty() {
            "Совпадений нет".into()
        } else {
            format!("{} из {}", s.index + 1, s.matches.len())
        };
        let folder = editor
            .folder
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Выберите папку для поиска".into());
        let active = w.is_window_active();
        let maximized = w.is_maximized();
        v_flex()
            .size_full()
            .relative()
            .font_family("Segoe UI")
            .text_color(rgb(p.text))
            .when(!maximized, |el| el.rounded(px(8.)))
            .opacity(if active { 1. } else { 0.84 })
            .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                let key = &e.keystroke;
                let id = match (key.modifiers.control, key.key.as_str()) {
                    (true, "," | "б") => "settings",
                    (true, "f" | "а") if key.modifiers.shift => "find-tabs",
                    (true, "f" | "а") => "find",
                    (false, "escape") => "close",
                    (_, "f4") if key.modifiers.alt => "close",
                    (false, "enter") if !local => "all",
                    (false, "enter" | "f3") if key.modifiers.shift => "prev",
                    (false, "enter" | "f3") => "next",
                    _ => return,
                };
                cx.stop_propagation();
                w.prevent_default();
                this.command(id, w, cx);
            }))
            .px(px(14.))
            .py(px(10.))
            .gap(px(8.))
            .child(self.drag_listener(cx))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .window_control_area(WindowControlArea::Drag),
            )
            .border_1()
            .border_color(rgb(p.border))
            .bg(Hsla::from(rgb(p.panel)).opacity(if active { 1. } else { 0.74 }))
            .text_size(px(13.))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("search-scopes")
                            .role(Role::TabList)
                            .aria_label("Область поиска")
                            .gap_1()
                            .child(self.button("find", None, "В документе", local, cx))
                            .child(self.button(
                                "find-tabs",
                                None,
                                "Во вкладках",
                                editor.scope == Scope::Open,
                                cx,
                            ))
                            .child(self.button(
                                "find-folder",
                                None,
                                "В папке",
                                editor.scope == Scope::Folder,
                                cx,
                            )),
                    )
                    .child(div().flex_1())
                    .child(self.button("close", Some(IconName::Close), "", false, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().occlude().min_w_0().flex_1().child(
                            Input::new(&self.query)
                                .aria_label("Текст для поиска")
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .size(px(15.))
                                        .text_color(rgb(p.muted)),
                                )
                                .when(self.query.read(cx).text().len() > 0, |input| {
                                    input.suffix(
                                        h_flex()
                                            .id("clear-query")
                                            .role(Role::Button)
                                            .aria_label("Очистить поиск")
                                            .size(px(24.))
                                            .justify_center()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(close_hover)
                                            .hint("Очистить поиск", None)
                                            .child(Icon::new(IconName::Close).size(px(14.)))
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.query
                                                    .update(cx, |q, cx| q.set_value("", w, cx));
                                                this.query.focus_handle(cx).focus(w, cx);
                                            })),
                                    )
                                }),
                        ),
                    )
                    .when(local, |el| {
                        el.child(
                            h_flex()
                                .rounded_md()
                                .bg(rgb(p.surface))
                                .child(self.button("prev", Some(IconName::ArrowUp), "", false, cx))
                                .child(div().h(px(16.)).w(px(1.)).bg(rgb(p.border)))
                                .child(self.button(
                                    "next",
                                    Some(IconName::ArrowDown),
                                    "",
                                    false,
                                    cx,
                                )),
                        )
                    })
                    .child(
                        self.draggable(h_flex().id("find-all"), cx)
                            .role(Role::Button)
                            .aria_label("Найти все совпадения")
                            .h(px(32.))
                            .flex_shrink_0()
                            .font_weight(FontWeight::MEDIUM)
                            .px_3()
                            .cursor_pointer()
                            .rounded_md()
                            .text_color(rgb(0xffffff))
                            .bg(rgb(p.primary))
                            .hover(move |el| el.bg(rgb(p.primary_hover)))
                            .child("Найти все")
                            .on_click(cx.listener(|this, _, w, cx| this.command("all", w, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(18.))
                    .px(px(2.))
                    .child(self.option("case", "Учитывать регистр", s.case, cx))
                    .child(self.option("word", "Слово целиком", s.word, cx))
                    .child(self.option("regex", "RegExp", s.pattern, cx)),
            )
            .child(
                h_flex()
                    .min_h(px(28.))
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .when(editor.scope == Scope::Folder, |row| {
                        row.child(self.button(
                            "folder",
                            Some(IconName::FolderOpen),
                            "Папка…",
                            false,
                            cx,
                        ))
                        .child(
                            div()
                                .id("search-folder")
                                .hint(folder.clone(), None)
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(folder),
                        )
                    })
                    .child(
                        div()
                            .id("search-status")
                            .hint(status.clone(), None)
                            .min_w_0()
                            .truncate()
                            .when(s.error.is_some(), |el| el.text_color(rgb(p.warning)))
                            .child(status),
                    ),
            )
    }
}
