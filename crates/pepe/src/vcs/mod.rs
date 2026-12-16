//! Git в окне редактора: чья строка под курсором, ветки и их переключение, окно просмотра
//! ветки и запроса на слияние с его изменёнными файлами и строками. Внешние программы
//! запускаются в фоновых потоках и не живут дольше отведённого срока.

mod handle;
mod lines;
pub(crate) mod msg;
mod status;
pub(crate) mod view;

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Instant};

use pepe_ui::git_status::GitStatuses;

use crate::text::{Text, t};
use crate::{
    app::{
        Fact, Fx,
        ask::{Pending, Ticket},
    },
    chrome::{
        busy::msg::{BackgroundWork, BusyMsg},
        need::{
            Need,
            msg::{NeedAnswer, NeedMsg},
        },
        notice::msg::NoticeMsg,
    },
    editor::texts::msg::Held,
    files::disk::msg::DiskEventBatch,
    infra::{
        answers::{Key, Shared},
        guard::NOTICE,
        process::LOCAL,
    },
    search::prompt::{
        Prompt,
        msg::{Hit, PromptKind, PromptMsg},
    },
};
use msg::{VcsEvent, VcsMsg};
use pepe_lib::platform::needs::Purpose;
use pepe_lib::vcs::{branch_review::NETWORK, git, status::of_letter};

impl Vcs {
    /// Изменились файлы `files` (`None` - что угодно, и сам git): ответы о них устаревают.
    pub(crate) fn stale(&self, files: Option<&[std::path::PathBuf]>) {
        let mut answers = self.answers.lock();
        match files {
            Some(files) => files.iter().for_each(|file| answers.changed(file)),
            None => answers.clear(),
        }
    }

    /// У проекта есть git: есть ли программа - вопрос `Need`, один раз на проект.
    fn need_git(&mut self, fx: &mut Fx<Vcs>) {
        if self.need_asked {
            return;
        }
        self.need_asked = true;
        let (ticket, asker) = fx.ask::<Need>();
        self.needing.wait(ticket, ());
        fx.to(NeedMsg::Lacking {
            programs: vec!["git"],
            purpose: Purpose::Git,
            asker,
        });
    }

    /// Ответ `Need` о git: поставлен - вопрос снова возможен, ветки перечитываются, всё на
    /// диске сверяется заново.
    fn need_answered(&mut self, ticket: Ticket, answer: NeedAnswer, fx: &mut Fx<Vcs>) {
        if self.needing.take(ticket).is_some() && matches!(answer, NeedAnswer::Installed) {
            self.need_asked = false;
            self.heads(fx);
            self.resync(fx);
        }
    }

    /// Всё на диске могло смениться (переключена ветка, поставлен git): свои ответы git
    /// устарели, ветки и состояния - заново; остальные сверяют своё по `Fact::Resync`.
    fn resync(&mut self, fx: &mut Fx<Vcs>) {
        self.stale(None);
        self.status_soon();
        fx.fact(Fact::Resync);
    }

    /// Перемены на диске `batch`; `lost` - события потеряны: ответы git о изменённых файлах
    /// устарели (потеря событий, сам git - все, смена области - и о проекте); состояния файлов -
    /// скоро, при потере - и ветки.
    fn disk_changed(&mut self, batch: &DiskEventBatch, lost: bool, fx: &mut Fx<Vcs>) {
        if lost || batch.git() {
            self.stale(None);
        } else {
            self.stale(Some(&batch.tabs));
            if batch.scope {
                self.stale(None);
            }
        }
        if lost {
            self.heads(fx);
        }
        self.status_soon();
    }

    /// Открыт проект `root`: другой корень - ветки и состояния файлов спрашиваются, вопрос о
    /// git снова возможен; тот же - ничего.
    fn project(&mut self, root: &std::path::Path, fx: &mut Fx<Vcs>) {
        if self.root == root {
            return;
        }
        self.root = root.to_owned();
        self.need_asked = false;
        self.heads(fx);
        self.git_status(fx);
    }
}

