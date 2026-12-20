//! Обвязка сценариев (plan.md 3.12, 3.13): обстановка `Scene`, прогон `Harness` без потоков,
//! часов и окна, трасса исполнителя деревом и сравнение двух порядков получателей фактов.
//! Сценарии цепочек и тесты сброса компонентов ходят только через неё.

#[cfg(test)]
pub(crate) use bench::*;
#[cfg(all(feature = "measure", not(test)))]
pub(crate) use timing::{edits, grammars, ranking, rows, screen, wrap};

#[cfg(test)]
mod bench {
    use std::{
        cell::{Cell, RefCell},
        collections::{BTreeSet, VecDeque},
        fmt::{self, Debug},
        fs,
        path::{Path, PathBuf},
        sync::{OnceLock, mpsc},
        time::{Duration, Instant},
    };

    pub(crate) use crate::app::Part;
    use crate::app::ask::Ticket;
    use crate::app::component::{Listed, Screen, Slot, Step as Stacked};
    use crate::app::effect::Audience;
    use crate::app::effect::{self, Effect};
    use crate::app::{App, Event, Fact, Msg, Parts, Proxy};
    use crate::chrome::need::msg::NeedMsg;
    /// Кнопка и колесо указателя - данные входа обвязки `press`, `wheel`.
    pub(crate) use crate::editor::pointer::msg::Button;
    use crate::editor::texts::msg::{How, TextsMsg};
    use crate::editor::{Panes, Texts};
    use crate::infra::{proxy::EventLoopClosed, util::TempDir};
    /// Место нажатия в окошке - данные входа `PopupMsg::ModalPress` для сценариев.
    pub(crate) use crate::paint::{KeySpot, ModalSpot, Spot, Target, Zone};
    use crate::session::state as session;
    use pepe_lib::config::settings::{self, Settings};
    pub(crate) use pepe_lib::editor::scroll::WheelInput;
    use pepe_lib::session::places::Placement;
    pub(crate) use pepe_ui::keys::{Act, Mods};

