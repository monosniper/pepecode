//! Состояние языка текста: что известно о тексте открытых файлов, очередь разбора, замечания
//! и свои проверки, подсказка у слова, переходы к определениям, кэш фраз дополнения.

use crate::app::ask::Never;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    time::Instant,
};

use crate::lang::{
    checks::Checks,
    code_nav::Definitions,
    completion::PhraseCache,
    hover::{HoverState, Info, WordSpan},
    problems::{Problem, ProblemLines, Problems, Tip, Underlines},
    syntax::{Colors, Language, Request, pieces},
    text_analysis::TextFacts,
};

#[derive(Debug)]
pub(crate) struct Lang {
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    pub(super) text_facts: HashMap<PathBuf, TextFacts>,
    /// Очередь потока подсветки синтаксиса; `None`, когда поток остановился.
    pub(super) syntax: Option<Sender<Request>>,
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
    pub(crate) fn new(syntax: Sender<Request>, pieces: Sender<pieces::Ask>) -> Self {
        Self {
            text_facts: HashMap::new(),
            syntax: Some(syntax),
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

    /// Потоки подсветки и цветов кусков - новые (поставлены грамматики).
    pub(crate) fn restart_parsing(&mut self, syntax: Sender<Request>, pieces: Sender<pieces::Ask>) {
        (self.syntax, self.pieces) = (Some(syntax), pieces);
    }

    /// Текст - потоку подсветки; `false` - поток завершён паникой (она уже в логе): новые
    /// просьбы не шлются, а прежние цвета и знаки снимаются, иначе разошлись бы с текстом.
    pub(crate) fn parse(&mut self, request: Request) -> bool {
        let Some(syntax) = self.syntax.as_ref() else {
            return true;
        };
        if syntax.send(request).is_ok() {
            return true;
        }
        self.syntax = None;
        self.text_facts.values_mut().for_each(|parsed| {
            parsed.forget_syntax();
        });

        false
    }

    /// Вкладки файла `path` больше нет: всё известное о его тексте забывается. Замечания своих
    /// проверок остаются: они о файле на диске.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.text_facts.remove(path);
        self.defs.hierarchy.forget_file(path);
        self.problems.underlined.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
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
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Закрытый текст: всё известное о нём забыто, замечания сервера о нём сняты.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        if let crate::app::Fact::Closed { path, .. } = fact {
            self.problems_closed(path);
            self.forget_file(path);
            fx.redraw();
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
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
        if !due.is_empty() {
            fx.push(crate::app::Effect::CheckFiles(due));
        }
        if (self.defs.nav_hint.as_ref()).is_some_and(|told| told.until <= now) {
            self.defs.nav_hint = None;
            fx.redraw();
        }
    }

    /// Подсказки у слова, о переходе и параметров гаснут; известное о тексте остаётся.
    fn reset_after_panic(&mut self) {
        self.hint = Default::default();
        (self.defs.nav_hint, self.signature) = (None, None);
    }
}
