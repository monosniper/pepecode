//! Нехватка программ в момент нужды и проверка окружения: вопросы по одному в порядке прихода,
//! установка, команда для терминала. Отменённое для того же действия до перезапуска не
//! спрашивается.

pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use pepe_lib::{
    lsp::registry,
    platform::needs::{self, CLAUDE_SETUP, Lack, lacking, lacking_grammar, lacking_server},
};
use pepe_ui::text::{Phrase, Text as Words, t};

use crate::{
    config::view::{Language, ToolCommands},
    exec::{
        Component, ComponentId, ComputeView, Cx, QuestionId, Reply, Responder, Service, TrackedMap,
        TrackingReader, ViewId, ViewTypeId,
        view::WorkIndicator,
        views_from_state,
        work::{self, Query, RequestSlot, WorkQueue},
    },
    parse::msg::ParseMsg,
    popup::{
        Popup,
        msg::{Ask as Dialog, Choice, Picked, Question as Window},
    },
    status::msg::StatusMsg,
    system::{Installed, Missing, Requirement},
    texts::view::Text,
};
use msg::{Answer, NeedMsg, Purpose, Question};
use view::Environment;

const SURVEY: RequestSlot = RequestSlot::new("survey");
const WINDOW: RequestSlot = RequestSlot::new("lack");

/// Варианты окошка: отмена и установка, у Claude Code - ссылка.
const BACK: usize = 0;
const GO: usize = 1;

/// О чём вопрос.
#[derive(Clone, Debug)]
enum Ask {
    Asked(Question),
    /// Грамматика языка открытого текста.
    Grammar(Language),
    /// Команда установки для терминала.
    Terminal(Lack, String),
}

/// Вопрос и кому ответ; `None` - вопрос свой или спросивший его снял.
struct Wait {
    ask: Ask,
    asker: Option<Responder<Need>>,
}

enum Verdict {
    /// Проверки ещё нет.
    Wait,
    Present,
    Lack(Lack),
}

struct Survey(Option<Arc<[Requirement]>>);

pub struct Need {
    /// Отменённые до перезапуска.
    declined: HashSet<Lack>,
    /// Серверы языков, которые разрешено ставить.
    allowed: HashSet<&'static str>,
    survey: TrackedMap<Survey>,
    surveying: bool,
    /// Ждущие вопросы в порядке прихода.
    pending: VecDeque<Wait>,
    /// Открытое окошко.
    asking: Option<(Lack, Wait)>,
    /// Идущие установки по номеру.
    installing: BTreeMap<u64, (Lack, Wait)>,
    number: u64,
    /// Открытия текстов, грамматика которых уже проверена.
    met: BTreeMap<PathBuf, u64>,
}

views_from_state! { Need {
    survey: Survey[id: ()] => { Environment(id) }
} }

impl ComputeView<Environment> for Survey {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Option<Arc<[Requirement]>> {
        self.0.clone()
    }
}

impl Default for Need {
    fn default() -> Self {
        Need {
            declined: HashSet::new(),
            allowed: HashSet::new(),
            survey: TrackedMap::with_initial([((), Survey(None))]),
            surveying: false,
            pending: VecDeque::new(),
            asking: None,
            installing: BTreeMap::new(),
            number: 0,
            met: BTreeMap::new(),
        }
    }
}

impl Service for Need {
    type Question = Question;
    type Reply = Answer;

    fn question_msg(question: Question, asker: Responder<Need>) -> NeedMsg {
        NeedMsg::Ask(question, asker)
    }

    fn withdrawn_msg(id: QuestionId) -> NeedMsg {
        NeedMsg::Withdrawn(id)
    }
}

fn answer(wait: Wait, answer: Answer, cx: &mut Cx<Need>) {
    if let Some(asker) = wait.asker {
        cx.answer(asker, Reply::Answered(answer));
    }
}

/// Окошко нехватки; `terminal` - команда, которая уже скопирована для терминала.
fn window(lack: Lack, terminal: Option<&str>) -> Window {
    let (name, text) = lack.advice(terminal);
    let options: &[Words] = match (terminal, lack.missing) {
        (Some(_), _) => &[Words::Understood],
        (None, Missing::Claude) => &[Words::Cancel, Words::OpenLink],
        (None, _) => &[Words::Cancel, Words::Install],
    };
    Window {
        title: lack.title(),
        name,
        text: text.into(),
        options: options.iter().map(|&it| Choice::new(t(it))).collect(),
        primary: options.len() - 1,
        cancel: Some(BACK),
        ..Window::default()
    }
}

impl Need {
    fn needs(&self) -> Option<&Arc<[Requirement]>> {
        self.survey.get(&())?.0.as_ref()
    }