impl Vcs {
    /// Есть открытый проект.
    fn has_project(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    /// Работа `work` в строке статуса началась (`true`) или кончилась.
    fn busy(work: BackgroundWork, on: bool, fx: &mut Fx<Vcs>) {
        let by = fx.by();
        match on {
            true => fx.to(BusyMsg::Begin { work, by }),
            false => fx.to(BusyMsg::End { work, by }),
        }
    }

    /// Читает в фоновом потоке текущую ветку проекта и его локальные ветки; они приходят
    /// итогом `Heads`. У каталога без git ветки нет.
    fn heads(&self, fx: &mut Fx<Vcs>) {
        if !self.has_project() || self.base.is_some() {
            return;
        }
        let root = self.root.clone();
        let kept = VcsEvent::Heads(self.head.clone(), self.local_names.clone(), self.repo);
        let job = move || {
            let head = git::run(&root, &["symbolic-ref", "--short", "-q", "HEAD"], LOCAL)
                .unwrap_or_default();
            let locals = git::run(
                &root,
                &[
                    "for-each-ref",
                    "--sort=-committerdate",
                    "--format=%(refname:short)",
                    "refs/heads",
                ],
                LOCAL,
            );
            let locals = locals
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            let repo = root.join(".git").exists();
            VcsMsg::Done(VcsEvent::Heads(head.trim().to_owned(), locals, repo))
        };
        fx.background("текущая ветка", job, VcsMsg::Done(kept));
    }

    /// Окно показывает изменения от ревизии `base`: список изменённых файлов встаёт в панель.
    fn review(&mut self, list: bool, fx: &mut Fx<Vcs>) {
        let Some(base) = self.base.clone() else {
            return;
        };
        self.listing_review = list;
        let root = self.root.clone();
        let job = move || {
            let range = [
                "diff",
                "--relative",
                "--name-status",
                "--no-renames",
                "-z",
                &base,
                "HEAD",
            ];
            let listed = git::run(&root, &range, LOCAL).unwrap_or_default();
            let listed = git::statuses(&listed);
            let hits = (listed.iter()).map(|(status, file)| {
                Hit::file(format!("{status}  {file}"), root.join(file), None)
            });
            let statuses =
                (listed.iter()).map(|(status, file)| (root.join(file), of_letter(status)));
            let statuses = GitStatuses::new(&root, statuses);
            VcsMsg::Done(VcsEvent::ReviewFiles(hits.collect(), Arc::new(statuses)))
        };
        let lost = VcsEvent::ReviewFiles(Vec::new(), Arc::clone(&self.statuses));
        fx.background("файлы просмотра", job, VcsMsg::Done(lost));
    }

    /// Файлы, изменённые от ревизии просмотра, и их состояния: имена окрашиваются по ним, а
    /// список встаёт в панель, если его просили.
    fn reviewed(&mut self, hits: Vec<Hit>, statuses: Arc<GitStatuses>, fx: &mut Fx<Vcs>) {
        self.statuses = statuses;
        self.reviewed_files = hits.len();
        match (std::mem::take(&mut self.listing_review), hits.is_empty()) {
            (true, true) => fx.to(NoticeMsg::Show(t(Text::NoChangesFromBase).into())),
            (true, false) => {
                let (ticket, asker) = fx.ask::<Prompt>();
                self.asking.wait(ticket, None);
                fx.to(PromptMsg::List { hits, asker });
            }
            (false, _) => fx.redraw(),
        }
    }

    /// Спрашивает у git строки файла `path`, изменённые от ревизии просмотра; ответ
    /// приходит итогом `ReviewChangedLines`.
    fn diff(&self, path: PathBuf, fx: &mut Fx<Vcs>) {
        let Some(base) = self.base.clone() else {
            return;
        };
        let key = Key::file(path.clone(), format!("diff {base}"));
        let answers = self.answers.clone();
        let lost = VcsMsg::Done(VcsEvent::ReviewChangedLines(path.clone(), Vec::new()));
        let job = move |reply: crate::app::Reply<Vcs>| {
            // Рабочий каталог просмотра - частичный клон: содержимое файлов git дочитывает с
            // сервера.
            let fetch = || git::about(&path, &["diff", "-U0", &base, "HEAD", "--"], NETWORK);
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |diff| {
                    let changed = VcsEvent::ReviewChangedLines(path.clone(), git::changed(&diff));
                    reply.send(VcsMsg::Done(changed));
                },
            );
            reply.end();
        };
        fx.stream("изменённые строки", job, lost, crate::app::Keep::Detach);
    }
}

