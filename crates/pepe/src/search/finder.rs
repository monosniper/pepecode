//! Поиск в файле (C15): строка поиска у `Prompt` по вопросу, вхождения набранного своим потоком
//! в копии показанного текста, шаг по ним, замена и курсоры на всё найденное правкой `Texts`;
//! искомое с переключателями, файлы проекта и номер их ранжирования; вход компонента `Search`.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Command, Cursor, Query, Snapshot};

use crate::app::ask::{Pending, Ticket};
use crate::app::{Answer, Cx, Fx};
use crate::chrome::busy::msg::{BackgroundWork, BusyMsg};
use crate::chrome::notice::msg::NoticeMsg;
use crate::editor::texts::msg::{Aim, Caret, Doc, How, On, ScrollAfter, TextsMsg};
use crate::infra::work_queue::Latest;
use crate::search::Search;
use crate::search::msg::{SearchKind, SearchMsg};
use crate::search::prompt::Prompt;
use crate::search::prompt::msg::{PromptAnswer, PromptKind, PromptMsg, RowTarget};
use crate::text::Phrase;

mod input;

/// Поток поиска в файле в трассе.
const FIND_THREAD: &str = "поиск в файле";

/// Поиск в показанном файле: строка у `Prompt`, найденное, своя замена, копии текстов.
#[derive(Debug, Default)]
pub(super) struct Find {
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    found: Arc<Vec<(usize, usize, usize)>>,
    /// Номер текста, в котором найдены вхождения `found`.
    found_in: u64,
    /// Ответ на последний поиск выделяет ближайшее вхождение (`Some(true)`) или оставляет
    /// выделение.
    select: Option<bool>,
    /// Номер последнего поиска: ответы на прежние отбрасываются, поток бросает устаревший.
    searched: Latest,
    /// Вопросы строк у `Prompt`: строка поиска в файле.
    asked: Pending<SearchKind>,
    /// Искомое и замена (`None` - поле замены закрыто) последнего набора строки.
    typed: (String, Option<String>),
    /// Уход в историю записан первым переходом строки.
    traced: bool,
    /// Своя замена ждёт `Edited`: номер текста до неё; у замены всех - число замен.
    replacing: Option<(u64, Option<usize>)>,
    /// Подпись поиска стоит у `Busy`: идёт последний поиск.
    searching: bool,
    /// Копии открытых текстов.
    docs: HashMap<PathBuf, Held>,
    /// Показанный путь (`Shown`) и курсор показанного (`Caret`).
    shown: Option<PathBuf>,
    caret: Option<Caret>,
    /// Текст, в котором ищет открытая строка.
    path: Option<PathBuf>,
}

/// Копия открытого текста: номер, снимок, текст ли, кодировка.
#[derive(Debug)]
struct Held {
    revision: u64,
    snapshot: Snapshot,
    supported: bool,
    encoding: pepe_core::Encoding,
}

/// Показанный текст по копии.
struct Shown {
    path: PathBuf,
    revision: u64,
    snapshot: Snapshot,
    supported: bool,
}

impl Search {
    /// Найденное в показанном файле: строка, начало и конец.
    pub(crate) fn found(&self) -> Arc<Vec<(usize, usize, usize)>> {
        Arc::clone(&self.find.found)
    }

    /// Поиск в файле `id` - последний.
    #[cfg(test)]
    pub(crate) fn searching(&self, id: u64) -> bool {
        self.find.searched.is_current(id)
    }

    /// Текст `path` по копии.
    fn text(&self, path: Option<&PathBuf>) -> Option<Shown> {
        let path = path?.clone();
        let held = self.find.docs.get(&path)?;

        Some(Shown {
            revision: held.revision,
            snapshot: held.snapshot.clone(),
            supported: held.supported,
            path,
        })
    }

    /// Текст, в котором ищет строка, по копии.
    fn shown_text(&self) -> Option<Shown> {
        self.text(self.find.path.as_ref())
    }