    fn verdict(&self, ask: &Ask, cx: &Cx<Self>) -> Verdict {
        if let Ask::Terminal(lack, _) = ask {
            return Verdict::Lack(*lack);
        }
        let Some((needs, tools)) = self.needs().zip(cx.read::<ToolCommands>(&())) else {
            return Verdict::Wait;
        };
        let lack = match ask {
            Ask::Asked(Question::Programs { programs, purpose }) => {
                lacking(needs, programs, *purpose, &tools.claude)
            }
            Ask::Asked(Question::Server(language)) => {
                lacking_server(needs, *language, &tools.servers, &self.allowed)
            }
            Ask::Grammar(language) => lacking_grammar(needs, *language).map(|name| Lack {
                missing: Missing::Grammar(name),
                purpose: Purpose::Highlight(language.title()),
            }),
            Ask::Terminal(..) => None,
        };

        lack.map_or(Verdict::Present, Verdict::Lack)
    }

    /// Ждущие вопросы по порядку: отменённое - отказ, ничего не недостаёт - ответ, недостаёт -
    /// окошко, одно за раз.
    fn next(&mut self, cx: &mut Cx<Self>) {
        for wait in std::mem::take(&mut self.pending) {
            match self.verdict(&wait.ask, cx) {
                Verdict::Present => answer(wait, Answer::Present, cx),
                Verdict::Lack(lack) if self.declined.contains(&lack) => {
                    answer(wait, Answer::Dropped, cx);
                }
                Verdict::Lack(lack) if self.asking.is_none() => {
                    let terminal = match &wait.ask {
                        Ask::Terminal(_, command) => Some(command.as_str()),
                        _ => None,
                    };
                    let window = Dialog::Question(window(lack, terminal));
                    cx.ask::<Popup>(window, WINDOW, NeedMsg::Picked);
                    self.asking = Some((lack, wait));
                }
                Verdict::Wait | Verdict::Lack(_) => self.pending.push_back(wait),
            }
        }
    }

    /// Ответ окошка: отмена и команда для терминала то же до перезапуска не спрашивают. Снятое не
    /// нами окошко встанет со следующим поводом.
    fn picked(&mut self, said: Reply<Picked>, cx: &mut Cx<Self>) {
        let Some((lack, wait)) = self.asking.take() else {
            return;
        };
        let Reply::Answered(Picked::Option { option, .. }) = said else {
            return self.pending.push_front(wait);
        };
        let terminal = matches!(wait.ask, Ask::Terminal(..));
        match (option, terminal, lack.missing) {
            (GO, false, Missing::Claude) => {
                let browse = Query::new(WorkQueue::Programs, |world| world.open_url(CLAUDE_SETUP));
                cx.query(browse, NeedMsg::Browsed);
                answer(wait, Answer::Dropped, cx);
            }
            (GO, false, Missing::Server(name)) => {
                self.allowed.insert(name);
                self.pending.push_front(wait);
            }
            (GO, false, missing) => {
                self.number += 1;
                let number = self.number;
                let install = Query::new(WorkQueue::Programs, move |world| world.install(missing));
                cx.query(install.indicator(WorkIndicator::Installing), move |done| {
                    NeedMsg::Installed(number, done)
                });
                self.installing.insert(number, (lack, wait));
            }
            _ => {
                self.declined.insert(lack);
                answer(wait, Answer::Dropped, cx);
            }
        }
        self.next(cx);
    }

    fn installed(&mut self, number: u64, done: work::Answer<Installed>, cx: &mut Cx<Self>) {
        let Some((lack, wait)) = self.installing.remove(&number) else {
            return;
        };
        let done = match done {
            work::Answer::Cached(done) | work::Answer::Fresh(done) => done,
            work::Answer::Failed => Installed::Failed(t(Words::InstallerFailed).into()),
        };
        match done {
            Installed::Done => {
                if let Some(Survey(Some(needs))) = self.survey.get_mut(&(), cx) {
                    let mut now = needs.to_vec();
                    needs::found(&mut now, lack.missing);
                    *needs = now.into();
                }
                self.check(cx);
                if let Missing::Grammar(_) = lack.missing {
                    cx.send(ParseMsg::Restart);
                }
                answer(wait, Answer::Installed, cx);
            }
            Installed::Failed(error) => {
                let failed = Phrase::NotInstalledBecause(&error).to_string();
                cx.send(StatusMsg::Fail(failed));
                answer(wait, Answer::Dropped, cx);
            }
            Installed::Terminal(command) => {
                cx.copy(command.clone());
                self.pending.push_front(Wait {
                    ask: Ask::Terminal(lack, command),
                    asker: wait.asker,
                });
            }
        }
        self.next(cx);
    }

    /// Проверка окружения; уже идёт - второй нет.
    fn check(&mut self, cx: &mut Cx<Self>) {
        let Some(tools) = cx.read::<ToolCommands>(&()).filter(|_| !self.surveying) else {
            return;
        };
        self.surveying = true;
        let (claude, servers) = (tools.claude.clone(), registry::entries(&tools.servers));
        let survey = Query::new(WorkQueue::Programs, move |world| {
            world.check_environment(&claude, &servers)
        });
        let survey = survey
            .in_slot(SURVEY)
            .indicator(WorkIndicator::CheckingEnvironment);
        cx.query(survey, NeedMsg::Surveyed);
    }

