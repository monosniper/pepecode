//! Разбор текстов: цвета, места свёртки, значки реализаций; сдвигаются за правками до свежего
//! разбора.

pub mod msg;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextChange;
use pepe_lib::lang::syntax::edit_tracking::{shift_colors, shift_folds, shift_interface_names};
use pepe_ui::{
    draw::TextDecorations,
    text::{UiText, t},
};

use crate::{
    config::view::{Language, Languages},
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId, views_from_state,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    system::{FileColors, HighlightRequest, ParseResult, System},
    texts::view::{Decorations, Journal, Text},
};
use msg::{FileColorsRequest, FileLineColors, HighlightingEvent, HighlightingMsg};

#[derive(Default)]
pub struct Highlighting {
    parsed_texts: TrackedMap<ParsedText>,
    requests: BTreeMap<PathBuf, ParseRequest>,
    /// Номер установки грамматик.
    grammar_generation: u64,
    /// Языки, об отказе которых сказано.
    reported_failures: BTreeSet<Language>,
}

/// Известное о тексте `revision` из разбора.
struct ParsedText {
    revision: u64,
    decor: TextDecorations,
}

/// Последняя ревизия, о которой спрошено.
struct ParseRequest {
    revision: u64,
    language: Language,
    is_pending: bool,
}

views_from_state! { Highlighting {
    parsed_texts: ParsedText[path: PathBuf] => { Decorations((ComponentId::Highlighting, path)) }
} }

impl ComputeView<Decorations> for ParsedText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decor.clone()
    }
}

impl ParsedText {
    fn new(revision: u64, parsed: ParseResult) -> Self {
        ParsedText {
            revision,
            decor: TextDecorations {
                syntax_colors: Some(Arc::new(parsed.colors)),
                foldable: Arc::new(parsed.folds),
                interface_names: Arc::new(parsed.interface_names),
                ..TextDecorations::default()
            },
        }
    }

    /// Правки `changes` привели к тексту `revision`: строки ниже правки сдвигаются с ней, текст по
    /// краям - с ним, у вставленного цветов и значков нет.
    fn shift(&mut self, changes: &[TextChange], revision: u64) {
        self.revision = revision;
        if changes.is_empty() {
            return;
        }
        let decor = &mut self.decor;
        if let Some(tints) = &mut decor.syntax_colors {
            let shifted = changes.iter().fold(Vec::clone(tints), |colors, change| {
                shift_colors(&colors, change)
            });
            *tints = Arc::new(shifted);
        }
        decor.foldable = Arc::new(shift_folds(&decor.foldable, changes));
        decor.interface_names = Arc::new(shift_interface_names(&decor.interface_names, changes));
    }
}

fn request_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("colors", path)
}

/// Цвета файла на диске; `known` - прежние: файл тот же - они и есть.
fn file_colors(
    system: &dyn System,
    path: &Path,
    (language, installed): (Language, u64),
    known: Option<FileColors>,
) -> FileColors {
    let stamp = system.stamp(path).ok().flatten();
    if let Some(known) = known.filter(|it| it.colors.is_some() && it.stamp == stamp) {
        return known;
    }
    let read = || {
        if stamp?.1 > language.limit() as u64 {
            return None;
        }
        let text = system.read(path, None).ok()?.0.snapshot();

        system
            .highlight(&HighlightRequest { language, text }, installed)
            .ok()
    };
    let colors = read().map(|parsed| Arc::new(parsed.colors));

    FileColors { stamp, colors }
}

