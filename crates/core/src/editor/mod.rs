//! Состояние редактора: область просмотра, курсоры, выделение, свёрнутые строки, перенос строк,
//! парные скобки, команды и их применение, отмена.

use std::{cell::Cell, ops::Range, path::PathBuf, sync::atomic::AtomicU64};

use ropey::Rope;

use crate::{
    buffer::{Buffer, Snapshot, TextPosition},
    encoding::FileEncoding,
};

mod carets;
mod folds;
mod history;
mod inlays;
mod motion;
mod typing;
mod wrap;

use carets::Caret;
pub use carets::CaretRange;
use history::Edit;
pub use inlays::{INLAY_SIZE, Inlay};

/// Число правок во всех редакторах: номер состояния текста не повторяется у файла, закрытого
/// и открытого заново, и запись прежнего редактора не помечает новый сохранённым.
static EDITS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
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

#[derive(Debug)]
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
    FoldTall {
        head: usize,
        last: usize,
        rows: usize,
    },
    /// Файл переименован или перенесён: текст и история правок остаются.
    SetPath(PathBuf),
    /// Текст пишется на диск в другой кодировке: пока она не записана, в файле правки.
    Encode(FileEncoding),
    /// То же, но текст остаётся тем же: номер его прежний.
    RelabelEncoding(FileEncoding),
    /// Сдвиг области просмотра в строках, возможно дробный: положительный - вниз.
    Scroll(f64),
    /// Сдвиг области просмотра по горизонтали в ширинах символа: положительный - вправо. При
    /// переносе строк области сдвигать некуда.
    ScrollSideways(f64),
    /// Строки переносятся по ширине области в ячейках; ноль - не переносятся. Верх области
    /// просмотра остаётся на том же месте текста.
    Wrap(usize),
    /// Подсказки в тексте заменяются новыми.
    Inlays(Vec<Inlay>),
    /// Движение каждого курсора; при `select` выделение тянется за ним, иначе снимается.
    Move {
        motion: Motion,
        select: bool,
    },
    /// Один курсор в заданное место; строка и колонка за пределами файла прижимаются к его
    /// границам.
    SetCaret {
        caret_position: TextPosition,
        select: bool,
    },
    /// Один курсор, выделяющий слово, символы или пробелы, в которые входит символ справа
    /// от заданного места (в конце строки - слева).
    SelectWord(TextPosition),
    SelectAll,
    /// Команды правки ниже, кроме `Replace`, - каждому курсору, одним шагом отмены.
    ///
    /// Набранный текст вместо выделения; набранное подряд отменяется одним шагом.
    /// Без символов перевода строки: они идут через `NewLine` и `Insert`.
    Type(String),
    /// Вставленный текст вместо выделения, с переводами строк файла; отменяется отдельным шагом.
    /// Текст из стольких же строк, сколько курсоров, - по строке на курсор.
    Insert(String),
    /// Тексты на места от начала до конца, с переводами строк файла, одним шагом отмены. Места
    /// не пересекаются и идут с конца текста к началу: правка не сдвигает места следующих.
    /// Один курсор - в конце последней правки.
    Replace(Vec<(TextPosition, TextPosition, String)>),
    /// Правки как у `Replace`, сделанные в стороне от курсора (исправление сервера: импорт и
    /// т.п.): курсор и выделение остаются на своём тексте и сдвигаются вместе с ним.
    ReplaceElsewhere(Vec<(TextPosition, TextPosition, String)>),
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
    /// Текст из стольких же строк, сколько курсоров, - по строке на курсор.
    InsertLine(String),
    /// Курсор в месте убирается, если он там есть и не единственный, иначе добавляется главным.
    ToggleCaret(TextPosition),
    /// Новый главный курсор на строку выше (-1) или ниже (1) главного.
    AddCaretLine(isize),
    /// Без выделения у главного курсора - слово под ним, иначе курсор на следующее вхождение
    /// выделенного.
    SelectNext,
    /// Убирает главный курсор: главным становится добавленный перед ним.
    DropLast,
    /// Курсоры на все вхождения выделенного у главного курсора (без выделения - слова под ним).
    SelectEvery,
    /// Оставляет один главный курсор.
    SingleCaret,
    /// Ставит курсоры, главный - последний.
    SetCarets(Vec<CaretRange>),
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
                | Command::ReplaceElsewhere(_)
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

