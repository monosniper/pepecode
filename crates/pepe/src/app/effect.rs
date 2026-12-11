//! Эффекты: что обработчик компонента просит сделать после себя - другому компоненту, всем
//! (факт о своём состоянии), окну или отрисовке - и их исполнение.

use std::{marker::PhantomData, path::PathBuf, sync::Arc};

use pepe_core::Change;

use pepe_ui::{
    paint::{FontBase, Painter, Target},
    picture::Picture,
};
use softbuffer::Surface;
use winit::{
    event_loop::OwnedDisplayHandle,
    window::{ResizeDirection, Window},
};

use super::ask::{self, Asker, By, Ticket};
use super::component::{Component, Listed, Mark, Step};
use super::{App, Event, Msg, Part, Proxy};
use crate::{
    config::{msg::SettingsDiff, settings::Settings},
    editor::texts::msg::{Caret, Doc, Placement, TextsState},
    layout::msg::Split,
    search::prompt::msg::Hit,
    search::prompt::msg::PromptKind,
    vcs::git::Blames,
};

/// Фоновая работа: тело потока и отказ породившему, если поток кончится без последнего ответа.
pub(crate) struct Job {
    work: Box<dyn FnOnce(Outlet) + Send>,
    lost: Option<Msg>,
}

impl Job {
    /// Тело потока; события - в очередь окна `proxy`.
    pub(super) fn start(self, proxy: Proxy) {
        (self.work)(Outlet {
            proxy,
            lost: self.lost,
        });
    }

    /// Отказ потока, упавшего до начала: работа не исполняется.
    #[cfg(test)]
    pub(super) fn lost(self) -> Option<Msg> {
        self.lost
    }
}

/// Выход потока: очередь событий окна и отказ, который уходит, если поток кончился без
/// последнего ответа (упал), ровно один раз.
pub(crate) struct Outlet {
    proxy: Proxy,
    lost: Option<Msg>,
}

impl Drop for Outlet {
    fn drop(&mut self) {
        if let Some(lost) = self.lost.take() {
            log!("поток кончился без ответа: отказ {lost:?}");
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = self.proxy.send_event(Event::Reply(lost));
        }
    }
}

/// Факт: отправитель сообщает о своём состоянии всем (plan.md 3.2, 3.11).
#[derive(Debug)]
pub(crate) enum Fact {
    /// Текст открыт.
    Opened(Doc),
    /// Текст сменился; `changes` - правки от номера прошлого факта о нём до нынешнего, пустые -
    /// разрыв (перечитан, переехал, правок больше, чем помнит буфер).
    Edited { doc: Doc, changes: Arc<[Change]> },
    /// Курсор, выделение и видимые строки показанного текста.
    Caret(Caret),
    /// Текст `path` закрыт; `dir_still_open` - в его каталоге есть другой открытый текст,
    /// `placement` - место в нём для следующего открытия.
    Closed {
        path: PathBuf,
        dir_still_open: bool,
        placement: Option<Placement>,
    },
    /// Файл `path` не открылся.
    OpenFailed(#[expect(dead_code, reason = "путь читают Talk (Т12б), Search (Т11в)")] PathBuf),
    /// Текст `path` записан в состоянии `state`; `clean` - правок после снимка нет.
    Saved {
        path: PathBuf,
        #[expect(
            dead_code,
            reason = "номер состояния записанного держателям не нужен до Т4б"
        )]
        state: u64,
        clean: bool,
    },
    /// Повтор после сброса: все открытые тексты и курсор показанного.
    Resynced(TextsState),
    /// Показан текст `path` с клавишами, `other` - в другой панели; `covered` - основная
    /// область закрыта экраном настроек.
    Shown {
        path: Option<PathBuf>,
        other: Option<PathBuf>,
        covered: bool,
    },
    /// Открыт проект с этим корнем.
    #[expect(dead_code, reason = "корень читают получатели ProjectOpened (Т14а)")]
    ProjectOpened(PathBuf),
    /// Действуют настройки: что в них сменилось против прежних.
    Configured(Arc<Settings>, SettingsDiff),
    /// Сменилась хранимая раскладка окна.
    #[expect(dead_code, reason = "раскладку читают получатели Laid (Т17б)")]
    Laid(Split),
    /// Пользователь что-то сделал: нажал клавишу, кнопку, повернул колесо, сдвинул указатель.
    Acted { input: InputKind },
    /// Компонент запаниковал и сброшен: обязательства перед ним снимаются, билеты к нему
    /// забываются.
    Reset(Part),
}

