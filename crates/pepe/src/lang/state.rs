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
    code_nav::Defs,
    completion::Phrasing,
    hover::{Hint, Info, Word},
    problems::{Problem, Problems, Starts, Tip, Underlines},
    syntax::Request,
    text_analysis::Known,
};

pub(crate) struct Lang {
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    pub(super) known: HashMap<PathBuf, Known>,
    /// Очередь потока подсветки синтаксиса; `None`, когда поток остановился.
    pub(super) syntax: Option<Sender<Request>>,
    /// Замечания своих проверок и очередь проверок.
    pub(super) checks: Checks,
    /// Замечания от серверов и своих проверок, сведённые и подчёркнутые.
    pub(super) problems: Problems,
    /// Подсказка у слова под указателем: когда показать, что показано и кэш ответов.
    pub(super) hint: Hint,
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    pub(super) defs: Defs,
    /// Кэш фраз дополнения.
    pub(super) phrasing: Phrasing,
    /// Подсказка параметров у курсора.
    pub(super) signature: Option<crate::lang::signature::Shown>,
    /// Структура открытых файлов от серверов: хлебные крошки.
    pub(super) symbols: HashMap<PathBuf, crate::lang::crumbs::Known>,
}

impl Lang {
    pub(crate) fn new(syntax: Sender<Request>) -> Self {
        Self {
            known: HashMap::new(),
            syntax: Some(syntax),
            checks: Checks::default(),
            problems: Problems::default(),
            hint: Hint::default(),
            defs: Defs::default(),
            phrasing: Phrasing::default(),
            signature: None,
            symbols: HashMap::new(),
        }
    }

    /// Что известно о тексте файла `path`.
    pub(crate) fn known(&self, path: &Path) -> Option<&Known> {
        self.known.get(path)
    }

    /// Запись о тексте файла `path` для правки своей части (авторы строк, изменённые строки,
    /// масштаб картинки предпросмотра); записи нет - `None`.
    pub(crate) fn known_mut(&mut self, path: &Path) -> Option<&mut Known> {
        self.known.get_mut(path)
    }

    /// Запись о тексте файла `path` для правки своей части; записи нет - она заводится.
    pub(crate) fn known_entry(&mut self, path: PathBuf) -> &mut Known {
        self.known.entry(path).or_default()
    }

    /// Подчёркивания замечаний и их начала в тексте файла `path`.
    pub(crate) fn underlined(&self, path: &Path) -> Option<&(Underlines, Starts)> {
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
    pub(crate) fn link(&self) -> Option<(&PathBuf, Word)> {
        self.defs.link.as_ref().map(|(file, word)| (file, *word))
    }

    /// Показанная подсказка о слове.
    pub(crate) fn hint_info(&self) -> Option<&Info> {
        self.hint.info.as_ref()
    }

    /// Слово подсказки: показанной или ещё ждущей своей задержки.
    pub(crate) fn hint_word(&self) -> Option<Word> {
        (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.lingering)
    }

    /// Срок подсказки о слове.
    pub(crate) fn linger_at(&self) -> Option<Instant> {
        self.hint.linger_at
    }

    /// Срок подсказки о слове наступил к `now`: он снимается.
    pub(crate) fn linger_due(&mut self, now: Instant) -> bool {
        self.hint.linger_at.take_if(|at| *at <= now).is_some()
    }

    /// Файлы, проверки которых созрели к `now`, и ближайший оставшийся срок.
    pub(crate) fn ripe_checks(&mut self, now: Instant) -> (Vec<PathBuf>, Option<Instant>) {
        self.checks.ripe(now)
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

    /// Сервер с номером запуска `id` остановлен: вопросы об интерфейсах без ответа забываются,
    /// отдаются файлы его замечаний.
    pub(crate) fn unserve(&mut self, id: u64) -> HashMap<PathBuf, Vec<Problem>> {
        self.defs.parents.retain(|_, parent| parent.is_some());
        self.problems.served.remove(&id).unwrap_or_default()
    }

    /// Все серверы остановлены: их замечания и сведения о методах забываются.
    pub(crate) fn unserve_all(&mut self) {
        self.defs.parents.retain(|_, parent| parent.is_some());
        self.defs.declared.clear();
        self.problems.served.clear();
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
        self.known.remove(path);
        self.defs.parents.retain(|(file, _), _| file != path);
        self.hint.infos.retain(|(file, ..), _| file != path);
        self.problems.underlined.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
    }
}
