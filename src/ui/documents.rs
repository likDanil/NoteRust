use super::*;
use crate::results::Row;

impl Editor {
    pub(crate) fn confirm_tab_close(&self, w: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab();
        let name = self.tab_name(self.active);
        let full_name = tab
            .path
            .as_ref()
            .map(|_| tab.label())
            .unwrap_or_else(|| name.clone());
        let message = if tab.unavailable() {
            "Исходный файл недоступен. Сохраните копию, чтобы не потерять текст."
        } else if tab.recovered {
            "Текст восстановлен из кэша. Сохраните копию, чтобы не потерять изменения."
        } else {
            "Если закрыть вкладку без сохранения, изменения будут потеряны."
        };
        let editor = cx.weak_entity();
        let id = tab.body.entity_id();
        let finish = move |save: bool, w: &mut Window, cx: &mut App| {
            w.close_dialog(cx);
            let _ = editor.update(cx, |this, cx| {
                if this.tab().body.entity_id() != id || this.dialog_open {
                    return;
                }
                if save {
                    this.save(false, AfterSave::Tab, w, cx);
                } else {
                    this.remove_tab(w, cx);
                }
            });
        };
        w.open_dialog(cx, move |dialog, _, cx| {
            let p = settings::palette(cx);
            let save = finish.clone();
            let discard = finish.clone();
            let confirm = finish.clone();
            centered_dialog(dialog, "Сохранить изменения?", "Закрыть диалог")
                .w(px(464.))
                .overlay_closable(false)
                .on_ok(move |_, w, cx| {
                    confirm(true, w, cx);
                    // The same handler closes the dialog for Enter and a button click.
                    false
                })
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(rgb(p.surface))
                                .child(
                                    Icon::new(IconName::File)
                                        .size(px(16.))
                                        .text_color(rgb(p.accent)),
                                )
                                .child(
                                    div()
                                        .id("document-to-close")
                                        .hint(full_name.clone(), None)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(p.text))
                                        .child(name.clone()),
                                ),
                        )
                        .child(div().text_sm().text_color(rgb(p.muted)).child(message)),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            Button::new("save-tab")
                                .primary()
                                .cursor_pointer()
                                .label("Сохранить")
                                .on_click(move |_, w, cx| save(true, w, cx)),
                        )
                        .child(
                            Button::new("discard-tab")
                                .ghost()
                                .cursor_pointer()
                                .label("Не сохранять")
                                .on_click(move |_, w, cx| discard(false, w, cx)),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("cancel-close")
                                .cursor_pointer()
                                .label("Отмена")
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        ),
                )
        });
    }

    pub(crate) fn tab_name(&self, i: usize) -> String {
        if self.tabs[i].path.is_none() {
            format!("Новый {}", i + 1)
        } else {
            self.tabs[i].name()
        }
    }

    pub(super) fn tab_bar(&self, cx: &Context<Self>) -> Div {
        let p = settings::palette(cx);
        let tabs = self.tabs.iter().enumerate().map(|(i, tab)| {
            let active = i == self.active;
            let name = self.tab_name(i);
            h_flex()
                .id(("tab", i))
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(if tab.dirty {
                    format!("{name}, изменён")
                } else {
                    name.clone()
                })
                .w(px(168.))
                .flex_shrink_0()
                .h_full()
                .border_t_2()
                .border_color(rgb(if active { p.accent } else { p.panel }))
                .bg(rgb(if active { p.canvas } else { p.panel }))
                .text_color(rgb(if active { p.text } else { p.muted }))
                .text_sm()
                .gap_2()
                .pl_3()
                .pr_1()
                .cursor_pointer()
                .hover(move |el| el.bg(rgb(p.hover)))
                .when(tab.dirty, |el| {
                    el.child(div().size(px(6.)).rounded_full().bg(rgb(p.accent)))
                })
                .child(
                    h_flex()
                        .id(("tab-name", i))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(tab.path.is_some(), |el| el.hint(tab.label(), None))
                        .child(div().min_w_0().truncate().child(name.clone())),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if !this.dialog_open && !w.has_active_dialog(cx) {
                        this.activate(i, w, cx);
                    }
                }))
                .child(
                    h_flex()
                        .id(("close-tab", i))
                        .role(Role::Button)
                        .aria_label(format!("Закрыть вкладку {name}"))
                        .cursor_pointer()
                        .hint("Закрыть вкладку", Some("Ctrl+W"))
                        .size(px(23.))
                        .rounded_md()
                        .justify_center()
                        .hover(close_hover)
                        .child(Icon::new(IconName::Close).size(px(13.)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            if !this.dialog_open && !w.has_active_dialog(cx) {
                                this.activate(i, w, cx);
                                this.command("close-tab", w, cx);
                            }
                        })),
                )
        });
        h_flex()
            .h(px(38.))
            .bg(rgb(p.panel))
            .flex_shrink_0()
            .pr_1()
            .gap_1()
            .child(
                h_flex()
                    .id("tabs")
                    .role(Role::TabList)
                    .aria_label("Открытые документы")
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(tabs),
            )
            .when(self.tabs.len() > 1, |el| {
                el.child(self.button("prev-tab", Some(IconName::ChevronLeft), "", false, cx))
                    .child(self.button("next-tab", Some(IconName::ChevronRight), "", false, cx))
            })
    }

    pub(super) fn results_panel(&self, w: &Window, cx: &Context<Self>) -> Div {
        let p = settings::palette(cx);
        let height = if self.results.rows.is_empty() {
            px(38.)
        } else {
            (w.viewport_size().height * 0.32).min(px(300.))
        };
        v_flex()
            .h(height)
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_t_1()
            .border_color(rgb(p.border))
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .text_sm()
                    .child(
                        Icon::new(IconName::Search)
                            .size(px(15.))
                            .text_color(rgb(p.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.results.summary.clone()),
                    )
                    .child(self.button("clear-results", Some(IconName::Close), "", false, cx)),
            )
            .child(
                uniform_list(
                    "search-results",
                    self.results.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| this.result_row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.results.scroll)
                .flex_1()
                .min_h_0(),
            )
    }

    fn result_row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let p = settings::palette(cx);
        let row = h_flex().h(px(26.)).px_3().text_sm().overflow_hidden();
        match &self.results.rows[i] {
            Row::File(label) => row
                .id(("result-file", i))
                .hint(label.clone(), None)
                .bg(rgb(p.tint))
                .text_color(rgb(p.accent))
                .child(div().truncate().child(label.clone()))
                .into_any_element(),
            Row::Hit {
                line,
                before,
                matched,
                after,
                ..
            } => row
                .id(("hit", i))
                .role(Role::Button)
                .aria_label(format!("Строка {line}. {before}{matched}{after}"))
                .cursor_pointer()
                .font_family("Consolas")
                .whitespace_nowrap()
                .when(self.results.selected == Some(i), |el| el.bg(rgb(p.tint)))
                .hover(move |el| el.bg(rgb(p.hover)))
                .child(
                    div()
                        .w(px(86.))
                        .flex_shrink_0()
                        .text_color(rgb(p.muted))
                        .child(format!("Стр. {line}")),
                )
                .child(div().flex_shrink_0().child(before.clone()))
                .child(
                    div()
                        .flex_shrink_0()
                        .bg(rgb(p.highlight))
                        .text_color(rgb(p.highlight_text))
                        .child(if matched.is_empty() {
                            "│".into()
                        } else {
                            matched.clone()
                        }),
                )
                .child(div().min_w_0().truncate().child(after.clone()))
                .on_click(cx.listener(move |this, _, w, cx| this.jump_result(i, w, cx)))
                .into_any_element(),
        }
    }
}
