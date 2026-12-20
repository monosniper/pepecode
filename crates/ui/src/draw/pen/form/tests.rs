use super::{FormPlace, FormSpot};
use crate::{
    draw::base::{
        Body, Card, Control, Field, Form, KeyChipView, KeyLine, KeyPopup, KeyRow, KeySearch,
        KeySpot, KeysView, Part, Spot, Target, Verdict, VerdictTone, kit::ChipLook,
    },
    draw::{Area, pen::tests::same_in},
};

const SIZE: (usize, usize) = (900, 560);

fn whole() -> Area {
    Area {
        left: 0,
        top: 0,
        width: SIZE.0,
        height: SIZE.1,
    }
}

fn row(label: &str, control: Control) -> Field {
    Field {
        label: label.into(),
        caption: "пояснение строки".into(),
        control,
        act: (),
    }
}

fn card(code: bool) -> Card {
    Card {
        name: "Графит".into(),
        note: "тёмная".into(),
        background: 0x202020,
        chrome: 0x303030,
        text: 0xdddddd,
        sample: vec![
            vec![("public ", 0xff8800), ("function", 0x88ff00)],
            vec![("$ttl", 0x8888ff), (" = ", 0x888888)],
        ],
        code,
    }
}

fn rows() -> Vec<Field> {
    vec![
        row("Тема", Control::Group),
        row("", Control::Cards(vec![card(false); 5], 1)),
        row("Стиль", Control::Group),
        row("", Control::Cards(vec![card(true); 3], 0)),
        row("Размер", Control::Stepper("13".into(), [false, true])),
        row("Переносить", Control::Toggle(true)),
        row("Подсказки", Control::Toggle(false)),
        row("Файл", Control::Button("Открыть".into())),
        row(
            "Что проверять",
            Control::Segments(vec!["Изменённые".into(), "Весь".into()], 1),
        ),
        row("Узел", Control::Value("git.example.ru".into())),
        row("php", Control::Mark(false)),
        row("Языки", Control::Group),
        row("rust", Control::Tile(true)),
        row("python", Control::Tile(false)),
        row("go", Control::Tile(true)),
        row("Пояснение внизу", Control::Note),
    ]
}

fn check<A>(form: &Form<A>, spots: &[Option<FormSpot>]) {
    for &lit in spots {
        same_in(
            SIZE,
            |painter, canvas, ui| {
                let hover = match lit {
                    Some(FormSpot::Spot(spot)) => Target::Form(spot),
                    Some(FormSpot::Field(index)) => Target::Field(index),
                    None => Target::Nothing,
                };
                painter.hover(hover);
                painter.form_modal(canvas, ui, form);
            },
            |pen| {
                let place = FormPlace::new(pen.look, whole(), form.shift);
                place.paint(pen, form, lit);
            },
        );
    }
}

fn form<'a, A>(body: Body<'a, A>, picked: usize, scroll: f32) -> Form<'a, A> {
    Form {
        sections: &[
            "Вид",
            "Клавиши",
            "Языки",
            "Подключения",
            "Проверки",
            "Окружение",
        ],
        section: 0,
        body,
        pinned: 0,
        picked,
        scroll,
        file: "~/.config/pepe/settings.conf",
        editing: None,
        shift: (0.0, 0.0),
    }
}

#[test]
fn rows_are_drawn_as_by_the_painter() {
    let rows = rows();
    let spot = |spot| Some(FormSpot::Spot(spot));
    let lit = [
        None,
        spot(Spot::Section(2)),
        spot(Spot::Close),
        spot(Spot::File),
        spot(Spot::Row(1, Some(Part::Pick(2)))),
        spot(Spot::Row(4, Some(Part::Less))),
        spot(Spot::Row(5, None)),
        spot(Spot::Row(7, None)),
        spot(Spot::Row(8, Some(Part::Pick(0)))),
        Some(FormSpot::Field(9)),
        spot(Spot::Row(13, None)),
    ];
    for (picked, scroll) in [(1, 0.0), (5, 120.0), (9, 300.0), (8, 40.0)] {
        check(&form(Body::Rows(&rows), picked, scroll), &lit);
    }
    let mut moved = form(Body::Rows(&rows), 3, 0.0);
    moved.shift = (500.0, -40.0);
    moved.pinned = 1;
    check(&moved, &[None]);
}