    /// Порядок получателей факта и исполнения их следствий (3.6).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Order {
        Forward,
        Reverse,
    }

    /// Доставка, на которой компонент упадёт: вариант его сообщения, факт, имя срока.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Step {
        Msg(&'static str),
        Fact(&'static str),
        Deadline(&'static str),
        /// Первая же доставка (`Harness::fall`).
        Now,
    }

    /// Вид доставки компоненту.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Kind {
        Msg,
        Fact,
        Deadline,
    }

    impl Step {
        /// Доставка `kind` с записью `debug` (`Debug` сообщения или факта, имя срока) - эта.
        pub(crate) fn matches(&self, kind: Kind, debug: &str) -> bool {
            match (self, kind) {
                (Step::Msg(name), Kind::Msg) | (Step::Fact(name), Kind::Fact) => {
                    variant(debug) == *name
                }
                (Step::Deadline(name), Kind::Deadline) => debug == *name,
                _ => false,
            }
        }
    }

    /// Запущенный, не исполненный поток: владелец и имя.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Job {
        pub part: Part,
        pub name: &'static str,
    }

    /// Исполненный поток с отложенными ответами (`hold`).
    pub(crate) struct Held {
        job: Job,
        events: Vec<Event>,
    }

    /// Кто пишет запись трассы: компонент, цикл (вход окна, маршрутизатор) или исполнитель.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) enum Source {
        Part(Part),
        #[default]
        Loop,
        Executor,
    }

    impl From<Part> for Source {
        fn from(part: Part) -> Source {
            Source::Part(part)
        }
    }

    impl fmt::Display for Source {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            match self {
                Source::Part(part) => write!(f, "{part:?}"),
                Source::Loop => f.write_str("Цикл"),
                Source::Executor => f.write_str("Исполнитель"),
            }
        }
    }

    /// Место шага в трассе: узел-родитель (`None` - корень) и кто записал шаг.
    #[derive(Clone, Copy, Debug, Default)]
    pub(crate) struct Mark {
        under: Option<usize>,
        by: Source,
    }

    /// Запись трассы.
    struct Node {
        parent: Option<usize>,
        by: Source,
        text: String,
    }

    /// Состояние прогона, которое видит исполнитель: часы, окно, порядок, трасса, задания.
    struct Rig {
        order: Order,
        now: Instant,
        screen: Screen,
        /// Просьбы к окну с прошлого чтения (`Harness::asked`).
        asked: Vec<String>,
        recording: bool,
        nodes: Vec<Node>,
        /// Открытые узлы внешних событий старого пути и мостов: шаги вне обработчиков - под ними.
        open: Vec<Mark>,
        /// Ответ потока, который сейчас доставляет цикл: его сообщение - сам корень `reply`.
        reply: Option<String>,
        jobs: VecDeque<(Job, effect::Job)>,
        /// Эффекты окна и отрисовки: корень и запись `Debug`.
        ops: Vec<(usize, String)>,
        /// Впрыски паники, которые ещё не сработали.
        armed: Vec<(Part, Step)>,
        /// Компоненты по именам.
        parts: Vec<(String, Part)>,
        /// Нарушения модели, найденные исполнителем и вопросами: ошибка события сценария.
        broken: Vec<String>,
        /// Билеты, по которым дан последний ответ.
        answered: Vec<Ticket>,
        /// Билеты брошенных без последнего ответа `Asker`: спрашивающий не должен их ждать.
        abandoned: Vec<Ticket>,
        /// Подложные языковые серверы по модулям языков и их сказанное, ещё не доставленное:
        /// номер запуска и сообщение.
        servers: Vec<(usize, fake::Replies)>,
        said: VecDeque<(u64, serde_json::Value)>,
        /// Номер запуска подложного сервера, который слышал последним: его говорит `Harness::say`.
        speaker: Option<u64>,
        /// Корень проекта обстановки: им заменяется `<проект>` в сказанном подложным сервером.
        root: Option<PathBuf>,
    }

    impl Rig {
        /// Адресат сообщения по записи `Debug`: `Texts(Open { .. })` -> `Texts`.
        fn part(&self, msg: &str) -> Part {
            let name = variant(msg);
            let found = self.parts.iter().find(|(known, _)| known == name);

            found.map(|(_, part)| *part).expect("адресат из списка")
        }
    }

    thread_local! {
        static RIG: RefCell<Option<Rig>> = const { RefCell::new(None) };
        /// Окно теста старого пути без дисплея.
        static WINDOW: Cell<Option<Screen>> = const { Cell::new(None) };
    }

    fn with<R>(work: impl FnOnce(&mut Rig) -> R) -> Option<R> {
        RIG.with_borrow_mut(|rig| rig.as_mut().map(work))
    }

    /// Начало часов обвязки: одно на процесс, оба прохода сценария идут от него.
    fn start() -> Instant {
        static T0: OnceLock<Instant> = OnceLock::new();

        *T0.get_or_init(Instant::now)
    }

    /// Окно обвязки.
    const SCREEN: Screen = Screen {
        width: 1280,
        height: 800,
        factor: 1.0,
        maximized: false,
    };

    /// Предел шагов `run_all` и `advance`: больше - задания или сроки не кончаются.
    const LIMIT: usize = 10_000;

    /// Корень проекта обстановки в тексте сеанса и в сводке.
    const PROJECT: &str = "<проект>";
    /// Каталог файла настроек обстановки в сводке.
    const CONFIG: &str = "<настройки>";
    /// Каталог состояния прогона в сводке.
    const STATE: &str = "<состояние>";
    /// Файл настроек обстановки в `Scene::open`/`Scene::edited`.
    pub(crate) const SETTINGS: &str = "<файл настроек>";

    /// Номера текстов прогона: с этого, свои в каждом проходе.
    const REVISIONS: u64 = 1 << 40;

    /// Подложной языковой сервер (`Scene::server`): ответы списком, без процесса.
    pub(crate) mod fake {
        use std::ffi::OsString;

        use serde_json::{Value, json};

        use super::with;

        /// Ответы подложного сервера: на запрос метода - `result`, на уведомление метода -
        /// сообщение сервера целиком; запрос без ответа в списке ждёт. `<проект>` в строках
        /// значений - корень проекта обстановки.
        #[derive(Clone, Debug, Default)]
        pub(crate) struct Replies(Vec<(&'static str, Value)>);

        impl Replies {
            pub(crate) fn new() -> Self {
                Self::default()
            }

            /// На сообщение метода `method` - `value`.
            pub(crate) fn on(mut self, method: &'static str, value: Value) -> Self {
                self.0.push((method, value));
                self
            }
        }

        /// Команда подложного сервера модуля `module`.
        fn named(module: usize) -> Vec<OsString> {
            vec![format!("подложной сервер {module}").into()]
        }

        /// Команда подложного сервера модуля `module`, если он есть в обстановке.
        pub(crate) fn command(module: usize) -> Option<Vec<OsString>> {
            let known = with(|rig| rig.servers.iter().any(|(known, _)| *known == module));

            known.unwrap_or(false).then(|| named(module))
        }

        /// Ответы подложного сервера с командой `command`.
        pub(crate) fn replies(command: &[OsString]) -> Option<Replies> {
            let found = with(|rig| {
                (rig.servers.iter())
                    .find(|(module, _)| named(*module) == command)
                    .map(|(_, replies)| replies.clone())
            });

            found.flatten()
        }

        /// Подложной сервер `id` получил `message`: ответ по списку - в очередь сказанного.
        pub(crate) fn heard(id: u64, replies: &Replies, message: &Value) {
            let Some(method) = message.get("method").and_then(Value::as_str) else {
                return;
            };
            let Some((_, value)) = replies.0.iter().find(|(known, _)| *known == method) else {
                return;
            };
            let said = match message.get("id") {
                Some(asked) => json!({"jsonrpc": "2.0", "id": asked, "result": value}),
                None => value.clone(),
            };
            with(|rig| {
                rig.speaker = Some(id);
                rig.said.push_back((id, placed(rig, &said)));
            });
        }

        /// `said` с корнем проекта обстановки вместо `<проект>`.
        pub(super) fn placed(rig: &super::Rig, said: &Value) -> Value {
            let Some(root) = &rig.root else {
                return said.clone();
            };
            let root = serde_json::to_string(&root.display().to_string()).expect("строка в JSON");
            let text = said
                .to_string()
                .replace(super::PROJECT, root.trim_matches('"'));

            serde_json::from_str(&text).expect("сказанное с корнем - JSON")
        }
    }

    // Точки исполнителя (`component.rs`): без прогона - ничего.

    pub(crate) fn now() -> Option<Instant> {
        with(|rig| rig.now)
    }

    /// Окно прогона; без прогона - окно теста старого пути, если его задали.
    pub(crate) fn screen() -> Option<Screen> {
        with(|rig| rig.screen).or_else(|| WINDOW.get())
    }

    /// Тест старого пути рисует и раскладывает под окно `screen`.
    pub(crate) fn window(screen: Screen) {
        WINDOW.set(Some(screen));
    }

    /// Окно просят об `op`.
    pub(crate) fn asked(op: &effect::WindowOp) {
        with(|rig| rig.asked.push(words(op)));
    }

    fn words(op: &effect::WindowOp) -> String {
        use effect::WindowOp;
        match op {
            WindowOp::Exit => "выход".into(),
            WindowOp::Launch { root, base, label } => {
                let more = [("ревизия", base), ("подпись", label)]
                    .map(|(name, value)| value.as_ref().map(|value| format!(" {name} {value:?}")));
                let more: String = more.into_iter().flatten().collect();
                format!("ещё одно окно {}{more}", root.display())
            }
            WindowOp::Title(title) => format!("заголовок {title:?}"),
            WindowOp::DragResize(side) => format!("протяжка края {side:?}"),
            WindowOp::DragMove => "перенос окна".into(),
            WindowOp::Minimize => "свернуть".into(),
            WindowOp::ToggleMaximize => "развернуть или вернуть".into(),
        }
    }

    /// Впрыск в `part` сработал.
    pub(crate) fn sprung(part: Part) {
        with(|rig| rig.armed.retain(|(armed, _)| *armed != part));
    }

    /// Нарушение модели: ошибка события сценария (исполнитель паники ловит сам).
    pub(crate) fn broken(what: String) {
        with(|rig| rig.broken.push(what));
    }

    /// Последний ответ по билету дан.
    pub(crate) fn answered(ticket: Ticket) {
        with(|rig| rig.answered.push(ticket));
    }

    /// `Asker` билета `ticket` кончился: без последнего ответа - брошен.
    pub(crate) fn dropped(ticket: Ticket) {
        with(
            |rig| match rig.answered.iter().position(|known| *known == ticket) {
                Some(at) => {
                    rig.answered.swap_remove(at);
                }
                None => rig.abandoned.push(ticket),
            },
        );
    }

    /// Запись `Debug` без пробелов: по ней ищутся билеты и обязательства.
    fn squeezed(text: &str) -> String {
        text.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// После рассылки `Reset(fallen)`: обязательств перед ним нет - ни билетов к нему, ни его
    /// вопросов и работ у служб (3.10 (а), (б)).
    pub(crate) fn reset_done(parts: &Parts, fallen: Part) {
        if with(|_| ()).is_none() {
            return;
        }
        let all = squeezed(&format!("{parts:#?}"));
        let owed = [
            format!("Asker{{part:{fallen:?},"),
            format!("By{{part:{fallen:?},}}"),
        ];
        let waits = all.match_indices("Ticket{").any(|(at, _)| {
            all[at..]
                .split('}')
                .next()
                .is_some_and(|t| t.ends_with(&format!("to:{fallen:?},")))
        });
        for owed in owed.iter().filter(|owed| all.contains(owed.as_str())) {
            broken(format!(
                "после Reset({fallen:?}) осталось обязательство {owed}"
            ));
        }
        if waits {
            broken(format!("после Reset({fallen:?}) ждут ответа от него"));
        }
        // Временная вкладка предпросмотра `Search` у `Texts`: метка и открытие с `how.peek`.
        if fallen != Part::Search {
            return;
        }
        let texts = squeezed(&format!("{:#?}", Has::<Texts>::part(parts)));
        let how = |how: &str| {
            how.split('}')
                .next()
                .is_some_and(|how| how.contains("peek:true"))
        };
        if texts.contains("peek:Some(") || texts.split("How{").skip(1).any(how) {
            broken("после Reset(Search) у Texts осталась временная вкладка предпросмотра".into());
        }
    }

    /// Получатели факта в порядке прогона.
    pub(crate) fn ordered<T>(mut parts: Vec<T>) -> Vec<T> {
        if with(|rig| rig.order == Order::Reverse) == Some(true) {
            parts.reverse();
        }

        parts
    }

    fn node(mark: Mark, by: Source, text: String) -> Option<usize> {
        with(|rig| {
            rig.recording.then(|| {
                rig.nodes.push(Node {
                    parent: mark.under,
                    by,
                    text,
                });
                rig.nodes.len() - 1
            })
        })
        .flatten()
    }

    /// Шаги вне обработчика: маршрутизатор над компонентом `part` или цикл.
    pub(crate) fn opened(part: Option<Part>) -> Mark {
        let by = part.map_or(Source::Loop, Source::Part);
        let under = with(|rig| rig.open.last().and_then(|top| top.under)).flatten();

        Mark { under, by }
    }

    /// Такт исполнителя вне обработчика (`Fact::Frame`).
    pub(crate) fn executor() -> Mark {
        let under = with(|rig| rig.open.last().and_then(|top| top.under)).flatten();

        Mark {
            under,
            by: Source::Executor,
        }
    }

    pub(crate) fn member(mark: Mark, part: Part) -> Mark {
        Mark {
            by: Source::Part(part),
            ..mark
        }
    }

    pub(crate) fn to(mark: Mark, msg: &Msg) -> Mark {
        let debug = format!("{msg:?}");
        let Some(by) = with(|rig| Source::Part(rig.part(&debug))) else {
            return mark;
        };
        let reply = with(|rig| rig.reply.take_if(|reply| *reply == debug).is_some());
        if reply == Some(true) {
            return Mark { by, ..mark };
        }
        let text = format!("to({}, {by}, \"{}\")", mark.by, variant(inner(&debug)));

        Mark {
            under: node(mark, mark.by, text).or(mark.under),
            by,
        }
    }

    pub(crate) fn fact(mark: Mark, fact: &Fact) -> Mark {
        let text = format!("fact({}, \"{}\")", mark.by, variant(&format!("{fact:?}")));

        Mark {
            under: node(mark, mark.by, text).or(mark.under),
            ..mark
        }
    }

    pub(crate) fn panic(mark: Mark, by: Source) -> Mark {
        let under = node(mark, by, format!("panic({by})")).or(mark.under);

        Mark {
            under,
            by: Source::Executor,
        }
    }

    pub(crate) fn deadline(part: Part, name: &str) -> Mark {
        let by = Source::Part(part);
        let root = Mark { under: None, by };
        let text = format!("deadline({by}, \"{name}\")");

        Mark {
            under: node(root, by, text),
            by,
        }
    }

    /// Открытый узел моста: закрывается, когда мост кончился.
    pub(crate) struct Open(bool);

    impl Drop for Open {
        fn drop(&mut self) {
            if self.0 {
                with(|rig| rig.open.pop());
            }
        }
    }

    pub(crate) fn enter(mark: Mark, name: &str) -> Open {
        let under = node(mark, mark.by, format!("legacy(\"{name}\")"));
        let open = Mark {
            under: under.or(mark.under),
            by: Source::Loop,
        };

        Open(with(|rig| rig.open.push(open)).is_some())
    }

    /// Шаг до исполнения: поток - в очередь обвязки, эффекты окна и отрисовки - в трассу;
    /// `None` - шаг взят обвязкой.
    pub(crate) fn pass(step: Stacked, mark: Mark) -> Option<Stacked> {
        RIG.with_borrow_mut(|rig| {
            let Some(rig) = rig.as_mut() else {
                return Some(step);
            };
            let (kind, debug) = match &step {
                Stacked::Effect(Effect::Spawn(name, ..)) => ("spawn", (*name).to_owned()),
                Stacked::Effect(Effect::Window(op)) => ("window", format!("{op:?}")),
                Stacked::Effect(Effect::Paint(op)) => ("paint", format!("{op:?}")),
                _ => return Some(step),
            };
            let name = match kind {
                "spawn" => debug.clone(),
                _ => variant(&debug).to_owned(),
            };
            let at = rig.recording.then(|| {
                rig.nodes.push(Node {
                    parent: mark.under,
                    by: mark.by,
                    text: format!("{kind}({}, \"{name}\")", mark.by),
                });
                rig.nodes.len() - 1
            });
            match step {
                Stacked::Effect(Effect::Spawn(name, job, _)) => {
                    let Source::Part(part) = mark.by else {
                        panic!("поток {name} без владельца");
                    };
                    rig.jobs.push_back((Job { part, name }, job));
                    None
                }
                step => {
                    if let Some(at) = at {
                        let root = root(&rig.nodes, at);
                        rig.ops.push((root, debug));
                    }
                    // Новое окно обвязка не открывает: запись в трассе - весь его след.
                    if let Stacked::Effect(Effect::Window(op)) = &step
                        && matches!(op, effect::WindowOp::Launch { .. })
                    {
                        rig.asked.push(words(op));
                        return None;
                    }
                    Some(step)
                }
            }
        })
    }

    fn root(nodes: &[Node], mut at: usize) -> usize {
        while let Some(parent) = nodes[at].parent {
            at = parent;
        }

        at
    }

    /// Имя варианта из записи `Debug`: `Open { .. }` -> `Open`.
    fn variant(debug: &str) -> &str {
        let end = debug
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(debug.len());

        &debug[..end]
    }

    /// Запись `Debug` внутри внешнего варианта: `Texts(Open { .. })` -> `Open { .. }`.
    fn inner(debug: &str) -> &str {
        debug
            .split_once('(')
            .map_or(debug, |(_, rest)| rest.strip_suffix(')').unwrap_or(rest))
    }

    impl<C: Debug> Debug for Slot<C> {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            (**self).fmt(f)
        }
    }

    impl<C: Listed> Slot<C> {
        /// Доставка `kind` с записью `debug` пришла: взведённый на неё впрыск сработает в
        /// следующем `attempt`.
        pub(crate) fn arrive(&mut self, kind: Kind, debug: impl FnOnce() -> String) {
            if (self.trap.as_ref()).is_some_and(|trap| trap.matches(kind, &debug())) {
                self.trap = None;
                self.sprung = true;
                sprung(C::PART);
            }
        }
    }

    pub(crate) use crate::app::component::Has;

    /// Обстановка сценария: строится до первого события, записей в трассе не даёт.
    pub(crate) struct Scene {
        files: Option<Vec<(String, String)>>,
        git: bool,
        tools: Option<Vec<String>>,
        settings: Option<String>,
        open: Vec<String>,
        edited: Vec<(String, String)>,
        changed: Vec<(String, String)>,
        placements: Vec<(String, Placement)>,
        session: String,
        tree: Option<String>,
        servers: Vec<(usize, fake::Replies)>,
        allowed: Vec<&'static str>,
        clipboard: Option<String>,
        pressed: Vec<String>,
        recent: Vec<PathBuf>,
        unopened: bool,
        rescued: Vec<(String, String)>,
        screen: Screen,
        place: Option<PathBuf>,
    }

    impl Scene {
        /// Окно 1280x800, масштаб 1, часы в начале, без проекта.
        pub fn new() -> Self {
            Scene {
                files: None,
                git: false,
                tools: None,
                settings: None,
                open: Vec::new(),
                edited: Vec::new(),
                changed: Vec::new(),
                placements: Vec::new(),
                session: String::new(),
                tree: None,
                servers: Vec::new(),
                allowed: Vec::new(),
                clipboard: None,
                pressed: Vec::new(),
                recent: Vec::new(),
                unopened: false,
                rescued: Vec::new(),
                screen: SCREEN,
                place: None,
            }
        }

        /// Окно размером и масштабом `screen`.
        pub fn screen(mut self, screen: Screen) -> Self {
            self.screen = screen;
            self
        }

        /// Проект, настройки и состояние - в каталоге `place` под постоянными именами: их пути
        /// видны в окне.
        pub fn place(mut self, place: &Path) -> Self {
            self.place = Some(place.to_owned());
            self
        }

        /// Каталог обстановки `name`: в `place` или свой временный.
        fn dir(&self, name: &str) -> TempDir {
            (self.place.as_ref())
                .map_or_else(|| TempDir::new(name), |place| TempDir::at(place.join(name)))
        }

        /// Установку сервера `name` (имя записи реестра) разрешили раньше.
        pub fn allow(mut self, name: &'static str) -> Self {
            self.allowed.push(name);
            self
        }

        /// Подложной языковой сервер языка `language` (имя модуля реестра: `rust`, `php`):
        /// ответы `replies`, без процесса; его сказанное подаёт `Harness::replies`.
        pub fn server(mut self, language: &str, replies: fake::Replies) -> Self {
            let module = pepe_lib::lsp::registry::module(language).expect("модуль языка");
            self.servers.push((module, replies));
            self
        }

        /// Временный каталог с файлами (путь от корня, текст); корень открыт проектом.
        pub fn project(mut self, files: &[(&str, &str)]) -> Self {
            let files = files
                .iter()
                .map(|(path, text)| (path.to_string(), text.to_string()));
            self.files = Some(files.collect());
            self
        }

        /// `git init` и один коммит в корне.
        pub fn git(mut self) -> Self {
            self.git = true;
            self
        }

        /// Программы, которые есть (git, claude, распаковщики); остальных нет.
        pub fn tools(mut self, present: &[&str]) -> Self {
            self.tools = Some(present.iter().map(|name| name.to_string()).collect());
            self
        }

        /// Текст файла настроек; без него каталога настроек нет.
        pub fn settings(mut self, text: &str) -> Self {
            self.settings = Some(text.to_owned());
            self
        }

        /// Файл проекта открыт и показан.
        pub fn open(mut self, path: &str) -> Self {
            self.open.push(path.to_owned());
            self
        }

        /// Открытый файл правлен до текста `text`, не записан.
        pub fn edited(mut self, path: &str, text: &str) -> Self {
            self.edited.push((path.to_owned(), text.to_owned()));
            self
        }

        /// Открытый файл изменён на диске вне редактора до текста `text`, вопрос `Disk` о нём
        /// задан.
        pub fn changed(mut self, path: &str, text: &str) -> Self {
            self.changed.push((path.to_owned(), text.to_owned()));
            self
        }

        /// Место прошлого закрытия файла у `Session`.
        pub fn placement(mut self, path: &str, placement: Placement) -> Self {
            self.placements.push((path.to_owned(), placement));
            self
        }

        /// Прошлый сеанс проекта: текст его файла (`tab <проект>/a.txt`, `place ..`); `<проект>` -
        /// корень.
        pub fn session(mut self, text: &str) -> Self {
            self.session = text.to_owned();
            self
        }

        /// Каталог проекта есть, но не открыт: его открывает сценарий; прошлый сеанс `session` -
        /// файлом в каталоге состояния прогона.
        pub fn unopened(mut self) -> Self {
            self.unopened = true;
            self
        }

        /// Сохранённый после сбоя текст `text` файла проекта `path` в каталоге состояния прогона;
        /// поток поиска сохранённого ждёт сценария.
        pub fn rescued(mut self, path: &str, text: &str) -> Self {
            self.rescued.push((path.to_owned(), text.to_owned()));
            self
        }

        /// Недавние проекты у `Session` (каталоги могут не существовать).
        pub fn recent(mut self, roots: &[&str]) -> Self {
            self.recent = roots.iter().map(PathBuf::from).collect();
            self
        }

        /// Клавиши у дерева, строка файла проекта `path` выбрана.
        pub fn tree(mut self, path: &str) -> Self {
            self.tree = Some(path.to_owned());
            self
        }

        /// Текст в буфере обмена.
        pub fn clipboard(mut self, text: &str) -> Self {
            self.clipboard = Some(text.to_owned());
            self
        }

        /// Клавиша после открытия файлов (выделение, курсор), без записи.
        pub fn pressed(mut self, stroke: &str) -> Self {
            self.pressed.push(stroke.to_owned());
            self
        }

        pub fn build(self, order: Order) -> Harness {
            let tree = self.tree.clone();
            // Потоки старого пути (`guard::spawn` мимо `Fx`) в прогоне не идут.
            crate::infra::guard::dry::start();
            // Стенограммы и номера сессий чатов - свои у каждого прогона.
            pepe_lib::chat::fresh();
            pepe_core::local_revisions(REVISIONS);
            let settings = self
                .settings
                .as_deref()
                .map_or_else(Settings::default, |text| {
                    let (settings, problems) = settings::parse(text);
                    assert!(problems.is_empty(), "настройки обстановки: {problems:?}");
                    settings
                });
            let servers = pepe_lib::lsp::registry::entries(&settings.servers);
            let claude = settings.claude.clone();
            let config = self.settings.as_deref().map(|text| {
                let dir = self.dir("config");
                fs::write(dir.join("settings.conf"), text).expect("файл настроек обстановки");
                dir
            });
            let file = config.as_ref().map(|dir| dir.join("settings.conf"));
            // Окно, сеансы, недавние и аварийное сохранение - свои у прогона, не у пользователя.
            let state = self.dir("state");
            let (sender, events) = mpsc::channel();
            let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| EventLoopClosed));
            let mut harness = Harness {
                app: App::new(
                    settings,
                    file,
                    Some(state.to_path_buf()),
                    proxy,
                    (None, None),
                ),
                rig: Some(Rig {
                    order: Order::Forward,
                    now: start(),
                    screen: self.screen,
                    asked: Vec::new(),
                    recording: false,
                    nodes: Vec::new(),
                    open: Vec::new(),
                    reply: None,
                    jobs: VecDeque::new(),
                    ops: Vec::new(),
                    armed: Vec::new(),
                    parts: Vec::new(),
                    broken: Vec::new(),
                    answered: Vec::new(),
                    abandoned: Vec::new(),
                    servers: self.servers.clone(),
                    said: VecDeque::new(),
                    speaker: None,
                    root: None,
                }),
                project: None,
                config,
                state,
                events,
                ended: false,
                git: self.git,
            };
            let parts = (harness.app.parts.all().into_iter())
                .map(|part| (format!("{:?}", part.part()), part.part()))
                .collect();
            harness.rig.as_mut().expect("прогон").parts = parts;
            let waiting = harness.stage(self, &servers, &claude);
            harness.run_all();
            harness.replies();
            harness.run_all();
            if let Some(job) = waiting {
                harness.rig.as_mut().expect("прогон").jobs.push_back(job);
            }
            if let Some(path) = tree {
                let path = harness.path(&path);
                harness.event(None, |app| {
                    app.send(crate::files::msg::FilesMsg::Choose(vec![path]));
                    let keys = crate::editor::panes::msg::Keys::Tree;
                    app.send(crate::editor::panes::msg::PanesMsg::Focus(keys));
                });
            }
            let rig = harness.rig.as_mut().expect("прогон");
            (rig.order, rig.recording) = (order, true);

            harness
        }
    }

    /// Прогон сценария: внешние события - корни трассы.
    pub(crate) struct Harness {
        app: App,
        rig: Option<Rig>,
        project: Option<TempDir>,
        /// Каталог файла настроек обстановки.
        config: Option<TempDir>,
        /// Каталог состояния прогона.
        state: TempDir,
        /// Очередь событий окна: сюда пишет только старый путь мимо потоков.
        events: mpsc::Receiver<Event>,
        /// Окно закрыто (`WindowOp::Exit`): прогон кончился.
        ended: bool,
        /// Обстановка с git: процессы заданий (git) работают, иначе - нет, как потоки старого
        /// пути.
        git: bool,
    }

    impl Harness {
        /// Работа над окном с прогоном, видимым исполнителю.
        pub(crate) fn active<R>(&mut self, work: impl FnOnce(&mut App) -> R) -> R {
            let rig = self.rig.take();
            RIG.with_borrow_mut(|active| *active = rig);
            let done = work(&mut self.app);
            self.rig = RIG.with_borrow_mut(Option::take);

            done
        }

        fn rig(&self) -> &Rig {
            self.rig.as_ref().expect("прогон")
        }

        /// Внешнее событие: корень `root` (`None` - корень даёт первый шаг), под ним - всё,
        /// что вызвала работа `work` под границей паник цикла.
        pub(crate) fn event(&mut self, root: Option<String>, work: impl FnOnce(&mut App)) {
            assert!(!self.ended, "прогон кончился: окно закрыто");
            self.active(|app| {
                let under = root.and_then(|text| node(Mark::default(), Source::Loop, text));
                let by = Source::Loop;
                with(|rig| rig.open.push(Mark { under, by }));
                app.boundary(work);
                with(|rig| rig.open.pop());
                Self::abandoned(app);
            });
            let broken = std::mem::take(&mut self.rig.as_mut().expect("прогон").broken);
            assert!(broken.is_empty(), "нарушения модели: {broken:?}");
            self.ended = self.app.fuse.leaving();
            if !self.ended {
                self.pump();
            }
        }

        /// Брошенные без последнего ответа `Asker`, чей билет спрашивающий ещё держит.
        fn abandoned(app: &App) {
            let tickets = with(|rig| std::mem::take(&mut rig.abandoned)).unwrap_or_default();
            if tickets.is_empty() {
                return;
            }
            let all = squeezed(&format!("{:#?}", app.parts));
            for ticket in tickets {
                if all.contains(&squeezed(&format!("{ticket:#?}"))) {
                    broken(format!("вопрос брошен без последнего ответа: {ticket:?}"));
                }
            }
        }

        /// События, которые старый путь послал в очередь окна сам: каждое - корень.
        fn pump(&mut self) {
            for _ in 0..LIMIT {
                let Ok(event) = self.events.try_recv() else {
                    return;
                };
                self.legacy_event(event);
            }
            panic!("очередь окна не пустеет");
        }

        fn legacy_event(&mut self, event: Event) {
            let kind = match &event {
                Event::Project(_) => "Project",
                Event::Chrome(_) => "Chrome",
                Event::Reply(_) => "Reply",
            };
            let root = format!("legacy(\"{kind}\")");
            self.event(Some(root), |app| app.on_user_event(event));
        }

        /// Событие потока `job`: ответ породившему - корень `reply`, событие старого пути -
        /// корень `legacy`.
        fn reply(&mut self, job: &Job, event: Event) {
            let Event::Reply(msg) = event else {
                return self.legacy_event(event);
            };
            let debug = format!("{msg:?}");
            let owner = self.rig().part(&debug);
            assert_eq!(owner, job.part, "поток {} ответил не владельцу", job.name);
            let root = format!("reply({:?}, \"{}\")", job.part, variant(inner(&debug)));
            if let Some(rig) = &mut self.rig {
                rig.reply = Some(debug);
            }
            // Ответ потока - сообщение владельцу (1.1), не событие ввода цикла.
            self.event(Some(root), |app| app.send(msg));
        }

        /// Обстановка: всё молча, в порядке, не зависящем от вызовов `Scene`. Поток поиска
        /// сохранённого после сбоя (`Scene::rescued`) - отложен для сценария.
        fn stage(
            &mut self,
            scene: Scene,
            servers: &[pepe_lib::lsp::registry::Entry],
            claude: &str,
        ) -> Option<(Job, effect::Job)> {
            if let Some(files) = &scene.files {
                let dir = scene.dir("scene");
                for (path, text) in files {
                    let path = dir.join(path);
                    fs::create_dir_all(path.parent().expect("каталог")).expect("каталог");
                    fs::write(&path, text).expect("файл обстановки");
                }
                if scene.git {
                    pepe_replay::init_git(&dir);
                }
                self.project = Some(dir);
            }
            let root = self.project.as_ref().map(|dir| dir.to_path_buf());
            self.rig.as_mut().expect("прогон").root = root.clone();
            let settings = self.config.as_ref().map(|dir| dir.join("settings.conf"));
            let at = |path: &str| match path {
                SETTINGS => settings.clone().expect("файл настроек обстановки"),
                path => root
                    .as_ref()
                    .expect("файл обстановки - в проекте")
                    .join(path),
            };
            let text = match &root {
                Some(root) => scene.session.replace(PROJECT, &root.display().to_string()),
                None => scene.session.clone(),
            };
            let mut resume = session::resume(root.clone().unwrap_or_default(), text.as_bytes());
            for (path, placement) in scene.placements {
                resume.places.push((at(&path), placement));
            }
            let recent: Vec<(PathBuf, String)> = (scene.recent.iter())
                .map(|root| (root.clone(), root.display().to_string()))
                .collect();
            if let Some(root) = &root {
                let dir = self
                    .state
                    .join("recovery")
                    .join(pepe_lib::session::projects::session_name(root));
                for (path, text) in &scene.rescued {
                    let written =
                        pepe_lib::session::rescue_files::write(&dir, &root.join(path), text);
                    written.expect("сохранённое после сбоя обстановки");
                }
            }
            // Проект не открыт: прошлый сеанс - файлом в каталоге состояния, его читает поток.
            let opened = root.as_ref().filter(|_| !scene.unopened);
            if let Some(root) = root.as_ref().filter(|_| scene.unopened) {
                let file = self
                    .state
                    .join("sessions")
                    .join(pepe_lib::session::projects::session_name(root));
                fs::create_dir_all(file.parent().expect("каталог")).expect("каталог сеансов");
                fs::write(file, &text).expect("файл сеанса обстановки");
            }
            self.event(None, |app| {
                if !recent.is_empty() {
                    app.send(crate::session::msg::SessionMsg::Recent(recent));
                }
                if let Some(root) = opened {
                    app.send(crate::files::msg::FilesMsg::OpenProject(root.clone()));
                    // Прошлый сеанс - по обстановке, а не потоком с диска машины.
                    app.send(crate::session::msg::SessionMsg::Read(Box::new(resume)));
                }
                if scene.tools.is_some() {
                    app.send(NeedMsg::Survey);
                }
            });
            // Проверка окружения и прошлый сеанс - только по обстановке: потоки проверки машины
            // и чтения сеанса с её диска в прогоне не идут.
            let rig = self.rig.as_mut().expect("прогон");
            (rig.jobs).retain(|(job, _)| {
                ![(Part::Need, SURVEY), (Part::Session, SESSION_READ)]
                    .contains(&(job.part, job.name))
            });
            let waiting = (!scene.rescued.is_empty()).then(|| self.take(Part::Session, RESCUE));
            if let Some(present) = &scene.tools {
                let needs = environment(claude, servers, present);
                self.event(None, |app| app.send(NeedMsg::Surveyed(needs)));
            }
            for name in scene.allowed {
                self.event(None, |app| {
                    app.within(|parts| &mut parts.need, |need, _| need.allow(name));
                });
            }
            for path in &scene.open {
                let path = at(path);
                self.event(None, |app| {
                    let how = How::default();
                    app.send(TextsMsg::Open {
                        path,
                        at: None,
                        how,
                    });
                });
                self.run_all();
            }
            for (path, text) in scene.edited {
                let path = at(&path);
                self.event(None, |app| app.send(TextsMsg::Rescued { path, text }));
            }
            if let Some(text) = scene.clipboard {
                self.event(None, |app| app.send(probe::ProbeMsg::Clip(text)));
            }
            for stroke in &scene.pressed {
                self.key(stroke);
            }
            for (path, text) in scene.changed {
                let path = at(&path);
                fs::write(&path, text).expect("файл обстановки");
                let changed = crate::files::disk::changes::DiskChange::Changed;
                self.event(None, |app| {
                    app.within(
                        |parts| &mut parts.disk,
                        |disk, fx| disk.disk_changed(path, changed, fx),
                    );
                });
            }

            waiting
        }

        /// Путь в каталоге состояния прогона (сеансы, окно, недавние, аварийное сохранение).
        pub fn state(&self, relative: &str) -> PathBuf {
            self.state.join(relative)
        }

        /// Действие (F9 - без последствий), срок записи сеанса и его поток: текст файла сеанса
        /// проекта обстановки в каталоге состояния прогона.
        pub fn kept(&mut self) -> String {
            self.key("F9");
            self.advance(Duration::from_secs(2));
            self.run(Part::Session, "запись сеанса");
            let root = self.project.as_ref().expect("обстановка без проекта");
            let file = self
                .state
                .join("sessions")
                .join(pepe_lib::session::projects::session_name(root));

            String::from_utf8(fs::read(file).expect("файл сеанса")).expect("сеанс - текст")
        }

        /// Путь файла проекта обстановки.
        pub fn path(&self, relative: &str) -> PathBuf {
            let dir = self.project.as_ref().expect("обстановка без проекта");

            dir.join(relative)
        }

        /// Отметка заказчика `part` для подложенного сообщения с обязательством.
        pub fn by(&self, part: Part) -> crate::app::ask::By {
            crate::app::ask::by(part)
        }

        // Внешние события.

        /// Нажатие сочетания на раскладке US (`"Ctrl+S"`): `Fact::Acted`, затем
        /// `KeymapMsg::Key` со слоями.
        pub fn key(&mut self, stroke: &str) {
            let pressed = pepe_lib::keymap::pressed::press::pressed(stroke);
            self.event(None, |app| app.key(&pressed));
        }

        /// Нажатие `pressed`, как `key`: характеристика клавиш (`keymap/today.rs`).
        pub fn stroke(&mut self, pressed: &pepe_lib::keymap::pressed::Pressed) {
            self.event(None, |app| app.key(pressed));
        }

        /// Что видно в окне - как у окна старого пути (`keymap/today.rs`).
        pub fn observed(&mut self) -> Vec<(&'static str, String)> {
            self.active(|app| app.observed())
        }

        /// Слежка за диском сообщила о переменах файлов проекта `changed` (путь и появился ли он
        /// или пропал; `lost` - часть событий потеряна): корень `reply(Disk, "Changes")`, как
        /// ответ потока.
        pub fn disk(&mut self, changed: &[(&str, bool)], lost: bool) {
            let changes = (changed.iter())
                .map(|&(path, presence)| crate::platform::Change {
                    path: self.path(path),
                    presence,
                })
                .collect();
            let msg = Msg::from(crate::files::disk::msg::DiskMsg::Changes { changes, lost });
            if let Some(rig) = &mut self.rig {
                rig.reply = Some(format!("{msg:?}"));
            }
            self.event(Some("reply(Disk, \"Changes\")".into()), |app| app.send(msg));
        }

        /// Подложной языковой сервер говорит: каждое его сообщение - корень
        /// `reply(Servers, "Reply")` по порядку, пока сказанное не кончится.
        pub fn replies(&mut self) {
            for _ in 0..LIMIT {
                let rig = self.rig.as_mut().expect("прогон");
                let Some((id, message)) = rig.said.pop_front() else {
                    return;
                };
                let msg = Msg::from(crate::lsp::msg::ServersMsg::Reply { id, message });
                rig.reply = Some(format!("{msg:?}"));
                self.event(Some("reply(Servers, \"Reply\")".into()), |app| {
                    app.send(msg)
                });
            }
            panic!("подложной сервер не умолкает");
        }

        /// Подложной сервер, слышавший последним, говорит `message` сейчас (`<проект>` - корень
        /// проекта обстановки): корень `reply(Servers, "Reply")`, как у `replies`.
        pub fn say(&mut self, message: serde_json::Value) {
            let rig = self.rig.as_mut().expect("прогон");
            let id = rig.speaker.expect("подложной сервер ещё ничего не слышал");
            let said = fake::placed(rig, &message);
            rig.said.push_back((id, said));
            self.replies();
        }

        /// Окно получило фокус: корень `fact(Цикл, "Focused")`.
        pub fn focus(&mut self) {
            self.event(None, |app| app.focused(true));
        }

        /// Окно потеряло фокус: корень `fact(Цикл, "Focused")`.
        pub fn blur(&mut self) {
            self.event(None, |app| app.focused(false));
        }

        /// Закрыть окно (`CloseRequested`): корень `to(Цикл, Guard, "Close")`.
        pub fn close_window(&mut self) {
            self.event(None, App::close_window);
        }

        /// Нажатие кнопки `button` в точке окна `at` по карте прошлого кадра (`frame`) с
        /// модификаторами `mods`: сменились - сначала корень `fact(Цикл, "Modifiers")`; затем
        /// `fact(Цикл, "Acted")` и `to(Цикл, Mouse, "Press")`.
        pub fn press(&mut self, at: (f64, f64), button: Button, mods: Mods) {
            self.drawn();
            self.hold_mods(mods);
            self.event(None, |app| app.press(at, button));
        }

        /// Отпускание левой кнопки в точке окна `at`: корень `to(Цикл, Mouse, "Release")`.
        pub fn release(&mut self, at: (f64, f64)) {
            self.event(None, |app| app.release(at, Button::Left));
        }

        /// Указатель сдвинулся в точку окна `at`: корень `to(Цикл, Mouse, "Moved")`.
        pub fn pointer(&mut self, at: (f64, f64)) {
            self.drawn();
            self.event(None, |app| app.pointer(at));
        }

        /// Колесо `wheel` над точкой окна `at` с модификаторами `mods`: указатель встаёт туда без
        /// записи, затем корни `fact(Цикл, "Acted")` и `to(Цикл, Mouse, "Wheel")`.
        pub fn wheel(&mut self, at: (f64, f64), wheel: WheelInput, mods: Mods) {
            use winit::event::{MouseScrollDelta, TouchPhase};
            self.drawn();
            self.quiet(|app| app.pointer(at));
            self.hold_mods(mods);
            let line = crate::frame::derive::line_px(&self.app.parts, Some(self.rig().screen));
            let pixels = |y: f64| MouseScrollDelta::PixelDelta((0.0, y).into());
            let (delta, phase) = match wheel {
                WheelInput::Push(lines) => (
                    MouseScrollDelta::LineDelta(
                        0.0,
                        (-lines / crate::editor::scroll::WHEEL_LINES) as f32,
                    ),
                    TouchPhase::Moved,
                ),
                WheelInput::Drag(lines) => (
                    pixels(-lines * line / crate::editor::scroll::TOUCHPAD_SPEED),
                    TouchPhase::Moved,
                ),
                WheelInput::Release => (pixels(0.0), TouchPhase::Ended),
            };
            self.event(None, |app| app.roll(delta, phase));
        }

        /// Окно нарисовано к вводу указателя, как в работе: кадр в память без записи (карта и
        /// сетка текста, по которым `Mouse` разбирает ввод, - о нынешнем состоянии).
        fn drawn(&mut self) {
            self.quiet(|app| {
                let mut pixels = Vec::new();
                app.draw_to(&mut pixels).expect("кадр");
                app.point();
            });
        }

        /// Событие `work` без записи в трассу.
        pub(crate) fn quiet(&mut self, work: impl FnOnce(&mut App)) {
            let rig = self.rig.as_mut().expect("прогон");
            let recording = std::mem::replace(&mut rig.recording, false);
            self.event(None, work);
            self.rig.as_mut().expect("прогон").recording = recording;
        }

        /// Окно стало размером `width` на `height`.
        pub fn resize(&mut self, width: u32, height: u32) {
            let screen = &mut self.rig.as_mut().expect("прогон").screen;
            (screen.width, screen.height) = (width, height);
        }

        /// Модификаторы `mods` зажаты: сменились - корень `fact(Цикл, "Modifiers")`.
        fn hold_mods(&mut self, mods: Mods) {
            if self.view::<crate::editor::pointer::Mouse>().mods() != mods {
                self.event(None, |app| app.modifiers(mods));
            }
        }

        /// Середина места `target` в карте кадра нынешнего состояния (кадр - без записи).
        pub fn spot(&mut self, target: Target) -> (f64, f64) {
            self.drawn();
            let hit = (self.app.painter.hits().find(target))
                .unwrap_or_else(|| panic!("в карте кадра нет {target:?}"));
            let rect = hit.rect;

            (
                f64::from(rect.left + rect.right()) / 2.0,
                f64::from(rect.top) + rect.height as f64 / 2.0,
            )
        }

        /// Просьбы к окну с прошлого чтения: заголовок, перенос, размер, новое окно, выход.
        pub fn asked(&mut self) -> Vec<String> {
            std::mem::take(&mut self.rig.as_mut().expect("прогон").asked)
        }

        /// Каталоги обстановки и их имена в итогах.
        pub fn places(&self) -> Vec<(String, &'static str)> {
            let named = [
                (self.project.as_ref(), PROJECT),
                (self.config.as_ref(), CONFIG),
                (Some(&self.state), STATE),
            ];

            (named.into_iter())
                .filter_map(|(dir, name)| Some((dir?.display().to_string(), name)))
                .collect()
        }

        /// Окно закрыто (`WindowOp::Exit`): прогон кончился.
        pub fn ended(&self) -> bool {
            self.ended
        }

        /// Подложенное сообщение от имени `from` (компонент или `Source::Loop`): корень
        /// `to(from, X, "V")`.
        pub fn send(&mut self, from: impl Into<Source>, msg: impl Into<Msg>) {
            let (by, msg) = (from.into(), msg.into());
            self.event(None, |app| {
                let mark = Mark { under: None, by };
                app.run(vec![(Stacked::Effect(Effect::To(msg)), mark)]);
            });
        }

        /// Тест старого пути над окном прогона (подложные серверы, часы, задания обвязки): работа
        /// `work` - корень `legacy("тест")`; трассу такой тест не сверяет.
        pub fn with_app<R>(&mut self, work: impl FnOnce(&mut App) -> R) -> R {
            let mut done = None;
            self.event(Some("legacy(\"тест\")".into()), |app| {
                done = Some(work(app))
            });

            done.expect("работа теста сделана")
        }

        /// Кадр в память: такт `Fact::Frame` и отрисовка, указатель по новой карте - старый путь.
        pub fn frame(&mut self) {
            self.event(Some("legacy(\"кадр\")".into()), |app| {
                let mut pixels = Vec::new();
                app.draw_to(&mut pixels).expect("кадр");
                app.point();
                app.update_cursor_icon();
            });
        }

        // Потоки.

        /// Запущенные и не исполненные потоки в порядке запуска.
        pub fn jobs(&self) -> Vec<Job> {
            self.rig().jobs.iter().map(|(job, _)| job.clone()).collect()
        }

        fn take(&mut self, part: Part, name: &str) -> (Job, effect::Job) {
            let jobs = self.jobs();
            let rig = self.rig.as_mut().expect("прогон");
            let at = (rig.jobs.iter())
                .position(|(job, _)| job.part == part && job.name == name)
                .unwrap_or_else(|| panic!("нет потока {part:?} {name:?}: {jobs:?}"));

            rig.jobs.remove(at).expect("поток")
        }

        /// Поток исполняется под границей паник потока; его события - по порядку отправки.
        fn execute(&self, job: effect::Job) -> Vec<Event> {
            let (sender, events) = mpsc::channel();
            let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| EventLoopClosed));
            // Упавший поток отдаёт отказ сам, как в работе; в обстановке с git потоки задания
            // (вывод процесса git) работают.
            let dry = self.git.then(crate::infra::guard::dry::pause);
            crate::infra::guard::catch(|| job.start(proxy));
            if let Some(dry) = dry {
                crate::infra::guard::dry::resume(dry);
            }

            events.try_iter().collect()
        }

        /// Исполнить поток сейчас: каждый его ответ - корень `reply(part, "V")`.
        pub fn run(&mut self, part: Part, name: &str) {
            let (job, work) = self.take(part, name);
            for event in self.execute(work) {
                self.reply(&job, event);
            }
        }

        /// Все потоки по порядку запуска, пока очередь не опустеет.
        pub fn run_all(&mut self) {
            for _ in 0..LIMIT {
                let Some((job, _)) = self.rig().jobs.front() else {
                    return;
                };
                let (part, name) = (job.part, job.name);
                self.run(part, name);
            }
            panic!("потоки не кончаются");
        }

        /// Поток упал: корень `reply(part, "<вариант отказа>")`.
        pub fn lose(&mut self, part: Part, name: &str) {
            let (job, work) = self.take(part, name);
            let lost = work
                .lost()
                .unwrap_or_else(|| panic!("у потока {name} нет отказа"));
            self.reply(&job, Event::Reply(lost));
        }

        /// Исполнить поток, ответы отложить.
        pub fn hold(&mut self, part: Part, name: &str) -> Held {
            let (job, work) = self.take(part, name);

            Held {
                job,
                events: self.execute(work),
            }
        }

        /// Доставить отложенные ответы: корни `reply(..)`.
        pub fn deliver(&mut self, held: Held) {
            for event in held.events {
                self.reply(&held.job, event);
            }
        }

        /// Ответ после ухода цели: доставлен и отброшен - сводка всех компонентов та же.
        pub fn late_reply(&mut self, held: Held) {
            let before = self.summary();
            self.deliver(held);
            let after = self.summary();
            let changed = difference(&before, &after);
            assert!(
                after == before,
                "поздний ответ изменил состояние: {changed}"
            );
        }

        // Часы.

        /// `Cx.now += by`; сработавшие сроки - корни `deadline(A, "имя")` по (время, `Part`).
        pub fn advance(&mut self, by: Duration) {
            let end = self.rig().now + by;
            for _ in 0..LIMIT {
                let next = self.active(|app| {
                    (app.parts.all().into_iter())
                        .filter_map(|part| part.next_deadline().map(|(at, _)| at))
                        .filter(|at| *at <= end)
                        .min()
                });
                let Some(at) = next else {
                    self.rig.as_mut().expect("прогон").now = end;
                    return;
                };
                let rig = self.rig.as_mut().expect("прогон");
                rig.now = rig.now.max(at);
                let now = rig.now;
                self.active(|app| {
                    app.boundary(|app| {
                        app.deadlines(now);
                    })
                });
                self.pump();
            }
            panic!("сроки не кончаются");
        }

        // Паника.

        /// Компонент `part` падает сейчас: сброс и повтор, как после паники в нём.
        pub fn fall(&mut self, part: Part) {
            self.event(None, |app| {
                app.parts.get(part).arm(Step::Now);
                let fact = Effect::Fact(Fact::Focused(true), Audience::Only(part));
                app.run(vec![(Stacked::Effect(fact), Mark::default())]);
            });
        }

        /// Следующая доставка `at` компоненту `part` падает внутри его границы паник; один раз.
        pub fn panic_in(&mut self, part: Part, at: Step) {
            let rig = self.rig.as_mut().expect("прогон");
            rig.armed.retain(|(armed, _)| *armed != part);
            rig.armed.push((part, at.clone()));
            self.app.parts.get(part).arm(at);
        }

        // Проверка.

        /// Трасса целиком и точно (3.12); дети факта - в порядке `Part`.
        pub fn expect_trace(&self, trace: &str) {
            self.fired();
            let (have, want) = (self.trace(), indented(trace));
            assert!(
                have == want,
                "трасса другая: ожидалась {want:?}, записана {have:?}"
            );
        }

        /// Впрыски сработали.
        fn fired(&self) {
            let armed = &self.rig().armed;
            assert!(armed.is_empty(), "впрыск не сработал: {armed:?}");
        }

        /// Трасса текстом: вложенный список, отступ 2 пробела, каноническая запись.
        pub fn trace(&self) -> String {
            render(&self.rig().nodes)
        }

        /// `Debug` всех компонентов; пути проекта, моменты времени и порядок множеств и
        /// словарей приведены к одному виду.
        pub fn summary(&self) -> String {
            let mut text = format!("{:#?}", self.app.parts);
            if let Some(dir) = &self.project {
                text = text.replace(&dir.display().to_string(), PROJECT);
                // Файл сеанса проекта (записанный при выходе) назван по корню.
                let name = pepe_lib::session::projects::session_name(dir);
                text = text.replace(&*name.to_string_lossy(), PROJECT);
            }
            if let Some(dir) = &self.config {
                text = text.replace(&dir.display().to_string(), CONFIG);
            }
            text = text.replace(&self.state.display().to_string(), STATE);

            canonical(&text)
        }

        /// Копии `(path, revision, dirty)` у держателей совпадают с текстами владельца, у
        /// держателей всех текстов - все; вкладки - ровно открытые тексты.
        pub fn copies_agree(&self) {
            if let Err(error) = agree(&self.summary(), HOLDERS) {
                panic!("{error}");
            }
            let tabs: BTreeSet<&Path> = (self.view::<Panes>().tabs().iter())
                .map(PathBuf::as_path)
                .collect();
            let texts: BTreeSet<&Path> = (self.view::<Texts>().iter())
                .map(|editor| editor.buffer().path())
                .collect();
            assert!(
                tabs == texts,
                "вкладки {tabs:?} не совпали с текстами {texts:?}"
            );
        }

        /// Компонент - только методы его `view.rs` (К6).
        pub fn view<C>(&self) -> &C
        where
            Parts: Has<C>,
        {
            self.app.parts.part()
        }

        /// Эффекты окна и отрисовки за каждое внешнее событие, как мультимножество; имя каталога
        /// проекта обстановки (заголовок окна) - `<проект>`.
        fn ops(&self) -> Vec<Vec<String>> {
            let rig = self.rig();
            let roots: Vec<usize> = (0..rig.nodes.len())
                .filter(|&at| rig.nodes[at].parent.is_none())
                .collect();
            let name = (self.project.as_ref())
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned());
            let named = |op: &String| match &name {
                Some(name) => op.replace(name.as_str(), PROJECT),
                None => op.clone(),
            };

            (roots.iter())
                .map(|root| {
                    let mut ops: Vec<String> = (rig.ops.iter())
                        .filter(|(at, _)| at == root)
                        .map(|(_, op)| named(op))
                        .collect();
                    ops.sort();
                    ops
                })
                .collect()
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            if !std::thread::panicking() && self.rig.is_some() {
                self.fired();
            }
        }
    }

    /// Владелец текстов и вид его записи текста в сводке.
    const OWNER: (&str, &str) = ("texts", "Editor");
    /// Держатели копий всех открытых текстов (поля `Parts`).
    const HOLDERS: &[&str] = &["parse", "diag", "hints", "nav", "lsp", "review"];

    /// Копии в сводке: у держателя всех текстов - ровно тексты владельца, у остальных - только
    /// тексты владельца.
    fn agree(summary: &str, holders: &[&str]) -> Result<(), String> {
        let parts = fields(summary);
        let truth: BTreeSet<_> = (parts.iter())
            .filter(|(name, _)| *name == OWNER.0)
            .flat_map(|(_, text)| copies(text, OWNER.1))
            .collect();
        for (name, text) in parts.iter().filter(|(name, _)| *name != OWNER.0) {
            let held: BTreeSet<_> = copies(text, "Doc").into_iter().collect();
            if let Some(copy) = held.difference(&truth).next() {
                return Err(format!(
                    "копия {copy:?} у {name} не совпала с текстами {truth:?}"
                ));
            }
            if holders.contains(name) && held != truth {
                return Err(format!(
                    "держатель {name} потерял копию: {held:?} против текстов {truth:?}"
                ));
            }
        }

        Ok(())
    }

    /// Сводка по компонентам: имя поля `Parts` и его запись.
    fn fields(summary: &str) -> Vec<(&str, String)> {
        let mut out: Vec<(&str, String)> = Vec::new();
        for line in summary.lines() {
            let field = line
                .strip_prefix("    ")
                .filter(|rest| !rest.starts_with(' '))
                .and_then(|rest| rest.split_once(": "));
            match (field, out.last_mut()) {
                (Some((name, _)), _) => out.push((name, format!("{line}\n"))),
                (None, Some((_, text))) => text.push_str(&format!("{line}\n")),
                (None, None) => {}
            }
        }

        out
    }

    /// Копии текстов в записи компонента: `(path, revision, dirty)` каждой записи `kind {`.
    fn copies(text: &str, kind: &str) -> Vec<(String, String, String)> {
        let lines: Vec<&str> = text.lines().collect();
        let mut out = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            let head = line.trim_start();
            if !(head == format!("{kind} {{") || head.ends_with(&format!(": {kind} {{"))) {
                continue;
            }
            let depth = line.len() - head.len() + 4;
            let field = |name: &str| {
                (lines[at + 1..].iter())
                    .take_while(|line| line.len() - line.trim_start().len() >= depth)
                    .filter(|line| line.len() - line.trim_start().len() == depth)
                    .find_map(|line| line.trim().strip_prefix(&format!("{name}: ")))
                    .map(|value| value.trim_end_matches(',').to_owned())
                    .unwrap_or_default()
            };
            out.push((field("path"), field("revision"), field("dirty")));
        }

        out
    }

    /// Трасса деревом: корни по порядку, дети факта сгруппированы по получателю в порядке
    /// `Part`; срок без записей - не корень.
    fn render(nodes: &[Node]) -> String {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        let mut roots = Vec::new();
        for (at, node) in nodes.iter().enumerate() {
            match node.parent {
                Some(parent) => children[parent].push(at),
                None => roots.push(at),
            }
        }
        for (at, node) in nodes.iter().enumerate() {
            if node.text.starts_with("fact(") {
                children[at].sort_by_key(|&child| nodes[child].by);
            }
        }
        let mut out = String::new();
        let mut stack: Vec<(usize, usize)> = roots
            .into_iter()
            .rev()
            .filter(|&at| !(nodes[at].text.starts_with("deadline(") && children[at].is_empty()))
            .map(|at| (at, 0))
            .collect();
        while let Some((at, depth)) = stack.pop() {
            out.push_str(&format!("{}- {}\n", "  ".repeat(depth), nodes[at].text));
            stack.extend(children[at].iter().rev().map(|&child| (child, depth + 1)));
        }

        out
    }

    /// Трасса протокола: строки списка без общего отступа и пустых строк.
    fn indented(trace: &str) -> String {
        let lines: Vec<&str> = trace
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let common = (lines.iter())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);

        lines
            .iter()
            .map(|line| format!("{}\n", line[common..].trim_end()))
            .collect()
    }

    /// Запись `{:#?}` одного вида при любом порядке словарей и множеств, любых моментах
    /// времени и метках корзины ОС: записи словаря и множества упорядочены, секунды,
    /// наносекунды и метки в корзине (своя у каждого прогона) скрыты.
    fn canonical(text: &str) -> String {
        let lines: Vec<String> = (text.lines())
            .map(|line| match line.trim_start().split_once(": ") {
                Some(("id", value)) if value.contains("Trash") => {
                    let (head, _) = line.split_once(": ").expect("поле");
                    format!("{head}: _,")
                }
                Some(("tv_sec" | "tv_nsec", _)) => {
                    let (head, _) = line.split_once(": ").expect("поле");
                    format!("{head}: _,")
                }
                _ => line.to_owned(),
            })
            .collect();
        let (entries, _) = entries(&lines, 0, 0);

        entries.concat()
    }

    /// Записи с отступом `indent` от строки `at`: каждая - строка и её вложенные строки до
    /// закрывающей; конец - строка с меньшим отступом.
    fn entries(lines: &[String], mut at: usize, indent: usize) -> (Vec<String>, usize) {
        let mut out = Vec::new();
        while at < lines.len() {
            let line = &lines[at];
            let own = line.len() - line.trim_start().len();
            if own < indent {
                break;
            }
            let head = line.trim();
            at += 1;
            let mut entry = format!("{line}\n");
            if head.ends_with('{') || head.ends_with('[') || head.ends_with('(') {
                let (mut inner, next) = entries(lines, at, own + 4);
                let unordered = head == "{" || head.ends_with(": {");
                if unordered {
                    inner.sort();
                }
                entry.extend(inner);
                at = next;
                if let Some(close) = lines.get(at) {
                    entry.push_str(&format!("{close}\n"));
                    at += 1;
                }
            }
            out.push(entry);
        }

        (out, at)
    }

    /// Первая разная строка двух сводок с её местом.
    fn difference(one: &str, other: &str) -> String {
        let (one, other): (Vec<&str>, Vec<&str>) = (one.lines().collect(), other.lines().collect());
        let at = (0..one.len().max(other.len()))
            .find(|&at| one.get(at) != other.get(at))
            .unwrap_or(0);
        let path: Vec<&str> = (one[..at.min(one.len())].iter())
            .filter(|line| line.trim_end().ends_with('{') || line.trim_end().ends_with('['))
            .map(|line| line.trim())
            .collect();

        format!(
            "строка {at} ({}): прямой {:?}, обратный {:?}",
            path.join(" "),
            one.get(at),
            other.get(at)
        )
    }

    /// Поток проверки окружения `Need`.
    const SURVEY: &str = "проверка окружения";
    /// Поток чтения прошлого сеанса.
    const SESSION_READ: &str = "чтение сеанса";
    /// Поток поиска сохранённого после сбоя.
    const RESCUE: &str = "поиск спасённого";

    /// Проверка окружения с командой чата `claude`, где есть только программы `present` и
    /// грамматики; серверов, которые ставит редактор, нет.
    fn environment(
        claude: &str,
        servers: &[pepe_lib::lsp::registry::Entry],
        present: &[String],
    ) -> Vec<crate::platform::environment::Requirement> {
        let look = |name: &str| {
            (present.iter().any(|program| program == name))
                .then(|| PathBuf::from("/usr/bin").join(name))
        };
        let grammar = |path: &Path| path.extension().is_some_and(|extension| extension == "so");

        crate::platform::environment::check_environment(
            claude,
            servers,
            look,
            grammar,
            Path::new("/pepe-scene"),
        )
    }

    /// Два прохода сценария - прямой и обратный порядок получателей фактов - совпали (3.12):
    /// трасса, сводка, эффекты окна по событиям. Итог - прямой проход.
    pub(crate) fn both(
        chain: &str,
        scene: impl Fn(Scene) -> Scene,
        steps: impl Fn(&mut Harness),
    ) -> Harness {
        let pass = |order| {
            let mut harness = scene(Scene::new()).build(order);
            steps(&mut harness);
            harness
        };
        let (forward, reverse) = (pass(Order::Forward), pass(Order::Reverse));
        let (trace, other) = (forward.trace(), reverse.trace());
        assert!(
            trace == other,
            "{chain}: трассы порядков разошлись: прямой {trace:?}, обратный {other:?}"
        );
        let (summary, other) = (forward.summary(), reverse.summary());
        assert!(
            summary == other,
            "{chain}: сводки порядков разошлись: {}",
            difference(&summary, &other)
        );
        assert_eq!(
            forward.ops(),
            reverse.ops(),
            "{chain}: эффекты окна порядков разошлись"
        );

        forward
    }

    /// `scenario!(C1, scene: |s| .., steps: |h| ..)`: сценарий цепочки в обоих порядках,
    /// сравнение 3.12; итог - прямой проход для `expect_trace`.
    macro_rules! scenario {
        ($chain:ident, scene: $scene:expr, steps: $steps:expr $(,)?) => {
            $crate::app::harness::both(stringify!($chain), $scene, $steps)
        };
    }
    pub(crate) use scenario;

    /// Подложенные компоненты: сама обвязка проверяется на их сообщениях, фактах и сроках.
    pub(crate) mod probe {
        use std::{
            collections::BTreeSet,
            path::PathBuf,
            time::{Duration, Instant},
        };

        use crate::app::ask::{Asker, Message, Never, Pending, Ticket};
        use crate::app::{Answer, Component, Cx, Fact, Fx, Layers, Part, WindowOp};
        use crate::editor::board::{
            Board,
            msg::{BoardAnswer, BoardMsg},
        };

        /// Пишет эффекты по командам сценария.
        #[derive(Debug, Default)]
        pub(crate) struct Probe {
            pub(crate) loaded: Vec<u32>,
            waiting: bool,
            due: Option<(Instant, &'static str)>,
            /// Копии текстов, как у держателя.
            copies: Vec<Doc>,
            /// Вопросы к `Tally`.
            asked: Pending<()>,
        }

        /// Копия текста держателя.
        #[derive(Debug)]
        #[expect(dead_code, reason = "копию читает сводка")]
        struct Doc {
            path: PathBuf,
            revision: u64,
            dirty: bool,
        }

        #[derive(Debug)]
        pub(crate) enum ProbeMsg {
            /// Записи `Echo` по порядку, затем `Tally`.
            Fan(Vec<&'static str>),
            /// Факт о себе всем.
            Shout,
            /// Поток "чтение пробы" с ответом `Loaded(n)`, отказ - `Lost`.
            Load(u32),
            Loaded(u32),
            Lost,
            /// Ответ потока больше не нужен.
            Forget,
            /// Срок `name` через `ms`; срок "мигание" даёт только кадр.
            Wait(u64, &'static str),
            Title(&'static str),
            /// Закрыть окно.
            Exit,
            /// Мост, который пишет `Echo` старым путём.
            Bridge,
            /// Копия текста.
            Copy(PathBuf, u64, bool),
            /// Вопрос `Tally`.
            Ask,
            /// Текст в буфер обмена (обстановка).
            Clip(String),
            Answered(Ticket, Answer),
            /// Мост падает, затем запись `Echo`.
            Crash,
            /// Сообщение себе без конца.
            Again,
        }

        impl Message for ProbeMsg {
            fn answered(ticket: Ticket, answer: Answer) -> Option<Self> {
                Some(ProbeMsg::Answered(ticket, answer))
            }
        }

        impl Component for Probe {
            const PART: Part = Part::Probe;
            type Msg = ProbeMsg;
            type Answer = Never;

            fn handle(&mut self, msg: ProbeMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
                match msg {
                    ProbeMsg::Fan(notes) => {
                        for note in notes {
                            fx.to(EchoMsg::Note(note));
                        }
                        fx.to(TallyMsg::Heard("fan"));
                    }
                    ProbeMsg::Shout => fx.fact(Fact::Reset(Part::Probe)),
                    ProbeMsg::Load(n) => {
                        self.waiting = true;
                        let job = move || ProbeMsg::Loaded(n);
                        fx.background("чтение пробы", job, ProbeMsg::Lost);
                    }
                    ProbeMsg::Loaded(n) if self.waiting => {
                        self.loaded.push(n);
                        fx.to(EchoMsg::Note("прочитано"));
                    }
                    ProbeMsg::Loaded(_) => {}
                    ProbeMsg::Lost => fx.to(EchoMsg::Note("отказ")),
                    ProbeMsg::Forget => {
                        self.waiting = false;
                        self.asked = Pending::default();
                    }
                    ProbeMsg::Wait(ms, name) => {
                        self.due = Some((cx.now + Duration::from_millis(ms), name));
                    }
                    ProbeMsg::Title(title) => fx.window(WindowOp::Title(title.into())),
                    ProbeMsg::Exit => fx.window(WindowOp::Exit),
                    ProbeMsg::Bridge => {
                        // мост: Т23
                        fx.legacy("проба моста", |app| {
                            app.send(EchoMsg::Note("мост"))
                        });
                    }
                    ProbeMsg::Copy(path, revision, dirty) => self.copies.push(Doc {
                        path,
                        revision,
                        dirty,
                    }),
                    ProbeMsg::Ask => {
                        let (ticket, asker) = fx.ask::<Tally>();
                        self.asked.wait(ticket, ());
                        fx.to(TallyMsg::Ask(asker));
                    }
                    ProbeMsg::Clip(text) => {
                        let (ticket, asker) = fx.ask::<Board>();
                        self.asked.wait(ticket, ());
                        let lines = false;
                        fx.to(BoardMsg::Copy { text, lines, asker });
                    }
                    ProbeMsg::Answered(ticket, answer) => {
                        let counted = match &answer {
                            Answer::Tally(it) => matches!(**it, Counted),
                            Answer::Board(it) => matches!(**it, BoardAnswer::Copied),
                            _ => false,
                        };
                        assert!(counted, "{answer:?}");
                        self.asked.take(ticket);
                    }
                    ProbeMsg::Crash => {
                        // мост: Т23
                        fx.legacy("падающий мост", |_| panic!("сбой в мосте"));
                        fx.to(EchoMsg::Note("после моста"));
                    }
                    ProbeMsg::Again => fx.to(ProbeMsg::Again),
                }
            }

            fn on_fact(&mut self, fact: &Fact, _: &mut Cx, _: &mut Fx<Self>) {
                if let Fact::Reset(part) = fact {
                    self.asked.forget(*part);
                }
            }

            fn next_deadline(&self) -> Option<(Instant, &'static str)> {
                self.due
            }

            fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
                match self.due.take() {
                    Some((_, "мигание")) => fx.redraw(),
                    Some((_, name)) => fx.to(EchoMsg::Note(name)),
                    None => {}
                }
            }

            fn layers(&self) -> Layers {
                Layers::default()
            }

            fn waits_on(&self, part: Part) -> bool {
                self.asked.waits_on(part)
            }

            fn reset_after_panic(&mut self) {
                self.due = None;
                self.asked = Pending::default();
            }

            fn replay(&self, _: &mut Fx<Self>) {}
        }

        /// Записи по порядку; на факт о `Probe` пишет `Tally`.
        #[derive(Debug, Default)]
        pub(crate) struct Echo {
            pub(crate) notes: Vec<&'static str>,
            due: Option<Instant>,
        }

        #[derive(Debug)]
        pub(crate) enum EchoMsg {
            Note(&'static str),
            /// Срок "эхо" через `ms`.
            Wait(u64),
        }

        impl Message for EchoMsg {
            fn answered(_: Ticket, _: Answer) -> Option<Self> {
                None
            }
        }

        impl Component for Echo {
            const PART: Part = Part::Echo;
            type Msg = EchoMsg;
            type Answer = Never;

            fn handle(&mut self, msg: EchoMsg, cx: &mut Cx, _: &mut Fx<Self>) {
                match msg {
                    EchoMsg::Note(note) => self.notes.push(note),
                    EchoMsg::Wait(ms) => self.due = Some(cx.now + Duration::from_millis(ms)),
                }
            }

            fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
                if let Fact::Reset(Part::Probe) = fact {
                    fx.to(TallyMsg::Heard("echo"));
                }
            }

            fn next_deadline(&self) -> Option<(Instant, &'static str)> {
                self.due.map(|at| (at, "эхо"))
            }

            fn on_deadline(&mut self, _: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
                self.due = None;
                fx.to(TallyMsg::Heard("эхо"));
            }

            fn layers(&self) -> Layers {
                Layers::default()
            }

            fn waits_on(&self, _: Part) -> bool {
                false
            }

            fn reset_after_panic(&mut self) {
                self.due = None;
            }

            fn replay(&self, _: &mut Fx<Self>) {}
        }

        /// Кто что слышал: множеством или, после `Ordered`, по порядку прихода; отвечает на
        /// вопрос `Probe`.
        #[derive(Debug, Default)]
        pub(crate) struct Tally {
            heard: BTreeSet<&'static str>,
            ordered: Option<Vec<&'static str>>,
            asker: Option<Asker<Tally>>,
            /// Вопрос сброшенного спросившего не снимается (нарушение 3.10).
            stubborn: bool,
        }

        #[derive(Debug)]
        pub(crate) enum TallyMsg {
            Heard(&'static str),
            Ordered,
            Ask(Asker<Tally>),
            /// Последний ответ на вопрос.
            Reply,
            /// Вопрос брошен без ответа.
            Abandon,
            /// Вопросы сброшенного не снимаются.
            Stubborn,
        }

        /// Ответ `Tally`.
        #[derive(Debug)]
        pub(crate) struct Counted;

        impl Message for TallyMsg {
            fn answered(_: Ticket, _: Answer) -> Option<Self> {
                None
            }
        }

        impl Component for Tally {
            const PART: Part = Part::Tally;
            type Msg = TallyMsg;
            type Answer = Counted;

            fn handle(&mut self, msg: TallyMsg, _: &mut Cx, fx: &mut Fx<Self>) {
                match msg {
                    TallyMsg::Heard(name) => {
                        self.heard.insert(name);
                        if let Some(ordered) = &mut self.ordered {
                            ordered.push(name);
                        }
                    }
                    TallyMsg::Ordered => self.ordered = Some(Vec::new()),
                    TallyMsg::Ask(asker) => self.asker = Some(asker),
                    TallyMsg::Reply => {
                        if let Some(asker) = self.asker.take() {
                            fx.answer(asker, Counted);
                        }
                    }
                    TallyMsg::Abandon => self.asker = None,
                    TallyMsg::Stubborn => self.stubborn = true,
                }
            }

            fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
                let Fact::Reset(part) = fact else {
                    return;
                };
                if *part == Part::Probe {
                    fx.to(TallyMsg::Heard("tally"));
                }
                let from = (self.asker.as_ref()).is_some_and(|asker| asker.is_from(*part));
                if from && !self.stubborn {
                    self.asker = None;
                }
            }

            fn next_deadline(&self) -> Option<(Instant, &'static str)> {
                None
            }

            fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

            fn layers(&self) -> Layers {
                Layers::default()
            }

            fn waits_on(&self, _: Part) -> bool {
                false
            }

            fn reset_after_panic(&mut self) {
                self.asker = None;
            }

            fn replay(&self, _: &mut Fx<Self>) {}
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::Duration;

        use super::probe::{Echo, EchoMsg, Probe, ProbeMsg, TallyMsg};
        use super::{Order, Scene, Source, Step, canonical, copies};
        use crate::app::Component;
        use crate::app::Part;
        use crate::editor::{Panes, Texts};

        fn bare() -> super::Harness {
            Scene::new().build(Order::Forward)
        }

        const FAN: &str = r#"
            - to(Цикл, Probe, "Fan")
              - to(Probe, Echo, "Note")
              - to(Probe, Echo, "Note")
              - to(Probe, Tally, "Heard")
        "#;

        #[test]
        fn message_from_the_loop_is_a_root_and_its_effects_are_children_in_order() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a", "b"]));
            h.expect_trace(FAN);
            assert_eq!(h.view::<Echo>().notes, ["a", "b"]);
        }

        #[test]
        #[should_panic(expected = "трасса другая")]
        fn trace_with_an_extra_entry_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a"]));
            h.expect_trace(FAN);
        }

        #[test]
        #[should_panic(expected = "трасса другая")]
        fn trace_with_a_missing_entry_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a", "b", "c"]));
            h.expect_trace(FAN);
        }

        #[test]
        #[should_panic(expected = "трасса другая")]
        fn trace_with_another_order_within_a_handler_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a", "b"]));
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Fan")
                  - to(Probe, Echo, "Note")
                  - to(Probe, Tally, "Heard")
                  - to(Probe, Echo, "Note")
                "#,
            );
        }

        /// Сообщение от имени компонента и факт: дети факта - по получателю в порядке `Part`.
        const SHOUT: &str = r#"
            - to(Echo, Probe, "Shout")
              - fact(Probe, "Reset")
                - to(Echo, Tally, "Heard")
                - to(Tally, Tally, "Heard")
        "#;

        #[test]
        fn fact_children_are_grouped_by_recipient_and_both_orders_agree() {
            let h = super::scenario!(
                C0,
                scene: |s| s,
                steps: |h| h.send(Part::Echo, ProbeMsg::Shout),
            );
            h.expect_trace(SHOUT);
        }

        #[test]
        #[should_panic(expected = "сводки порядков разошлись")]
        fn two_orders_with_different_summaries_fail() {
            super::scenario!(
                C0,
                scene: |s| s,
                steps: |h| {
                    h.send(Source::Loop, TallyMsg::Ordered);
                    h.send(Part::Echo, ProbeMsg::Shout);
                },
            );
        }

        #[test]
        fn thread_waits_in_the_queue_and_its_reply_is_a_root() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Load(7));
            let job = super::Job {
                part: Part::Probe,
                name: "чтение пробы",
            };
            assert_eq!(h.jobs(), [job]);
            assert!(h.view::<Probe>().loaded.is_empty());
            h.run(Part::Probe, "чтение пробы");
            assert!(h.jobs().is_empty());
            assert_eq!(h.view::<Probe>().loaded, [7]);
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Load")
                  - spawn(Probe, "чтение пробы")
                - reply(Probe, "Loaded")
                  - to(Probe, Echo, "Note")
                "#,
            );
        }

        #[test]
        fn lost_thread_answers_with_its_lost_message() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Load(7));
            h.lose(Part::Probe, "чтение пробы");
            assert!(h.view::<Probe>().loaded.is_empty());
            assert_eq!(h.view::<Echo>().notes, ["отказ"]);
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Load")
                  - spawn(Probe, "чтение пробы")
                - reply(Probe, "Lost")
                  - to(Probe, Echo, "Note")
                "#,
            );
        }

        #[test]
        fn late_reply_after_the_wait_is_dropped() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Load(7));
            let held = h.hold(Part::Probe, "чтение пробы");
            h.send(Source::Loop, ProbeMsg::Forget);
            h.late_reply(held);
            assert!(h.view::<Probe>().loaded.is_empty());
        }

        #[test]
        #[should_panic(expected = "поздний ответ изменил состояние")]
        fn late_reply_that_changes_state_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Load(7));
            let held = h.hold(Part::Probe, "чтение пробы");
            h.late_reply(held);
        }

        #[test]
        fn deadlines_fire_by_time_then_part_and_redraw_only_ones_leave_no_root() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Wait(300, "проба"));
            h.send(Source::Loop, EchoMsg::Wait(100));
            h.advance(Duration::from_millis(50));
            h.send(Source::Loop, ProbeMsg::Wait(10, "мигание"));
            h.advance(Duration::from_secs(1));
            h.send(Source::Loop, ProbeMsg::Wait(500, "проба"));
            h.advance(Duration::from_millis(499));
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Wait")
                - to(Цикл, Echo, "Wait")
                - to(Цикл, Probe, "Wait")
                - deadline(Echo, "эхо")
                  - to(Echo, Tally, "Heard")
                - to(Цикл, Probe, "Wait")
                "#,
            );
            h.advance(Duration::from_millis(1));
            assert_eq!(h.view::<Echo>().notes, ["проба"]);
        }

        #[test]
        fn panic_in_a_message_resets_the_part_and_the_rest_of_the_stack_goes_on() {
            let mut h = bare();
            h.panic_in(Part::Echo, Step::Msg("Note"));
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a", "b"]));
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Fan")
                  - to(Probe, Echo, "Note")
                    - panic(Echo)
                      - fact(Исполнитель, "Reset")
                      - fact(Texts, "Resynced")
                      - fact(Panes, "Shown")
                      - fact(Layout, "Laid")
                      - fact(Config, "Configured")
                  - to(Probe, Echo, "Note")
                  - to(Probe, Tally, "Heard")
                "#,
            );
            assert_eq!(h.view::<Echo>().notes, ["b"]);
        }

        #[test]
        fn panic_in_a_fact_resets_the_part_before_the_consequences() {
            let h = super::scenario!(
                C0,
                scene: |s| s,
                steps: |h| {
                    h.panic_in(Part::Tally, Step::Fact("Reset"));
                    h.send(Source::Loop, ProbeMsg::Shout);
                },
            );
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Shout")
                  - fact(Probe, "Reset")
                    - to(Echo, Tally, "Heard")
                    - panic(Tally)
                      - fact(Исполнитель, "Reset")
                      - fact(Texts, "Resynced")
                      - fact(Panes, "Shown")
                      - fact(Layout, "Laid")
                      - fact(Config, "Configured")
                "#,
            );
        }

        #[test]
        fn panic_in_a_deadline_is_under_its_root() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Wait(10, "проба"));
            h.panic_in(Part::Probe, Step::Deadline("проба"));
            h.advance(Duration::from_millis(10));
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Wait")
                - deadline(Probe, "проба")
                  - panic(Probe)
                    - fact(Исполнитель, "Reset")
                      - to(Echo, Tally, "Heard")
                      - to(Tally, Tally, "Heard")
                    - fact(Texts, "Resynced")
                    - fact(Panes, "Shown")
                    - fact(Layout, "Laid")
                    - fact(Config, "Configured")
                "#,
            );
        }

        #[test]
        #[should_panic(expected = "впрыск не сработал")]
        fn panic_in_a_variant_never_delivered_fails() {
            let mut h = bare();
            h.panic_in(Part::Echo, Step::Msg("Wait"));
            h.send(Source::Loop, ProbeMsg::Fan(vec!["a"]));
            h.trace();
            h.summary();
        }

        #[test]
        fn question_answered_once_leaves_no_ticket() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Ask);
            assert!(h.view::<Probe>().waits_on(Part::Tally));
            h.send(Source::Loop, TallyMsg::Reply);
            assert!(!h.view::<Probe>().waits_on(Part::Tally));
        }

        #[test]
        #[should_panic(expected = "неизвестному билету")]
        fn answer_by_an_unknown_ticket_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Ask);
            h.send(Source::Loop, ProbeMsg::Forget);
            h.send(Source::Loop, TallyMsg::Reply);
        }

        #[test]
        #[should_panic(expected = "брошен без последнего ответа")]
        fn asker_dropped_without_the_last_answer_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Ask);
            h.send(Source::Loop, TallyMsg::Abandon);
        }

        #[test]
        fn reset_of_either_side_ends_the_question() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Ask);
            h.panic_in(Part::Tally, Step::Msg("Reply"));
            h.send(Source::Loop, TallyMsg::Reply);
            assert!(!h.view::<Probe>().waits_on(Part::Tally));
            h.send(Source::Loop, ProbeMsg::Ask);
            h.panic_in(Part::Probe, Step::Msg("Shout"));
            h.send(Source::Loop, ProbeMsg::Shout);
            h.send(Source::Loop, TallyMsg::Reply);
        }

        #[test]
        #[should_panic(expected = "осталось обязательство")]
        fn obligation_kept_after_the_reset_fails() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Ask);
            h.send(Source::Loop, TallyMsg::Stubborn);
            h.panic_in(Part::Probe, Step::Msg("Shout"));
            h.send(Source::Loop, ProbeMsg::Shout);
        }

        #[test]
        fn panic_in_a_bridge_replays_the_state_and_the_stack_goes_on() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Crash);
            assert_eq!(h.view::<Echo>().notes, ["после моста"]);
            let trace = h.trace();
            let want = "  - legacy(\"падающий мост\")\n    - panic(Цикл)\n      - fact(Texts, \"Resynced\")";
            assert!(trace.contains(want), "{trace}");
            assert!(trace.contains("  - to(Probe, Echo, \"Note\")\n"), "{trace}");
        }

        #[test]
        fn endless_messages_are_cut_and_the_state_is_replayed() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Again);
            let trace = h.trace();
            assert!(trace.contains("- panic(Цикл)\n"), "{trace}");
            h.send(Source::Loop, ProbeMsg::Fan(vec!["дальше"]));
            assert_eq!(h.view::<Echo>().notes, ["дальше"]);
        }

        #[test]
        fn bridge_is_a_legacy_entry_with_what_it_did_under_it() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Bridge);
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Bridge")
                  - legacy("проба моста")
                    - to(Цикл, Echo, "Note")
                "#,
            );
        }

        #[test]
        fn window_effects_are_entries_and_agree_in_both_orders() {
            let h = super::scenario!(
                C0,
                scene: |s| s,
                steps: |h| h.send(Source::Loop, ProbeMsg::Title("заголовок")),
            );
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Title")
                  - window(Probe, "Title")
                "#,
            );
        }

        #[test]
        #[should_panic(expected = "прогон кончился")]
        fn exit_is_an_entry_and_ends_the_run() {
            let mut h = bare();
            h.send(Source::Loop, ProbeMsg::Exit);
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Exit")
                  - window(Probe, "Exit")
                "#,
            );
            h.send(Source::Loop, ProbeMsg::Forget);
        }

        #[test]
        fn scene_opens_and_edits_files_without_entries_and_copies_are_checked() {
            let h = super::scenario!(
                C0,
                scene: |s| s
                    .project(&[("a.txt", "один"), ("src/b.rs", "fn b() {}")])
                    .git()
                    .open("a.txt")
                    .edited("a.txt", "два"),
                steps: |h| h.send(Source::Loop, ProbeMsg::Fan(vec![])),
            );
            h.expect_trace(
                r#"
                - to(Цикл, Probe, "Fan")
                  - to(Probe, Tally, "Heard")
                "#,
            );
            let shown = h.view::<Panes>().shown();
            let shown = h.view::<Texts>().at(shown).expect("показан");
            assert!(shown.is_dirty());
            assert_eq!(shown.buffer().path(), h.path("a.txt"));
            let revision = shown.buffer().revision();
            let mut h = h;
            h.send(
                Source::Loop,
                ProbeMsg::Copy(h.path("a.txt"), revision, true),
            );
            h.copies_agree();
        }

        #[test]
        #[should_panic(expected = "копия")]
        fn stale_copy_fails() {
            let mut h = Scene::new()
                .project(&[("a.txt", "один")])
                .open("a.txt")
                .build(Order::Forward);
            let path = h.path("a.txt");
            h.send(Source::Loop, ProbeMsg::Copy(path, 1, false));
            h.copies_agree();
        }

        #[test]
        fn scene_reads_the_session_with_places() {
            let place = "place 0.0-1.2;0.0;0;0; <проект>/a.txt";
            let h = Scene::new()
                .project(&[("a.txt", "один\nдва")])
                .session(place)
                .build(Order::Forward);
            let session = h.view::<crate::session::state::Session>();
            assert!(session.placement(&h.path("a.txt")).is_some());
        }

        #[test]
        fn scene_places_a_closed_file_and_checks_the_tools() {
            let (_, placement) = pepe_lib::session::places::places(b"place 1.0-1.2;0.0;0;0; /a")
                .pop()
                .expect("место");
            let h = Scene::new()
                .settings(pepe_lib::config::settings::TEMPLATE)
                .tools(&["git"])
                .project(&[("a.txt", "один\nдва")])
                .placement("a.txt", placement)
                .build(Order::Forward);
            let session = h.view::<crate::session::state::Session>();
            assert!(session.placement(&h.path("a.txt")).is_some());
            let needs = h
                .view::<crate::chrome::need::Need>()
                .surveyed()
                .expect("проверка");
            let found = |name: &str| {
                needs
                    .iter()
                    .any(|need| need.name == name && need.found.is_some())
            };
            assert!(found("git") && !found("claude"));
        }

        #[test]
        fn frame_goes_the_old_way_and_a_key_through_keymap() {
            let mut h = Scene::new()
                .project(&[("a.txt", "один")])
                .open("a.txt")
                .build(Order::Forward);
            h.frame();
            h.key("Ctrl+Shift+F12");
            let trace = h.trace();
            let frame = "- legacy(\"кадр\")\n  - fact(Исполнитель, \"Frame\")\n";
            assert!(trace.starts_with(frame), "{trace}");
            // Клавиша идёт входом Keymap: Acted и Key от цикла.
            assert!(trace.contains("- to(Цикл, Keymap, \"Key\")\n"), "{trace}");
        }

        #[test]
        fn summary_orders_maps_and_sets_and_hides_moments() {
            let text = "Parts {\n    a: {\n        \"b\": 1,\n        \"a\": [\n            2,\n            1,\n        ],\n    },\n    at: Instant {\n        tv_sec: 5,\n        tv_nsec: 7,\n    },\n    s: S {\n        y: 1,\n        x: 2,\n    },\n}";
            let want = "Parts {\n    a: {\n        \"a\": [\n            2,\n            1,\n        ],\n        \"b\": 1,\n    },\n    at: Instant {\n        tv_sec: _,\n        tv_nsec: _,\n    },\n    s: S {\n        y: 1,\n        x: 2,\n    },\n}\n";
            assert_eq!(canonical(text), want);
        }

        #[test]
        fn holder_that_lost_a_copy_fails() {
            let text = |doc: &str| {
                format!(
                    "Parts {{\n    texts: Texts {{\n        list: [\n            Editor {{\n                path: \"a\",\n                revision: 1,\n                dirty: false,\n            }},\n        ],\n    }},\n    parse: Parse {{\n        docs: [{doc}],\n    }},\n}}\n"
                )
            };
            let copy = "\n            Doc {\n                path: \"a\",\n                revision: 1,\n                dirty: false,\n            },\n        ";
            assert_eq!(super::agree(&text(copy), &["parse"]), Ok(()));
            let lost = super::agree(&text(""), &["parse"]).expect_err("потеря копии");
            assert!(lost.contains("потерял копию"), "{lost}");
            assert_eq!(super::agree(&text(""), &[]), Ok(()));
        }

        #[test]
        fn copies_are_read_from_records_of_their_kind() {
            let text = "    probe: Probe {\n        copies: [\n            Doc {\n                path: \"<проект>/a.txt\",\n                revision: 3,\n                dirty: true,\n            },\n        ],\n    },\n";
            let found = copies(text, "Doc");
            let want = ("\"<проект>/a.txt\"".into(), "3".into(), "true".into());
            assert_eq!(found, [want]);
        }
    }
}

