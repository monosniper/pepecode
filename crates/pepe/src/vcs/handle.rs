//! Вход `Vcs`: сообщения, факты, срок, итоги фоновых вопросов git; строки ввода git - выбор
//! ветки для просмотра, переход на ветку, ссылка на изменения, списки веток по набранному,
//! ветки origin, переход и просмотр по ответу строки.

use std::time::Instant;

use crate::text::{Phrase, Text, t};
use crate::{
    app::{
        Answer, Component, Cx, Fact, Fx, Keep, Layers, Part, Reply, WindowOp,
        ask::{Never, Ticket},
    },
    chrome::{busy::msg::BackgroundWork, notice::msg::NoticeMsg},
    editor::texts::msg::{Aim, How, TextsMsg},
    infra::{
        answers::Key,
        process::{LOCAL, call},
    },
    search::prompt::{
        Prompt,
        msg::{Hit, PromptAnswer, PromptKind, PromptMsg, RowTarget},
    },
    vcs::{
        Vcs, fell,
        msg::{VcsEvent, VcsMsg},
    },
};
use pepe_lib::{
    search::fuzzy,
    vcs::{
        branch_review::{NETWORK, Target, prepare},
        git,
    },
};

/// Сколько последних по коммиту локальных веток стоит в группе "Недавние".
const RECENT: usize = 3;
/// Сколько веток origin в списке выбора ветки для просмотра.
const LISTED: usize = 200;

/// Имя срока в трассе.
const STATUS_DEADLINE: &str = "состояния файлов";

impl Component for Vcs {
    const PART: Part = Part::Vcs;
    type Msg = VcsMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        self.receive(msg, fx);
    }

    /// Копии открытых текстов, показанное и курсор; открытый проект; перемены на диске и фокус
    /// окна; сброшенный `Need` на вопрос о git не ответит, сброшенный `Prompt` строку закрыл.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Reset(part) => {
                self.needing.forget(*part);
                self.asking.forget(*part);
                if *part == Part::Prompt {
                    self.prompt = None;
                }
            }
            Fact::ProjectOpened(root) => self.project(root, fx),
            Fact::DiskChanged(batch, lost) => self.disk_changed(batch, *lost, fx),
            // Окно получило фокус: в git могли что-то сделать вне редактора.
            Fact::Focused(true) => {
                self.heads(fx);
                self.status_soon();
            }
            fact => self.texts_fact(fact, fx),
        }
    }

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.needing.waits_on(part) || self.asking.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Вопрос о состояниях файлов: изменения подряд сливаются в один.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.status_due.map(|at| (at, STATUS_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        self.git_status(fx);
    }

    /// Ожидание списка изменённых файлов, отложенный вопрос, чтение веток, вопросы `Need` и
    /// строки ввода, копии текстов и показанного забываются (повтор вернёт копии); ветки,
    /// корень, сведения git о строках и ответы git остаются.
    fn reset_after_panic(&mut self) {
        self.forget_transient();
    }
}

impl Vcs {
    fn receive(&mut self, message: VcsMsg, fx: &mut Fx<Vcs>) {
        match message {
            VcsMsg::Prompt(kind) => self.ask(kind, fx),
            VcsMsg::Review { list } => self.review(list, fx),
            VcsMsg::ToggleBlame => {
                self.blaming = !self.blaming;
                self.blame_shown(fx);
                fx.redraw();
            }
            VcsMsg::JumpToChange(step) => self.jump(step, fx),
            VcsMsg::Done(event) => self.done(event, fx),
            VcsMsg::Answered(ticket, Answer::Need(answer)) => {
                self.need_answered(ticket, *answer, fx);
            }
            VcsMsg::Answered(ticket, Answer::Prompt(answer)) => {
                self.prompt_answered(ticket, *answer, fx);
            }
            VcsMsg::Answered(..) => {}
        }
    }

