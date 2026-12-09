//! Состояние редактора: область просмотра, курсор, выделение, свёрнутые строки, парные скобки,
//! команды и их применение, отмена.

use std::{
    cell::Cell,
    ops::Range,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use ropey::Rope;

use crate::{
    buffer::{Buffer, Cursor, Snapshot},
    word::{Kind, count, word},
};

/// Число правок во всех редакторах: номер состояния текста не повторяется у файла, закрытого
/// и открытого заново, и запись прежнего редактора не помечает новый сохранённым.
static EDITS: AtomicU64 = AtomicU64::new(0);

pub enum Motion {
    Left,
    Right,
    /// К началу слова слева.
    WordLeft,
    /// К концу слова справа.
    WordRight,
    /// На число строк: положительное - вниз.
    Lines(isize),
    LineStart,
    LineEnd,
    FileStart,
    FileEnd,
}

pub enum Command {
    /// Файл изменился вне редактора: текст заменяется прочитанным с диска заново. История
    /// правок сбрасывается, курсор и область просмотра остаются на местах, насколько хватает
    /// нового текста.
    Reload(Buffer),
    /// Текст дописывается в конец файла, как прочитанный с диска: история правок, признак
    /// несохранённых правок, курсор, выделение и область просмотра остаются.
    Append(String),
    /// Сворачивает строки после `head` по `last` включительно, а уже свёрнутое в строке `head`
    /// разворачивает.
    Fold(usize, usize),
    /// Сворачивает строки после `head` по `last` включительно; строка `head` занимает на экране
    /// `rows` рядов. Та же свёртка получает новое число рядов, а не разворачивается.
    Tall {
        head: usize,
        last: usize,
        rows: usize,
    },
    /// Файл переименован или перенесён: текст и история правок остаются.
    Retarget(PathBuf),
    /// Сдвиг области просмотра в строках, возможно дробный: положительный - вниз.
    Scroll(f64),
    /// Сдвиг области просмотра по горизонтали в ширинах символа: положительный - вправо.
    Shift(f64),
    /// Движение курсора; при `select` выделение тянется за ним, иначе снимается.
    Move {
        motion: Motion,
        select: bool,
    },
    /// Курсор в заданное место; строка и колонка за пределами файла прижимаются к его границам.
    Place {
        cursor: Cursor,
        select: bool,
    },
    /// Выделяет слово, знаки или пробелы, в которые входит символ справа от заданного места
    /// (в конце строки - слева).
    SelectWord(Cursor),
    SelectAll,
    /// Набранный текст вместо выделения; набранное подряд отменяется одним шагом.
    /// Без символов перевода строки: они идут через `NewLine` и `Insert`.
    Type(String),
    /// Вставленный текст вместо выделения, с переводами строк файла; отменяется отдельным шагом.
    Insert(String),
    /// Тексты на места от начала до конца, с переводами строк файла, одним шагом отмены. Места
    /// не пересекаются и идут с конца текста к началу: правка не сдвигает места следующих.
    /// Курсор - в конце последней правки.
    Replace(Vec<(Cursor, Cursor, String)>),
    /// Перевод строки вместо выделения, с отступом текущей строки.
    NewLine,
    /// Шаг отступа файла вместо выделения: таб, если в отступе строки курсора таб, иначе
    /// четыре пробела.
    Indent,
    /// Удаляет выделение, а без него - текст от курсора до места, куда ведёт движение.
    Delete(Motion),
    /// Копия строки курсора (или строк выделения) ниже; курсор и выделение - на копии.
    Duplicate,
    /// Удаляет строку курсора с переводом строки (у последней - с переводом перед ней); курсор -
    /// в той же колонке строки, ставшей на её место. Текст строки - `line_text`.
    CutLine,
    /// Строка текста, вырезанная `CutLine`, над строкой курсора; курсор остаётся у своего текста.
    InsertLine(String),
    Undo,
    Redo,
    /// Состояние `state`, снятое вместе со снимком, записано на диск.
    Saved(u64),
}

impl Command {
    /// Делает ли команда новую правку текста.
    pub fn edits_text(&self) -> bool {
        matches!(
            self,
            Command::Type(_)
                | Command::Insert(_)
                | Command::Replace(_)
                | Command::NewLine
                | Command::Indent
                | Command::Delete(_)
                | Command::Duplicate
                | Command::CutLine
                | Command::InsertLine(_)
        )
    }

    /// Меняет ли команда текст: новая правка, отмена или возврат.
    pub fn changes_text(&self) -> bool {
        self.edits_text() || matches!(self, Command::Undo | Command::Redo)
    }
}

/// Свёрнутое место: строка, которая осталась видна, последняя скрытая под ней и сколько рядов
/// экрана занимает видимая строка (у обычной свёртки - один).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub head: usize,
    pub last: usize,
    pub rows: usize,
}

impl PartialEq<(usize, usize)> for Fold {
    fn eq(&self, &(head, last): &(usize, usize)) -> bool {
        (self.head, self.last) == (head, last)
    }
}

/// Правка текста и то, что нужно для её отмены.
struct Edit {
    id: u64,
    /// Номер первого затронутого символа.
    at: usize,
    removed: String,
    inserted: String,
    /// Курсор и якорь до правки.
    cursor: Cursor,
    anchor: Cursor,
    /// Отменяется и возвращается вместе с правкой под ней в стопке.
    joined: bool,
}

pub struct Editor {
    buffer: Buffer,
    top: f64,
    left: f64,
    cursor: Cursor,
    /// Второй край выделения; совпадает с курсором, когда выделения нет.
    anchor: Cursor,
    /// Колонка, к которой курсор стремится при движении по строкам.
    goal: usize,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Состояние, записанное на диск.
    saved: u64,
    /// Текст на диске; `None` - неизвестен, тогда правки есть при любом другом состоянии.
    written: Option<Rope>,
    /// Последний снимок для записи и его состояние: им станет `written`, когда запись ответит.
    taken: Option<(u64, Rope)>,
    /// Итог сравнения с `written` для состояния.
    compared: Cell<Option<(u64, bool)>>,
    /// Последней командой был набор текста: следующий набранный символ продолжает ту же правку.
    typing: bool,
    /// Свёрнутое по порядку, без пересечений.
    folds: Vec<Fold>,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        let start = Cursor { line: 0, column: 0 };

