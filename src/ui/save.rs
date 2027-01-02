use super::*;

const TYPES: &[(&str, &str)] = &[
    ("txt", "Текст"),
    ("noterust", "Документ NoteRust"),
    ("md", "Markdown"),
    ("json", "JSON"),
    ("csv", "CSV"),
    ("html", "HTML"),
    ("xml", "XML"),
    ("log", "Журнал"),
    ("ini", "Конфигурация"),
    ("", "Без расширения"),
];

fn extension(name: &str) -> &str {
    Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
}

fn with_type(name: &str, ext: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    if ext.is_empty() {
        stem.to_owned()
    } else {
        format!("{stem}.{ext}")
    }
}

fn valid_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        base.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) && !base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"))
        .is_some_and(|s| s.chars().count() == 1 && "123456789¹²³".contains(s))
}

struct SaveForm {
    editor: WeakEntity<Editor>,
    document: EntityId,
    next: AfterSave,
    name: Entity<InputState>,
    folder: PathBuf,
    overwrite: Option<PathBuf>,
    problem: Option<String>,
}

impl Editor {
    pub(crate) fn open_save_dialog(&self, next: AfterSave, w: &mut Window, cx: &mut Context<Self>) {
        let mut filename = self.tab_name(self.active);
        if self.tab().path.is_none() {
            filename.push_str(".txt");
        }
        let folder = self
            .tab()
            .path
            .as_deref()
            .and_then(Path::parent)
            .filter(|dir| dir.is_dir())
            .map(Path::to_owned)
            .or_else(|| dirs::document_dir().filter(|dir| dir.is_dir()))
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let end = Path::new(&filename)
            .file_stem()
            .map_or(filename.len(), |s| s.len());
        let name = cx.new(|cx| InputState::new(w, cx).default_value(filename));
        let editor = cx.weak_entity();
        let document = self.tab().body.entity_id();
        let form = cx.new(|cx: &mut Context<SaveForm>| {
            cx.subscribe(&name, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.reset(cx);
                }
            })
            .detach();
            SaveForm {
                editor,
                document,
                next,
                name: name.clone(),
                folder,
                overwrite: None,
                problem: None,
            }
        });
        w.open_dialog(cx, move |dialog, _, _| {
            let submit = form.clone();
            centered_dialog(dialog, "Сохранить как", "Закрыть диалог")
                .w(px(498.))
                .overlay_closable(false)
                .child(form.clone())
                .on_ok(move |_, w, cx| {
                    submit.update(cx, |this, cx| this.submit(false, w, cx));
                    false
                })
        });
        w.on_next_frame(move |w, cx| {
            if w.has_active_dialog(cx) {
                name.focus_handle(cx).focus(w, cx);
                name.update(cx, |state, cx| state.set_selected_range(0..end, cx));
            }
        });
    }
}

impl SaveForm {
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.overwrite = None;
        cx.notify();
    }

    fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let picker = AsyncFileDialog::new()
            .set_parent(w)
            .set_directory(&self.folder);
        let form = cx.weak_entity();
        let _ = self.editor.update(cx, |editor, cx| {
            editor.dialog(picker.pick_folder(), w, cx, move |_, folder, _, cx| {
                if let Some(folder) = folder {
                    let _ = form.update(cx, |this, cx| {
                        this.folder = folder.path().to_owned();
                        this.reset(cx);
                    });
                }
            });
        });
    }

    fn submit(&mut self, confirmed: bool, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value();
        if !valid_name(&name) {
            self.problem = Some("Введите допустимое имя файла без пути.".into());
            cx.notify();
            return;
        }
        let path = self.folder.join(name.as_str());
        let replace = confirmed && self.overwrite.as_ref() == Some(&path);
        self.reset(cx);
        if path.is_dir() {
            self.problem = Some("В этой папке уже есть каталог с таким именем.".into());
            return;
        }
        if !replace && path.exists() {
            self.overwrite = Some(path);
            return;
        }
        let result = self.editor.update(cx, |editor, cx| {
            if editor.dialog_open || editor.tab().body.entity_id() != self.document {
                return Err(io::Error::other("Активная вкладка изменилась."));
            }
            editor.save_to(path, replace, w, cx)?;
            w.close_dialog(cx);
            editor.proceed(self.next, w, cx);
            Ok(())
        });
        match result {
            Ok(Ok(())) => (),
            Ok(Err(e)) => self.problem = Some(e.to_string()),
            Err(e) => self.problem = Some(e.to_string()),
        }
    }
}