    /// Итог фонового вопроса git.
    fn done(&mut self, event: VcsEvent, fx: &mut Fx<Vcs>) {
        match event {
            VcsEvent::Branches(names) => self.branched(names, fx),
            VcsEvent::Heads(head, locals, repo) => {
                (self.head, self.local_names, self.repo) = (head, locals, repo);
                if self.repo {
                    self.need_git(fx);
                }
                if self.asks(PromptKind::Checkout) {
                    self.offer(fx);
                }
                fx.redraw();
            }
            VcsEvent::Switched(switched) => {
                Self::busy(BackgroundWork::Switching, false, fx);
                // Файлы под вкладками и деревом сменились вместе с веткой.
                self.heads(fx);
                self.resync(fx);
                match switched {
                    Ok(name) => fx.to(NoticeMsg::Done(Phrase::BranchIs(&name).to_string())),
                    Err(error) => fx.to(NoticeMsg::Fail(error)),
                }
            }
            VcsEvent::ReviewReady(viewed) => {
                Self::busy(BackgroundWork::Viewing, false, fx);
                self.viewing = None;
                match viewed {
                    Ok((root, base, label)) => {
                        fx.redraw();
                        fx.window(WindowOp::Launch {
                            root,
                            base,
                            label: Some(label),
                        });
                    }
                    Err(error) => fx.to(NoticeMsg::Fail(error)),
                }
            }
            VcsEvent::ReviewStep(step) => {
                self.viewing = self.viewing.map(|_| step);
                fx.redraw();
            }
            VcsEvent::BlameReady(path, asked, lines) => {
                if self.blamed(&path, asked, lines) {
                    fx.redraw();
                }
            }
            VcsEvent::ReviewChangedLines(path, lines) => self.review_lines(path, lines, fx),
            VcsEvent::ReviewFiles(hits, statuses) => self.reviewed(hits, statuses, fx),
            VcsEvent::Statuses(asked, statuses) => {
                if asked == self.status_question && self.statuses != statuses {
                    self.statuses = statuses;
                    fx.redraw();
                }
            }
        }
    }

    /// Строка вопроса `kind` у `Prompt` (нужен проект); выбор ветки сразу показывает известные
    /// ветки и перечитывает их, переход на ветку - ещё и текущую ветку. В окне просмотра
    /// ссылка на изменения - список изменённых файлов.
    fn ask(&mut self, kind: PromptKind, fx: &mut Fx<Vcs>) {
        // Открытую свою строку того же вида её сочетание закрывает.
        if let Some((ticket, open)) = self.prompt
            && open == kind
        {
            self.asking.take(ticket);
            self.prompt = None;
            return fx.to(PromptMsg::Close(ticket));
        }
        if kind == PromptKind::Review && self.base.is_some() {
            return self.review(true, fx);
        }
        if !self.has_project() {
            return;
        }
        let (ticket, asker) = fx.ask::<Prompt>();
        self.asking.wait(ticket, Some(kind));
        (self.prompt, self.typed) = (Some((ticket, kind)), Default::default());
        fx.to(PromptMsg::Ask {
            kind,
            text: String::new(),
            select: None,
            replace: None,
            close_on_submit: true,
            asker,
        });
        if matches!(kind, PromptKind::Branch | PromptKind::Checkout) {
            self.offer(fx);
            self.branches(fx);
        }
        if kind == PromptKind::Checkout {
            self.heads(fx);
        }
    }

    /// Открыта своя строка вида `kind`.
    fn asks(&self, kind: PromptKind) -> bool {
        self.prompt.is_some_and(|(_, open)| open == kind)
    }

    /// Список открытой строки выбора ветки по набранному.
    fn offer(&mut self, fx: &mut Fx<Vcs>) {
        let Some((to, kind)) = self.prompt else {
            return;
        };
        let (typed, seq) = (&self.typed.0, self.typed.1);
        let hits = match kind {
            PromptKind::Branch => self.origin_list(typed),
            PromptKind::Checkout => self.branch_list(typed),
            _ => return,
        };
        fx.to(PromptMsg::Offer { to, seq, hits });
    }