pub struct Editor {
    buffer: Buffer,
    top: f64,
    left: f64,
    /// Главный курсор - последний добавленный.
    caret_position: TextPosition,
    /// Второй край выделения; совпадает с курсором, когда выделения нет.
    anchor: TextPosition,
    /// Колонка, к которой курсор стремится при движении по строкам.
    goal_column: usize,
    /// Остальные курсоры в порядке добавления; не пересекаются ни друг с другом, ни с главным.
    other_carets: Vec<Caret>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Байт текста в правках `undo` и `redo`.
    history_size: usize,
    /// Состояние под самой старой правкой `undo`: исходное или после последней выброшенной.
    oldest_state: u64,
    /// Состояние, записанное на диск.
    saved: u64,
    /// Текст на диске; `None` - неизвестен, тогда правки есть при любом другом состоянии.
    disk_text: Option<Rope>,
    /// Кодировка файла на диске.
    disk_encoding: FileEncoding,
    /// Последний снимок для записи, его состояние и кодировка: ими станут `disk_text` и
    /// `disk_encoding`, когда запись ответит.
    last_snapshot: Option<(u64, Rope, FileEncoding)>,
    /// Итог сравнения с `disk_text` для состояния.
    dirty_cache: Cell<Option<(u64, bool)>>,
    /// Последней командой был набор текста: следующий набранный символ продолжает ту же правку.
    typing: bool,
    /// Свёрнутое по порядку, без пересечений.
    folds: Vec<Fold>,
    wraps: wrap::LineWraps,
    /// Подсказки в тексте по порядку мест.
    inlays: Vec<Inlay>,
}