impl Render for SaveForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = settings::palette(cx);
        let name = self.name.read(cx).value();
        let ext = extension(&name);
        let label = |ext: &str, title: &str| {
            if ext.is_empty() {
                title.to_owned()
            } else {
                format!("{title} (.{ext})")
            }
        };
        let current = TYPES
            .iter()
            .find(|(e, _)| e.eq_ignore_ascii_case(ext))
            .map(|(_, title)| label(ext, title))
            .unwrap_or_else(|| {
                if ext.chars().count() > 18 {
                    "Другой формат".into()
                } else {
                    format!("Другой (.{ext})")
                }
            });
        let form = cx.weak_entity();
        let types = Button::new("save-type")
            .label(current)
            .icon(IconName::ChevronDown)
            .cursor_pointer()
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for &(ext, title) in TYPES {
                    let form = form.clone();
                    menu = menu.item(PopupMenuItem::new(label(ext, title)).on_click(
                        move |_, w, cx| {
                            let _ = form.update(cx, |this, cx| {
                                let value = with_type(&this.name.read(cx).value(), ext);
                                this.name
                                    .update(cx, |name, cx| name.set_value(value, w, cx));
                                this.reset(cx);
                            });
                        },
                    ));
                }
                menu
            });
        let replace = self.overwrite.is_some();
        let folder = self.folder.display().to_string();
        v_flex()
            .gap_3()
            .text_sm()
            .child(
                v_flex()
                    .gap_1()
                    .child("Имя файла")
                    .child(Input::new(&self.name).aria_label("Имя файла")),
            )
            .child(h_flex().justify_between().child("Тип файла").child(types))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .size(px(16.))
                            .text_color(rgb(p.accent)),
                    )
                    .child(
                        div()
                            .id("destination")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .hint(folder.clone(), None)
                            .child(folder),
                    )
                    .child(
                        Button::new("choose-folder")
                            .label("Выбрать папку…")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, w, cx| this.browse(w, cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(if replace || self.problem.is_some() {
                        p.warning
                    } else {
                        p.muted
                    }))
                    .child(self.problem.clone().unwrap_or_else(|| {
                        if replace {
                            "Файл уже существует. Заменить его содержимое?".into()
                        } else {
                            "Можно вписать своё расширение в поле имени файла.".into()
                        }
                    })),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("cancel-save")
                            .label("Отмена")
                            .cursor_pointer()
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        Button::new(if replace {
                            "replace-file"
                        } else {
                            "submit-save"
                        })
                        .primary()
                        .cursor_pointer()
                        .label(if replace {
                            "Заменить"
                        } else {
                            "Сохранить"
                        })
                        .on_click(cx.listener(move |this, _, w, cx| this.submit(replace, w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{extension, valid_name, with_type};

    #[test]
    fn changing_type_replaces_only_the_last_extension() {
        assert_eq!(with_type("Новый 1", "txt"), "Новый 1.txt");
        assert_eq!(with_type("Новый 1.txt", "md"), "Новый 1.md");
        assert_eq!(with_type("данные.2027.csv", "json"), "данные.2027.json");
        assert_eq!(with_type("заметка.txt", ""), "заметка");
        assert_eq!(with_type(".env", "txt"), ".env.txt");
        assert_eq!(extension("пример.rs"), "rs");
        assert_eq!(extension(".env"), "");
    }

    #[test]
    fn filename_is_a_single_windows_component() {
        for name in ["Новый 1.txt", "данные.1.csv", ".env", "README", "com10.txt"] {
            assert!(valid_name(name), "{name}");
        }
        for name in [
            "", ".", "..", "aux.txt", "LPT1", "con .txt", "foo.", "foo ", "../a", r"C:\a", "a:b",
            "a?",
        ] {
            assert!(!valid_name(name), "{name}");
        }
    }
}