    /// Ответ строки ввода: набранное - список заново, Enter - просмотр, ссылка или переход,
    /// закрытие - строки нет.
    fn prompt_answered(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Vcs>) {
        if self.asking.get(ticket) == Some(&None) {
            return self.list_answered(ticket, answer, fx);
        }
        let open = self.prompt.is_some_and(|(open, _)| open == ticket);
        match answer {
            PromptAnswer::Typing { text, seq, .. } => {
                if self.asking.get(ticket).is_some() && open {
                    self.typed = (text, seq);
                    self.offer(fx);
                }
            }
            PromptAnswer::Typed { text, picked, .. } => {
                let Some(Some(kind)) = self.asking.take(ticket) else {
                    return;
                };
                if open {
                    self.prompt = None;
                }
                let picked = picked.map(|hit| hit.aim);
                self.submit(kind, text, picked, fx);
            }
            PromptAnswer::Dismissed => {
                if self.asking.take(ticket).is_some() && open {
                    self.prompt = None;
                }
            }
        }
    }

    /// Ответ списка изменённых файлов: выбранный файл открыт (`back` - в соседней панели),
    /// закрыт - вопроса нет.
    fn list_answered(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Vcs>) {
        match answer {
            PromptAnswer::Typed { picked, back, .. } => {
                if let Some(RowTarget::File { path, place }) = picked.map(|hit| hit.aim) {
                    let at = place.map(|place| Aim::center(place, false));
                    let how = How::jump(true, back);
                    fx.to(TextsMsg::Open { path, at, how });
                }
            }
            PromptAnswer::Dismissed => _ = self.asking.take(ticket),
            PromptAnswer::Typing { .. } => {}
        }
    }

    /// Enter в строке вида `kind` с набранным `text` и выбранной строкой `picked`.
    fn submit(
        &mut self,
        kind: PromptKind,
        text: String,
        picked: Option<RowTarget>,
        fx: &mut Fx<Vcs>,
    ) {
        let branch = match picked {
            Some(RowTarget::Branch { name, remote }) => Some((name, remote)),
            _ => None,
        };
        match kind {
            // Без подходящей в списке - ветка с набранным именем.
            PromptKind::Branch => {
                let name = branch.map_or(text, |(name, _)| name);
                self.view(Target::Branch(name), fx);
            }
            PromptKind::Review => match git::review(&text) {
                Some(review) => self.view(Target::Review(review), fx),
                None => fx.to(NoticeMsg::Show(t(Text::NotReviewLink).into())),
            },
            PromptKind::Checkout => {
                if let Some((name, remote)) = branch {
                    self.checkout(name, remote, fx);
                }
            }
            _ => {}
        }
    }

    /// Ветки origin, подходящие к набранному `typed`, лучшие первыми.
    fn origin_list(&self, typed: &str) -> Vec<Hit> {
        let names = fuzzy::rank(&self.branch_names, typed, false, LISTED);

        (names.into_iter())
            .map(|name| Hit {
                label: name.clone(),
                letters: Vec::new(),
                aim: RowTarget::Branch {
                    name: name.clone(),
                    remote: false,
                },
            })
            .collect()
    }

