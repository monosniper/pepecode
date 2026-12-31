//! Проверяет, какие нужные программы есть в системе, и, когда не хватает той, которую редактор сам
//! поставить не может, спрашивает о ней: пакет системы ставится с паролем администратора, а cargo -
//! самим пользователем. Окошки показываются по одному; об отменённом до перезапуска больше не
//! спрашивает.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    sync::Arc,
};

use std::path::Path;

use pepe_lib::editor::tabs::PathForm;

use pepe_lib::{
    lsp::registry::{self, ServerOverride},
    platform::requirements::{self, MissingRequirement, first_missing, lacking_server},
};
use pepe_ui::text::{Phrase, UiText, shown, t};

use crate::{
    config::view::ToolCommands,
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId,
        view::WorkRank,
        views_from_state,
        work::{self, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::{InstallResult, Installable, Requirement},
};
use msg::{RequirementAnswer, RequirementQuestion, RequirementsMsg};
use view::{Environment, Installations};

const ENVIRONMENT_CHECK: RequestSlot = RequestSlot::new("survey");
const DIALOG_REQUEST: RequestSlot = RequestSlot::new("lack");

/// Кнопки окошка: первая отменяет, вторая устанавливает, а если редактор поставить программу не
/// может, открывает страницу с инструкцией.
const CANCEL_BUTTON: usize = 0;
const CONFIRM_BUTTON: usize = 1;

/// О чём вопрос.
#[derive(Clone, Debug)]
enum QuestionSubject {
    ComponentQuestion(RequirementQuestion),
    /// Команда установки для терминала.
    Terminal(MissingRequirement, String),
}

struct PendingQuestion {
    subject: QuestionSubject,
    /// `None` - спросивший его отменил.
    responder: Option<Responder<Requirements>>,
}

enum Availability {
    /// Проверка окружения ещё не закончилась.
    Unknown,
    Present,
    Missing(MissingRequirement),
}

struct EnvironmentReport(Option<Arc<[Requirement]>>);

/// Идущие установки по номеру.
#[derive(Default)]
struct RunningInstallations(BTreeMap<u64, (MissingRequirement, PendingQuestion)>);

pub struct Requirements {
    /// От чего пользователь отказался: до перезапуска об этом не спрашивают.
    declined_requirements: HashSet<MissingRequirement>,
    report: TrackedMap<EnvironmentReport>,
    is_check_running: bool,
    /// Для каких настроек серверов и пути `git-lfs` запущена последняя проверка.
    checked_tools: Option<(Arc<[ServerOverride]>, String)>,
    /// Настройки сменились: отчёт относится к прежним, и вопросы ждут нового.
    is_report_outdated: bool,
    /// Вопросы без ответа в порядке прихода.
    pending_questions: VecDeque<PendingQuestion>,
    open_dialog: Option<(MissingRequirement, PendingQuestion)>,
    installations: TrackedMap<RunningInstallations>,
    install_number: u64,
}

views_from_state! { Requirements {
    report: EnvironmentReport[id: ()] => { Environment(id) }
    installations: RunningInstallations[id: ()] => { Installations(id) }
} }

impl ComputeView<Installations> for RunningInstallations {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<Installable> {
        let requirements = self.0.values().map(|(requirement, _)| requirement);

        requirements
            .map(|requirement| requirement.installable)
            .collect()
    }
}

impl ComputeView<Environment> for EnvironmentReport {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<Arc<[Requirement]>> {
        self.0.clone()
    }
}

impl Default for Requirements {
    fn default() -> Self {
        Requirements {
            declined_requirements: HashSet::new(),
            report: TrackedMap::with_initial([((), EnvironmentReport(None))]),
            is_check_running: false,
            checked_tools: None,
            is_report_outdated: false,
            pending_questions: VecDeque::new(),
            open_dialog: None,
            installations: TrackedMap::with_initial([((), RunningInstallations::default())]),
            install_number: 0,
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

fn answer_question(
    question: PendingQuestion,
    answer: RequirementAnswer,
    cx: &mut Cx<Requirements>,
) {
    if let Some(responder) = question.responder {
        cx.answer(responder, Reply::Answered(answer));
    }
}

/// Окошко о недостающей программе; `terminal_command` - команда установки, уже скопированная в
/// буфер обмена.
fn dialog(
    missing_requirement: MissingRequirement,
    terminal_command: Option<&str>,
) -> PopupQuestion {
    let (name, text) = missing_requirement.dialog_text(terminal_command);
    let options: &[UiText] = match (terminal_command, missing_requirement.installable) {
        (Some(_), _) => &[UiText::Understood],
        (None, installable) if installable.setup_page().is_some() => {
            &[UiText::Cancel, UiText::OpenLink]
        }
        (None, installable) if !installable.is_installed_by_editor() => &[UiText::Understood],
        (None, _) => &[UiText::Cancel, UiText::Install],
    };
    PopupQuestion {
        title: missing_requirement.title(),
        name,
        text: text.into(),
        options: options
            .iter()
            .map(|&label| QuestionOption::new(t(label)))
            .collect(),
        primary: options.len() - 1,
        cancel: Some(CANCEL_BUTTON),
        ..PopupQuestion::default()
    }
}

/// Окошко о недостающей программе для сценариев: его вид сверяется с настоящим.
#[cfg(test)]
pub(crate) fn question_about(
    missing_requirement: MissingRequirement,
    terminal_command: Option<&str>,
) -> PopupQuestion {
    dialog(missing_requirement, terminal_command)
}

impl Requirements {
    fn requirements(&self) -> Option<&Arc<[Requirement]>> {
        self.report.get(&())?.0.as_ref()
    }

    fn check_availability(&self, subject: &QuestionSubject, cx: &Cx<Self>) -> Availability {
        if let QuestionSubject::Terminal(missing_requirement, _) = subject {
            return Availability::Missing(*missing_requirement);
        }
        let report = self.requirements().filter(|_| !self.is_report_outdated);
        let Some((requirements, tools)) = report.zip(cx.read::<ToolCommands>(&())) else {
            return Availability::Unknown;
        };
        let missing_requirement = match subject {
            QuestionSubject::ComponentQuestion(RequirementQuestion::Programs {
                programs,
                purpose,
            }) => first_missing(requirements, programs, *purpose),
            QuestionSubject::ComponentQuestion(RequirementQuestion::Install {
                program,
                purpose,
            }) => first_missing(requirements, &[program], *purpose),
            QuestionSubject::ComponentQuestion(RequirementQuestion::Server(language)) => {
                lacking_server(requirements, *language, &tools.servers)
            }
            QuestionSubject::Terminal(..) => None,
        };

        missing_requirement.map_or(Availability::Present, Availability::Missing)
    }

    /// Разбирает вопросы по порядку: отвечает сразу, если программа есть или от неё уже отказались,
    /// а для недостающей открывает окошко. Пока окошко открыто, остальные вопросы ждут.
    fn ask_next(&mut self, cx: &mut Cx<Self>) {
        for question in std::mem::take(&mut self.pending_questions) {
            match self.check_availability(&question.subject, cx) {
                Availability::Present => answer_question(question, RequirementAnswer::Present, cx),
                Availability::Missing(missing_requirement)
                    if matches!(
                        question.subject,
                        QuestionSubject::ComponentQuestion(RequirementQuestion::Install { .. })
                    ) =>
                {
                    // Прежний отказ снят: установку попросили сами.
                    self.declined_requirements.remove(&missing_requirement);
                    self.start_installation(missing_requirement, question, cx);
                }
                Availability::Missing(missing_requirement)
                    if self.declined_requirements.contains(&missing_requirement) =>
                {
                    answer_question(question, RequirementAnswer::Declined, cx);
                }
                Availability::Missing(missing_requirement) if self.open_dialog.is_none() => {
                    let terminal_command = match &question.subject {
                        QuestionSubject::Terminal(_, command) => Some(command.as_str()),
                        _ => None,
                    };
                    let request =
                        PopupRequest::Question(dialog(missing_requirement, terminal_command));
                    cx.ask::<Popup>(request, DIALOG_REQUEST, RequirementsMsg::DialogAnswered);
                    self.open_dialog = Some((missing_requirement, question));
                }
                Availability::Unknown | Availability::Missing(_) => {
                    self.pending_questions.push_back(question)
                }
            }
        }
    }

    /// Выполняет выбранное в окошке. После отмены и после команды для терминала о том же до
    /// перезапуска не спрашивают. Окошко, закрытое не пользователем, откроется снова позже.
    fn dialog_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let Some((missing_requirement, question)) = self.open_dialog.take() else {
            return;
        };
        let Reply::Answered(PopupAnswer::Button { option, .. }) = reply else {
            return self.pending_questions.push_front(question);
        };
        let is_terminal = matches!(question.subject, QuestionSubject::Terminal(..));
        match (option, is_terminal, missing_requirement.installable) {
            (CONFIRM_BUTTON, false, installable) if let Some(page) = installable.setup_page() => {
                let query = Query::new(WorkQueue::Programs, move |system| system.open_url(page));
                cx.query(query, RequirementsMsg::Browsed);
                answer_question(question, RequirementAnswer::Declined, cx);
            }
            (CONFIRM_BUTTON, false, _) => {
                self.start_installation(missing_requirement, question, cx);
            }
            _ => {
                self.declined_requirements.insert(missing_requirement);
                answer_question(question, RequirementAnswer::Declined, cx);
            }
        }
        self.ask_next(cx);
    }

    fn start_installation(
        &mut self,
        missing_requirement: MissingRequirement,
        question: PendingQuestion,
        cx: &mut Cx<Self>,
    ) {
        self.install_number += 1;
        let number = self.install_number;
        let query = Query::new(WorkQueue::Installs, move |system| {
            system.install(missing_requirement.installable)
        });
        cx.query(
            query.shown(UiText::WorkInstalling, WorkRank::Requested),
            move |answer| RequirementsMsg::Installed(number, answer),
        );
        if let Some(installations) = self.installations.get_mut(&(), cx) {
            (installations.0).insert(number, (missing_requirement, question));
        }
    }

    fn install_finished(
        &mut self,
        number: u64,
        answer: work::Answer<InstallResult>,
        cx: &mut Cx<Self>,
    ) {
        let finished = (self.installations.get_mut(&(), cx))
            .and_then(|installations| installations.0.remove(&number));
        let Some((missing_requirement, question)) = finished else {
            return;
        };
        let result = match answer {
            work::Answer::Cached(result) | work::Answer::Fresh(result) => result,
            work::Answer::Failed => InstallResult::Failed(UiText::InstallerFailed.into()),
        };
        match result {
            InstallResult::Done => {
                self.mark_installed(missing_requirement.installable, cx);
                answer_question(question, RequirementAnswer::Installed, cx);
            }
            InstallResult::Failed(error) => {
                cx.tell_failure(UiText::Install, error.of(UiText::NotInstalled));
                answer_question(question, RequirementAnswer::Declined, cx);
            }
            InstallResult::Terminal(command) => {
                cx.copy(command.clone());
                self.pending_questions.push_front(PendingQuestion {
                    subject: QuestionSubject::Terminal(missing_requirement, command),
                    responder: question.responder,
                });
            }
        }
        self.ask_next(cx);
    }

    /// Отмечает `installable` найденным сразу и проверяет окружение снова.
    fn mark_installed(&mut self, installable: Installable, cx: &mut Cx<Self>) {
        if let Some(EnvironmentReport(Some(requirements))) = self.report.get_mut(&(), cx) {
            let mut updated_requirements = requirements.to_vec();
            requirements::mark_installed(&mut updated_requirements, installable);
            *requirements = updated_requirements.into();
        }
        self.check(cx);
    }

    /// Запускает проверку окружения, если она ещё не идёт.
    fn check(&mut self, cx: &mut Cx<Self>) {
        let Some(tools) = cx
            .read::<ToolCommands>(&())
            .filter(|_| !self.is_check_running)
        else {
            return;
        };
        self.is_check_running = true;
        let git_lfs = tools.git_lfs.clone();
        self.checked_tools = Some((Arc::clone(&tools.servers), git_lfs.clone()));
        let servers = registry::entries(&tools.servers);
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.check_environment(&git_lfs, &servers)
        });
        let query = query
            .in_slot(ENVIRONMENT_CHECK)
            .shown(UiText::WorkCheckingEnvironment, WorkRank::Requested);
        cx.query(query, RequirementsMsg::CheckResult);
    }

    /// Запущена ли последняя проверка для прежних настроек.
    fn is_check_outdated(&self, cx: &Cx<Self>) -> bool {
        let tools = cx.read::<ToolCommands>(&());

        (self.checked_tools.as_ref()).is_some_and(|(servers, git_lfs)| {
            tools.is_none_or(|tools| tools.servers != *servers || tools.git_lfs != *git_lfs)
        })
    }

    /// Сохраняет итог проверки и по нему разбирает вопросы.
    fn apply_report(&mut self, answer: work::Answer<Vec<Requirement>>, cx: &mut Cx<Self>) {
        self.is_check_running = false;
        self.is_report_outdated = false;
        if let work::Answer::Cached(requirements) | work::Answer::Fresh(requirements) = answer
            && let Some(report) = self.report.get_mut(&(), cx)
        {
            report.0 = Some(requirements.into());
        }
        self.ask_next(cx);
    }

    /// Спросивший отменил вопрос: убирает его из очереди и закрывает его окошко. Начатая установка
    /// продолжается, но ответа никто не получит.
    fn question_withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        let is_withdrawn = |question: &PendingQuestion| {
            question
                .responder
                .as_ref()
                .is_some_and(|responder| responder.id() == id)
        };
        self.pending_questions
            .retain(|question| !is_withdrawn(question));
        let installations = self.installations.get_mut(&(), cx);
        for (_, question) in installations.into_iter().flat_map(|it| it.0.values_mut()) {
            if is_withdrawn(question) {
                question.responder = None;
            }
        }
        if self
            .open_dialog
            .take_if(|(_, question)| is_withdrawn(question))
            .is_some()
        {
            cx.cancel(DIALOG_REQUEST);
            self.ask_next(cx);
        }
    }
}

