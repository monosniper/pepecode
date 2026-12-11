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
Нейтральные: infra/guard.rs, infra/log.rs, infra/process.rs, infra/work_queue.rs, infra/clipboard.rs, infra/url.rs, infra/dirs.rs, infra/util.rs, infra/answers.rs, platform, lang/language.rs, lang/syntax, lang/grammars.rs, lsp/registry, search/fuzzy.rs, config/settings.rs, keymap/defaults.rs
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
Ticket = { id: u64, to: Part }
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
Непрозрачные = Snapshot (pepe_core), Change (pepe_core), Cursor (pepe_core), Encoding (pepe_core), Settings (config/settings.rs), Language (lang/language.rs), Mods (pepe_ui::keys), Act (pepe_ui::keys), Target (pepe_ui::paint), Zone (pepe_ui::paint), Hits (pepe_ui::paint), Rect (pepe_ui::paint), Picture (pepe_ui), MarkdownSpot (pepe_ui::paint), FontBase (fontdb::Database), Hover (lsp_types), CompletionResponse (lsp_types), SignatureHelp (lsp_types), InlayHint (lsp_types), DocumentSymbolResponse (lsp_types), CodeActionOrCommand (lsp_types), CodeAction (lsp_types), Value (serde_json), ResizeDirection (winit), Msg (components!), Job (app/effect.rs), Instant (std), Measure (app/measure.rs)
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
    ("Session", "session"),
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
    ("Layer", "app/component.rs"),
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
    ("Step", "lang/code_nav/hierarchy.rs"),
    ("TypeKey", "lang/code_nav/hierarchy.rs"),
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

/// Порядок задач (plan.md 6.3) и слитые: метка моста `// мост: Т<N>` - задача позже первой не слитой.
const ORDER: &[&str] = &[
    "Т0", "Р1", "Т1а", "Т1д", "Т1е", "Т1б", "Т1г", "Т1ж", "Т1в", "Т15а", "Т17а", "Т2а", "Т2б", "Т3а",
    "Т3б", "Т4а", "Т4б", "Т5", "Т11а", "Т11б", "Т11в", "Т16а", "Т16б", "Т16в", "Т24а", "Т6а", "Т6б",
    "Т7а", "Т7б", "Т13", "Т8", "Т9а", "Т9б", "Т9в", "Т10", "Т12а", "Т12в", "Т12б", "Т18а", "Т18б",
    "Т24б", "Т15б", "Т15в", "Т14а", "Т14б", "Т14в", "Т17б", "Т17в", "Т25а", "Т20а", "Т20б", "Т19а",
    "Т19в", "Т19б", "Т21а", "Т21г", "Т21б", "Т21в", "Т22а", "Т22б", "Т22в", "Т25б", "Т23",
];
const DONE: &[&str] = &["Т0"];

/// Компоненты с приватным полем в `Parts` (К15), растёт по задачам.
const PRIVATE: &[&str] = &[];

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

/// Функции длиннее предела К8 (`файл::имя` от `crates/pepe/src`), сокращается.
const LONG: &[&str] = &[
    "app/effect.rs::execute",
    "app/frame/draw/bars.rs::tabs",
    "app/frame/draw/mod.rs::compose",
    "app/frame/draw/pane.rs::editor",
    "app/frame/draw/scene.rs::scene",
    "app/mod.rs::on_window_event",
    "app/route/keys.rs::key",
    "chat/mod.rs::start",
    "chat/mod.rs::read",
    "chrome/menu/mod.rs::view",
    "chrome/modal/mod.rs::view",
    "infra/process.rs::launch",
    "lang/checks.rs::inspect",
    "lang/completion/words.rs::phrases",
    "lang/docblock.rs::markdown",
    "lang/syntax/mod.rs::colors",
    "lsp/language_servers/questions.rs::send",
    "lsp/language_servers/replies.rs::answer",
    "lsp/mod.rs::start",
    "lsp/registry/install.rs::install",
    "platform/environment.rs::check_environment",
    "search/finders.rs::paint_finders",
    "search/prompt/keys.rs::prompt_key",
    "vcs/branch_review.rs::prepare",
    "vcs/connections.rs::connectors",
];