/// Сводка: файл, состояние текста, правки, курсоры и место; сам текст не печатается.
impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("path", &self.buffer.path())
            .field("revision", &self.buffer.revision())
            .field("dirty", &self.is_dirty())
            .field("cursor", &self.caret_position)
            .field("anchor", &self.anchor)
            .field("others", &self.other_carets)
            .field("top", &self.top)
            .field("left", &self.left)
            .finish_non_exhaustive()
    }
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        let start = TextPosition { line: 0, column: 0 };

        Self {
            top: 0.0,
            left: 0.0,
            caret_position: start,
            anchor: start,
            goal_column: 0,
            other_carets: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            history_size: 0,
            oldest_state: 0,
            saved: 0,
            disk_text: Some(buffer.text.clone()),
            disk_encoding: buffer.encoding,
            last_snapshot: None,
            dirty_cache: Cell::new(None),
            typing: false,
            folds: Vec::new(),
            wraps: wrap::LineWraps::default(),
            inlays: Vec::new(),
            buffer,
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    fn reload(&mut self, buffer: Buffer) {
        self.buffer = buffer;
        self.buffer.renumber();
        (self.undo, self.redo, self.saved, self.typing) = (Vec::new(), Vec::new(), 0, false);
        (self.history_size, self.oldest_state) = (0, 0);
        (self.disk_text, self.last_snapshot) = (Some(self.buffer.text.clone()), None);
        self.disk_encoding = self.buffer.encoding;
        self.dirty_cache.set(None);
        let position = self.clamp(self.caret_position);
        (self.caret_position, self.anchor) = (position, position);
        self.other_carets.clear();
        self.folds.clear();
        self.top = self.top.min((self.buffer.line_count() - 1) as f64);
    }

    /// Позиция области просмотра в видимых строках, возможно дробная.
    pub fn top(&self) -> f64 {
        self.top
    }

    /// Сдвиг области просмотра вправо в ширинах символа, возможно дробный.
    pub fn left(&self) -> f64 {
        self.left
    }

    pub fn caret_position(&self) -> TextPosition {
        self.caret_position
    }

    /// Начало и конец выделения главного курсора в порядке текста.
    pub fn selection(&self) -> Option<(TextPosition, TextPosition)> {
        (self.anchor != self.caret_position).then(|| {
            (
                self.anchor.min(self.caret_position),
                self.anchor.max(self.caret_position),
            )
        })
    }

    /// Сколько символов выделено главным курсором, с переводами строк.
    pub fn selected_len(&self) -> usize {
        self.selected().len()
    }

    /// Выделенное курсорами по порядку в тексте, через перевод строки; `None` - выделения нет.
    pub fn selected_text(&self) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        let mut ranges: Vec<(TextPosition, TextPosition)> =
            (self.carets()).map(|caret| caret.bounds()).collect();
        ranges.sort();
        let texts: Vec<String> = (ranges.into_iter())
            .map(|(start, end)| {
                let range = self.buffer.index(start)..self.buffer.index(end);
                self.buffer.text.slice(range).to_string()
            })
            .collect();

        Some(texts.join("\n"))
    }

    /// Строки курсоров по порядку, каждая с переводом строки файла: то, что вырезает `CutLine`.
    pub fn line_text(&self) -> String {
        let mut lines: Vec<usize> = self.carets().map(|caret| caret.position.line).collect();
        lines.sort_unstable();
        lines.dedup();
        let text = |line: usize| {
            let content = self.buffer.line(line, 0..self.len(line));

            format!("{content}{}", self.buffer.line_break)
        };

        lines.into_iter().map(text).collect()
    }

    /// Снимок текста для записи. Набор на нём завершается: следующая буква начинает новую
    /// правку, и состояние снимка остаётся в стопке отмены, чтобы ответ записи его узнал.
    pub fn take_snapshot(&mut self) -> Snapshot {
        self.typing = false;
        let encoding = self.buffer.encoding;
        self.last_snapshot = Some((self.state(), self.buffer.text.clone(), encoding));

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
        // Движение по рядам, новый курсор рядом и вырезание/вставка строки целиком сохраняют
        // колонку, к которой стремится курсор.
        let keeps_goal = matches!(
            command,
            Command::Move {
                motion: Motion::Lines(_),
                ..
            } | Command::AddCaretLine(_)
                | Command::CutLine
                | Command::InsertLine(_)
                | Command::ReplaceElsewhere(_)
        );
        let mut paired = false;
        // Шаг отмены и набор правок могут править где угодно.
        let stepped = matches!(
            command,
            Command::Undo | Command::Redo | Command::Replace(_) | Command::ReplaceElsewhere(_)
        );
        let (lines, state) = (self.buffer.line_count(), self.state());
        let (touched, many) = (self.span(), self.other_carets.len());
        let (first, typing) = (self.undo.len(), self.typing);
        // Место, слово, весь текст и набор правок - у одного курсора.
        if matches!(
            command,
            Command::SetCaret { .. }
                | Command::SelectWord(_)
                | Command::SelectAll
                | Command::Replace(_)
                | Command::ReplaceElsewhere(_)
        ) {
            self.other_carets.clear();
        }
        let changed = match command {
            // Вид и отметки, а не текст и курсор: набор не прерывают, хвост не нужен.
            Command::Scroll(lines) => return self.scroll(lines),
            Command::ScrollSideways(columns) => return self.scroll_sideways(columns),
            Command::Wrap(width) => {
                let changed = self.wrap(width);
                self.refresh_goal_columns();

                return changed;
            }
            // Состояние другого редактора (файл закрыли и открыли заново, пока он писался)
            // не помечает этот ни сохранённым, ни изменённым.
            Command::Reload(buffer) => {
                self.reload(buffer);
                self.rewrap();
                self.refresh_goal_columns();

                return true;
            }
            Command::Inlays(inlays) => return self.set_inlays(inlays),
            Command::SetPath(path) => {
                self.buffer.path = path;

                return true;
            }
            Command::RelabelEncoding(encoding) => return self.set_encoding(encoding),
            Command::Encode(encoding) => {
                if !self.set_encoding(encoding) {
                    return false;
                }
                // Новый номер текста: пустая правка в начале, держатели копий не теряют правок.
                self.buffer.replace(0..0, "");
                self.rewrap();

                return true;
            }
            Command::Append(text) => {
                let changed = self.append(&text);
                self.rewrap();

                return changed;
            }
            Command::Saved(state) if !self.has_state(state) => return false,
            Command::Saved(state) => return self.saved(state),
            // Дальше - всё, что меняет курсор или текст: оно проходит общий хвост ниже.
            Command::Fold(head, last) => self.fold(head, last),
            Command::FoldTall { head, last, rows } => self.fold_tall(head, last, rows),
            Command::Move { motion, select } => {
                let vertical = matches!(motion, Motion::Lines(_));

                self.for_each_caret(|editor, _| {
                    editor.put(editor.target(motion, select), select, vertical)
                })
            }
            Command::SetCaret {
                caret_position,
                select,
            } => self.put(self.clamp_position(caret_position), select, false),
            Command::SelectWord(position) => self.select_word(position),
            Command::SelectAll => {
                let end = self.buffer.position(self.buffer.text.len_chars());

                self.select(TextPosition { line: 0, column: 0 }, end)
            }
            Command::Type(text) => {
                let changed = self.for_each_caret(|editor, _| match editor.type_paired(&text) {
                    Some(changed) => {
                        paired = true;

                        changed
                    }
                    None => editor.edit(editor.selected(), &text, true),
                });
                if typing && !paired {
                    self.merge_with_previous(first);
                }

                changed
            }
            Command::Insert(text) => {
                let parts = self.split_for_carets(&text);
                self.for_each_caret(|editor, at| {
                    let text = parts.as_ref().map_or(&text[..], |parts| parts[at]);
                    let range = editor.selected();

                    editor.edit(
                        range.clone(),
                        &editor.normalize_line_breaks(text, range),
                        false,
                    )
                })
            }
            Command::Replace(edits) => self.replace(edits),
            Command::ReplaceElsewhere(edits) => self.replace_elsewhere(edits),
            Command::NewLine => self.for_each_caret(|editor, _| editor.new_line()),
            Command::Indent => self.for_each_caret(|editor, _| {
                let (_, step) =
                    editor.indent(editor.caret_position.line, editor.caret_position.column);

                editor.edit(editor.selected(), step, false)
            }),
            Command::Duplicate => self.for_each_caret(|editor, _| editor.duplicate()),
            Command::CutLine => {
                self.one_per_line();
                self.for_each_caret(|editor, _| editor.cut_line())
            }
            Command::InsertLine(text) => {
                self.one_per_line();
                let parts = self.split_for_carets(&text);
                let line_break = self.buffer.line_break;
                self.for_each_caret(|editor, at| match &parts {
                    Some(parts) => editor.insert_line(&format!("{}{line_break}", parts[at])),
                    None => editor.insert_line(&text),
                })
            }
            Command::Delete(motion) => self.for_each_caret(|editor, _| editor.delete(motion)),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::ToggleCaret(at) => self.toggle_caret(self.clamp_position(at)),
            Command::AddCaretLine(step) => self.caret_line(step),
            Command::SelectNext => self.select_next(),
            Command::DropLast => self.drop_last(),
            Command::SelectEvery => self.select_every(),
            Command::SingleCaret => self.keep_main_caret(),
            Command::SetCarets(ranges) => self.place_carets(ranges),
        };
        let changed = changed || self.other_carets.len() != many;
        // После парного символа набор начинается заново: он правил не в конце прошлой правки.
        self.typing = typed && changed && !paired;
        self.trim_history();
        if self.state() != state {
            // Правка двигает свёрнутое ниже себя и разворачивает то, что задела; шаг отмены может
            // править где угодно, поэтому разворачивает всё.
            let (low, high) = (touched.0.min(self.span().0), touched.1);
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
        // Курсоры и выделения не остаются под свёрнутым: оно разворачивается.
        let ends: Vec<usize> = (self.carets())
            .flat_map(|caret| [caret.position.line, caret.anchor.line])
            .collect();
        self.folds.retain(|fold| {
            !ends
                .iter()
                .any(|&line| fold.head < line && line <= fold.last)
        });
        self.rewrap();
        if !keeps_goal {
            self.refresh_goal_columns();
        }
        // После удаления строк область просмотра не остаётся за концом файла.
        self.top = self.top.min((self.rows() - 1) as f64);

        changed
    }

    /// Кодировка записи - `encoding`; `false` - она та же или файл не текст.
    fn set_encoding(&mut self, encoding: FileEncoding) -> bool {
        self.buffer.supported && std::mem::replace(&mut self.buffer.encoding, encoding) != encoding
    }

    /// Каждый курсор стремится к своей ячейке в ряду на экране.
    fn refresh_goal_columns(&mut self) {
        self.goal_column = self.row_column(self.caret_position);
        let goals: Vec<usize> = (self.other_carets.iter())
            .map(|caret| self.row_column(caret.position))
            .collect();
        for (caret, goal) in self.other_carets.iter_mut().zip(goals) {
            caret.goal = goal;
        }
    }

    /// Курсор без выделения на символ с номером `index`.
    fn collapse_to(&mut self, index: usize) {
        let position = self.buffer.position(index);
        (self.caret_position, self.anchor, self.goal_column) =
            (position, position, position.column);
    }

    /// Номера символов выделения; без выделения - пустой промежуток на курсоре.
    fn selected(&self) -> Range<usize> {
        let (start, end) = self
            .selection()
            .unwrap_or((self.caret_position, self.caret_position));

        self.buffer.index(start)..self.buffer.index(end)
    }

    fn clamp(&self, position: TextPosition) -> TextPosition {
        let line = position.line.min(self.buffer.line_count() - 1);

        TextPosition {
            line,
            column: position.column.min(self.len(line)),
        }
    }

    fn len(&self, line: usize) -> usize {
        self.buffer.content(line).len_chars()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::tests::buffer;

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

        assert!(editor.apply(Command::ScrollSideways(2.5)));
        assert_eq!(editor.left(), 2.5);
        assert!(editor.apply(Command::ScrollSideways(-9.0)));
        assert_eq!(editor.left(), 0.0);
        assert!(!editor.apply(Command::ScrollSideways(-1.0)));
        assert!(!editor.apply(Command::ScrollSideways(f64::NAN)));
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

    pub(super) fn text(editor: &Editor) -> String {
        editor.buffer.text.to_string()
    }

    pub(super) fn place(editor: &mut Editor, line: usize, column: usize, select: bool) {
        let caret_position = TextPosition { line, column };
        editor.apply(Command::SetCaret {
            caret_position,
            select,
        });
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
    fn reload_takes_the_new_text_and_keeps_the_place() {
        let mut editor = Editor::new(buffer("reload", "раз\nдва\nтри\nчетыре"));
        editor.apply(Command::Scroll(3.0));
        place(&mut editor, 3, 5, false);
        editor.apply(Command::Type("!".into()));
        editor.apply(Command::Reload(buffer("reload", "раз\nдва")));

        assert_eq!(text(&editor), "раз\nдва");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 3 });
        assert_eq!(editor.top(), 1.0);
        assert!(!editor.is_dirty() && !editor.apply(Command::Undo));
        editor.apply(Command::SetPath("/x/y.rs".into()));
        assert_eq!(editor.buffer().path(), std::path::Path::new("/x/y.rs"));
    }

    #[test]
    fn revision_after_reload_is_newer_than_the_edited_text() {
        let read = buffer("newer-read", "раз");
        let mut editor = Editor::new(buffer("newer", "два"));
        editor.apply(Command::Type("!".into()));
        let edited = editor.buffer().revision();
        assert!(read.revision() < edited);
        editor.apply(Command::Reload(read));

        assert!(editor.buffer().revision() > edited);
        assert!(editor.buffer().changes_since(edited).is_none());
    }

    #[test]
    fn new_encoding_is_a_new_revision_with_an_empty_change() {
        let mut editor = Editor::new(buffer("encode-revision", "раз"));
        let before = editor.buffer().revision();
        let cp1251 = crate::encoding::FileEncoding::named("windows-1251").unwrap();
        assert!(editor.apply(Command::Encode(cp1251)));

        assert!(editor.buffer().revision() > before);
        let changes: Vec<_> = editor.buffer().changes_since(before).unwrap().collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].start, changes[0].new_end),
            (changes[0].old_end, changes[0].old_end)
        );
        assert!(!editor.apply(Command::Encode(cp1251)));
        assert_eq!(text(&editor), "раз");
    }

    pub(super) fn moved(editor: &mut Editor, motion: Motion) -> (usize, usize) {
        editor.apply(Command::Move {
            motion,
            select: false,
        });

        (editor.caret_position().line, editor.caret_position().column)
    }
}
