//! Разбор текстов: цвета, места свёртки, знаки реализаций; едут за правками до свежего разбора.

pub mod msg;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextChange;
use pepe_lib::lang::syntax::follow::{shift_colors, shift_contracts, shift_folds};
use pepe_ui::{
    draw::TextDecorations,
    text::{Text as Words, t},
};

use crate::{
    config::view::{Language, Languages},
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId, views_from_state,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    system::{FileColors, ParseResult, Request, System},
    texts::view::{Decorations, Journal, Text},
};
use msg::{FileTint, ParseEvent, ParseMsg, Question};

#[derive(Default)]
pub struct Parse {
    known: TrackedMap<Known>,
    asked: BTreeMap<PathBuf, Asked>,
    /// Номер установки грамматик.
    installed: u64,
    /// Языки, об отказе которых сказано.
    refused: BTreeSet<Language>,
}

/// Известное о тексте `revision` из разбора.
struct Known {
    revision: u64,
    decor: TextDecorations,
}

/// Последняя ревизия, о которой спрошено.
struct Asked {
    revision: u64,
    language: Language,
    waits: bool,
}

views_from_state! { Parse {
    known: Known[path: PathBuf] => { Decorations((ComponentId::Highlighting, path)) }
} }

impl ComputeView<Decorations> for Known {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decor.clone()
    }
}

impl Known {
    fn new(revision: u64, parsed: ParseResult) -> Self {
        Known {
            revision,
            decor: TextDecorations {
                tints: Some(Arc::new(parsed.colors)),
                foldable: Arc::new(parsed.folds),
                contracts: Arc::new(parsed.contracts),
                ..TextDecorations::default()
            },
        }
    }

    /// Правки `changes` привели к тексту `revision`: строки ниже правки едут с ней, текст по
    /// краям - с ним, у вставленного цвета и знаков нет.
    fn shift(&mut self, changes: &[TextChange], revision: u64) {
        self.revision = revision;
        if changes.is_empty() {
            return;
        }
        let decor = &mut self.decor;
        if let Some(tints) = &mut decor.tints {
            let shifted = changes.iter().fold(Vec::clone(tints), |colors, change| {
                shift_colors(&colors, change)
            });
            *tints = Arc::new(shifted);
        }
        decor.foldable = Arc::new(shift_folds(&decor.foldable, changes));
        decor.contracts = Arc::new(shift_contracts(&decor.contracts, changes));
    }
}

fn slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("colors", path)
}

/// Цвета файла на диске; `known` - прежние: файл тот же - они и есть.
fn file_colors(
    world: &dyn System,
    path: &Path,
    (language, installed): (Language, u64),
    known: Option<FileColors>,
) -> FileColors {
    let stamp = world.stamp(path).ok().flatten();
    if let Some(known) = known.filter(|it| it.colors.is_some() && it.stamp == stamp) {
        return known;
    }
    let read = || {
        if stamp?.1 > language.limit() as u64 {
            return None;
        }
        let text = world.read(path, None).ok()?.0.snapshot();

        world.highlight(&Request { language, text }, installed).ok()
    };
    let colors = read().map(|parsed| Arc::new(parsed.colors));

    FileColors { stamp, colors }
}