/// Храповики-числа (К18): равенство; К1, К2, К5, К6, К16, К16с - только вниз, К7, К10, К11, К12,
/// К15, К17 - только вверх.
const COUNTS: &[(&str, usize)] = &[
    ("К1", 14094),
    ("К2", 578),
    ("К5", 27),
    ("К18 route", 10816),
    ("К17", 0),
    ("К6", 1134),
    ("К7", 19),
    ("К15", 0),
    ("К12", 18),
    ("К16", 4),
    ("К10", 4),
    ("К11", 2),
    ("К16с", 14),
];

/// Храповики нарушений (К18): критерий, ключ (файл, модуль, поле), число - только вниз.
const RATCHET: &[(&str, &str, usize)] = &[
    ("К1", "app/frame", 1),
    ("К1", "app/route", 1),
    ("К10", "Blink", 1),
    ("К10", "Board", 1),
    ("К10", "Busy", 1),
    ("К10", "Disk", 1),
    ("К10", "FileOps", 1),
    ("К10", "History", 1),
    ("К10", "Mouse", 1),
    ("К10", "Notice", 1),
    ("К10", "Prompt", 1),
    ("К10", "Search", 1),
    ("К10", "Servers", 1),
    ("К10", "Session", 1),
    ("К10", "Talk", 1),
    ("К10", "Vcs", 1),
    ("К10", "Viewers", 1),
    ("К12", "crates/pepe/src/app/component.rs", 1),
    ("К12", "crates/pepe/src/app/effect.rs", 21),
    ("К12", "crates/pepe/src/app/measure.rs", 3),
    ("К12", "crates/pepe/src/app/parts.rs", 1),
    ("К12", "crates/pepe/src/chrome/state.rs", 1),
    ("К12", "crates/pepe/src/editor/board.rs", 1),
    ("К12", "crates/pepe/src/editor/panes/mod.rs", 1),
    ("К12", "crates/pepe/src/editor/texts/mod.rs", 1),
    ("К12", "crates/pepe/src/files/disk/mod.rs", 1),
    ("К12", "crates/pepe/src/files/file_ops/mod.rs", 1),
    ("К12", "crates/pepe/src/files/state.rs", 1),
    ("К12", "crates/pepe/src/lsp/language_servers/mod.rs", 1),
    ("К12", "crates/pepe/src/search/prompt/mod.rs", 1),
    ("К14", "crates/pepe/src/chat/chats.rs", 1),
    ("К14", "crates/pepe/src/editor/panes/mod.rs", 1),
    ("К14", "crates/pepe/src/files/disk/mod.rs", 1),
    ("К14", "crates/pepe/src/files/state.rs", 1),
    ("К14", "crates/pepe/src/guard/mod.rs", 1),
    ("К14", "crates/pepe/src/lsp/language_servers/mod.rs", 1),
    ("К14", "crates/pepe/src/viewers/state.rs", 1),
    ("К15", "app.blink", 1),
    ("К15", "app.board", 12),
    ("К15", "app.busy", 12),
    ("К15", "app.chrome", 122),
    ("К15", "app.disk", 5),
    ("К15", "app.file_ops", 14),
    ("К15", "app.files", 74),
    ("К15", "app.guard", 2),
    ("К15", "app.history", 8),
    ("К15", "app.lang", 63),
    ("К15", "app.lsp", 33),
    ("К15", "app.mouse", 46),
    ("К15", "app.notice", 21),
    ("К15", "app.panes", 173),
    ("К15", "app.prompt", 52),
    ("К15", "app.proxy", 4),
    ("К15", "app.review", 4),
    ("К15", "app.search", 45),
    ("К15", "app.session", 23),
    ("К15", "app.split", 41),
    ("К15", "app.talk", 5),
    ("К15", "app.texts", 72),
    ("К15", "app.viewers", 15),
    ("К3", "App.proxy", 1),
    ("К3", "App.split", 1),
    ("К3", "App.surface", 1),
    ("К3", "App.window", 1),
    ("К4", "crates/pepe/src/chat/chats.rs", 10),
    ("К4", "crates/pepe/src/chrome/menu/actions.rs", 4),
    ("К4", "crates/pepe/src/chrome/need.rs", 2),
    ("К4", "crates/pepe/src/chrome/settings_dialog/mod.rs", 1),
    ("К4", "crates/pepe/src/editor/keys/carets.rs", 1),
    ("К4", "crates/pepe/src/editor/keys/mod.rs", 2),
    ("К4", "crates/pepe/src/files/disk/encodings.rs", 2),
    ("К4", "crates/pepe/src/files/file_moves.rs", 1),
    ("К4", "crates/pepe/src/files/file_undo.rs", 1),
    ("К4", "crates/pepe/src/lang/code_nav/hierarchy.rs", 1),
    ("К4", "crates/pepe/src/lang/completion/mod.rs", 1),
    ("К4", "crates/pepe/src/lang/signature.rs", 1),
    ("К4", "crates/pepe/src/lang/state.rs", 2),
    ("К4", "crates/pepe/src/lang/text_analysis.rs", 1),
    ("К4", "crates/pepe/src/lsp/cached.rs", 1),
    ("К4", "crates/pepe/src/lsp/language_servers/mod.rs", 2),
    ("К4", "crates/pepe/src/project/mod.rs", 4),
    ("К4", "crates/pepe/src/project/places.rs", 1),
    ("К4", "crates/pepe/src/project/rescue.rs", 3),
    ("К4", "crates/pepe/src/project/session.rs", 1),
    ("К4", "crates/pepe/src/project/welcome.rs", 4),
    ("К4", "crates/pepe/src/search/project_search/mod.rs", 2),
    ("К4", "crates/pepe/src/search/prompt/files.rs", 1),
    ("К4", "crates/pepe/src/search/state.rs", 1),
    ("К4", "crates/pepe/src/vcs/mod.rs", 20),
    ("К4", "crates/pepe/src/viewers/preview_selection.rs", 3),
    ("К6", "chat/msg.rs", 1),
    ("К6", "chrome/need/msg.rs", 1),
    ("К6", "crates/pepe/src/chat/chats.rs", 17),
    ("К6", "crates/pepe/src/chat/mod.rs", 11),
    ("К6", "crates/pepe/src/chrome/busy.rs", 13),
    ("К6", "crates/pepe/src/chrome/need.rs", 25),
    ("К6", "crates/pepe/src/chrome/notice.rs", 3),
    ("К6", "crates/pepe/src/editor/blink.rs", 6),
    ("К6", "crates/pepe/src/editor/board.rs", 10),
    ("К6", "crates/pepe/src/editor/panes/glide.rs", 9),
    ("К6", "crates/pepe/src/editor/panes/mod.rs", 51),
    ("К6", "crates/pepe/src/editor/panes/sides.rs", 17),
    ("К6", "crates/pepe/src/editor/panes/tab_drag.rs", 15),
    ("К6", "crates/pepe/src/editor/pointer/commands.rs", 21),
    ("К6", "crates/pepe/src/editor/pointer/drag.rs", 2),
    ("К6", "crates/pepe/src/editor/pointer/mod.rs", 9),
    ("К6", "crates/pepe/src/editor/pointer/state.rs", 53),
    ("К6", "crates/pepe/src/editor/pointer/text_click.rs", 2),
    ("К6", "crates/pepe/src/editor/pointer/wheel.rs", 3),
    ("К6", "crates/pepe/src/editor/texts/edit.rs", 10),
    ("К6", "crates/pepe/src/editor/texts/mod.rs", 21),
    ("К6", "crates/pepe/src/editor/texts/scroll.rs", 14),
    ("К6", "crates/pepe/src/editor/texts/wrap.rs", 4),
    ("К6", "crates/pepe/src/files/commands.rs", 35),
    ("К6", "crates/pepe/src/files/disk/changes.rs", 23),
    ("К6", "crates/pepe/src/files/disk/mod.rs", 19),
    ("К6", "crates/pepe/src/files/disk/save.rs", 12),
    ("К6", "crates/pepe/src/files/file_moves.rs", 32),
    ("К6", "crates/pepe/src/files/file_ops/mod.rs", 11),
    ("К6", "crates/pepe/src/files/file_ops/naming.rs", 6),
    ("К6", "crates/pepe/src/files/file_undo.rs", 21),
    ("К6", "crates/pepe/src/files/files_panel.rs", 2),
    ("К6", "crates/pepe/src/files/mod.rs", 9),
    ("К6", "crates/pepe/src/files/panel_view.rs", 1),
    ("К6", "crates/pepe/src/files/state.rs", 20),
    ("К6", "crates/pepe/src/files/tree_keys.rs", 2),
    ("К6", "crates/pepe/src/guard/mod.rs", 12),
    ("К6", "crates/pepe/src/keymap/mod.rs", 23),
    ("К6", "crates/pepe/src/keymap/pressed.rs", 13),
    ("К6", "crates/pepe/src/lsp/cached.rs", 8),
    ("К6", "crates/pepe/src/lsp/initialize.rs", 1),
    ("К6", "crates/pepe/src/lsp/language_servers/answers.rs", 3),
    ("К6", "crates/pepe/src/lsp/language_servers/asks.rs", 10),
    ("К6", "crates/pepe/src/lsp/language_servers/lifecycle.rs", 18),
    ("К6", "crates/pepe/src/lsp/language_servers/mod.rs", 57),
    ("К6", "crates/pepe/src/lsp/language_servers/questions.rs", 4),
    ("К6", "crates/pepe/src/lsp/language_servers/replies.rs", 3),
    ("К6", "crates/pepe/src/lsp/language_servers/sync.rs", 3),
    ("К6", "crates/pepe/src/lsp/mod.rs", 22),
    ("К6", "crates/pepe/src/search/finder.rs", 10),
    ("К6", "crates/pepe/src/search/finders.rs", 2),
    ("К6", "crates/pepe/src/search/mod.rs", 5),
    ("К6", "crates/pepe/src/search/project_search/flow.rs", 20),
    ("К6", "crates/pepe/src/search/project_search/mod.rs", 45),
    ("К6", "crates/pepe/src/search/project_search/peek.rs", 8),
    ("К6", "crates/pepe/src/search/project_search/replace.rs", 7),
    ("К6", "crates/pepe/src/search/project_search/scan.rs", 8),
    ("К6", "crates/pepe/src/search/prompt/files.rs", 7),
    ("К6", "crates/pepe/src/search/prompt/find_in_file.rs", 1),
    ("К6", "crates/pepe/src/search/prompt/keys.rs", 16),
    ("К6", "crates/pepe/src/search/prompt/mod.rs", 60),
    ("К6", "crates/pepe/src/search/state.rs", 22),
    ("К6", "crates/pepe/src/vcs/branch_review.rs", 4),
    ("К6", "crates/pepe/src/vcs/connections.rs", 1),
    ("К6", "crates/pepe/src/vcs/git.rs", 18),
    ("К6", "crates/pepe/src/vcs/mod.rs", 15),
    ("К6", "crates/pepe/src/vcs/status.rs", 3),
    ("К6", "crates/pepe/src/viewers/archive.rs", 12),
    ("К6", "crates/pepe/src/viewers/archive_viewer.rs", 13),
    ("К6", "crates/pepe/src/viewers/commands.rs", 8),
    ("К6", "crates/pepe/src/viewers/mod.rs", 38),
    ("К6", "crates/pepe/src/viewers/pdf.rs", 12),
    ("К6", "crates/pepe/src/viewers/pdf_viewer.rs", 41),
    ("К6", "crates/pepe/src/viewers/picture.rs", 6),
    ("К6", "crates/pepe/src/viewers/picture_viewer.rs", 9),
    ("К6", "crates/pepe/src/viewers/preview.rs", 14),
    ("К6", "crates/pepe/src/viewers/preview_images.rs", 2),
    ("К6", "crates/pepe/src/viewers/preview_selection.rs", 9),
    ("К6", "crates/pepe/src/viewers/state.rs", 17),
    ("К6", "crates/pepe/src/viewers/video.rs", 2),
    ("К6", "editor/blink/msg.rs", 1),
    ("К6", "editor/board/msg.rs", 1),
    ("К6", "editor/pointer/msg.rs", 1),
    ("К6", "files/disk/msg.rs", 1),
    ("К6", "files/file_ops/msg.rs", 1),
    ("К6", "keymap/msg.rs", 1),
    ("К6", "lsp/msg.rs", 1),
    ("К6", "search/msg.rs", 1),
    ("К6", "search/prompt/msg.rs", 1),
    ("К6", "vcs/msg.rs", 1),
    ("К6", "viewers/msg.rs", 1),
    ("К7", "crates/pepe/src/chrome/commands.rs", 1),
    ("К7", "crates/pepe/src/chrome/keys_commands.rs", 1),
    ("К7", "crates/pepe/src/chrome/menu/actions.rs", 1),
    ("К7", "crates/pepe/src/chrome/menu/keys.rs", 1),
    ("К7", "crates/pepe/src/chrome/menu/mod.rs", 1),
    ("К7", "crates/pepe/src/chrome/menu/places.rs", 1),
    ("К7", "crates/pepe/src/chrome/mod.rs", 1),
    ("К7", "crates/pepe/src/chrome/modal/drag.rs", 1),
    ("К7", "crates/pepe/src/chrome/modal/mod.rs", 1),
    ("К7", "crates/pepe/src/chrome/setting_change.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/environment.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/keys.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/keys_view.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/mod.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/rows.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/sections.rs", 1),
    ("К7", "crates/pepe/src/chrome/settings_dialog/store.rs", 1),
    ("К7", "crates/pepe/src/chrome/setup_commands.rs", 1),
    ("К7", "crates/pepe/src/chrome/state.rs", 2),
    ("К7", "crates/pepe/src/chrome/status.rs", 1),
    ("К7", "crates/pepe/src/chrome/toggle_buttons.rs", 1),
    ("К7", "crates/pepe/src/editor/commands.rs", 1),
    ("К7", "crates/pepe/src/editor/input_field.rs", 1),
    ("К7", "crates/pepe/src/editor/jump.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/carets.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/clipboard.rs", 1),
    ("К7", "crates/pepe/src/editor/keys/mod.rs", 1),
    ("К7", "crates/pepe/src/editor/layout.rs", 1),
    ("К7", "crates/pepe/src/editor/mod.rs", 1),
    ("К7", "crates/pepe/src/editor/scroll.rs", 1),
    ("К7", "crates/pepe/src/editor/tabs.rs", 1),
    ("К7", "crates/pepe/src/infra/clipboard.rs", 1),
    ("К7", "crates/pepe/src/infra/guard.rs", 2),
    ("К7", "crates/pepe/src/infra/log.rs", 1),
    ("К7", "crates/pepe/src/infra/proxy.rs", 1),
    ("К7", "crates/pepe/src/infra/work_queue.rs", 1),
    ("К7", "crates/pepe/src/lang/checks.rs", 1),
    ("К7", "crates/pepe/src/lang/code_nav/hierarchy.rs", 1),
    ("К7", "crates/pepe/src/lang/code_nav/links.rs", 1),
    ("К7", "crates/pepe/src/lang/code_nav/marks.rs", 1),
    ("К7", "crates/pepe/src/lang/code_nav/mod.rs", 1),
    ("К7", "crates/pepe/src/lang/completion/insert.rs", 1),
    ("К7", "crates/pepe/src/lang/completion/mod.rs", 1),
    ("К7", "crates/pepe/src/lang/completion/server.rs", 1),
    ("К7", "crates/pepe/src/lang/completion/words.rs", 1),
    ("К7", "crates/pepe/src/lang/crumbs.rs", 1),
    ("К7", "crates/pepe/src/lang/docblock.rs", 1),
    ("К7", "crates/pepe/src/lang/docs.rs", 1),
    ("К7", "crates/pepe/src/lang/facts.rs", 1),
    ("К7", "crates/pepe/src/lang/fixes.rs", 1),
    ("К7", "crates/pepe/src/lang/git_facts.rs", 1),
    ("К7", "crates/pepe/src/lang/hover.rs", 1),
    ("К7", "crates/pepe/src/lang/inlays.rs", 1),
    ("К7", "crates/pepe/src/lang/mod.rs", 1),
    ("К7", "crates/pepe/src/lang/problems.rs", 1),
    ("К7", "crates/pepe/src/lang/semantic_tokens.rs", 1),
    ("К7", "crates/pepe/src/lang/signature.rs", 1),
    ("К7", "crates/pepe/src/lang/state.rs", 2),
    ("К7", "crates/pepe/src/lang/syntax/mod.rs", 1),
    ("К7", "crates/pepe/src/lang/syntax/pieces.rs", 1),
    ("К7", "crates/pepe/src/lang/text_analysis.rs", 1),
    ("К7", "crates/pepe/src/lsp/registry/install.rs", 1),
    ("К7", "crates/pepe/src/lsp/registry/mod.rs", 1),
    ("К7", "crates/pepe/src/platform/linux/watch.rs", 1),
    ("К7", "crates/pepe/src/platform/other.rs", 1),
    ("К7", "crates/pepe/src/project/mod.rs", 1),
    ("К7", "crates/pepe/src/project/places.rs", 1),
    ("К7", "crates/pepe/src/project/rescue.rs", 1),
    ("К7", "crates/pepe/src/project/rescue_files.rs", 1),
    ("К7", "crates/pepe/src/project/session.rs", 1),
    ("К7", "crates/pepe/src/project/session_text.rs", 1),
    ("К7", "crates/pepe/src/project/welcome.rs", 1),
];
