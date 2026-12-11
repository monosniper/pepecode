//! Стартовый экран и недавние проекты: сообщения компоненту сеанса - выбор строки клавишами
//! и нажатием, открытие и забывание недавнего, диалог выбора папки, места закрытых файлов.

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use crate::app::{Cx, Event, Fx, ProjectEvent, WindowOp};
use crate::{
    chrome::{busy::msg::BackgroundWork, busy::msg::BusyMsg},
    editor::Panes,
    files::Files,
    infra::util::{STATE, read_regular},
    paint,
    project::{
        Recent,
        msg::Resume,
        recent,
        session::{Session, resume, session_name},
    },
};

/// Поток чтения прошлого сеанса в трассе.
const SESSION_THREAD: &str = "чтение сеанса";
/// Поток системного диалога выбора папки.
const CHOOSE_THREAD: &str = "фоновая работа";

/// Сообщение компоненту сеанса.
#[derive(Debug)]
pub(crate) enum Project {
    /// Прочитать список недавних проектов.
    Recall,
    /// Список недавних прочитан: каталог и его подпись.
    Recent(Vec<(PathBuf, String)>),
    /// Действие клавиши на стартовом экране; `fit` - сколько строк недавних видно, `repeat` -
    /// удержание.
    WelcomeKey {
        act: Option<Act>,
        repeat: bool,
        fit: usize,
    },
    /// Нажатие на стартовом экране по месту `target`.
    WelcomeClick(paint::Target),
    /// Показать системный диалог выбора папки.
    Choose,
    /// Ответ диалога выбора папки; `open` - проект в окне уже открыт.
    Chosen { chosen: Option<PathBuf>, open: bool },
    /// Выход: окно и сеанс пишутся сразу, окно закрывается.
    Exit,
    /// Поток чтения прочитал прошлый сеанс.
    Read(Box<Resume>),
    /// Поток записи окна и сеанса кончил.
    Kept,
    /// Поток записи недавних кончил.
    RecentKept,
    /// Сохранённое после сбоя.
    Rescue(crate::project::rescue::Rescue),
    /// Кнопка проекта в заголовке, указатель у точки окна `at`: меню проекта под заголовком.
    Menu { at: (f64, f64) },
    /// Правая кнопка на недавнем проекте `index` стартового экрана у точки окна `at`.
    RecentMenu { index: usize, at: (f64, f64) },
    /// Ответ меню проекта или недавнего.
    Answered(crate::app::ask::Ticket, crate::app::Answer),
}

impl crate::app::ask::Message for Project {
    fn answered(ticket: crate::app::ask::Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(Project::Answered(ticket, answer))
    }
}

impl Session {
    pub(super) fn receive(&mut self, message: Project, cx: &Cx, fx: &mut Fx<Session>) {
        match message {
            Project::Recall => {
                let state = self.state.clone();
                let job = move || {
                    let home = crate::platform::home().unwrap_or_default();
                    let recent = recent(state.as_deref()).into_iter();
                    let recent = recent.filter(|path| path.is_dir());
                    let recent = recent.map(|path| {
                        let label = crate::infra::dirs::shorten_home(&path, &home);

                        (path, label)
                    });
                    Project::Recent(recent.collect())
                };
                fx.background("список недавних", job, Project::Recent(Vec::new()));
            }
            Project::Recent(recent) => {
                self.recent = recent;
                fx.redraw();
            }
            Project::WelcomeKey { act, repeat, fit } => self.welcome_key(act, repeat, fit, cx, fx),
            Project::WelcomeClick(target) => self.welcome_click(target, cx, fx),
            Project::Choose => {
                if std::mem::replace(&mut self.choosing, true) {
                    return;
                }
                let (work, by) = (BackgroundWork::Choosing, fx.by());
                fx.to(BusyMsg::Begin { work, by });
                fx.legacy_background(CHOOSE_THREAD, || {
                    Event::Project(ProjectEvent::Chosen(crate::platform::choose_folder()))
                });
            }
            Project::Chosen { chosen, open } => {
                self.choosing = false;
                let (work, by) = (BackgroundWork::Choosing, fx.by());
                fx.to(BusyMsg::End { work, by });
                match chosen {
                    Some(root) if !open => self.switch(root, cx, fx),
                    Some(root) => fx.window(WindowOp::Launch {
                        root,
                        base: None,
                        label: None,
                    }),
                    None => {}
                }
            }
            Project::Rescue(message) => self.rescued(message, fx),
            // С окружением доставки - у `Session::handle`.
            Project::Menu { .. }
            | Project::RecentMenu { .. }
            | Project::Answered(..)
            | Project::Exit
            | Project::Read(_)
            | Project::Kept
            | Project::RecentKept => {}
        }
    }
}

