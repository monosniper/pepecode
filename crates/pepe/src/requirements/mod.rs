//! Вопросы о программах, которых не хватает, когда они нужны, и проверка окружения: вопросы по
//! одному в порядке прихода, установка, команда для терминала. Отменённое для того же действия
//! до перезапуска не спрашивается.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use pepe_lib::{
    lsp::registry,
    platform::requirements::{
        self, CLAUDE_SETUP, MissingRequirement, lacking, lacking_grammar, lacking_server,
    },
};
use pepe_ui::text::{Phrase, UiText, t};

use crate::{
    config::view::{Language, ToolCommands},
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId,
        view::WorkIndicator,
        views_from_state,
        work::{self, Query, RequestSlot, WorkQueue},
    },
    highlighting::msg::HighlightingMsg,
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    status::msg::StatusMsg,
    system::{InstallResult, Installable, Requirement},
    texts::view::Text,
};
use msg::{Purpose, RequirementAnswer, RequirementQuestion, RequirementsMsg};
use view::Environment;

const ENVIRONMENT_CHECK: RequestSlot = RequestSlot::new("survey");
const DIALOG_REQUEST: RequestSlot = RequestSlot::new("lack");

/// Варианты окошка: отмена и установка, у Claude Code - ссылка.
const CANCEL_BUTTON: usize = 0;
const CONFIRM_BUTTON: usize = 1;

/// О чём вопрос.
#[derive(Clone, Debug)]
enum QuestionSubject {
    ComponentQuestion(RequirementQuestion),
    /// Грамматика языка открытого текста.
    Grammar(Language),
    /// Команда установки для терминала.
    Terminal(MissingRequirement, String),
}

/// Вопрос и кому ответ; `None` - вопрос свой или спросивший его отменил.
struct PendingQuestion {
    subject: QuestionSubject,
    responder: Option<Responder<Requirements>>,
}

enum Availability {
    /// Проверки ещё нет.
    Unknown,
    Present,
    Lack(MissingRequirement),
}

struct EnvironmentReport(Option<Arc<[Requirement]>>);

pub struct Requirements {
    /// Отменённые до перезапуска.
    declined: HashSet<MissingRequirement>,
    /// Серверы языков, которые разрешено ставить.
    allowed: HashSet<&'static str>,
    report: TrackedMap<EnvironmentReport>,
    check_running: bool,
    /// Ждущие вопросы в порядке прихода.
    pending: VecDeque<PendingQuestion>,
    /// Открытое окошко.
    open_dialog: Option<(MissingRequirement, PendingQuestion)>,
    /// Идущие установки по номеру.
    installing: BTreeMap<u64, (MissingRequirement, PendingQuestion)>,
    install_number: u64,
    /// Открытия текстов, грамматика которых уже проверена.
    checked_texts: BTreeMap<PathBuf, u64>,
}

views_from_state! { Requirements {
    report: EnvironmentReport[id: ()] => { Environment(id) }
} }

impl ComputeView<Environment> for EnvironmentReport {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<Arc<[Requirement]>> {
        self.0.clone()
    }
}

impl Default for Requirements {
    fn default() -> Self {
        Requirements {
            declined: HashSet::new(),
            allowed: HashSet::new(),
            report: TrackedMap::with_initial([((), EnvironmentReport(None))]),
            check_running: false,
            pending: VecDeque::new(),
            open_dialog: None,
            installing: BTreeMap::new(),
            install_number: 0,
            checked_texts: BTreeMap::new(),
        }
    }
}

impl Service for Requirements {
    type Question = RequirementQuestion;
    type Reply = RequirementAnswer;