/// Замеры окном без дисплея (`pepe --measure`): запуск до первого кадра с текстом, прокрутка
/// колесом с доездом, набор и дополнение - нажатие и кадр. Потоки и часы настоящие; тот же сценарий у
/// `pepe-next --measure` даёт им пороги.
#[cfg(all(feature = "measure", not(test)))]
mod timing {
    use std::{
        cell::Cell,
        path::{Path, PathBuf},
        sync::mpsc::{self, Receiver},
        time::{Duration, Instant},
    };

    use pepe_core::{Command, Cursor, Editor};
    use pepe_lib::{
        config::settings::Settings,
        keymap::{Bindings, pressed::press},
        lang::syntax::Language,
        search::files::listed,
    };
    use pepe_ui::keys::Act;
    use pepe_ui::measure::{
        self, BUDGET, By, FRAMES, GRAMMAR, LANGUAGES, Measure, RANK, RANKED, Sample, WRAP, time,
    };
    use winit::event::{MouseScrollDelta, TouchPhase};

    use crate::app::component::{Has, Screen};
    use crate::app::{App, Event, Msg, Proxy};
    use crate::editor::Texts;
    use crate::editor::texts::msg::{How, On, ScrollAfter, TextsMsg};
    use crate::files::msg::FilesMsg;
    use crate::infra::proxy::EventLoopClosed;
    use crate::lang::parse::Parse;
    use crate::search::msg::SearchMsg;

