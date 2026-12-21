//! Вопросы серверам: кому рано - ждут, некому или не о чем - отказ, остальные - серверу от имени
//! спросившего.

use super::*;

/// Вопросы.
impl Servers {
    /// Просьба о местах поднимает и сервер, который ждал её.
    pub(super) fn asked(&mut self, question: Question, asker: Responder<Self>, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(&question.path);
        if let (Kind::Places(..), Some(language)) = (&question.kind, text.and_then(served)) {
            let module = language.module();
            if self
                .modules
                .get(&module)
                .is_some_and(|it| it.stage == Stage::Deferred)
            {
                self.stage(module, Stage::Rest, cx);
            }
        }
        let since = cx.now;
        self.put(question, asker, since, cx);
    }

    /// Вопрос - серверу от имени спросившего; рано - ждёт; некому или не о чем - отказ.
    pub(super) fn put(
        &mut self,
        question: Question,
        asker: Responder<Self>,
        since: Instant,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&question.path) else {
            return refuse(asker, Why::Stale, cx);
        };
        let language = served(text);
        let places = matches!(question.kind, Kind::Places(..));
        let custom = cx.read::<ToolCommands>(&()).map(|tools| &tools.servers);
        let entry = |language: Language| registry::entry(language.module(), custom?);
        let Some(language) = language.filter(|&language| entry(language).is_some()) else {
            if let Some(language) = language.filter(|_| places) {
                let none = Phrase::NoServerFor(&language.id()).to_string();
                cx.send(StatusMsg::Show(none));
            }

            return refuse(asker, Why::NoServer, cx);
        };
        let module = language.module();
        // Подсказки в коде - о тексте, который сервер узнал, иерархия - о проекте.
        let waits = matches!(question.kind, Kind::Inlays(_));
        let about = !waits && !matches!(question.kind, Kind::Types(_));
        if about && question.revision != text.revision() {
            return refuse(asker, Why::Stale, cx);
        }
        let able = |process: &Process| !(question.kind.scans() && process.scanning());
        let ready = self.ready(module).filter(|(_, process)| able(process));
        let ready = ready.filter(|(_, it)| !waits || it.knows(&question.path, text.revision()));
        let Some(command) = ready.map(|(command, _)| command.clone()) else {
            if places {
                self.prepare(language, cx);
            }
            if !(waits || places) || !self.comes(module) {
                return refuse(asker, Why::NotReady, cx);
            }
            if let Some(waiting) = self.waiting.get_mut(&(), cx) {
                waiting.0.push(Wait {
                    question,
                    asker,
                    since,
                    module,
                });
            }
            return;
        };
        let Some(process) = self.processes.get_mut(&command, cx) else {
            return;
        };
        let abilities = process.abilities.as_ref();
        if let Some(why) = abilities.and_then(|it| question.kind.refusal(&it.capabilities)) {
            return refuse(asker, why, cx);
        }
        if about {
            process.send(&question.path, (text, language), cx);
        }
        let revision = text.revision();
        let query = ask::query(&process.sub, &text.snapshot, question.kind);
        cx.answer_with_query(asker, query, move |answer| {
            let said = |found| Said { revision, found };
            match answer {
                Answer::Cached(ServerReply(Ok(found))) => Told::Cached(said(found)),
                Answer::Fresh(ServerReply(Ok(found))) => Told::Fresh(said(found)),
                Answer::Cached(ServerReply(Err(words)))
                | Answer::Fresh(ServerReply(Err(words))) => Told::Refused(Why::Failed(words)),
                Answer::Failed => Told::Refused(Why::Died),
            }
        });
    }

    /// Ждущие вопросы заданы ещё раз: кому рано - ждёт дальше.
    pub(super) fn retry(&mut self, cx: &mut Cx<Self>) {
        if self
            .waiting
            .get(&())
            .is_none_or(|waiting| waiting.0.is_empty())
        {
            return;
        }
        let waiting = self.waiting.get_mut(&(), cx);
        for wait in waiting
            .map(|it| std::mem::take(&mut it.0))
            .unwrap_or_default()
        {
            self.put(wait.question, wait.asker, wait.since, cx);
        }
    }

    /// Отказ ждущим, о которых `gone`.
    pub(super) fn drop_waits(
        &mut self,
        gone: impl Fn(&Wait) -> bool,
        why: &Why,
        cx: &mut Cx<Self>,
    ) {
        if !self
            .waiting
            .get(&())
            .is_some_and(|it| it.0.iter().any(&gone))
        {
            return;
        }
        let Some(waiting) = self.waiting.get_mut(&(), cx) else {
            return;
        };
        for wait in waiting.0.extract_if(.., |wait| gone(wait)) {
            refuse(wait.asker, why.clone(), cx);
        }
    }

    /// Сервера модуля не будет: ждавшим его - отказ.
    pub(super) fn give_up(&mut self, module: usize, why: &Why, cx: &mut Cx<Self>) {
        self.drop_waits(|wait| wait.module == module, why, cx);
    }

    /// Готовится ли сервер модуля или уже запущен: есть чего ждать.
    pub(super) fn comes(&self, module: usize) -> bool {
        let stage = self.modules.get(&module).map(|it| it.stage);
        let command = self.command(module);

        matches!(stage, Some(Stage::Asked | Stage::Providing))
            || command.is_some_and(|it| self.processes.get(it).is_some())
    }
}
