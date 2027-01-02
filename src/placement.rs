use gpui::{App, Bounds, DisplayId, Pixels, Size, Window, WindowBounds, px, size};
use std::{fs, io, path::PathBuf};

pub(super) fn minimum() -> Size<Pixels> {
    size(px(750.), px(360.))
}

fn path() -> Option<PathBuf> {
    #[cfg(all(debug_assertions, feature = "hot-reload"))]
    return Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/hmr-window.json"));
    #[cfg(not(all(debug_assertions, feature = "hot-reload")))]
    dirs::data_local_dir().map(|dir| dir.join("NoteRust").join("main-window.json"))
}

fn read() -> Option<(Bounds<Pixels>, bool)> {
    let (b, maximized): (Bounds<Pixels>, bool) =
        serde_json::from_slice(&fs::read(path()?).ok()?).ok()?;
    (b.size.width >= minimum().width && b.size.height >= minimum().height)
        .then_some((b, maximized))
}

fn fit(mut b: Bounds<Pixels>, area: Bounds<Pixels>, maximized: bool) -> WindowBounds {
    let recenter = !area.contains(&b.center());
    b.size.width = b.size.width.min(area.size.width);
    b.size.height = b.size.height.min(area.size.height);
    if recenter {
        b = Bounds::centered_at(area.center(), b.size);
    }
    b.origin.x = b.origin.x.max(area.left()).min(area.right() - b.size.width);
    b.origin.y = b.origin.y.max(area.top()).min(area.bottom() - b.size.height);
    if maximized {
        WindowBounds::Maximized(b)
    } else {
        WindowBounds::Windowed(b)
    }
}

pub(super) fn restore(cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let (bounds, maximized) = read().unwrap_or_else(|| {
        (Bounds::centered(None, size(px(1050.), px(720.)), cx), false)
    });
    let display = cx
        .displays()
        .into_iter()
        .find(|d| d.bounds().contains(&bounds.center()))
        .or_else(|| cx.primary_display());
    match display {
        Some(d) => (fit(bounds, d.visible_bounds(), maximized), Some(d.id())),
        None => (WindowBounds::Windowed(bounds), None),
    }
}

pub(super) fn save(window: &Window) {
    let Some(file) = path() else { return };
    // On Windows this includes the normal placement even while maximized.
    let state = window.window_bounds();
    let data = (state.get_bounds(), matches!(state, WindowBounds::Maximized(_)));
    let write = || -> io::Result<()> {
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, serde_json::to_vec(&data)?)
    };
    if let Err(error) = write() {
        eprintln!("NoteRust: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn keeps_normal_bounds_on_left_monitor_even_when_maximized() {
        let area = Bounds::new(point(px(-1600.), px(0.)), size(px(1600.), px(900.)));
        let b = Bounds::new(point(px(-1400.), px(100.)), size(px(900.), px(600.)));
        assert_eq!(fit(b, area, false), WindowBounds::Windowed(b));
        assert_eq!(fit(b, area, true), WindowBounds::Maximized(b));
    }

    #[test]
    fn disconnected_monitor_and_smaller_work_area() {
        let area = Bounds::new(point(px(0.), px(40.)), size(px(1200.), px(700.)));
        let b = Bounds::new(point(px(1920.), px(0.)), size(px(900.), px(800.)));
        let restored = fit(b, area, false).get_bounds();
        assert_eq!(restored.origin, point(px(150.), px(40.)));
        assert_eq!(restored.size, size(px(900.), px(700.)));
    }
}
