//! Состояние языка текста: копии открытых текстов, что известно о них, разбор у потоков
//! подсветки, замечания и свои проверки, подсказка у слова, переходы к определениям, кэш фраз
//! дополнения; вход - сообщения и факты.

use crate::app::ask::{Message, Never, Ticket};
use crate::app::{Cx, Fact, Fx};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    time::Instant,
};

use crate::editor::texts::msg::{Caret, CaretCause, Held};
use crate::lang::signature::Call;
use crate::lang::{
    checks::{Checks, Target},
    code_nav::Definitions,
    completion::PhraseCache,
    hover::{HoverState, Info, WordSpan},
    problems::{Problem, ProblemLines, Problems, Tip, Underlines},
    semantic_tokens::Token,
    syntax::{Colors, Language, ParseResult, pieces},
    text_analysis::TextFacts,
};

/// Сообщение `Lang`: ответы о тексте файла с номером.
#[derive(Debug)]
pub(crate) enum LangMsg {
    /// Цвета от своего потока подсветки либо текст ошибки.
    Highlighted(PathBuf, u64, Result<ParseResult, String>),
    /// Семантические токены от `Servers`.
    Tokens(PathBuf, u64, Vec<Token>),
}

impl Message for LangMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
    }
}

#[derive(Debug)]
pub(crate) struct Lang {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    pub(super) docs: HashMap<PathBuf, Held>,
    /// Показанные тексты - копия `Shown`: с клавишами и в другой панели.
    pub(super) shown: (Option<PathBuf>, Option<PathBuf>),
    /// Номер текста, который разбирает поток подсветки файла: следующий разбор - после ответа.
    pub(super) asked: HashMap<PathBuf, u64>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    pub(super) text_facts: HashMap<PathBuf, TextFacts>,
    /// Очередь потока цветов файлов без вкладки для кусков их кода.
    pub(super) pieces: Sender<pieces::Ask>,
    /// Замечания своих проверок и очередь проверок.
    pub(super) checks: Checks,
    /// Замечания от серверов и своих проверок, сведённые и подчёркнутые.
    pub(super) problems: Problems,
    /// Подсказка у слова под указателем: когда показать и что показано.
    pub(super) hint: HoverState,
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    pub(super) defs: Definitions,
    /// Кэш фраз дополнения.
    pub(super) phrasing: PhraseCache,
    /// Подсказка параметров у курсора.
    pub(super) signature: Option<crate::lang::signature::SignatureAnchor>,
    /// Структура открытых файлов от серверов: хлебные крошки.
    pub(super) symbols: HashMap<PathBuf, crate::lang::crumbs::FileSymbols>,
}

impl Lang {
    pub(crate) fn new(pieces: Sender<pieces::Ask>) -> Self {
        Self {
            docs: HashMap::new(),
            shown: (None, None),
            asked: HashMap::new(),
            text_facts: HashMap::new(),
            pieces,
            checks: Checks::default(),
            problems: Problems::default(),
            hint: HoverState::default(),
            defs: Definitions::default(),
            phrasing: PhraseCache::default(),
            signature: None,
            symbols: HashMap::new(),
        }
    }

    /// Что известно о тексте файла `path`.
    pub(crate) fn text_facts(&self, path: &Path) -> Option<&TextFacts> {
        self.text_facts.get(path)
    }

    /// Запись о тексте файла `path` для правки своей части; записи нет - она заводится.
    pub(super) fn text_facts_entry(&mut self, path: PathBuf) -> &mut TextFacts {
        self.text_facts.entry(path).or_default()
    }

    /// Цвета файла `path` на языке `language` для кусков его кода вне файла: из подсветки
    /// вкладки, если куски из её текста (`tab`), иначе файл с диска уходит на разбор в фон и
    /// цвета приходят событием `FileColored`.
    pub(crate) fn file_colors(
        &self,
        path: &Path,
        language: Language,
        tab: bool,
    ) -> Option<Arc<Colors>> {
        let known = (self.text_facts(path).filter(|_| tab)).and_then(|facts| facts.plain.clone());
        if known.is_none() {
            // Поток закрыт - редактор закрывается: цвета никому не нужны.
            let _ = self.pieces.send((path.to_owned(), language));
        }

        known
    }

