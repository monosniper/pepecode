//! Эффекты: что обработчик компонента просит сделать после себя - другому компоненту или
//! окну - и их исполнение.

use std::path::PathBuf;

use super::{App, Proxy, component::Effects, component::isolated};
use crate::{search::prompt::Hit, search::prompt::PromptKind, vcs::git::Blames};

/// Фоновая работа: получает очередь событий окна.
pub(crate) type Job = Box<dyn FnOnce(Proxy) + Send>;

/// Просьба обработчика компонента.
pub(crate) enum Effect {
    /// Нужен кадр.
    Redraw,
    /// Запустить фоновый поток с этим именем.
    Spawn(&'static str, Job),
    /// Сообщение в строке статуса: обычное, об ошибке, о сделанном.
    Notice(String),
    Fail(String),
    Done(String),
    /// Фоновой работе в строке статуса.
    Busy(crate::chrome::busy::Work),
    /// Спросить языковой сервер о слове под указателем.
    AskHover(crate::lang::hover::WordSpan),
    /// Проверить файлы после затихшего набора.
    CheckFiles(Vec<PathBuf>),
    /// Искать по проекту набранное в окошке.
    Grep,
    /// Тексты стенограмм дописаны: подсветка, предпросмотр и проверка заново.
    Retext(Vec<PathBuf>),
    /// Пауза набора кончилась: текст файла - языковому серверу.
    SendText(PathBuf),
    /// Прочитать каталог дерева.
    ListDir(PathBuf),
    /// Проверить, не пора ли записать состояние окна и сеанса.
    Keep,
    /// У проекта есть git: нет программы - окошко нехватки.
    NeedGit,
    /// Открытая строка ввода одного из этих видов пересобирает свой список.
    RefreshPrompt(&'static [PromptKind]),
    /// Ветки origin сменились: открытый выбор ветки показывает их, выбор остаётся на той же.
    BranchesChanged,
    /// Всё на диске могло смениться (переключена ветка): ответы устарели, дерево и вкладки
    /// сверяются.
    Resync,
    /// Открыть каталог в новом окне редактора: ревизия сравнения и подпись просмотра.
    Launch(PathBuf, Option<String>, Option<String>),
    /// Открыть вкладкой файл; нет файла - создать его с этим текстом.
    Load(PathBuf, Option<String>),
    /// Дописать текст во вкладку стенограммы.
    Transcribe(PathBuf, String),
    /// Сверить вкладку файла с диском.
    Recheck(PathBuf),
    /// Открыть проект в этом окне.
    SwitchProject(PathBuf),
    /// Открытое меню проекта - вслед за списком недавних.
    ReloadProjectMenu,
    /// Найдено сохранённое после сбоя: вопрос, восстановить ли.
    AskRescued(Vec<crate::project::rescue_files::RescuedFile>),
    /// Открыть восстановленные файлы: открытые вкладки получают свой текст сразу.
    OpenRescued(Vec<PathBuf>),
    /// Восстановленный текст файла - во вкладку вместо прочитанного.
    PutRescued(PathBuf, String),
    /// Список в панель файлов с фокусом клавиш.
    Listed(Vec<Hit>),
    /// Авторов строк файла спросили: вопрос, номер текста, показана ли вкладка.
    BlameAsked(PathBuf, u64, u64, bool),
    /// Ответ git об авторах строк файла на вопрос.
    Blamed(PathBuf, u64, Blames),
    /// Показанной вкладке нужны авторы строк, если их нет.
    BlameShown,
    /// Строки файла, изменённые от ревизии просмотра; `true` - курсор только что открытого
    /// файла встаёт на первую.
    ChangedLines(PathBuf, Vec<usize>, bool),
}

impl App {
    /// Исполняет один эффект; возвращает эффекты, которые вызвал он сам.
    pub(super) fn execute(&mut self, effect: Effect) -> Effects {
        match effect {
            Effect::Redraw => self.redraw(),
            Effect::Spawn(name, job) => {
                let proxy = self.proxy.clone();
                crate::infra::guard::spawn(name, move || job(proxy));
            }
            Effect::Notice(notice) => self.show_notice(notice),
            Effect::Fail(notice) => self.fail(notice),
            Effect::Done(notice) => self.done(notice),
            Effect::Busy(work) => return self.deliver(|app| &mut app.busy, work),
            Effect::AskHover(word) => self.ask_info(word),
            Effect::CheckFiles(paths) => self.check_due(paths),
            Effect::Grep => self.grep_due(),
            Effect::Retext(paths) => {
                for path in paths {
                    if let Some(index) = self.tabs.index_of(&path) {
                        self.text_changed(index);
                    }
                }
            }
            Effect::SendText(path) => self.send_after_pause(&path),
            Effect::ListDir(dir) => self.list(dir, false),
            Effect::Keep => self.keep(crate::project::session::SaveTiming::Later),
            Effect::NeedGit => self.need_git(),
            Effect::RefreshPrompt(asks) => {
                if self.find.asking(asks) {
                    self.refresh();
                }
            }
            Effect::BranchesChanged => self.branches_changed(),
            Effect::Resync => {
                self.outdate_all();
                self.sync();
            }
            Effect::Launch(root, base, label) => {
                let proxy = self.proxy.clone();
                crate::infra::guard::spawn("запуск окна", move || {
                    crate::project::launch(proxy, root, base, label)
                });
            }
            Effect::SwitchProject(root) => self.switch_project(root),
            Effect::AskRescued(found) => self.ask_rescued(found),
            Effect::OpenRescued(paths) => {
                for path in paths {
                    match self.tabs.index_of(&path) {
                        Some(_) => {
                            let take = crate::project::rescue::Rescue::Take(path);
                            self.project(crate::project::welcome::Project::Rescue(take));
                        }
                        None => self.open_file(path),
                    }
                }
            }
            Effect::PutRescued(path, text) => self.put_rescued(&path, text),
            Effect::ReloadProjectMenu => self.reload_project_menu(),
            Effect::Load(path, template) => self.load(path, template),
            Effect::Transcribe(script, text) => self.transcribe(&script, text),
            Effect::Recheck(path) => {
                if let Some(index) = self.tabs.index_of(&path) {
                    self.recheck(index);
                }
            }
            Effect::Listed(hits) => {
                self.offer(hits);
                self.focus(true);
                self.redraw();
            }
            Effect::BlameAsked(path, asked, revision, shown) => {
                let done = isolated(&mut self.lang, |lang, _| {
                    lang.blame_asked(path, asked, revision, shown)
                });
                return self.settle(done);
            }
            Effect::Blamed(path, asked, lines) => {
                let Some(index) = self.tabs.index_of(&path) else {
                    return Effects::default();
                };
                let buffer = self.tabs[index].buffer();
                let done = isolated(&mut self.lang, |lang, fx| {
                    if lang.blamed(asked, lines, buffer) {
                        fx.redraw();
                    }
                });
                return self.settle(done);
            }
            Effect::BlameShown => self.blame_shown(),
            Effect::ChangedLines(path, lines, first) => self.changed_lines(path, lines, first),
        }

        Effects::default()
    }
}
