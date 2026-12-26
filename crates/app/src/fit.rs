//! Окно не выше экрана: при запуске оно помещается между верхом экрана и панелью задач.

use eframe::egui::{Context, Pos2, Rect, Vec2, ViewportCommand, pos2, vec2};

/// Панель задач Windows 11 в точках. Она не зависит от масштаба экрана.
const TASKBAR: f32 = 48.0;

/// Уменьшает окно, если оно не помещается. `false`: размеры ещё неизвестны.
pub fn fit(ctx: &Context) -> bool {
    let (monitor, inner, outer) = ctx.input(|input| {
        let window = input.viewport();
        (window.monitor_size, window.inner_rect, window.outer_rect)
    });
    let (Some(monitor), Some(inner), Some(outer)) = (monitor, inner, outer) else {
        return false;
    };
    if let Some((size, place)) = smaller(monitor, inner, outer) {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(place));
    }
    true
}

/// Новый размер содержимого и место окна. `None`: оно и так помещается.
fn smaller(monitor: Vec2, inner: Rect, outer: Rect) -> Option<(Vec2, Pos2)> {
    let frame = outer.size() - inner.size();
    let room = monitor - vec2(0.0, TASKBAR) - frame;
    if inner.width() <= room.x && inner.height() <= room.y {
        return None;
    }
    let size = inner.size().min(room);
    // Окно открывается посередине экрана, поэтому его верх и левый край считаем от середины
    let corner = outer.center() - monitor / 2.0;
    let left = corner.x + (monitor.x - size.x - frame.x) / 2.0;
    Some((size, pos2(left, corner.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно 1280×900 посередине экрана, заголовок 32 точки.
    fn opened(monitor: Vec2) -> Option<(Vec2, Pos2)> {
        let outer = Rect::from_center_size((monitor / 2.0).to_pos2(), vec2(1280.0, 932.0));
        let inner = Rect::from_min_max(outer.min + vec2(0.0, 32.0), outer.max);
        smaller(monitor, inner, outer)
    }

    #[test]
    fn the_window_never_hides_under_the_taskbar() {
        assert_eq!(opened(vec2(1920.0, 1080.0)), None);
        // 1920×1080 при масштабе 150 %
        let (size, place) = opened(vec2(1280.0, 720.0)).unwrap();
        assert_eq!((size, place), (vec2(1280.0, 640.0), pos2(0.0, 0.0)));
        // 1920×1080 при масштабе 125 %
        let (size, place) = opened(vec2(1536.0, 864.0)).unwrap();
        assert_eq!((size, place), (vec2(1280.0, 784.0), pos2(128.0, 0.0)));
    }
}
