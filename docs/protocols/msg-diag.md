# msg.rs: Diag (замечания и проверки), Г2

Часть `Lang` после деления Т24а; общее для четырёх частей:

Т24а делит `Lang` на четыре компонента (К7). Каждый держит свою копию `(path, revision, snapshot, language, supported)` открытых текстов из `Opened`/`Edited`/`Closed`/`Moved`/`Resynced` (3.5а, 3.10; `Snapshot` - клон `Rope`) и сам сдвигает своё за правками по `Edited.changes` (C8). Показанный путь и курсор - копия `Shown`/`Caret` у тех, кому нужны (Hints, Nav, Diag).

Раздел полей нынешнего `Lang`:
- **Parse** - разбор и известное о тексте: `text_facts` без `docs`, `inlays`, `method_marks`, `method_signs` (и без `blame`/`changes` - к `Vcs`, issues И11), `syntax`, `pieces`; предпросмотр справа - у `Viewers` (issues И8).
- **Diag** - замечания и проверки: `checks`, `problems` (сведённые, подчёркивания, подсказка замечания).
- **Hints** - подсказки: `hint` (подсказка у слова), `signature`, `phrasing` (фразы дополнения), `symbols` (крошки), `TextFacts.docs`, `TextFacts.inlays`; последние варианты дополнения, отданные `Popup` (вместо `chrome.take_completion_items`).
- **Nav** - переходы и иерархия: `defs` (иерархия, ссылка под Ctrl, адрес, подсказка о переходе, номер показанного ответа о местах), `TextFacts.method_marks`/`method_signs`, скрытые виды мест (`usages_hidden` - из `Chrome`), списки мест по билетам меню.

## DiagMsg

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Diagnosed` | `server: u64, file: PathBuf, problems: Vec<Problem>` | Servers | замечания сервера о файле (уведомление разбирает `Servers`: путь из `uri`, ошибки и предупреждения - `Problem`, issues И94) |
| `ServerGone` | `id: u64` | Servers | сервер остановлен: его замечания забыть и свести заново |
| `Checked` | `CheckResults` | поток проверок (свой; `lost` - пустой итог) | итог своих проверок |
| `OfferFixes` | - | Keymap (Alt+Enter) | быстрые исправления у курсора |
| `MarkClick` | `line: usize` | Mouse (`Target::Mark(line)`) | курсор к первому замечанию строки |
| `Pointer` | `pointed: Option<Cursor>, over_text: bool, marked: Option<(String, bool)>, at: (f64, f64)` | Mouse | указатель двинулся: подсказка замечания (`pointed` - место текста по `Cx.measure`, `marked` - подсказка отметки строки из карты попаданий) |
| `Moved` | `PathBuf` | старый путь до `Fact::Moved` (Т6б) | файл ушёл с пути: замечания сервера, своих проверок и копия забыты (issues И94) |
| `DiskChanged` | `foreign: Vec<PathBuf>, scope: bool` | старый путь до `Fact::DiskChanged` (Т5) | шаг 5а C13 (issues И94) |
| `Answered` | `Ticket, Answer` | Servers (`Fixes`, `Resolved`, `Refused`), Popup (`Chosen`, `Dismissed`) | ответы об исправлениях и выбор исправления |

Срок: затихший набор -> проверка (`check_due`, C8). Поток "проверки" - одно задание за раз, накопившиеся сливаются; итог задания до смены проекта или проверок отбрасывается.
`Problem { start, end, error, message, code: Option<Code> }` (места сервера - UTF-16, своей проверки - знаки; `Code = Number(i32) | Text(String)`), `CheckResults { found, checked, whole, generation }` - в `diag/msg.rs`.
Пишет: `ServersMsg::Ask` (`Fixes`, `Resolve`), `TextsMsg::{Apply, Select}`, `PopupMsg::Show` (исправления; служба), `NavMsg::Tip`. Фактов не пишет. Адресаты (К14): Servers, Texts, Nav - 3.
Слушает: `Opened`, `Edited`, `Saved`, `Closed`, `Moved`, `Resynced` (копии текстов, 3.10), `Shown`, `Caret` (показанный и курсор: исправления, подсказка замечания), `Acted` (клавиша гасит подсказку замечания), `Configured` (`checks`), `ProjectOpened`, `ProjectClosing`, `DiskChanged`, `Reset`.
