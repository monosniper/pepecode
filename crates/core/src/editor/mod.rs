//! Состояние редактора - курсоры, выделение, область просмотра, свёрнутые и перенесённые строки - и
//! команды, которые его меняют.

use std::{
    cell::Cell,
    ops::Range,
    path::PathBuf,
    sync::{Arc, atomic::AtomicU64},
};

use ropey::Rope;

use crate::{
    buffer::{Buffer, Snapshot, TextChange, TextPosition},
    encoding::FileEncoding,
    indentation::Indentation,
};

mod carets;
mod folds;
mod gaps;
mod history;
mod inlays;
mod lines;
mod motion;
mod typing;
mod wrap;

use carets::Caret;
pub use carets::CaretRange;
pub use gaps::Gap;
use history::Edit;
pub use history::EditHistory;
pub use inlays::{INLAY_SIZE, Inlay};
pub use lines::CommentMarks;
pub use wrap::{WrapWork, WrappedLines};

/// Число правок во всех редакторах. Номер состояния текста поэтому не повторяется у файла, который
/// закрыли и открыли заново, и запись, начатая прежним редактором, не помечает новый сохранённым.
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
    /// Файл изменился вне редактора: текст заменяется заново прочитанным с диска. История правок
    /// сбрасывается, а курсор и область просмотра остаются на местах, если новый текст не короче.
    Reload(Buffer),
    /// Заменяет весь текст спасённым вместе с его историей правок и ставит курсор в начало.
    /// Записанным считается то же, что до команды.
    Restore {
        text: String,
        history: EditHistory,
    },
    /// Сворачивает строки после `head` по `last` включительно, а если в строке `head` уже что-то
    /// свёрнуто, разворачивает.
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
    /// Меняет кодировку, в которой текст пишется на диск: пока он не записан, в файле есть
    /// несохранённые правки.
    Encode(FileEncoding),
    /// Как `Encode`, но номер текста остаётся прежним.
    RelabelEncoding(FileEncoding),
    /// Сдвигает область просмотра на число строк, возможно дробное: положительное - вниз.
    Scroll(f64),
    /// Сдвигает область просмотра по горизонтали на число ширин символа: положительное - вправо.
    /// При переносе строк не действует.
    ScrollSideways(f64),
    /// Переносит строки по ширине области в ячейках; ноль выключает перенос. Верх области просмотра
    /// остаётся на том же месте текста.
    Wrap(usize),
    /// Как `Wrap`, но при смене ширины большой текст переносится только у области просмотра в `rows`
    /// рядов. Остальное считает `Editor::pending_wrap`.
    WrapVisible {
        width: usize,
        rows: usize,
    },
    /// Ставит посчитанный `WrapWork` перенос всех строк. Если текст с тех пор сменился, не
    /// действует.
    FinishWrap(WrappedLines),
    /// Задаёт отступ файла: шаг для новых отступов и ширину таба. Верх области просмотра остаётся
    /// на том же месте текста.
    SetIndentation(Indentation),
    /// Заменяет подсказки в тексте.
    Inlays(Vec<Inlay>),
    /// Заменяет пустые ряды между строками.
    Gaps(Vec<Gap>),
    /// Показывать слева и номера прежнего текста из стольких строк; `None` - не показывать.
    OldNumbers(Option<usize>),
    /// Двигает каждый курсор. При `select` выделение тянется за ним, иначе снимается. В строке
    /// справа налево движения влево и вправо меняются местами: курсор идёт туда, куда стрелка.
    Move {
        motion: Motion,
        select: bool,
    },
    /// Оставляет один курсор и ставит его в заданное место. Строка и колонка за пределами файла
    /// прижимаются к его границам.
    SetCaret {
        caret_position: TextPosition,
        select: bool,
    },
    /// Оставляет один курсор и выделяет слово, символы или пробелы, к которым относится символ
    /// справа от заданного места (в конце строки - слева).
    SelectWord(TextPosition),
    SelectAll,
    /// Вставляет набранный текст вместо выделения; набранное подряд отменяется одним шагом.
    /// Переводов строки в нём нет: они идут через `NewLine` и `Insert`.
    ///
    /// Эта и следующие команды правки, кроме `Replace` и `ReplaceElsewhere`, применяются к каждому
    /// курсору одним шагом отмены.
    Type(String),
    /// Вставляет текст вместо выделения, с переводами строк файла; отменяется отдельным шагом. Если
    /// строк в тексте столько же, сколько курсоров, каждому достаётся своя.
    Insert(String),
    /// Заменяет тексты между парами мест, с переводами строк файла, одним шагом отмены. Места не
    /// пересекаются и идут с конца текста к началу, чтобы правка не сдвигала следующие. Остаётся
    /// один курсор - в конце последней правки.
    Replace(Vec<(TextPosition, TextPosition, String)>),
    /// Правит как `Replace`, но в стороне от курсора, например добавляет импорт по исправлению
    /// сервера. Курсор и выделение остаются на своём тексте и сдвигаются вместе с ним.
    ReplaceElsewhere(Vec<(TextPosition, TextPosition, String)>),
    /// Вставляет вместо выделения перевод строки с отступом текущей строки.
    NewLine,
    /// Вставляет вместо выделения шаг отступа файла. Если хоть одно выделение идёт через несколько
    /// строк, сдвигает непустые строки всех курсоров и выделений вправо на шаг отступа; курсоры и
    /// выделения едут со своими строками.
    Indent,
    /// Сдвигает строки курсоров и выделений влево на шаг отступа файла; строка с меньшим отступом
    /// теряет его целиком. Курсоры и выделения едут со своими строками.
    Unindent,
    /// Удаляет выделение, а без него - текст от курсора до места, куда ведёт движение.
    Delete(Motion),
    /// Вставляет ниже копию строки курсора или строк выделения; курсор и выделение переходят на
    /// копию.
    Duplicate,
    /// Ставит знак комментария после отступа каждой непустой строки курсоров и выделений, а если
    /// закомментированы все - снимает его.
    ToggleComment(CommentMarks),
    /// Меняет местами строки каждого курсора и выделения с соседней строкой: ниже при `down`, иначе
    /// выше. Курсоры, выделения и свёртки едут со своими строками, свёрнутое переносится и
    /// обходится целиком. Строки у края текста остаются на месте.
    MoveLines {
        down: bool,
    },
    /// Удаляет строку курсора с переводом строки (последнюю - с переводом перед ней). Курсор встаёт
    /// в ту же колонку строки, которая оказалась на её месте. Удаляемый текст отдаёт `line_text`.
    CutLine,
    /// Вставляет строку, вырезанную `CutLine`, над строкой курсора; курсор остаётся у своего
    /// текста. Если строк в тексте столько же, сколько курсоров, каждому достаётся своя.
    InsertLine(String),
    /// Убирает курсор в этом месте, если он там есть и не единственный, иначе добавляет там новый
    /// главный.
    ToggleCaret(TextPosition),
    /// Добавляет главный курсор на строку выше (-1) или ниже (1) прежнего.
    AddCaretLine(isize),
    /// Без выделения у главного курсора выделяет слово под ним, иначе добавляет курсор на следующее
    /// вхождение выделенного.
    SelectNext,
    /// Убирает главный курсор: главным становится добавленный перед ним.
    DropLast,
    /// Ставит курсоры на все вхождения выделенного у главного курсора, а без выделения - слова под
    /// ним.
    SelectEvery,
    /// Оставляет один главный курсор.
    SingleCaret,
    /// Ставит курсоры, главный - последний.
    SetCarets(Vec<CaretRange>),
    Undo,
    Redo,
    /// На диск записано это состояние текста: оно снято вместе со снимком.
    Saved(u64),
}

