//! Клавиатура: шаг списков по действию раскладки, буфер обмена по Ctrl+C/X/V.

use pepe_ui::keys::Act;

pub(crate) mod carets;
pub(crate) mod clipboard;

pub(crate) use clipboard::{CLIPBOARD_BUSY, Exchange, exchange};

/// Сдвиг в строках, который заведомо доводит список до края.
const TO_EDGE: f64 = 1e9;

/// Шаг в списке; знак - направление.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ListStep {
    Line(isize),
    Page(isize),
    Edge(isize),
}

/// Общая таблица шага всех списков: строка, страница, край.
fn shift_of(act: Option<Act>) -> Option<ListStep> {
    match act? {
        Act::ListUp | Act::ListExtendUp => Some(ListStep::Line(-1)),
        Act::ListDown | Act::ListExtendDown => Some(ListStep::Line(1)),
        Act::ListPageUp => Some(ListStep::Page(-1)),
        Act::ListPageDown => Some(ListStep::Page(1)),
        Act::ListFirst => Some(ListStep::Edge(-1)),
        Act::ListLast => Some(ListStep::Edge(1)),
        _ => None,
    }
}

/// Строки прокрутки списка без выбора действием `act`: `step` - на строку, `page` - на
/// страницу, края - к краям. `None` - действие не листает.
pub(crate) fn scroll_lines(act: Option<Act>, step: f64, page: f64) -> Option<f64> {
    shift_of(act).map(|shift| match shift {
        ListStep::Line(sign) => sign as f64 * step,
        ListStep::Page(sign) => sign as f64 * page,
        ListStep::Edge(sign) => sign as f64 * TO_EDGE,
    })
}

/// Выбор действием `act` в списке из `count` строк при `page` видимых, выбрана `picked`.
/// Строки и страницы упираются в края, а не идут по кругу; края - если `edges` (у списка под
/// строкой ввода Home и End остаются полю). Строки, для которых `skip` истинно (заголовки
/// групп), переступаются в сторону шага. `None` - действие не для списка или он пуст.
pub(crate) fn pick(
    act: Option<Act>,
    picked: usize,
    (count, page): (usize, usize),
    edges: bool,
    skip: impl Fn(usize) -> bool,
) -> Option<usize> {
    let shift = shift_of(act).filter(|shift| edges || !matches!(shift, ListStep::Edge(_)))?;
    let last = count.checked_sub(1)?;
    let (to, toward) = match shift {
        ListStep::Line(sign) => (picked.saturating_add_signed(sign), sign),
        ListStep::Page(sign) => (
            picked.saturating_add_signed(sign * page.max(1) as isize),
            sign,
        ),
        ListStep::Edge(sign) if sign < 0 => (0, 1),
        ListStep::Edge(_) => (last, -1),
    };

    Some(nearest_selectable(to.min(last), toward, last, skip))
}

