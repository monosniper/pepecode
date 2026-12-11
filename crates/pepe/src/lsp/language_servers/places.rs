//! Вопросы о местах (C9 шаг 16, C10 шаг 3): команды сервера нет или сервер остановился - он
//! готовится и запускается, вопрос ждёт команды и спросивший получает `Deferred`; сервер не
//! готов - вопрос ждёт его готовности; новый вопрос о местах отменяет прежние у всех серверов.
//! Подпись серверов в строке статуса.

use super::{PendingRequest, Servers, questions};
use crate::app::{Cx, Fx, ask::Asker};
use crate::chrome::{
    busy::msg::{BackgroundWork, BusyMsg},
    notice::msg::NoticeMsg,
};
use crate::lang::syntax::Language;
use crate::lsp::msg::{Question, ServersAnswer, Why};
use crate::lsp::registry;
use crate::text::Phrase;

impl Servers {
    /// Вопрос `question` о местах по билету `asker`, `fresh` - право второго ответа (свежего
    /// после ответа из кэша): у языка нет сервера - отказ; команды нет или сервер остановился -
    /// сервер готовится, вопрос ждёт команды; не готов - ждёт; иначе - серверу.
    pub(super) fn places(
        &mut self,
        question: Question,
        (asker, fresh): (Asker<Servers>, Option<Asker<Servers>>),
        cx: &Cx,
        fx: &mut Fx<Servers>,
    ) {
        let (language, module) = (question.language, question.language.module());
        self.allow_start(module);
        let command = self.provided.get(&module).cloned();
        if command.as_ref().is_some_and(Vec::is_empty) {
            fx.to(NoticeMsg::Show(
                Phrase::NoServerFor(&language.id()).to_string(),
            ));
            // Право второго ответа брошено: спросивший снимает его билет по отказу.
            let _abandoned = fresh;
            return fx.answer(asker, ServersAnswer::Refused(Why::NoServer));
        }
        // Прежний вопрос о местах, какому бы серверу он ни был задан, отменяется; остальные
        // ожидаемые ответы (токены, иерархия, подсказки) остаются.
        self.cancel(|asked| matches!(asked, PendingRequest::Places(..)));
        if let Some((_, before)) = self.wanted.take() {
            gone(before, fx);
        }
        if let Some((_, before)) = self.deferred.take() {
            gone(before, fx);
        }
        let running = command
            .as_ref()
            .map(|command| self.services.get_mut(command));
        let service = running
            .flatten()
            .filter(|service| service.ready && !service.scanning());
        let Some(service) = service else {
            fresh.into_iter().for_each(|it| gone(it, fx));
            let stopped = command
                .as_ref()
                .filter(|command| !self.services.contains_key(*command));
            match stopped.cloned() {
                // Остановившийся сервер запускается заново: вопрос - снова, когда он запущен.
                Some(command) => {
                    self.deferred = Some((module, asker));
                    self.provide_command(module, Ok(command), fx);
                }
                None if command.is_some() => self.wanted = Some((question, asker)),
                // Сервер находится или ставится: вопрос - снова, когда команда готова.
                None => {
                    self.deferred = Some((module, asker));
                    self.prepare(language, cx, fx);
                }
            }
            return;
        };
        let held =
            (self.docs.get(&question.file)).filter(|held| held.doc.revision == question.revision);
        let id = questions::send(service, question, |known, most| {
            pepe_core::joined(held?.since(known)?, most)
        });
        let key = (service.server.id, id);
        self.askers.insert(key, asker);
        match (fresh, service.server.cached(id)) {
            (Some(fresh), true) => _ = self.freshers.insert(key, fresh),
            (Some(fresh), false) => gone(fresh, fx),
            (None, _) => {}
        }
    }

    /// Сервер языка `language` готовится, если его некому готовить: без проекта, у выключенного
    /// языка и уже готовящегося - ничего; сервер, который ставит редактор, - по ответу `Need`.
    fn prepare(&mut self, language: Language, cx: &Cx, fx: &mut Fx<Servers>) {
        let module = language.module();
        if cx.root.is_none() || !cx.settings.languages[module] || self.waits(module) {
            return;
        }
        let entry = registry::entry(module, &cx.settings.servers);
        match &entry {
            Some(entry) if entry.install != registry::Install::Nothing => self.need(language, fx),
            _ => self.provide_command(module, Err(entry), fx),
        }
    }

    /// Вопрос о местах, ждавший готовности сервера, - ему, если он готов и закончил первый скан.
    pub(super) fn ask_wanted(&mut self) {
        let Some((question, _)) = &self.wanted else {
            return;
        };
        let command = self.provided.get(&question.language.module());
        let service = command.and_then(|command| self.services.get_mut(command));
        let Some(service) = service.filter(|service| service.ready && !service.scanning()) else {
            return;
        };
        let Some((question, asker)) = self.wanted.take() else {
            return;
        };
        let id = questions::send(service, question, |_, _| None);
        self.askers.insert((service.server.id, id), asker);
    }

    /// Команда сервера модуля `module` готова (`ready`) либо его не удалось подготовить: вопрос
    /// о местах, ждавший её, - спросившему `Deferred` или отказ.
    pub(crate) fn provided_places(&mut self, module: usize, ready: bool, fx: &mut Fx<Servers>) {
        let Some((_, asker)) = self.deferred.take_if(|(asked, _)| *asked == module) else {
            return;
        };
        match ready {
            true => fx.answer(asker, ServersAnswer::Deferred),
            false => fx.answer(asker, ServersAnswer::Refused(Why::NotReady)),
        }
    }

    /// Вопрос о местах, ждавший сервер, о тексте, которого больше нет, - отказ `Gone`.
    pub(super) fn drop_wanted(&mut self, fx: &mut Fx<Servers>) {
        let docs = &self.docs;
        if let Some((_, asker)) = self
            .wanted
            .take_if(|(question, _)| !docs.contains_key(&question.file))
        {
            gone(asker, fx);
        }
    }

    /// Подпись серверов в строке статуса сменилась с `was`: знаку работы - что сменилось.
    pub(super) fn rest(&self, was: Option<BackgroundWork>, fx: &mut Fx<Servers>) {
        let now = self.activity();
        if now == was {
            return;
        }
        for work in [
            BackgroundWork::Defining,
            BackgroundWork::Indexing,
            BackgroundWork::Referencing,
        ] {
            if (now == Some(work)) != (was == Some(work)) {
                let (on, by) = (now == Some(work), fx.by());
                fx.to(BusyMsg::Set { work, on, by });
            }
        }
        fx.redraw();
    }
}

/// Отказ `Gone`: вопрос сменился новым или сервер его больше не ждёт.
fn gone(asker: Asker<Servers>, fx: &mut Fx<Servers>) {
    fx.answer(asker, ServersAnswer::Refused(Why::Gone));
}
