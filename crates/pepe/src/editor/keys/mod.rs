//! Клавиатура: шаг списков по действию раскладки.

pub(crate) mod carets;

pub(crate) use pepe_lib::editor::list::{nearest_selectable, pick, scroll_lines, steps};

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::app::tests::press;
    use crate::app::tests::{found, text, with_tab};
    use crate::editor::texts::msg::ScrollAfter;
    use crate::search::prompt::msg::{PromptKind, PromptMsg};
    use crate::text::{Text, t};
    use pepe_core::Command;
    use pepe_core::Motion;

    #[test]
    fn keys_go_to_the_text_under_an_open_search_and_ctrl_f_returns_them() {
        let (mut app, events) = with_tab("find.txt", "foo\nbar\nfoo\n");
        crate::app::tests::opened(&mut app, 0);
        press(&mut app, "Ctrl+F");
        app.parts.prompt.type_in("foo");
        crate::app::tests::retyped(&mut app);
        found(&mut app, &events);
        let at = |line, column| pepe_core::Cursor { line, column };
        let place = |app: &mut App, cursor| {
            let select = false;
            app.edit_shown(Command::Place { cursor, select }, ScrollAfter::Stay);
        };
        // Щелчок в текст: клавиши у редактора, строка поиска открыта.
        app.send(PromptMsg::KeysTo { field: false });
        place(&mut app, at(1, 0));
        press(&mut app, "Ctrl+X");
        assert_eq!(text(&app), "foo\nfoo\n");
        assert_eq!(crate::app::tests::clipboard(&app), Some("bar\n"));
        // Подсветка идёт за правкой, курсор остаётся на месте.
        found(&mut app, &events);
        assert_eq!(
            *crate::app::tests::search(&app).found(),
            [(0, 0, 3), (1, 0, 3)]
        );
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(1, 0));
        press(&mut app, "Z");
        assert_eq!(text(&app), "foo\nzfoo\n");
        assert!(app.parts.prompt.asking(&[PromptKind::Find]));
        found(&mut app, &events);
        assert_eq!(
            *crate::app::tests::search(&app).found(),
            [(0, 0, 3), (1, 1, 4)]
        );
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
        app.send(PromptMsg::KeysTo { field: false });
        press(&mut app, "Esc");
        assert!(app.parts.prompt.line().is_none());
    }

    #[test]
    fn hidden_tab_is_not_edited_under_setup() {
        let (mut app, _events) = with_tab("setup.txt", "abc");
        app.edit_shown(Command::Type("x".into()), ScrollAfter::Reveal);
        let right = Command::Move {
            motion: Motion::Right,
            select: false,
        };
        app.edit_shown(right, ScrollAfter::Reveal);
        assert_eq!(text(&app), "xabc");
        app.send(crate::chrome::setup::msg::SetupMsg::Open(0));
        for letter in ['Z', 'Y', 'D', 'X', 'V', 'A'] {
            press(&mut app, &format!("Ctrl+{letter}"));
        }
        app.edit_shown(Command::Type("y".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "xabc");
        assert_eq!(app.parts.panes.len(), 1);
        press(&mut app, "Ctrl+W");
        assert_eq!(app.parts.panes.len(), 1);
        app.send(crate::chrome::setup::msg::SetupMsg::Close);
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
        app.send(crate::editor::panes::msg::PanesMsg::Focus(
            crate::editor::panes::msg::Keys::Tree,
        ));
        press(&mut app, "Ctrl+D");
        assert_eq!(text(&app), "<?php\n");
        assert_eq!(crate::app::tests::notice(&app), Some(t(Text::EditInFiles)));
        app.send(crate::editor::panes::msg::PanesMsg::Focus(
            crate::editor::panes::msg::Keys::Editor,
        ));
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
        assert_eq!(
            crate::app::tests::notice(&app),
            Some(t(Text::EditWhileOpening))
        );
        assert_eq!(text(&app), "<?php\n<?php\n");
    }
}
