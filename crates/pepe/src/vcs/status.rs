//! Состояния файлов в git для цвета имён: фоновый `git status` через общий кэш ответов,
//! вопрос с задержкой после записи, изменений на диске и в `.git` (подряд идущие сливаются
//! в один); разбор вывода - `pepe_lib::vcs::status`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_ui::git_status::GitStatuses;

use super::msg::{VcsEvent, VcsMsg};
use crate::{
    app::{Fx, Keep, Reply},
    infra::{answers::Key, process::LOCAL},
};
use pepe_lib::vcs::{
    git,
    status::{STATUS, parse},
};

/// Задержка вопроса после изменения: изменения за это время сливаются в один вопрос.
const DELAY: Duration = Duration::from_millis(300);

impl super::Vcs {
    /// Состояния файлов могли смениться: git спросят через `DELAY`, если вопрос ещё не
    /// назначен. Окно просмотра ветки берёт состояния от ревизии просмотра.
    pub(super) fn status_soon(&mut self) {
        if self.has_project() && self.base.is_none() {
            (self.status_due).get_or_insert(Instant::now() + DELAY);
        }
    }

    /// Спрашивает у git в фоновом потоке состояния файлов проекта; ответ приходит итогом
    /// `Statuses`: известный - сразу, свежий - следом, если другой.
    pub(super) fn git_status(&mut self, fx: &mut Fx<super::Vcs>) {
        self.status_due = None;
        if !self.has_project() || self.base.is_some() {
            return;
        }
        self.status_question += 1;
        let asked = self.status_question;
        let root = self.root.clone();
        let key = Key::project(format!("status {}", root.display()));
        let answers = self.answers.clone();
        let lost = VcsMsg::Done(VcsEvent::Statuses(asked, Arc::clone(&self.statuses)));
        let job = move |reply: Reply<super::Vcs>| {
            let fetch = || {
                let top = git::run(&root, &["rev-parse", "--show-toplevel"], LOCAL).ok()?;
                let listed = git::run(&root, &STATUS, LOCAL).ok()?;

                Some(format!("{}\0{listed}", top.trim_end()))
            };
            // Каталог вне репозитория - пустой ответ: состояний нет.
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |answer| {
                    let statuses = Arc::new(GitStatuses::new(&root, parse(&answer)));
                    reply.send(VcsMsg::Done(VcsEvent::Statuses(asked, statuses)));
                },
            );
            reply.end();
        };
        fx.stream("состояния файлов", job, lost, Keep::Detach);
    }
}
