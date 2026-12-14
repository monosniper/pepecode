# Files: сообщения и факты (черновик `files/msg.rs`, Г3)

Компонент: дерево проекта, выбор и отметки строк, прокрутка, протяжка строк, слежка за каталогами, список поиска на месте дерева (показан ли - от `Prompt`). Ширина панели - у `Layout`, куда идут клавиши (дерево или редактор) - у `Panes` (слой `Tree`, И38). Своих слоёв нет: протяжка - слой `Drag` у `Mouse`.

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `List` | `dir: PathBuf, quiet: bool` | Files (себе: раскрытие, `unfold`, `DiskChanged`, `Focused(true)`, `Reread`) | C29, C6, C37 |
| `Listed` | `dir: PathBuf, seq: u64, entries: Result<Vec<Entry>, String>, loud: bool` (`seq` - свой номер чтения каталога) | поток (свой) | C29 |
| `Press` | `row: usize, mods: Mods, at: (f64, f64)` | Mouse | C29 |
| `Pull` | `at: (f64, f64), over: Option<usize>, zone: Zone, copy: bool` | Mouse (движение, `Drawn` при протяжке) | C29 |
| `Release` | `copy: bool` | Mouse | C29, C7 |
| `CancelDrag` | - | Mouse (Esc слоя `Drag` - `MouseMsg::CancelDrag`; `Fact::PointerLeft`) | C29, C37 |
| `Head` | `spot: HeadSpot, at: (f64, f64)` (кнопка "+": `at` - низ кнопки по карте попаданий) | Mouse | C29, C24 |
| `Menu` | `row: usize, at: (f64, f64)` | Mouse (правая кнопка) | C24 |
| `Step` | `TreeAct` (подмножество `Act`; в коде `Act`, до Т17в - только действия с файлами `TreeNewFile/NewFolder/Rename/Delete`, `EditCopy/Cut/Paste`, `EditUndo/Redo`, И90) | Keymap (слой `Tree`; пункт меню дерева - `KeymapMsg::Act` от `Popup` и та же таблица) | C29, C7, C33 |
| `Wheel` | `WheelInput` | Mouse | C29 |
| `ShowInTree` | `PathBuf` | Panes (меню вкладки), Keymap, Nav | C29 |
| `Choose` | `Vec<PathBuf>` | FileOps | C7 |
| `Reread` | `PathBuf` (ближайший показанный каталог над путём) | FileOps | C7 |
| `Listing` | `bool` (список поиска в панели показан) | Prompt | C17, C31 |
| `MarkAll` | - | Keymap (`EditSelectAll` в слое `Tree`) | C26 |
| `OpenProject` | `PathBuf` | Session, цикл (запуск) | C19 (заявка Г1) |
| `Watch` | `Watcher` (слежка за диском, запущенная при открытии окна) | цикл (окно открыто) | C37 |
| `Keep` | `asker: Asker<Files>` (ответ `PartAnswer::Part(Vec<u8>)`) | Session | C20 (заявка Г1) |
| `Resume` | `dirs: Vec<PathBuf>, hidden: bool` | Session | C20 (заявка Г1) |
| `Answered` | `Ticket, Answer` (`Clipped(bool)` - FileOps; `Copied`/`Refused` - Board) | генерирует `components!` | C24, C33 |

Ответы `Files` (по `Asker<Files>`): `PartAnswer::Part(Vec<u8>)`.
Факты `Files`: `ProjectClosing`, `ProjectOpened(PathBuf)` (3.11; C19 Г1); повтор после своего сброса - `ProjectOpened` всем (3.10).
Слушает: `Opened`/`Closed`/`Moved`/`Resynced` (копия открытых путей для слежки и для `unwatch` свёрнутых каталогов), `Frame` (доезд прокрутки дерева), `DiskChanged`, `Focused` и `Resync` (от `Vcs`, C18: перечитать корень и раскрытые), `Configured`, `Reset`; срок - прокрутка дерева при протяжке строк.
Адресаты (К14): Texts (`Open`), FileOps (`Ask*`, `Clip`, `Paste`, `Undo`, `Transfer`, `Clipped`), Layout (`ShowPanel`, `FlipPanel`), Prompt (`CloseListing`) - 4; службы: Busy, Notice, Popup, Board.
Меню дерева - меню действий (C24): `PopupMsg::Offer`, выбор приходит как `Step` через `Keymap`. Фокус клавиш, Alt+1 и кнопка "спрятать панель" - `PanesMsg::Focus` и `LayoutMsg::FlipPanel` от `Keymap`/`Mouse` (C29 шаги 6, 13).