    /// Курсор текста, в котором ищет строка, по копии.
    fn shown_caret(&self) -> Option<&Caret> {
        let path = self.find.path.as_ref();

        (self.find.caret.as_ref()).filter(|caret| Some(&caret.path) == path)
    }

    /// Копия текста `doc`; прежний номер - в ответе.
    fn took(&mut self, doc: &Doc) -> Option<u64> {
        let held = Held {
            revision: doc.revision,
            snapshot: doc.snapshot.clone(),
            supported: doc.supported,
            encoding: doc.encoding,
        };

        (self.find.docs.insert(doc.path.clone(), held)).map(|held| held.revision)
    }

    /// Искомое `text` строки ввода с переключателями. Ошибка в выражении запоминается для
    /// показа, и искать нечего; пустую строку искать незачем.
    pub(crate) fn query(&mut self, text: Option<&str>) -> Option<Query> {
        let text = text?;
        self.bad = None;
        if text.is_empty() {
            return None;
        }
        Query::new(text, self.flags)
            .map_err(|bad| self.bad = Some(bad))
            .ok()
    }

    /// Ctrl+F, Ctrl+R: строка поиска в файле с выделенным в одну строку (без него - прежнее
    /// искомое открытой строки), поле замены - при `replace` или если было открыто; открытая
    /// строка закрывается и открывается заново. Поиск идёт сразу. Окошко поиска по проекту
    /// сначала закрывается: строка ищет в тексте, который покажется под ним (выделенное в нём
    /// не берётся); показан не текст - ничего.
    fn open(&mut self, kind: SearchKind, replace: bool, fx: &mut Fx<Self>) {
        if kind != SearchKind::Find {
            return;
        }
        let path = match &self.grep.peek {
            Some(peek) => peek.from.clone().or_else(|| self.find.shown.clone()),
            None => self.find.shown.clone(),
        };
        let Some(shown) = self.text(path.as_ref()).filter(|shown| shown.supported) else {
            return;
        };
        self.find.path = path;
        let selected = selected_line(self.shown_caret(), &shown.snapshot);
        let open = self.finding();
        let text =
            (selected.or_else(|| open.then(|| self.find.typed.0.clone()))).unwrap_or_default();
        let with = match (replace, open, &self.find.typed.1) {
            (_, true, Some(with)) => Some(with.clone()),
            (true, ..) => Some(String::new()),
            _ => None,
        };
        match self.prompt() {
            Some(ticket) => {
                self.find.asked.take(ticket);
                fx.to(PromptMsg::Close(ticket));
            }
            None => self.find.traced = false,
        }
        let (ticket, asker) = fx.ask::<Prompt>();
        fx.to(PromptMsg::Ask {
            kind: PromptKind::Find,
            text: text.clone(),
            select: None,
            replace: with.clone(),
            close_on_submit: false,
            asker,
        });
        self.find.asked.wait(ticket, SearchKind::Find);
        self.find.typed = (text, with);
        self.seek(true, fx);
    }

    /// Билет открытой строки поиска в файле.
    fn prompt(&self) -> Option<Ticket> {
        self.find.asked.find(|kind| *kind == SearchKind::Find)
    }

    /// Строка поиска в файле открыта.
    fn finding(&self) -> bool {
        self.prompt().is_some()
    }