    /// Список окошка веток для набранного `typed`: недавние (последние по коммиту локальные),
    /// локальные по алфавиту, затем ветки origin, которых локально нет; строка-заголовок
    /// группы веткой не является.
    fn branch_list(&self, typed: &str) -> Vec<Hit> {
        let fits = |name: &&String| fuzzy::find(typed, name).is_some();
        let recent: Vec<&String> = (self.local_names.iter())
            .take(RECENT)
            .filter(fits)
            .collect();
        let mut locals: Vec<&String> = self.local_names.iter().filter(fits).collect();
        locals.sort();
        let remote = (self.branch_names.iter()).filter(|name| !self.local_names.contains(name));
        let remote: Vec<&String> = remote.filter(fits).collect();
        let mut hits: Vec<Hit> = Vec::new();
        let counts = (locals.len(), remote.len());
        for (title, names, far) in [
            (t(Text::Recent).to_owned(), recent, false),
            (Phrase::Locals(counts.0).to_string(), locals, false),
            (format!("origin · {}", counts.1), remote, true),
        ] {
            if names.is_empty() {
                continue;
            }
            hits.push(Hit {
                label: title,
                aim: RowTarget::Title,
                letters: Vec::new(),
            });
            hits.extend(names.into_iter().map(|name| Hit {
                label: name.clone(),
                aim: RowTarget::Branch {
                    name: name.clone(),
                    remote: far,
                },
                letters: Vec::new(),
            }));
        }

        hits
    }