/// Слой ввода компонента (plan.md 3.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Drag,
    KeysRecording,
    Modal,
    Permit,
    Menu,
    Completion,
    Question,
    Keys,
    Setup,
    Prompt,
    PromptList,
    Peek,
    Search,
    Signature,
    Overloads,
    Carets,
    Opening,
    Welcome,
    Tree,
    Viewer,
    Editor,
}

/// Набор активных слоёв.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layers(u32);

impl Layers {
    pub(crate) fn with(self, layer: Layer) -> Layers {
        Layers(self.0 | 1 << layer as u32)
    }

    /// С `layer`, если `on`.
    pub(crate) fn when(self, on: bool, layer: Layer) -> Layers {
        if on { self.with(layer) } else { self }
    }

    pub(crate) fn join(self, other: Layers) -> Layers {
        Layers(self.0 | other.0)
    }

    pub(crate) fn has(self, layer: Layer) -> bool {
        self.0 & 1 << layer as u32 != 0
    }
}

/// Вид ввода, о котором говорит `Fact::Acted`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    Key,
    #[expect(dead_code, reason = "кнопки, колесо и указатель - Т25а")]
    Button,
    #[expect(dead_code, reason = "кнопки, колесо и указатель - Т25а")]
    Wheel,
    #[expect(dead_code, reason = "кнопки, колесо и указатель - Т25а")]
    Move,
}

/// Кому факт: всем или только одному (повтор состояния сброшенному держателю).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Audience {
    All,
    Only(Part),
}

/// Ждать ли поток при выходе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    Detach,
    JoinOnExit,
}

/// Просьба к окну.
#[expect(dead_code, reason = "окно - Т25а")]
#[derive(Debug)]
pub(crate) enum WindowOp {
    Exit,
    /// Новое окно редактора: каталог, ревизия сравнения, подпись просмотра.
    Launch {
        root: PathBuf,
        base: Option<String>,
        label: Option<String>,
    },
    Title(String),
    DragResize(ResizeDirection),
    DragMove,
    Minimize,
    ToggleMaximize,
}

/// Просьба к отрисовке.
#[expect(dead_code, reason = "отрисовка - Т25а, Т21в")]
#[derive(Debug)]
pub(crate) enum PaintOp {
    Settings(Arc<Settings>),
    Fonts(FontBase),
    Favicon(Picture),
    Hover(Target),
}

/// Эффекты обработчика компонента `C`.
pub(crate) struct Fx<C> {
    pub(super) steps: Vec<Step>,
    pub(super) tickets: u64,
    of: PhantomData<fn() -> C>,
}

impl<C: Listed> Fx<C> {
    pub(super) fn new(tickets: u64) -> Self {
        Fx {
            steps: Vec::new(),
            tickets,
            of: PhantomData,
        }
    }

    fn effect(&mut self, effect: Effect) {
        self.steps.push(Step::Effect(effect));
    }

    /// Сообщение адресату.
    pub(crate) fn to(&mut self, msg: impl Into<Msg>) {
        self.effect(Effect::To(msg.into()));
    }

    /// Факт о своём состоянии - всем.
    pub(crate) fn fact(&mut self, fact: Fact) {
        self.effect(Effect::Fact(fact, Audience::All));
    }

    /// Вопрос компоненту `A`: билет хранит спрашивающий, `Asker` уходит в сообщение `A`.
    pub(crate) fn ask<A: Component>(&mut self) -> (Ticket, Asker<A>) {
        self.tickets += 1;

        ask::ask(C::PART, self.tickets)
    }

