# FileOps: сообщения и факты (черновик `files/file_ops/msg.rs`, Г3)

Компонент: действия с файлами дерева и их отмена - создать, переименовать, в корзину, скопировать/вырезать и вставить, перенести; буфер файлов дерева. Отметки диска, своя запись, слежка, сверка и вопросы о диске - `Disk` (msg-disk.md, plan.md "Ответ на ревью 3", Б1). Слоёв нет.

Перечисления входа: `FileOpResult = Created(PathBuf, bool, Vec<Step>) | DestinationsChecked(Transfer) | Transferred { copy, pairs, failed, undo } | Trashed(PathBuf, Vec<Step>) | Undone(UndoOutcome)` (код `files/file_ops/mod.rs`; единственное поле `Done` - пять разных итогов).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `AskCreate` | `base: PathBuf, folder: bool` | Files | C7 |
| `AskRename` | `path: PathBuf, name: String, dir: bool` | Files | C7 |
| `AskTrash` | `path: PathBuf, name: String, dir: bool` | Files | C7 |
| `Clip` | `paths: Vec<PathBuf>, cut: bool` | Files | C7 |
| `Paste` | `dir: PathBuf` | Files | C7 |
| `Undo` | `back: bool` | Files (`Step(EditUndo/EditRedo)`) | C7 |
| `Transfer` | `paths: Vec<PathBuf>, dir: PathBuf, copy: bool` | Files (бросок, вставка; до Т6б - старый путь `App::transfer`, И90) | C7, C29 |
| `Done` | `Result<FileOpResult, String>` (`lost` упавшего потока - `Err`) | поток (свой) | C7 |
| `Clipped` | `asker: Asker<FileOps>` (ответ `FileOpsAnswer::Clipped(bool)` - есть ли что вставить) | Files (меню дерева) | C24 |
| `Answered` | `Ticket, Answer` (`Typed`, `Typing`, `Dismissed` - Prompt; `Pressed` - Popup) | генерирует `components!` | C7 |

Ответы `FileOpsAnswer` (по `Asker<FileOps>`): `Clipped(bool)` - последний (3.11).
Факты `FileOps`: `Moved(PathBuf, PathBuf)` (3.11).
Принимает: `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced` (копия открытых путей и `Doc.dirty`: есть ли правки под переименуемым и удаляемым, C7 - вместо вопроса `Texts`), `Reset`.
Адресаты (К14): Prompt (`Ask`, `Close`), Files, Texts - 3; службы: Busy, Notice, Popup.
