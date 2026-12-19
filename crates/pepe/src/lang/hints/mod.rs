//! Подсказки: копии открытых текстов, подсказка у слова под указателем, подсказка
//! параметров, докблоки и подсказки в коде, фразы дополнения, структура файлов для крошек;
//! вход - сообщения (указатель, клавиши, ответы серверов) и факты.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use lsp_types::{Hover, SignatureHelp};
use pepe_core::Cursor;

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Cx, Fact, Fx, Part};
use crate::editor::texts::msg::{Caret, CaretCause, Doc, Held, TextsMsg};
use crate::lang::{
    hints::{
        completion::Completion,
        crumbs::FileSymbols,
        hover::HoverState,
        known::Known,
        msg::{HintsMsg, Info},
        signature::SignatureAnchor,
    },
    syntax::{Language, follow},
};
use crate::lsp::language_servers::Servers;
use crate::lsp::msg::{Kind, Question, ServersAnswer, ServersMsg, Why, WordSpan};
use crate::viewers::ViewKind;
use pepe_lib::lsp::Call;
use pepe_lib::{
    hints::hover::{lines, markdown},
    lang::hints::docblock,
};

pub(crate) mod completion;
pub(crate) mod crumbs;
pub(crate) mod docs;
pub(crate) mod hover;
pub(crate) mod inlays;
pub(crate) mod known;
pub(crate) mod msg;
pub(crate) mod signature;

/// О чём вопрос серверам: подсказка у слова и параметры - с номером вопроса (ответ не на
/// последний отброшен), подсказки в коде и структура - о файле: пока ответа нет, новый о нём
/// не задаётся (`Servers` спросит о тексте, который знает к отправке).
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Info(u64),
    /// Право второго ответа о слове: свежий после ответа из кэша.
    Fresh(u64),
    Signature(u64),
    Inlays(PathBuf),
    Symbols(PathBuf),
    /// Вариантов дополнения у курсора.
    Complete,
    /// Список дополнения у `Popup`.
    Menu,
}

#[derive(Debug, Default)]
pub(crate) struct Hints {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанный текст с клавишами и текст другой панели (копия `Shown`), курсор показанного
    /// (копия `Caret`).
    shown: Option<PathBuf>,
    other: Option<PathBuf>,
    caret: Option<Caret>,
    /// Докблоки и подсказки в коде открытых файлов.
    known: HashMap<PathBuf, Known>,
    /// Подсказка у слова под указателем: когда показать и что показано.
    hint: HoverState,
    /// Дополнение: вопрос о вариантах, список и вставка.
    completion: Completion,
    /// Подсказка параметров у курсора.
    signature: Option<SignatureAnchor>,
    /// Структура открытых файлов от серверов: хлебные крошки.
    symbols: HashMap<PathBuf, FileSymbols>,
    /// Вопросы серверам, номер последнего вопроса и последние номера подсказки у слова и
    /// параметров: ответ на прежний отброшен.
    asked: Pending<Asked>,
    serial: u64,
    latest: (u64, u64),
    /// Языки, у которых нет сервера (`Refused(NoServer)`): о структуре и подсказках в коде их
    /// текстов не спрашивается до смены серверов или языков в настройках.
    unserved: HashSet<Language>,
}

impl Hints {
    /// Показанная подсказка о слове.
    pub(crate) fn hint_info(&self) -> Option<&Info> {
        self.hint.info.as_ref()
    }

    /// Слово подсказки: показанной или ещё ждущей своей задержки.
    pub(crate) fn hint_word(&self) -> Option<WordSpan> {
        (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.hovered_word)
    }