impl Session {
    /// Клавиша на стартовом экране: стрелки двигают выбор по видимым строкам (их `fit`),
    /// Enter открывает выбранное, Delete убирает выбранный проект из недавних (`repeat` -
    /// удержание, не убирает).
    fn welcome_key(
        &mut self,
        act: Option<Act>,
        repeat: bool,
        fit: usize,
        cx: &Cx,
        fx: &mut Fx<Session>,
    ) {
        // Окно могли уменьшить: выбор остаётся на видимой строке.
        let last = self.recent.len().min(fit);
        self.picked = self.picked.min(last);
        let shape = (last + 1, last + 1);
        match act {
            _ if let Some(picked) =
                crate::editor::keys::pick(act, self.picked, shape, true, |_| false) =>
            {
                self.picked = picked
            }
            Some(Act::ListAccept) => return self.accept(cx, fx),
            Some(Act::RecentForget) if !repeat => return self.forget_picked(fx),
            _ => return,
        }
        fx.redraw();
    }

    /// Нажатие на стартовом экране открывает строку под указателем, крестик строки убирает
    /// проект из недавних.
    fn welcome_click(&mut self, target: paint::Target, cx: &Cx, fx: &mut Fx<Session>) {
        let row = match target {
            paint::Target::Welcome(paint::WelcomeSpot::Open) => 0,
            paint::Target::Welcome(paint::WelcomeSpot::Recent(index)) => index + 1,
            paint::Target::Welcome(paint::WelcomeSpot::Forget(index)) => {
                if let Some((root, _)) = self.recent.get(index) {
                    self.forget(&root.clone(), Path::new(""), fx);
                }
                return;
            }
            _ => return,
        };
        if row <= self.recent.len() {
            self.picked = row;
            self.accept(cx, fx);
        }
    }

    /// Убирает из недавних проект выбранной строки стартового экрана.
    fn forget_picked(&mut self, fx: &mut Fx<Session>) {
        let picked = self.picked.checked_sub(1);
        if let Some((root, _)) = picked.and_then(|index| self.recent.get(index)) {
            self.forget(&root.clone(), Path::new(""), fx);
        }
    }

    /// Открывает выбранную строку стартового экрана: первая - диалог выбора папки,
    /// остальные - недавние проекты.
    fn accept(&mut self, cx: &Cx, fx: &mut Fx<Session>) {
        match self.picked.checked_sub(1) {
            Some(index) => self.switch(self.recent[index].0.clone(), cx, fx),
            None => self.receive(Project::Choose, cx, fx),
        }
    }

    /// Открыт проект `root`: он встаёт первым в недавних, ищется сохранённое после сбоя,
    /// читается прошлый сеанс (не в окне просмотра ветки; поток упал - сеанс пустой). Тот же
    /// корень (повтор после сброса) - ничего.
    pub(super) fn opened(&mut self, root: &Path, fx: &mut Fx<Session>) {
        if self.root == root {
            return;
        }
        self.root = root.to_owned();
        self.recall_rescued(fx);
        self.rewrite_recent(Recent::Promote(root.to_owned()), fx);
        let Some(state) = (self.state.as_ref()).filter(|_| !self.review) else {
            return;
        };
        let session = state.join("sessions").join(session_name(root));
        let (root, lost) = (root.to_owned(), resume(root.to_owned(), &[]));
        let job = move || {
            let text = read_regular(&session, STATE).unwrap_or_default();
            Project::Read(Box::new(resume(root, &text)))
        };
        fx.background(SESSION_THREAD, job, Project::Read(Box::new(lost)));
    }

    /// Убирает проект `root` из списка недавних - единственная точка (крестик строки,
    /// Delete, пункт меню). Открытый проект `current` не убирается, папка не трогается, файл
    /// списка пишется сразу. Выбор стартового экрана и меню проекта встаёт на соседнюю строку.
    pub(super) fn forget(&mut self, root: &Path, current: &Path, fx: &mut Fx<Session>) {
        let Some(index) = self.recent.iter().position(|(path, _)| path == root) else {
            return;
        };
        if root == current {
            return;
        }
        self.recent.remove(index);
        // Строка 0 стартового экрана - "Открыть папку", проекты - с первой.
        if self.picked > index + 1 {
            self.picked -= 1;
        }
        self.picked = self.picked.min(self.recent.len());
        self.reload_menus(fx);
        self.rewrite_recent(Recent::Forget(root.to_owned()), fx);
        fx.redraw();
    }
}

/// На месте редактора стартовый экран: нет ни проекта, ни открытых файлов.
pub(crate) fn is_welcome(files: &Files, panes: &Panes) -> bool {
    !files.has_project() && panes.is_empty()
}