        Self {
            top: 0.0,
            left: 0.0,
            cursor: start,
            anchor: start,
            goal: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            saved: 0,
            written: Some(buffer.text.clone()),
            taken: None,
            compared: Cell::new(None),
            typing: false,
            folds: Vec::new(),
            buffer,
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    fn reload(&mut self, buffer: Buffer) {
        self.buffer = buffer;
        (self.undo, self.redo, self.saved, self.typing) = (Vec::new(), Vec::new(), 0, false);
        (self.written, self.taken) = (Some(self.buffer.text.clone()), None);
        self.compared.set(None);
        let cursor = self.clamp(self.cursor);
        (self.cursor, self.anchor, self.goal) = (cursor, cursor, cursor.column);
        self.folds.clear();
        self.top = self.top.min((self.buffer.line_count() - 1) as f64);
    }

    /// Свёрнутое по порядку строк.
    pub fn folds(&self) -> &[Fold] {
        &self.folds
    }

    /// Число рядов на экране: строки файла без скрытых, с лишними рядами высоких строк.
    pub fn rows(&self) -> usize {
        let hidden: usize = (self.folds.iter()).map(|fold| fold.last - fold.head).sum();
        let extra: usize = self.folds.iter().map(|fold| fold.rows - 1).sum();

        self.buffer.line_count() - hidden + extra
    }

    /// Первый ряд экрана строки файла `line`; у скрытой строки - ряд строки, под которой она
    /// свёрнута.
    pub fn row_of(&self, line: usize) -> usize {
        let above = self.folds.iter().take_while(|fold| fold.head < line);

        above.fold(line, |row, fold| match line <= fold.last {
            true => row - (line - fold.head),
            false => row + fold.rows - 1 - (fold.last - fold.head),
        })
    }

    /// Сколько рядов экрана занимает строка `line`.
    pub fn rows_of(&self, line: usize) -> usize {
        (self.folds.binary_search_by_key(&line, |fold| fold.head))
            .map_or(1, |at| self.folds[at].rows)
    }

    /// Строка файла, которая стоит на экране в ряду `row`.
    pub fn line_at(&self, row: usize) -> usize {
        let mut line = row;
        for fold in &self.folds {
            if fold.head >= line {
                break;
            }
            // Ряд внутри высокой строки - сама строка.
            let extra = fold.rows - 1;
            if line - fold.head <= extra {
                return fold.head;
            }
            line = line - extra + fold.last - fold.head;
        }

        line.min(self.buffer.line_count() - 1)
    }

    /// Позиция области просмотра в видимых строках, возможно дробная.
    pub fn top(&self) -> f64 {
        self.top
    }

    /// Сдвиг области просмотра вправо в ширинах символа, возможно дробный.
    pub fn left(&self) -> f64 {
        self.left
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Начало и конец выделения в порядке текста.
    pub fn selection(&self) -> Option<(Cursor, Cursor)> {
        (self.anchor != self.cursor)
            .then(|| (self.anchor.min(self.cursor), self.anchor.max(self.cursor)))
    }

    /// Сколько символов выделено, с переводами строк.
    pub fn selected_len(&self) -> usize {
        self.selected().len()
    }

    pub fn selected_text(&self) -> Option<String> {
        let range = self.selected();

        (!range.is_empty()).then(|| self.buffer.text.slice(range).to_string())
    }

    /// Строка курсора с переводом строки файла: то, что вырезает `CutLine`.
    pub fn line_text(&self) -> String {
        let line = self.cursor.line;

        format!(
            "{}{}",
            self.buffer.line(line, 0..self.len(line)),
            self.buffer.line_break
        )
    }

    /// Отличается ли текст от записанного на диск.
    pub fn is_dirty(&self) -> bool {
        let state = self.state();
        if state == self.saved {
            return false;
        }
        if let Some((_, dirty)) = self.compared.get().filter(|&(known, _)| known == state) {
            return dirty;
        }
        // Сравнение `Rope` - сначала длина в байтах, потом куски.
        let dirty = self.written.as_ref() != Some(&self.buffer.text);
        self.compared.set(Some((state, dirty)));

        dirty
    }

    /// Состояние текста: меняется с каждой правкой и возвращается к прежнему при её отмене.
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(0, |edit| edit.id)
    }

    /// Снимок текста для записи. Набор на нём завершается: следующая буква начинает новую
    /// правку, и состояние снимка остаётся в стопке отмены, чтобы ответ записи его узнал.
    pub fn snapshot(&mut self) -> Snapshot {
        self.typing = false;
        self.taken = Some((self.state(), self.buffer.text.clone()));

        self.buffer.snapshot()
    }

    /// Возвращает, изменилось ли что-либо из видимого: текст, курсор, выделение,
    /// область просмотра, признак несохранённых правок.
    pub fn apply(&mut self, command: Command) -> bool {
        // Неподдерживаемый файл не правится: его пустой текст не должен попасть на диск.
        // Проверка здесь, а не только в `edit`: парные скобки и цель курсора у правящих команд
        // двигают курсор и без `edit`.
        if command.edits_text() && !self.buffer.supported {
            return false;
        }
        let typed = matches!(command, Command::Type(_));
        let mut paired = false;
        // Шаг отмены и набор правок могут править где угодно.
        let stepped = matches!(command, Command::Undo | Command::Redo | Command::Replace(_));
        let (lines, state) = (self.buffer.line_count(), self.state());
        let touched = [self.cursor.line, self.anchor.line];
        let changed = match command {
            // Вид и отметки, а не текст и курсор: набор не прерывают, хвост не нужен.
            Command::Scroll(lines) => return self.scroll(lines),
            Command::Shift(columns) => return self.shift(columns),
            // Состояние другого редактора (файл закрыли и открыли заново, пока он писался)
            // не помечает этот ни сохранённым, ни изменённым.
            Command::Reload(buffer) => {
                self.reload(buffer);

                return true;
            }
            Command::Retarget(path) => {
                self.buffer.path = path;

                return true;
            }
            Command::Append(text) => return self.append(&text),
            Command::Saved(state) if !self.knows(state) => return false,
            Command::Saved(state) => return self.saved(state),
            // Дальше - всё, что меняет курсор или текст: оно проходит общий хвост ниже.
            Command::Fold(head, last) => self.fold(head, last),
            Command::Tall { head, last, rows } => self.tall(head, last, rows),
            Command::Move { motion, select } => {
                let vertical = matches!(motion, Motion::Lines(_));

                self.put(self.target(motion, select), select, vertical)
            }
            Command::Place { cursor, select } => self.put(self.clamp(cursor), select, false),
            Command::SelectWord(cursor) => self.select_word(cursor),
            Command::SelectAll => {
                let end = self.buffer.cursor(self.buffer.text.len_chars());

                self.select(Cursor { line: 0, column: 0 }, end)
            }
            Command::Type(text) => match self.pair(&text) {
                Some(changed) => {
                    paired = true;

                    changed
                }
                None => self.edit(self.selected(), &text, true),
            },
            Command::Insert(text) => {
                let range = self.selected();

                self.edit(range.clone(), &self.fit(&text, range), false)
            }
            Command::Replace(edits) => self.replace(edits),
            Command::NewLine => self.new_line(),
            Command::Indent => {
                let (_, step) = self.indent(self.cursor.line, self.cursor.column);

                self.edit(self.selected(), step, false)
            }
            Command::Duplicate => self.duplicate(),
            Command::CutLine => self.cut_line(),
            Command::InsertLine(text) => self.insert_line(&text),
            Command::Delete(motion) => self.delete(motion),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
        };
        // После парного знака набор начинается заново: он правил не в конце прошлой правки.
        self.typing = typed && changed && !paired;
        if self.state() != state {
            // Правка двигает свёрнутое ниже себя и разворачивает то, что задела; шаг отмены может
            // править где угодно, поэтому разворачивает всё.
            let low = touched[0].min(touched[1]).min(self.cursor.line);
            let high = touched[0].max(touched[1]);
            let moved = self.buffer.line_count() as isize - lines as isize;
            self.folds
                .retain_mut(|fold| match (fold.last < low, fold.head > high) {
                    (true, _) => !stepped,
                    (_, true) => {
                        fold.head = fold.head.saturating_add_signed(moved);
                        fold.last = fold.last.saturating_add_signed(moved);

                        !stepped
                    }
                    _ => false,
                });
        }
        // Курсор и выделение не остаются под свёрнутым: оно разворачивается.
        let ends = [self.cursor.line, self.anchor.line];
        self.folds.retain(|fold| {
            !ends
                .iter()
                .any(|&line| fold.head < line && line <= fold.last)
        });
        // После удаления строк область просмотра не остаётся за концом файла.
        self.top = self.top.min((self.rows() - 1) as f64);

        changed
    }

    fn scroll(&mut self, lines: f64) -> bool {
        if !lines.is_finite() {
            return false;
        }
        let last = self.rows() - 1;
        let top = (self.top + lines).max(0.0).min(last as f64);

        std::mem::replace(&mut self.top, top) != top
    }

    fn shift(&mut self, columns: f64) -> bool {
        if !columns.is_finite() {
            return false;
        }
        let left = (self.left + columns).max(0.0);

        std::mem::replace(&mut self.left, left) != left
    }

    fn append(&mut self, text: &str) -> bool {
        let end = self.buffer.len_chars();
        self.buffer.replace(end..end, text);

        !text.is_empty()
    }

    /// Сворачивает строки после `head` по `last`, а свёрнутое в `head` разворачивает.
    /// Возвращает, изменились ли свёртки.
    fn fold(&mut self, head: usize, last: usize) -> bool {
        let before = self.folds.len();
        self.folds.retain(|fold| fold.head != head);
        if self.folds.len() != before {
            return true;
        }

        self.hide(head, last, 1)
    }

    /// Сворачивает строки после `head` по `last` высокой строкой в `rows` рядов; у той же
    /// свёртки меняет только число рядов. Возвращает, изменились ли свёртки.
    fn tall(&mut self, head: usize, last: usize, rows: usize) -> bool {
        let rows = rows.max(1);
        if let Some(fold) =
            (self.folds.iter_mut()).find(|fold| (fold.head, fold.last) == (head, last))
        {
            return std::mem::replace(&mut fold.rows, rows) != rows;
        }
        self.folds.retain(|fold| fold.head != head);

        self.hide(head, last, rows)
    }

    /// Прячет строки после `head` по `last` под строкой `head` в `rows` рядов.
    fn hide(&mut self, head: usize, last: usize, rows: usize) -> bool {
        let last = last.min(self.buffer.line_count() - 1);
        if head < last {
            // Свёрнутое внутри нового и вокруг его границ уступает ему место.
            self.folds
                .retain(|fold| fold.last < head || fold.head > last);
            let at = self.folds.partition_point(|fold| fold.head < head);
            self.folds.insert(at, Fold { head, last, rows });
            // Курсор со скрытой строки встаёт в конец строки, которая осталась видна.
            let hidden = |cursor: Cursor| head < cursor.line && cursor.line <= last;
            if hidden(self.cursor) || hidden(self.anchor) {
                let end = Cursor {
                    line: head,
                    column: self.len(head),
                };
                (self.cursor, self.anchor, self.goal) = (end, end, end.column);
            }

            return true;
        }

        false
    }

    /// Выделяет слово, знаки или пробелы, в которые входит символ справа от места `cursor`
    /// (в конце строки - слева).
    fn select_word(&mut self, cursor: Cursor) -> bool {
        let Cursor { line, column } = self.clamp(cursor);
        let content = self.buffer.content(line);
        let kind = content
            .chars_at(column)
            .next()
            .or_else(|| content.chars_at(column).reversed().next())
            .map(Kind::of);
        let run = |chars| kind.map_or(0, |kind| count(&mut Iterator::peekable(chars), kind));
        let start = column - run(content.chars_at(column).reversed());
        let end = column + run(content.chars_at(column));

        self.select(
            Cursor {
                line,
                column: start,
            },
            Cursor { line, column: end },
        )
    }

    /// Шаг отступа у строки курсора: им отступает Enter.
    pub fn indent_unit(&self) -> &'static str {
        self.indent(self.cursor.line, usize::MAX).1
    }

