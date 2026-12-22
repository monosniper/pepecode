//! Замеры перетаскивания окошек: экран настроек по разделам за шапку и за угол и для сравнения
//! окошко вопроса за шапку. Время - от движения указателя до готового кадра. Если движение само кадра не вызвало,
//! ждём срока исполнителя, как настоящее окно.

use pepe_ui::{
    draw::parts::{SettingsPart, SettingsSpot, settings_area},
    keys::KeyAction,
    measure::{
        self, Measure, Percentile, SETTINGS_DRAG, SETTINGS_DRAG_X2, SETTINGS_RESIZE,
        SETTINGS_RESIZE_X2, time,
    },
    text::{UiText, t},
};

use super::MeasuredWindow;
use crate::exec::{
    ComponentId,
    input::{Button, HitSpot, ResizeDirection},
    place_of,
    view::{AreaId, AreaKey, Point, PointerTarget},
};

/// Окно замера.
struct WindowCase {
    size: (usize, usize),
    scale: f64,
    drag_limit: f64,
    resize_limit: f64,
}

const WINDOWS: [WindowCase; 2] = [
    WindowCase {
        size: (1920, 1013),
        scale: 1.0,
        drag_limit: SETTINGS_DRAG,
        resize_limit: SETTINGS_RESIZE,
    },
    WindowCase {
        size: (3840, 2026),
        scale: 2.0,
        drag_limit: SETTINGS_DRAG_X2,
        resize_limit: SETTINGS_RESIZE_X2,
    },
];
const SECTIONS: [UiText; 6] = [
    UiText::SectionView,
    UiText::SectionKeys,
    UiText::SectionLanguages,
    UiText::SectionConnections,
    UiText::SectionChecks,
    UiText::SectionEnvironment,
];
/// Сколько перетаскиваний в замере, сколько шагов в каждом и на сколько сдвигает шаг по каждой оси
/// при масштабе 1.
const DRAGS: usize = 3;
const STEPS: usize = 100;
const STEP: f64 = 2.0;
const QUESTION: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

pub(super) fn rows() -> Vec<Measure> {
    WINDOWS.into_iter().flat_map(in_window).collect()
}

fn in_window(window_case: WindowCase) -> Vec<Measure> {
    let WindowCase {
        size,
        scale,
        drag_limit: limit,
        resize_limit,
    } = window_case;
    let (root, state) = measure::create_project("drag", &[("main.txt", measure::RUST)]);
    let path = root.join("main.txt");
    let mut window = MeasuredWindow::with_scale(&root, &state, size, scale);
    window.open(&path);
    if !window.run_until(|window| window.is_shown(&path)) {
        println!("перетаскивание: файл не показан");
        return Vec::new();
    }
    window.run_until_idle();
    let name = |target: &str| format!("перетаскивание {}x{}, {target}", size.0, size.1);
    let mut out = Vec::new();

    window.act(KeyAction::SettingsOpen);
    let area = settings_area(size, scale as f32);
    let grab_point = Point {
        x: area.left as f64 + 100.0 * scale,
        y: area.top as f64 + 10.0 * scale,
    };
    let corner = Point {
        x: area.right() as f64 - 2.0 * scale,
        y: (area.top + area.height) as f64 - 2.0 * scale,
    };
    for section in SECTIONS {
        window.run_until_idle();
        window.point((grab_point.x, grab_point.y));
        assert_eq!(
            hovered_spot(&window),
            Some(HitSpot::Settings(SettingsSpot::Spot(SettingsPart::Head))),
            "под указателем шапка"
        );
        let times = drag(&mut window, grab_point, scale);
        out.push(Measure::of(name(t(section)), times, limit, Percentile::P99));
        window.point((corner.x, corner.y));
        assert_eq!(
            hovered_spot(&window),
            Some(HitSpot::DialogEdge(ResizeDirection::SouthEast)),
            "под указателем угол"
        );
        let times = drag(&mut window, corner, scale);
        let resize_name = format!("размер {}x{}, {}", size.0, size.1, t(section));
        out.push(Measure::of(
            resize_name,
            times,
            resize_limit,
            Percentile::P99,
        ));
        window.key("Tab");
    }
    window.key("Esc");

    window.type_text("x");
    window.act(KeyAction::TabsClose);
    window.run_until_idle();
    let Some(dialog_rect) = place_of(&window.headless.exec, &QUESTION) else {
        println!("перетаскивание: окошка вопроса нет");
        return out;
    };
    let grab_point = Point {
        x: dialog_rect.x + 150.0 * scale,
        y: dialog_rect.y + 8.0 * scale,
    };
    let times = drag(&mut window, grab_point, scale);
    out.push(Measure::of(name("вопрос"), times, limit, Percentile::P99));

    out
}

fn hovered_spot(window: &MeasuredWindow) -> Option<HitSpot> {
    let target = window.headless.exec.read::<PointerTarget>(&())?;

    target.hovered.as_ref().map(|(_, spot)| *spot)
}

/// Тянет окошко за точку `grab_point` туда и обратно и возвращает время каждого шага.
fn drag(window: &mut MeasuredWindow, grab_point: Point, scale: f64) -> Vec<f64> {
    window.headless.exec.press(grab_point, Button::Left);
    window.frame();
    let times = (1..=DRAGS * STEPS)
        .map(|step| {
            let step = step % STEPS;
            let offset = step.min(STEPS - step) as f64 * STEP * scale;
            let frame_count = window.headless.exec.frame_count();
            time(|| {
                window.point((grab_point.x + offset, grab_point.y + offset));
                while window.headless.exec.frame_count() == frame_count {
                    window.wait_for_deadline();
                }
                window.frame();
            })
        })
        .collect();
    window.headless.exec.release(grab_point, Button::Left);

    times
}