    thread_local! {
        /// Окно замера без дисплея.
        static SCREEN: Cell<Option<Screen>> = const { Cell::new(None) };
    }

    /// Окно замера; без замера - `None`. Без дисплея окна нет, кадр - под это.
    pub(crate) fn screen() -> Option<Screen> {
        SCREEN.get()
    }

    /// Запуски, нажатия и шаги колеса на замер.
    const LAUNCHES: usize = 20;
    const KEYS: usize = 300;
    const NOTCHES: usize = 30;
    /// Сколько после шага колеса идут кадры доезда и через сколько друг за другом.
    const GLIDE: Duration = Duration::from_millis(250);
    const FRAME: Duration = Duration::from_millis(8);
    /// Тишина: столько без событий потоков.
    const QUIET: Duration = Duration::from_millis(30);
    /// Дольше этого первого кадра не ждут.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// Окно без дисплея с проектом в каталоге замера.
    struct Rig {
        app: App,
        events: Receiver<Event>,
        pixels: Vec<u32>,
    }

    /// Окно без дисплея размером `size`.
    fn window(size: (usize, usize)) {
        SCREEN.set(Some(Screen {
            width: size.0 as u32,
            height: size.1 as u32,
            factor: 1.0,
            maximized: false,
        }));
    }

    impl Rig {
        fn new(sample: &Sample) -> Self {
            Rig::at(&sample.root, &sample.state, sample.size)
        }

