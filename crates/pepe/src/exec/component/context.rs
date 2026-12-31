//! Методы `Cx`: чтение опубликованного, сообщения, управление вводом, работы и вопросы службам.

use super::*;
use crate::exec::{
    view::{WorkId, WorkRank},
    work::ShownQuery,
};

impl<'a, C: Component> Cx<'a, C> {
    pub(in crate::exec) fn new(
        now: Instant,
        views: ViewReader<'a>,
        effects: &'a mut Effects,
    ) -> Self {
        Cx {
            now,
            views,
            effects,
            owner: PhantomData,
        }
    }

    pub(in crate::exec) fn touch(&mut self, view_id: ViewId) {
        self.effects.touched_views.insert(view_id);
    }

    pub fn views(&self) -> ViewReader<'a> {
        self.views
    }

    pub fn read<K: StoredView>(&self, id: &K::Id) -> Option<&'a K::Value> {
        self.views.read::<K>(id)
    }

    pub fn ids<K: StoredView>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K, C> {
        self.views.ids::<K>()
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.views.fonts()
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn style(&self) -> &'a UiStyle {
        self.views.style()
    }

    pub fn send(&mut self, msg: impl Into<Msg>) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Msg(msg.into()));
    }

    pub fn emit(&mut self, event: C::Event) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Event(event.into()));
    }

    /// Переводит фокус в область `area`. Если фокус взяла строка ввода, он остаётся у неё, а в
    /// `area` вернётся, когда она закроется.
    pub fn focus(&mut self, area: AreaKey) {
        panic_injection::checkpoint();
        let from_pointer = false;
        self.effects.steps.push(Step::Focus { area, from_pointer });
    }

    /// Отдаёт действие области `area` или её предку, а если никто из них его не берёт - обработчику
    /// по умолчанию.
    pub fn act(&mut self, action: Action, spot: HitSpot, area: AreaKey) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Action(action, spot, area));
    }

    /// Захватывает указатель нажатой областью до отпускания. Вызывать в доставке нажатия.
    pub fn capture_pointer(&mut self, capture: PointerCapture) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::CapturePointer(C::ID, capture));
    }

    /// Отпускает захваченный указатель: перетаскивание и отпускание компоненту больше не приходят.
    pub fn release_pointer(&mut self) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::ReleasePointer(C::ID));
    }

    pub fn window(&mut self, op: WindowOp) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Window(op));
    }

    /// Кладёт текст в буфер обмена. Ждать конца не надо: чтения буфера, начатые раньше, получат
    /// прежнее.
    pub fn copy(&mut self, text: impl Into<ClipboardText>) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Copy(text.into()));
    }

    /// Читает буфер обмена. Несколько чтений отвечают по порядку, и копирование после них их
    /// ответов не меняет.
    pub fn paste(&mut self, reply: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static) {
        self.query(Query::paste(), move |answer| {
            reply(match answer {
                Answer::Fresh(pasted) | Answer::Cached(pasted) => pasted,
                Answer::Failed => Err(UiText::ClipboardStopped.into()),
            })
        });
    }

    /// Сообщает пользователю, почему действие невозможно.
    pub fn refuse(&mut self, reason: UiText) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::Event(Event::Exec(ExecEvent::ActionRefused(reason))));
    }

    pub fn answer_file_question(&mut self, key: FileQuestionId, choice: usize) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::FileQuestionAnswered { key, choice });
    }

    /// Закрывает окно, а затем делает `after`: ввод больше не принимается, а начатые работы доходят
    /// до конца.
    pub fn exit(&mut self, after: AfterExit) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Exit(after));
    }

    /// Открывает проект `root`. Вызывает только `Session`, когда `UnsavedChanges` согласился.
    pub fn set_project(&mut self, root: std::path::PathBuf) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Project(root));
    }

    /// Ставит запрос в очередь работ. Если очередь помнит ответ, он приходит сразу, а за ним свежий
    /// или отказ.
    pub fn query<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let reply = Arc::new(move |answer| reply(answer).into());
        let (id, owner) = (RequestId(self.effects.next_number()), C::ID);
        let prepared = PreparedQuery::new(query, reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: prepared,
        });
    }

    /// Ставит запрос `Query::with_progress`: ход работы приходит сообщениями `step` до ответа.
    pub fn query_with_progress<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        step: impl Fn(usize) -> C::Msg + Send + Sync + 'static,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let reply = Arc::new(move |answer| reply(answer).into());
        let step: ProgressReplyFn = Arc::new(move |number| step(number).into());
        let (id, owner) = (RequestId(self.effects.next_number()), C::ID);
        let prepared = PreparedQuery::with_progress(query, Some(step), reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: prepared,
        });
    }

    /// Отправляет уведомление процессу подписки; `invalidation` - какие его ответы оно делает
    /// устаревшими.
    pub fn notify(
        &mut self,
        subscription: &Subscription,
        invalidation: Invalidation,
        run: impl FnOnce(&dyn System) + Send + 'static,
    ) {
        panic_injection::checkpoint();
        let (queue, run) = (subscription.queue(), Box::new(run));
        self.effects.works.push(WorkOp::Notify {
            queue,
            invalidation,
            run,
        });
    }

    /// Объявляет устаревшими сохранённые ответы очереди `queue`, которые назвал `invalidation`:
    /// файлы сменил кто-то другой или наша команда. Для уведомлений процессу это делает `notify`.
    pub fn invalidate_answers(&mut self, queue: WorkQueue, invalidation: Invalidation) {
        panic_injection::checkpoint();
        self.effects.works.push(WorkOp::Invalidate {
            queue,
            invalidation,
        });
    }

    /// Отменяет запрос или вопрос с местом `slot`, кроме работы, которая должна дойти до конца.
    pub fn cancel(&mut self, slot: RequestSlot) {
        panic_injection::checkpoint();
        let owner = C::ID;
        self.effects.works.push(WorkOp::Cancel { owner, slot });
    }

    /// Показывает идущий запрос с местом `slot`, пока он не кончен, с подписью `label`. У показанного
    /// подпись и важность меняются.
    pub fn show_query(&mut self, slot: RequestSlot, label: UiText, rank: WorkRank) {
        panic_injection::checkpoint();
        let (owner, shown) = (C::ID, ShownQuery { label, rank });
        self.effects.works.push(WorkOp::Show { owner, slot, shown });
    }

    /// Номер новой работы, за которой компонент следит сам.
    pub fn new_work(&mut self) -> WorkId {
        WorkId {
            component: C::ID,
            number: self.effects.next_number(),
        }
    }

    pub fn subscribe<S: SubscriptionSource>(
        &mut self,
        source: S,
        make_msg: impl Fn(S::Item) -> C::Msg + Send + Sync + 'static,
    ) -> Subscription {
        panic_injection::checkpoint();
        let (subscription, new_subscription) =
            Subscription::open(self.effects.next_number(), source, move |item| {
                make_msg(item).into()
            });
        self.effects.works.push(WorkOp::Subscribe(new_subscription));
        panic_injection::checkpoint_at(C::ID, ComponentCall::Subscribed);

        subscription
    }

    /// Задаёт вопрос службе `S`; ответ приходит сообщением `reply`.
    pub fn ask<S: Service>(
        &mut self,
        question: impl Into<S::Question>,
        slot: RequestSlot,
        reply: impl Fn(Reply<S::Reply>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let id = QuestionId(self.effects.next_number());
        let open_question = OpenQuestion {
            owner: C::ID,
            service: S::ID,
            slot,
            on_service_reset: reply(Reply::ServiceReset).into(),
        };
        let responder = Responder::new(id, C::ID, Arc::new(move |answer| reply(answer).into()));
        let msg = S::question_msg(question.into(), responder).into();
        self.effects.works.push(WorkOp::Ask {
            id,
            question: Box::new(open_question),
        });
        self.effects.steps.push(Step::Ask { id, msg });
    }

    /// Даёт последний ответ на вопрос.
    pub fn answer(&mut self, responder: Responder<C>, reply: Reply<C::Reply>)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (responder.id, (responder.reply)(reply));
        self.effects.steps.push(Step::FinalReply { id, msg });
    }

    /// Даёт ответ, за которым будут ещё: вопрос остаётся открытым. В одном вызове с
    /// `answer_with_query` ответ пропадёт: запрос занимает место вопроса раньше.
    pub fn answer_partially(&mut self, responder: &Responder<C>, reply: C::Reply)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (responder.id, (responder.reply)(Reply::Answered(reply)));
        self.effects.steps.push(Step::PartialReply { id, msg });
    }

    /// Вместо ответа ставит запрос от имени спросившего: он занимает место вопроса, а его ответы
    /// уходят спросившему.
    pub fn answer_with_query<V: Send + 'static>(
        &mut self,
        responder: Responder<C>,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Reply + Send + Sync + 'static,
    ) where
        C: Service,
    {
        panic_injection::checkpoint();
        let Responder {
            id,
            reply: send_reply,
            ..
        } = responder;
        let prepared = PreparedQuery::new(
            query,
            Arc::new(move |answer| send_reply(Reply::Answered(reply(answer)))),
        );
        self.effects.works.push(WorkOp::AnswerWithQuery {
            question: id,
            query: prepared,
        });
    }
}