    /// Подчёркивания замечаний и их начала в тексте файла `path`.
    pub(crate) fn underlined(&self, path: &Path) -> Option<&(Underlines, ProblemLines)> {
        self.problems.underlined.get(path)
    }

    /// Файлы с замечаниями для отметок в дереве.
    pub(crate) fn flagged(&self) -> Arc<Vec<(PathBuf, bool)>> {
        Arc::clone(&self.problems.flagged)
    }

    /// Текст замечания под указателем.
    pub(crate) fn problem_tip(&self) -> Option<&Tip> {
        self.problems.tip.as_ref()
    }

    pub(crate) fn hide_problem_tip(&mut self) {
        self.problems.tip = None;
    }

    /// Ссылка под указателем с Ctrl: файл и слово.
    pub(crate) fn link(&self) -> Option<(&PathBuf, WordSpan)> {
        self.defs.link.as_ref().map(|(file, word)| (file, *word))
    }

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

    /// Проект сменился: замечания своих проверок и отметки проверенного забываются.
    pub(crate) fn forget_checks(&mut self) {
        self.checks.checked.clear();
        self.checks.seen.clear();
    }

    /// Проверки сменились: их замечания соберутся заново.
    pub(crate) fn forget_checked(&mut self) {
        self.checks.checked.clear();
    }

    /// Файл `path` переехал: замечания проверок прежнего пути снимаются.
    pub(crate) fn forget_checked_file(&mut self, path: &Path) {
        self.checks.checked.remove(path);
    }

    /// Файлы, о типах которых известно от серверов.
    pub(crate) fn declared_files(&self) -> Vec<PathBuf> {
        self.defs.hierarchy.files.keys().cloned().collect()
    }

    /// Сервер с номером запуска `id` остановлен: вопросы об иерархии типов без ответа
    /// забываются, отдаются файлы его замечаний.
    pub(crate) fn forget_server(&mut self, id: u64) -> HashMap<PathBuf, Vec<Problem>> {
        self.defs.hierarchy.forget_unanswered();
        self.problems.served.remove(&id).unwrap_or_default()
    }

    /// Все серверы остановлены: их замечания и иерархия типов забываются.
    pub(crate) fn unserve_all(&mut self) {
        self.defs.hierarchy = Default::default();
        self.problems.served.clear();
    }

    /// Подсказки в коде включены или выключены: известные забываются.
    pub(crate) fn forget_inlays(&mut self) {
        for known in self.text_facts.values_mut() {
            known.inlays = crate::lang::inlays::Inlays::default();
        }
    }

    /// Поставлены грамматики: поток цветов кусков - новый `pieces`, подсветка готовит
    /// грамматики заново, тексты подсвечиваются снова.
    pub(crate) fn restart(&mut self, pieces: Sender<pieces::Ask>, fx: &mut Fx<Self>) {
        self.pieces = pieces;
        crate::lang::syntax::forget_grammars();
        self.asked.clear();
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        for path in paths {
            self.highlight(&path, fx);
        }
    }

    /// Вкладки файла `path` больше нет: копия и всё известное о его тексте забываются.
    /// Замечания своих проверок остаются: они о файле на диске.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.asked.remove(path);
        self.text_facts.remove(path);
        self.defs.hierarchy.forget_file(path);
        self.problems.underlined.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
    }
}

impl Lang {
    /// Курсор показанного текста сменился: видна подсказка параметров его файла - вопрос
    /// серверу заново (не при прокрутке: курсор на месте); набор - дополнение и знак вызова
    /// языка текста, стирание - открытое дополнение сужается.
    fn caret_moved(&self, caret: &Caret, fx: &mut Fx<Self>) {
        let signed = (self.signature.as_ref()).is_some_and(|shown| shown.file == caret.path);
        let moved = signed && !matches!(caret.cause, CaretCause::Scroll);
        let typed = match &caret.cause {
            CaretCause::Typed(typed) => Some(typed.clone()),
            _ => None,
        };
        let language = (self.docs.get(&caret.path)).and_then(|held| held.doc.language);
        let call = typed.clone().flatten().filter(|_| language.is_some());
        if moved || call.is_some() {
            // мост: Т9а
            fx.legacy("подсказка параметров", move |app| {
                if moved {
                    app.ask_signature(Call::Moved);
                }
                if let Some(call) = call {
                    app.signature_typed(&call);
                }
            });
        }
        if let Some(typed) = typed {
            // мост: Т9б
            fx.legacy("дополнение", move |app| {
                app.complete(typed.as_deref())
            });
        }
    }
}

