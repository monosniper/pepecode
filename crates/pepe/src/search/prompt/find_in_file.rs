//! Поиск в файле: искомое с переключателями (ошибка в выражении - вместо поиска), вхождения
//! набранного, шаг по ним, счётчик и кнопки окошка; нажатия на кнопки поиска - `findbar_click`.

/// Номер вхождения для курсора в месте `at` (строка, столбец): ближайшее не раньше него
/// (`step` 0), следующее за ним (1) или предыдущее (-1), по кругу. `found` не пуст.
pub(crate) fn next(found: &[(usize, usize, usize)], at: (usize, usize), step: isize) -> usize {
    let count = found.len();
    let ahead = found.partition_point(|&(line, start, _)| (line, start) < at);
    let on = found
        .get(ahead)
        .is_some_and(|&(line, start, _)| (line, start) == at);
    match step {
        1 if on => (ahead + 1) % count,
        -1 => (ahead + count - 1) % count,
        _ => ahead % count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::commands::ScrollAfter;
    use crate::search::prompt::PromptKind;
    use pepe_core::Command;
    use pepe_core::Cursor;
    use std::sync::Arc;

    #[test]
    fn search_in_file_returns_back_to_where_it_started() {
        let (mut app, _events) = crate::app::tests::with_tab("found.txt", "a\nb\nfoo\nfoo\n");
        app.ask(PromptKind::Find);
        app.parts.search.found = Arc::new(vec![(2, 0, 3), (3, 0, 3)]);
        app.jump(0);
        app.jump(1);
        app.dismiss();
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 3);
        app.go_back_or_forward(true);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 0);
    }

    #[test]
    fn alt_enter_puts_a_caret_on_every_match_and_closes_the_search() {
        let (mut app, _events) = crate::app::tests::with_tab("every.txt", "foo\nx foo\nfoo");
        app.apply_silently(
            Command::Place {
                cursor: Cursor { line: 1, column: 0 },
                select: false,
            },
            ScrollAfter::Stay,
        );
        app.ask(PromptKind::Find);
        app.parts.search.found = Arc::new(vec![(0, 0, 3), (1, 2, 5), (2, 0, 3)]);
        app.select_found();
        assert!(app.parts.prompt.line().is_none());
        let editor = &app.parts.texts[&app.parts.panes[0]];
        assert_eq!(editor.caret_count(), 3);
        assert_eq!(editor.selected_text().as_deref(), Some("foo\nfoo\nfoo"));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 5 });
    }

    #[test]
    fn search_steps_over_matches_in_a_circle() {
        let found = [(1, 4, 6), (1, 9, 11), (5, 0, 2)];

        // Ближайшее не раньше курсора; с конца файла - первое.
        assert_eq!(next(&found, (0, 0), 0), 0);
        assert_eq!(next(&found, (1, 4), 0), 0);
        assert_eq!(next(&found, (1, 5), 0), 1);
        assert_eq!(next(&found, (9, 0), 0), 0);
        // Следующее и предыдущее от выделенного вхождения.
        assert_eq!(next(&found, (1, 4), 1), 1);
        assert_eq!(next(&found, (5, 0), 1), 0);
        assert_eq!(next(&found, (1, 4), -1), 2);
        assert_eq!(next(&found, (5, 0), -1), 1);
        // Курсор между вхождениями.
        assert_eq!(next(&found, (3, 0), 1), 2);
        assert_eq!(next(&found, (3, 0), -1), 1);
    }
}