    /// Ищет набранное в показанном тексте своим потоком; ответ `Found` выделит ближайшее
    /// вхождение (`select`) или оставит выделение. Искать нечего - найденное гаснет. Подпись
    /// поиска стоит, пока идёт последний поиск.
    fn seek(&mut self, select: bool, fx: &mut Fx<Self>) {
        let id = self.find.searched.next();
        let typed = self.find.typed.0.clone();
        let (Some(query), Some(shown)) = (self.query(Some(&typed)), self.shown_text()) else {
            self.clear_found(fx);
            fx.redraw();
            return;
        };
        self.find.select = Some(select);
        if !self.find.searching {
            self.find.searching = true;
            let by = fx.by();
            fx.to(BusyMsg::Begin {
                work: BackgroundWork::Searching,
                by,
            });
        }
        let (snapshot, revision) = (shown.snapshot, shown.revision);
        let searched = self.find.searched.clone();
        // Поток на каждую букву; поиск, сменённый следующей буквой, бросается.
        let job = move || {
            let wanted = || searched.is_current(id);
            let found = snapshot.find(&query, wanted).unwrap_or_default();
            SearchMsg::Found {
                id,
                revision,
                found,
            }
        };
        let lost = SearchMsg::Found {
            id,
            revision,
            found: Vec::new(),
        };
        fx.background(FIND_THREAD, job, lost);
    }

    /// Вхождения поиска `id` в тексте номер `revision`: ответ на устаревший поиск или после
    /// закрытия строки отбрасывается; иначе подпись поиска гаснет, поиск с выбором выделяет
    /// ближайшее вхождение.
    fn arrived(
        &mut self,
        (id, revision): (u64, u64),
        found: Vec<(usize, usize, usize)>,
        fx: &mut Fx<Self>,
    ) {
        if !self.finding() || !self.find.searched.is_current(id) {
            return;
        }
        self.idle(fx);
        (self.find.found, self.find.found_in) = (Arc::new(found), revision);
        if self.find.select == Some(true) {
            self.jump(0, fx);
        }
        fx.redraw();
    }

    /// Поиск не идёт: подпись поиска гаснет.
    fn idle(&mut self, fx: &mut Fx<Self>) {
        if std::mem::take(&mut self.find.searching) {
            let by = fx.by();
            fx.to(BusyMsg::End {
                work: BackgroundWork::Searching,
                by,
            });
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу. Первый переход строки пишет уход в историю.
    fn jump(&mut self, step: isize, fx: &mut Fx<Self>) {
        let Some(shown) = self.shown_text().filter(|_| !self.find.found.is_empty()) else {
            return;
        };
        let index = next(&self.find.found, self.at(), step);
        let (line, start, end) = self.find.found[index];
        let at = |column| Cursor { line, column };
        fx.to(TextsMsg::Select {
            path: shown.path,
            revision: shown.revision,
            from: at(start),
            to: Some(at(end)),
            center: false,
            record: !self.find.traced,
            row: None,
        });
        self.find.traced = true;
    }

    /// Место курсора показанного текста: начало выделения или курсор.
    fn at(&self) -> (usize, usize) {
        let at = (self.shown_caret()).map_or(Cursor { line: 0, column: 0 }, |caret| {
            caret.selection.map_or(caret.caret, |(start, _)| start)
        });

        (at.line, at.column)
    }

    /// Строка поиска в файле закрывается без ответа, найденное гаснет.
    fn close_find(&mut self, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.prompt() {
            self.find.asked.take(ticket);
            fx.to(PromptMsg::Close(ticket));
        }
        self.forget_find(fx);
    }

    /// Найденное и набранное строки поиска забываются, идущий поиск больше не ждут.
    fn forget_find(&mut self, fx: &mut Fx<Self>) {
        self.clear_found(fx);
        self.find.searched.next();
        (self.find.typed, self.find.replacing, self.find.path) = Default::default();
        fx.redraw();
    }

    /// Ответ строки поиска в файле: набранное - поиск заново, если искомое сменилось; Enter -
    /// к следующему (с Shift - к предыдущему); закрыта - найденное гаснет.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let Answer::Prompt(answer) = answer else {
            return;
        };
        match *answer {
            PromptAnswer::Typing { text, with, .. } => {
                if self.find.asked.get(ticket).is_none() {
                    return;
                }
                let changed = text != self.find.typed.0;
                self.find.typed = (text, with);
                if changed {
                    self.seek(true, fx);
                }
            }
            PromptAnswer::Typed { back, .. } => {
                if self.find.asked.get(ticket).is_some() {
                    self.jump(if back { -1 } else { 1 }, fx);
                }
            }
            PromptAnswer::Dismissed => {
                if self.find.asked.take(ticket).is_some() {
                    self.forget_find(fx);
                }
            }
        }
    }