impl Highlighting {
    /// Текст сменился, появился или закрыт: известное сдвигается за правками, разбор - заново.
    fn sync_with_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path);
        let Some((text, language)) = text.and_then(|text| Some((text, text.parsed_as()?))) else {
            return self.forget(path, cx);
        };
        let revision = text.revision();
        if let Some(at) = self.parsed_texts.get(path).map(|known| known.revision)
            && at != revision
        {
            // Журнал той ревизии не помнит: известное стоит как есть до свежего разбора.
            let journal = cx.read::<Journal>(path);
            let changes = journal.and_then(|journal| journal.changes_since(at));
            if let Some(known) = self.parsed_texts.get_mut(path, cx) {
                known.shift(&changes.unwrap_or_default(), revision);
            }
        }
        if self
            .requests
            .get(path)
            .is_none_or(|it| it.revision != revision)
        {
            let asked = ParseRequest {
                revision,
                language,
                is_pending: true,
            };
            self.requests.insert(path.clone(), asked);
            let shown = cx.read::<ShownFiles>(&());
            if !shown.is_some_and(|it| it.shown.iter().flatten().any(|it| it == path)) {
                self.request_parse(path, cx);
            }
            self.prioritize_visible(cx);
        }
    }

    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.requests.remove(path).is_some() {
            cx.cancel(request_slot(path));
        }
        self.parsed_texts.remove(path, cx);
    }

    /// Нынешний текст - разбору, раньше всех спрошенных прежде.
    fn request_parse(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some((asked, text)) = self.requests.get(path).zip(cx.read::<Text>(path)) else {
            return;
        };
        let (revision, installed) = (asked.revision, self.grammar_generation);
        let request = HighlightRequest {
            language: asked.language,
            text: text.snapshot.clone(),
        };
        let parse = Query::new(WorkQueue::Highlight, move |system| {
            system.highlight(&request, installed)
        });
        let file = path.clone();
        cx.query(parse.in_slot(request_slot(path)), move |answer| {
            let path = file.clone();

            HighlightingMsg::Parsed {
                path,
                revision,
                answer,
            }
        });
    }

    /// Показанные тексты, которые ждут разбора, - первыми, текст с фокусом - раньше соседнего.
    fn prioritize_visible(&self, cx: &mut Cx<Self>) {
        let Some(shown) = cx.read::<ShownFiles>(&()) else {
            return;
        };
        let (active, other) = (
            usize::from(shown.right_active),
            usize::from(!shown.right_active),
        );
        for path in [other, active]
            .iter()
            .filter_map(|&side| shown.shown[side].as_ref())
        {
            if self
                .requests
                .get(path)
                .is_some_and(|asked| asked.is_pending)
            {
                self.request_parse(path, cx);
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
        let Some(asked) = self.requests.get_mut(&path) else {
            return;
        };
        if asked.revision == revision {
            asked.is_pending = false;
            // Тот же вопрос мог встать в очередь ещё раз, пока шёл этот разбор.
            cx.cancel(request_slot(&path));
        }
        let parsed = match answer {
            Answer::Cached(parsed) | Answer::Fresh(parsed) => parsed,
            Answer::Failed => {
                return cx.emit(HighlightingEvent::Failed(
                    t(UiText::HighlightStopped).into(),
                ));
            }
        };
        match parsed {
            Ok(parsed) => {
                let journal = cx.read::<Journal>(&path);
                let changes = journal.and_then(|journal| journal.changes_since(revision));
                if let Some((changes, text)) = changes.zip(cx.read::<Text>(&path)) {
                    let mut known = ParsedText::new(revision, parsed);
                    known.shift(&changes, text.revision());
                    self.parsed_texts.insert(path, known, cx);
                }
            }
            Err(error) => {
                if self.reported_failures.insert(asked.language) {
                    cx.emit(HighlightingEvent::Failed(error));
                }
            }
        }
    }

    /// Поставлены грамматики: разобранное без них не в счёт.
    fn restart(&mut self, cx: &mut Cx<Self>) {
        self.grammar_generation += 1;
        self.reported_failures.clear();
        for path in std::mem::take(&mut self.requests).into_keys() {
            cx.cancel(request_slot(&path));
            self.sync_with_text(&path, cx);
        }
    }

    /// Цвета кускам файла: из разбора открытого текста, если куски из него или на диске то же;
    /// иначе - с диска.
    fn color_file(
        &mut self,
        question: FileColorsRequest,
        responder: Responder<Self>,
        cx: &mut Cx<Self>,
    ) {
        let FileColorsRequest { path, from_tabs } = question;
        let language = cx
            .read::<Languages>(&())
            .and_then(|on| on.language_of(&path));
        let Some(language) = language else {
            return cx.answer(responder, Reply::Answered(None));
        };
        let text = cx.read::<Text>(&path);
        let open = text.is_some_and(|text| from_tabs || !text.dirty);
        let known = self.parsed_texts.get(&path).filter(|_| open);
        if let Some(tints) = known.and_then(|known| known.decor.syntax_colors.clone()) {
            return cx.answer(responder, Reply::Answered(Some(tints)));
        }
        let installed = self.grammar_generation;
        let question = format!("{language:?} {installed}");
        let about = DependsOn::File(path.clone());
        let colors = Query::revalidating(
            WorkQueue::Highlight,
            (about, question),
            move |system, known| file_colors(system, &path, (language, installed), known),
        );
        cx.answer_with_query(responder, colors, |answer| match answer {
            Answer::Cached(file) | Answer::Fresh(file) => file.colors,
            Answer::Failed => None,
        });
        self.prioritize_visible(cx);
    }
}

impl Service for Highlighting {
    type Question = FileColorsRequest;
    type Reply = FileLineColors;

    fn question_msg(
        question: FileColorsRequest,
        responder: Responder<Highlighting>,
    ) -> HighlightingMsg {
        HighlightingMsg::Ask(question, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> HighlightingMsg {
        HighlightingMsg::Withdrawn(id)
    }
}

impl Component for Highlighting {
    const ID: ComponentId = ComponentId::Highlighting;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::ShownFiles];
    type Msg = HighlightingMsg;
    type Event = HighlightingEvent;

    fn handle(&mut self, msg: HighlightingMsg, cx: &mut Cx<Self>) {
        match msg {
            HighlightingMsg::Parsed {
                path,
                revision,
                answer,
            } => self.parsed(path, revision, answer, cx),
            HighlightingMsg::Restart => self.restart(cx),
            HighlightingMsg::Ask(question, responder) => self.color_file(question, responder, cx),
            // Ответ дан сразу или передан очереди работ: ждать нечего.
            HighlightingMsg::Withdrawn(_) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => self.sync_with_text(path, cx),
            ViewId::ShownFiles(()) => self.prioritize_visible(cx),
            _ => {}
        }
    }

    /// Известное остаётся, тексты разбираются заново.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Highlighting {
            parsed_texts: std::mem::take(&mut self.parsed_texts),
            grammar_generation: self.grammar_generation,
            ..Highlighting::default()
        };
    }
}