    /// Отступ строки `line` до символа `column` и шаг отступа файла: таб, если в отступе
    /// таб, иначе четыре пробела.
    fn indent(&self, line: usize, column: usize) -> (String, &'static str) {
        let indent: String = (self.buffer.content(line).chars())
            .take(column)
            .take_while(|sign| matches!(sign, ' ' | '\t'))
            .collect();
        let step = if indent.contains('\t') { "\t" } else { "    " };

        (indent, step)
    }

    /// Перевод строки вместо выделения, с отступом строки. Между парными скобками блок
    /// раскрывается: курсор - на новой строке на шаг правее, закрывающая скобка - строкой
    /// ниже. После открывающей скобки новая строка - на шаг правее.
    fn new_line(&mut self) -> bool {
        let lb = self.buffer.line_break;
        if self.between_pair(false) {
            let line = self.cursor.line;
            let (indent, step) = self.indent(line, usize::MAX);
            let text = format!("{lb}{indent}{step}{lb}{indent}");
            let range = self.selected();
            let changed = self.edit(range.clone(), &self.fit(&text, range), false);
            let inside = Cursor {
                line: line + 1,
                column: indent.chars().count() + step.len(),
            };
            (self.cursor, self.anchor, self.goal) = (inside, inside, inside.column);

            return changed;
        }
        let start = self.selection().map_or(self.cursor, |(start, _)| start);
        let (indent, step) = self.indent(start.line, start.column);
        let before: String = (self.buffer.content(start.line).chars())
            .take(start.column)
            .collect();
        let step = match before.trim_end().ends_with(['{', '(', '[']) {
            true => step,
            false => "",
        };
        let text = format!("{lb}{indent}{step}");
        let range = self.selected();

        self.edit(range.clone(), &self.fit(&text, range), false)
    }

    /// Копия строки курсора (или строк выделения) ниже; курсор и выделение - на копии.
    fn duplicate(&mut self) -> bool {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        // Выделение до начала строки эту строку не захватывает.
        let last = match end.line > start.line && end.column == 0 {
            true => end.line - 1,
            false => end.line,
        };
        let from = self.buffer.index(Cursor {
            line: start.line,
            column: 0,
        });
        let to = self.buffer.index(Cursor {
            line: last,
            column: self.buffer.line_len(last),
        });
        let lines = self.buffer.text.slice(from..to).to_string();
        let text = format!("{}{lines}", self.buffer.line_break);
        let (cursor, anchor) = (self.cursor, self.anchor);
        if !self.edit(to..to, &text, false) {
            return false;
        }
        let down = |at: Cursor| Cursor {
            line: at.line + last - start.line + 1,
            ..at
        };
        (self.cursor, self.anchor) = (down(cursor), down(anchor));
        self.goal = self.cursor.column;

        true
    }

    /// См. `Command::CutLine`.
    fn cut_line(&mut self) -> bool {
        let Cursor { line, column } = self.cursor;
        let start = |line| self.buffer.index(Cursor { line, column: 0 });
        let (range, after) = match (line + 1 < self.buffer.line_count(), line) {
            (true, _) => (start(line)..start(line + 1), line),
            (false, 0) => (0..self.buffer.len_chars(), 0),
            (false, above) => {
                let end = Cursor {
                    line: above - 1,
                    column: self.len(above - 1),
                };

                (self.buffer.index(end)..self.buffer.len_chars(), above - 1)
            }
        };
        if !self.edit(range, "", false) {
            return false;
        }
        let cursor = Cursor {
            line: after,
            column: column.min(self.len(after)),
        };
        (self.cursor, self.anchor, self.goal) = (cursor, cursor, column);

        true
    }

    /// См. `Command::InsertLine`.
    fn insert_line(&mut self, text: &str) -> bool {
        let (cursor, goal, lines) = (self.cursor, self.goal, self.buffer.line_count());
        let at = self.buffer.index(Cursor {
            line: cursor.line,
            column: 0,
        });
        if !self.edit(at..at, &self.fit(text, at..at), false) {
            return false;
        }
        let cursor = Cursor {
            line: cursor.line + self.buffer.line_count() - lines,
            ..cursor
        };
        (self.cursor, self.anchor, self.goal) = (cursor, cursor, goal);

        true
    }

    /// Удаляет выделение, а без него - текст от курсора до места, куда ведёт `motion`.
    fn delete(&mut self, motion: Motion) -> bool {
        let mut range = self.selected();
        // Backspace между пустыми парными скобками удаляет обе.
        if range.is_empty() && matches!(motion, Motion::Left) && self.between_pair(true) {
            return self.edit(range.start - 1..range.start + 1, "", false);
        }
        if range.is_empty() {
            let target = self.buffer.index(self.target(motion, true));
            range = range.start.min(target)..range.start.max(target);
        }

        self.edit(range, "", false)
    }

    /// Правки `edits` одним шагом отмены, см. `Command::Replace`.
    fn replace(&mut self, edits: Vec<(Cursor, Cursor, String)>) -> bool {
        let mut changed = false;
        for (start, end, text) in edits {
            let start = self.buffer.index(self.clamp(start));
            let range = start..self.buffer.index(self.clamp(end)).max(start);
            if self.edit(range.clone(), &self.fit(&text, range), false) {
                if let Some(last) = self.undo.last_mut() {
                    last.joined = changed;
                }
                changed = true;
            }
        }

        changed
    }

    fn undo(&mut self) -> bool {
        let mut undone = false;
        while let Some(edit) = self.undo.pop() {
            let end = edit.at + edit.inserted.chars().count();
            self.buffer.replace(edit.at..end, &edit.removed);
            (self.cursor, self.anchor) = (edit.cursor, edit.anchor);
            self.goal = edit.cursor.column;
            let joined = edit.joined;
            self.redo.push(edit);
            undone = true;
            if !joined {
                break;
            }
        }

        undone
    }

    fn redo(&mut self) -> bool {
        let mut redone = false;
        while let Some(edit) = self.redo.pop_if(|edit| !redone || edit.joined) {
            let end = edit.at + edit.removed.chars().count();
            self.buffer.replace(edit.at..end, &edit.inserted);
            self.settle(edit.at + edit.inserted.chars().count());
            self.undo.push(edit);
            redone = true;
        }

        redone
    }

    /// Выделяет текст от `start` до `end`, курсор в `end`. Возвращает, изменилось ли что-то.
    fn select(&mut self, start: Cursor, end: Cursor) -> bool {
        self.goal = end.column;

        (
            std::mem::replace(&mut self.cursor, end),
            std::mem::replace(&mut self.anchor, start),
        ) != (end, start)
    }

    /// Ставит курсор; без `select` якорь переезжает к нему. Возвращает, изменилось ли что-то.
    fn put(&mut self, cursor: Cursor, select: bool, keep_goal: bool) -> bool {
        if !keep_goal {
            self.goal = cursor.column;
        }
        let anchor = if select { self.anchor } else { cursor };

        (
            std::mem::replace(&mut self.cursor, cursor),
            std::mem::replace(&mut self.anchor, anchor),
        ) != (cursor, anchor)
    }

