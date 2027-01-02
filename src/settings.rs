use super::*;
use gpui_component::{Icon, IconName, WindowExt, h_flex, v_flex};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Scheme {
    #[default]
    Graphite,
    Snow,
    Midnight,
    Paper,
}

impl Global for Scheme {}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub canvas: u32,
    pub panel: u32,
    pub surface: u32,
    pub hover: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub tint: u32,
    pub primary: u32,
    pub primary_hover: u32,
    pub warning: u32,
    pub highlight: u32,
    pub highlight_text: u32,
}

impl Scheme {
    const ALL: [Self; 4] = [Self::Graphite, Self::Snow, Self::Midnight, Self::Paper];

    fn key(self) -> &'static str {
        match self {
            Self::Graphite => "graphite",
            Self::Snow => "snow",
            Self::Midnight => "midnight",
            Self::Paper => "paper",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Graphite => "Графит",
            Self::Snow => "Снег",
            Self::Midnight => "Полночь",
            Self::Paper => "Бумага",
        }
    }

    fn palette(self) -> Palette {
        match self {
            Self::Graphite => Palette {
                canvas: 0x0d0d0d,
                panel: 0x171719,
                surface: 0x252528,
                hover: 0x343438,
                border: 0x404045,
                text: 0xe9eaee,
                muted: 0xb1b2bc,
                accent: 0x8dbbff,
                tint: 0x203654,
                primary: 0x245fc7,
                primary_hover: 0x306dd8,
                warning: 0xff9a90,
                highlight: 0x644912,
                highlight_text: 0xffe399,
            },
            Self::Snow => Palette {
                canvas: 0xffffff,
                panel: 0xf2f5fa,
                surface: 0xe6ebf4,
                hover: 0xd9e1ef,
                border: 0xc9d2e0,
                text: 0x192334,
                muted: 0x526078,
                accent: 0x174fad,
                tint: 0xd9e8ff,
                primary: 0x205ac2,
                primary_hover: 0x174ba7,
                warning: 0xae342c,
                highlight: 0xffe79a,
                highlight_text: 0x563800,
            },
            Self::Midnight => Palette {
                canvas: 0x101524,
                panel: 0x181f33,
                surface: 0x232e48,
                hover: 0x303f60,
                border: 0x3b4b6c,
                text: 0xe4eeff,
                muted: 0xa6b8d7,
                accent: 0x64decf,
                tint: 0x183f47,
                primary: 0x08736e,
                primary_hover: 0x08615d,
                warning: 0xffaaaa,
                highlight: 0x5b4127,
                highlight_text: 0xffdfad,
            },
            Self::Paper => Palette {
                canvas: 0xfff9ec,
                panel: 0xf5ebd8,
                surface: 0xede0c9,
                hover: 0xe4d2b6,
                border: 0xd4bea0,
                text: 0x3f3026,
                muted: 0x6c5642,
                accent: 0x903d1b,
                tint: 0xf5d6b7,
                primary: 0xa7441b,
                primary_hover: 0x873416,
                warning: 0x9a2928,
                highlight: 0xffda86,
                highlight_text: 0x503508,
            },
        }
    }

    fn apply(self, cx: &mut App) {
        let p = self.palette();
        cx.set_global(self);
        let mode = match self {
            Self::Snow | Self::Paper => ThemeMode::Light,
            Self::Graphite | Self::Midnight => ThemeMode::Dark,
        };
        Theme::change(mode, None, cx);
        Theme::update(cx, |t| {
            t.mono_font_family = "Consolas".into();
            t.background = rgb(p.canvas).into();
            t.foreground = rgb(p.text).into();
            t.popover = rgb(p.panel).into();
            t.popover_foreground = t.foreground;
            t.border = rgb(p.border).into();
            t.input = t.border;
            t.muted = rgb(p.surface).into();
            t.muted_foreground = rgb(p.muted).into();
            t.accent = rgb(p.tint).into();
            t.accent_foreground = rgb(p.accent).into();
            t.caret = t.accent_foreground;
            t.ring = t.caret;
            t.selection = t.caret.opacity(0.30);
            t.primary = rgb(p.primary).into();
            t.primary_foreground = rgb(0xffffff).into();
            t.primary_hover = rgb(p.primary_hover).into();
            t.primary_active = t.primary_hover;
            t.button_primary = t.primary;
            t.button_primary_foreground = t.primary_foreground;
            t.button_primary_hover = t.primary_hover;
            t.button_primary_active = t.primary_active;
            t.colors.list = t.popover;
            t.list_hover = rgb(p.hover).into();
            t.list_active = t.accent;
            let editor = &mut std::sync::Arc::make_mut(&mut t.highlight_theme).style;
            editor.editor_background = Some(rgb(p.canvas).into());
            editor.editor_foreground = Some(rgb(p.text).into());
            editor.editor_gutter_background = editor.editor_background;
            editor.editor_line_number = Some(rgb(p.muted).into());
            editor.editor_active_line_number = Some(rgb(p.accent).into());
            editor.editor_active_line = Some(Hsla::from(rgb(p.accent)).opacity(0.08));
        });
    }
}

