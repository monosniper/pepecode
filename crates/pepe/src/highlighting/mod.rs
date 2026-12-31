//! Разбор текстов: подсветка, места свёртки и значки реализаций. После правки они сдвигаются вместе
//! с текстом и стоят так, пока не готов свежий разбор. Здесь же сверяется при запуске набор грамматик:
//! повреждённый восстанавливается в фоне.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextChange;
use pepe_lib::{
    infra::failure::Failure,
    lang::syntax::{
        PreviousParse, SyntaxTree,
        edit_tracking::{
            has_names_on_edited_lines, keeps_lines, shift_colors, shift_folds,
            shift_interface_names,
        },
    },
};
use pepe_ui::{
    draw::TextDecorations,
    text::{Phrase, UiText},
};

use crate::{
    config::view::{Language, LanguageChain, Languages, LanguagesView},
    exec::{
        Component, ComponentId, ComputeView, Cx, Never, QuestionId, Reply, Responder, Service,
        TrackedMap, TrackingReader, ViewId, ViewTypeId,
        view::WorkRank,
        views_from_state,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    system::{FileColors, GrammarFault, HighlightRequest, ParseResult, System},
    texts::view::{Decorations, Journal, Text},
};
use msg::{FileColorsRequest, FileLineColors, GrammarCheck, HighlightingMsg};
use view::{ParsedTree, ParsedTreeView};

const GRAMMAR_CHECK: RequestSlot = RequestSlot::new("grammars");

/// Сколько языков без подсветки названо в сообщении.
const MAX_NAMED_LANGUAGES: usize = 3;

#[derive(Default)]
pub struct Highlighting {
    parsed_texts: TrackedMap<ParsedText>,
    /// Деревья разобранных текстов для других компонентов.
    trees: TrackedMap<ParsedTreeView>,
    requests: BTreeMap<PathBuf, ParseRequest>,
    /// Сколько раз устанавливали грамматики: разбор с прежними не годится.
    grammar_generation: u64,
    /// Языки, об ошибке которых уже сказано в строке статуса.
    reported_failures: BTreeSet<Language>,
    grammar_set: GrammarSet,
    /// Ошибки разбора, которые ждут конца сверки набора.
    held_failures: BTreeMap<Language, Failure>,
}

/// Что известно о наборе грамматик.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum GrammarSet {
    /// Не сверен или цел: об ошибке разбора говорится.
    #[default]
    Whole,
    /// Сверяется или восстанавливается.
    Checking,
    /// Восстановить не вышло, и об этом сказано: ошибки разбора - о том же.
    Broken,
}

/// Что известно о тексте ревизии `revision`: итог разбора, сдвинутый за правками.
struct ParsedText {
    revision: u64,
    decorations: TextDecorations,
    /// Деревья последнего пришедшего разбора: от них считается следующий.
    syntax_tree: Option<Arc<SyntaxTree>>,
}

/// Последний запрос разбора текста.
struct ParseRequest {
    revision: u64,
    languages: LanguageChain,
    is_pending: bool,
}

views_from_state! { Highlighting {
    parsed_texts: ParsedText[path: PathBuf] => {
        Decorations((ComponentId::Highlighting, path)),
    }
    trees: ParsedTreeView[path: PathBuf] => { ParsedTree(path) }
} }

impl ComputeView<Decorations> for ParsedText {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decorations.clone()
    }
}

impl ComputeView<ParsedTree> for ParsedTreeView {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> ParsedTreeView {
        self.clone()
    }
}

impl ParsedText {
    fn new(revision: u64, result: ParseResult) -> Self {
        ParsedText {
            revision,
            decorations: TextDecorations {
                syntax_colors: Some(Arc::new(result.colors)),
                foldable: Arc::new(result.folds),
                interface_names: Arc::new(result.interface_names),
                ..TextDecorations::default()
            },
            syntax_tree: result.syntax_tree,
        }
    }