    /// Найденное в файле гаснет, подпись поиска - тоже.
    fn clear_found(&mut self, fx: &mut Fx<Self>) {
        self.find.found = Arc::default();
        self.find.select = None;
        self.idle(fx);
    }

    /// Переключатель поиска `switch` меняет своё состояние.
    fn switch(&mut self, switch: crate::paint::SearchToggle) {
        let flags = &mut self.flags;
        let flag = match switch {
            crate::paint::SearchToggle::Case => &mut flags.case,
            crate::paint::SearchToggle::Word => &mut flags.word,
            crate::paint::SearchToggle::Regex => &mut flags.regex,
        };
        *flag = !*flag;
    }

    /// Прочитан список файлов проекта; `true` - он не тот, что был.
    pub(crate) fn set_files(&mut self, files: Vec<String>) -> bool {
        let changed = *self.files != files;
        self.files = Arc::new(files);

        changed
    }

    /// Новое ранжирование файлов проекта: его номер и файлы.
    pub(crate) fn next_rank(&mut self) -> (u64, Arc<Vec<String>>) {
        self.ranked += 1;

        (self.ranked, Arc::clone(&self.files))
    }

    /// Ранжирование `id` - последнее.
    pub(crate) fn rank_current(&self, id: u64) -> bool {
        id == self.ranked
    }
}

/// Выделенный курсором `caret` текст `snapshot`, если он в одну строку.
fn selected_line(caret: Option<&Caret>, snapshot: &Snapshot) -> Option<String> {
    let (start, end) = caret?.selection?;
    let line = snapshot.line(start.line);

    (start.line == end.line)
        .then(|| {
            line.chars()
                .skip(start.column)
                .take(end.column - start.column)
        })
        .map(Iterator::collect)
}