    /// Текст для вставки на место `range`: переводы строк приведены к переводу файла, а на краях
    /// дополнены так, чтобы не слиться с одиночным соседним `\r` или `\n` в один перевод.
    fn fit(&self, text: &str, range: Range<usize>) -> String {
        let rope = &self.buffer.text;
        let before = range.start.checked_sub(1).map(|at| rope.char(at));
        let after = (range.end < rope.len_chars()).then(|| rope.char(range.end));
        let mut text = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        if self.buffer.line_break != "\n" {
            text = text.replace('\n', self.buffer.line_break);
        }
        if text.starts_with('\n') && before == Some('\r') {
            text.insert(0, '\r');
        }
        if text.ends_with('\r') && after == Some('\n') {
            text.push('\n');
        }

        text
    }

    /// Записано состояние `state`; возвращает, сменилось ли записанное.
    fn saved(&mut self, state: u64) -> bool {
        self.written = match self.taken.take() {
            Some((taken, text)) if taken == state => Some(text),
            _ if state == self.state() => Some(self.buffer.text.clone()),
            _ => None,
        };
        self.compared.set(None);

        std::mem::replace(&mut self.saved, state) != state
    }

    /// Было ли у этого текста состояние `state`: исходное или после одной из правок в стопках.
    fn knows(&self, state: u64) -> bool {
        state == 0 || (self.undo.iter().chain(&self.redo)).any(|edit| edit.id == state)
    }

    /// Заменяет символы `range` на `text` и ставит курсор после вставленного.
    fn edit(&mut self, range: Range<usize>, text: &str, typed: bool) -> bool {
        if (range.is_empty() && text.is_empty()) || !self.buffer.supported {
            return false;
        }
        let removed = self.buffer.text.slice(range.clone()).to_string();
        self.buffer.replace(range.clone(), text);
        let id = EDITS.fetch_add(1, Ordering::Relaxed) + 1;
        match self.undo.last_mut() {
            // Набор продолжается с места, где закончилась прошлая правка: между ними не было
            // ни одной команды, двигающей курсор.
            Some(last) if typed && self.typing => {
                debug_assert!(removed.is_empty());
                last.inserted.push_str(text);
                last.id = id;
            }
            _ => self.undo.push(Edit {
                id,
                at: range.start,
                removed,
                inserted: text.to_owned(),
                cursor: self.cursor,
                anchor: self.anchor,
                joined: false,
            }),
        }
        self.redo.clear();
        self.settle(range.start + text.chars().count());

        true
    }

    /// Набор парного знака: открывающая скобка или кавычка дописывает закрывающую, выделение
    /// оборачивается ими, а закрывающий знак перед таким же перешагивается. `None` - набран
    /// не парный знак или пара здесь не нужна: он набирается как обычный.
    fn pair(&mut self, text: &str) -> Option<bool> {
        let mut signs = text.chars();
        let (Some(sign), None) = (signs.next(), signs.next()) else {
            return None;
        };
        let (at, rope) = (self.buffer.index(self.cursor), &self.buffer.text);
        let next = (at < rope.len_chars()).then(|| rope.char(at));
        let before = at.checked_sub(1).map(|at| rope.char(at));
        let closer = PAIRS
            .iter()
            .find(|(open, _)| *open == sign)
            .map(|(_, close)| *close);
        let quote = QUOTES.contains(&sign);
        if let Some((start, end)) = self.selection().filter(|_| closer.is_some() || quote) {
            // Выделение оборачивается: внутри остаётся выделенным.
            let close = closer.unwrap_or(sign);
            let range = self.selected();
            let inner = rope.slice(range.clone()).to_string();
            self.edit(range, &format!("{sign}{inner}{close}"), false);
            let shift = |cursor: Cursor, by: usize| Cursor {
                column: cursor.column + by,
                ..cursor
            };
            let same = start.line == end.line;
            (self.anchor, self.cursor) = (shift(start, 1), shift(end, usize::from(same)));
            self.goal = self.cursor.column;

            return Some(true);
        }
        if next == Some(sign) && (quote || PAIRS.iter().any(|(_, close)| *close == sign)) {
            let cursor = Cursor {
                column: self.cursor.column + 1,
                ..self.cursor
            };

            return Some(self.put(cursor, false, false));
        }
        // Пара нужна, только если дальше пусто, пробел или закрывающий знак: перед словом
        // скобка набирается одна. Кавычка после буквы - апостроф, после `&` и `<` - время
        // жизни в Rust.
        let free = next.is_none_or(|next| next.is_whitespace() || ")]};,".contains(next));
        let close = match (closer, quote) {
            (Some(close), _) if free => close,
            (None, true)
                if free
                    && !before.is_some_and(|before| {
                        before.is_alphanumeric() || "&<\\".contains(before)
                    }) =>
            {
                sign
            }
            _ => return None,
        };
        self.edit(at..at, &format!("{sign}{close}"), false);
        self.settle(at + 1);

        Some(true)
    }

    /// Стоит ли курсор без выделения между открывающим и закрывающим знаком одной пары
    /// скобок, а при `quotes` - и между двумя одинаковыми кавычками.
    fn between_pair(&self, quotes: bool) -> bool {
        let (at, rope) = (self.buffer.index(self.cursor), &self.buffer.text);
        let (Some(before), true) = (
            at.checked_sub(1),
            self.selection().is_none() && at < rope.len_chars(),
        ) else {
            return false;
        };
        let (open, close) = (rope.char(before), rope.char(at));

        PAIRS.contains(&(open, close)) || (quotes && QUOTES.contains(&open) && open == close)
    }

    /// Курсор без выделения на символ с номером `index`.
    fn settle(&mut self, index: usize) {
        let cursor = self.buffer.cursor(index);
        (self.cursor, self.anchor, self.goal) = (cursor, cursor, cursor.column);
    }

    /// Номера символов выделения; без выделения - пустой промежуток на курсоре.
    fn selected(&self) -> Range<usize> {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));

        self.buffer.index(start)..self.buffer.index(end)
    }

    fn clamp(&self, cursor: Cursor) -> Cursor {
        let line = cursor.line.min(self.buffer.line_count() - 1);

        Cursor {
            line,
            column: cursor.column.min(self.len(line)),
        }
    }

    /// Место, в которое `motion` приводит курсор.
    fn target(&self, motion: Motion, select: bool) -> Cursor {
        let last = self.buffer.line_count() - 1;
        let Cursor { line, column } = self.cursor;
        let (line, column) = match (motion, self.selection()) {
            // Без Shift стрелка снимает выделение и встаёт на его край.
            (Motion::Left, Some((start, _))) if !select => return start,
            (Motion::Right, Some((_, end))) if !select => return end,
            (Motion::Left | Motion::WordLeft, _) if column == 0 && line > 0 => {
                (line - 1, self.len(line - 1))
            }
            (Motion::Right | Motion::WordRight, _) if column == self.len(line) && line < last => {
                (line + 1, 0)
            }
            (Motion::Left, _) => (line, column.saturating_sub(1)),
            (Motion::Right, _) => (line, (column + 1).min(self.len(line))),
            (Motion::WordLeft, _) => {
                let before = self.buffer.content(line).chars_at(column).reversed();

                (line, column - word(before))
            }
            (Motion::WordRight, _) => {
                let after = self.buffer.content(line).chars_at(column);

                (line, column + word(after))
            }
            (Motion::Lines(lines), _) => {
                // Шаг идёт по видимым строкам: свёрнутое курсор перешагивает, высокую строку
                // проходит за один шаг.
                let from = match lines > 0 {
                    true => self.row_of(line) + self.rows_of(line) - 1,
                    false => self.row_of(line),
                };
                let row = from.saturating_add_signed(lines).min(self.rows() - 1);
                let line = self.line_at(row);

                (line, self.goal.min(self.len(line)))
            }
            (Motion::LineStart, _) => (line, 0),
            (Motion::LineEnd, _) => (line, self.len(line)),
            (Motion::FileStart, _) => (0, 0),
            (Motion::FileEnd, _) => (last, self.len(last)),
        };

        Cursor { line, column }
    }

    fn len(&self, line: usize) -> usize {
        self.buffer.content(line).len_chars()
    }
}

