# Search: сообщения (черновик `search/msg.rs`, Г3)

Компонент: поиск - в показанном файле (найденное, переход, замена), по проекту (окошко найденного, предпросмотр, раскраска кусков, замена по файлам), файла по имени (индекс файлов проекта, ранжирование). Строку ввода спрашивает у `Prompt` (`PromptMsg::Ask`), набранное получает ответами `Typing`/`Typed`. Слои: `Search` (клавиши тексту при открытом поиске в файле: `FindNext/Prev`), `Peek` (клавиши предпросмотру и списку окошка). Держит копию `(path, revision, snapshot, encoding, caret, selection)` открытых текстов и показанный путь (3.5). Деление `Finder` - plan.md "Ответ на ревью 3", Б1.

Перечисления входа: `SearchKind = Find | Grep | File` (параметр `Open`: какой поиск спрашивает строку); `SearchToggle = Case | Word | Regex` (pepe_ui, единственное поле `Switch` - три команды).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Open` | `kind: SearchKind, replace: bool` | Keymap, Mouse (`Target::Empty`) | C15, C16, C17 |
| `Found` | `id: u64, revision: u64, found: Vec<(usize, usize, usize)>` | поток (свой) | C15 |
| `Jump` | `isize` | Keymap, Mouse (`Find(Previous/Next)`) | C15 |
| `Switch` | `SearchToggle` | Mouse, Keymap | C15, C16 |
| `ReplaceOne` | - | Mouse (`Find(Replace)`); Enter в поле замены строки `Find` - ответ `Typed { entered: Replace }` (И101) | C15 |
| `ReplaceAll` | - | Mouse (`Find(ReplaceAll)`) | C15, C16 |
| `GrepDone` | `id: u64, found: SearchResults` | поток (свой) | C16 |
| `Replaced` | `ReplaceResult` | поток (свой) | C16 |
| `Line` | `Act` (список окошка; `CaretPage*` - страница предпросмотра, её высота - `Cx.measure.peek_area`) | Keymap (слой `Peek`) | C16 |
| `LinePress` | `row: usize, shift: bool` | Mouse | C16 |
| `Check` | `usize` | Mouse | C16 |
| `WheelGrep` | `WheelInput` | Mouse | C16 |
| `Colored` | `path: PathBuf, colors: Arc<Colors>` | Parse | C16 |
| `Leave` | `at: Cursor` (Ctrl+нажатие в предпросмотре: открыть показанный файл насовсем на месте `at`; место под указателем - `Mouse`, `Measure::locate`) | Mouse | C27, C16 |
| `Files` | `root: PathBuf, files: Vec<String>, cut: bool` | поток индекса (свой) | C17 |
| `Ranked` | `id: u64, files: Vec<String>` | поток ранжирования (свой) | C17 |
| `Answered` | `Ticket, Answer` (`Typing`, `Typed`, `Dismissed` - Prompt; `Typed.entered` строки `Find`: `Field` - к следующему, `All` - курсоры на всё найденное, `Replace` - заменить выделенное, И101) | генерирует `components!` | C15, C16, C17 |

Кнопки окошка поиска (`Target::Find(FindButton)`) `Mouse` переводит строками таблицы нажатий (C27): `Previous`/`Next` - `SearchMsg::Jump(∓1)`, `Replace` - `SearchMsg::ReplaceOne`, `ReplaceAll` - `SearchMsg::ReplaceAll`, `Close` - `PromptMsg::Dismiss`, `Expand` - `PromptMsg::ToggleReplace`.

Факты: не пишет. Принимает: `Opened`, `Edited`, `Caret`, `Closed`, `OpenFailed`, `Resynced` (копия текстов), `Shown`, `Moved`, `DiskChanged` (найденное по проекту устарело; `moved` не пуст и открыт поиск файла - индекс заново), `Resync` (от `Vcs`, C18: `mark_stale`), `ProjectClosing`, `Reset` (билет к `Prompt` на `Reset(Prompt)`).
Адресаты (К14): Texts, Panes (`Put`), Parse (`Color`), Prompt (`Ask`, `Offer`, `Close`) - 4; службы: Busy, Notice.
