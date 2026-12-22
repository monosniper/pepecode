//! Перетаскивание за шапку: экран настроек по разделам, для сравнения - окошко вопроса. Время -
//! от движения указателя до готового кадра, как у окна: движение, которое кадра не попросило,
//! ждёт сроков исполнителя.

use pepe_ui::{
    draw::parts::{SettingsPart, SettingsSpot, settings_area},
    keys::KeyAction,
    measure::{self, Measure, Percentile, SETTINGS_DRAG, SETTINGS_DRAG_X2, time},
    text::{UiText, t},
};

use super::MeasuredWindow;
use crate::exec::{
    ComponentId,
    input::{Button, HitSpot},
    place_of,
    view::{AreaId, AreaKey, Point, PointerTarget},
};

/// Окна замера: точки, масштаб и порог.
const WINDOWS: [((usize, usize), f64, f64); 2] = [
    ((1920, 1013), 1.0, SETTINGS_DRAG),
    ((3840, 2026), 2.0, SETTINGS_DRAG_X2),
];
const SECTIONS: [UiText; 6] = [
    UiText::SectionView,
    UiText::SectionKeys,
    UiText::SectionLanguages,
    UiText::SectionConnections,
    UiText::SectionChecks,
    UiText::SectionEnvironment,
];
/// Перетаскиваний на замер, шагов в каждом и путь шага по каждой стороне при масштабе 1.
const DRAGS: usize = 3;
const STEPS: usize = 100;
const STEP: f64 = 2.0;
/// Окошко вопроса.
const QUESTION: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

pub(super) fn rows() -> Vec<Measure> {
    WINDOWS.into_iter().flat_map(in_window).collect()
}

/// Разделы экрана настроек и окошко вопроса в окне `size` с масштабом `scale`.
fn in_window((size, scale, limit): ((usize, usize), f64, f64)) -> Vec<Measure> {
    let (root, state) = measure::create_project("drag", &[("main.txt", measure::RUST)]);
    let path = root.join("main.txt");
    let mut rig = MeasuredWindow::with_scale(&root, &state, size, scale);
    rig.open(&path);
    if !rig.run_until(|rig| rig.is_shown(&path)) {
        println!("перетаскивание: файл не показан");
        return Vec::new();
    }
    rig.run_until_idle();
    let name = |what: &str| format!("перетаскивание {}x{}, {what}", size.0, size.1);
    let mut out = Vec::new();

    rig.act(KeyAction::SettingsOpen);
    let area = settings_area(size, scale as f32);
    let head = Point {
        x: area.left as f64 + 100.0 * scale,
        y: area.top as f64 + 10.0 * scale,
    };
    for section in SECTIONS {
        rig.run_until_idle();
        rig.point((head.x, head.y));
        let hovered = rig.bench.exec.read::<PointerTarget>(&());
        let spot = hovered.and_then(|it| it.hovered.as_ref()).map(|it| it.1);
        assert_eq!(
            spot,
            Some(HitSpot::Settings(SettingsSpot::Spot(SettingsPart::Head))),
            "под указателем шапка"
        );
        let times = drag(&mut rig, head, scale);
        out.push(Measure::of(name(t(section)), times, limit, Percentile::P99));
        rig.key("Tab");
    }
    rig.key("Esc");

    rig.type_text("x");
    rig.act(KeyAction::TabsClose);
    rig.run_until_idle();
    let Some(place) = place_of(&rig.bench.exec, &QUESTION) else {
        println!("перетаскивание: окошка вопроса нет");
        return out;
    };
    let head = Point {
        x: place.x + 150.0 * scale,
        y: place.y + 8.0 * scale,
    };
    let times = drag(&mut rig, head, scale);
    out.push(Measure::of(name("вопрос"), times, limit, Percentile::P99));

    out
}

/// Шапку в точке `head` тянут туда и обратно: времена шагов.
fn drag(rig: &mut MeasuredWindow, head: Point, scale: f64) -> Vec<f64> {
    rig.bench.exec.press(head, Button::Left);
    rig.frame();
    let times = (1..=DRAGS * STEPS)
        .map(|step| {
            let step = step % STEPS;
            let by = step.min(STEPS - step) as f64 * STEP * scale;
            let frames = rig.bench.exec.frame_count();
            time(|| {
                rig.point((head.x + by, head.y + by));
                while rig.bench.exec.frame_count() == frames {
                    rig.wait_for_deadline();
                }
                rig.frame();
            })
        })
        .collect();
    rig.bench.exec.release(head, Button::Left);

    times
}
