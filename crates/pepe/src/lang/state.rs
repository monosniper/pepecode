//! Состояние языка текста: что известно о тексте открытых файлов, очередь разбора, замечания
//! и свои проверки, подсказка у слова, переходы к определениям, кэш фраз дополнения.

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

    /// Запись о тексте файла `path` для правки своей части (авторы строк, изменённые строки,
    /// масштаб картинки предпросмотра); записи нет - `None`.
    pub(crate) fn known_mut(&mut self, path: &Path) -> Option<&mut TextFacts> {
        self.text_facts.get_mut(path)
    }

    /// Запись о тексте файла `path` для правки своей части; записи нет - она заводится.
    pub(crate) fn text_facts_entry(&mut self, path: PathBuf) -> &mut TextFacts {
        self.text_facts.entry(path).or_default()
    }

    /// Цвета файла `path` на языке `language` для кусков его кода вне файла: открытого во
    /// вкладке - из её подсветки, иначе файл уходит на разбор в фон и цвета приходят событием
    /// `FileColored`.
    pub(crate) fn file_colors(&self, path: &Path, language: Language) -> Option<Arc<Colors>> {
        let known = self.text_facts(path).and_then(|facts| facts.plain.clone());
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

    /// Файлы, о методах которых известно от серверов.
    pub(crate) fn declared_files(&self) -> Vec<PathBuf> {
        self.defs.declared.keys().cloned().collect()
    }

    /// Сервер с номером запуска `id` остановлен: вопросы о родителях и наследниках без ответа
    /// забываются, отдаются файлы его замечаний.
    pub(crate) fn forget_server(&mut self, id: u64) -> HashMap<PathBuf, Vec<Problem>> {
        self.forget_unanswered();
        self.problems.served.remove(&id).unwrap_or_default()
    }

    /// Все серверы остановлены: их замечания и сведения о методах забываются.
    pub(crate) fn unserve_all(&mut self) {
        self.forget_unanswered();
        self.defs.declared.clear();
        self.problems.served.clear();
    }

    /// Вопросы о родителях и наследниках, на которые нет ответа, забываются: их зададут снова.
    fn forget_unanswered(&mut self) {
        self.defs.parents.retain(|_, parent| parent.is_some());
        self.defs.heirs.retain(|_, heirs| heirs.is_some());
    }

    /// Серверы забыли файл `file`: их замечания о нём снимаются.
    pub(crate) fn unserve_file(&mut self, file: &Path) {
        for served in self.problems.served.values_mut() {
            served.remove(file);
        }
    }

    /// Вкладки файла `path` больше нет: всё известное о его тексте забывается. Замечания своих
    /// проверок остаются: они о файле на диске.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.text_facts.remove(path);
        self.defs.parents.retain(|(file, _), _| file != path);
        self.defs.heirs.retain(|(file, _), _| file != path);
        self.problems.underlined.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
    }
}

impl crate::app::Component for Lang {
    fn name(&self) -> &'static str {
        "lang"
    }

    /// Подсказка о слове, проверка после набора, конец подсказки о переходе.
    fn next_deadline(&self) -> Option<Instant> {
        let told = self.defs.nav_hint.as_ref().map(|told| told.until);

        (self.hint.hover_deadline.into_iter())
            .chain(self.checks.due.values().copied())
            .chain(told)
            .min()
    }

    fn on_deadline(&mut self, now: Instant, fx: &mut crate::app::Effects) {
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
    fn reset_after_panic(&mut self, fx: &mut crate::app::Effects) {
        self.hint = Default::default();
        (self.defs.nav_hint, self.signature) = (None, None);
        fx.redraw();
    }
}
