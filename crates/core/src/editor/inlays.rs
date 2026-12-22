//! Подсказки в тексте: подписи между символами строки, которых нет в буфере. Курсор,
//! выделение, копирование и поиск их не видят; ширину ряда и перенос строк они занимают.

use super::Editor;
use crate::buffer::TextPosition;

/// Подсказка перед символом `at` с подписью `label`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inlay {
    pub at: TextPosition,
    pub label: Box<str>,
}

/// Размер подписи подсказки относительно шрифта кода.
pub const INLAY_SIZE: f32 = 0.85;
/// Ячеек кода на поля плашки подсказки и зазоры вокруг неё.
const INLAY_PADDING: f32 = 1.0;

impl Inlay {
    /// Ячеек ряда под подсказкой: подпись мельче кода (`INLAY_SIZE`), плюс поля и зазоры.
    pub fn cells(&self) -> usize {
        (self.label.chars().count() as f32 * INLAY_SIZE + INLAY_PADDING).ceil() as usize
    }
}

/// Подсказки строки `line` из всех `all`, упорядоченных по месту.
pub(super) fn on_line(all: &[Inlay], line: usize) -> &[Inlay] {
    let from = all.partition_point(|inlay| inlay.at.line < line);
    let to = from + all[from..].partition_point(|inlay| inlay.at.line == line);

    &all[from..to]
}

impl Editor {
    /// Подсказки строки `line` по порядку, кроме стоящих за её концом.
    pub fn inlays(&self, line: usize) -> &[Inlay] {
        let own = on_line(&self.inlays, line);
        let len = self.len(line);

        &own[..own.partition_point(|inlay| inlay.at.column < len)]
    }

    /// Подсказки текста заменяются `inlays`; строки, у которых они сменились, переносятся
    /// заново. Возвращает, сменились ли подсказки.
    pub(super) fn set_inlays(&mut self, mut inlays: Vec<Inlay>) -> bool {
        inlays.sort_by_key(|inlay| inlay.at);
        if inlays == self.inlays {
            return false;
        }
        let old = std::mem::replace(&mut self.inlays, inlays);
        let mut lines: Vec<usize> = (old.iter().chain(&self.inlays))
            .map(|inlay| inlay.at.line)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines.retain(|&line| on_line(&old, line) != on_line(&self.inlays, line));
        self.rewrap_lines(&lines);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Command, Motion};
    use super::*;
    use crate::buffer::tests::buffer;

    fn inlay(line: usize, column: usize, label: &str) -> Inlay {
        Inlay {
            at: TextPosition { line, column },
            label: label.into(),
        }
    }

    fn wrapped(name: &str, text: &str, width: usize) -> Editor {
        let mut editor = Editor::new(buffer(name, text));
        editor.apply(Command::Wrap(width));

        editor
    }

    #[test]
    fn inlay_takes_cells_of_its_row_and_wraps_with_the_sign_after_it() {
        let mut editor = wrapped("inlay-wrap", "aaaa bbbb cccc\nabcdefghij", 12);
        assert_eq!((editor.breaks(0), editor.rows()), (&[10][..], 3));
        // "xy:" - четыре ячейки: с ней "bbbb" не помещается в первый ряд.
        assert!(editor.apply(Command::Inlays(vec![inlay(0, 5, "xy:")])));
        assert_eq!((editor.breaks(0), editor.rows()), (&[5, 10][..], 4));
        assert!(!editor.apply(Command::Inlays(vec![inlay(0, 5, "xy:")])));
        // Без пробела ряд рвётся перед подсказкой: она уходит в ряд со своим символом.
        editor.apply(Command::Wrap(6));
        assert_eq!(editor.breaks(1), [6]);
        editor.apply(Command::Inlays(vec![inlay(1, 3, "k:")]));
        assert_eq!(editor.breaks(1), [3, 4, 8]);
        assert_eq!(editor.breaks(0), [5, 10]);
        // Подсказки убраны - ряды прежние.
        editor.apply(Command::Inlays(Vec::new()));
        assert_eq!(
            (editor.breaks(0), editor.breaks(1)),
            (&[5, 10][..], &[6][..])
        );
    }

    #[test]
    fn inlays_are_not_text_for_the_cursor() {
        let mut editor = Editor::new(buffer("inlay-cursor", "f(a, b)\nx"));
        editor.apply(Command::Inlays(vec![
            inlay(0, 5, "second:"),
            inlay(0, 2, "first:"),
            inlay(1, 7, "beyond:"),
        ]));
        assert_eq!(editor.inlays(0)[0].at.column, 2, "по порядку мест");
        assert_eq!(editor.inlays(0).len(), 2);
        assert!(
            editor.inlays(1).is_empty(),
            "за концом строки подсказки нет"
        );
        let step = |editor: &mut Editor, motion| {
            editor.apply(Command::Move {
                motion,
                select: false,
            });

            editor.caret_position().column
        };
        // Курсор перешагивает подсказку за один шаг по символу.
        assert_eq!(step(&mut editor, Motion::Right), 1);
        assert_eq!(step(&mut editor, Motion::Right), 2);
        assert_eq!(step(&mut editor, Motion::Right), 3);
        assert_eq!(step(&mut editor, Motion::Left), 2);
        editor.apply(Command::SelectAll);
        assert_eq!(editor.selected_text().as_deref(), Some("f(a, b)\nx"));
    }
}