/// Ближайшая к `at` строка списка до `last`, которую не нужно переступать: сначала в сторону
/// `toward`, у края - в обратную; все переступаются - `at`.
pub(crate) fn nearest_selectable(
    at: usize,
    toward: isize,
    last: usize,
    skip: impl Fn(usize) -> bool,
) -> usize {
    let free = |mut at: usize, toward: isize| loop {
        if !skip(at) {
            return Some(at);
        }
        at = at.checked_add_signed(toward).filter(|&next| next <= last)?;
    };

    free(at, toward).or_else(|| free(at, -toward)).unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::tests::press;
    use crate::app::tests::{text, with_tab};
    use crate::editor::texts::msg::ScrollAfter;
    use crate::search::prompt::PromptKind;
    use crate::text::{Text, t};
    use pepe_core::Command;
    use pepe_core::Motion;

    /// Ждёт ответа на поиск в файле и отдаёт его приложению.
    fn found(app: &mut App, events: &std::sync::mpsc::Receiver<crate::app::Event>) {
        use crate::app::{Event, SearchEvent};
        loop {
            let event = events.recv_timeout(std::time::Duration::from_secs(20));
            if let Event::Search(SearchEvent::Found(id, revision, found)) = event.unwrap() {
                return app.found(id, revision, found);
            }
        }
    }

    #[test]
    fn keys_go_to_the_text_under_an_open_search_and_ctrl_f_returns_them() {
        let (mut app, events) = with_tab("find.txt", "foo\nbar\nfoo\n");
        let (clipboard, copied) = crate::infra::clipboard::Clipboard::headless();
        app.parts.board.attach(clipboard);
        app.ask(PromptKind::Find);
        app.parts.prompt.type_in("foo");
        app.refresh();
        found(&mut app, &events);
        let at = |line, column| pepe_core::Cursor { line, column };
        let place = |app: &mut App, cursor| {
            let select = false;
            app.edit_shown(Command::Place { cursor, select }, ScrollAfter::Stay);
        };
        // Щелчок в текст: клавиши у редактора, строка поиска открыта.
        app.find_keys(true);
        place(&mut app, at(1, 0));
        press(&mut app, "Ctrl+X");
        assert_eq!(text(&app), "foo\nfoo\n");
        assert!(matches!(
            copied.try_recv(),
            Ok(crate::infra::clipboard::Request::Copy(_))
        ));
        // Подсветка идёт за правкой, курсор остаётся на месте.
        found(&mut app, &events);
        assert_eq!(*app.parts.search.found(), [(0, 0, 3), (1, 0, 3)]);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(1, 0));
        press(&mut app, "Z");
        assert_eq!(text(&app), "foo\nzfoo\n");
        assert!(app.parts.prompt.asking(&[PromptKind::Find]));
        found(&mut app, &events);
        assert_eq!(*app.parts.search.found(), [(0, 0, 3), (1, 1, 4)]);
        // F3 из текста - к следующему найденному.
        place(&mut app, at(0, 0));
        press(&mut app, "F3");
        assert_eq!(
            crate::app::tests::tab(&app, 0).selection(),
            Some((at(1, 1), at(1, 4)))
        );
        // Ctrl+F возвращает клавиши в поле, выделенное - в поиск.
        place(&mut app, at(1, 0));
        app.edit_shown(Command::SelectWord(at(1, 0)), ScrollAfter::Stay);
        press(&mut app, "Ctrl+F");
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "zfoo");
        // Esc из текста закрывает строку поиска.
        app.find_keys(true);
        press(&mut app, "Esc");
        assert!(app.parts.prompt.line().is_none());
    }

    #[test]
    fn list_keys_stop_at_the_edges_page_and_step_over_skipped_rows() {
        let none = |_| false;
        let (up, down) = (Some(Act::ListUp), Some(Act::ListDown));
        let (home, end) = (Some(Act::ListFirst), Some(Act::ListLast));
        assert_eq!(pick(down, 9, (10, 4), true, none), Some(9));
        assert_eq!(pick(up, 0, (10, 4), true, none), Some(0));
        assert_eq!(
            pick(Some(Act::ListPageDown), 3, (10, 4), true, none),
            Some(7)
        );
        assert_eq!(
            pick(Some(Act::ListPageDown), 7, (10, 4), true, none),
            Some(9)
        );
        assert_eq!(pick(Some(Act::ListPageUp), 2, (10, 4), true, none), Some(0));
        assert_eq!(pick(end, 2, (10, 4), true, none), Some(9));
        assert_eq!(pick(home, 5, (10, 4), true, none), Some(0));
        // У списка под строкой ввода Home и End остаются полю; пустой список клавиш не берёт.
        assert_eq!(pick(home, 5, (10, 4), false, none), None);
        assert_eq!(pick(down, 0, (0, 4), true, none), None);
        assert_eq!(pick(Some(Act::ListAccept), 0, (10, 4), true, none), None);
        // Заголовки 0 и 4 переступаются в сторону шага, у края - обратно.
        let title = |row| row == 0 || row == 4;
        assert_eq!(pick(down, 3, (10, 4), true, title), Some(5));
        assert_eq!(pick(up, 5, (10, 4), true, title), Some(3));
        assert_eq!(pick(up, 1, (10, 4), true, title), Some(1));
        assert_eq!(pick(home, 7, (10, 4), true, title), Some(1));
        assert_eq!(nearest_selectable(0, 1, 9, title), 1);
        assert_eq!(scroll_lines(end, 1.0, 5.0), Some(TO_EDGE));
        assert_eq!(scroll_lines(Some(Act::ListPageUp), 1.0, 5.0), Some(-5.0));
    }

    #[test]
    fn hidden_tab_is_not_edited_under_setup() {
        let (mut app, _events) = with_tab("setup.txt", "abc");
        assert!(app.edit_at(Command::Type("x".into()), ScrollAfter::Reveal));
        let right = Command::Move {
            motion: Motion::Right,
            select: false,
        };
        assert!(!app.edit_at(right, ScrollAfter::Reveal));
        assert_eq!(text(&app), "xabc");
        app.open_setup(0);
        assert!(!app.edit_at(Command::Type("y".into()), ScrollAfter::Reveal));
        for letter in ['Z', 'Y', 'D', 'X', 'V', 'A'] {
            press(&mut app, &format!("Ctrl+{letter}"));
        }
        app.edit_shown(Command::Type("y".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "xabc");
        assert_eq!(app.parts.panes.len(), 1);
        press(&mut app, "Ctrl+W");
        assert_eq!(app.parts.panes.len(), 1);
        app.close_setup();
        press(&mut app, "Ctrl+Z");
        assert_eq!(text(&app), "abc");
    }

    #[test]
    fn ctrl_letters_edit_an_ordinary_php_tab() {
        let (mut app, _events) = with_tab("dup.php", "<?php\n$a = 1;\n");
        app.edit_shown(
            Command::Move {
                motion: Motion::Lines(1),
                select: false,
            },
            ScrollAfter::Reveal,
        );
        press(&mut app, "Ctrl+D");
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        press(&mut app, "Ctrl+Shift+D");
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        press(&mut app, "Ctrl+Z");
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        press(&mut app, "Ctrl+Shift+Z");
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        press(&mut app, "Ctrl+Z");
        press(&mut app, "Ctrl+Y");
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        press(&mut app, "Ctrl+A");
        assert!(crate::app::tests::tab(&app, 0).selection().is_some());
    }

    #[test]
    fn ctrl_letters_go_by_the_key_place_on_the_russian_layout() {
        use crate::app::tests::press_ru;
        let (mut app, _events) = with_tab("ru.txt", "abc\n");
        // "В" на месте D: Ctrl+D повторяет строку.
        press_ru(&mut app, "Ctrl+В");
        assert_eq!(text(&app), "abc\nabc\n");
        press(&mut app, "Ctrl+Z");
        assert_eq!(text(&app), "abc\n");
    }

    #[test]
    fn refused_ctrl_edit_says_why() {
        let (mut app, _events) = with_tab("refused.php", "<?php\n");
        app.focus(true);
        press(&mut app, "Ctrl+D");
        assert_eq!(text(&app), "<?php\n");
        assert_eq!(app.parts.notice.text(), Some(t(Text::EditInFiles)));
        app.focus(false);
        press(&mut app, "Ctrl+D");
        assert_eq!(text(&app), "<?php\n<?php\n");
        // Пока открывается другой файл, правка легла бы в прежний.
        let path = std::env::temp_dir().join("pepe-opening-never-read.txt");
        let how = crate::editor::texts::msg::How::default();
        let open = crate::editor::texts::msg::TextsMsg::Open {
            path,
            at: None,
            how,
        };
        app.send(open);
        press(&mut app, "Ctrl+Shift+D");
        assert_eq!(app.parts.notice.text(), Some(t(Text::EditWhileOpening)));
        assert_eq!(text(&app), "<?php\n<?php\n");
    }
}
