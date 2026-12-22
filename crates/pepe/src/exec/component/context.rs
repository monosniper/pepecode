//! Контекст доставки `Cx`: чтение опубликованного, сообщения, ввод, работы, вопросы службам.

use super::*;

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

    pub(in crate::exec) fn touch(&mut self, key: ViewId) {
        self.effects.touched_views.insert(key);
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

    /// Фокус - области `area`; у строки, которая его взяла, просьба его не отнимает.
    pub fn focus(&mut self, area: AreaKey) {
        panic_injection::checkpoint();
        let pointer = false;
        self.effects.steps.push(Step::Focus { area, pointer });
    }

    /// Действие - области `at` или её предку, затем обработчику по умолчанию.
    pub fn act(&mut self, act: Action, spot: HitSpot, at: AreaKey) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Action(act, spot, at));
    }

    /// Нажатая область захватывает указатель до отпускания: зовётся в доставке нажатия.
    pub fn capture_pointer(&mut self, grab: PointerCapture) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::CapturePointer(C::ID, grab));
    }

    /// Захваченный указатель больше не нужен: шагов перетаскивания и отпускания не будет.
    pub fn release_pointer(&mut self) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::ReleasePointer(C::ID));
    }

    pub fn window(&mut self, op: WindowOp) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Window(op));
    }

    /// Текст - в буфер обмена: его ждать не надо, а прежнее чтение буфера запись не обгонит.
    pub fn copy(&mut self, clip: impl Into<ClipboardText>) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Copy(clip.into()));
    }

    /// Чтение буфера обмена: несколько идут по порядку просьб, копия за ними их не меняет.
    pub fn paste(&mut self, reply: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static) {
        self.query(Query::paste(), move |answer| {
            reply(match answer {
                Answer::Fresh(pasted) | Answer::Cached(pasted) => pasted,
                Answer::Failed => Err(t(UiText::ClipboardStopped).into()),
            })
        });
    }

    /// Действия не сделать: причина - пользователю.
    pub fn refuse(&mut self, why: UiText) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::Event(Event::Exec(ExecEvent::ActionRefused(why))));
    }

    pub fn answer_file_question(&mut self, key: FileQuestionId, choice: usize) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::FileQuestionAnswered { key, choice });
    }

    /// Окно закрывается: ввода нет, начатое доходит до конца.
    pub fn exit(&mut self) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Exit);
    }

    /// Открыт проект `root`: корень публикует исполнитель, просит один `Session`, когда
    /// `UnsavedChanges` согласился.
    pub fn set_project(&mut self, root: std::path::PathBuf) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Project(root));
    }

    /// Запрос очереди работ: сохранённый ответ, если очередь его помнит, затем свежий или отказ.
    pub fn query<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let reply = Arc::new(move |answer| reply(answer).into());
        let (id, owner) = (RequestId(self.effects.next_number()), C::ID);
        let start = PreparedQuery::new(query, reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: start,
        });
    }

    /// Запрос работы с ходом (`Query::with_progress`): номера шагов - сообщениями `step` до ответа.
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
        let start = PreparedQuery::with_progress(query, Some(step), reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: start,
        });
    }

    /// Уведомление процессу `sub` и что оно сменило для его ответов.
    pub fn notify(
        &mut self,
        sub: &Subscription,
        invalidation: Invalidation,
        run: impl FnOnce(&dyn System) + Send + 'static,
    ) {
        panic_injection::checkpoint();
        let (queue, run) = (sub.queue(), Box::new(run));
        self.effects.works.push(WorkOp::Notify {
            queue,
            invalidation,
            run,
        });
    }

    /// Снаружи что-то сменилось не нашей работой или нашей командой: сохранённые ответы очереди
    /// работ `queue` о том, что назвал `invalidation`, устарели. Уведомление процесса старит их само:
    /// `notify`.
    pub fn invalidate_answers(&mut self, queue: WorkQueue, invalidation: Invalidation) {
        panic_injection::checkpoint();
        self.effects.works.push(WorkOp::Invalidate {
            queue,
            invalidation,
        });
    }

    /// Запрос или вопрос с местом `slot` не нужен; работу, которая должна дойти до конца, это не
    /// отменяет.
    pub fn cancel(&mut self, slot: RequestSlot) {
        panic_injection::checkpoint();
        let owner = C::ID;
        self.effects.works.push(WorkOp::Cancel { owner, slot });
    }

    pub fn subscribe<S: SubscriptionSource>(
        &mut self,
        stream: S,
        item: impl Fn(S::Item) -> C::Msg + Send + Sync + 'static,
    ) -> Subscription {
        panic_injection::checkpoint();
        let (sub, open) = Subscription::open(self.effects.next_number(), stream, move |it| {
            item(it).into()
        });
        self.effects.works.push(WorkOp::Subscribe(open));
        panic_injection::checkpoint_at(C::ID, ComponentCall::Subscribed);

        sub
    }

    /// Вопрос службе `S`; ответ - сообщением `reply`.
    pub fn ask<S: Service>(
        &mut self,
        question: S::Question,
        slot: RequestSlot,
        reply: impl Fn(Reply<S::Reply>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let id = QuestionId(self.effects.next_number());
        let asked = OpenQuestion {
            owner: C::ID,
            service: S::ID,
            slot,
            on_service_reset: reply(Reply::ServiceReset).into(),
        };
        let responder = Responder::new(id, C::ID, Arc::new(move |answer| reply(answer).into()));
        let msg = S::question_msg(question, responder).into();
        self.effects.works.push(WorkOp::Ask {
            id,
            question: asked,
        });
        self.effects.steps.push(Step::Ask { id, msg });
    }

    /// Последний ответ спросившему.
    pub fn answer(&mut self, responder: Responder<C>, reply: Reply<C::Reply>)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (responder.id, (responder.reply)(reply));
        self.effects.steps.push(Step::FinalReply { id, msg });
    }

    /// Ответ, за которым будут ещё: вопрос остаётся.
    pub fn answer_partially(&mut self, responder: &Responder<C>, reply: C::Reply)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (responder.id, (responder.reply)(Reply::Answered(reply)));
        self.effects.steps.push(Step::PartialReply { id, msg });
    }

    /// Вместо своего ответа - запрос от имени спросившего: его место, его ответы.
    pub fn answer_with_query<V: Send + 'static>(
        &mut self,
        responder: Responder<C>,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Reply + Send + Sync + 'static,
    ) where
        C: Service,
    {
        panic_injection::checkpoint();
        let Responder { id, reply: to, .. } = responder;
        let start = PreparedQuery::new(query, Arc::new(move |it| to(Reply::Answered(reply(it)))));
        self.effects.works.push(WorkOp::AnswerWithQuery {
            question: id,
            query: start,
        });
    }
}