    /// Переключает проект на ветку `name`; ветка из origin (`remote`) сначала забирается
    /// с сервера и заводится локально. С правками в открытых текстах - отказ. Итог -
    /// `Switched`.
    fn checkout(&mut self, name: String, remote: bool, fx: &mut Fx<Vcs>) {
        if !git::is_branch(&name) {
            return fx.to(NoticeMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        if self.docs.values().any(|held| held.doc.dirty) {
            return fx.to(NoticeMsg::Show(t(Text::SaveBeforeBranch).into()));
        }
        let root = self.root.clone();
        Self::busy(BackgroundWork::Switching, true, fx);
        let job = move || {
            // Хуки проекта при переключении работают как в терминале: это свой репозиторий.
            let run = |arguments: &[&str], limit| call("git", arguments, Some(&root), None, limit);
            let tracked = format!("origin/{name}");
            let switched = match remote {
                true => {
                    let reference = format!("+refs/heads/{name}:refs/remotes/origin/{name}");

                    run(&["fetch", "--no-tags", "origin", &reference], NETWORK)
                        .and_then(|_| run(&["checkout", "-b", &name, "--track", &tracked], NETWORK))
                }
                false => run(&["checkout", &name], NETWORK),
            };
            let switched = switched
                .map(|_| name)
                .map_err(|error| Phrase::NotSwitched(&error).to_string());
            VcsMsg::Done(VcsEvent::Switched(switched))
        };
        let lost = VcsMsg::Done(VcsEvent::Switched(Err(fell())));
        fx.background("переход на ветку", job, lost);
    }

    /// Читает ветки origin в фоновом потоке: сначала известные локально, затем список с сервера.
    /// Сервер только читается: в репозитории проекта ничего не меняется. Пока идёт прежнее
    /// чтение, новое не начинается: строка выбора показывает уже известные ветки, а список с
    /// сервера придёт от прежнего.
    fn branches(&mut self, fx: &mut Fx<Vcs>) {
        if self.branching {
            return;
        }
        self.branching = true;
        let root = self.root.clone();
        // Ветки сервера - о каталоге проекта: правки файлов их не трогают.
        let key = Key::file(root.clone(), "ls-remote".into());
        let answers = self.answers.clone();
        Self::busy(BackgroundWork::Branching, true, fx);
        let job = move |reply: Reply<Vcs>| {
            let branches = |names| VcsMsg::Done(VcsEvent::Branches(names));
            let known = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];
            let known = git::run(&root, &known, LOCAL).unwrap_or_default();
            let known = known
                .lines()
                .filter_map(|name| name.strip_prefix("origin/"));
            let known = known
                .filter(|name| *name != "HEAD")
                .map(str::to_owned)
                .collect();
            reply.send(branches(Some(known)));
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let served = || git::run(&root, &["ls-remote", "--heads", "origin"], NETWORK).ok();
            answers.answer(key, served, |served| {
                let names = served
                    .lines()
                    .filter_map(|line| line.split_once("\trefs/heads/"));
                let names = names.map(|(_, name)| name.to_owned()).collect();
                reply.send(branches(Some(names)));
            });
            // Пустой итог закрывает работу: подпись в строке статуса гаснет.
            reply.last(branches(None));
        };
        let lost = VcsMsg::Done(VcsEvent::Branches(None));
        fx.stream("ветки", job, lost, Keep::Detach);
    }

    /// Список веток origin; `None` - чтение закончено. Открытая строка выбора ветки получает
    /// список заново: выбор остаётся на той же ветке.
    fn branched(&mut self, names: Option<Vec<String>>, fx: &mut Fx<Vcs>) {
        let Some(names) = names else {
            self.branching = false;
            return Self::busy(BackgroundWork::Branching, false, fx);
        };
        self.branch_names = names;
        self.offer(fx);
        fx.redraw();
    }

    /// Готовит в фоновом потоке отдельный рабочий каталог с веткой или запросом на слияние
    /// и открывает его в новом окне; итог - `ReviewReady`.
    fn view(&mut self, target: Target, fx: &mut Fx<Vcs>) {
        if let Target::Branch(name) = &target
            && !git::is_branch(name)
        {
            return fx.to(NoticeMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        let root = self.has_project().then(|| self.root.clone());
        Self::busy(BackgroundWork::Viewing, true, fx);
        self.viewing = Some(0);
        let job = move |reply: Reply<Vcs>| {
            let step = |step| reply.send(VcsMsg::Done(VcsEvent::ReviewStep(step)));
            let prepared = prepare(root.as_deref(), &target, &step);
            reply.last(VcsMsg::Done(VcsEvent::ReviewReady(prepared)));
        };
        let lost = VcsMsg::Done(VcsEvent::ReviewReady(Err(fell())));
        fx.stream("просмотр ветки", job, lost, Keep::Detach);
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::search::prompt::{Prompt, msg::PromptKind, msg::RowTarget};
    use crate::vcs::msg::{VcsEvent, VcsMsg};

    /// Git-проект с открытым `a.txt`, выбор ветки для перехода открыт.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).git().open("a.txt")
    }

    /// Ветки origin пришли от `Vcs`.
    fn branches(h: &mut Harness, names: &[&str]) {
        let names = names.iter().map(|name| name.to_string()).collect();
        h.send(Part::Vcs, VcsMsg::Done(VcsEvent::Branches(Some(names))));
    }

    #[test]
    fn reset_after_panic_vcs_on_the_heads_closes_its_branch_line_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.send(Part::Keymap, VcsMsg::Prompt(PromptKind::Checkout));
            h.panic_in(Part::Vcs, Step::Msg("Done"));
            h.run(Part::Vcs, "текущая ветка");
        };
        let h = scenario!(Vcs, scene: scene, steps: fall);
        assert!(!h.view::<Prompt>().by_question());
        h.copies_agree();
    }

    #[test]
    fn branches_arriving_later_select_the_first_branch_not_the_title() {
        let steps = |h: &mut Harness| {
            h.send(Part::Keymap, VcsMsg::Prompt(PromptKind::Checkout));
            branches(h, &["main", "dev"]);
        };
        let h = scenario!(Vcs, scene: scene, steps: steps);
        let prompt = h.view::<Prompt>();
        assert!(matches!(prompt.hits()[0].aim, RowTarget::Title));
        assert_eq!(prompt.hit(), 1);
    }

    #[test]
    fn typed_letters_are_marked_in_branch_names() {
        let steps = |h: &mut Harness| {
            h.send(Part::Keymap, VcsMsg::Prompt(PromptKind::Checkout));
            branches(h, &["feature/DP-5820", "main"]);
            h.key("8");
        };
        let h = scenario!(Vcs, scene: scene, steps: steps);
        let names: Vec<_> = (h.view::<Prompt>().hits().iter())
            .filter(|hit| !matches!(hit.aim, RowTarget::Title))
            .map(|hit| (hit.label.as_str(), hit.letters.clone()))
            .collect();
        assert_eq!(names, [("feature/DP-5820", vec![12])]);
    }
}