    /// Сдвигает известное вслед за правками `changes`, которые привели к тексту `revision`. У
    /// вставленного текста цветов и значков нет.
    fn shift(&mut self, changes: &[TextChange], revision: u64) {
        self.revision = revision;
        if changes.is_empty() {
            return;
        }
        let decorations = &mut self.decorations;
        if let Some(line_colors) = &mut decorations.syntax_colors {
            let line_colors = Arc::make_mut(line_colors);
            for change in changes {
                shift_colors(line_colors, change);
            }
        }
        // Набор в строке не двигает ни свёрток, ни имён в других строках: списки всего файла на
        // каждую букву не пересобираются.
        let keeps_lines = keeps_lines(changes);
        if !keeps_lines {
            decorations.foldable = Arc::new(shift_folds(&decorations.foldable, changes));
        }
        let interface_names = &mut decorations.interface_names;
        if !keeps_lines || has_names_on_edited_lines(interface_names, changes) {
            *interface_names = Arc::new(shift_interface_names(interface_names, changes));
        }
    }
}

/// Почему набор не восстановлен: языки без подсветки и причина, а в подробностях - что не так с
/// каждой грамматикой.
fn restore_failure(faults: &[GrammarFault], restoring: Result<(), Failure>) -> Failure {
    let titles: Vec<&str> = (faults.iter())
        .flat_map(|fault| fault.languages.iter().map(|language| language.title()))
        .collect();
    let mut shown_titles = titles[..titles.len().min(MAX_NAMED_LANGUAGES)].join(", ");
    if titles.len() > MAX_NAMED_LANGUAGES {
        let rest = Phrase::AndMore(titles.len() - MAX_NAMED_LANGUAGES);
        shown_titles = format!("{shown_titles} {rest}");
    }
    let reason = restoring.err();
    let details: Vec<String> = (reason.iter())
        .chain(faults.iter().map(|fault| &fault.failure))
        .map(Failure::full_text)
        .collect();
    let reason = reason.map_or_else(|| faults[0].failure.text.clone(), |reason| reason.text);

    Failure::new(reason, details.join("\n")).of(Phrase::HighlightOff(shown_titles.into()))
}

fn request_slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("colors", path)
}

/// Цвета файла на диске. Если файл не изменился с тех пор, как посчитаны `previous`, вернутся они.
fn file_colors(
    system: &dyn System,
    path: &Path,
    (enabled_languages, grammar_generation): (&LanguagesView, u64),
    previous: Option<FileColors>,
) -> FileColors {
    let stamp = system.stamp(path).ok().flatten();
    if let Some(previous) = previous.filter(|it| it.colors.is_some() && it.stamp == stamp) {
        return previous;
    }
    let read = || {
        let limit = enabled_languages.size_limit(path)?;
        if stamp?.len > limit as u64 {
            return None;
        }
        let text = system.read(path, None).ok()?.0.snapshot();
        let request = HighlightRequest {
            languages: enabled_languages.chain_of(path, &text)?,
            text,
            previous: None,
        };

        let is_background = true;

        (system.highlight(&request, grammar_generation, is_background)).ok()
    };
    let colors = read().map(|parsed| Arc::new(parsed.colors));

    FileColors { stamp, colors }
}