/// Парные скобки и кавычки: набор открывающего знака дописывает закрывающий.
const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
const QUOTES: [char; 3] = ['"', '\'', '`'];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::tests::buffer;

    #[test]
    fn indent_unit_follows_the_cursor_line() {
        let mut editor = Editor::new(buffer("indent-unit", "\tif\n    x\n"));
        assert_eq!(editor.indent_unit(), "\t");
        editor.apply(Command::Move {
            motion: Motion::Lines(1),
            select: false,
        });
        assert_eq!(editor.indent_unit(), "    ");
        assert_eq!(editor.buffer().line_break(), "\n");
    }

    #[test]
    fn scroll_stays_within_the_file() {
        let mut editor = Editor::new(buffer("scroll", "a\nb\nc"));

        assert!(editor.apply(Command::Scroll(0.5)));
        assert_eq!(editor.top(), 0.5);
        assert!(editor.apply(Command::Scroll(10.0)));
        assert_eq!(editor.top(), 2.0);
        assert!(!editor.apply(Command::Scroll(10.0)));
        assert!(editor.apply(Command::Scroll(-10.0)));
        assert_eq!(editor.top(), 0.0);
        assert!(!editor.apply(Command::Scroll(-1.0)));
    }

    #[test]
    fn longest_line_grows_with_edits_and_never_shrinks() {
        let mut editor = Editor::new(buffer("longest", "аб\nабвг\nа"));
        assert_eq!(editor.buffer().longest_line(), 5);

        editor.apply(Command::Move {
            motion: Motion::FileEnd,
            select: false,
        });
        editor.apply(Command::Insert("123456\n12".into()));
        assert_eq!(editor.buffer().longest_line(), 8);
        editor.apply(Command::Undo);
        assert_eq!(editor.buffer().longest_line(), 8);
    }

    #[test]
    fn shift_moves_the_view_right_and_never_left_of_the_text() {
        let mut editor = Editor::new(buffer("shift", "строка"));

        assert!(editor.apply(Command::Shift(2.5)));
        assert_eq!(editor.left(), 2.5);
        assert!(editor.apply(Command::Shift(-9.0)));
        assert_eq!(editor.left(), 0.0);
        assert!(!editor.apply(Command::Shift(-1.0)));
        assert!(!editor.apply(Command::Shift(f64::NAN)));
        assert_eq!(editor.buffer().line_len(0), 6);
    }

    #[test]
    fn scroll_ignores_a_non_finite_distance() {
        let mut editor = Editor::new(buffer("nan", "a\nb\nc"));
        editor.apply(Command::Scroll(1.5));

        assert!(!editor.apply(Command::Scroll(f64::NAN)));
        assert!(!editor.apply(Command::Scroll(f64::INFINITY)));
        assert_eq!(editor.top(), 1.5);
    }

    fn moved(editor: &mut Editor, motion: Motion) -> (usize, usize) {
        editor.apply(Command::Move {
            motion,
            select: false,
        });

        (editor.cursor().line, editor.cursor().column)
    }

    #[test]
    fn cursor_steps_by_characters_and_wraps_between_lines() {
        let mut editor = Editor::new(buffer("steps", "да\r\n🙂ok"));

        assert_eq!(moved(&mut editor, Motion::Right), (0, 1));
        assert_eq!(moved(&mut editor, Motion::Right), (0, 2));
        assert_eq!(moved(&mut editor, Motion::Right), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Right), (1, 1));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (1, 3));
        assert!(!editor.apply(Command::Move {
            motion: Motion::Right,
            select: false
        }));
        assert_eq!(moved(&mut editor, Motion::LineStart), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Left), (0, 2));
        assert_eq!(moved(&mut editor, Motion::LineStart), (0, 0));
        assert!(!editor.apply(Command::Move {
            motion: Motion::Left,
            select: false
        }));
    }

    #[test]
    fn cursor_keeps_its_column_across_shorter_lines() {
        let mut editor = Editor::new(buffer("goal", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 10,
            },
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 3));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(10)), (2, 10));
        assert_eq!(moved(&mut editor, Motion::Lines(-10)), (0, 10));
    }

    #[test]
    fn horizontal_move_resets_the_kept_column() {
        let mut editor = Editor::new(buffer("reset", "длинная строка\nкор\nещё длинная"));
        editor.apply(Command::Place {
            cursor: Cursor {
                line: 0,
                column: 10,
            },
            select: false,
        });
        editor.apply(Command::Move {
            motion: Motion::Lines(1),
            select: false,
        });
        editor.apply(Command::Move {
            motion: Motion::Left,
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::Lines(1)), (2, 2));
    }

    #[test]
    fn cursor_stays_put_in_an_empty_file_and_at_extreme_distances() {
        let mut editor = Editor::new(buffer("void", ""));
        for motion in [
            Motion::Left,
            Motion::Right,
            Motion::LineEnd,
            Motion::Lines(1),
        ] {
            assert!(!editor.apply(Command::Move {
                motion,
                select: false,
            }));
        }
        let mut editor = Editor::new(buffer("extreme", "а\nб\nв"));

        assert_eq!(moved(&mut editor, Motion::Lines(isize::MAX)), (2, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(isize::MIN)), (0, 0));
    }

    fn selecting(editor: &mut Editor, motion: Motion) -> Option<((usize, usize), (usize, usize))> {
        editor.apply(Command::Move {
            motion,
            select: true,
        });

        editor
            .selection()
            .map(|(start, end)| ((start.line, start.column), (end.line, end.column)))
    }

    #[test]
    fn cursor_jumps_over_words_and_to_the_file_edges() {
        let mut editor = Editor::new(buffer("words", "  привет_мир, foo(x)\nвторая"));

        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 12));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 13));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 17));
        assert_eq!(moved(&mut editor, Motion::WordRight), (0, 18));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 17));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 14));
        assert_eq!(moved(&mut editor, Motion::LineEnd), (0, 20));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 0));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 20));
        assert_eq!(moved(&mut editor, Motion::FileEnd), (1, 6));
        assert_eq!(moved(&mut editor, Motion::FileStart), (0, 0));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (0, 0));
    }

    #[test]
    fn word_jump_stops_at_the_line_start_and_crosses_blank_runs() {
        let mut editor = Editor::new(buffer("jump", "первая\n  два2 \tтри\n   "));
        editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 4 },
            select: false,
        });

        assert_eq!(moved(&mut editor, Motion::WordLeft), (1, 2));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (1, 0));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 6));
        assert_eq!(moved(&mut editor, Motion::WordRight), (1, 11));
        assert_eq!(
            selecting(&mut editor, Motion::WordLeft),
            Some(((1, 8), (1, 11)))
        );
        assert_eq!(moved(&mut editor, Motion::FileEnd), (2, 3));
        assert_eq!(moved(&mut editor, Motion::WordLeft), (2, 0));
        assert_eq!(moved(&mut editor, Motion::WordRight), (2, 3));
    }

    #[test]
    fn selection_follows_the_cursor_and_collapses_to_its_edge() {
        let mut editor = Editor::new(buffer("select", "раз два\nтри"));
        editor.apply(Command::Place {
            cursor: Cursor { line: 0, column: 4 },
            select: false,
        });

        assert_eq!(editor.selection(), None);
        assert_eq!(
            selecting(&mut editor, Motion::Lines(1)),
            Some(((0, 4), (1, 3)))
        );
        assert_eq!(
            selecting(&mut editor, Motion::FileStart),
            Some(((0, 0), (0, 4)))
        );
        assert_eq!(
            selecting(&mut editor, Motion::Right),
            Some(((0, 1), (0, 4)))
        );
        assert_eq!(moved(&mut editor, Motion::Right), (0, 4));
        assert_eq!(editor.selection(), None);
        selecting(&mut editor, Motion::WordLeft);
        assert_eq!(moved(&mut editor, Motion::Left), (0, 0));
        assert!(editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 1 },
            select: true,
        }));
        assert_eq!(editor.selection().map(|(start, _)| start.column), Some(0));
        assert!(editor.apply(Command::Move {
            motion: Motion::Lines(0),
            select: false,
        }));
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn placed_cursor_stays_inside_the_file() {
        let mut editor = Editor::new(buffer("place", "раз\nдва"));

        assert!(editor.apply(Command::Place {
            cursor: Cursor { line: 9, column: 9 },
            select: false
        }));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 3 });
        assert!(!editor.apply(Command::Place {
            cursor: Cursor { line: 1, column: 3 },
            select: false
        }));
    }

    #[test]
    fn every_typed_letter_changes_the_revision() {
        let mut editor = Editor::new(buffer("revision", "x"));
        let first = editor.buffer().revision();
        editor.apply(Command::Type("a".into()));
        let second = editor.buffer().revision();
        editor.apply(Command::Type("b".into()));
        assert!(first != second && second != editor.buffer().revision());
    }

    #[test]
    fn brackets_and_quotes_close_themselves() {
        let mut editor = Editor::new(buffer("pairs", "x"));
        place(&mut editor, 0, 1, false);
        let typed = |editor: &mut Editor, text: &str| {
            text.chars().for_each(|sign| {
                editor.apply(Command::Type(sign.into()));
            })
        };
        typed(&mut editor, " f(");
        assert_eq!((text(&editor), editor.cursor().column), ("x f()".into(), 4));
        typed(&mut editor, "'a");
        assert_eq!(text(&editor), "x f('a')");
        typed(&mut editor, "')");
        assert_eq!(
            (text(&editor), editor.cursor().column),
            ("x f('a')".into(), 8)
        );
        // Перед словом скобка одна, после буквы кавычка - апостроф.
        place(&mut editor, 0, 0, false);
        typed(&mut editor, "(");
        assert_eq!(text(&editor), "(x f('a')");
        place(&mut editor, 0, 2, false);
        typed(&mut editor, "'");
        assert_eq!(text(&editor), "(x' f('a')");
        // Перевод строки между фигурными скобками раскрывает блок, Backspace в пустой паре
        // удаляет обе скобки, отмена снимает пару одним шагом.
        let mut block = Editor::new(buffer("block", "  if x "));
        place(&mut block, 0, 7, false);
        typed(&mut block, "{");
        block.apply(Command::NewLine);
        assert_eq!(
            (text(&block), block.cursor()),
            (
                "  if x {\n      \n  }".into(),
                Cursor { line: 1, column: 6 }
            )
        );
        block.apply(Command::Undo);
        block.apply(Command::Undo);
        assert_eq!(text(&block), "  if x ");
        // Между кавычками перевод строки обычный.
        typed(&mut block, "\"");
        block.apply(Command::NewLine);
        assert_eq!(text(&block), "  if x \"\n  \"");
        block.apply(Command::Undo);
        block.apply(Command::Undo);
        typed(&mut block, "[");
        block.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&block), "  if x ");
        // Выделение оборачивается.
        place(&mut block, 0, 2, false);
        place(&mut block, 0, 4, true);
        typed(&mut block, "\"");
        assert_eq!(
            (text(&block), block.selected_text().as_deref()),
            ("  \"if\" x ".into(), Some("if"))
        );
    }

    fn text(editor: &Editor) -> String {
        editor.buffer.text.to_string()
    }

    fn place(editor: &mut Editor, line: usize, column: usize, select: bool) {
        let cursor = Cursor { line, column };
        editor.apply(Command::Place { cursor, select });
    }

    #[test]
    fn typed_text_replaces_the_selection_and_undoes_in_one_step() {
        let mut editor = Editor::new(buffer("type", "раз два три"));
        place(&mut editor, 0, 4, false);
        place(&mut editor, 0, 7, true);
        for ch in ["д", "в", "е"] {
            assert!(editor.apply(Command::Type(ch.into())));
        }

        assert_eq!(text(&editor), "раз две три");
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 7 });
        assert!(editor.apply(Command::Undo));
        assert_eq!(text(&editor), "раз два три");
        assert_eq!(
            editor
                .selection()
                .map(|(start, end)| (start.column, end.column)),
            Some((4, 7))
        );
        assert!(editor.apply(Command::Redo));
        assert_eq!(text(&editor), "раз две три");
        assert!(!editor.apply(Command::Redo));
    }

    #[test]
    fn cursor_move_starts_a_new_undo_step() {
        let mut editor = Editor::new(buffer("steps-undo", ""));
        editor.apply(Command::Type("а".into()));
        editor.apply(Command::Type("б".into()));
        place(&mut editor, 0, 0, false);
        editor.apply(Command::Type("в".into()));

        assert_eq!(text(&editor), "ваб");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "аб");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "");
        assert!(!editor.apply(Command::Undo));
    }

    #[test]
    fn delete_removes_the_selection_or_up_to_the_motion_target() {
        let mut editor = Editor::new(buffer("delete", "первая\nвторая строка\nтретья"));
        place(&mut editor, 1, 0, false);

        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "перваявторая строка\nтретья");
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 6 });
        assert!(editor.apply(Command::Delete(Motion::WordRight)));
        assert_eq!(text(&editor), "первая строка\nтретья");
        assert!(editor.apply(Command::Delete(Motion::Right)));
        assert_eq!(text(&editor), "перваястрока\nтретья");
        place(&mut editor, 1, 3, true);
        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "перваятья");
        place(&mut editor, 0, 0, false);
        assert!(!editor.apply(Command::Delete(Motion::Left)));
        for _ in 0..4 {
            editor.apply(Command::Undo);
        }
        assert_eq!(text(&editor), "первая\nвторая строка\nтретья");
    }

    #[test]
    fn indent_steps_by_the_indent_of_the_line() {
        let mut editor = Editor::new(buffer("indent", "\tа\n  б\n"));
        place(&mut editor, 0, 1, false);
        editor.apply(Command::Indent);
        place(&mut editor, 1, 2, false);
        editor.apply(Command::Indent);
        assert_eq!(text(&editor), "\t\tа\n      б\n");
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 6 });
    }

    #[test]
    fn new_line_keeps_the_indent_and_the_line_break_of_the_file() {
        let end = Command::Move {
            motion: Motion::LineEnd,
            select: false,
        };
        let mut editor = Editor::new(buffer("newline", "    если {\r\n\tконец"));
        editor.apply(end);
        editor.apply(Command::NewLine);
        // После открывающей скобки - на шаг правее.
        assert_eq!(text(&editor), "    если {\r\n        \r\n\tконец");
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 8 });

        // Внутри отступа переносится только его часть слева от курсора.
        place(&mut editor, 0, 2, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "  \r\n    если {\r\n        \r\n\tконец");

        // Выделение заменяется переводом строки с отступом его первой строки.
        place(&mut editor, 1, 6, false);
        place(&mut editor, 3, 1, true);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "  \r\n    ес\r\n    конец");
    }

    #[test]
    fn line_is_duplicated_below() {
        let mut editor = Editor::new(buffer("dup", "раз\nдва\nтри"));
        place(&mut editor, 0, 1, false);
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nраз\nдва\nтри");
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 1 });
        // Строки выделения - целиком, выделение переезжает на копию.
        place(&mut editor, 2, 1, true);
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nраз\nдва\nраз\nдва\nтри");
        assert_eq!(editor.cursor(), Cursor { line: 4, column: 1 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nраз\nдва\nтри");
    }

    #[test]
    fn line_is_cut_and_pasted_above_as_a_whole() {
        let mut editor = Editor::new(buffer("cut", "раз\nдва\nтри"));
        place(&mut editor, 0, 2, false);
        let cut = editor.line_text();
        assert_eq!(cut, "раз\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "два\nтри");
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 2 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nдва\nтри");
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 2 });
        editor.apply(Command::Redo);
        // Вставка - над строкой курсора, курсор остаётся у своего текста.
        place(&mut editor, 1, 1, false);
        editor.apply(Command::InsertLine(cut));
        assert_eq!(text(&editor), "два\nраз\nтри");
        assert_eq!(editor.cursor(), Cursor { line: 2, column: 1 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "два\nтри");
    }

    #[test]
    fn last_line_is_cut_with_the_line_break_before_it() {
        let mut editor = Editor::new(buffer("cut-last", "а\r\nдлинная"));
        place(&mut editor, 1, 5, false);
        assert_eq!(editor.line_text(), "длинная\r\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "а");
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 1 });
        // Колонка, к которой курсор стремится, остаётся прежней.
        editor.apply(Command::InsertLine("длинная\n".into()));
        assert_eq!(text(&editor), "длинная\r\nа");
        editor.apply(Command::Move {
            motion: Motion::Lines(-1),
            select: false,
        });
        assert_eq!(editor.cursor(), Cursor { line: 0, column: 5 });
        // Единственная строка вырезается целиком, пустой файл не правится.
        let mut editor = Editor::new(buffer("cut-only", "одна"));
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "");
        assert!(!editor.apply(Command::CutLine));
    }

    #[test]
    fn lone_carriage_returns_stay_valid_line_breaks() {
        let mut editor = Editor::new(buffer("cr", "а\rX\nб"));
        place(&mut editor, 1, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\r\rX\nб");

        // Удаление X сливает `\r` и `\n` в один перевод строки: курсор встаёт в конец строки перед
        // ним.
        place(&mut editor, 2, 1, false);
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "а\r\r\nб");
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 0 });
        for motion in [
            Motion::WordLeft,
            Motion::WordRight,
            Motion::Left,
            Motion::Right,
        ] {
            editor.apply(Command::Move {
                motion,
                select: false,
            });
        }
        editor.apply(Command::Delete(Motion::WordRight));
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а\r\rX\nб");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "а\r\r\nб");
    }

    #[test]
    fn replace_is_one_undo_step() {
        let mut editor = Editor::new(buffer("replace", "<?php\nnew Fo"));
        editor.apply(Command::Type("x".into()));
        let at = |line, column| Cursor { line, column };
        let edits = vec![
            (at(1, 4), at(1, 6), "Foo".to_owned()),
            (at(0, 6), at(0, 6), "\nuse A\\Foo;".to_owned()),
        ];
        assert!(editor.apply(Command::Replace(edits)));
        assert_eq!(text(&editor), "x<?php\nuse A\\Foo;\nnew Foo");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "x<?php\nnew Fo");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "x<?php\nuse A\\Foo;\nnew Foo");
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "<?php\nnew Fo");
    }

    #[test]
    fn scroll_between_typed_characters_keeps_one_undo_step() {
        let mut editor = Editor::new(buffer("typing-scroll", "а\nб\nв"));
        editor.apply(Command::Type("x".into()));
        editor.apply(Command::Scroll(1.0));
        editor.apply(Command::Saved(0));
        editor.apply(Command::Type("y".into()));
        editor.apply(Command::Undo);

        assert_eq!(text(&editor), "а\nб\nв");
    }

    #[test]
    fn new_edit_after_undo_drops_the_redo_and_stays_dirty() {
        let mut editor = Editor::new(buffer("branch", ""));
        editor.apply(Command::Insert("а".into()));
        editor.apply(Command::Saved(editor.state()));
        editor.apply(Command::Undo);
        editor.apply(Command::Insert("б".into()));

        assert!(editor.is_dirty());
        assert!(!editor.apply(Command::Redo));
        assert_eq!(text(&editor), "б");
    }

    #[test]
    fn save_of_an_older_state_leaves_the_text_dirty() {
        let mut editor = Editor::new(buffer("stale", ""));
        editor.apply(Command::Insert("а".into()));
        let state = editor.state();
        editor.apply(Command::Insert("б".into()));
        editor.apply(Command::Saved(state));

        assert!(editor.is_dirty());
    }

    #[test]
    fn dirty_follows_the_saved_state_through_undo_and_redo() {
        let mut editor = Editor::new(buffer("dirty", "текст"));
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("а".into()));
        assert!(editor.is_dirty());
        let state = editor.state();
        assert!(editor.apply(Command::Saved(state)));
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("б".into()));
        assert!(editor.is_dirty());
        editor.apply(Command::Undo);
        assert!(
            editor.is_dirty(),
            "набранное подряд - одна правка, её отмена уводит от сохранённого"
        );
        editor.apply(Command::Redo);
        editor.apply(Command::Saved(editor.state()));
        editor.apply(Command::Undo);
        assert!(editor.is_dirty());
        editor.apply(Command::Redo);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn word_and_whole_text_are_selected() {
        let mut editor = Editor::new(buffer("select-word", "foo(привет_мир)  бар\nвторая"));
        let mut word = |column| {
            editor.apply(Command::SelectWord(Cursor { line: 0, column }));

            editor
                .selection()
                .map(|(start, end)| (start.column, end.column))
        };

        assert_eq!(word(1), Some((0, 3)));
        assert_eq!(word(3), Some((3, 4)));
        assert_eq!(word(8), Some((4, 14)));
        assert_eq!(word(15), Some((15, 17)));
        assert_eq!(word(99), Some((17, 20)));
        assert!(!editor.apply(Command::SelectWord(Cursor {
            line: 0,
            column: 99
        })));
        assert!(editor.apply(Command::SelectAll));
        assert!(!editor.apply(Command::SelectAll));
        assert_eq!(
            editor.selection(),
            Some((Cursor { line: 0, column: 0 }, Cursor { line: 1, column: 6 }))
        );
        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "");
        assert_eq!(editor.buffer().line_count(), 1);
    }

    #[test]
    fn nothing_is_selected_in_an_empty_file() {
        let mut editor = Editor::new(buffer("empty-select", ""));

        assert!(!editor.apply(Command::SelectAll));
        assert!(!editor.apply(Command::SelectWord(Cursor { line: 0, column: 0 })));
        assert_eq!(editor.selection(), None);
    }

    #[test]
    fn appended_text_leaves_cursor_selection_and_history_alone() {
        let mut editor = Editor::new(buffer("append", "раз\nдва"));
        editor.apply(Command::Type("я".into()));
        editor.apply(Command::Saved(editor.state()));
        place(&mut editor, 0, 1, false);
        place(&mut editor, 1, 2, true);
        let selection = editor.selection();

        assert!(editor.apply(Command::Append("\nтри".into())));
        assert_eq!(text(&editor), "яраз\nдва\nтри");
        assert_eq!(editor.selection(), selection);
        assert!(!editor.is_dirty());
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nдва\nтри");
    }

    #[test]
    fn folded_lines_are_skipped_and_unfold_under_the_cursor() {
        let mut editor = Editor::new(buffer("fold", "0\n1\n2\n3\n4\n5\n6"));
        editor.apply(Command::Fold(1, 3));
        editor.apply(Command::Fold(4, 5));

        assert_eq!(editor.rows(), 4);
        assert_eq!(editor.folds(), [(1, 3), (4, 5)]);
        assert_eq!([0, 1, 2, 3].map(|row| editor.line_at(row)), [0, 1, 4, 6]);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6].map(|line| editor.row_of(line)),
            [0, 1, 1, 1, 2, 2, 3]
        );
        place(&mut editor, 1, 0, false);
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (4, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (6, 0));
        // Правка выше двигает свёрнутое, курсор на скрытой строке его разворачивает.
        place(&mut editor, 0, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(editor.folds(), [(2, 4), (5, 6)]);
        place(&mut editor, 3, 0, false);
        assert_eq!(editor.folds(), [(5, 6)]);
        assert!(editor.apply(Command::Fold(5, 6)));
        assert_eq!((editor.folds().len(), editor.rows()), (0, 8));
        // Свернуть одну строку нечего: видимое не меняется.
        assert!(!editor.apply(Command::Fold(7, 7)));
    }

    #[test]
    fn tall_fold_is_one_step_for_the_cursor_and_several_rows_on_screen() {
        let mut editor = Editor::new(buffer("tall", "0\n1\n2\n3\n4\n5"));
        let tall = |rows| Command::Tall {
            head: 1,
            last: 3,
            rows,
        };
        assert!(editor.apply(tall(4)));
        // Строка 1 занимает ряды 1-4, строки 2 и 3 скрыты.
        assert_eq!(editor.rows(), 7);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6].map(|row| editor.line_at(row)),
            [0, 1, 1, 1, 1, 4, 5]
        );
        assert_eq!(
            [0, 1, 2, 4, 5].map(|line| editor.row_of(line)),
            [0, 1, 1, 5, 6]
        );
        assert_eq!(editor.rows_of(1), 4);
        // Курсор проходит высокую строку за шаг в обе стороны.
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (1, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(1)), (4, 0));
        assert_eq!(moved(&mut editor, Motion::Lines(-1)), (1, 0));
        // Та же свёртка меняет высоту, а не разворачивается; обычная свёртка её снимает.
        assert!(editor.apply(tall(2)));
        assert!(!editor.apply(tall(2)));
        assert_eq!((editor.rows(), editor.folds()[0].rows), (5, 2));
        assert!(editor.apply(Command::Fold(1, 3)));
        assert!(editor.folds().is_empty());
        // Правка в видимой строке и переход на скрытую разворачивают высокую строку.
        editor.apply(tall(3));
        place(&mut editor, 1, 0, false);
        editor.apply(Command::Type("x".into()));
        assert!(editor.folds().is_empty());
        editor.apply(tall(3));
        place(&mut editor, 2, 0, false);
        assert!(editor.folds().is_empty());
    }

    #[test]
    fn folds_follow_deleted_lines_unfold_when_edited_and_on_undo() {
        let mut editor = Editor::new(buffer("fold-edit", "0\n1\n2\n3\n4\n5\n6\n7"));
        editor.apply(Command::Fold(3, 4));
        editor.apply(Command::Fold(6, 7));
        // Удалённая строка выше сдвигает свёрнутое вверх.
        place(&mut editor, 1, 0, false);
        place(&mut editor, 2, 0, true);
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(editor.folds(), [(2, 3), (5, 6)]);
        // Правка в первой строке свёрнутого разворачивает его, остальное остаётся.
        place(&mut editor, 2, 0, false);
        editor.apply(Command::Type("x".into()));
        assert_eq!(editor.folds(), [(5, 6)]);
        // Шаг отмены может править где угодно: разворачивается всё.
        editor.apply(Command::Undo);
        assert!(editor.folds().is_empty());
    }

    #[test]
    fn edit_keeps_the_view_inside_the_file() {
        let mut editor = Editor::new(buffer("shrink", "а\nб\nв\nг"));
        editor.apply(Command::Scroll(3.0));
        editor.apply(Command::SelectAll);
        editor.apply(Command::Type("я".into()));

        assert_eq!(editor.top(), 0.0);
    }

    #[test]
    fn inserted_text_takes_the_line_break_of_the_file() {
        let pasted = "раз\r\nдва\rтри\nчетыре";
        for (name, file, expected) in [
            ("paste-lf", "x\ny", "раз\nдва\nтри\nчетыреx\ny"),
            ("paste-crlf", "x\r\ny", "раз\r\nдва\r\nтри\r\nчетыреx\r\ny"),
            ("paste-cr", "x\ry", "раз\rдва\rтри\rчетыреx\ry"),
        ] {
            let mut editor = Editor::new(buffer(name, file));
            editor.apply(Command::Insert(pasted.into()));

            assert_eq!(text(&editor), expected);
            assert_eq!(editor.cursor(), Cursor { line: 3, column: 6 });
            editor.apply(Command::Undo);
            assert_eq!(text(&editor), file);
        }
    }

    #[test]
    fn inserted_line_breaks_do_not_merge_with_lone_neighbours() {
        let mut editor = Editor::new(buffer("paste-mixed", "а\nб\rв"));
        place(&mut editor, 2, 0, false);
        editor.apply(Command::Insert("\nx".into()));
        assert_eq!(text(&editor), "а\nб\r\r\nxв");

        let mut editor = Editor::new(buffer("paste-mixed-cr", "а\rб\nв"));
        place(&mut editor, 1, 1, false);
        editor.apply(Command::Insert("x\n".into()));
        assert_eq!(text(&editor), "а\rбx\r\n\nв");
    }

    #[test]
    fn selected_text_is_copied_with_its_line_breaks() {
        let mut editor = Editor::new(buffer("copy", "раз\r\nдва"));
        assert_eq!(editor.selected_text(), None);
        place(&mut editor, 0, 1, false);
        place(&mut editor, 1, 2, true);

        assert_eq!(editor.selected_text().as_deref(), Some("аз\r\nдв"));
    }

    #[test]
    fn new_line_does_not_merge_with_a_lone_neighbour_break() {
        let mut editor = Editor::new(buffer("mixed", "а\nб\rв"));
        place(&mut editor, 2, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\nб\r\r\nв");
        assert_eq!(editor.cursor(), Cursor { line: 3, column: 0 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а\nб\rв");

        let mut editor = Editor::new(buffer("mixed-cr", "а\rб\nв"));
        place(&mut editor, 1, 1, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\rб\r\n\nв");
        assert_eq!(editor.cursor(), Cursor { line: 2, column: 0 });
    }

    #[test]
    fn unsupported_file_is_never_edited() {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-opaque", std::process::id()));
        std::fs::write(&path, [0xff]).unwrap();
        let mut editor = Editor::new(Buffer::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();

        assert!(!editor.apply(Command::Type("а".into())));
        assert!(!editor.apply(Command::Insert("а\nб".into())));
        assert!(!editor.apply(Command::NewLine));
        // Парные знаки и кавычки тоже: курсор не уходит за конец пустого текста.
        for sign in ["(", "[", "{", "\"", "'", "`"] {
            assert!(!editor.apply(Command::Type(sign.into())));
        }
        assert!(!editor.apply(Command::Duplicate));
        assert!(!editor.is_dirty());
        assert_eq!(editor.buffer().line_len(0), 0);
    }

    #[test]
    fn fold_ends_typing_so_undo_takes_back_only_its_own_letters() {
        let mut editor = Editor::new(buffer("fold-typing", "fn a() {\n    x\n}\n"));
        place(&mut editor, 1, 5, false);
        editor.apply(Command::Type("1".into()));
        // Свёртка переносит курсор на строку заголовка; буква там - уже другая правка.
        editor.apply(Command::Fold(0, 2));
        editor.apply(Command::Type("2".into()));
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "fn a() {\n    x\n}\n");
    }

    #[test]
    fn saved_state_of_another_editor_is_ignored() {
        let mut first = Editor::new(buffer("saved-first", "а"));
        first.apply(Command::Type("б".into()));
        let mut second = Editor::new(buffer("saved-second", "а"));

        // Ответ записи первого редактора не делает нетронутый второй изменённым.
        assert!(!second.apply(Command::Saved(first.state())));
        assert!(!second.is_dirty());
        assert!(first.apply(Command::Saved(first.state())));
        assert!(!first.is_dirty());
        // Отменённое состояние остаётся своим.
        let state = first.state();
        first.apply(Command::Undo);
        first.apply(Command::Saved(0));
        assert!(first.apply(Command::Saved(state)));
        assert!(first.is_dirty());
    }

    #[test]
    fn typing_after_a_snapshot_is_a_new_undo_step() {
        let mut editor = Editor::new(buffer("snapshot-step", ""));
        editor.apply(Command::Type("а".into()));
        let saved = editor.state();
        editor.snapshot();
        editor.apply(Command::Type("б".into()));

        // Запись снимка завершилась после следующей буквы: отмена возвращает к записанному.
        assert!(editor.apply(Command::Saved(saved)));
        assert!(editor.is_dirty());
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а");
        assert!(!editor.is_dirty());
    }

    #[test]
    fn text_back_to_the_written_one_is_clean() {
        let mut editor = Editor::new(buffer("typed-erased", "текст"));
        editor.apply(Command::Type("а".into()));
        assert!(editor.is_dirty());
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "текст");
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("б".into()));
        editor.apply(Command::Undo);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn same_length_other_text_is_dirty() {
        let mut editor = Editor::new(buffer("same-length", "ab"));
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("ba".into()));

        assert_eq!(text(&editor), "ba");
        assert!(editor.is_dirty());
    }

    #[test]
    fn written_snapshot_becomes_the_text_on_disk() {
        let mut editor = Editor::new(buffer("written", ""));
        editor.apply(Command::Type("а".into()));
        let state = editor.state();
        editor.snapshot();
        editor.apply(Command::Type("б".into()));
        editor.apply(Command::Saved(state));
        assert!(editor.is_dirty());
        editor.apply(Command::Delete(Motion::Left));
        assert!(
            !editor.is_dirty(),
            "текст снова совпал с записанным снимком"
        );
        editor.apply(Command::Delete(Motion::Left));
        assert!(editor.is_dirty());
    }

    #[test]
    fn comparison_is_cached_for_the_state() {
        let mut editor = Editor::new(buffer("big", &"строка\n".repeat(100_000)));
        editor.apply(Command::Type("а".into()));
        editor.apply(Command::Delete(Motion::Left));
        editor.apply(Command::Type("б".into()));
        assert!(editor.is_dirty());
        // Записанный текст подменён на текущий: признак берётся из кэша, без нового сравнения.
        editor.written = Some(editor.buffer.text.clone());
        assert!(editor.is_dirty());
    }

    #[test]
    fn reload_takes_the_new_text_and_keeps_the_place() {
        let mut editor = Editor::new(buffer("reload", "раз\nдва\nтри\nчетыре"));
        editor.apply(Command::Scroll(3.0));
        place(&mut editor, 3, 5, false);
        editor.apply(Command::Type("!".into()));
        editor.apply(Command::Reload(buffer("reload", "раз\nдва")));

        assert_eq!(text(&editor), "раз\nдва");
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 3 });
        assert_eq!(editor.top(), 1.0);
        assert!(!editor.is_dirty() && !editor.apply(Command::Undo));
        editor.apply(Command::Retarget("/x/y.rs".into()));
        assert_eq!(editor.buffer().path(), std::path::Path::new("/x/y.rs"));
    }
}
