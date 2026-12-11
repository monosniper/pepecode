# Disk: сообщения и факты (черновик `files/disk/msg.rs`, Г3)

Компонент: открытые файлы против диска - отметки диска (какими прочитаны и записаны), слежка за диском (поток), своя запись (одна очередь: тексты и файл настроек), сверка открытых текстов с диском, вопросы о переменах на диске, кодировка чтения и записи (меню кодировки, знак вне кодировки, перечитать в кодировке). Текст правит только `Texts`: прочитанное `Disk` отдаёт ему `TextsMsg::Reload`, итог записи - `TextsMsg::Saved`, путь под вопросом - `TextsMsg::Hold`. Выделен из `FileOps` (действия с файлами дерева) и `Texts` - plan.md "Ответ на ревью 3", Б1; в коде - `files/disk_changes.rs`, `save.rs`, `save_and_close.rs` (очередь), `encodings.rs`, поля `FileOps.stamps/writing/disk/answer_at`, слежка `Files.watch`.
Слой: `Question` (вопрос о пути показанного текста - по копии `Shown`). Держит копию `(path, revision, snapshot, dirty, encoding)` открытых текстов (3.5) - снимок для сверки, `dirty` для вида вопроса и выбора "перечитать молча".

Перечисления входа: нет (`DiskCheck` - итог сверки, параметр одного действия `Checked`).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Changes` | `changes: Vec<Change>, lost: bool` | поток слежки (ответ потока; поток запускает цикл и держит `Files`, issues И95) | C6 |
| `Stamp` | `path: PathBuf, stamp: Option<Stamp>` (отметка до чтения - из `TextsMsg::Loaded`; отметка записанного - от своего потока записи) | Texts, поток записи (свой) | C1, C4 |
| `Recheck` | `PathBuf` (сверить один путь) | Talk, Config | C31, C21 |
| `Live` | `path: PathBuf, live: bool` (файл пишет чат: сверка его не трогает, issues И24) | Talk | C6, C31 |
| `Write` | `jobs: Vec<(Snapshot, u64)>` (снимки и номера состояния - `Texts`: `Editor::snapshot` закрывает склейку набора) | Texts | C4 |
| `Written` | `Vec<(PathBuf, Result<u64, SaveError>)>` (`lost` - отказ всех) | поток записи (свой) | C4 |
| `WriteSettings` | `file: PathBuf, values, asker: Asker<Disk>` (`file` - файл настроек `Config`; ответ `DiskAnswer::SettingsWritten(Result<String, String>)`) | Config | C21 |
| `SettingsDone` | `Result<String, String>` (`lost` - `Err`) | поток записи настроек (свой) | C21, C22 |
| `Checked` | `path, revision: u64, outcome: DiskCheck` (`lost` - не приходит, сверка ничего не ждёт) | поток сверки (свой) | C6 |
| `Read` | `path, revision: u64, read: Result<(Buffer, Option<Stamp>), String>, force: bool` (`lost` - `Err(ReadFailed)`) | поток перечитывания (свой); итог сверки `Checked` - свой обработчик с прочитанным сверкой текстом, `force: false` (C6 шаг 4) | C5, C6 |
| `QuestionKey` | `Act` | Keymap (слой `Question`) | C5 |
| `Answer` | `usize` (кнопка вопроса о файле) | Mouse (`Target::Modal` без слоя `Modal`; до Т21а - `route/pointer.rs`) | C5 |
| `Flush` | - (окно закрывается, потоки `JoinOnExit` дождались: задания очереди, которые не начались, пишутся сразу, без ответов) | цикл | C4, C5 |
| `EncodingMenu` | - (меню "перечитать в / сохранить в" над кодировкой строки статуса) | Mouse | C4 |
| `Answered` | `Ticket, Answer` (`Chosen`, `Pressed`, `Dismissed` - Popup: меню кодировок, знак вне кодировки, перечитать с потерей правок) | генерирует `components!` | C4, C5 |

Ответы `DiskAnswer` (по `Asker<Disk>`): `SettingsWritten(Result<String, String>)` - последний (3.11).
Факты `Disk`: `DiskChanged(DiskEventBatch, bool)` (поля - plan.md 3.11; отметок в факте нет).
Принимает: `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced` (копия открытых текстов; `Closed` - отметка и вопрос о пути забыты), `Shown` (показанный путь - слой `Question`), `Focused(true)` и `Resync` (от `Vcs`, C18) - сверка всех открытых, `Reset` (обязательства: меню и окошки - у `Popup`, снимаются на `Reset(Disk)`); после своего сброса - срок "сейчас" (`deadline(Disk, "сверка")`): полная сверка, как `Changes { changes: [], lost: true }` (C6).
Адресаты (К14): Texts (`Reload`, `Saved`, `Hold`, `Apply` с `Command::Encode`, `Drop`), Guard (`Save`, `Written`) - 2; службы: Busy, Notice, Popup.