impl Command {
    /// Делает ли команда новую правку текста. Отмена и возврат ею не считаются.
    pub fn edits_text(&self) -> bool {
        matches!(
            self,
            Command::Type(_)
                | Command::Insert(_)
                | Command::Replace(_)
                | Command::ReplaceElsewhere(_)
                | Command::NewLine
                | Command::Indent
                | Command::Unindent
                | Command::Delete(_)
                | Command::Duplicate
                | Command::ToggleComment(_)
                | Command::MoveLines { .. }
                | Command::CutLine
                | Command::InsertLine(_)
        )
    }

    /// Может ли команда изменить текст: новой правкой, отменой или возвратом.
    pub fn changes_text(&self) -> bool {
        self.edits_text() || matches!(self, Command::Undo | Command::Redo)
    }
}

/// Свёртка: видимая строка, последняя скрытая под ней и сколько рядов экрана занимает видимая (у
/// обычной свёртки - один).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub head: usize,
    pub last: usize,
    pub rows: usize,
}

impl Fold {
    /// Сдвигает свёртку на `offset` строк: положительное - вниз.
    fn shift(&mut self, offset: isize) {
        self.head = self.head.saturating_add_signed(offset);
        self.last = self.last.saturating_add_signed(offset);
    }
}

/// Где теперь свёртка строк после `head` по `last`, если текст правили: `changes` - правки по
/// порядку. `None` - правка задела её саму.
pub fn shifted_fold<'a>(
    (mut head, mut last): (usize, usize),
    changes: impl IntoIterator<Item = &'a TextChange>,
) -> Option<(usize, usize)> {
    for change in changes {
        let (start, old_end) = (change.start, change.old_end);
        // Вставка в начале строки отодвигает её, а правка, которая кончается на первой строке
        // свёртки, присоединяет её к строке выше.
        let is_above = old_end.line < head
            || (old_end.line == head && (start.line < head || old_end.chars == 0));
        if is_above {
            let shifted = |line: usize| line - old_end.line + change.new_end.line;
            (head, last) = (shifted(head), shifted(last));
        } else if last >= start.line {
            return None;
        }
    }

    Some((head, last))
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
    undo: Vec<Arc<Edit>>,
    redo: Vec<Arc<Edit>>,
    /// Объём текста в правках `undo` и `redo`, байт.
    history_size: usize,
    /// Состояние под самой старой правкой `undo`: исходное или то, что было после последней
    /// выброшенной.
    oldest_state: u64,
    /// Состояние, записанное на диск.
    saved_state: u64,
    /// Текст на диске. `None` - неизвестен: тогда несохранённым считается любое состояние, кроме
    /// `saved_state`.
    disk_text: Option<Rope>,
    /// Кодировка файла на диске.
    disk_encoding: FileEncoding,
    /// Последний снимок для записи: состояние, текст и кодировка. Когда запись закончится, они
    /// станут `disk_text` и `disk_encoding`.
    last_snapshot: Option<(u64, Rope, FileEncoding)>,
    /// Состояние и отличается ли его текст от `disk_text`.
    dirty_cache: Cell<Option<(u64, bool)>>,
    /// Последняя команда набирала текст: следующий набранный символ продолжит ту же правку.
    is_typing: bool,
    /// Свёртки по порядку, без пересечений.
    folds: Vec<Fold>,
    gaps: gaps::Gaps,
    /// Сколько строк в прежнем тексте, чьи номера стоят слева.
    old_line_count: Option<usize>,
    wraps: wrap::LineWraps,
    indentation: Indentation,
    /// Подсказки в тексте по порядку мест.
    inlays: Vec<Inlay>,
}

