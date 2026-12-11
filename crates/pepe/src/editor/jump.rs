//! Переходы к месту: как идти к месту и куда встаёт экран.

/// Верх экрана после перехода к строке `row` файла в `rows` строк при экране в `page` строк
/// и верхе `top`; `None` - экран остаётся. С `center` строка встаёт в середину, без него - только
/// если её не видно целиком с запасом в четверть экрана. У начала и конца файла экран не уходит
/// за край: первая строка не ниже верха, последняя не выше низа.
pub(crate) fn landing_top(
    row: usize,
    rows: usize,
    page: usize,
    top: f64,
    center: bool,
) -> Option<f64> {
    let (row, page) = (row as f64, page as f64);
    let edge = (page / 4.0).floor();
    if !center && row >= top + edge && row <= top + page - 1.0 - edge {
        return None;
    }
    let last = (rows as f64 - page).max(0.0);
    let middle = (row - (page / 2.0).floor()).clamp(0.0, last);

    (middle != top).then_some(middle)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_core::Buffer;

    use std::path::PathBuf;

    use pepe_core::Cursor;

    use super::*;
    use crate::app::tests::{headless, with_tab};
    use crate::editor::texts::msg::{Aim, How, TextsMsg};
    use crate::history::msg::HistoryMsg;

    /// Буфер файла `name` во временном каталоге, как его прислал бы поток чтения.
    fn read(name: &str) -> Buffer {
        let dir = crate::infra::util::TempDir::new("jump");
        let path = dir.join(name);
        fs::write(&path, "a\nb\nc\n").unwrap();

        Buffer::open(&path).unwrap()
    }

    #[test]
    fn jump_puts_the_line_in_the_middle_but_not_past_the_file_edges() {
        // Экран в 20 строк, файл в 100.
        assert_eq!(landing_top(50, 100, 20, 0.0, true), Some(40.0));
        // Видимое место тоже встаёт в середину.
        assert_eq!(landing_top(5, 100, 20, 0.0, true), None);
        assert_eq!(landing_top(12, 100, 20, 0.0, true), Some(2.0));
        assert_eq!(landing_top(55, 100, 20, 40.0, true), Some(45.0));
        // У конца файла последняя строка остаётся внизу экрана.
        assert_eq!(landing_top(98, 100, 20, 0.0, true), Some(80.0));
        // Файл короче экрана не прокручивается.
        assert_eq!(landing_top(8, 10, 20, 0.0, true), None);
        assert_eq!(landing_top(8, 10, 20, 3.0, true), Some(0.0));
    }

    #[test]
    fn find_in_file_keeps_the_screen_while_the_place_is_well_visible() {
        assert_eq!(landing_top(12, 100, 20, 0.0, false), None);
        // У края экрана и за ним - в середину.
        assert_eq!(landing_top(17, 100, 20, 0.0, false), Some(7.0));
        assert_eq!(landing_top(70, 100, 20, 0.0, false), Some(60.0));
    }

    #[test]
    fn travel_to_closed_file_and_back() {
        let (mut app, _events) = with_tab("here.txt", "x\n");
        let here = (
            app.parts.panes[0].to_owned(),
            crate::app::tests::tab(&app, 0).cursor(),
        );
        let far = read("far.txt");
        let there = (far.path().to_owned(), Cursor { line: 1, column: 0 });
        app.send(HistoryMsg::Left(there.0.clone(), there.1));
        crate::app::tests::press(&mut app, "Alt+Left");
        crate::app::tests::loaded(&mut app, far);
        assert_eq!(
            crate::app::component::Has::<crate::history::History>::part(&app.parts).forward(),
            std::slice::from_ref(&here)
        );
        assert!(
            crate::app::component::Has::<crate::history::History>::part(&app.parts)
                .back()
                .is_empty()
        );
        crate::app::tests::press(&mut app, "Alt+Right");
        assert_eq!(app.parts.panes.active, 0);
        assert_eq!(
            crate::app::component::Has::<crate::history::History>::part(&app.parts).back(),
            [there]
        );
        assert!(
            crate::app::component::Has::<crate::history::History>::part(&app.parts)
                .forward()
                .is_empty()
        );
    }

    #[test]
    fn any_opening_forgets_the_unfinished_jump() {
        let (mut app, _events) = with_tab("here.txt", "x\n");
        let far = read("far.txt");
        let path = far.path().to_owned();
        let at = Some(Aim::center(Cursor { line: 2, column: 0 }, false));
        let how = How::jump(true, true);
        app.send(TextsMsg::Open {
            path: path.clone(),
            at,
            how,
        });
        // Тот же файл открыт из дерева, пока прежний переход ещё читается.
        let how = How::jump(true, false);
        app.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
        crate::app::tests::loaded(&mut app, far);
        assert!(app.parts.panes.sides.cut.is_none());
        assert_eq!(
            crate::app::tests::tab(&app, app.parts.panes.active)
                .cursor()
                .line,
            0
        );
        assert!(!app.parts.panes.browsing());
    }

    #[test]
    fn changed_line_hop_is_a_jump_back_and_forth() {
        use crate::vcs::msg::{VcsEvent, VcsMsg};
        let (mut app, _events) = with_tab("hop.txt", "a\nb\nc\nd\n");
        crate::app::tests::opened(&mut app, 0);
        let path = app.parts.panes[0].to_owned();
        let changed = VcsEvent::ReviewChangedLines(path, vec![2]);
        app.send(VcsMsg::Done(changed));
        app.send(VcsMsg::JumpToChange(1));
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 2);
        crate::app::tests::press(&mut app, "Alt+Left");
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 0);
        crate::app::tests::press(&mut app, "Alt+Right");
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 2);
    }

    #[test]
    fn resumed_session_is_not_traced() {
        let (mut app, _events) = headless();
        let (a, b) = (read("one.txt"), read("two.txt"));
        let paths = vec![a.path().to_owned(), b.path().to_owned()];
        app.resume(crate::project::session::Resume {
            dirs: Vec::new(),
            tabs: paths.clone(),
            sides: Vec::new(),
            shown: Some(paths[0].clone()),
            other: None,
            share: None,
            hidden: false,
            encodings: Default::default(),
            wraps: Vec::new(),
            places: Vec::new(),
        });
        crate::app::tests::loaded(&mut app, a);
        crate::app::tests::loaded(&mut app, b);
        assert_eq!(app.parts.panes.active, 0);
        assert!(
            crate::app::component::Has::<crate::history::History>::part(&app.parts)
                .back()
                .is_empty()
        );
    }

    #[test]
    fn resumed_tabs_keep_the_session_order() {
        let (mut app, _events) = headless();
        let (a, b, c) = (read("first.txt"), read("second.txt"), read("third.txt"));
        let paths = vec![
            a.path().to_owned(),
            b.path().to_owned(),
            c.path().to_owned(),
        ];
        app.resume(crate::project::session::Resume {
            dirs: Vec::new(),
            tabs: paths.clone(),
            sides: Vec::new(),
            shown: Some(paths[1].clone()),
            other: None,
            share: None,
            hidden: false,
            encodings: Default::default(),
            wraps: Vec::new(),
            places: Vec::new(),
        });
        crate::app::tests::loaded(&mut app, c);
        crate::app::tests::loaded(&mut app, b);
        crate::app::tests::loaded(&mut app, a);
        let tabs: Vec<_> = app
            .parts
            .panes
            .tabs()
            .iter()
            .map(PathBuf::as_path)
            .collect();
        assert_eq!(tabs, paths);
        assert_eq!(app.parts.panes.active, 1);
    }
}
