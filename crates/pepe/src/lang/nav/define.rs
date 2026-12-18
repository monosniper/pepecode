//! Переходы `Nav` (C10): вопрос серверу о местах определения, реализации, использования, ответ
//! на него, переход к одному месту и список нескольких у `Popup` со строками кода, прочитанными
//! своим потоком; Ctrl+B - ссылка, пространство имён PHP, определение; знак у метода.

use std::path::{Path, PathBuf};

use pepe_core::Cursor;

use super::code_nav::{
    NOTHING, after_new, is_own_definition, namespace_at, namespace_dir, own_places,
};
use super::places::{place_rows, read_lines};
use super::{Asked, List, Nav, PlacesAsk};
use crate::app::ask::Ticket;
use crate::app::{Answer, Cx, Fx};
use crate::chrome::notice::msg::NoticeMsg;
use crate::chrome::popup::msg::PopupAnswer;
use crate::chrome::popup::{
    Popup,
    msg::{Anchor, MenuView, PopupMsg},
};
use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::lang::nav::msg::NavMsg;
use crate::lang::parse::msg::ParseMsg;
use crate::lsp::language_servers::{Places, Servers};
use crate::lsp::msg::ServersAnswer;
use crate::lsp::msg::{Kind, PlacesQuery, Question, ServersMsg, Spot};
use crate::text::{Phrase, Text, t};
use pepe_lib::nav::links::link_at;
use pepe_lib::nav::places::PlaceLine;

impl Nav {
    /// Переход (C10 шаги 1, 2, 8; C14 шаг 8).
    pub(super) fn go(&mut self, msg: NavMsg, cx: &Cx, fx: &mut Fx<Self>) {
        match msg {
            NavMsg::Define { method, at, from } => self.define(method, at, from, fx),
            NavMsg::FollowLink => self.follow_link(cx, fx),
            NavMsg::MarkClick { line, at } => self.mark_click(line, at, cx, fx),
            NavMsg::PlaceLines { id, lines } => self.place_lines(id, lines, fx),
            _ => {}
        }
    }