/// Печатает файл, номер текста, курсоры и место области просмотра; сам текст не печатается.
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
            saved_state: 0,
            disk_text: Some(buffer.text.clone()),
            disk_encoding: buffer.encoding,
            last_snapshot: None,
            dirty_cache: Cell::new(None),
            is_typing: false,
            folds: Vec::new(),
            gaps: gaps::Gaps::default(),
            old_line_count: None,
            wraps: wrap::LineWraps::default(),
            indentation: Indentation::default(),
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
        (self.undo, self.redo, self.saved_state, self.is_typing) =
            (Vec::new(), Vec::new(), 0, false);
        (self.history_size, self.oldest_state) = (0, 0);
        (self.disk_text, self.last_snapshot) = (Some(self.buffer.text.clone()), None);
        self.disk_encoding = self.buffer.encoding;
        self.dirty_cache.set(None);
        let position = self.clamp(self.caret_position);
        (self.caret_position, self.anchor) = (position, position);
        self.other_carets.clear();
        self.folds.clear();
    }

    pub fn indentation(&self) -> Indentation {
        self.indentation
    }

    /// Верх области просмотра в рядах экрана, возможно дробный.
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

    /// Выделенное курсорами по порядку в тексте, соединённое переводами строк; `None` - выделения
    /// нет.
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
        let line_with_break = |line: usize| {
            let content = self.buffer.line(line, 0..self.len(line));

            format!("{content}{}", self.buffer.line_break)
        };

        lines.into_iter().map(line_with_break).collect()
    }

    /// Снимок текста для записи. Набор на нём завершается: следующая буква начнёт новую правку,
    /// поэтому состояние снимка останется в стопке отмены и ответ записи его узнает.
    pub fn take_snapshot(&mut self) -> Snapshot {
        self.is_typing = false;
        let encoding = self.buffer.encoding;
        self.last_snapshot = Some((self.state(), self.buffer.text.clone(), encoding));

        self.buffer.snapshot()
    }

    /// Исполняет команду. Возвращает, изменилось ли что-либо из видимого: текст, курсор, выделение,
    /// область просмотра, признак несохранённых правок.
    pub fn apply(&mut self, command: Command) -> bool {
        // Неподдерживаемый файл не правится: его пустой текст не должен попасть на диск. Одной
        // проверки в `edit` мало: парные скобки и вырезание строки двигают курсор и без неё.
        if command.edits_text() && !self.buffer.is_supported {
            return false;
        }
        let is_typed_text = matches!(command, Command::Type(_));
        // Движение по рядам, новый курсор на соседней строке, вырезание и вставка строки целиком
        // сохраняют колонку, к которой стремится курсор.
        let keeps_goal_column = matches!(
            command,
            Command::Move {
                motion: Motion::Lines(_),
                ..
            } | Command::AddCaretLine(_)
                | Command::CutLine
                | Command::InsertLine(_)
                | Command::ReplaceElsewhere(_)
        );
        let mut is_paired = false;
        // Символ, за который держится верх экрана, и на сколько рядов верх ниже него.
        let mut kept_top = None;
        // Отмена, возврат и замены могут править где угодно.
        let edits_anywhere = matches!(
            command,
            Command::Undo | Command::Redo | Command::Replace(_) | Command::ReplaceElsewhere(_)
        );
        // Перенос строк сам ведёт за ними свёртки.
        let shifts_folds = !matches!(command, Command::MoveLines { .. });
        let (old_line_count, old_state) = (self.buffer.line_count(), self.state());
        let old_caret_count = self.other_carets.len();
        let (old_revision, old_blocks) = (self.buffer.revision(), self.caret_blocks());
        let (undo_len_before, was_typing) = (self.undo.len(), self.is_typing);
        // Поставить курсор, выделить слово или весь текст и заменить можно только с одним курсором.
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
        let is_changed = match command {
            // Эти команды меняют вид и отметки, а не текст и курсор: набор они не прерывают и общий
            // конец функции им не нужен.
            Command::Scroll(row_count) => return self.scroll(row_count),
            Command::ScrollSideways(columns) => return self.scroll_sideways(columns),
            Command::Wrap(width) => {
                let is_changed = self.wrap(width);
                self.refresh_goal_columns();

                return is_changed;
            }
            Command::WrapVisible { width, rows } => {
                let is_changed = self.wrap_visible(width, rows);
                self.refresh_goal_columns();

                return is_changed;
            }
            Command::FinishWrap(wrapped_lines) => {
                return self.move_goal_columns(|editor| editor.finish_wrap(wrapped_lines));
            }
            Command::SetIndentation(indentation) => {
                let is_changed = self.set_indentation(indentation);
                self.refresh_goal_columns();

                return is_changed;
            }
            Command::Reload(buffer) => {
                let (top_position, row_part) = self.top_position();
                self.reload(buffer);
                self.shift_gaps(old_revision);
                self.rewrap();
                // Свёртки, промежутки и переносы стали другими: верх остаётся на той же строке, а не
                // на том же ряду.
                let top = self.row_at(self.clamp(top_position)) as f64 + row_part;
                self.top = top.min((self.rows() - 1) as f64);
                self.refresh_goal_columns();

                return true;
            }
            Command::Restore { text, history } => {
                self.restore(&text, history);
                self.folds.clear();
                self.shift_gaps(old_revision);
                self.rewrap();
                self.refresh_goal_columns();

                return true;
            }
            Command::Inlays(inlays) => return self.set_inlays(inlays),
            Command::Gaps(gaps) => return self.set_gaps(gaps),
            Command::OldNumbers(lines) => {
                return std::mem::replace(&mut self.old_line_count, lines) != lines;
            }
            Command::SetPath(path) => {
                let has_changed = self.buffer.path != path;
                self.buffer.path = path;

                return has_changed;
            }
            Command::RelabelEncoding(encoding) => return self.set_encoding(encoding),
            Command::Encode(encoding) => {
                if !self.set_encoding(encoding) {
                    return false;
                }
                // Пустая правка даёт тексту новый номер, и те, кто держит его копии, видят, что
                // изменений нет.
                self.buffer.replace(0..0, "");
                self.shift_gaps(old_revision);
                self.rewrap();

                return true;
            }
            // Файл могли закрыть и открыть заново, пока он писался: состояние прежнего редактора
            // не помечает этот ни сохранённым, ни изменённым.
            Command::Saved(state) if !self.has_state(state) => return false,
            Command::Saved(state) => return self.mark_saved(state),
            // Остальные команды меняют курсор или текст и проходят общий конец функции.
            // Свёртка выше экрана не сдвигает то, что на нём видно.
            Command::Fold(head, last) => self.keep_top(|editor| editor.fold(head, last)),
            Command::FoldTall { head, last, rows } => {
                self.keep_top(|editor| editor.fold_tall(head, last, rows))
            }
            Command::Move { motion, select } => {
                let keeps_goal = matches!(motion, Motion::Lines(_));

                self.for_each_caret(|editor, _| {
                    let motion = editor.arrow_motion(motion);

                    editor.place_caret(editor.motion_target(motion, select), select, keeps_goal)
                })
            }
            Command::SetCaret {
                caret_position,
                select,
            } => self.place_caret(self.clamp_position(caret_position), select, false),
            Command::SelectWord(position) => self.select_word(position),
            Command::SelectAll => {
                let end = self.buffer.position(self.buffer.text.len_chars());

                self.select(TextPosition { line: 0, column: 0 }, end)
            }
            Command::Type(text) => {
                let is_changed = self.for_each_caret(|editor, _| match editor.type_paired(&text) {
                    Some(is_changed) => {
                        is_paired = true;

                        is_changed
                    }
                    None => editor.edit(editor.selected(), &text, true),
                });
                if was_typing && !is_paired {
                    self.merge_with_previous(undo_len_before);
                }

                is_changed
            }
            Command::Insert(text) => {
                let parts = self.split_for_carets(&text);
                self.for_each_caret(|editor, caret_index| {
                    let text = parts.as_ref().map_or(&text[..], |parts| parts[caret_index]);
                    let range = editor.selected();

                    editor.edit(
                        range.clone(),
                        &editor.normalize_line_breaks(text, range),
                        false,
                    )
                })
            }
            Command::Replace(edits) => self.replace(edits),
            Command::ReplaceElsewhere(edits) => {
                kept_top = self.replace_elsewhere(edits);

                kept_top.is_some()
            }
            Command::NewLine => self.for_each_caret(|editor, _| editor.new_line()),
            Command::Indent if self.selects_several_lines() => self.indent_lines(),
            Command::Indent => self.for_each_caret(|editor, _| {
                editor.edit(editor.selected(), editor.indentation.unit(), false)
            }),
            Command::Unindent => self.unindent(),
            Command::Duplicate => {
                self.keep_one_caret_per_block();
                self.for_each_caret(|editor, _| editor.duplicate())
            }
            Command::MoveLines { down } => self.move_lines(down),
            Command::ToggleComment(marks) => self.toggle_comment(marks),
            Command::CutLine => {
                self.keep_one_caret_per_line();
                self.for_each_caret(|editor, _| editor.cut_line())
            }
            Command::InsertLine(text) => {
                self.keep_one_caret_per_line();
                let parts = self.split_for_carets(&text);
                let line_break = self.buffer.line_break;
                self.for_each_caret(|editor, caret_index| match &parts {
                    Some(parts) => {
                        editor.insert_line(&format!("{}{line_break}", parts[caret_index]))
                    }
                    None => editor.insert_line(&text),
                })
            }
            Command::Delete(motion) => self.for_each_caret(|editor, _| editor.delete(motion)),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::ToggleCaret(position) => self.toggle_caret(self.clamp_position(position)),
            Command::AddCaretLine(step) => self.add_caret_line(step),
            Command::SelectNext => self.select_next(),
            Command::DropLast => self.drop_main_caret(),
            Command::SelectEvery => self.select_every(),
            Command::SingleCaret => self.keep_main_caret(),
            Command::SetCarets(ranges) => self.place_carets(ranges),
        };
        let is_changed = is_changed || self.other_carets.len() != old_caret_count;
        // Парный символ правит не в конце прошлой правки, поэтому набор после него начинается
        // заново.
        self.is_typing = is_typed_text && is_changed && !is_paired;
        self.trim_history();
        if self.state() != old_state && shifts_folds {
            // Где были курсоры до команды из `edits_anywhere`, о её правках не говорит.
            let caret_blocks = (!edits_anywhere).then_some(&*old_blocks);
            self.shift_folds(caret_blocks, old_revision, old_line_count);
        }
        // Курсор или край выделения не может остаться на скрытой строке: свёртка над ним
        // разворачивается.
        let mut caret_lines: Vec<usize> = (self.carets())
            .flat_map(|caret| [caret.position.line, caret.anchor.line])
            .collect();
        caret_lines.sort_unstable();
        self.folds.retain(|fold| {
            let next = caret_lines.partition_point(|&line| line <= fold.head);

            caret_lines.get(next).is_none_or(|&line| line > fold.last)
        });
        self.shift_gaps(old_revision);
        self.rewrap();
        if let Some((index, rows_below)) = kept_top {
            self.top = (self.row_at(self.buffer.position(index)) as f64 + rows_below).max(0.0);
        }
        if !keeps_goal_column {
            self.refresh_goal_columns();
        }
        // После удаления строк область просмотра не остаётся за концом файла.
        self.top = self.top.min((self.rows() - 1) as f64);

        is_changed
    }

    /// Меняет кодировку записи. Возвращает `false`, если она уже такая или файл не текст.
    fn set_encoding(&mut self, encoding: FileEncoding) -> bool {
        self.buffer.is_supported
            && std::mem::replace(&mut self.buffer.encoding, encoding) != encoding
    }

    /// Делает целью каждого курсора ячейку ряда экрана, в которой он стоит.
    fn refresh_goal_columns(&mut self) {
        let others = self.other_carets.iter().map(|caret| caret.position);
        let positions: Vec<TextPosition> = others.chain([self.caret_position]).collect();
        let mut goal_columns = self.row_columns(&positions).into_iter();
        for (caret, goal_column) in self.other_carets.iter_mut().zip(&mut goal_columns) {
            caret.goal_column = goal_column;
        }
        self.goal_column = goal_columns.next().unwrap_or(0);
    }

    /// Меняет ряды, не трогая текста. У курсора, который от этого оказался в другой ячейке своего
    /// ряда, цель теперь она, а у остальных - прежняя. Возвращает ответ `change`.
    fn move_goal_columns<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> R {
        let positions: Vec<TextPosition> = self.carets().map(|caret| caret.position).collect();
        let old_columns = self.row_columns(&positions);
        let result = change(self);
        let columns = self.row_columns(&positions);
        let goal_columns = (self.other_carets.iter_mut())
            .map(|caret| &mut caret.goal_column)
            .chain([&mut self.goal_column]);
        for (goal_column, (old, new)) in goal_columns.zip(old_columns.into_iter().zip(columns)) {
            if old != new {
                *goal_column = new;
            }
        }

        result
    }

    /// Снимает выделение и ставит курсор на символ с номером `index`.
    fn collapse_to(&mut self, index: usize) {
        let position = self.buffer.position(index);
        (self.caret_position, self.anchor, self.goal_column) =
            (position, position, position.column);
    }

    /// Номера символов выделения; без выделения - пустой диапазон на курсоре.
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
        self.buffer.line_len(line)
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
        let reloaded = buffer("newer-read", "раз");
        let mut editor = Editor::new(buffer("newer", "два"));
        editor.apply(Command::Type("!".into()));
        let edited_revision = editor.buffer().revision();
        assert!(reloaded.revision() < edited_revision);
        editor.apply(Command::Reload(reloaded));

        assert!(editor.buffer().revision() > edited_revision);
        assert!(editor.buffer().changes_since(edited_revision).is_none());
    }

    #[test]
    fn new_encoding_is_a_new_revision_with_an_empty_change() {
        let mut editor = Editor::new(buffer("encode-revision", "раз"));
        let old_revision = editor.buffer().revision();
        let cp1251 = crate::encoding::FileEncoding::named("windows-1251").unwrap();
        assert!(editor.apply(Command::Encode(cp1251)));

        assert!(editor.buffer().revision() > old_revision);
        let changes: Vec<_> = editor
            .buffer()
            .changes_since(old_revision)
            .unwrap()
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].start, changes[0].new_end),
            (changes[0].old_end, changes[0].old_end)
        );
        assert!(!editor.apply(Command::Encode(cp1251)));
        assert_eq!(text(&editor), "раз");
    }

    pub(super) fn move_caret(editor: &mut Editor, motion: Motion) -> (usize, usize) {
        editor.apply(Command::Move {
            motion,
            select: false,
        });

        (editor.caret_position().line, editor.caret_position().column)
    }
}
