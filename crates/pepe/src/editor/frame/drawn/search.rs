//! Проверки вида поиска и замены: переключатели, строка замены, замена по проекту.

use std::time::Duration;

use super::{color, frame, hit, project};
use crate::app::{App, Event, SearchEvent};
use crate::paint::{
    self, Icon, Target,
    drawn::{self, Drawn, Kind, Place},
};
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
    app.ask_replace(crate::search::prompt::Ask::Find);
    app.switch(paint::Switch::Case);
    let (_, list) = frame(&mut app);
    let case = hit(&app, Target::Switch(paint::Switch::Case));
    let word = hit(&app, Target::Switch(paint::Switch::Word));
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
    app.ask_replace(crate::search::prompt::Ask::Grep);
    let prompt = app.find.prompt_mut().unwrap();
    prompt.field.set("run".into());
    prompt.replace.as_mut().unwrap().set("go".into());
    app.grep();
    app.grep_due();
    let (id, lines, more, guess) = loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Search(SearchEvent::Grepped(id, lines, more, guess)) => {
                break (id, lines, more, guess);
            }
            _ => continue,
        }
    };
    app.grepped(id, lines, more, guess);
    let (_, list) = frame(&mut app);
    let check = hit(&app, Target::Check(0));
    assert_eq!(icons_in(&list, &check), [Icon::Check]);
    assert!(drawn::text(&list, "let x = go(1);").is_some());
    assert!(drawn::text(&list, t(Text::ProjectReplace)).is_some());
    // Снятый флажок - пустая рамка без галочки.
    app.check_file(0);
    let (_, list) = frame(&mut app);
    assert!(icons_in(&list, &hit(&app, Target::Check(0))).is_empty());
}

#[test]
fn click_in_text_takes_the_focus_ring_off_the_search_field_and_ctrl_f_puts_it_back() {
    let (_dir, mut app, _events) = project(1400, &["a.rs"], &["a.rs"], "foo\nbar\n");
    app.ask(crate::search::prompt::Ask::Find);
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
    assert!(app.find.prompt().is_some() && !app.find.typing());
    assert!(!ringed(&mut app));
    app.ask(crate::search::prompt::Ask::Find);
    assert!(app.find.typing());
    assert!(ringed(&mut app));
}