    /// Вкладки файла `path` больше нет: копия, докблоки, подсказки в коде, подсказка
    /// параметров и структура файла забываются.
    fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.known.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
    }

    /// Текст `doc` открыт или сменился правками `changes`: подсказки в коде едут за правками -
    /// сдвинутые уходят его редактору.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], fx: &mut Fx<Self>) {
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let known = self.known.entry(doc.path.clone()).or_default();
        if known.follow(held) {
            fx.to(TextsMsg::Inlays {
                path: doc.path.clone(),
                revision: doc.revision,
                list: known.inlays.list.clone(),
            });
        }
    }

    /// Копия показанного текста.
    fn shown_doc(&self) -> Option<&Held> {
        self.docs.get(self.shown.as_ref()?)
    }

    /// Курсор показанного текста сменился: набор - дополнение, затем подсказка параметров:
    /// видимая подсказка его файла спрашивается заново (не при прокрутке: курсор на месте),
    /// иначе знак набора в тексте языка спрашивает её; прокрутка гасит подсказку у слова.
    fn caret_moved(&mut self, caret: &Caret, cx: &Cx, fx: &mut Fx<Self>) {
        self.caret = Some(caret.clone());
        if matches!(caret.cause, CaretCause::Scroll) && self.hide_hover() {
            fx.redraw();
        }
        let signed = (self.signature.as_ref()).is_some_and(|shown| shown.file == caret.path);
        let moved = signed && !matches!(caret.cause, CaretCause::Scroll);
        let typed = match &caret.cause {
            CaretCause::Typed(typed) => typed.as_deref(),
            _ => None,
        };
        let language = (self.docs.get(&caret.path)).and_then(|held| held.doc.language);
        let last = (typed.and_then(|typed| typed.chars().last())).filter(|_| language.is_some());
        self.inserted(caret, fx);
        self.complete(caret, cx, fx);
        match (moved, last) {
            (true, _) => self.ask_signature(Call::Moved, fx),
            (false, Some(last)) => self.ask_signature(Call::Typed(last), fx),
            (false, None) => {}
        }
    }

    /// Указатель двинулся (C11 шаг 1): над карточкой видимой подсказки - ничего; иначе слово
    /// под ним в поддержанном показанном тексте при `calm` - о нём спросят по сроку.
    /// `true` - видимая подсказка погасла.
    fn pointer(
        &mut self,
        pointed: Option<Cursor>,
        (calm, over_card): (bool, bool),
        now: Instant,
    ) -> bool {
        if self.hint.info.is_some() && over_card {
            return false;
        }
        let text = self.shown_doc().filter(|held| held.doc.supported && calm);
        let word = pointed.zip(text).and_then(|(at, held)| {
            let (start, end) = held.doc.snapshot.word_at(at.line, at.column)?;

            Some(WordSpan {
                line: at.line,
                start,
                end,
            })
        });

        self.hover_moved(word, now)
    }

    /// Вопрос серверам о показанном тексте: место `at`, вид `kind`; `scan` - только серверу,
    /// закончившему скан. Текста нет, он не поддержан или без языка - `false`.
    fn ask(&mut self, at: Cursor, kind: Kind, scan: bool, fx: &mut Fx<Self>) -> bool {
        match self.shown.clone() {
            Some(path) => self.ask_about(&path, (kind, at), scan, fx),
            None => false,
        }
    }

    /// Вопрос серверам о тексте `path` по своей копии: вид `kind` у места `at`; `scan` -
    /// только серверу, закончившему скан. О слове - с правом второго ответа (свежий после
    /// известного из кэша). Текста нет, он не поддержан или без языка - `false`.
    fn ask_about(
        &mut self,
        path: &Path,
        (kind, at): (Kind, Cursor),
        scan: bool,
        fx: &mut Fx<Self>,
    ) -> bool {
        let found = (self.docs.get(path))
            .filter(|held| held.doc.supported)
            .and_then(|held| Some((held.doc.parsed_as()?, held.doc.snapshot.clone())));
        let Some((language, text)) = found else {
            return false;
        };
        let of_file = matches!(kind, Kind::Inlays(_) | Kind::Symbols);
        if of_file && self.unserved.contains(&language) {
            return false;
        }
        self.serial += 1;
        let asked = match &kind {
            Kind::Info(_) => Asked::Info(self.serial),
            Kind::Inlays(_) => Asked::Inlays(path.to_owned()),
            Kind::Symbols => Asked::Symbols(path.to_owned()),
            Kind::Complete => Asked::Complete,
            _ => Asked::Signature(self.serial),
        };
        match asked {
            Asked::Info(serial) => self.latest.0 = serial,
            Asked::Signature(serial) => self.latest.1 = serial,
            _ => {}
        }
        let question = Box::new(Question::of(text, language, kind, at));
        let (ticket, asker) = fx.ask::<Servers>();
        if asked == Asked::Complete {
            self.completion_asked(ticket);
        }
        let fresh = matches!(asked, Asked::Info(_)).then(|| {
            let (ticket, fresh) = fx.ask::<Servers>();
            self.asked.wait(ticket, Asked::Fresh(self.serial));
            fresh
        });
        self.asked.wait(ticket, asked);
        fx.to(ServersMsg::Ask {
            question,
            scan,
            asker,
            fresh,
        });

        true
    }

    /// Подсказка параметров у курсора показанного текста (C11 шаги 12, 13): выделения нет,
    /// текст поддержан и с языком - вопрос серверам, иначе подсказка гаснет.
    fn ask_signature(&mut self, call: Call, fx: &mut Fx<Self>) {
        let caret = (self.caret.as_ref())
            .filter(|caret| self.shown.as_ref() == Some(&caret.path) && caret.selection.is_none())
            .map(|caret| caret.caret);
        let asked = caret.is_some_and(|at| self.ask(at, Kind::Signature(call), false, fx));
        if !asked && self.hide_signature() {
            fx.redraw();
        }
    }

    /// Ответ серверов по билету `ticket`: ответ не на последний вопрос своего вида отброшен.
    fn answered(&mut self, ticket: Ticket, answer: crate::app::Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(asked) = self.asked.take(ticket) else {
            return;
        };
        if matches!(asked, Asked::Complete | Asked::Menu) {
            return self.completed(ticket, answer, cx, fx);
        }
        let crate::app::Answer::Servers(answer) = answer else {
            return;
        };
        match (&asked, &*answer) {
            // Отказ о слове: второго ответа не будет, его билет снят.
            (Asked::Info(serial), ServersAnswer::Refused(_)) => {
                let fresh = Asked::Fresh(*serial);
                while let Some(ticket) = self.asked.find(|asked| *asked == fresh) {
                    self.asked.take(ticket);
                }
            }
            (Asked::Inlays(path) | Asked::Symbols(path), ServersAnswer::Refused(Why::NoServer)) => {
                let language = (self.docs.get(path)).and_then(|held| held.doc.parsed_as());
                self.unserved.extend(language);
            }
            _ => {}
        }
        let latest = match asked {
            Asked::Info(serial) | Asked::Fresh(serial) => serial == self.latest.0,
            Asked::Signature(serial) => serial == self.latest.1,
            Asked::Inlays(_) | Asked::Symbols(_) | Asked::Complete | Asked::Menu => true,
        };
        if !latest {
            return;
        }
        match *answer {
            ServersAnswer::Info(word, hover) => self.answered_info(word, hover, fx),
            ServersAnswer::Signature(at, help) => self.answered_signature(at, help, fx),
            ServersAnswer::Inlays(asked, hints) => self.inlays_answered(asked, hints, cx, fx),
            ServersAnswer::Symbols(file, revision, result) => {
                self.symbols_answered((file, revision), result, fx);
            }
            ServersAnswer::Refused(why)
                if matches!(asked, Asked::Signature(_))
                    && why != Why::NotTrigger
                    && self.hide_signature() =>
            {
                fx.redraw();
            }
            _ => {}
        }
    }

    /// Ответ о слове `word` файла `file` в тексте `revision` (C11 шаг 3): о показанной копии и
    /// не пустой - строки подсказки раскладывает поток "подсказка".
    fn answered_info(
        &mut self,
        (file, revision, word): (PathBuf, u64, WordSpan),
        hover: Option<Hover>,
        fx: &mut Fx<Self>,
    ) {
        let fresh = (self.shown_doc())
            .is_some_and(|held| held.doc.path == file && held.doc.revision == revision);
        let text = hover.map(|hover| markdown(hover.contents));
        let Some(text) = text.filter(|text| fresh && !text.trim().is_empty()) else {
            return;
        };
        let (id, language) = (self.hint.hover_request, Language::of(&file));
        let lost = HintsMsg::HoverReady {
            id,
            info: Info {
                file: file.clone(),
                word,
                lines: Arc::from([]),
            },
        };
        let job = move || {
            let lines = lines(&text, language).into();

            HintsMsg::HoverReady {
                id,
                info: Info { file, word, lines },
            }
        };
        fx.background("подсказка", job, lost);
    }

    /// Ответ о параметрах у места `at` файла `file` в тексте `revision` (C11 шаг 14): о нынешнем
    /// курсоре показанной копии - подсказка (без вызова - гаснет).
    fn answered_signature(
        &mut self,
        (file, revision, at): (PathBuf, u64, Cursor),
        help: Option<SignatureHelp>,
        fx: &mut Fx<Self>,
    ) {
        let here = (self.caret.as_ref()).is_some_and(|caret| {
            (&caret.path, caret.revision, caret.caret) == (&file, revision, at)
                && self.shown.as_ref() == Some(&file)
        });
        if here {
            self.show_signature(file, at, help);
            fx.redraw();
        }
    }
}