impl Parse {
    /// Текст сменился, появился или закрыт: известное едет за правками, разбор - заново.
    fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path);
        let Some((text, language)) = text.and_then(|text| Some((text, text.parsed_as()?))) else {
            return self.forget(path, cx);
        };
        let revision = text.revision();
        if let Some(at) = self.known.get(path).map(|known| known.revision)
            && at != revision
        {
            // Журнал той ревизии не помнит: известное стоит как есть до свежего разбора.
            let journal = cx.read::<Journal>(path);
            let changes = journal.and_then(|journal| journal.since(at));
            if let Some(known) = self.known.get_mut(path, cx) {
                known.shift(&changes.unwrap_or_default(), revision);
            }
        }
        if self
            .asked
            .get(path)
            .is_none_or(|it| it.revision != revision)
        {
            let asked = Asked {
                revision,
                language,
                waits: true,
            };
            self.asked.insert(path.clone(), asked);
            let shown = cx.read::<ShownFiles>(&());
            if !shown.is_some_and(|it| it.shown.iter().flatten().any(|it| it == path)) {
                self.ask(path, cx);
            }
            self.raise(cx);
        }
    }

    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.asked.remove(path).is_some() {
            cx.cancel(slot(path));
        }
        self.known.remove(path, cx);
    }

    /// Нынешний текст - разбору, раньше всех спрошенных прежде.
    fn ask(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some((asked, text)) = self.asked.get(path).zip(cx.read::<Text>(path)) else {
            return;
        };
        let (revision, installed) = (asked.revision, self.installed);
        let request = Request {
            language: asked.language,
            text: text.snapshot.clone(),
        };
        let parse = Query::new(WorkQueue::Highlight, move |world| {
            world.highlight(&request, installed)
        });
        let file = path.clone();
        cx.query(parse.in_slot(slot(path)), move |answer| {
            let path = file.clone();

            ParseMsg::Parsed {
                path,
                revision,
                answer,
            }
        });
    }

    /// Показанные тексты, которые ждут разбора, - первыми, текст с клавишами - раньше соседнего.
    fn raise(&self, cx: &mut Cx<Self>) {
        let Some(shown) = cx.read::<ShownFiles>(&()) else {
            return;
        };
        let (active, other) = (usize::from(shown.right), usize::from(!shown.right));
        for path in [other, active]
            .iter()
            .filter_map(|&side| shown.shown[side].as_ref())
        {
            if self.asked.get(path).is_some_and(|asked| asked.waits) {
                self.ask(path, cx);
            }
        }
    }

    fn parsed(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<ParseResult, String>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(asked) = self.asked.get_mut(&path) else {
            return;
        };
        if asked.revision == revision {
            asked.waits = false;
            // Тот же вопрос мог встать в очередь ещё раз, пока шёл этот разбор.
            cx.cancel(slot(&path));
        }
        let parsed = match answer {
            Answer::Cached(parsed) | Answer::Fresh(parsed) => parsed,
            Answer::Failed => {
                return cx.emit(ParseEvent::Failed(t(Words::HighlightStopped).into()));
            }
        };
        match parsed {
            Ok(parsed) => {
                let journal = cx.read::<Journal>(&path);
                let changes = journal.and_then(|journal| journal.since(revision));
                if let Some((changes, text)) = changes.zip(cx.read::<Text>(&path)) {
                    let mut known = Known::new(revision, parsed);
                    known.shift(&changes, text.revision());
                    self.known.insert(path, known, cx);
                }
            }
            Err(error) => {
                if self.refused.insert(asked.language) {
                    cx.emit(ParseEvent::Failed(error));
                }
            }
        }
    }

    /// Поставлены грамматики: разобранное без них не в счёт.
    fn restart(&mut self, cx: &mut Cx<Self>) {
        self.installed += 1;
        self.refused.clear();
        for path in std::mem::take(&mut self.asked).into_keys() {
            cx.cancel(slot(&path));
            self.follow(&path, cx);
        }
    }

    /// Цвета кускам файла: из разбора открытого текста, если куски из него или на диске то же;
    /// иначе - с диска.
    fn tint(&mut self, question: Question, asker: Responder<Self>, cx: &mut Cx<Self>) {
        let Question { path, from_tabs } = question;
        let language = cx.read::<Languages>(&()).and_then(|on| on.of(&path));
        let Some(language) = language else {
            return cx.answer(asker, Reply::Answered(None));
        };
        let text = cx.read::<Text>(&path);
        let open = text.is_some_and(|text| from_tabs || !text.dirty);
        let known = self.known.get(&path).filter(|_| open);
        if let Some(tints) = known.and_then(|known| known.decor.tints.clone()) {
            return cx.answer(asker, Reply::Answered(Some(tints)));
        }
        let installed = self.installed;
        let question = format!("{language:?} {installed}");
        let about = DependsOn::File(path.clone());
        let colors = Query::revalidating(
            WorkQueue::Highlight,
            (about, question),
            move |world, known| file_colors(world, &path, (language, installed), known),
        );
        cx.answer_with_query(asker, colors, |answer| match answer {
            Answer::Cached(file) | Answer::Fresh(file) => file.colors,
            Answer::Failed => None,
        });
        self.raise(cx);
    }
}

impl Service for Parse {
    type Question = Question;
    type Reply = FileTint;

    fn question_msg(question: Question, asker: Responder<Parse>) -> ParseMsg {
        ParseMsg::Ask(question, asker)
    }

    fn withdrawn_msg(id: QuestionId) -> ParseMsg {
        ParseMsg::Withdrawn(id)
    }
}

impl Component for Parse {
    const ID: ComponentId = ComponentId::Highlighting;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::ShownFiles];
    type Msg = ParseMsg;
    type Event = ParseEvent;

    fn handle(&mut self, msg: ParseMsg, cx: &mut Cx<Self>) {
        match msg {
            ParseMsg::Parsed {
                path,
                revision,
                answer,
            } => self.parsed(path, revision, answer, cx),
            ParseMsg::Restart => self.restart(cx),
            ParseMsg::Ask(question, asker) => self.tint(question, asker, cx),
            // Ответ дан сразу или передан полосе: ждать нечего.
            ParseMsg::Withdrawn(_) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.follow(path, cx),
            ViewId::ShownFiles(()) => self.raise(cx),
            _ => {}
        }
    }

    /// Известное остаётся, тексты разбираются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Parse {
            known: std::mem::take(&mut self.known),
            installed: self.installed,
            ..Parse::default()
        };
    }
}