impl Highlighting {
    /// Текст появился, сменился или закрыт: известное о нём сдвигается за правками, и запрашивается
    /// новый разбор.
    fn sync_with_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path);
        let Some((text, languages)) = text.and_then(|text| Some((text, text.parsed_as()?))) else {
            return self.forget(path, cx);
        };
        let is_another_language = |request: &ParseRequest| request.languages != *languages;
        if self.requests.get(path).is_some_and(is_another_language) {
            self.forget_tree(path, cx);
        }
        let revision = text.revision();
        if let Some(parsed_revision) = self
            .parsed_texts
            .get(path)
            .map(|parsed_text| parsed_text.revision)
            && parsed_revision != revision
        {
            // Если журнал не помнит эту ревизию, известное остаётся на месте до свежего разбора.
            let journal = cx.read::<Journal>(path);
            let changes = journal.and_then(|journal| journal.changes_since(parsed_revision));
            if let Some(parsed_text) = self.parsed_texts.get_mut(path, cx) {
                parsed_text.shift(&changes.unwrap_or_default(), revision);
            }
        }
        if self
            .requests
            .get(path)
            .is_none_or(|it| it.revision != revision)
        {
            let request = ParseRequest {
                revision,
                languages: languages.clone(),
                is_pending: true,
            };
            self.requests.insert(path.clone(), request);
            let shown_files = cx.read::<ShownFiles>(&());
            if !shown_files.is_some_and(|it| it.pane_of(path).is_some()) {
                self.request_parse(path, cx);
            }
            self.prioritize_visible(cx);
        }
    }

    /// Текст разбирается на другом языке: прежнее дерево не годится, а прежние цвета стоят, пока не
    /// готовы новые.
    fn forget_tree(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.requests.remove(path);
        cx.cancel(request_slot(path));
        self.trees.remove(path, cx);
        if let Some(parsed_text) = self.parsed_texts.get_mut(path, cx) {
            parsed_text.syntax_tree = None;
        }
    }

    fn forget(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if self.requests.remove(path).is_some() {
            cx.cancel(request_slot(path));
        }
        self.parsed_texts.remove(path, cx);
        self.trees.remove(path, cx);
    }

    /// Отдаёт на разбор нынешний текст; он будет разобран раньше запрошенных прежде.
    fn request_parse(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some((parse_request, text)) = self.requests.get(path).zip(cx.read::<Text>(path)) else {
            return;
        };
        let (revision, grammar_generation) = (parse_request.revision, self.grammar_generation);
        let request = HighlightRequest {
            languages: parse_request.languages.clone(),
            text: text.snapshot.clone(),
            previous: self.previous_parse(path, cx),
        };
        let query = Query::new(WorkQueue::Highlight, move |system| {
            system.highlight(&request, grammar_generation, false)
        });
        let requested_path = path.clone();
        cx.query(query.in_slot(request_slot(path)), move |answer| {
            let path = requested_path.clone();

            HighlightingMsg::Parsed {
                path,
                revision,
                answer,
            }
        });
    }

    /// Последний пришедший разбор текста и правки после него; `None` - разбирать целиком.
    fn previous_parse(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<PreviousParse> {
        let syntax_tree = self.parsed_texts.get(path)?.syntax_tree.clone()?;
        let changes = cx
            .read::<Journal>(path)?
            .changes_since(syntax_tree.revision())?;

        Some(PreviousParse {
            changes: changes.iter().map(|change| change.bytes).collect(),
            syntax_tree,
        })
    }

    /// Запрашивает разбор показанных текстов, которые его ждут. Активный разбирается первым,
    /// поэтому запрашивается последним.
    fn prioritize_visible(&self, cx: &mut Cx<Self>) {
        let Some(shown_files) = cx.read::<ShownFiles>(&()) else {
            return;
        };
        for path in shown_files.inactive().chain(shown_files.active()) {
            if self
                .requests
                .get(path)
                .is_some_and(|request| request.is_pending)
            {
                self.request_parse(path, cx);
            }
        }
    }

    fn store_parse_result(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<ParseResult, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let Some(request) = self.requests.get_mut(&path) else {
            return;
        };
        if request.revision == revision {
            request.is_pending = false;
            // Пока шёл этот разбор, тот же запрос мог встать в очередь ещё раз.
            cx.cancel(request_slot(&path));
        }
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => {
                return cx.tell_failure(UiText::HighlightStyle, UiText::HighlightStopped);
            }
        };
        match result {
            Ok(result) => {
                let journal = cx.read::<Journal>(&path);
                let changes = journal.and_then(|journal| journal.changes_since(revision));
                if let Some((changes, text)) = changes.zip(cx.read::<Text>(&path)) {
                    let mut parsed_text = ParsedText::new(revision, result);
                    parsed_text.shift(&changes, text.revision());
                    let tree = ParsedTreeView(parsed_text.syntax_tree.clone());
                    self.trees.insert(path.clone(), tree, cx);
                    self.parsed_texts.insert(path, parsed_text, cx);
                }
            }
            Err(error) => {
                let language = request.languages.main();
                match self.grammar_set {
                    GrammarSet::Whole => self.report_failure(language, error, cx),
                    GrammarSet::Checking => _ = self.held_failures.insert(language, error),
                    GrammarSet::Broken => {}
                }
                if self.trees.get(&path).is_none() {
                    self.trees.insert(path, ParsedTreeView(None), cx);
                }
            }
        }
    }

    /// Говорит об ошибке разбора языка один раз.
    fn report_failure(&mut self, language: Language, error: Failure, cx: &mut Cx<Self>) {
        if self.reported_failures.insert(language) {
            cx.tell_failure(UiText::HighlightStyle, error);
        }
    }

    /// Сверяет набор грамматик, а с `is_restoring` перед этим восстанавливает его.
    fn check_grammars(&mut self, is_restoring: bool, cx: &mut Cx<Self>) {
        self.grammar_set = GrammarSet::Checking;
        let query = Query::new(WorkQueue::Programs, move |system| {
            let restoring = is_restoring.then(|| system.restore_grammars());

            GrammarCheck {
                faults: system.grammar_faults(),
                restoring,
            }
        });
        let query = query.in_slot(GRAMMAR_CHECK);
        let query = match is_restoring {
            true => query.shown(UiText::WorkRestoringGrammars, WorkRank::Background),
            false => query,
        };
        cx.query(query, HighlightingMsg::GrammarsChecked);
    }

    /// Повреждённый набор восстанавливается один раз. Если это не помогло, об этом говорит одно
    /// сообщение, а языки негодных грамматик остаются без подсветки.
    fn grammars_checked(
        &mut self,
        GrammarCheck { faults, restoring }: GrammarCheck,
        cx: &mut Cx<Self>,
    ) {
        let held_failures = std::mem::take(&mut self.held_failures);
        match restoring {
            None if faults.is_empty() => {
                self.grammar_set = GrammarSet::Whole;
                for (language, error) in held_failures {
                    self.report_failure(language, error, cx);
                }
            }
            None => self.check_grammars(true, cx),
            Some(restoring) => {
                self.grammar_set = match faults.is_empty() {
                    true => GrammarSet::Whole,
                    false => GrammarSet::Broken,
                };
                self.restart(cx);
                match faults.is_empty() {
                    true => log!("набор грамматик восстановлен"),
                    false => cx.tell_failure(
                        UiText::WorkRestoringGrammars,
                        restore_failure(&faults, restoring),
                    ),
                }
            }
        }
    }

    /// Грамматики сменились: все тексты разбираются заново.
    fn restart(&mut self, cx: &mut Cx<Self>) {
        self.grammar_generation += 1;
        self.reported_failures.clear();
        for path in std::mem::take(&mut self.requests).into_keys() {
            cx.cancel(request_slot(&path));
            // Деревья прежней грамматики новой не годятся.
            self.trees.remove(&path, cx);
            if let Some(parsed_text) = self.parsed_texts.get_mut(&path, cx) {
                parsed_text.syntax_tree = None;
            }
            self.sync_with_text(&path, cx);
        }
    }

    /// Отвечает цветами файла, куски которого показаны вне его вкладки. Если куски взяты из
    /// открытого текста или текст совпадает с диском, цвета берутся из его разбора, иначе читаются
    /// с диска.
    fn color_file(
        &mut self,
        question: FileColorsRequest,
        responder: Responder<Self>,
        cx: &mut Cx<Self>,
    ) {
        let FileColorsRequest {
            path,
            from_tabs,
            text: other_text,
        } = question;
        let enabled_languages = cx.read::<Languages>(&());
        let enabled_languages = enabled_languages.filter(|it| it.size_limit(&path).is_some());
        let Some(enabled_languages) = enabled_languages.cloned() else {
            return cx.answer(responder, Reply::Answered(None));
        };
        let grammar_generation = self.grammar_generation;
        if let Some(text) = other_text {
            let Some(languages) = enabled_languages.chain_of(&path, &text) else {
                return cx.answer(responder, Reply::Answered(None));
            };
            let limit = languages.main().limit();
            let request = HighlightRequest {
                languages,
                text,
                previous: None,
            };
            // Сбой грамматики покажет вкладка: здесь его сказать некому.
            let is_background = true;
            let colors = Query::new(WorkQueue::Highlight, move |system| {
                let is_small = request.text.len_bytes() <= limit;
                let parsed = is_small
                    .then(|| {
                        system
                            .highlight(&request, grammar_generation, is_background)
                            .ok()
                    })
                    .flatten();

                parsed.map(|parsed| Arc::new(parsed.colors))
            });
            return cx.answer_with_query(responder, colors, |answer| match answer {
                Answer::Cached(colors) | Answer::Fresh(colors) => colors,
                Answer::Failed => None,
            });
        }
        let text = cx.read::<Text>(&path);
        let is_same_content = text.is_some_and(|text| from_tabs || !text.is_dirty);
        let parsed_text = self.parsed_texts.get(&path).filter(|_| is_same_content);
        if let Some(line_colors) =
            parsed_text.and_then(|parsed_text| parsed_text.decorations.syntax_colors.clone())
        {
            return cx.answer(responder, Reply::Answered(Some(line_colors)));
        }
        let query_key = format!("{enabled_languages:?} {grammar_generation}");
        let dependency = DependsOn::File(path.clone());
        let colors = Query::revalidating(
            WorkQueue::Highlight,
            (dependency, query_key),
            move |system, previous| {
                file_colors(
                    system,
                    &path,
                    (&enabled_languages, grammar_generation),
                    previous,
                )
            },
        );
        cx.answer_with_query(responder, colors, |answer| match answer {
            Answer::Cached(file_colors) | Answer::Fresh(file_colors) => file_colors.colors,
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
    type Event = Never;

    fn handle(&mut self, msg: HighlightingMsg, cx: &mut Cx<Self>) {
        match msg {
            HighlightingMsg::Parsed {
                path,
                revision,
                answer,
            } => self.store_parse_result(path, revision, answer, cx),
            HighlightingMsg::CheckGrammars => self.check_grammars(false, cx),
            HighlightingMsg::GrammarsChecked(answer) => {
                let check = match answer {
                    Answer::Cached(check) | Answer::Fresh(check) => check,
                    Answer::Failed => GrammarCheck::default(),
                };
                self.grammars_checked(check, cx);
            }
            HighlightingMsg::Ask(question, responder) => self.color_file(question, responder, cx),
            // Ответ уже дан или его даст очередь работ, поэтому отменять нечего.
            HighlightingMsg::Withdrawn(_) => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => self.sync_with_text(path, cx),
            ViewId::ShownFiles(()) => self.prioritize_visible(cx),
            _ => {}
        }
    }

    /// Известное остаётся, а тексты разбираются заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Highlighting {
            parsed_texts: std::mem::take(&mut self.parsed_texts),
            trees: std::mem::take(&mut self.trees),
            grammar_generation: self.grammar_generation,
            grammar_set: self.grammar_set,
            ..Highlighting::default()
        };
        if self.grammar_set == GrammarSet::Checking {
            self.check_grammars(false, cx);
        }
    }
}