/// Номер вхождения для курсора в месте `at` (строка, столбец): ближайшее не раньше него
/// (`step` 0), следующее за ним (1) или предыдущее (-1), по кругу. `found` не пуст.
fn next(found: &[(usize, usize, usize)], at: (usize, usize), step: isize) -> usize {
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

/// Замена найденного в показанном тексте и курсоры на всё найденное.
impl Search {
    /// Номер вхождения, которое выделено в показанном тексте.
    fn selected_found(&self) -> Option<usize> {
        let (start, _) = self.shown_caret()?.selection?;

        (self.find.found)
            .binary_search_by_key(&(start.line, start.column), |&(line, column, _)| {
                (line, column)
            })
            .ok()
    }

    /// Найденное можно заменять: строка замены открыта, вхождения найдены в нынешнем тексте
    /// показанного. Искомое, замена и показанный.
    fn swap_with(&mut self) -> Option<(Query, String, Shown)> {
        let shown = self
            .shown_text()
            .filter(|shown| shown.revision == self.find.found_in)?;
        let (typed, with) = self.find.typed.clone();

        Some((self.query(Some(&typed))?, with?, shown))
    }

    /// Заменяет выделенное вхождение; после правки поиск заново выделит следующее. Без
    /// выделенного вхождения выделяет ближайшее.
    fn replace_one(&mut self, fx: &mut Fx<Self>) {
        let Some(at) = self.selected_found() else {
            return self.jump(0, fx);
        };
        let Some((query, with, shown)) = self.swap_with() else {
            return;
        };
        let (line, start, end) = self.find.found[at];
        let mut swaps = swaps_in_line(&shown.snapshot, (&query, &with), line);
        swaps.retain(|(from, to, _)| (from.column, to.column) == (start, end));
        self.replace(shown, swaps, None, fx);
    }

    /// Заменяет все вхождения в показанном файле одной правкой: одна запись отмены; итог - в
    /// строке статуса после правки.
    fn replace_all(&mut self, fx: &mut Fx<Self>) {
        let Some((query, with, shown)) = self.swap_with() else {
            return;
        };
        let mut lines: Vec<usize> = self.find.found.iter().map(|&(line, ..)| line).collect();
        lines.dedup();
        let mut swaps: Vec<_> = (lines.into_iter())
            .flat_map(|line| swaps_in_line(&shown.snapshot, (&query, &with), line))
            .collect();
        swaps.reverse();
        let count = swaps.len();
        self.replace(shown, swaps, Some(count), fx);
    }

    /// Замена `swaps` в показанном `shown`; ждёт своего `Edited` (`all` - сколько замен всех).
    fn replace(
        &mut self,
        shown: Shown,
        swaps: Vec<(Cursor, Cursor, String)>,
        all: Option<usize>,
        fx: &mut Fx<Self>,
    ) {
        self.find.replacing = Some((shown.revision, all));
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: shown.path,
                revision: shown.revision,
            },
            command: Command::Replace(swaps),
            scroll: ScrollAfter::Reveal,
        });
    }

    /// Показанный текст `path` правлен, прежний номер - `before`: своя замена прошла - поиск
    /// заново выделит следующее (у замены всех - итог в строке статуса), чужая правка - поиск
    /// заново без выбора.
    fn find_edited(&mut self, before: u64, changed: bool, fx: &mut Fx<Self>) {
        let ours =
            (self.find.replacing.take()).filter(|&(revision, _)| revision == before && changed);
        if !self.finding() {
            return;
        }
        if let Some((_, Some(count))) = ours {
            fx.to(NoticeMsg::Done(
                Phrase::Replaced { count, files: 1 }.to_string(),
            ));
        }
        self.seek(ours.is_some(), fx);
    }

    /// Alt+Enter: курсоры с выделением на все найденные, главный - на ближайшем от курсора;
    /// строка поиска закрывается.
    fn select_found(&mut self, fx: &mut Fx<Self>) {
        let Some(shown) = self.shown_text().filter(|_| !self.find.found.is_empty()) else {
            return;
        };
        let found = Arc::clone(&self.find.found);
        let main = next(&found, self.at(), 0);
        let spot = |&(line, start, end): &(usize, usize, usize)| {
            let at = |column| Cursor { line, column };
            (at(start), at(end))
        };
        let mut spots: Vec<_> = (found.iter().enumerate())
            .filter(|&(index, _)| index != main)
            .map(|(_, place)| spot(place))
            .collect();
        spots.push(spot(&found[main]));
        self.close_find(fx);
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: shown.path,
                revision: shown.revision,
            },
            command: Command::Carets(spots),
            scroll: ScrollAfter::Reveal,
        });
    }
}

/// Замены вхождений строки `line` текста `snapshot`: места и тексты.
fn swaps_in_line(
    snapshot: &Snapshot,
    (query, with): (&Query, &str),
    line: usize,
) -> Vec<(Cursor, Cursor, String)> {
    let at = |column| Cursor { line, column };

    (query.swaps(&snapshot.line(line), with).into_iter())
        .map(|(start, end, swap)| (at(start), at(end), swap))
        .collect()
}

/// Строка поиска файла по имени (C17); список файлов и ранжирование - старым путём (Т12в).
impl Search {
    /// Ctrl+Shift+N: строка поиска файла; без проекта - ничего, открытая - закрывается.
    fn open_file(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.find.asked.find(|kind| *kind == SearchKind::File) {
            self.find.asked.take(ticket);
            return fx.to(PromptMsg::Close(ticket));
        }
        if cx.root.is_none() {
            return;
        }
        let (ticket, asker) = fx.ask::<Prompt>();
        fx.to(PromptMsg::Ask {
            kind: PromptKind::File,
            text: String::new(),
            select: None,
            replace: None,
            close_on_submit: true,
            asker,
        });
        self.find.asked.wait(ticket, SearchKind::File);
        listed(true, fx);
    }

