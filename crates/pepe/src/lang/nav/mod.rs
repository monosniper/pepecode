//! Переходы и иерархия: копии открытых текстов и показанного, иерархия типов от сервера и знаки
//! у методов по ней, ссылка под указателем с Ctrl, подсказка о переходе, вопросы о местах и
//! списки мест; вход - сообщения (ввод, ответы серверов и списков, поток строк мест) и факты.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::Cursor;

use crate::app::ask::{Never, Pending};
use crate::app::{Cx, Fact, Fx, Part};
use crate::chrome::popup::msg::Item;
use crate::editor::texts::msg::{Caret, Doc, Held};
use crate::lang::{
    nav::{
        code_nav::{Definitions, JITTER, Step, marks::Marks},
        msg::NavMsg,
    },
    syntax::{Language, follow},
};
use crate::lsp::language_servers::{Places, Servers};
use crate::lsp::msg::{Kind, Question, ServersMsg, Spot};
use crate::viewers::ViewKind;
use pepe_lib::lang::nav::code_nav::links::link_at;

pub(crate) mod code_nav;
mod define;
pub(crate) mod msg;
mod places;

#[derive(Debug, Default)]
pub(crate) struct Nav {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанные тексты - копия `Shown`: с клавишами и в другой панели.
    shown: (Option<PathBuf>, Option<PathBuf>),
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    defs: Definitions,
    /// Знаки у методов открытых файлов.
    marks: HashMap<PathBuf, Marks>,
    /// Курсор показанного текста - копия `Caret`.
    caret: Option<Caret>,
    /// Корень проекта - копия `Cx.root`.
    root: Option<Arc<Path>>,
    /// Вопросы серверам и списки мест у `Popup` по билетам.
    asked: Pending<Asked>,
    /// Номера вопросов о слове под Ctrl, о местах и списков мест: ответ не на последний
    /// отбрасывается.
    serial: u64,
    place_serial: u64,
    list_serial: u64,
    /// Скрытые виды мест использования битами: помнятся до закрытия редактора.
    usages_hidden: u8,
}

/// Что спрошено по билету.
#[derive(Debug)]
enum Asked {
    /// Есть ли определение у слова под Ctrl: номер вопроса и право ли это второго ответа.
    Target(u64, bool),
    /// Места.
    Places(PlacesAsk),
    /// Шаг иерархии типов и право ли это второго ответа (свежий после ответа из кэша).
    Step(Step, bool),
    /// Открытый список мест.
    List(List),
}

/// Вопрос о местах: номер, право ли второго ответа, вид мест, точка списка, место вопроса и
/// текст, о котором спросили.
#[derive(Debug)]
struct PlacesAsk {
    serial: u64,
    fresh: bool,
    method: Places,
    at: Spot,
    from: Cursor,
    path: PathBuf,
    revision: u64,
}

/// Список мест у `Popup`: места, имя, номер списка (по нему приходят строки кода), номер
/// вопроса, свежий ответ на который его обновит, и строки.
#[derive(Debug)]
struct List {
    places: Vec<(PathBuf, Cursor)>,
    name: String,
    id: u64,
    question: Option<u64>,
    items: Vec<Item>,
}

impl Nav {
    /// Знаки у методов файла `path`.
    pub(crate) fn marks(&self, path: &Path) -> Option<&Marks> {
        self.marks.get(path)
    }

    /// Ссылка под указателем с Ctrl: файл, строка и границы слова.
    pub(crate) fn link(&self) -> Option<(&PathBuf, (usize, usize, usize))> {
        self.defs.link.as_ref().map(|(file, word)| (file, *word))
    }

    /// Файлы `paths` изменились на диске, `lost` - события потеряны и изменилось что угодно
    /// (C14 шаг 7): их типы (у открытых текстов типы - из текста) и вся иерархия забываются;
    /// было что - знаки всех текстов заново.
    fn disk_changed(&mut self, paths: &[PathBuf], lost: bool, fx: &mut Fx<Self>) {
        let known = &mut self.defs.hierarchy;
        let declared: Vec<PathBuf> = match lost {
            true => known.files.keys().cloned().collect(),
            false => paths.to_vec(),
        };
        let stale = (declared.iter())
            .filter(|path| !self.docs.contains_key(*path))
            .filter(|path| known.files.remove(*path).is_some())
            .count();
        if stale == 0 {
            return;
        }
        known.items.clear();
        known.supers.clear();
        known.subs.clear();
        self.resolve_all(fx);
    }