#[test]
fn value_being_edited_is_drawn_as_by_the_painter() {
    let rows = rows();
    let mut editing = form(Body::Rows(&rows), 9, 300.0);
    editing.editing = Some(crate::draw::base::Input {
        text: "git.набрано",
        caret: Some(4),
        selection: Some((2, 4)),
    });
    check(&editing, &[None, Some(FormSpot::Field(9))]);
}

fn chip(label: &str, look: ChipLook, tip: bool) -> KeyChipView {
    KeyChipView {
        label: label.into(),
        look,
        tip: tip.then(|| "занято".into()),
    }
}

fn keys(search: KeySearch, popup: Option<KeyPopup>) -> KeysView {
    let act = |name: &str, changed, problem: Option<&str>| {
        KeyLine::Act(KeyRow {
            name: name.into(),
            letters: vec![0, 2],
            changed,
            problem: problem.map(Into::into),
            chips: vec![
                chip("Плашка 1", ChipLook::Rest, false),
                chip("Плашка 2", ChipLook::Warned, true),
            ],
        })
    };
    let group = |name: &str| KeyLine::Group {
        name: name.into(),
        context: "в редакторе".into(),
    };
    KeysView {
        search,
        by_press: false,
        segments: vec!["Все".into(), "Изменённые (1)".into(), "Ошибки (1)".into()],
        segment: 1,
        changed: true,
        lines: vec![
            group("Текст"),
            act("Дублировать строку", true, None),
            act("Удалить строку", false, Some("строка 3: нет такой клавиши")),
            group("Файлы"),
            act("Сохранить", false, None),
            act("Закрыть вкладку", false, None),
            act("Открыть файл", true, None),
        ],
        picked: Some(4),
        empty: "Ничего не найдено".into(),
        popup,
    }
}

fn popup(line: usize, chip: Option<usize>, tone: VerdictTone) -> KeyPopup {
    KeyPopup {
        line,
        chip,
        name: "Дублировать строку".into(),
        chips: vec![
            chip_view("Плашка 1", ChipLook::Rest),
            chip_view("Плашка…", ChipLook::Record),
        ],
        focus: Some(0),
        verdict: Some(Verdict {
            tone,
            text: "в редакторе работает это, в остальных местах - \"Закрыть вкладку\"".into(),
            note: "в редакторе: \"Выделить следующее\"".into(),
        }),
        buttons: true,
        main: Some(("Назначить".into(), false)),
    }
}

fn chip_view(label: &str, look: ChipLook) -> KeyChipView {
    chip(label, look, false)
}

#[test]
fn keys_tab_is_drawn_as_by_the_painter() {
    let text = KeySearch::Text {
        text: "дуб".into(),
        caret: Some(2),
        selection: None,
    };
    let view = keys(text, None);
    let key = |spot| Some(FormSpot::Spot(Spot::Keys(spot)));
    let lit = [
        None,
        key(KeySpot::ByPress),
        key(KeySpot::Segment(2)),
        key(KeySpot::ResetAll),
        key(KeySpot::Row(5)),
        key(KeySpot::Chip(5, 1)),
        key(KeySpot::Remove(1, 0)),
        key(KeySpot::Add(4)),
        key(KeySpot::Reset(1)),
        Some(FormSpot::Field(0)),
    ];
    let mut tab = form(Body::<()>::Keys(&view), 0, 0.0);
    tab.section = 1;
    check(&tab, &lit);
    tab.scroll = 50.0;
    check(&tab, &[None]);
    for search in [
        KeySearch::Press(None),
        KeySearch::Press(Some("Плашка 3".into())),
    ] {
        let view = keys(search, None);
        let mut tab = form(Body::<()>::Keys(&view), 0, 0.0);
        tab.section = 1;
        check(&tab, &[None]);
    }
    let mut empty = keys(KeySearch::Press(Some("Плашка 4".into())), None);
    empty.lines.clear();
    empty.picked = None;
    let mut tab = form(Body::<()>::Keys(&empty), 0, 0.0);
    tab.section = 1;
    check(&tab, &[None]);
}