    /// Набранное - список заново; Enter - выбранный файл (`back` - в соседней панели) открыт.
    fn file_answered(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Self>) {
        match answer {
            PromptAnswer::Typing { .. } => listed(false, fx),
            PromptAnswer::Typed { picked, back, .. } => {
                self.find.asked.take(ticket);
                let Some(RowTarget::File { path, place }) = picked.map(|hit| hit.aim) else {
                    return;
                };
                fx.to(TextsMsg::Open {
                    path,
                    at: place.map(|place| Aim::center(place, false)),
                    how: How::jump(true, back),
                });
            }
            PromptAnswer::Dismissed => _ = self.find.asked.take(ticket),
        }
    }
}

/// Список файлов проекта (`index` - прочитать заново) и ранжирование по набранному.
fn listed(index: bool, fx: &mut Fx<Search>) {
    // мост: Т12в
    fx.legacy("список файлов", move |app| {
        if index {
            app.index();
        }
        app.filter();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::app::tests::{found, opened, press, text, with_tab};
    use crate::editor::texts::msg::ScrollAfter;
    use crate::paint::SearchToggle;
    use pepe_core::Command;
    use std::sync::mpsc::Receiver;

    /// Вкладка с текстом `text`, строка поиска (`replace` - с полем замены `with`) с набранным
    /// `find` и найденное в нынешнем тексте.
    fn finding(text: &str, find: &str, with: Option<&str>) -> (App, Receiver<crate::app::Event>) {
        let (mut app, events) = with_tab("find.txt", text);
        opened(&mut app, 0);
        let replace = with.is_some();
        app.send(SearchMsg::Open {
            kind: SearchKind::Find,
            replace,
        });
        app.parts.prompt.type_in(find);
        if let Some(with) = with {
            app.parts.prompt.type_replacement(with);
        }
        crate::app::tests::retyped(&mut app);
        found(&mut app, &events);

        (app, events)
    }

    fn cursor(app: &App) -> Cursor {
        crate::app::tests::tab(app, 0).cursor()
    }

    #[test]
    fn search_in_file_returns_back_to_where_it_started() {
        let (mut app, _events) = finding("a\nb\nfoo\nfoo\n", "foo", None);
        assert_eq!(cursor(&app).line, 2);
        app.send(SearchMsg::Jump(1));
        press(&mut app, "Esc");
        assert!(app.parts.search.found().is_empty());
        assert_eq!(cursor(&app).line, 3);
        crate::app::tests::press(&mut app, "Alt+Left");
        assert_eq!(cursor(&app).line, 0);
    }

    #[test]
    fn alt_enter_puts_a_caret_on_every_match_and_closes_the_search() {
        let (mut app, events) = with_tab("every.txt", "foo\nx foo\nfoo");
        opened(&mut app, 0);
        let place = Command::Place {
            cursor: Cursor { line: 1, column: 0 },
            select: false,
        };
        app.edit_shown(place, ScrollAfter::Stay);
        for key in ["Ctrl+F", "F", "O", "O"] {
            press(&mut app, key);
        }
        found(&mut app, &events);
        app.send(SearchMsg::SelectFound);
        assert!(!app.parts.search.finding());
        let editor = &app.parts.texts[&app.parts.panes[0]];
        assert_eq!(editor.caret_count(), 3);
        assert_eq!(editor.selected_text().as_deref(), Some("foo\nfoo\nfoo"));
        assert_eq!(editor.cursor(), Cursor { line: 1, column: 5 });
    }

    #[test]
    fn replace_all_in_a_file_is_one_undo_step_and_uses_groups() {
        let (mut app, events) = finding("a1 a2\nb\na3\n", r"a(\d)", Some("<$1>"));
        app.send(SearchMsg::Switch(SearchToggle::Regex));
        assert!(app.parts.search.flags.regex);
        found(&mut app, &events);
        app.send(SearchMsg::ReplaceAll);
        assert_eq!(text(&app), "<1> <2>\nb\n<3>\n");
        assert!(app.edit_at(Command::Undo, ScrollAfter::Stay));
        assert_eq!(text(&app), "a1 a2\nb\na3\n");
    }

    #[test]
    fn replace_one_swaps_only_the_selected_match() {
        let (mut app, events) = finding("foo foo\nfoo\n", "foo", Some("bar"));
        app.send(SearchMsg::Jump(1));
        app.send(SearchMsg::ReplaceOne);
        assert_eq!(text(&app), "foo bar\nfoo\n");
        // Найденное устарело с правкой: пока не найдено заново, замены нет.
        app.send(SearchMsg::Jump(1));
        app.send(SearchMsg::ReplaceOne);
        assert_eq!(text(&app), "foo bar\nfoo\n");
        // Найдено заново: выделено следующее.
        found(&mut app, &events);
        app.send(SearchMsg::ReplaceOne);
        assert_eq!(text(&app), "foo bar\nbar\n");
    }

    #[test]
    fn regex_switch_with_a_bad_pattern_stops_the_search() {
        let (mut app, _events) = with_tab("bad.txt", "a(b\n");
        opened(&mut app, 0);
        press(&mut app, "Ctrl+F");
        app.send(SearchMsg::Switch(SearchToggle::Regex));
        app.parts.prompt.type_in("a(b");
        crate::app::tests::retyped(&mut app);
        assert_eq!(
            app.parts.search.bad().as_deref(),
            Some("знак 2: не закрыта (")
        );
        app.send(SearchMsg::Switch(SearchToggle::Regex));
        assert!(app.parts.search.bad().is_none());
    }

    #[test]
    fn reset_after_panic_search_on_open_asks_nothing_and_the_next_opens() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Search, Step::Msg("Open"));
            h.key("Ctrl+F");
            h.key("Ctrl+F");
        };
        let scene = |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt");
        let h = scenario!(Search, scene: scene, steps: fall);
        assert!(h.view::<Search>().finding());
        h.copies_agree();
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

    #[test]
    fn quick_open_opens_the_picked_file_and_its_shortcut_closes_it() {
        use crate::app::tests::{headless, loaded, open_project, press, prompt, text};
        use crate::app::{Event, SearchEvent};
        let dir = crate::infra::util::TempDir::new("quick");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "x\ny\n").unwrap();
        let (mut app, events) = headless();
        open_project(&mut app, dir.to_path_buf());
        press(&mut app, "Ctrl+Shift+N");
        assert!(prompt(&app).by_question());
        press(&mut app, "Ctrl+Shift+N");
        assert!(prompt(&app).line().is_none());
        press(&mut app, "Ctrl+Shift+N");
        // Enter в пустом списке ничего не открывает, строка остаётся.
        press(&mut app, "Enter");
        assert!(prompt(&app).line().is_some());
        press(&mut app, "A");
        let wait = std::time::Duration::from_secs(20);
        while prompt(&app).hits().is_empty() {
            match events.recv_timeout(wait).unwrap() {
                Event::Search(SearchEvent::Files(root, files, cut)) => app.files(&root, files, cut),
                Event::Search(SearchEvent::FilesRanked(id, found)) => app.ranked(id, found),
                _ => continue,
            }
        }
        press(&mut app, "Enter");
        assert!(prompt(&app).line().is_none());
        loaded(
            &mut app,
            pepe_core::Buffer::open(&dir.join("src/a.rs")).unwrap(),
        );
        assert_eq!(text(&app), "x\ny\n");
    }
}
