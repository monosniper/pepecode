//! Замороженные списки `pepe-arch` (plan.md 3.11 и раздел 4). Данные, а не код: `pepe-arch` читает
//! константы этого файла разбором `syn`, в сборку файл не входит. Правка любой строки - только
//! строкой задания мастера.

/// Блок `frozen` плана (3.11), дословно.
const FROZEN: &str = r#"
Компоненты: Texts, Panes, History, Session, Guard, Layout, Blink, Busy, Notice, Parse, Diag, Hints, Nav, Servers, Vcs, Config, Need, Setup, Files, FileOps, Disk, Prompt, Search, Viewers, Popup, Talk, Board, Mouse, Keymap
Службы: Busy, Notice, Popup, Board
Ввод: Keymap, Mouse
Вне предела: Keymap, Mouse, Цикл, Исполнитель
Вход действий: Mouse, Popup
Ввод несколько: Mouse::outside_first, Mouse::peek_press, Mouse::tree_row_press, Mouse::tab_close_press, Mouse::sign_press, Mouse::text_press, Mouse::right_press
Предел: 4
Листьев входа: 38
Fact: Opened(Doc), Edited { doc: Doc, changes: Arc<[Change]> }, Caret(Caret), Closed { path: PathBuf, dir_still_open: bool, placement: Option<Placement> }, OpenFailed(PathBuf), Saved { path: PathBuf, state: u64, clean: bool }, Resynced(TextsState), Shown { path: Option<PathBuf>, other: Option<PathBuf>, covered: bool }, Moved(PathBuf, PathBuf), DiskChanged(DiskEventBatch, bool), ProjectClosing, ProjectOpened(PathBuf), Resync, Configured(Arc<Settings>, SettingsDiff), Laid(Split), Acted { input: InputKind }, Focused(bool), Modifiers(Mods), PointerLeft, Resized, Frame, Drawn, Reset(Part)
Факты Texts: Opened, Edited, Caret, Closed, OpenFailed, Saved, Resynced
Факты Panes: Shown
Факты FileOps: Moved
Факты Disk: DiskChanged
Факты Files: ProjectClosing, ProjectOpened
Факты Vcs: Resync
Факты Config: Configured
Факты Layout: Laid
Факты Цикл: Acted, Focused, Modifiers, PointerLeft, Resized
Факты Исполнитель: Frame, Drawn, Reset
Состояние: Resynced, Shown, Configured, Laid, ProjectOpened
Effect: To(Msg), Fact(Fact, Audience), Redraw, Spawn(&'static str, Job, Keep), Window(WindowOp), Paint(PaintOp)
Audience: All, Only(Part)
Keep: Detach, JoinOnExit
WindowOp: Exit, Launch { root: PathBuf, base: Option<String>, label: Option<String> }, Title(String), DragResize(ResizeDirection), DragMove, Minimize, ToggleMaximize
PaintOp: Settings(Arc<Settings>), Fonts(FontBase), Favicon(Picture), Hover(Target)
Answer: Popup(PopupAnswer), Prompt(PromptAnswer), Board(BoardAnswer), Texts(PartAnswer), Panes(PartAnswer), Files(PartAnswer), Layout(PartAnswer), FileOps(FileOpsAnswer), Disk(DiskAnswer), Need(NeedAnswer), Servers(ServersAnswer)
Промежуточные: Typing, Forget, Filter
Любые: Typed
Cx: now: Instant, screen: Screen, settings: Arc<Settings>, root: Option<Arc<Path>>, split: Split, geometry: Geometry, measure: Measure
Geometry: scale: f64, panel: Rect, pane: (Rect, Option<Rect>), strips: (Rect, Option<Rect>), preview: Option<Rect>, title: Rect, caret_drawn: bool
Measure: width(text: &str, scale: f32) → f32, line_height(scale: f32) → usize, cell_width(scale: f32) → f32, key(act: Act) → String, hits() → &Hits, locate(at: (f64, f64)) → Option<(Place, Cursor)>, peek_rows() → usize, markdown_text(a: MarkdownSpot, b: MarkdownSpot) → String
Только Mouse: hits, locate
Только Texts, Search: peek_rows
Только Viewers: markdown_text
Layer: Drag, KeysRecording, Modal, Permit, Menu, Completion, Question, Keys, Setup, Prompt, PromptList, Peek, Search, Signature, Overloads, Carets, Opening, Welcome, Tree, Viewer, Editor
Исключения К13: Effect
Нейтральные: infra/guard.rs, infra/log.rs, infra/process.rs, infra/work_queue.rs, infra/clipboard.rs, infra/url.rs, infra/dirs.rs, infra/util.rs, infra/answers.rs, platform, lang/language.rs, lang/syntax, lang/grammars.rs, lsp/registry, search/fuzzy.rs, config/settings.rs, keymap/defaults.rs, viewers/picture.rs, viewers/video.rs
"#;

/// Блок `types` плана (3.11), дословно; поля типов `код bebc3d6 <путь>` - в `CODE`.
const TYPES: &str = r#"
Part = Texts | Panes | History | Session | Guard | Layout | Blink | Busy | Notice | Parse | Diag | Hints | Nav | Servers | Vcs | Config | Need | Setup | Files | FileOps | Disk | Prompt | Search | Viewers | Popup | Talk | Board | Mouse | Keymap
Doc = { path: PathBuf, revision: u64, snapshot: Snapshot, language: Option<Language>, supported: bool, dirty: bool, encoding: Encoding }
Caret = { path: PathBuf, revision: u64, caret: Cursor, selection: Option<(Cursor, Cursor)>, visible: Range<usize>, other_visible: Option<Range<usize>>, cause: CaretCause, peek: bool }
CaretCause = Typed(Option<Arc<str>>) | Command | Pointer | Scroll
TextsState = { docs: Arc<[Doc]>, caret: Option<Caret> }
Placement = { carets: Vec<(Cursor, Cursor)>, top: (Cursor, f64), left: f64, folds: Vec<(usize, usize)> }
DiskEventBatch = { tabs: Vec<PathBuf>, foreign: Vec<PathBuf>, moved: Vec<PathBuf>, scope: bool }
SettingsDiff = { checks: bool, inlays: bool, languages: bool, servers: bool, theme: bool, keymap: bool, zoom: bool, code_zoom: bool }
Split = { panel: f32, project: bool, zoom: f32, blame_width: f32, share: f32 }
Screen = { width: u32, height: u32, factor: f64, maximized: bool }
InputKind = Key | Button | Wheel | Move
Place = Pane(bool) | Peek
Ticket = { id: u64, from: Part, to: Part }
Asker = { part: Part, ticket: Ticket }
By = { part: Part }
PopupAnswer = Pressed { button: usize, checks: Vec<bool> } | Chosen { item: usize, aside: bool } | Forget(usize) | Filter(u8) | Dismissed
PromptAnswer = Typed { text: String, picked: Option<Hit>, back: bool } | Typing { text: String, with: Option<String>, seq: u64 } | Dismissed
BoardAnswer = Copied | Pasted { text: Option<String>, line: bool } | Refused
PartAnswer = Part(Vec<u8>)
FileOpsAnswer = Clipped(bool)
DiskAnswer = SettingsWritten(Result<String, String>)
NeedAnswer = Present | Installed | Dropped
ServersAnswer = Refused(Why) | Deferred | Places(PlacesQuery, Result<Vec<(PathBuf, usize, usize)>, String>) | Target(PathBuf, u64, (usize, usize, usize), bool) | Info((PathBuf, u64, WordSpan), Option<Hover>) | Completed(PathBuf, u64, Option<CompletionResponse>) | Signature((PathBuf, u64, Cursor), Option<SignatureHelp>) | Inlays((PathBuf, u64, Range<usize>), Vec<InlayHint>) | Symbols(PathBuf, u64, Option<DocumentSymbolResponse>) | Fixes(FixesQuery, Vec<CodeActionOrCommand>) | Resolved(PathBuf, u64, Option<CodeAction>) | Hierarchy(Step, Value)
Why = NoServer | NotReady | NotTrigger | NoFixes | Gone
PlacesQuery = { file: PathBuf, revision: u64, places: Places, at: Cursor }
FixesQuery = { file: PathBuf, revision: u64, at: Cursor }
WordSpan = { line: usize, start: usize, end: usize }
Places = код bebc3d6 lsp/language_servers/mod.rs
Step = код bebc3d6 lang/code_nav/hierarchy.rs
Hit = { label: String, aim: RowTarget, letters: Vec<usize> }
RowTarget = File { path: PathBuf, place: Option<Cursor> } | Branch { name: String, remote: bool } | Title
Непрозрачные = Snapshot (pepe_core), Buffer (pepe_core), Change (pepe_core), Cursor (pepe_core), Encoding (pepe_core), Settings (config/settings.rs), Language (lang/language.rs), Mods (pepe_ui::keys), Act (pepe_ui::keys), Target (pepe_ui::paint), Zone (pepe_ui::paint), Hits (pepe_ui::paint), Rect (pepe_ui::paint), Picture (pepe_ui), MarkdownSpot (pepe_ui::paint), FontBase (fontdb::Database), Hover (lsp_types), CompletionResponse (lsp_types), SignatureHelp (lsp_types), InlayHint (lsp_types), DocumentSymbolResponse (lsp_types), CodeActionOrCommand (lsp_types), CodeAction (lsp_types), Value (serde_json), ResizeDirection (winit), Msg (components!), Job (app/effect.rs), Instant (std), Measure (app/measure.rs)
"#;

/// Типы `код bebc3d6 <путь>`, перенесённые из кода на `bebc3d6`, вместе с их типами до листьев:
/// перечисление - варианты через `|`, синоним - его тип.
const CODE: &[(&str, &str, &str)] = &[
    ("Places", "lsp/language_servers/mod.rs", "Definition | Implementation | References"),
    (
        "Step",
        "lang/code_nav/hierarchy.rs",
        "Outline(PathBuf) | Prepare(PathBuf, Cursor) | Supers(TypeKey) | Subs(TypeKey)",
    ),
    ("TypeKey", "lang/code_nav/hierarchy.rs", "(PathBuf, Cursor)"),
];

/// Компонент -> его модуль (путь от `crates/pepe/src`); файл модуля - самый длинный совпавший путь.
const MODULES: &[(&str, &str)] = &[
    ("Texts", "editor/texts"),
    ("Panes", "editor/panes"),
    ("History", "history"),
    // Временно до Т14б (C20, переезд в `session/`): код `Session` - весь `project/`.
    ("Session", "project"),
    ("Guard", "guard"),
    ("Layout", "layout"),
    ("Blink", "editor/blink"),
    ("Busy", "chrome/busy"),
    ("Notice", "chrome/notice"),
    ("Parse", "lang/parse"),
    ("Diag", "lang/diag"),
    ("Hints", "lang/hints"),
    ("Nav", "lang/nav"),
    ("Servers", "lsp"),
    ("Vcs", "vcs"),
    ("Config", "config"),
    ("Need", "chrome/need"),
    ("Setup", "chrome/setup"),
    ("Files", "files"),
    ("FileOps", "files/file_ops"),
    ("Disk", "files/disk"),
    ("Prompt", "search/prompt"),
    ("Search", "search"),
    ("Viewers", "viewers"),
    ("Popup", "chrome/popup"),
    ("Talk", "chat"),
    ("Board", "editor/board"),
    ("Mouse", "editor/pointer"),
    ("Keymap", "keymap"),
    // Временно до Т24б (деление остатка `Chrome` на `Popup`/`Setup`): остаток `chrome/`.
    ("Chrome", "chrome"),
];

/// Имена до деления в нынешних трассах сценариев -> имя в трассе протокола (3.12): строка уходит
/// с делением (Т24а, Т24б).
const SYNONYMS: &[(&str, &str)] = &[
    ("Chrome", "Popup"),
    ("Chrome", "Setup"),
    ("Chrome", "Need"),
];

/// Переведённые владельцы (цепочки слиты): их открытые методы с `&mut self` вне своего модуля -
/// храповик по файлу (К6), растёт по задачам.
const TRANSLATED: &[&str] = &[
    "Texts", "Panes", "History", "Guard", "Layout", "Config", "Files", "Keymap", "Popup", "Search",
    "Disk", "Talk", "Need", "Hints", "Vcs", "FileOps", "Notice", "Busy", "Diag", "Nav",
];

/// Тип заморозки -> файл его объявления (от `crates/pepe/src`). `Part` и `Answer` генерирует
/// `components!` в `app/parts.rs`.
const PLACES: &[(&str, &str)] = &[
    ("Fact", "app/effect.rs"),
    ("Effect", "app/effect.rs"),
    ("Audience", "app/effect.rs"),
    ("Keep", "app/effect.rs"),
    ("WindowOp", "app/effect.rs"),
    ("PaintOp", "app/effect.rs"),
    ("InputKind", "app/effect.rs"),
    ("Cx", "app/component.rs"),
    ("Screen", "app/component.rs"),
    ("Layer", "app/effect.rs"),
    ("Geometry", "frame/derive.rs"),
    ("Measure", "app/measure.rs"),
    ("Place", "app/measure.rs"),
    ("Ticket", "app/ask.rs"),
    ("Asker", "app/ask.rs"),
    ("By", "app/ask.rs"),
    ("PartAnswer", "app/ask.rs"),
    ("Part", "app/parts.rs"),
    ("Answer", "app/parts.rs"),
    ("Doc", "editor/texts/msg.rs"),
    ("Caret", "editor/texts/msg.rs"),
    ("CaretCause", "editor/texts/msg.rs"),
    ("TextsState", "editor/texts/msg.rs"),
    ("Placement", "editor/texts/msg.rs"),
    ("DiskEventBatch", "files/disk/msg.rs"),
    ("DiskAnswer", "files/disk/msg.rs"),
    ("SettingsDiff", "config/msg.rs"),
    ("Split", "layout/msg.rs"),
    ("PopupAnswer", "chrome/popup/msg.rs"),
    ("PromptAnswer", "search/prompt/msg.rs"),
    ("Hit", "search/prompt/msg.rs"),
    ("RowTarget", "search/prompt/msg.rs"),
    ("BoardAnswer", "editor/board/msg.rs"),
    ("FileOpsAnswer", "files/file_ops/msg.rs"),
    ("NeedAnswer", "chrome/need/msg.rs"),
    ("ServersAnswer", "lsp/msg.rs"),
    ("Why", "lsp/msg.rs"),
    ("PlacesQuery", "lsp/msg.rs"),
    ("FixesQuery", "lsp/msg.rs"),
    ("WordSpan", "lsp/msg.rs"),
    ("Places", "lsp/language_servers/mod.rs"),
    ("Step", "lang/nav/code_nav/hierarchy.rs"),
    ("TypeKey", "lang/nav/code_nav/hierarchy.rs"),
];

/// Цепочки К11: сценарий `crates/pepe/src/scenarios/c<N>.rs`, протокол `docs/protocols/C<N>.md`.
const CHAINS: &[&str] = &[
    "C1",
    "C2",
    "C3",
    "C4",
    "C5",
    "C6",
    "C7",
    "C8",
    "C9",
    "C10",
    "C11",
    "C12",
    "C13",
    "C14",
    "C15",
    "C16",
    "C17",
    "C18",
    "C19",
    "C20",
    "C21",
    "C22",
    "C23",
    "C24",
    "C25",
    "C26",
    "C27",
    "C28",
    "C29",
    "C30",
    "C31",
    "C32",
    "C33",
    "C34",
    "C35",
    "C36",
    "C37",
    "C38",
];

/// Порядок задач (plan.md 6.3) и слитые: метка моста `// мост: Т<N>` - задача не из `DONE` и не
/// раньше первой не слитой. Задача вписывает себя в `DONE` строкой задания: её мосты - ошибка.
const ORDER: &[&str] = &[
    "Т0", "Р1", "Т1а", "Т1д", "Т1е", "Т1б", "Т1г", "Т1ж", "Т1в", "Т15а", "Т17а", "Т2а", "Т2б", "Т3а",
    "Т3б", "Т4а", "Т4б", "Т5", "Т11а", "Т11б", "Т11в", "Т16а", "Т16б", "Т16в", "Т24а", "Т6а", "Т6б",
    "Т7а", "Т7б", "Т13", "Т8", "Т9а", "Т9б", "Т9в", "Т10", "Т12а", "Т12в", "Т12б", "Т18а", "Т18б",
    "Т24б", "Т15б", "Т15в", "Т14а", "Т14б", "Т14в", "Т17б", "Т17в", "Т25а", "Т20а", "Т20б", "Т19а",
    "Т19в", "Т19б", "Т21а", "Т21г", "Т21б", "Т21в", "Т22а", "Т22б", "Т22в", "Т25б", "Т23",
];
const DONE: &[&str] = &[
    "Т0", "Р1", "Т1а", "Т1д", "Т1е", "Т1б", "Т1г", "Т1ж", "Т1в", "Т15а", "Т17а", "Т2а", "Т2б", "Т3а",
    "Т3б", "Т20а", "Т19а", "Т19в", "Т16а", "Т11а", "Т19б", "Т16б", "Т24а", "Т4а", "Т12б", "Т7б", "Т9а", "Т4б", "Т17б",
    "Т13", "Т6а", "Т9в", "Т18а", "Т11б", "Т10", "Т8",
];

/// Компоненты с приватным полем в `Parts` (К15), растёт по задачам.
const PRIVATE: &[&str] = &["Keymap", "Talk", "Notice"];

/// Поля `App` в итоге (К3).
const APP_FIELDS: &[&str] = &["parts", "painter", "window", "fuse"];

/// Пределы раздела 4.
const LIMITS: &[(&str, usize)] = &[
    ("К1", 1500),
    ("К2", 30),
    ("К5", 6),
    ("К7", 3000),
    ("К8", 80),
    ("К9", 46800),
    ("К16", 40),
];

/// Файлы и каталоги, где `Cell`/`RefCell`/`Mutex`/`OnceCell`/`OnceLock` (К7), сокращается.
const CELLS: &[&str] = &[
    "chat/mod.rs",
    "infra/answers.rs",
    "infra/guard.rs",
    "infra/log.rs",
    "infra/process.rs",
    "lang/grammars.rs",
    "lang/syntax/mod.rs",
    "lsp/registry/install.rs",
    "lsp/registry/mod.rs",
    "platform/linux/watch.rs",
    "viewers/pdf.rs",
];

/// `static` с внутренней изменяемостью (ячейки, замки, `Atomic*`, `LazyLock`, `thread_local!`) -
/// `файл::ИМЯ` от `crates/pepe/src` (К7), сокращается: общий кэш или счётчик вне компонента -
/// скрытый канал, новый в файле списка `CELLS` тоже ошибка.
const STATICS: &[&str] = &[
    "chat/mod.rs::HOME",
    "files/disk/save.rs::SERIAL",
    "infra/guard.rs::REPORT",
    "infra/log.rs::WRITER",
    "lang/grammars.rs::LOADED",
    "lang/syntax/mod.rs::GRAMMARS",
    "lang/syntax/mod.rs::HIGHLIGHTING",
    "lsp/mod.rs::REQUESTS",
    "lsp/mod.rs::SERVERS",
    "lsp/registry/install.rs::INSTALLING",
    "lsp/registry/mod.rs::NAMES",
    "viewers/picture.rs::FONTS",
];

/// Функции длиннее предела К8 (`файл::имя` от `crates/pepe/src`), сокращается.
const LONG: &[&str] = &[
    "app/frame/draw/bars.rs::tabs",
    "app/frame/draw/mod.rs::compose",
    "app/frame/draw/pane.rs::editor",
    "app/frame/draw/scene.rs::scene",
    "app/mod.rs::on_window_event",
    "chat/mod.rs::read",
    "chrome/menu/mod.rs::view",
    "infra/process.rs::launch",
    "lang/diag/checks.rs::inspect",
    "lang/hints/completion/words.rs::phrases",
    "lang/hints/docblock.rs::markdown",
    "lang/syntax/mod.rs::colors",
    "lsp/language_servers/questions.rs::send",
    "lsp/language_servers/replies.rs::answer",
    "lsp/mod.rs::start",
    "lsp/registry/install.rs::install",
    "platform/environment.rs::check_environment",
    "search/finders.rs::paint_finders",
    "vcs/branch_review.rs::prepare",
    "vcs/connections.rs::connectors",
];

/// Храповики-числа (К18): равенство; К1, К2, К5, К6, К16 - только вниз, К7, К10, К11, К12,
/// К15, К17 - только вверх.
const COUNTS: &[(&str, usize)] = &[
    ("К1", 8344),
    ("К2", 262),
    ("К5", 3),
    ("К18 route", 4858),
    ("К17", 0),
    ("К4 pub", 26),
    ("К6", 1538),
    ("К7", 28),
    ("К15", 3),
    ("К12", 37),
    ("К16", 29),
    ("К16 keyed", 21),
    ("К10", 24),
    ("К11", 25),
];

/// Храповики нарушений (К18): критерий, ключ (файл, модуль, поле), число - только вниз.
const RATCHET: &[(&str, &str, usize)] = &[
    ("К1", "app/frame", 1),
    ("К1", "app/route", 1),
    ("К10", "Board", 1),
    ("К10", "Mouse", 1),
    ("К10", "Servers", 1),
    ("К10", "Session", 1),
    ("К11", "crates/pepe/src/scenarios/c10.rs::TRACE", 1),
    ("К11", "crates/pepe/src/scenarios/c11.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c11.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c11.rs::TRACE_3", 1),
    ("К11", "crates/pepe/src/scenarios/c11.rs::TRACE_4", 1),
    ("К11", "crates/pepe/src/scenarios/c13.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c13.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c14.rs::TRACE", 1),
    ("К11", "crates/pepe/src/scenarios/c18.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c21.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c21.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c21.rs::TRACE_4", 1),
    ("К11", "crates/pepe/src/scenarios/c23.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c23.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c24.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c24.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c28.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c28.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c29.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c29.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c3.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c30.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c31.rs::TRACE", 1),
    ("К11", "crates/pepe/src/scenarios/c32.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c32.rs::TRACE_2", 1),
    ("К11", "crates/pepe/src/scenarios/c5.rs::TRACE_1", 1),
    ("К11", "crates/pepe/src/scenarios/c5.rs::TRACE_2", 1),
    ("К12", "crates/pepe/src/app/effect.rs", 8),
    ("К12", "crates/pepe/src/app/measure.rs", 2),
    ("К12", "crates/pepe/src/app/parts.rs", 1),
    ("К12", "crates/pepe/src/chrome/state.rs", 1),
    ("К12", "crates/pepe/src/editor/board.rs", 1),
    ("К12", "crates/pepe/src/editor/panes/mod.rs", 1),
    ("К12", "crates/pepe/src/editor/texts/open.rs", 1),
    ("К12", "crates/pepe/src/files/state.rs", 1),
    ("К12", "crates/pepe/src/layout/mod.rs", 1),
    ("К13", "crates/pepe/src/project/rescue.rs", 2),
    ("К13", "crates/pepe/src/project/welcome.rs", 1),
    ("К14", "App::command crates/pepe/src/app/component.rs", 1),
    ("К14", "App::command_cx crates/pepe/src/app/component.rs", 1),
    ("К14", "App::command_cx crates/pepe/src/app/frame/mod.rs", 2),
    ("К14", "App::send crates/pepe/src/app/mod.rs", 7),
    ("К14", "App::send crates/pepe/src/app/requests.rs", 2),
    ("К14", "App::send crates/pepe/src/app/route/disk.rs", 4),
    ("К14", "App::send crates/pepe/src/app/route/edit.rs", 4),
    ("К14", "App::send crates/pepe/src/app/route/file_moves.rs", 3),
    ("К14", "App::send crates/pepe/src/app/route/file_ops.rs", 2),
    ("К14", "App::send crates/pepe/src/app/route/grep.rs", 9),
    ("К14", "App::send crates/pepe/src/app/route/hints.rs", 3),
    ("К14", "App::send crates/pepe/src/app/route/keys.rs", 10),
    ("К14", "App::send crates/pepe/src/app/route/keys_tab.rs", 4),
    ("К14", "App::send crates/pepe/src/app/route/menu.rs", 1),
    ("К14", "App::send crates/pepe/src/app/route/mod.rs", 2),
    ("К14", "App::send crates/pepe/src/app/route/preview.rs", 2),
    ("К14", "App::send crates/pepe/src/app/route/pointer.rs", 28),
    ("К14", "App::send crates/pepe/src/app/route/project.rs", 5),
    ("К14", "App::send crates/pepe/src/app/route/prompt.rs", 7),
    ("К14", "App::send crates/pepe/src/app/route/prompt_lists.rs", 4),
    ("К14", "App::send crates/pepe/src/app/route/servers.rs", 9),
    ("К14", "App::send crates/pepe/src/app/route/setup.rs", 12),
    ("К14", "App::send crates/pepe/src/app/route/status.rs", 5),
    ("К14", "App::send crates/pepe/src/app/route/tabs.rs", 3),
    ("К14", "App::send crates/pepe/src/app/route/text.rs", 2),
    ("К14", "App::send crates/pepe/src/app/route/text_click.rs", 11),
    ("К14", "App::send crates/pepe/src/app/route/tree.rs", 7),
    ("К14", "App::within crates/pepe/src/app/route/disk.rs", 5),
    ("К14", "App::within crates/pepe/src/app/route/file_ops.rs", 3),
    ("К14", "App::within crates/pepe/src/app/route/grep.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/keys_tab.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/menu.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/mod.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/project.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/prompt.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/servers.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/text.rs", 1),
    ("К14", "App::within crates/pepe/src/app/route/tree.rs", 1),
    ("К14", "Fx::legacy_background crates/pepe/src/project/rescue.rs", 1),
    ("К14", "Fx::legacy_background crates/pepe/src/project/welcome.rs", 2),
    ("К14", "Fx::spawn crates/pepe/src/app/effect.rs", 1),
    ("К14", "Fx::spawn crates/pepe/src/lsp/language_servers/mod.rs", 1),
    ("К14", "Fx::spawn crates/pepe/src/project/rescue.rs", 2),
    ("К14", "command! crates/pepe/src/app/route/keys_tab.rs", 2),
    ("К14", "command! crates/pepe/src/app/route/prompt.rs", 1),
    ("К14", "command! crates/pepe/src/app/route/servers.rs", 3),
    ("К14", "command! crates/pepe/src/app/route/text.rs", 1),
    ("К14", "command! crates/pepe/src/app/route/tree.rs", 1),
    ("К14", "crates/pepe/src/project/session.rs", 1),
    ("К15", "app.blink", 1),
    ("К15", "app.board", 12),
    ("К15", "app.busy", 4),
    ("К15", "app.chrome", 55),
    ("К15", "app.config", 22),
    ("К15", "app.disk", 3),
    ("К15", "app.file_ops", 7),
    ("К15", "app.files", 71),
    ("К15", "app.guard", 1),
    ("К15", "app.hints", 4),
    ("К15", "app.history", 5),
    ("К15", "app.layout", 5),
    ("К15", "app.lsp", 33),
    ("К15", "app.mouse", 36),
    ("К15", "app.need", 2),
    ("К15", "app.nav", 21),
    ("К15", "app.panes", 141),
    ("К15", "app.parse", 8),
    ("К15", "app.popup", 28),
    ("К15", "app.prompt", 46),
    ("К15", "app.proxy", 2),
    ("К15", "app.review", 5),
    ("К15", "app.search", 39),
    ("К15", "app.session", 22),
    ("К15", "app.texts", 50),
    ("К15", "app.viewers", 14),
    ("К16", "crates/pepe/src/scenarios/c1.rs", 5),
    ("К16", "crates/pepe/src/scenarios/c15.rs", 2),
    ("К16", "crates/pepe/src/scenarios/c16.rs", 4),
    ("К16", "crates/pepe/src/scenarios/c18.rs", 8),
    ("К16", "crates/pepe/src/scenarios/c2.rs", 6),
    ("К16", "crates/pepe/src/scenarios/c21.rs", 8),
    ("К16", "crates/pepe/src/scenarios/c23.rs", 12),
    ("К16", "crates/pepe/src/scenarios/c24.rs", 2),
    ("К16", "crates/pepe/src/scenarios/c26.rs", 1),
    ("К16", "crates/pepe/src/scenarios/c28.rs", 1),
    ("К16", "crates/pepe/src/scenarios/c29.rs", 8),
    ("К16", "crates/pepe/src/scenarios/c3.rs", 4),
    ("К16", "crates/pepe/src/scenarios/c30.rs", 6),
    ("К16", "crates/pepe/src/scenarios/c31.rs", 9),
    ("К16", "crates/pepe/src/scenarios/c34.rs", 3),
    ("К16", "crates/pepe/src/scenarios/c5.rs", 1),
    ("К16", "crates/pepe/src/scenarios/c7.rs", 3),
    ("К16", "crates/pepe/src/scenarios/c8.rs", 2),
    ("К3", "App.proxy", 1),
    ("К3", "App.surface", 1),
    ("К3", "App.window", 1),
    ("К4", "crates/pepe/src/chrome/menu/actions.rs", 3),
    ("К4", "crates/pepe/src/chrome/need/mod.rs", 2),
    ("К4", "crates/pepe/src/chrome/settings_dialog/mod.rs", 1),
    ("К4", "crates/pepe/src/editor/keys/mod.rs", 1),
    ("К4", "crates/pepe/src/files/file_undo.rs", 1),
    ("К4", "crates/pepe/src/lang/hints/completion/mod.rs", 1),
    ("К4", "crates/pepe/src/lang/nav/code_nav/hierarchy.rs", 1),
    ("К4", "crates/pepe/src/lang/parse/text_analysis.rs", 1),
    ("К4", "crates/pepe/src/lsp/cached.rs", 1),
    ("К4", "crates/pepe/src/lsp/language_servers/mod.rs", 1),
    ("К4", "crates/pepe/src/project/mod.rs", 4),
    ("К4", "crates/pepe/src/project/places.rs", 1),
    ("К4", "crates/pepe/src/project/session.rs", 1),
    ("К4", "crates/pepe/src/project/welcome.rs", 1),
    ("К4", "crates/pepe/src/search/project_search/mod.rs", 2),
    ("К4", "crates/pepe/src/search/prompt/files.rs", 1),
    ("К4", "crates/pepe/src/vcs/mod.rs", 1),
    ("К4", "crates/pepe/src/viewers/preview_selection.rs", 3),
    ("К6", "Busy::finish crates/pepe/src/app/mod.rs", 1),
    ("К6", "Busy::spin_drawn crates/pepe/src/app/frame/mod.rs", 1),
    ("К6", "Disk::disk_changed crates/pepe/src/app/route/disk.rs", 2),
    ("К6", "Disk::forget crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Disk::move_stamp crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Disk::own_writes crates/pepe/src/app/route/disk.rs", 1),
    ("К6", "Disk::set_stamp crates/pepe/src/app/route/disk.rs", 2),
    ("К6", "FileOps::clip crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "FileOps::take_clip crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::animate_scroll crates/pepe/src/app/frame/mod.rs", 1),
    ("К6", "Files::cancel_drag crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::drag_scroll crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::drop_rows crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::extend crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::fold crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::forget_found crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::list_all crates/pepe/src/app/route/disk.rs", 1),
    ("К6", "Files::list_all crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Files::mark_all crates/pepe/src/app/route/keys.rs", 1),
    ("К6", "Files::moved crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Files::press_row crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::pull crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::reveal crates/pepe/src/app/route/tree.rs", 2),
    ("К6", "Files::scroll_rows crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::seek crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::seek_reached crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::select crates/pepe/src/app/route/file_moves.rs", 1),
    ("К6", "Files::start_watching crates/pepe/src/app/mod.rs", 1),
    ("К6", "Files::stop_scroll crates/pepe/src/app/route/tree.rs", 3),
    ("К6", "Files::toggle_mark crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::tree_key crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::unfold crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Files::unfold crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::unfold_later crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Files::unwatch crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Files::wheel crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Guard::acted crates/pepe/src/app/route/edit.rs", 1),
    ("К6", "Hints::forget_file crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Hints::near_words crates/pepe/src/app/route/text.rs", 1),
    ("К6", "Hints::phrases crates/pepe/src/app/route/text.rs", 1),
    ("К6", "History::clear crates/pepe/src/app/route/project.rs", 1),
    ("К6", "History::moved crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Nav::disk_changed crates/pepe/src/app/route/disk.rs", 1),
    ("К6", "Nav::forget_file crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Panes::reset_panes crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Panes::resume crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Panes::retarget crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Panes::set_browsing crates/pepe/src/app/route/tree.rs", 1),
    ("К6", "Popup::ask crates/pepe/src/app/route/keys_tab.rs", 1),
    ("К6", "Popup::choose crates/pepe/src/app/route/text.rs", 1),
    ("К6", "Popup::close crates/pepe/src/app/route/menu.rs", 1),
    ("К6", "Popup::close crates/pepe/src/app/route/text.rs", 1),
    ("К6", "Popup::dialog_drawn crates/pepe/src/app/frame/draw/over.rs", 1),
    ("К6", "Popup::dialog_drawn crates/pepe/src/app/frame/draw/scene.rs", 1),
    ("К6", "Popup::open crates/pepe/src/app/route/text.rs", 1),
    ("К6", "Search::end_peek crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Search::forget_project crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Search::loaded crates/pepe/src/editor/texts/open.rs", 1),
    ("К6", "Search::mark_stale crates/pepe/src/app/route/disk.rs", 2),
    ("К6", "Search::next_rank crates/pepe/src/app/route/prompt_lists.rs", 1),
    ("К6", "Search::peek_at crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Search::peek_dragging crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Search::peek_load crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Search::peek_press crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Search::peek_release crates/pepe/src/app/route/pointer.rs", 1),
    ("К6", "Search::set_files crates/pepe/src/app/route/prompt_lists.rs", 1),
    ("К6", "Search::take_peek_at crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Texts::apply crates/pepe/src/app/route/edit.rs", 1),
    ("К6", "Texts::apply crates/pepe/src/app/route/pointer.rs", 2),
    ("К6", "Texts::bar_touched crates/pepe/src/app/route/pointer.rs", 1),
    ("К6", "Texts::dirty_snapshots crates/pepe/src/app/component.rs", 1),
    ("К6", "Texts::glide crates/pepe/src/app/frame/mod.rs", 1),
    ("К6", "Texts::resume_encodings crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Texts::resume_wraps crates/pepe/src/app/route/project.rs", 1),
    ("К6", "Texts::retarget crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Texts::rolled crates/pepe/src/app/frame/mod.rs", 1),
    ("К6", "Texts::run crates/pepe/src/app/route/grep.rs", 1),
    ("К6", "Texts::set_scroll_target crates/pepe/src/app/route/text_click.rs", 1),
    ("К6", "Texts::set_wrap crates/pepe/src/app/route/edit.rs", 1),
    ("К6", "Texts::stop_glide crates/pepe/src/app/route/pointer.rs", 1),
    ("К6", "Texts::stop_glide_across crates/pepe/src/app/route/text_click.rs", 1),
    ("К6", "Texts::tell_caret crates/pepe/src/app/frame/mod.rs", 1),
    ("К6", "Texts::wheel_lines crates/pepe/src/app/route/text_click.rs", 1),
    ("К6", "Texts::wheel_text crates/pepe/src/app/route/text_click.rs", 1),
    ("К6", "Vcs::forget_lines crates/pepe/src/app/route/file_ops.rs", 1),
    ("К6", "Vcs::start crates/pepe/src/app/mod.rs", 1),
    ("К6", "crates/pepe/src/chat/mod.rs", 11),
    ("К6", "crates/pepe/src/chrome/busy.rs", 11),
    ("К6", "crates/pepe/src/chrome/commands.rs", 4),
    ("К6", "crates/pepe/src/chrome/keys_commands.rs", 15),
    ("К6", "crates/pepe/src/chrome/menu/actions.rs", 6),
    ("К6", "crates/pepe/src/chrome/menu/keys.rs", 6),
    ("К6", "crates/pepe/src/chrome/menu/mod.rs", 29),
    ("К6", "crates/pepe/src/chrome/menu/places.rs", 2),
    ("К6", "crates/pepe/src/chrome/mod.rs", 12),
    ("К6", "crates/pepe/src/chrome/modal/drag.rs", 1),
    ("К6", "crates/pepe/src/chrome/modal/mod.rs", 33),
    ("К6", "crates/pepe/src/chrome/popup/mod.rs", 8),
    ("К6", "crates/pepe/src/chrome/setting_change.rs", 2),
    ("К6", "crates/pepe/src/chrome/settings_dialog/environment.rs", 1),
    ("К6", "crates/pepe/src/chrome/settings_dialog/keys.rs", 58),
    ("К6", "crates/pepe/src/chrome/settings_dialog/keys_view.rs", 2),
    ("К6", "crates/pepe/src/chrome/settings_dialog/mod.rs", 25),
    ("К6", "crates/pepe/src/chrome/settings_dialog/rows.rs", 3),
    ("К6", "crates/pepe/src/chrome/settings_dialog/sections.rs", 6),
    ("К6", "crates/pepe/src/chrome/setup_commands.rs", 7),
    ("К6", "crates/pepe/src/chrome/state.rs", 14),
    ("К6", "crates/pepe/src/chrome/status.rs", 20),
    ("К6", "crates/pepe/src/chrome/toggle_buttons.rs", 4),
    ("К6", "crates/pepe/src/editor/blink.rs", 6),
    ("К6", "crates/pepe/src/editor/board.rs", 10),
    ("К6", "crates/pepe/src/editor/panes/glide.rs", 4),
    ("К6", "crates/pepe/src/editor/panes/menu.rs", 2),
    ("К6", "crates/pepe/src/editor/panes/mod.rs", 40),
    ("К6", "crates/pepe/src/editor/panes/sides.rs", 16),
    ("К6", "crates/pepe/src/editor/panes/tab_drag.rs", 14),
    ("К6", "crates/pepe/src/editor/pointer/commands.rs", 25),
    ("К6", "crates/pepe/src/editor/pointer/drag.rs", 2),
    ("К6", "crates/pepe/src/editor/pointer/mod.rs", 9),
    ("К6", "crates/pepe/src/editor/pointer/state.rs", 52),
    ("К6", "crates/pepe/src/editor/pointer/text_click.rs", 2),
    ("К6", "crates/pepe/src/editor/pointer/wheel.rs", 3),
    ("К6", "crates/pepe/src/editor/texts/edit.rs", 5),
    ("К6", "crates/pepe/src/editor/texts/mod.rs", 20),
    ("К6", "crates/pepe/src/editor/texts/scroll.rs", 13),
    ("К6", "crates/pepe/src/editor/texts/wrap.rs", 4),
    ("К6", "crates/pepe/src/files/commands.rs", 23),
    ("К6", "crates/pepe/src/files/disk/changes.rs", 23),
    ("К6", "crates/pepe/src/files/disk/mod.rs", 11),
    ("К6", "crates/pepe/src/files/disk/save.rs", 11),
    ("К6", "crates/pepe/src/files/file_moves.rs", 24),
    ("К6", "crates/pepe/src/files/file_ops/mod.rs", 11),
    ("К6", "crates/pepe/src/files/file_ops/naming.rs", 4),
    ("К6", "crates/pepe/src/files/file_undo.rs", 12),
    ("К6", "crates/pepe/src/files/files_panel.rs", 2),
    ("К6", "crates/pepe/src/files/mod.rs", 9),
    ("К6", "crates/pepe/src/files/panel_view.rs", 1),
    ("К6", "crates/pepe/src/files/state.rs", 19),
    ("К6", "crates/pepe/src/files/tree_keys.rs", 2),
    ("К6", "crates/pepe/src/guard/mod.rs", 3),
    ("К6", "crates/pepe/src/history/mod.rs", 2),
    ("К6", "crates/pepe/src/keymap/mod.rs", 2),
    ("К6", "crates/pepe/src/keymap/pressed.rs", 13),
    ("К6", "crates/pepe/src/lang/diag/checks.rs", 15),
    ("К6", "crates/pepe/src/lang/diag/fixes.rs", 4),
    ("К6", "crates/pepe/src/lang/diag/mod.rs", 5),
    ("К6", "crates/pepe/src/lang/diag/problems.rs", 22),
    ("К6", "crates/pepe/src/lang/hints/completion/insert.rs", 7),
    ("К6", "crates/pepe/src/lang/hints/completion/mod.rs", 36),
    ("К6", "crates/pepe/src/lang/hints/completion/server.rs", 2),
    ("К6", "crates/pepe/src/lang/hints/completion/words.rs", 12),
    ("К6", "crates/pepe/src/lang/hints/crumbs.rs", 11),
    ("К6", "crates/pepe/src/lang/hints/docblock.rs", 7),
    ("К6", "crates/pepe/src/lang/hints/docs.rs", 7),
    ("К6", "crates/pepe/src/lang/hints/hover.rs", 12),
    ("К6", "crates/pepe/src/lang/hints/inlays.rs", 4),
    ("К6", "crates/pepe/src/lang/hints/known.rs", 11),
    ("К6", "crates/pepe/src/lang/hints/mod.rs", 11),
    ("К6", "crates/pepe/src/lang/hints/signature.rs", 20),
    ("К6", "crates/pepe/src/lang/nav/code_nav/hierarchy.rs", 19),
    ("К6", "crates/pepe/src/lang/nav/code_nav/links.rs", 1),
    ("К6", "crates/pepe/src/lang/nav/code_nav/marks.rs", 11),
    ("К6", "crates/pepe/src/lang/nav/code_nav/mod.rs", 29),
    ("К6", "crates/pepe/src/lang/nav/define.rs", 2),
    ("К6", "crates/pepe/src/lang/nav/mod.rs", 5),
    ("К6", "crates/pepe/src/lang/nav/places.rs", 4),
    ("К6", "crates/pepe/src/lang/parse/facts.rs", 7),
    ("К6", "crates/pepe/src/lang/parse/mod.rs", 5),
    ("К6", "crates/pepe/src/lang/parse/semantic_tokens.rs", 3),
    ("К6", "crates/pepe/src/lang/parse/text_analysis.rs", 15),
    ("К6", "crates/pepe/src/lsp/cached.rs", 8),
    ("К6", "crates/pepe/src/lsp/initialize.rs", 1),
    ("К6", "crates/pepe/src/lsp/language_servers/answers.rs", 3),
    ("К6", "crates/pepe/src/lsp/language_servers/asks.rs", 5),
    ("К6", "crates/pepe/src/lsp/language_servers/lifecycle.rs", 16),
    ("К6", "crates/pepe/src/lsp/language_servers/mod.rs", 43),
    ("К6", "crates/pepe/src/lsp/language_servers/places.rs", 5),
    ("К6", "crates/pepe/src/lsp/language_servers/questions.rs", 3),
    ("К6", "crates/pepe/src/lsp/language_servers/replies.rs", 3),
    ("К6", "crates/pepe/src/lsp/language_servers/sync.rs", 3),
    ("К6", "crates/pepe/src/lsp/mod.rs", 21),
    ("К6", "crates/pepe/src/project/menu.rs", 5),
    ("К6", "crates/pepe/src/project/mod.rs", 13),
    ("К6", "crates/pepe/src/project/places.rs", 10),
    ("К6", "crates/pepe/src/project/rescue.rs", 4),
    ("К6", "crates/pepe/src/project/rescue_files.rs", 7),
    ("К6", "crates/pepe/src/project/session.rs", 39),
    ("К6", "crates/pepe/src/project/session_text.rs", 3),
    ("К6", "crates/pepe/src/project/welcome.rs", 5),
    ("К6", "crates/pepe/src/search/finder.rs", 6),
    ("К6", "crates/pepe/src/search/finders.rs", 2),
    ("К6", "crates/pepe/src/search/mod.rs", 4),
    ("К6", "crates/pepe/src/search/project_search/flow.rs", 19),
    ("К6", "crates/pepe/src/search/project_search/mod.rs", 31),
    ("К6", "crates/pepe/src/search/project_search/peek.rs", 6),
    ("К6", "crates/pepe/src/search/project_search/replace.rs", 3),
    ("К6", "crates/pepe/src/search/project_search/scan.rs", 8),
    ("К6", "crates/pepe/src/search/prompt/files.rs", 6),
    ("К6", "crates/pepe/src/search/prompt/keys.rs", 15),
    ("К6", "crates/pepe/src/search/prompt/mod.rs", 49),
    ("К6", "crates/pepe/src/search/state.rs", 17),
    ("К6", "crates/pepe/src/vcs/branch_review.rs", 4),
    ("К6", "crates/pepe/src/vcs/connections.rs", 1),
    ("К6", "crates/pepe/src/vcs/git.rs", 18),
    ("К6", "crates/pepe/src/vcs/lines.rs", 6),
    ("К6", "crates/pepe/src/vcs/mod.rs", 4),
    ("К6", "crates/pepe/src/vcs/status.rs", 3),
    ("К6", "crates/pepe/src/viewers/archive.rs", 7),
    ("К6", "crates/pepe/src/viewers/archive_viewer.rs", 13),
    ("К6", "crates/pepe/src/viewers/mod.rs", 35),
    ("К6", "crates/pepe/src/viewers/pdf.rs", 11),
    ("К6", "crates/pepe/src/viewers/pdf_viewer.rs", 41),
    ("К6", "crates/pepe/src/viewers/picture_viewer.rs", 8),
    ("К6", "crates/pepe/src/viewers/preview.rs", 21),
    ("К6", "crates/pepe/src/viewers/preview_images.rs", 2),
    ("К6", "crates/pepe/src/viewers/preview_selection.rs", 9),
    ("К6", "crates/pepe/src/viewers/state.rs", 18),
    ("К6", "crates/pepe/src/viewers/state/commands.rs", 5),
    ("К6", "editor/blink/msg.rs", 1),
    ("К6", "editor/board/msg.rs", 1),
    ("К6", "project/msg.rs", 1),
    ("К7", "chrome", 1),
    ("К7", "crates/pepe/src/chrome/state.rs", 1),
    ("К7", "crates/pepe/src/config/settings.rs", 1),
    ("К7", "crates/pepe/src/editor/commands.rs", 1),
    ("К7", "crates/pepe/src/editor/input_field.rs", 1),
    ("К7", "crates/pepe/src/editor/jump.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/carets.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/clipboard.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/mod.rs", 1),
    ("К7", "crates/pepe/src/editor/mod.rs", 1),
    ("К7", "crates/pepe/src/editor/scroll.rs", 1),
    ("К7", "crates/pepe/src/editor/tabs.rs", 1),
    ("К7", "crates/pepe/src/infra/clipboard.rs", 1),
    ("К7", "crates/pepe/src/infra/guard.rs", 2),
    ("К7", "crates/pepe/src/infra/log.rs", 1),
    ("К7", "crates/pepe/src/infra/proxy.rs", 1),
    ("К7", "crates/pepe/src/infra/work_queue.rs", 1),
    ("К7", "crates/pepe/src/lang/syntax/mod.rs", 1),
    ("К7", "crates/pepe/src/lsp/registry/install.rs", 1),
    ("К7", "crates/pepe/src/lsp/registry/mod.rs", 1),
    ("К7", "crates/pepe/src/platform/linux/watch.rs", 1),
    ("К7", "crates/pepe/src/platform/other.rs", 1),
];
