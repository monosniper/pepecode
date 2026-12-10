//! Нажатия в тексте и колонке знаков: место под указателем, курсор, слово и строка, знаки
//! реализаций, наследования и свёртки.

use std::{path::Path, time::Instant};

use pepe_core::{Command, Cursor};

use crate::{app::App, editor::commands::ScrollAfter, lsp::language_servers::Places, paint};

impl App {
    /// Место в тексте под указателем мыши, стоящим на высоте `y`.
    pub(crate) fn pointed(&self, y: f64) -> Option<Cursor> {
        let (area, scale) = self.pane_frame()?;
        let at = (self.mouse.at.x, y);

        (self.painter).locate(at.0, at.1, area.height, scale, self.tabs.shown()?)
    }

    /// Нажатие кнопки мыши: курсор под указатель, с Shift - с выделением; второе нажатие
    /// в то же место выделяет слово. Клавиши переходят к тексту. Возвращает, начинается ли протяжка.
    pub(crate) fn click(&mut self) -> bool {
        if self.sign_click() {
            self.mouse.clicks.reset();

            return false;
        }
        let Some(cursor) = self.pointed(self.mouse.at.y) else {
            self.mouse.clicks.reset();

            return false;
        };
        // Щелчок в текст забирает клавиши у строки поиска в файле, она остаётся открытой.
        self.find_keys(true);
        // Нажатия подряд в одно место: второе выделяет слово, третье - строку.
        let clicks = self.mouse.clicks.press(Instant::now(), cursor);

        self.click_text(cursor, self.under_pointer(), clicks)
    }

    /// Нажатие `clicks`-е подряд в текст показанной вкладки - в редакторе и в предпросмотре
    /// поиска: в место `cursor` над буквой `letter`, с Shift - с выделением, второе выделяет
    /// слово, третье - строку; Ctrl+щелчок ведёт по ссылке или к определению, Alt+щелчок
    /// добавляет или убирает курсор. Возвращает, начинается ли протяжка.
    pub(crate) fn click_text(
        &mut self,
        cursor: Cursor,
        letter: Option<Cursor>,
        clicks: usize,
    ) -> bool {
        let double = clicks > 1;
        // Alt+щелчок добавляет курсор или убирает его; протяжки он не начинает.
        if self.mouse.modifiers.alt_key() && !double {
            self.apply_silently(Command::ToggleCaret(cursor), ScrollAfter::Stay);

            return false;
        }
        let select = self.mouse.modifiers.shift_key();
        match (double, letter) {
            (true, _) if clicks >= 3 => self.select_line(cursor.line),
            (true, Some(letter)) => {
                self.apply_silently(Command::SelectWord(letter), ScrollAfter::Reveal)
            }
            // Место клика уже на экране: подтягивание сдвинуло бы текст под указателем, и протяжка
            // тут же выделила бы соседний символ.
            _ => self.apply_silently(Command::Place { cursor, select }, ScrollAfter::Stay),
        }
        // Ctrl+щелчок: переход по тому, по чему щёлкнули; протяжки он не начинает.
        if self.mouse.modifiers.control_key() && !double && !self.busy.opening() {
            // Из предпросмотра поиска файл открывается насовсем, окошко закрывается.
            if self.find.grepping()
                && let Some(path) = self.tabs.shown_path().map(Path::to_owned)
            {
                self.leave_grep(path, cursor, false);
            }
            self.follow_link();

            return false;
        }

        !double
    }

    /// Нажатие на знак у номера строки или на плашку свёрнутого: знак у метода с родителем или
    /// наследниками ведёт к их методам; знак у интерфейса или его метода показывает
    /// реализации; знак свёртки и плашка сворачивают и разворачивают код. `true` - нажатие им.
    fn sign_click(&mut self) -> bool {
        let Some(editor) = self.tabs.shown() else {
            return false;
        };
        let decor = self.signs(editor);
        let folded = |line| {
            let folds = editor.folds();
            let at = folds.binary_search_by_key(&line, |fold| fold.head).ok()?;

            Some((folds[at].head, folds[at].last))
        };
        let foldable = |line| {
            let at = (decor.foldable)
                .binary_search_by_key(&line, |fold| fold.0)
                .ok()?;

            decor.foldable.get(at).copied()
        };
        match self.mouse.hot {
            paint::Target::Sign(line) if decor.method_sign(line).is_some() => {
                let parsed = self.lang.text_facts(editor.buffer().path());
                let mark = parsed.and_then(|parsed| {
                    (parsed.method_marks.iter())
                        .find(|mark| mark.line == line)
                        .cloned()
                });
                if let Some(mark) = mark {
                    let at = self.below_pointer();
                    self.go_to_marked(mark, Some(at));
                }
            }
            paint::Target::Sign(line) => {
                let at = decor.contracts.partition_point(|mark| mark.line < line);
                let Some(mark) = decor.contracts.get(at).filter(|mark| mark.line == line) else {
                    return false;
                };
                let cursor = Cursor {
                    line: mark.line,
                    column: mark.column,
                };
                self.apply_silently(
                    Command::Place {
                        cursor,
                        select: false,
                    },
                    ScrollAfter::Stay,
                );
                let at = self.below_pointer();
                self.define(Places::Implementation, Some(at));
            }
            paint::Target::Fold(line) => {
                let Some((head, last)) = folded(line).or_else(|| foldable(line)) else {
                    return false;
                };
                self.apply_silently(Command::Fold(head, last), ScrollAfter::Stay);
            }
            paint::Target::Doc(line) => self.toggle_doc(line),
            paint::Target::Plate(line) => {
                let Some((head, last)) = folded(line) else {
                    return false;
                };
                self.apply_silently(Command::Fold(head, last), ScrollAfter::Stay);
            }
            _ => return false,
        }

        true
    }

    /// Точка списка мест, открытого знаком у номера строки: под указателем на полстроки ниже.
    fn below_pointer(&self) -> (f64, f64) {
        let scale = self.pane_frame().map_or(1.0, |(_, scale)| scale);

        (
            self.mouse.at.x,
            self.mouse.at.y + paint::line_height(scale) as f64 / 2.0,
        )
    }

    /// Выделяет строку `line` целиком; курсор встаёт в её конец.
    pub(crate) fn select_line(&mut self, line: usize) {
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let end = Cursor {
            line,
            column: editor.buffer().line_len(line),
        };
        let start = Cursor { line, column: 0 };
        self.apply_silently(
            Command::Place {
                cursor: start,
                select: false,
            },
            ScrollAfter::Stay,
        );
        self.apply_silently(
            Command::Place {
                cursor: end,
                select: true,
            },
            ScrollAfter::Stay,
        );
    }

    /// Символ под указателем мыши.
    fn under_pointer(&self) -> Option<Cursor> {
        let ((area, scale), at) = (self.pane_frame()?, self.mouse.at);

        (self.painter).cell(at.x, at.y, area.height, scale, self.tabs.shown()?)
    }
}