/// Имя срока в трассе.
const HOVER_DEADLINE: &str = "подсказка у слова";
/// Имя срока в трассе.
const CHECK_DEADLINE: &str = "проверка";
/// Имя срока в трассе.
const NAV_HINT_DEADLINE: &str = "подсказка о переходе";

impl crate::app::Component for Lang {
    const PART: crate::app::Part = crate::app::Part::Lang;
    type Msg = LangMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            LangMsg::Highlighted(path, revision, colored) => {
                self.colored(path, revision, colored, fx);
            }
            LangMsg::Tokens(path, revision, tokens) => self.tokens(path, revision, tokens, fx),
        }
    }

    /// Копии текстов и показа; закрытый текст: всё известное о нём забыто, замечания сервера о
    /// нём сняты; сменились включённые языки - разбор заново.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => self.taken(doc, cx, fx),
            Fact::Edited { doc, changes } => self.edited(doc, changes, cx, fx),
            Fact::Resynced(state) => self.resynced(state, cx, fx),
            Fact::Closed { path, .. } => {
                self.problems_closed(path);
                self.forget_file(path);
                fx.redraw();
            }
            Fact::Shown { path, other, .. } => self.shown = (path.clone(), other.clone()),
            // Записанный файл проверяется, когда набор затихнет.
            Fact::Saved { path, clean, .. } => {
                if let Some(held) = self.docs.get_mut(path) {
                    held.mark(!clean);
                }
                self.check_soon(&cx.settings.checks, path, cx.now);
            }
            Fact::Caret(caret) => self.caret_moved(caret, fx),
            // Клавиша гасит подсказки у слова, о замечании и о переходе.
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } => {
                self.hide_problem_tip();
                if self.hide_hover() | self.hide_nav_hint() {
                    fx.redraw();
                }
            }
            Fact::Configured(settings, diff) if diff.languages => {
                self.relanguage(&settings.languages, fx);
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

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Подсказка о слове, проверка после набора, конец подсказки о переходе.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let hover = self.hint.hover_deadline.map(|at| (at, HOVER_DEADLINE));
        let checks = self.checks.due.values().map(|&at| (at, CHECK_DEADLINE));
        let told = (self.defs.nav_hint.as_ref()).map(|told| (told.until, NAV_HINT_DEADLINE));

        hover
            .into_iter()
            .chain(checks)
            .chain(told)
            .min_by_key(|&(at, _)| at)
    }

    fn on_deadline(&mut self, now: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        if self.hint.hover_deadline.take_if(|at| *at <= now).is_some()
            && let Some(word) = self.hint.hovered_word
        {
            fx.push(crate::app::Effect::AskHover(word));
        }
        let (due, _) = self.checks.take_due(now);
        let targets: Vec<Target> = (due.into_iter())
            .filter_map(|path| {
                let doc = &self.docs.get(&path)?.doc;
                let text = doc.dirty.then(|| doc.snapshot.clone());

                Some(Target { path, text })
            })
            .collect();
        if !targets.is_empty() {
            // мост: Т10
            fx.legacy("проверка", move |app| {
                app.run_checks(targets, false)
            });
        }
        if (self.defs.nav_hint.as_ref()).is_some_and(|told| told.until <= now) {
            self.defs.nav_hint = None;
            fx.redraw();
        }
    }

    /// Подсказки у слова, о переходе и параметров гаснут, копии текстов и разборы забыты
    /// (`Resynced` вернёт копии, тексты разберутся заново); известное о тексте остаётся.
    fn reset_after_panic(&mut self) {
        self.hint = Default::default();
        (self.defs.nav_hint, self.signature) = (None, None);
        self.docs.clear();
        self.asked.clear();
    }
}