    /// Корень проекта - копия `Cx.root`; проект сменился - иерархия прежнего забыта.
    fn rooted(&mut self, cx: &Cx) {
        if self.root != cx.root {
            if self.root.is_some() {
                self.defs.hierarchy = Default::default();
            }
            self.root = cx.root.clone();
        }
    }

    /// Вкладки файла `path` больше нет: копия, его типы и знаки забываются.
    fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.defs.hierarchy.forget_file(path);
        self.marks.remove(path);
    }

    /// Текст `doc` открыт или сменился правками `changes`: знаки у методов едут за правками;
    /// без языка разбора - сняты.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], fx: &mut Fx<Self>) {
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let marks = self.marks.entry(doc.path.clone()).or_default();
        marks.follow(held);
        if held.doc.parsed_as().is_none() {
            self.unmark(&doc.path, fx);
        }
    }

    /// Знаки у методов файла `path` сняты; были у показанного - кадр.
    fn unmark(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let had = (self.marks.get_mut(path)).is_some_and(Marks::forget);
        let shows = self.shown.0.as_deref() == Some(path) || self.shown.1.as_deref() == Some(path);
        if had && shows {
            fx.redraw();
        }
    }

    /// Включённые языки сменились: язык копий заново, знаки файлов без языка разбора сняты.
    fn relanguage(&mut self, languages: &[bool], fx: &mut Fx<Self>) {
        for held in self.docs.values_mut() {
            held.doc.language = Language::of(&held.doc.path)
                .filter(|language| languages.get(language.module()).copied() == Some(true));
        }
        let bare: Vec<PathBuf> = (self.docs.values())
            .filter(|held| held.doc.parsed_as().is_none())
            .map(|held| held.doc.path.clone())
            .collect();
        for path in bare {
            self.unmark(&path, fx);
        }
    }
}

impl Nav {
    /// Указатель в точке окна `at` над местом `pointed` показанного текста, Ctrl - `held`
    /// (C11 шаги 6, 10): подсказка о переходе гаснет, если указатель ушёл от первой своей точки
    /// дальше дрожания; ссылка в тексте под ним подчёркивается, иначе о слове спрашивается
    /// сервер - есть определение, слово станет ссылкой.
    fn pointer(&mut self, at: (f64, f64), pointed: Option<Cursor>, held: bool, fx: &mut Fx<Self>) {
        if let Some(told) = self.defs.nav_hint.as_mut() {
            let from = *told.from.get_or_insert(at);
            if (from.0 - at.0).hypot(from.1 - at.1) > JITTER {
                self.defs.nav_hint = None;
                fx.redraw();
            }
        }
        let shown = (self.shown.0.as_ref())
            .and_then(|path| self.docs.get(path))
            .filter(|_| held)
            .map(|held| held.doc.clone());
        let pointed = pointed.zip(shown);
        let url = (pointed.as_ref()).and_then(|(cursor, doc)| {
            let ((start, end), address) = link_at(&doc.snapshot, *cursor)?;

            Some(((doc.path.clone(), (cursor.line, start, end)), address))
        });
        if let Some((place, address)) = url {
            if self.point_url(place, address) {
                fx.redraw();
            }
            return;
        }
        if self.drop_url() {
            fx.redraw();
        }
        let word = pointed.and_then(|(cursor, doc)| {
            let (start, end) = doc.snapshot.word_at(cursor.line, cursor.column)?;

            Some(((cursor.line, start, end), doc))
        });
        let Some(dropped) =
            self.point_word(word.as_ref().map(|((line, start, _), _)| (*line, *start)))
        else {
            return;
        };
        if dropped {
            fx.redraw();
        }
        let Some((word, doc)) = word.filter(|(_, doc)| doc.supported) else {
            return;
        };
        let Some(language) = doc.parsed_as() else {
            return;
        };
        let at = Cursor {
            line: word.0,
            column: word.1,
        };
        let question = Box::new(Question::of(doc.snapshot, language, Kind::Target(word), at));
        let (ticket, asker) = fx.ask::<Servers>();
        let (second, fresh) = fx.ask::<Servers>();
        fx.to(ServersMsg::Ask {
            question,
            scan: true,
            asker,
            fresh: Some(fresh),
        });
        self.serial += 1;
        self.asked.wait(ticket, Asked::Target(self.serial, false));
        self.asked.wait(second, Asked::Target(self.serial, true));
    }
}