        /// Проект `root`, каталог состояния `state`, окно `size`.
        fn at(root: &Path, state: &Path, size: (usize, usize)) -> Self {
            window(size);
            let (sender, events) = mpsc::channel();
            let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| EventLoopClosed));
            let state = Some(state.to_owned());
            let mut app = App::new(Settings::default(), None, state, proxy, (None, None));
            app.send(FilesMsg::OpenProject(root.to_owned()));
            app.project(crate::session::msg::SessionMsg::Recall);

            Rig {
                app,
                events,
                pixels: Vec::new(),
            }
        }

        fn open(&mut self, path: &Path) {
            let how = How::default();
            let path = path.to_owned();
            self.app.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }

        fn shown(&self, path: &Path) -> bool {
            let texts = Has::<Texts>::part(&self.app.parts);

            texts
                .shown()
                .is_some_and(|editor| editor.buffer().path() == path)
        }

        /// События потоков, пока `done` ложно; `false` - не дождались.
        fn until(&mut self, done: impl Fn(&Self) -> bool) -> bool {
            let started = Instant::now();
            while !done(self) {
                let Some(left) = PATIENCE.checked_sub(started.elapsed()) else {
                    return false;
                };
                match self.events.recv_timeout(left) {
                    Ok(event) => self.app.on_user_event(event),
                    Err(_) => return false,
                }
                self.app.deadlines(Instant::now());
            }

            true
        }

        /// События потоков и сроки, пока они идут.
        fn settle(&mut self) {
            while let Ok(event) = self.events.recv_timeout(QUIET) {
                self.app.on_user_event(event);
            }
            self.app.deadlines(Instant::now());
            self.frame();
        }

        fn frame(&mut self) {
            self.app
                .draw_to(&mut self.pixels)
                .expect("кадр без дисплея");
        }
    }

    /// Запуск до первого кадра с текстом, прокрутка колесом, набор.
    pub(crate) fn rows() -> Vec<Measure> {
        let mut rows = Vec::new();
        rows.extend(launch());
        rows.extend(scroll());
        rows.extend(typing());
        rows.extend(completion());
        SCREEN.set(None);

        rows
    }

    /// Окно, проект и файл - до первого кадра, в котором файл показан.
    fn launch() -> Option<Measure> {
        let sample = measure::launch();
        let mut times = Vec::new();
        for _ in 0..LAUNCHES {
            let mut shown = true;
            times.push(time(|| {
                let mut rig = Rig::new(&sample);
                rig.open(&sample.file);
                shown = rig.until(|rig| rig.shown(&sample.file));
                rig.frame();
            }));
            if !shown {
                println!("запуск: файл не показан за {PATIENCE:?}");
                return None;
            }
        }

        Some(sample.measure("запуск до первого кадра", times, By::P99))
    }

    /// Шаги колеса вниз над текстом и кадры доезда после каждого.
    fn scroll() -> Option<Measure> {
        let sample = measure::scroll(false);
        let mut rig = Rig::new(&sample);
        rig.open(&sample.file);
        if !rig.until(|rig| rig.shown(&sample.file)) {
            return None;
        }
        rig.settle();
        rig.app.pointer(sample.over);
        let mut times = Vec::new();
        for _ in 0..NOTCHES {
            times.push(time(|| {
                rig.app
                    .roll(MouseScrollDelta::LineDelta(0.0, -3.0), TouchPhase::Moved);
                rig.frame();
            }));
            let began = Instant::now();
            while began.elapsed() < GLIDE {
                std::thread::sleep(FRAME);
                times.push(time(|| {
                    rig.app.deadlines(Instant::now());
                    rig.frame();
                }));
                while let Ok(event) = rig.events.try_recv() {
                    rig.app.on_user_event(event);
                }
            }
            rig.settle();
        }

        Some(sample.measure("прокрутка колесом, кадр", times, By::P99))
    }

    /// Буква в середине текста: нажатие и кадр; итоги потоков - между нажатиями.
    fn typing() -> Option<Measure> {
        let sample = measure::scroll(true);
        let mut rig = Rig::new(&sample);
        rig.open(&sample.file);
        if !rig.until(|rig| rig.shown(&sample.file)) {
            return None;
        }
        rig.settle();
        for stroke in sample.reach {
            rig.app.key(&press::pressed(stroke));
        }
        rig.settle();
        let mut times = Vec::new();
        for _ in 0..KEYS {
            times.push(time(|| {
                rig.app.key(&press::text("x"));
                rig.frame();
            }));
            rig.settle();
        }

        Some(sample.measure("набор буквы, нажатие и кадр", times, By::P99))
    }

    /// Набор в середине класса PHP в 50 тыс. строк: каждое набранное - с новой строки, первая буква
    /// и следующие, по 50 раз; время - нажатие буквы и кадр.
    fn completion() -> Vec<Measure> {
        let sample = measure::completion();
        let mut rig = Rig::new(&sample);
        rig.open(&sample.file);
        if !rig.until(|rig| rig.shown(&sample.file)) {
            return Vec::new();
        }
        rig.settle();
        let texts = Has::<Texts>::part(&rig.app.parts);
        let lines = texts
            .shown()
            .map_or(0, |editor| editor.buffer().line_count());
        let cursor = pepe_core::Cursor {
            line: lines / 2,
            column: 0,
        };
        let (on, scroll) = (On::Shown, ScrollAfter::Reveal);
        let select = false;
        let command = pepe_core::Command::Place { cursor, select };
        rig.app.send(TextsMsg::Apply {
            on,
            command,
            scroll,
        });
        rig.settle();
        let (mut first, mut next) = (Vec::new(), Vec::new());
        let typed = measure::COMPLETED.iter();
        for typed in typed.flat_map(|typed| std::iter::repeat_n(typed, 50)) {
            for stroke in measure::NEW_LINE {
                rig.app.key(&press::pressed(stroke));
            }
            rig.settle();
            for (index, letter) in typed.chars().enumerate() {
                let spent = time(|| {
                    rig.app.key(&press::text(&letter.to_string()));
                    rig.frame();
                });
                rig.settle();
                match index {
                    0 => first.push(spent),
                    _ => next.push(spent),
                }
            }
        }

        vec![
            sample.measure("дополнение, первая буква в строке", first, By::P99),
            sample.measure("дополнение, следующие буквы", next, By::P99),
        ]
    }

    /// Окно замеров кадра, переноса, ранжирования и грамматик.
    const SIZE: (usize, usize) = (1920, 1013);

    impl Rig {
        /// Команда показанному тексту; область просмотра за курсором не идёт.
        fn apply(&mut self, command: Command) {
            let (on, scroll) = (On::Shown, ScrollAfter::Stay);
            self.app.send(TextsMsg::Apply {
                on,
                command,
                scroll,
            });
        }

        fn editor(&self) -> Option<&Editor> {
            Has::<Texts>::part(&self.app.parts).shown()
        }

        /// Шаг `step` и кадр: время.
        fn timed(&mut self, step: impl FnOnce(&mut Self)) -> f64 {
            time(|| {
                step(self);
                self.frame();
            })
        }

        /// События потоков до списка ранжирования строки поиска файла.
        fn ranked(&mut self) {
            let started = Instant::now();
            while let Some(left) = PATIENCE.checked_sub(started.elapsed()) {
                let Ok(event) = self.events.recv_timeout(left) else {
                    return;
                };
                let ranked = matches!(&event, Event::Reply(Msg::Search(SearchMsg::Ranked { .. })));
                self.app.on_user_event(event);
                if ranked {
                    return;
                }
            }
        }

        /// Есть цвета подсветки текста `path`.
        fn colored(&self, path: &Path) -> bool {
            let parse = Has::<Parse>::part(&self.app.parts);

            parse
                .text_facts(path)
                .is_some_and(|facts| facts.plain.is_some())
        }
    }

    /// Окно с файлом `file` с текстом `text` в проекте `name`, показанным, и тишиной потоков.
    fn opened(name: &str, file: &str, text: &str) -> Option<(Rig, PathBuf)> {
        let (root, state) = measure::place(name, &[(file, text)]);
        let path = root.join(file);
        let mut rig = Rig::at(&root, &state, SIZE);
        rig.open(&path);
        if !rig.until(|rig| rig.shown(&path)) {
            println!("{file}: не показан");
            return None;
        }
        rig.settle();

        Some((rig, path))
    }

    /// Правка в середине файлов замера кадра командой, как у `pepe-next --measure`: при сдвиге
    /// к концу строк, затем без сдвига; время - команда и кадр окна.
    pub(crate) fn edits() -> Vec<Measure> {
        let mut out = Vec::new();
        for (index, (kind, content)) in measure::frame_files().into_iter().enumerate() {
            let Some((mut rig, _)) = opened(&format!("frames-{index}"), "frames.rs", &content)
            else {
                continue;
            };
            drop(content);
            let Some(editor) = rig.editor() else {
                continue;
            };
            let lines = editor.buffer().line_count();
            let room = editor.buffer().line_len(0) as f64 - 60.0;
            let (left, top) = (editor.left(), editor.top());
            rig.apply(Command::Shift(room - left));
            let middle = lines / 2;
            rig.apply(Command::Scroll(middle as f64 - top));
            let cursor = Cursor {
                line: middle + 5,
                column: 10,
            };
            let select = false;
            rig.apply(Command::Place { cursor, select });
            rig.settle();
            for name in ["правка при сдвиге", "правка"] {
                let mut times = Vec::new();
                for _ in 0..FRAMES {
                    times.push(rig.timed(|rig| rig.apply(Command::Type("я".into()))));
                    rig.settle();
                }
                out.push(Measure::of(
                    format!("{kind}, {name}"),
                    times,
                    BUDGET,
                    By::P50,
                ));
                let left = rig.editor().map_or(0.0, Editor::left);
                rig.apply(Command::Shift(-left));
            }
        }

        out
    }

    /// Перенос строк файла в 300 тыс. строк, каждая десятая - длинная, как у `pepe-next
    /// --measure`: включение и выключение, смена ширины окна, прокрутка, набор и вставка строк;
    /// время - шаг и кадр окна.
    pub(crate) fn wrap() -> Vec<Measure> {
        let Some((mut rig, _)) = opened("wrap", "wrap.txt", &measure::wrap_text()) else {
            return Vec::new();
        };
        let (mut on, mut off) = (Vec::new(), Vec::new());
        for _ in 0..10 {
            on.push(rig.timed(|rig| rig.app.send(TextsMsg::Wrap)));
            off.push(rig.timed(|rig| rig.app.send(TextsMsg::Wrap)));
        }
        rig.app.send(TextsMsg::Wrap);
        // Ширина текста - 80 и 100 колонок окна 1920 точек.
        let widths = (0..10)
            .map(|step| rig.timed(|_| window((SIZE.0 - step % 2 * 400, SIZE.1))))
            .collect();
        window(SIZE);
        rig.frame();
        let top = rig.editor().map_or(0.0, Editor::top);
        rig.apply(Command::Scroll(150_000.0 - top));
        let scroll = (0..100)
            .map(|_| rig.timed(|rig| rig.apply(Command::Scroll(1.0))))
            .collect();
        let cursor = Cursor {
            line: 150_000,
            column: 4,
        };
        let select = false;
        rig.apply(Command::Place { cursor, select });
        let mut typed = Vec::new();
        for _ in 0..100 {
            typed.push(rig.timed(|rig| rig.app.key(&press::text("x"))));
            rig.settle();
        }
        let inserted = (0..100)
            .map(|_| rig.timed(|rig| rig.apply(Command::Insert("a\nb\n".into()))))
            .collect();
        let name = |what: &str| format!("перенос, {what}");

        vec![
            Measure::of(name("включение"), on, WRAP, By::P50),
            Measure::of(name("выключение"), off, WRAP, By::P50),
            Measure::of(name("смена ширины"), widths, WRAP, By::P50),
            Measure::of(name("кадр прокрутки"), scroll, BUDGET, By::P99),
            Measure::of(name("набор буквы"), typed, BUDGET, By::P99),
            Measure::of(name("вставка строк"), inserted, BUDGET, By::P99),
        ]
    }

    /// Строка поиска файла проекта `PEPE_RANK_PROJECT` (без него - текущего каталога), как у
    /// `pepe-next --measure`: каждая буква набора по 20 раз, время - до списка в кадре.
    pub(crate) fn ranking() -> Vec<Measure> {
        let root = std::env::var("PEPE_RANK_PROJECT").unwrap_or_else(|_| ".".into());
        let root = Path::new(&root)
            .canonicalize()
            .expect("проект ранжирования");
        let (_, state) = measure::place("ranking", &[]);
        let mut rig = Rig::at(&root, &state, SIZE);
        rig.settle();
        let names = listed(&root, &|| false).0.len();
        let strokes = Bindings::default().strokes(Act::FindFile);
        rig.app.key(&press::of(strokes[0]));
        rig.settle();
        let mut out = Vec::new();
        for typed in RANKED {
            let mut times = Vec::new();
            for _ in 0..20 {
                for letter in typed.chars() {
                    times.push(rig.timed(|rig| {
                        rig.app.key(&press::text(&letter.to_string()));
                        rig.ranked();
                    }));
                }
                for _ in typed.chars() {
                    rig.app.key(&press::pressed("Backspace"));
                    rig.settle();
                }
            }
            let name = format!("файлы, {names} имён, {typed}");
            out.push(Measure::of(name, times, RANK, By::P99));
        }

        out
    }

    /// Установленные грамматики (`tools/grammars.py`), как у `pepe-next --measure`: открытие
    /// файла языка до первых цветов - чтение, загрузка грамматики с настоящего пути, первая
    /// подсветка, кадр. Файл Rust - разбор строк кода `pepe-lib`, прочие - "x".
    pub(crate) fn grammars() -> Vec<Measure> {
        let files: Vec<(&str, &str)> = (LANGUAGES.iter())
            .map(|&name| (name, if name == "a.rs" { measure::RUST } else { "x" }))
            .collect();
        let (root, state) = measure::place("grammars", &files);
        let mut rig = Rig::at(&root, &state, SIZE);
        rig.settle();
        let (mut out, mut seen) = (Vec::new(), std::collections::BTreeSet::new());
        for name in LANGUAGES {
            let path = root.join(name);
            let grammar = Language::of(&path).and_then(|language| language.grammar_name());
            let spent = time(|| {
                rig.open(&path);
                let colored = |rig: &Rig| rig.colored(&path) || grammar.is_none();
                rig.until(|rig| rig.shown(&path) && colored(rig));
                rig.frame();
            });
            rig.settle();
            let Some((grammar, _)) = grammar.filter(|(grammar, _)| seen.insert(*grammar)) else {
                continue;
            };
            let name = format!("грамматика {grammar}: загрузка и первая подсветка");
            out.push(Measure::of(name, vec![spent], GRAMMAR, By::P50));
        }

        out
    }
}
