//! Проверяет, какие нужные программы есть в системе, и, когда какой-то не хватает, предлагает её
//! установить. Окошки показываются по одному; об отменённом до перезапуска больше не спрашивает.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use std::path::Path;

use pepe_lib::editor::tabs::PathForm;

use pepe_lib::{
    lsp::registry::{self, ServerOverride},
    platform::requirements::{
        self, MissingRequirement, first_missing, lacking_grammar, lacking_server,
    },
};
use pepe_ui::text::{Phrase, UiText, shown, t};

use crate::{
    config::view::{Language, ToolCommands},
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId,
        view::WorkRank,
        views_from_state,
        work::{self, Query, RequestSlot, WorkQueue},
    },
    highlighting::msg::HighlightingMsg,
    popup::{
        Popup,
        msg::{PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::{InstallResult, Installable, Requirement},
    texts::view::Text,
};
use msg::{Purpose, RequirementAnswer, RequirementQuestion, RequirementsMsg};
use view::Environment;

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
    /// Грамматика языка открытого текста.
    Grammar(Language),
    /// Команда установки для терминала.
    Terminal(MissingRequirement, String),
}

struct PendingQuestion {
    subject: QuestionSubject,
    /// `None` - вопрос задал сам `Requirements` или спросивший его отменил.
    responder: Option<Responder<Requirements>>,
}

enum Availability {
    /// Проверка окружения ещё не закончилась.
    Unknown,
    Present,
    Missing(MissingRequirement),
}

struct EnvironmentReport(Option<Arc<[Requirement]>>);

pub struct Requirements {
    /// От чего пользователь отказался: до перезапуска об этом не спрашивают.
    declined_requirements: HashSet<MissingRequirement>,
    /// Серверы языков, которые пользователь разрешил установить.
    allowed_servers: HashSet<&'static str>,
    report: TrackedMap<EnvironmentReport>,
    is_check_running: bool,
    /// Для каких настроек серверов и пути `git-lfs` запущена последняя проверка.
    checked_tools: Option<(Arc<[ServerOverride]>, String)>,
    /// Настройки сменились: отчёт относится к прежним, и вопросы ждут нового.
    is_report_outdated: bool,
    /// Вопросы без ответа в порядке прихода.
    pending_questions: VecDeque<PendingQuestion>,
    open_dialog: Option<(MissingRequirement, PendingQuestion)>,
    /// Идущие установки по номеру.
    installations: BTreeMap<u64, (MissingRequirement, PendingQuestion)>,
    install_number: u64,
    /// Номер открытия и язык текста, грамматику которого уже проверили.
    checked_texts: BTreeMap<PathBuf, (u64, Option<Language>)>,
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
            declined_requirements: HashSet::new(),
            allowed_servers: HashSet::new(),
            report: TrackedMap::with_initial([((), EnvironmentReport(None))]),
            is_check_running: false,
            checked_tools: None,
            is_report_outdated: false,
            pending_questions: VecDeque::new(),
            open_dialog: None,
            installations: BTreeMap::new(),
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
                lacking_server(
                    requirements,
                    *language,
                    &tools.servers,
                    &self.allowed_servers,
                )
            }
            QuestionSubject::Grammar(language) => {
                lacking_grammar(requirements, *language).map(|name| MissingRequirement {
                    installable: Installable::Grammar(name),
                    purpose: Purpose::Highlight(language.title()),
                })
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
            (CONFIRM_BUTTON, false, Installable::Server(name)) => {
                self.allowed_servers.insert(name);
                self.pending_questions.push_front(question);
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
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.install(missing_requirement.installable)
        });
        cx.query(
            query.shown(UiText::WorkInstalling, WorkRank::Requested),
            move |answer| RequirementsMsg::Installed(number, answer),
        );
        self.installations
            .insert(number, (missing_requirement, question));
    }

    fn install_finished(
        &mut self,
        number: u64,
        answer: work::Answer<InstallResult>,
        cx: &mut Cx<Self>,
    ) {
        let Some((missing_requirement, question)) = self.installations.remove(&number) else {
            return;
        };
        let result = match answer {
            work::Answer::Cached(result) | work::Answer::Fresh(result) => result,
            work::Answer::Failed => InstallResult::Failed(UiText::InstallerFailed.into()),
        };
        match result {
            InstallResult::Done => {
                self.mark_installed(missing_requirement.installable, cx);
                if let Installable::Grammar(_) = missing_requirement.installable {
                    cx.send(HighlightingMsg::Restart);
                }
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

    /// Сохраняет итог проверки и по нему разбирает вопросы и грамматики открытых текстов.
    fn apply_report(&mut self, answer: work::Answer<Vec<Requirement>>, cx: &mut Cx<Self>) {
        self.is_check_running = false;
        self.is_report_outdated = false;
        if let work::Answer::Cached(requirements) | work::Answer::Fresh(requirements) = answer
            && let Some(report) = self.report.get_mut(&(), cx)
        {
            report.0 = Some(requirements.into());
        }
        for path in cx.ids::<Text>() {
            self.queue_grammar(path, cx);
        }
        self.ask_next(cx);
    }

    /// Ставит в очередь вопрос о грамматике языка текста `path`, если его ещё нет.
    fn queue_grammar(&mut self, path: &PathBuf, cx: &Cx<Self>) {
        let Some(language) = cx.read::<Text>(path).and_then(|text| text.language()) else {
            return;
        };
        let is_same_grammar = |question: &PendingQuestion| match question.subject {
            QuestionSubject::Grammar(asked) => asked == language,
            _ => false,
        };
        let active_questions = self.open_dialog.iter().chain(self.installations.values());
        let mut questions = self
            .pending_questions
            .iter()
            .chain(active_questions.map(|(_, question)| question));
        if !questions.any(is_same_grammar) {
            let subject = QuestionSubject::Grammar(language);
            self.pending_questions.push_back(PendingQuestion {
                subject,
                responder: None,
            });
        }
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
        for (_, question) in self.installations.values_mut() {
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
            ViewId::Text(path) => {
                let text = cx.read::<Text>(path);
                let Some(opening) = text.map(|text| (text.opening_id, text.language())) else {
                    self.checked_texts.remove(path);
                    return;
                };
                if self.checked_texts.get(path) == Some(&opening) {
                    return;
                }
                self.checked_texts.insert(path.clone(), opening);
                if self.requirements().is_some() {
                    self.queue_grammar(path, cx);
                    self.ask_next(cx);
                }
            }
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

    /// Итог проверки, отказы и разрешения сохраняются, а прерванная проверка начинается заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Requirements {
            declined_requirements: std::mem::take(&mut self.declined_requirements),
            allowed_servers: std::mem::take(&mut self.allowed_servers),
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
