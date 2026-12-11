//! Колесо и тачпад: кому достаётся прокрутка, масштаб кода с Ctrl и щипком.

/// Путь колеса или пальцев в строках на один пункт кегля.
pub(crate) const ZOOM_LINES: f64 = 3.0;
/// Доля щипка на один пункт кегля.
pub(crate) const PINCH_STEP: f64 = 0.08;

/// Кому достаётся колесо.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WheelTarget {
    /// Список окошка поиска по проекту.
    Grep,
    /// Длинный всплывающий список.
    Menu,
    /// Список найденного в окошке: поиск файла, ветки.
    Hits,
    Panel,
    Tabs,
    /// Масштаб картинки вокруг указателя.
    Picture,
    /// Список файлов архива.
    Archive,
    /// Страницы PDF.
    Pdf,
    /// Колонка раздела настроек.
    Setup,
    Text,
    Nothing,
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use winit::event::{MouseScrollDelta, TouchPhase};

    use crate::paint::Zone;

    #[test]
    fn wheel_over_the_other_pane_scrolls_it_and_keeps_keys_in_place() {
        let (mut app, _events) = crate::app::tests::headless();
        let text = (0..200).map(|line| line.to_string()).collect::<Vec<_>>();
        for name in ["a", "b"] {
            let dir = crate::infra::util::TempDir::new("wheel");
            let path = dir.join(name);
            std::fs::write(&path, text.join("\n")).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();
            crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        }
        crate::app::tests::carry(&mut app, 1, Some(true));
        let (active, other) = (app.parts.panes.active, app.parts.panes.sides.other);
        assert_ne!(active, other);
        let cursor = app.parts.texts[&app.parts.panes[active]].cursor();
        app.parts.mouse.zone = Zone::Other;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(2));
        assert!(crate::app::tests::tab(&app, other).top() > 0.0);
        assert_eq!(crate::app::tests::tab(&app, active).top(), 0.0);
        assert_eq!(crate::app::tests::tab(&app, active).cursor(), cursor);
        assert_eq!(
            (app.parts.panes.active, app.parts.panes.sides.other),
            (active, other)
        );
        // Колесо над панелью с клавишами останавливает доезд другой и листает свою.
        let top = app.parts.texts[&app.parts.panes[other]].top();
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.parts.mouse.zone = Zone::Pane;
        app.wheel_event(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
        app.tick(Instant::now() + Duration::from_secs(4));
        assert_eq!(crate::app::tests::tab(&app, other).top(), top);
        assert!(crate::app::tests::tab(&app, active).top() > 0.0);
    }
}