fn path() -> io::Result<PathBuf> {
    dirs::config_dir()
        .map(|dir| dir.join("NoteRust").join("theme"))
        .ok_or_else(|| io::Error::other("Нет папки настроек"))
}

pub(super) fn find_bounds() -> Option<Bounds<Pixels>> {
    let file = path().ok()?.with_file_name("find-window.json");
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

pub(super) fn save_find_bounds(bounds: Bounds<Pixels>) -> io::Result<()> {
    let file = path()?.with_file_name("find-window.json");
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(file, serde_json::to_vec(&bounds)?)
}

pub(super) fn init(cx: &mut App) {
    let saved = path().and_then(fs::read_to_string).unwrap_or_default();
    Scheme::ALL
        .into_iter()
        .find(|s| s.key() == saved.trim())
        .unwrap_or_default()
        .apply(cx);
}

pub(super) fn palette(cx: &App) -> Palette {
    cx.global::<Scheme>().palette()
}

fn card(scheme: Scheme, cx: &App) -> impl IntoElement {
    let p = scheme.palette();
    let current = palette(cx);
    let selected = scheme == *cx.global::<Scheme>();
    let line = |width, color| div().rounded_full().h(px(4.)).w(px(width)).bg(rgb(color));
    v_flex()
        .id(scheme.key())
        .flex_1()
        .cursor_pointer()
        .rounded_lg()
        .p_1()
        .gap_1()
        .role(Role::RadioButton)
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .aria_label(scheme.name())
        .border_1()
        .border_color(rgb(if selected {
            current.accent
        } else {
            current.border
        }))
        .bg(rgb(if selected {
            current.tint
        } else {
            current.panel
        }))
        .hover(move |el| el.border_color(rgb(current.accent)))
        .child(
            v_flex()
                .rounded_md()
                .overflow_hidden()
                .bg(rgb(p.canvas))
                .child(
                    h_flex()
                        .h(px(16.))
                        .bg(rgb(p.surface))
                        .px_2()
                        .gap_1()
                        .child(line(22., p.accent))
                        .child(line(15., p.muted)),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .p_2()
                        .child(line(77., p.text))
                        .child(
                            h_flex()
                                .gap_1()
                                .child(line(30., p.accent))
                                .child(line(59., p.muted)),
                        )
                        .child(line(49., p.text)),
                ),
        )
        .child(
            h_flex()
                .px_2()
                .h(px(25.))
                .justify_between()
                .text_sm()
                .text_color(rgb(current.text))
                .child(scheme.name())
                .when(selected, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size(px(16.))
                            .text_color(rgb(current.accent)),
                    )
                }),
        )
        .on_click(move |_, w, cx| {
            if selected {
                return;
            }
            let stored = path().and_then(|path| {
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(path, scheme.key())
            });
            scheme.apply(cx);
            if let Err(e) = stored {
                error(format!("Не удалось сохранить тему. {e}"), w, cx);
            }
        })
}

pub(super) fn open(w: &mut Window, cx: &mut App) {
    if w.has_active_dialog(cx) {
        return;
    }
    w.open_dialog(cx, |dialog, _, cx| {
        ui::centered_dialog(dialog, "Настройки", "Закрыть настройки")
            .w(px(480.))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette(cx).muted))
                            .child("Тема оформления"),
                    )
                    .children(
                        Scheme::ALL.chunks(2).map(|pair| {
                            h_flex().gap_2().children(pair.iter().map(|s| card(*s, cx)))
                        }),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::Scheme;

    #[test]
    fn small_text_contrast_in_all_schemes() {
        fn luminance(rgb: u32) -> f64 {
            let channel = |shift: u32| {
                let value = f64::from((rgb >> shift) & 255) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }

        for scheme in Scheme::ALL {
            let p = scheme.palette();
            for (fg, bg) in [
                (p.text, p.canvas),
                (p.muted, p.panel),
                (p.muted, p.surface),
                (p.muted, p.hover),
                (p.accent, p.tint),
                (p.warning, p.canvas),
                (p.highlight_text, p.highlight),
                (0xffffff, p.primary),
                (0xffffff, p.primary_hover),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{}: {fg:06x} on {bg:06x}: {ratio}",
                    scheme.key()
                );
            }
        }
    }
}