impl Component for Requirements {
    const ID: ComponentId = ComponentId::Requirements;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Project, ViewTypeId::ToolCommands];
    type Msg = RequirementsMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: RequirementsMsg, cx: &mut Cx<Self>) {
        match msg {
            RequirementsMsg::Ask(question, responder) => {
                self.pending_questions.push_back(PendingQuestion {
                    subject: QuestionSubject::ComponentQuestion(question),
                    responder: Some(responder),
                });
                self.ask_next(cx);
            }
            RequirementsMsg::Withdrawn(id) => self.question_withdrawn(id, cx),
            RequirementsMsg::ShowReport if self.requirements().is_some() => {}
            RequirementsMsg::ShowReport | RequirementsMsg::Recheck => self.check(cx),
            RequirementsMsg::MarkInstalled(installable) => {
                self.mark_installed(installable, cx);
                self.ask_next(cx);
            }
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
                let text = match &requirement.path {
                    Some(path) => PathForm::Full.format(path, Path::new("")),
                    None => requirement.install.clone(),
                };
                cx.tell_done(UiText::Install, Phrase::CopiedText(shown(&text)));
                cx.copy(text);
            }
            RequirementsMsg::CheckResult(answer) => self.apply_report(answer, cx),
            RequirementsMsg::DialogAnswered(reply) => self.dialog_answered(reply, cx),
            RequirementsMsg::Installed(number, answer) => self.install_finished(number, answer, cx),
            RequirementsMsg::Browsed(work::Answer::Fresh(Err(error))) => {
                cx.tell_failure(UiText::Install, error)
            }
            RequirementsMsg::Browsed(work::Answer::Failed) => {
                cx.tell_failure(UiText::Install, UiText::InternalError)
            }
            RequirementsMsg::Browsed(work::Answer::Cached(_) | work::Answer::Fresh(Ok(()))) => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Project(()) if self.requirements().is_none() => self.check(cx),
            // Проверка, идущая или конченная, относится к прежним командам: начинаем новую.
            ViewId::ToolCommands(()) if self.is_check_outdated(cx) => {
                self.is_check_running = false;
                self.is_report_outdated = true;
                self.check(cx);
            }
            _ => {}
        }
    }

    /// Итог проверки и отказы сохраняются, а прерванная проверка начинается заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Requirements {
            declined_requirements: std::mem::take(&mut self.declined_requirements),
            report: std::mem::take(&mut self.report),
            checked_tools: self.checked_tools.take(),
            is_report_outdated: self.is_report_outdated,
            is_check_running: self.is_check_running,
            ..Requirements::default()
        };
        if std::mem::take(&mut self.is_check_running) {
            self.check(cx);
        }
    }
}