impl Nav {
    /// Подсказка о переходе `text` у курсора.
    fn tip(&mut self, text: std::borrow::Cow<'static, str>, cx: &Cx, fx: &mut Fx<Self>) {
        let until = cx.now + code_nav::TOLD;
        self.defs.nav_hint = Some(code_nav::NavHint {
            text,
            until,
            from: None,
        });
        fx.redraw();
    }
}

/// Имя срока в трассе.
const NAV_HINT_DEADLINE: &str = "подсказка о переходе";

impl crate::app::Component for Nav {
    const PART: crate::app::Part = crate::app::Part::Nav;
    type Msg = NavMsg;
    type Answer = Never;

    fn handle(&mut self, msg: NavMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.rooted(cx);
        match msg {
            msg @ (NavMsg::Define { .. }
            | NavMsg::FollowLink
            | NavMsg::MarkClick { .. }
            | NavMsg::PlaceLines { .. }) => self.go(msg, cx, fx),
            NavMsg::Pointer { at, pointed, held } => self.pointer(at, pointed, held, fx),
            NavMsg::Tip(text) => self.tip(text, cx, fx),
            NavMsg::Outlined {
                file,
                revision,
                types,
            } => self.outlined(file, revision, types, fx),
            NavMsg::ServersReady => self.resolve_all(fx),
            NavMsg::Answered(ticket, answer) => self.answered(ticket, answer, cx, fx),
        }
    }

    /// Копии текстов, показа и курсора; закрытый текст: его типы и знаки забыты; клавиша,
    /// кнопка и колесо гасят подсказку о переходе; сброшенный отвечающий - его билеты забыты.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        self.rooted(cx);
        match fact {
            Fact::Opened(doc) => self.changed(doc, &[], fx),
            Fact::Edited { doc, changes } => self.changed(doc, changes, fx),
            Fact::Resynced(state) => {
                let (gone, fresh) = follow::resync(&mut self.docs, state);
                for path in gone {
                    self.forget_file(&path);
                    fx.redraw();
                }
                for (doc, _) in fresh {
                    self.changed(doc, &[], fx);
                }
                self.caret = state.caret.clone();
            }
            Fact::Closed { path, .. } => {
                self.forget_file(path);
                fx.redraw();
            }
            Fact::Moved(old, _) => {
                for path in crate::infra::util::under(self.docs.keys(), old) {
                    self.forget_file(&path);
                }
            }
            Fact::Saved { path, clean, .. } => follow::saved(&mut self.docs, path, *clean),
            Fact::Shown { path, other, .. } => self.shown = (path.clone(), other.clone()),
            Fact::Caret(caret) => self.caret = Some(caret.clone()),
            Fact::DiskChanged(batch, lost) => self.disk_changed(&batch.tabs, *lost, fx),
            Fact::Acted {
                input:
                    crate::app::InputKind::Key
                    | crate::app::InputKind::Button
                    | crate::app::InputKind::Wheel,
            } if self.hide_nav_hint() => fx.redraw(),
            Fact::Reset(part) => {
                if *part == Part::Servers {
                    self.defs.hierarchy.forget_unanswered();
                }
                self.asked.forget(*part);
            }
            Fact::Configured(settings, diff) if diff.languages => {
                self.relanguage(&settings.languages, fx);
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Конец подсказки о переходе.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.defs.nav_hint.as_ref()).map(|told| (told.until, NAV_HINT_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if (self.defs.nav_hint.as_ref()).is_some_and(|told| told.until <= now) {
            self.defs.nav_hint = None;
            fx.redraw();
        }
    }

    /// Подсказка о переходе гаснет, ссылка под указателем, вопросы и списки мест забыты (шаги
    /// иерархии без ответа спросят снова), копии текстов и курсора забыты (`Resynced` вернёт
    /// их); иерархия и знаки остаются.
    fn reset_after_panic(&mut self) {
        (self.defs.nav_hint, self.defs.link, self.defs.url) = (None, None, None);
        self.defs.hovering = None;
        self.defs.hierarchy.forget_unanswered();
        self.asked = Pending::default();
        (self.docs, self.caret) = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_edited_keeps_the_marks_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Nav, Step::Fact("Edited"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Nav, scene: scene, steps: fall).copies_agree();
    }
}