    /// Промежуточный ответ: вопрос остаётся открытым.
    pub(crate) fn update(&mut self, asker: &Asker<C>, answer: C::Answer) {
        self.reply(asker, answer);
    }

    /// Последний ответ: `Asker` поглощается.
    pub(crate) fn answer(&mut self, asker: Asker<C>, answer: C::Answer) {
        self.reply(&asker, answer);
        #[cfg(test)]
        ask::spent(&asker);
    }

    fn reply(&mut self, asker: &Asker<C>, answer: C::Answer) {
        let (part, ticket) = ask::address(asker);
        match Msg::answered(part, ticket, C::answer(answer)) {
            Some(msg) => self.effect(Effect::To(msg)),
            None => {
                log!("{part:?} не спрашивает: ответ {:?} отброшен", C::PART);
                #[cfg(test)]
                super::harness::broken(format!("{part:?} не спрашивает: ответ {:?}", C::PART));
            }
        }
    }

    /// Отметка отправителя для обязательства у службы.
    pub(crate) fn by(&self) -> By {
        ask::by(C::PART)
    }

    /// Фоновый поток с одним ответом: итог `job` либо, если поток упал, `lost`.
    pub(crate) fn background(
        &mut self,
        name: &'static str,
        job: impl FnOnce() -> C::Msg + Send + 'static,
        lost: C::Msg,
    ) {
        self.stream(name, move |reply| reply.last(job()), lost, Keep::Detach);
    }

    /// Фоновый поток с несколькими ответами; упал до последнего - `lost`.
    pub(crate) fn stream(
        &mut self,
        name: &'static str,
        job: impl FnOnce(Reply<C>) + Send + 'static,
        lost: C::Msg,
        keep: Keep,
    ) {
        let job = Job {
            work: Box::new(move |outlet| {
                job(Reply {
                    outlet,
                    of: PhantomData,
                })
            }),
            lost: Some(C::msg(lost)),
        };
        self.effect(Effect::Spawn(name, job, keep));
    }

    pub(crate) fn window(&mut self, op: WindowOp) {
        self.effect(Effect::Window(op));
    }

    pub(crate) fn paint(&mut self, op: PaintOp) {
        self.effect(Effect::Paint(op));
    }

    pub(crate) fn redraw(&mut self) {
        self.effect(Effect::Redraw);
    }

    /// Мост к участнику, чья задача позже: строкой выше - метка `// мост: Т<N>`.
    pub(crate) fn legacy(&mut self, name: &'static str, bridge: impl FnOnce(&mut App) + 'static) {
        self.steps.push(Step::Legacy(name, Box::new(bridge)));
    }

    /// Эффект вне шести (`Effect` сверх 3.2): уходит с переводом своей цепочки.
    pub(crate) fn push(&mut self, effect: Effect) {
        self.effect(effect);
    }

    /// Итог работы: ошибка - в строку статуса, без неё - новый кадр.
    pub(crate) fn report(&mut self, failure: Option<String>) {
        self.effect(failure.map_or(Effect::Redraw, Effect::Fail));
    }

    /// Поток, который отвечает событием цикла, без `lost`: уходит с переводом своей цепочки.
    pub(crate) fn spawn(&mut self, name: &'static str, job: impl FnOnce(Proxy) + Send + 'static) {
        let job = Job {
            work: Box::new(move |outlet: Outlet| job(outlet.proxy.clone())),
            lost: None,
        };
        self.effect(Effect::Spawn(name, job, Keep::Detach));
    }

    /// То же, итог потока - одно событие.
    pub(crate) fn legacy_background(&mut self, job: impl FnOnce() -> Event + Send + 'static) {
        self.spawn("фоновая работа", move |proxy| {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(job());
        });
    }
}

/// Ответы потока породившему его `C`. Упал до `last` - уходит отказ, ровно один раз.
pub(crate) struct Reply<C: Listed> {
    outlet: Outlet,
    of: PhantomData<fn() -> C>,
}