    /// Ответ по билету `ticket`: серверов о слове под Ctrl, о местах, об иерархии; списка мест.
    pub(super) fn answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(asked) = self.asked.take(ticket) else {
            return;
        };
        match (asked, answer) {
            (Asked::List(list), Answer::Popup(answer)) => match *answer {
                PopupAnswer::Chosen { item, aside } => self.chosen(list, item, aside, fx),
                PopupAnswer::Filter(bit) => {
                    self.usages_hidden ^= 1 << bit;
                    self.asked.wait(ticket, Asked::List(list));
                }
                _ => {}
            },
            (asked, Answer::Servers(answer)) => self.served(asked, *answer, cx, fx),
            _ => {}
        }
    }

    /// Ответ серверов на вопрос `asked`. Отказ первого ответа - второго не будет: его билет
    /// снят (право второго ответа отказавший бросил).
    fn served(&mut self, asked: Asked, answer: ServersAnswer, cx: &Cx, fx: &mut Fx<Self>) {
        match (asked, answer) {
            (Asked::Target(serial, false), ServersAnswer::Refused(_)) => {
                self.drop_fresh(|asked| matches!(asked, Asked::Target(at, true) if *at == serial));
            }
            (Asked::Places(asked), ServersAnswer::Refused(_)) if !asked.fresh => {
                let serial = asked.serial;
                self.drop_fresh(
                    |asked| matches!(asked, Asked::Places(at) if at.serial == serial && at.fresh),
                );
            }
            // Слово - ссылка, если определение есть, копия той же ревизии и указатель с него
            // не ушёл (C11 шаг 7).
            (Asked::Target(..), ServersAnswer::Target(file, revision, word, found)) => {
                let same = (self.shown.0.as_ref() == Some(&file))
                    && (self.docs.get(&file)).is_some_and(|held| held.doc.revision == revision);
                self.ctrl_answered((file, word), found && same);
                fx.redraw();
            }
            (Asked::Places(asked), ServersAnswer::Places(query, places)) => {
                self.places_answered(asked, query, places, cx, fx);
            }
            (Asked::Places(asked), ServersAnswer::Deferred) => self.deferred(asked, fx),
            (Asked::Step(_, _), ServersAnswer::Hierarchy(step, result)) => {
                self.hierarchy_answered(step, result);
                self.resolve_all(fx);
            }
            (Asked::Step(step, false), ServersAnswer::Refused(_)) => {
                self.defs.hierarchy.unask(&step);
                self.drop_fresh(|asked| matches!(asked, Asked::Step(at, true) if *at == step));
            }
            _ => {}
        }
    }

    /// Билет права второго ответа, о котором `fresh`, снят.
    fn drop_fresh(&mut self, fresh: impl Fn(&Asked) -> bool) {
        while let Some(ticket) = self.asked.find(&fresh) {
            self.asked.take(ticket);
        }
    }

    /// Курсор показанного текста: копия `Caret` того же пути.
    fn cursor(&self) -> Option<Cursor> {
        let shown = self.shown.0.as_ref()?;

        (self.caret.as_ref())
            .filter(|caret| caret.path == *shown)
            .map(|caret| caret.caret)
    }

    /// Ctrl+B (C10 шаг 1): ссылка под курсором открывается браузером, часть пространства имён
    /// PHP - каталогом в дереве, иначе - переход к определению.
    fn follow_link(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let (Some(path), Some(cursor)) = (self.shown.0.clone(), self.cursor()) else {
            return;
        };
        let Some(held) = self.docs.get(&path) else {
            return;
        };
        if let Some((_, address)) = link_at(&held.doc.snapshot, cursor) {
            return open_url(&address, fx);
        }
        let php = crate::lang::syntax::Language::Php;
        let namespace = (crate::lang::syntax::Language::of(&path) == Some(php))
            .then(|| held.doc.snapshot.line(cursor.line))
            .and_then(|line| namespace_at(&line, cursor.column));
        let Some(namespace) = namespace else {
            return self.define(Places::Definition, None, None, fx);
        };
        let read = |file: &Path| crate::infra::util::read_text(file).ok();
        let dir = (cx.root.as_deref())
            .and_then(|root| namespace_dir((root, &path, &namespace), read, Path::is_dir));
        match dir {
            Some(dir) => fx.to(crate::files::msg::FilesMsg::ShowInTree(dir)),
            None => self.tip(NOTHING.into(), cx, fx),
        }
    }

    /// Места вида `method` того, что стоит в месте `from` показанного текста (без него - у
    /// курсора), список - у точки `at` (C10 шаг 2): вопрос серверам с правом второго ответа
    /// (свежий после ответа из кэша обновляет открытый список); прежний вопрос о местах забыт.
    fn define(&mut self, method: Places, at: Spot, from: Option<Cursor>, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.0.clone() else {
            return;
        };
        let Some(from) = from.or_else(|| self.cursor()) else {
            return;
        };
        let Some(held) = self.docs.get(&path) else {
            return;
        };
        let Some(language) = held.doc.parsed_as().filter(|_| held.doc.supported) else {
            let why = t(Text::NoLanguageForFile);
            fx.to(NoticeMsg::Show(Phrase::ServerNotAsked(&why).to_string()));
            return;
        };
        let doc = &held.doc;
        let question = Question::of(doc.snapshot.clone(), language, Kind::Places(method), from);
        let revision = doc.revision;
        let (ticket, asker) = fx.ask::<Servers>();
        let (second, fresh) = fx.ask::<Servers>();
        fx.to(ServersMsg::Ask {
            question: Box::new(question),
            scan: false,
            asker,
            fresh: Some(fresh),
        });
        self.place_serial += 1;
        let serial = self.place_serial;
        let ask = |fresh| PlacesAsk {
            serial,
            fresh,
            method,
            at,
            from,
            path: path.clone(),
            revision,
        };
        self.asked.wait(ticket, Asked::Places(ask(false)));
        self.asked.wait(second, Asked::Places(ask(true)));
    }

    /// Ответ серверов о местах на вопрос `asked` (C10 шаг 4): вопрос сменился новым или показан
    /// другой текст - отброшен; второй ответ того же вопроса - новые строки открытого им списка.
    fn places_answered(
        &mut self,
        asked: PlacesAsk,
        query: PlacesQuery,
        answer: Result<Vec<(PathBuf, usize, usize)>, String>,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let held = (self.docs.get(&query.file))
            .filter(|held| held.doc.revision == query.revision)
            .filter(|_| self.shown.0.as_ref() == Some(&query.file));
        let Some(held) = held.filter(|_| asked.serial == self.place_serial) else {
            return;
        };
        let mut places = match answer {
            Ok(places) => places,
            Err(failure) => return fx.to(NoticeMsg::Fail(failure)),
        };
        // Для имени после `new` сервер называет и класс, и его конструктор: редактор идёт
        // к классу, он в ответе первый.
        let (method, from) = (query.places, query.at);
        let before: String = (held.doc.snapshot.line(from.line).chars())
            .take(from.column)
            .collect();
        if after_new(&before) {
            places.truncate(1);
        }
        let root = cx.root.as_deref().unwrap_or(Path::new(""));
        let (places, hidden) = match method {
            Places::Implementation => own_places(places, &query.file, root),
            _ => (places, 0),
        };
        let cursor = |(file, line, column)| (file, Cursor { line, column });
        if asked.fresh {
            return self.refresh(
                asked.serial,
                places.into_iter().map(cursor).collect(),
                cx,
                fx,
            );
        }
        if places.is_empty() && hidden > 0 {
            return self.tip(Phrase::OnlyInLibraries(hidden).to_string().into(), cx, fx);
        }
        match is_own_definition(&places, (&query.file, from.line), method) {
            true => self.define(Places::References, asked.at, Some(from), fx),
            false => {
                let places = places.into_iter().map(cursor).collect();
                self.show_places(places, asked, cx, fx);
            }
        }
    }

    /// Вопрос `asked` ждал, пока сервер готовился (C10 шаг 6): показан тот же текст - вопрос
    /// заново (о прежнем месте, если текст тот же, иначе о курсоре); другой - забыт.
    fn deferred(&mut self, asked: PlacesAsk, fx: &mut Fx<Self>) {
        if self.shown.0.as_ref() != Some(&asked.path) || asked.serial != self.place_serial {
            return;
        }
        let same =
            (self.docs.get(&asked.path)).is_some_and(|held| held.doc.revision == asked.revision);
        let from = same.then_some(asked.from);
        self.define(asked.method, asked.at, from, fx);
    }

    /// Места ответа (C10 шаг 5): ни одного - подсказка, одно - переход, несколько - список.
    fn show_places(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        asked: PlacesAsk,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if let [(path, place)] = places.as_slice() {
            return self.jump(path.clone(), *place, false, fx);
        }
        if places.is_empty() {
            return self.tip(NOTHING.into(), cx, fx);
        }
        let name = self.word_at(&asked.path, asked.from);
        let list = (asked.method, name, Some(asked.serial));
        self.list(places, list, (asked.at, asked.from), cx, fx);
    }

    /// Переход к месту `place` (UTF-16, как от сервера) файла `path`; `aside` - в соседнюю
    /// панель.
    fn jump(&mut self, path: PathBuf, place: Cursor, aside: bool, fx: &mut Fx<Self>) {
        let record = !self.caret.as_ref().is_some_and(|caret| caret.peek);
        let how = How::jump(record, aside);
        let at = Some(Aim::center(place, true));
        fx.to(TextsMsg::Open { path, at, how });
    }

    /// Слово в месте `cursor` текста `path`: имя, о местах которого спрашивали.
    fn word_at(&self, path: &Path, cursor: Cursor) -> String {
        let Some(held) = self.docs.get(path) else {
            return String::new();
        };
        let text = &held.doc.snapshot;
        let word = (text.word_at(cursor.line, cursor.column))
            .or_else(|| text.word_at(cursor.line, cursor.column.checked_sub(1)?));
        match word {
            Some((from, to)) => (text.line(cursor.line).chars())
                .skip(from)
                .take(to - from)
                .collect(),
            None => String::new(),
        }
    }

    /// Список мест `places` вида `method` об имени `name` у точки `at` (без неё - под местом
    /// `from`), `question` - номер вопроса, свежий ответ на который его обновит; строки кода мест
    /// читает поток "строки мест".
    fn list(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        (method, name, question): (Places, String, Option<u64>),
        (at, from): (Spot, Cursor),
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let root = cx.root.as_deref().unwrap_or(Path::new(""));
        let items = place_rows(&places, root);
        let id = self.read_places(&places, &name, fx);
        let menu = MenuView {
            at: at.map_or(Anchor::Text(from), Anchor::Point),
            over_window: false,
            tall: false,
            filter: (method == Places::References).then_some(self.usages_hidden),
            completing: None,
            places: Some((method, name.clone())),
        };
        let (ticket, asker) = fx.ask::<Popup>();
        fx.to(PopupMsg::Show {
            menu,
            items: items.clone(),
            asker,
        });
        let list = List {
            places,
            name,
            id,
            question,
            items,
        };
        self.asked.wait(ticket, Asked::List(list));
    }

    /// Поток "строки мест" читает строки кода мест `places` для имени `name` (открытые тексты -
    /// из своих копий); номер списка.
    fn read_places(&mut self, places: &[(PathBuf, Cursor)], name: &str, fx: &mut Fx<Self>) -> u64 {
        self.list_serial += 1;
        let id = self.list_serial;
        let known: Vec<Option<String>> = (places.iter())
            .map(|(file, place)| {
                let text = &self.docs.get(file)?.doc.snapshot;
                (place.line < text.line_count()).then(|| text.line(place.line))
            })
            .collect();
        let (places, name) = (places.to_vec(), name.chars().count());
        let lost = NavMsg::PlaceLines {
            id,
            lines: Vec::new(),
        };
        let job = move || NavMsg::PlaceLines {
            id,
            lines: read_lines(&places, known, name, |file| {
                crate::infra::util::read_text(file).ok()
            }),
        };
        fx.background("строки мест", job, lost);

        id
    }

    /// Свежий ответ `places` на вопрос `question`: открытый им список получает новые места.
    fn refresh(
        &mut self,
        question: u64,
        places: Vec<(PathBuf, Cursor)>,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        let open =
            |asked: &Asked| matches!(asked, Asked::List(list) if list.question == Some(question));
        let Some(ticket) = self.asked.find(open) else {
            return;
        };
        let root = cx.root.as_deref().unwrap_or(Path::new(""));
        let items = place_rows(&places, root);
        let name = match self.asked.get(ticket) {
            Some(Asked::List(list)) => list.name.clone(),
            _ => return,
        };
        let id = self.read_places(&places, &name, fx);
        for (held, asked) in self.asked.iter_mut() {
            if let (true, Asked::List(list)) = (*held == ticket, asked) {
                (list.places, list.id, list.items) = (places.clone(), id, items.clone());
            }
        }
        fx.to(PopupMsg::Reload { ticket, items });
    }

    /// Строки кода мест списка `id` прочитаны (C10 шаг 8): список не последний - отброшены;
    /// иначе встают в его строки, цвета кусков - по подсветке файлов.
    fn place_lines(&mut self, id: u64, lines: Vec<PlaceLine>, fx: &mut Fx<Self>) {
        if id != self.list_serial {
            return;
        }
        let open = |asked: &Asked| matches!(asked, Asked::List(list) if list.id == id);
        let Some(ticket) = self.asked.find(open) else {
            return;
        };
        let list = (self.asked.iter_mut()).find_map(|(held, asked)| match asked {
            Asked::List(list) if *held == ticket => Some(list),
            _ => None,
        });
        let found = list.map(|list| {
            for line in lines {
                if let Some(item) = list.items.get_mut(line.row) {
                    item.text = line.text;
                    item.code = Some((Vec::new(), line.found, line.spot));
                    item.kinds = line.kinds;
                }
            }
            (list.items.clone(), list.places.clone())
        });
        let Some((items, places)) = found else {
            return;
        };
        fx.to(PopupMsg::Reload { ticket, items });
        let mut files: Vec<PathBuf> = places.into_iter().map(|(file, _)| file).collect();
        files.dedup();
        // Строки мест открытых файлов читаются из своих копий текста.
        fx.to(ParseMsg::Color {
            files,
            from_tabs: true,
        });
    }

    /// Выбрано место `item` списка `list` (C10 шаг 9); `aside` - в соседнюю панель.
    fn chosen(&mut self, list: List, item: usize, aside: bool, fx: &mut Fx<Self>) {
        if let Some((path, place)) = list.places.into_iter().nth(item) {
            self.jump(path, place, aside, fx);
        }
    }

    /// Щелчок по знаку у метода строки `line` показанного текста (C14 шаг 8): одно место -
    /// переход, несколько - список у точки `at` (без обновления ответом сервера).
    fn mark_click(&mut self, line: usize, at: Option<(f64, f64)>, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.0.clone() else {
            return;
        };
        let marks = self.marks.get(&path);
        let mark = marks.and_then(|marks| marks.method_marks.iter().find(|mark| mark.line == line));
        let Some(mark) = mark.cloned() else {
            return;
        };
        if let [(file, place)] = mark.targets.as_slice() {
            return self.jump(file.clone(), *place, false, fx);
        }
        if mark.targets.is_empty() {
            return;
        }
        let method = match mark.up {
            true => Places::Definition,
            false => Places::Implementation,
        };
        let from = self.cursor().unwrap_or(Cursor { line, column: 0 });
        let list = (method, mark.name, None);
        self.list(mark.targets, list, (at, from), cx, fx);
    }
}

/// Ссылка `url` открывается браузером, редактор её не ждёт.
fn open_url(url: &str, fx: &mut Fx<Nav>) {
    match crate::platform::open(std::ffi::OsStr::new(url)) {
        Ok(()) => fx.to(NoticeMsg::Show(Phrase::Opening(&url).to_string())),
        Err(error) => fx.to(NoticeMsg::Fail(error)),
    }
}