    /// Итог проверки: по нему спрашиваются ждущие и грамматики открытых текстов.
    fn surveyed(&mut self, done: work::Answer<Vec<Requirement>>, cx: &mut Cx<Self>) {
        self.surveying = false;
        if let work::Answer::Cached(needs) | work::Answer::Fresh(needs) = done
            && let Some(survey) = self.survey.get_mut(&(), cx)
        {
            survey.0 = Some(needs.into());
        }
        for path in cx.ids::<Text>() {
            self.grammar(path, cx);
        }
        self.next(cx);
    }

    /// Грамматика языка текста `path` - в очередь, если о ней ещё не спрошено.
    fn grammar(&mut self, path: &PathBuf, cx: &Cx<Self>) {
        let Some(language) = cx.read::<Text>(path).and_then(|text| text.language) else {
            return;
        };
        let asked = |wait: &Wait| matches!(wait.ask, Ask::Grammar(known) if known == language);
        let shown = self.asking.iter().chain(self.installing.values());
        let mut waits = self.pending.iter().chain(shown.map(|(_, wait)| wait));
        if !waits.any(asked) {
            let ask = Ask::Grammar(language);
            self.pending.push_back(Wait { ask, asker: None });
        }
    }

    /// Спросивший снял вопрос: ждущий забыт, его окошко закрыто; установка идёт, ответ её некому.
    fn withdrawn(&mut self, id: QuestionId, cx: &mut Cx<Self>) {
        let its = |wait: &Wait| wait.asker.as_ref().is_some_and(|asker| asker.id() == id);
        self.pending.retain(|wait| !its(wait));
        for (_, wait) in self.installing.values_mut() {
            if its(wait) {
                wait.asker = None;
            }
        }
        if self.asking.take_if(|(_, wait)| its(wait)).is_some() {
            cx.cancel(WINDOW);
            self.next(cx);
        }
    }
}

impl Component for Need {
    const ID: ComponentId = ComponentId::Requirements;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Project,
        ViewTypeId::ToolCommands,
        ViewTypeId::Text,
    ];
    type Msg = NeedMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: NeedMsg, cx: &mut Cx<Self>) {
        match msg {
            NeedMsg::Ask(question, asker) => {
                self.pending.push_back(Wait {
                    ask: Ask::Asked(question),
                    asker: Some(asker),
                });
                self.next(cx);
            }
            NeedMsg::Withdrawn(id) => self.withdrawn(id, cx),
            NeedMsg::Survey if self.needs().is_some() => {}
            NeedMsg::Survey | NeedMsg::Recheck => self.check(cx),
            NeedMsg::Row(row) => {
                let rows = view::rows(self.needs().map(|needs| &needs[..]));
                match rows.get(row).map(|row| row.act) {
                    Some(view::Row::Recheck) => self.check(cx),
                    Some(view::Row::Copy(need)) => self.handle(NeedMsg::Copy(need), cx),
                    _ => {}
                }
            }
            NeedMsg::Copy(row) => {
                let Some(need) = self.needs().and_then(|needs| needs.get(row)) else {
                    return;
                };
                let text = match &need.found {
                    Some(path) => path.display().to_string(),
                    None => need.install.clone(),
                };
                cx.send(StatusMsg::Done(Phrase::CopiedText(&text).to_string()));
                cx.copy(text);
            }
            NeedMsg::Surveyed(done) => self.surveyed(done, cx),
            NeedMsg::Picked(said) => self.picked(said, cx),
            NeedMsg::Installed(number, done) => self.installed(number, done, cx),
            NeedMsg::Browsed(work::Answer::Fresh(Err(error))) => cx.send(StatusMsg::Fail(error)),
            NeedMsg::Browsed(_) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Text(path) => {
                let opened = cx.read::<Text>(path).map(|text| text.opened);
                let Some(opened) = opened else {
                    self.met.remove(path);
                    return;
                };
                if self.met.insert(path.clone(), opened) != Some(opened) && self.needs().is_some() {
                    self.grammar(path, cx);
                    self.next(cx);
                }
            }
            ViewId::Project(()) if self.needs().is_none() => self.check(cx),
            // Начатая проверка - о прежних командах.
            ViewId::ToolCommands(()) if self.surveying => {
                self.surveying = false;
                self.check(cx);
            }
            _ => {}
        }
    }

    /// Итог проверки, отменённое и разрешённое остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Need {
            declined: std::mem::take(&mut self.declined),
            allowed: std::mem::take(&mut self.allowed),
            survey: std::mem::take(&mut self.survey),
            ..Need::default()
        };
    }
}
