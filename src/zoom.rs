use super::Editor;
use gpui::{prelude::*, *};
use std::{fs, io, path::PathBuf};

const DEFAULT: u8 = 16;
const MIN: u8 = 10;
const MAX: u8 = 48;

pub(super) struct Zoom {
    size: u8,
    path: Option<PathBuf>,
    pixels: f32,
}

impl Zoom {
    pub(super) fn load() -> Self {
        let path = dirs::config_dir().map(|dir| dir.join("NoteRust").join("font-size"));
        let size = path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|value| value.trim().parse().ok())
            .filter(|value| (MIN..=MAX).contains(value))
            .unwrap_or(DEFAULT);
        Self {
            size,
            path,
            pixels: 0.,
        }
    }

    pub(super) fn size(&self) -> Pixels {
        px(self.size as f32)
    }

    pub(super) fn reset(&mut self) {
        self.pixels = 0.;
        self.set(DEFAULT);
    }

    fn set(&mut self, size: u8) {
        let size = size.clamp(MIN, MAX);
        if self.size == size {
            return;
        }
        self.size = size;
        if let Err(err) = self.save() {
            eprintln!("Не удалось сохранить размер текста: {err}");
        }
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Err(io::Error::other("Нет папки настроек"));
        };
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, self.size.to_string())
    }

    fn scroll(&mut self, delta: ScrollDelta) {
        let steps = match delta {
            // Windows sends the configured number of lines per wheel notch.
            ScrollDelta::Lines(d) => {
                self.pixels = 0.;
                d.y.signum() as i8
            }
            ScrollDelta::Pixels(d) => {
                self.pixels += f32::from(d.y);
                let steps = (self.pixels / 40.) as i8;
                self.pixels %= 40.;
                steps
            }
        };
        self.set(self.size.saturating_add_signed(steps));
    }
}

impl Editor {
    // InputState consumes wheel events in the bubble phase. Intercept only
    // Ctrl+wheel during capture so zooming doesn't scroll the document too.
    pub(super) fn zoom_listener(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let editor = cx.weak_entity();
        canvas(
            |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, w, _| {
                w.on_mouse_event(move |event: &ScrollEvent, phase, w, cx| {
                    if !phase.capture()
                        || !event.modifiers.control
                        || !hitbox.should_handle_scroll(w)
                        || event.delta.pixel_delta(px(1.)).y == px(0.)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    let _ = editor.update(cx, |this, cx| {
                        if !this.dialog_open {
                            this.zoom.scroll(event.delta);
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[::core::prelude::v1::test]
fn wheel_bounds_and_reset_are_persisted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("font-size");
    let mut zoom = Zoom {
        size: DEFAULT,
        path: Some(path.clone()),
        pixels: 0.,
    };
    zoom.scroll(ScrollDelta::Lines(point(0., 3.)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "17");
    zoom.set(255);
    assert_eq!(zoom.size(), px(MAX as f32));
    zoom.set(0);
    assert_eq!(zoom.size(), px(MIN as f32));
    zoom.reset();
    assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT.to_string());
}