impl<C: Listed> Reply<C> {
    pub(crate) fn send(&self, msg: C::Msg) {
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = self.outlet.proxy.send_event(Event::Reply(C::msg(msg)));
    }

    /// Последний ответ: отказ больше не нужен.
    pub(crate) fn last(mut self, msg: C::Msg) {
        self.outlet.lost = None;
        self.send(msg);
    }

    /// Поток кончил работу без последнего ответа (очередь просьб закрыта): отказ не нужен.
    pub(crate) fn end(mut self) {
        self.outlet.lost = None;
    }
}

/// Просьба обработчика компонента.
pub(crate) enum Effect {
    /// Сообщение адресату.
    To(Msg),
    /// Факт отправителя.
    Fact(Fact, Audience),
    /// Нужен кадр.
    Redraw,
    /// Запустить фоновый поток с этим именем.
    Spawn(&'static str, Job, Keep),
    Window(WindowOp),
    Paint(PaintOp),
    /// Сообщение в строке статуса: обычное, об ошибке, о сделанном.
    Notice(String),
    Fail(String),
    Done(String),
    /// Фоновой работе в строке статуса.
    Busy(crate::chrome::busy::msg::BusyMsg),
    /// Спросить языковой сервер о слове под указателем.
    AskHover(crate::lang::hover::WordSpan),
    /// Искать по проекту набранное в окошке.
    Grep,
    /// Тексты стенограмм дописаны: факт `Edited` о них (подсветка, предпросмотр, проверка).
    Retext(Vec<PathBuf>),
    /// Проверить, не пора ли записать состояние окна и сеанса.
    Keep,
    /// У проекта есть git: нет программы - окошко нехватки.
    NeedGit,
    /// Открытая строка ввода одного из этих видов пересобирает свой список.
    RefreshPrompt(&'static [PromptKind]),
    /// Ветки origin сменились: открытый выбор ветки показывает их, выбор остаётся на той же.
    BranchesChanged,
    /// Всё на диске могло смениться (переключена ветка): ответы устарели, дерево и вкладки
    /// сверяются.
    Resync,
    /// Дописать текст во вкладку стенограммы.
    Transcribe(PathBuf, String),
    /// Сверить вкладку файла с диском.
    Recheck(PathBuf),
    /// Открыть проект в этом окне.
    SwitchProject(PathBuf),
    /// Список в панель файлов с фокусом клавиш.
    Listed(Vec<Hit>),
    /// Авторов строк файла спросили: вопрос, номер текста, показана ли вкладка.
    BlameAsked(PathBuf, u64, u64, bool),
    /// Ответ git об авторах строк файла на вопрос.
    Blamed(PathBuf, u64, Blames),
    /// Показанной вкладке нужны авторы строк, если их нет.
    BlameShown,
    /// Строки файла, изменённые от ревизии просмотра; `true` - курсор только что открытого
    /// файла встаёт на первую.
    ChangedLines(PathBuf, Vec<usize>, bool),
}

impl App {
    /// Исполняет один эффект, кроме сообщений и фактов (их доставляет исполнитель); возвращает
    /// шаги, которые вызвал он сам.
    pub(super) fn execute(&mut self, effect: Effect, mark: Mark) -> Vec<(Step, Mark)> {
        match effect {
            Effect::To(_) | Effect::Fact(..) => unreachable!("доставляет исполнитель"),
            Effect::Redraw => self.redraw(),
            Effect::Spawn(name, job, keep) => {
                let proxy = self.proxy.clone();
                let thread = crate::infra::guard::spawn(name, move || job.start(proxy));
                if keep == Keep::JoinOnExit {
                    self.fuse.join_on_exit(thread);
                }
            }
            Effect::Window(WindowOp::Exit) => self.fuse.leave(),
            Effect::Window(WindowOp::Launch { root, base, label }) => {
                let proxy = self.proxy.clone();
                crate::infra::guard::spawn("запуск окна", move || {
                    crate::project::launch(proxy, root, base, label)
                });
            }
            Effect::Window(op) => window(&self.surface, op),
            Effect::Paint(op) => {
                paint(&mut self.painter, op);
                self.redraw();
            }
            Effect::Notice(notice) => self.show_notice(notice),
            Effect::Fail(notice) => self.fail(notice),
            Effect::Done(notice) => self.done(notice),
            Effect::Busy(work) => return vec![(Step::Effect(Effect::To(work.into())), mark)],
            Effect::AskHover(word) => self.ask_info(word),
            Effect::Grep => self.grep_due(),
            Effect::Retext(paths) => {
                self.within(
                    |parts| &mut parts.texts,
                    |texts, fx| texts.announce(&paths, fx),
                );
            }
            Effect::Keep => self.keep(crate::project::session::SaveTiming::Later),
            Effect::NeedGit => self.need_git(),
            Effect::RefreshPrompt(asks) => {
                if self.parts.prompt.asking(asks) {
                    self.refresh();
                }
            }
            Effect::BranchesChanged => self.branches_changed(),
            Effect::Resync => {
                self.outdate_all();
                self.sync();
            }
            Effect::SwitchProject(root) => self.switch_project(root),
            Effect::Transcribe(script, text) => self.transcribe(&script, text),
            Effect::Recheck(path) => {
                if let Some(index) = self.parts.panes.index_of(&path) {
                    self.recheck(index);
                }
            }
            Effect::Listed(hits) => {
                self.offer(hits);
                self.focus(true);
                self.redraw();
            }
            Effect::BlameAsked(path, asked, revision, shown) => self.within(
                |parts| &mut parts.lang,
                |lang, _| lang.blame_asked(path, asked, revision, shown),
            ),
            Effect::Blamed(path, asked, lines) => {
                if self.parts.panes.index_of(&path).is_none() {
                    return Vec::new();
                }
                let done = (self.parts.lang).attempt(|lang, fx| {
                    if lang.blamed(&path, asked, lines) {
                        fx.redraw();
                    }
                });
                #[cfg(test)]
                let mark = super::harness::member(mark, Part::Lang);
                return match done {
                    Ok(((), steps)) => steps.into_iter().map(|step| (step, mark)).collect(),
                    Err(fallen) => self.fell(vec![fallen], mark),
                };
            }
            Effect::BlameShown => self.blame_shown(),
            Effect::ChangedLines(path, lines, first) => self.changed_lines(path, lines, first),
        }

        Vec::new()
    }
}

/// Просьба к окну, кроме выхода и нового окна; окна ещё нет - ничего.
fn window(surface: &Option<Surface<OwnedDisplayHandle, Window>>, op: WindowOp) {
    let Some(surface) = surface else {
        return;
    };
    let window = surface.window();
    match op {
        WindowOp::Exit | WindowOp::Launch { .. } => unreachable!("исполняет цикл"),
        WindowOp::Title(title) => window.set_title(&title),
        WindowOp::DragResize(direction) => {
            if let Err(error) = window.drag_resize_window(direction) {
                log!("протяжка края окна не началась: {error}");
            }
        }
        WindowOp::DragMove => {
            if let Err(error) = window.drag_window() {
                log!("перенос окна не начался: {error}");
            }
        }
        WindowOp::Minimize => window.set_minimized(true),
        WindowOp::ToggleMaximize => window.set_maximized(!window.is_maximized()),
    }
}

fn paint(painter: &mut Painter, op: PaintOp) {
    match op {
        PaintOp::Settings(settings) => {
            painter.set_theme(settings.theme);
            painter.set_keys(settings.keymap.labels());
            painter.set_code_zoom(settings.code_zoom());
        }
        PaintOp::Fonts(fonts) => painter.system_fonts(fonts),
        PaintOp::Favicon(picture) => painter.favicon(picture),
        PaintOp::Hover(target) => painter.hover(target),
    }
}