#[test]
fn recording_popup_is_drawn_as_by_the_painter() {
    let key = |spot| Some(FormSpot::Spot(Spot::Keys(spot)));
    let lit = [
        None,
        key(KeySpot::PopupChip(0)),
        key(KeySpot::PopupRemove(0)),
        key(KeySpot::PopupAdd),
        key(KeySpot::Confirm),
        key(KeySpot::Cancel),
    ];
    for (line, chip, tone) in [
        (1, Some(1), VerdictTone::Warn),
        (6, None, VerdictTone::Free),
        (2, Some(0), VerdictTone::Error),
        (4, None, VerdictTone::Hint),
    ] {
        let text = KeySearch::Text {
            text: String::new(),
            caret: None,
            selection: None,
        };
        let view = keys(text, Some(popup(line, chip, tone)));
        let mut tab = form(Body::<()>::Keys(&view), 0, 0.0);
        tab.section = 1;
        check(&tab, &lit);
    }
}

/// Что под точкой - то же, что в карте попаданий `Painter`, по всей модалке.
fn same_under<A>(form: &Form<A>) {
    use crate::{
        draw::base::Painter,
        draw::{Display, Fonts, Look, Scale, pen::Pen},
        keys::Labels,
        theme::Theme,
    };
    let (width, height) = SIZE;
    for ui in [1.0, 1.5] {
        let theme = Theme::named("dark").unwrap();
        let look = Look {
            theme,
            scale: Scale { ui, code: 1.0 },
            keys: Labels::new([]),
        };
        let fonts = Fonts::new();
        let mut pixels = vec![0; width * height];
        let mut painter = Painter::new();
        painter.set_theme(theme);
        let canvas = &mut crate::draw::base::tests::whole(&mut pixels, width);
        painter.form_modal(canvas, ui, form);
        let mut out = Display::default();
        let pen = Pen {
            out: &mut out,
            look: &look,
            fonts: &fonts,
        };
        let place = FormPlace::new(&look, whole(), form.shift);
        for y in (0..height).step_by(3) {
            for x in (0..width).step_by(3) {
                let at = (x as f64 + 0.5, y as f64 + 0.5);
                let theirs = match painter.hits().pointer_hit(at).hot {
                    Target::Form(spot) => Some(FormSpot::Spot(spot)),
                    Target::Field(index) => Some(FormSpot::Field(index)),
                    _ => None,
                };
                let own = place.under(&pen, form, at);
                // Кнопки строки main кладёт в карту, когда строку навели; указатель над ними и
                // есть наведение.
                let button = |spot| match spot {
                    Some(FormSpot::Spot(Spot::Keys(KeySpot::Add(line) | KeySpot::Reset(line)))) => {
                        Some(FormSpot::Spot(Spot::Keys(KeySpot::Row(line))))
                    }
                    other => other,
                };
                if button(own) != own && button(own) == theirs {
                    continue;
                }
                assert_eq!(own, theirs, "точка {at:?}, масштаб {ui}");
            }
        }
    }
}

#[test]
fn spots_are_found_where_the_painter_finds_them() {
    let rows = rows();
    same_under(&form(Body::Rows(&rows), 5, 120.0));
    let mut pinned = form(Body::Rows(&rows), 3, 60.0);
    pinned.pinned = 1;
    pinned.shift = (200.0, 30.0);
    same_under(&pinned);
    let text = KeySearch::Text {
        text: "дуб".into(),
        caret: Some(2),
        selection: None,
    };
    let view = keys(text, Some(popup(1, Some(1), VerdictTone::Warn)));
    let mut tab = form(Body::<()>::Keys(&view), 0, 20.0);
    tab.section = 1;
    same_under(&tab);
}