/// Имя срока в трассе.
const HOVER_DEADLINE: &str = "подсказка у слова";

impl Hints {
    /// Щелчок по ссылке `link` карточки подсказки или оформленного докблока, `at` - точка под
    /// строкой щелчка (C10 шаг 11): адрес и ссылка карточки открываются браузером; имя кода из
    /// докблока - переход к определению по месту имени в тексте блока показанного текста.
    fn open_link(&mut self, link: crate::paint::Link, at: (f64, f64), fx: &mut Fx<Self>) {
        let web = ["http://", "https://", "file://"];
        let Some(head) = (link.doc).filter(|_| !web.iter().any(|web| link.url.starts_with(web)))
        else {
            return match crate::platform::open(std::ffi::OsStr::new(&link.url)) {
                Ok(()) => fx.to(crate::chrome::notice::msg::NoticeMsg::Show(
                    crate::text::Phrase::Opening(&link.url).to_string(),
                )),
                Err(error) => fx.to(crate::chrome::notice::msg::NoticeMsg::Fail(error)),
            };
        };
        let from = self.shown.as_ref().and_then(|path| {
            let text = &self.docs.get(path)?.doc.snapshot;
            let docs = &self.known(path)?.docs;
            let block = docs.blocks.iter().find(|block| block.head == head)?;
            let lines = (head..=block.last).map(|line| text.line(line));
            let (line, column) = docblock::reference_at(lines, &link.url)?;

            Some(Cursor {
                line: head + line,
                column,
            })
        });
        match from {
            Some(from) => fx.to(crate::lang::nav::msg::NavMsg::Define {
                method: crate::lsp::language_servers::Places::Definition,
                at: Some(at),
                from: Some(from),
            }),
            None => fx.to(crate::lang::nav::msg::NavMsg::Tip(
                crate::text::t(crate::text::Text::NothingFound).into(),
            )),
        }
    }
}