/// Сведения git о тексте открытого файла: авторы строк и строки, изменённые от ревизии
/// просмотра; сдвигаются вслед за правками до нового ответа.
#[derive(Debug, Default)]
struct Lines {
    /// Строки, изменённые от ревизии просмотра, по сведениям git.
    changes: Arc<Vec<usize>>,
    /// Кто менял каждую строку, по сведениям git; `None` - не спрашивали.
    blame: Option<Arc<git::Blames>>,
    /// Номер последнего вопроса git о строках файла: ответы на прежние отбрасываются.
    blame_asked: u64,
    /// Номер текста, о строках которого спрошен git.
    blame_text: u64,
    /// Номер текста, к которому относятся строки; `None` - текста ещё не было.
    at: Option<u64>,
}

/// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
#[derive(Debug, Default)]
pub(crate) struct Vcs {
    /// Ревизия, от которой окно показывает изменения: просмотр ветки или запроса на слияние.
    base: Option<String>,
    /// Подпись просматриваемой ветки или запроса на слияние.
    label: Option<String>,
    /// Число файлов, изменённых в просмотре.
    reviewed_files: usize,
    /// Шаг подготовки просмотра, пока она идёт.
    viewing: Option<usize>,
    /// Состояния файлов в git: в окне проекта - рабочего каталога, в окне просмотра - от
    /// ревизии просмотра.
    statuses: Arc<GitStatuses>,
    /// Когда спросить состояния файлов у git: изменения подряд сливаются в один вопрос.
    status_due: Option<Instant>,
    /// Номер последнего вопроса о состояниях файлов.
    status_question: u64,
    /// Список изменённых файлов просили показать в панели.
    listing_review: bool,
    /// Колонка авторов строк включена: Ctrl+Alt+A.
    blaming: bool,
    /// Номер последнего вопроса git о строках файлов.
    blame_question: u64,
    /// Ветки origin для строки выбора ветки.
    branch_names: Vec<String>,
    /// Текущая ветка проекта (пустая - её нет) и его локальные ветки.
    head: String,
    local_names: Vec<String>,
    /// Ответы git на долгие вопросы: авторы строк, ветки сервера, изменённые строки, состояния
    /// файлов.
    answers: Shared<String>,
    /// У проекта есть каталог `.git`.
    repo: bool,
    /// Корень открытого проекта; пустой - проекта нет.
    root: PathBuf,
    /// Идёт чтение веток origin.
    branching: bool,
    /// Копии открытых текстов (`Opened`, `Edited`, `Saved`, `Closed`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанный путь (`Shown`) и курсор показанного текста (`Caret`).
    shown: Option<PathBuf>,
    caret: Option<(PathBuf, pepe_core::Cursor)>,
    /// Авторы строк и изменённые строки открытых текстов.
    lines: HashMap<PathBuf, Lines>,
    /// Вопрос `Need` о программе git и задан ли он в этом проекте.
    needing: Pending<()>,
    need_asked: bool,
    /// Строки ввода по своим вопросам; открытая - билет, вид, набранное и номер набора.
    /// `None` - список изменённых файлов в панели.
    asking: Pending<Option<PromptKind>>,
    prompt: Option<(Ticket, PromptKind)>,
    typed: (String, u64),
}

impl Vcs {
    /// Окно открыто просмотром `base` с подписью `label`.
    pub(crate) fn started(base: Option<String>, label: Option<String>) -> Self {
        Vcs {
            base,
            label,
            ..Vcs::default()
        }
    }

    /// Ответы, которые ждут свежего с прошлого раза, при панике остаются; переходное - нет.
    fn forget_transient(&mut self) {
        (self.listing_review, self.status_due, self.branching) = (false, None, false);
        self.docs.clear();
        (self.shown, self.caret) = (None, None);
        self.needing = Pending::default();
        self.asking = Pending::default();
        (self.prompt, self.typed) = (None, Default::default());
    }

    /// Номер нынешнего вопроса о состояниях файлов.
    #[cfg(test)]
    pub(crate) fn status_question(&self) -> u64 {
        self.status_question
    }
}

/// Отказ упавшего потока: сообщение о перехваченной панике.
fn fell() -> String {
    NOTICE.to_owned()
}
