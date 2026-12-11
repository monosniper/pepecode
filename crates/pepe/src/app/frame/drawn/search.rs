//! Проверки вида поиска и замены: переключатели, строка замены, замена по проекту.

use std::time::{Duration, Instant};

use super::{color, frame, hit, project};
use crate::app::{App, Event, Msg};
use crate::paint::{
    self, Icon, Target,
    drawn::{self, Drawn, Kind, Place},
};
use crate::search::msg::{SearchKind, SearchMsg};
use crate::text::{Text, t};

/// Значки, нарисованные внутри места `place`.
fn icons_in(list: &[Drawn], place: &Place) -> Vec<Icon> {
    (list.iter())
        .filter(|drawn| drawn.place.within(place))
        .filter_map(|drawn| match drawn.kind {
            Kind::Icon(icon) => Some(icon),
            _ => None,
        })
        .collect()
}

#[test]
fn search_switches_show_their_state_and_the_replace_row_holds_its_field_and_buttons() {
    let (_dir, mut app, _events) = project(1400, &["a.rs"], &["a.rs"], "foo foo\n");
    crate::app::tests::opened(&mut app, 0);
    app.send(SearchMsg::Open {
        kind: SearchKind::Find,
        replace: true,
    });
    app.send(SearchMsg::Switch(paint::SearchToggle::Case));
    let (_, list) = frame(&mut app);
    let case = hit(&app, Target::Switch(paint::SearchToggle::Case));
    let word = hit(&app, Target::Switch(paint::SearchToggle::Word));
    assert_eq!(icons_in(&list, &case), [Icon::MatchCase]);
    assert_eq!(icons_in(&list, &word), [Icon::WholeWord]);
    // Включённый переключатель - на подложке, выключенный - без неё.
    let backed = |place: &Place| {
        (list.iter()).any(|drawn| drawn.kind == Kind::Rect && drawn.place.within(place))
    };
    assert!(backed(&case) && !backed(&word));
    let expand = hit(&app, Target::Find(paint::FindButton::Expand));
    assert_eq!(icons_in(&list, &expand), [Icon::ChevronDown]);
    // Строка замены - под строкой поиска: поле и обе кнопки.
    let (search, replace) = (hit(&app, Target::Field(0)), hit(&app, Target::Field(1)));
    assert!(replace.top >= search.bottom);
    for label in [t(Text::Replace), t(Text::ReplaceAll)] {
        let button = drawn::text(&list, label).unwrap_or_else(|| panic!("{label}"));
        assert!(button.place.top >= replace.top && button.place.left > replace.right);
    }
}

#[test]
fn project_replace_lists_files_with_checks_and_lines_with_the_swap() {
    let (_dir, mut app, events) = project(1400, &["a.rs"], &[], "let x = run(1);\n");
    app.send(SearchMsg::Open {
        kind: SearchKind::Grep,
        replace: true,
    });
    app.parts.prompt.type_in("run");
    app.parts.prompt.type_replacement("go");
    crate::app::tests::retyped(&mut app);
    app.deadlines(Instant::now() + Duration::from_secs(1));
    loop {
        let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
        if let Event::Reply(msg @ Msg::Search(SearchMsg::GrepDone { .. })) = event {
            app.send(msg);
            break;
        }
    }
    let (_, list) = frame(&mut app);
    let check = hit(&app, Target::Check(0));
    assert_eq!(icons_in(&list, &check), [Icon::Check]);
    assert!(drawn::text(&list, "let x = go(1);").is_some());
    assert!(drawn::text(&list, t(Text::ProjectReplace)).is_some());
    // Снятый флажок - пустая рамка без галочки.
    app.send(SearchMsg::Check(0));
    let (_, list) = frame(&mut app);
    assert!(icons_in(&list, &hit(&app, Target::Check(0))).is_empty());
}

#[test]
fn click_in_text_takes_the_focus_ring_off_the_search_field_and_ctrl_f_puts_it_back() {
    let (_dir, mut app, _events) = project(1400, &["a.rs"], &["a.rs"], "foo\nbar\n");
    crate::app::tests::opened(&mut app, 0);
    app.send(SearchMsg::Open {
        kind: SearchKind::Find,
        replace: false,
    });
    let ringed = |app: &mut App| {
        let (_, list) = frame(app);
        let (field, accent) = (hit(app, Target::Field(0)), color(app, "accent"));
        (list.iter()).any(|drawn| {
            drawn.kind == Kind::Rect && drawn.color == accent && drawn.place.meets(&field)
        })
    };
    assert!(ringed(&mut app));
    let text = hit(&app, Target::Text);
    let point = (f64::from(text.left) + 80.0, f64::from(text.bottom) - 20.0);
    app.cursor_moved(winit::dpi::PhysicalPosition::new(point.0, point.1));
    app.click();
    assert!(app.parts.prompt.line().is_some() && !app.parts.prompt.typing());
    assert!(!ringed(&mut app));
    app.send(SearchMsg::Open {
        kind: SearchKind::Find,
        replace: false,
    });
    assert!(app.parts.prompt.typing());
    assert!(ringed(&mut app));
}

#[test]
fn quick_open_row_shows_the_line_it_will_jump_to_after_the_name() {
    let (_dir, mut app, events) = project(1400, &["src/a.rs"], &[], "x\n");
    app.send(SearchMsg::Open {
        kind: SearchKind::File,
        replace: false,
    });
    app.parts.prompt.type_in("src/a.rs:158");
    crate::app::tests::retyped(&mut app);
    loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Reply(Msg::Search(files @ SearchMsg::Files { .. })) => app.send(files),
            Event::Reply(Msg::Search(SearchMsg::Ranked { id, files })) if !files.is_empty() => {
                app.send(SearchMsg::Ranked { id, files });
                break;
            }
            _ => continue,
        }
    }
    let (_, list) = frame(&mut app);
    let row = hit(&app, Target::Line(0));
    let name = drawn::text(&list, "a.rs").unwrap();
    let line = drawn::text(&list, ":158").unwrap();
    assert!(line.place.within(&row) && line.place.left >= name.place.right);
    assert_ne!(line.color, name.color);
}