impl crate::app::Component for Hints {
    const PART: Part = Part::Hints;
    type Msg = HintsMsg;
    type Answer = Never;

    fn handle(&mut self, msg: HintsMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        let shown = match msg {
            HintsMsg::Pointer {
                pointed,
                calm,
                over_card,
            } => self.pointer(pointed, (calm, over_card), cx.now),
            HintsMsg::HoverReady { id, info } => self.hover_ready(id, info),
            HintsMsg::Signature(call) => {
                self.ask_signature(call, fx);
                false
            }
            HintsMsg::HideSignature => self.hide_signature(),
            HintsMsg::TurnSignature(step) => self.turn_signature(step),
            HintsMsg::Answered(ticket, answer) => {
                self.answered(ticket, answer, cx, fx);
                false
            }
            HintsMsg::ToggleDoc(line) => {
                self.toggle_doc(line, fx);
                false
            }
            HintsMsg::Docs { raw } => self.docs_raw(raw, fx),
            HintsMsg::Crumb(part) => {
                self.crumb(part, fx);
                false
            }
            HintsMsg::OpenLink { link, at } => {
                self.open_link(link, at, fx);
                false
            }
        };
        if shown {
            fx.redraw();
        }
    }

    /// Копии текстов, показа и курсора; закрытый текст: известное о нём забыто; курсор -
    /// дополнение, подсказка параметров и подсказки в коде видимых строк; клавиша гасит
    /// подсказку у слова; подсказки в коде выключены или включены - известные забыты; кадр -
    /// раскладка докблоков; сброшен сервер - его билеты забыты.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                self.changed(doc, &[], fx);
                self.ask_symbols(&doc.path, fx);
            }
            Fact::Edited { doc, changes } => {
                self.completion.edited(doc, changes);
                self.changed(doc, changes, fx);
                self.ask_symbols(&doc.path, fx);
            }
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
            Fact::Shown { path, other, .. } => {
                (self.shown, self.other) = (path.clone(), other.clone())
            }
            Fact::Saved { path, clean, .. } => follow::saved(&mut self.docs, path, *clean),
            Fact::Caret(caret) => {
                self.caret_moved(caret, cx, fx);
                self.ask_inlays(cx, fx);
            }
            Fact::Configured(_, diff) => {
                if diff.servers || diff.languages {
                    self.unserved.clear();
                }
                if diff.inlays {
                    self.inlays_switched(fx);
                }
            }
            Fact::Frame => self.lay_docs(cx, fx),
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } if self.hide_hover() => fx.redraw(),
            Fact::Reset(part) => {
                self.asked.forget(*part);
                self.completion_reset(*part, fx);
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let layers = match self.signature_shown() {
            true => Layers::default().with(Layer::Signature),
            false => Layers::default(),
        };
        match self.overloads_shown() {
            true => layers.with(Layer::Overloads),
            false => layers,
        }
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Подсказка о слове.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.hint.hover_deadline.map(|at| (at, HOVER_DEADLINE))
    }

    /// Указатель постоял на слове: вопрос о нём серверу, закончившему скан (C11 шаг 2).
    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if self.hint.hover_deadline.take_if(|at| *at <= now).is_some()
            && let Some(word) = self.hint.hovered_word
        {
            let at = Cursor {
                line: word.line,
                column: word.start,
            };
            self.ask(at, Kind::Info(word), true, fx);
        }
    }

    /// Подсказки у слова и параметров гаснут, вопросы серверам забыты, копии текстов, показа и
    /// курсора забыты (повтор вернёт их); известное о тексте остаётся.
    fn reset_after_panic(&mut self) {
        (self.hint, self.signature) = (Default::default(), None);
        (self.asked, self.latest) = Default::default();
        (self.shown, self.other, self.caret) = (None, None, None);
        self.docs.clear();
        self.completion = Completion::default();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_caret_drops_the_hints_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Hints, Step::Fact("Caret"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Hints, scene: scene, steps: fall).copies_agree();
    }
}