    fn question_msg(
        question: RequirementQuestion,
        responder: Responder<Requirements>,
    ) -> RequirementsMsg {
        RequirementsMsg::Ask(question, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> RequirementsMsg {
        RequirementsMsg::Withdrawn(id)
    }
}

fn answer(wait: PendingQuestion, answer: RequirementAnswer, cx: &mut Cx<Requirements>) {
    if let Some(responder) = wait.responder {
        cx.answer(responder, Reply::Answered(answer));
    }
}

/// Окошко о недостающей программе; `terminal` - команда, которая уже скопирована для терминала.
fn dialog(lack: MissingRequirement, terminal: Option<&str>) -> PopupQuestion {
    let (name, text) = lack.dialog_text(terminal);
    let options: &[UiText] = match (terminal, lack.missing) {
        (Some(_), _) => &[UiText::Understood],
        (None, Installable::Claude) => &[UiText::Cancel, UiText::OpenLink],
        (None, _) => &[UiText::Cancel, UiText::Install],
    };
    PopupQuestion {
        title: lack.title(),
        name,
        text: text.into(),
        options: options
            .iter()
            .map(|&it| QuestionOption::new(t(it)))
            .collect(),
        primary: options.len() - 1,
        cancel: Some(CANCEL_BUTTON),
        ..PopupQuestion::default()
    }
}

impl Requirements {
    fn requirements(&self) -> Option<&Arc<[Requirement]>> {
        self.report.get(&())?.0.as_ref()
    }

    fn check_availability(&self, ask: &QuestionSubject, cx: &Cx<Self>) -> Availability {
        if let QuestionSubject::Terminal(lack, _) = ask {
            return Availability::Lack(*lack);
        }
        let Some((requirements, tools)) = self.requirements().zip(cx.read::<ToolCommands>(&()))
        else {
            return Availability::Unknown;
        };
        let lack = match ask {
            QuestionSubject::ComponentQuestion(RequirementQuestion::Programs {
                programs,
                purpose,
            }) => lacking(requirements, programs, *purpose, &tools.claude),
            QuestionSubject::ComponentQuestion(RequirementQuestion::Server(language)) => {
                lacking_server(requirements, *language, &tools.servers, &self.allowed)
            }
            QuestionSubject::Grammar(language) => {
                lacking_grammar(requirements, *language).map(|name| MissingRequirement {
                    missing: Installable::Grammar(name),
                    purpose: Purpose::Highlight(language.title()),
                })
            }
            QuestionSubject::Terminal(..) => None,
        };

        lack.map_or(Availability::Present, Availability::Lack)
    }

    /// Ждущие вопросы по порядку: отменённое - отказ, ничего не недостаёт - ответ, недостаёт -
    /// окошко, одно за раз.
    fn ask_next(&mut self, cx: &mut Cx<Self>) {
        for wait in std::mem::take(&mut self.pending) {
            match self.check_availability(&wait.subject, cx) {
                Availability::Present => answer(wait, RequirementAnswer::Present, cx),
                Availability::Lack(lack) if self.declined.contains(&lack) => {
                    answer(wait, RequirementAnswer::Declined, cx);
                }
                Availability::Lack(lack) if self.open_dialog.is_none() => {
                    let terminal = match &wait.subject {
                        QuestionSubject::Terminal(_, command) => Some(command.as_str()),
                        _ => None,
                    };
                    let window = PopupRequest::Question(dialog(lack, terminal));
                    cx.ask::<Popup>(window, DIALOG_REQUEST, RequirementsMsg::DialogAnswered);
                    self.open_dialog = Some((lack, wait));
                }
                Availability::Unknown | Availability::Lack(_) => self.pending.push_back(wait),
            }
        }
    }

    /// Ответ окошка: отмена и команда для терминала то же до перезапуска не спрашивают.
    /// Отменённое не нами окошко встанет со следующим поводом.
    fn dialog_answered(&mut self, said: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let Some((lack, wait)) = self.open_dialog.take() else {
            return;
        };
        let Reply::Answered(PopupAnswer::Button { option, .. }) = said else {
            return self.pending.push_front(wait);
        };
        let terminal = matches!(wait.subject, QuestionSubject::Terminal(..));
        match (option, terminal, lack.missing) {
            (CONFIRM_BUTTON, false, Installable::Claude) => {
                let browse =
                    Query::new(WorkQueue::Programs, |system| system.open_url(CLAUDE_SETUP));
                cx.query(browse, RequirementsMsg::Browsed);
                answer(wait, RequirementAnswer::Declined, cx);
            }
            (CONFIRM_BUTTON, false, Installable::Server(name)) => {
                self.allowed.insert(name);
                self.pending.push_front(wait);
            }
            (CONFIRM_BUTTON, false, missing) => {
                self.install_number += 1;
                let number = self.install_number;
                let install =
                    Query::new(WorkQueue::Programs, move |system| system.install(missing));
                cx.query(install.indicator(WorkIndicator::Installing), move |done| {
                    RequirementsMsg::Installed(number, done)
                });
                self.installing.insert(number, (lack, wait));
            }
            _ => {
                self.declined.insert(lack);
                answer(wait, RequirementAnswer::Declined, cx);
            }
        }
        self.ask_next(cx);
    }

    fn installed(&mut self, number: u64, done: work::Answer<InstallResult>, cx: &mut Cx<Self>) {
        let Some((lack, wait)) = self.installing.remove(&number) else {
            return;
        };
        let done = match done {
            work::Answer::Cached(done) | work::Answer::Fresh(done) => done,
            work::Answer::Failed => InstallResult::Failed(t(UiText::InstallerFailed).into()),
        };
        match done {
            InstallResult::Done => {
                if let Some(EnvironmentReport(Some(requirements))) = self.report.get_mut(&(), cx) {
                    let mut now = requirements.to_vec();
                    requirements::mark_installed(&mut now, lack.missing);
                    *requirements = now.into();
                }
                self.check(cx);
                if let Installable::Grammar(_) = lack.missing {
                    cx.send(HighlightingMsg::Restart);
                }
                answer(wait, RequirementAnswer::Installed, cx);
            }
            InstallResult::Failed(error) => {
                let failed = Phrase::NotInstalledBecause(&error).to_string();
                cx.send(StatusMsg::Fail(failed));
                answer(wait, RequirementAnswer::Declined, cx);
            }
            InstallResult::Terminal(command) => {
                cx.copy(command.clone());
                self.pending.push_front(PendingQuestion {
                    subject: QuestionSubject::Terminal(lack, command),
                    responder: wait.responder,
                });
            }
        }
        self.ask_next(cx);
    }

    /// Проверка окружения; уже идёт - второй нет.
    fn check(&mut self, cx: &mut Cx<Self>) {
        let Some(tools) = cx.read::<ToolCommands>(&()).filter(|_| !self.check_running) else {
            return;
        };
        self.check_running = true;
        let (claude, servers) = (tools.claude.clone(), registry::entries(&tools.servers));
        let survey = Query::new(WorkQueue::Programs, move |system| {
            system.check_environment(&claude, &servers)
        });
        let survey = survey
            .in_slot(ENVIRONMENT_CHECK)
            .indicator(WorkIndicator::CheckingEnvironment);
        cx.query(survey, RequirementsMsg::CheckResult);
    }

    /// Итог проверки: по нему спрашиваются ждущие и грамматики открытых текстов.
    fn apply_report(&mut self, done: work::Answer<Vec<Requirement>>, cx: &mut Cx<Self>) {
        self.check_running = false;
        if let work::Answer::Cached(requirements) | work::Answer::Fresh(requirements) = done
            && let Some(survey) = self.report.get_mut(&(), cx)
        {
            survey.0 = Some(requirements.into());
        }
        for path in cx.ids::<Text>() {
            self.queue_grammar(path, cx);
        }
        self.ask_next(cx);
    }

    /// Грамматика языка текста `path` - в очередь, если о ней ещё не спрошено.
    fn queue_grammar(&mut self, path: &PathBuf, cx: &Cx<Self>) {
        let Some(language) = cx.read::<Text>(path).and_then(|text| text.language) else {
            return;
        };
        let asked = |wait: &PendingQuestion| matches!(wait.subject, QuestionSubject::Grammar(known) if known == language);
        let shown = self.open_dialog.iter().chain(self.installing.values());
        let mut waits = self.pending.iter().chain(shown.map(|(_, wait)| wait));
        if !waits.any(asked) {
            let ask = QuestionSubject::Grammar(language);
            self.pending.push_back(PendingQuestion {
                subject: ask,
                responder: None,
            });
        }
    }

    /// Спросивший отменил вопрос: ждущий забыт, его окошко закрыто; установка идёт, ответ её
    /// некому.
    fn withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        let its = |wait: &PendingQuestion| {
            wait.responder
                .as_ref()
                .is_some_and(|responder| responder.id() == id)
        };
        self.pending.retain(|wait| !its(wait));
        for (_, wait) in self.installing.values_mut() {
            if its(wait) {
                wait.responder = None;
            }
        }
        if self.open_dialog.take_if(|(_, wait)| its(wait)).is_some() {
            cx.cancel(DIALOG_REQUEST);
            self.ask_next(cx);
        }
    }
}

impl Component for Requirements {
    const ID: ComponentId = ComponentId::Requirements;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::ToolCommands,
        ViewTypeId::Text,
    ];
    type Msg = RequirementsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: RequirementsMsg, cx: &mut Cx<Self>) {
        match msg {
            RequirementsMsg::Ask(question, responder) => {
                self.pending.push_back(PendingQuestion {
                    subject: QuestionSubject::ComponentQuestion(question),
                    responder: Some(responder),
                });
                self.ask_next(cx);
            }
            RequirementsMsg::Withdrawn(id) => self.withdrawn(id, cx),
            RequirementsMsg::ShowReport if self.requirements().is_some() => {}
            RequirementsMsg::ShowReport | RequirementsMsg::Recheck => self.check(cx),
            RequirementsMsg::Row(row) => {
                let rows = view::requirement_rows(
                    self.requirements().map(|requirements| &requirements[..]),
                );
                match rows.get(row).map(|row| row.action) {
                    Some(view::RequirementRowAction::Recheck) => self.check(cx),
                    Some(view::RequirementRowAction::Copy(requirement)) => {
                        self.handle(RequirementsMsg::Copy(requirement), cx)
                    }
                    _ => {}
                }
            }
            RequirementsMsg::Copy(row) => {
                let Some(requirement) = self
                    .requirements()
                    .and_then(|requirements| requirements.get(row))
                else {
                    return;
                };
                let text = match &requirement.found {
                    Some(path) => path.display().to_string(),
                    None => requirement.install.clone(),
                };
                cx.send(StatusMsg::Done(Phrase::CopiedText(&text).to_string()));
                cx.copy(text);
            }
            RequirementsMsg::CheckResult(done) => self.apply_report(done, cx),
            RequirementsMsg::DialogAnswered(said) => self.dialog_answered(said, cx),
            RequirementsMsg::Installed(number, done) => self.installed(number, done, cx),
            RequirementsMsg::Browsed(work::Answer::Fresh(Err(error))) => {
                cx.send(StatusMsg::Fail(error))
            }
            RequirementsMsg::Browsed(_) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => {
                let opened = cx.read::<Text>(path).map(|text| text.opened);
                let Some(opened) = opened else {
                    self.checked_texts.remove(path);
                    return;
                };
                if self.checked_texts.insert(path.clone(), opened) != Some(opened)
                    && self.requirements().is_some()
                {
                    self.queue_grammar(path, cx);
                    self.ask_next(cx);
                }
            }
            ViewId::Project(()) if self.requirements().is_none() => self.check(cx),
            // Начатая проверка - о прежних командах.
            ViewId::ToolCommands(()) if self.check_running => {
                self.check_running = false;
                self.check(cx);
            }
            _ => {}
        }
    }

    /// Итог проверки, отменённое и разрешённое остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Requirements {
            declined: std::mem::take(&mut self.declined),
            allowed: std::mem::take(&mut self.allowed),
            report: std::mem::take(&mut self.report),
            ..Requirements::default()
        };
    }
}
