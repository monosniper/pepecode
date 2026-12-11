# msg.rs: Hints (подсказки), Г2

Часть `Lang` после деления Т24а; общее для четырёх частей:

Т24а делит `Lang` на четыре компонента (К7). Каждый держит свою копию `(path, revision, snapshot, language, supported)` открытых текстов из `Opened`/`Edited`/`Closed`/`Moved`/`Resynced` (3.5а, 3.10; `Snapshot` - клон `Rope`) и сам сдвигает своё за правками по `Edited.changes` (C8). Показанный путь и курсор - копия `Shown`/`Caret` у тех, кому нужны (Hints, Nav, Diag).

Раздел полей нынешнего `Lang`:
- **Parse** - разбор и известное о тексте: `text_facts` без `docs`, `inlays`, `method_marks`, `method_signs` (и без `blame`/`changes` - к `Vcs`, issues И11), `syntax`, `pieces`; предпросмотр справа - у `Viewers` (issues И8).
- **Diag** - замечания и проверки: `checks`, `problems` (сведённые, подчёркивания, подсказка замечания).
- **Hints** - подсказки: `hint` (подсказка у слова), `signature`, `phrasing` (фразы дополнения), `symbols` (крошки), `TextFacts.docs`, `TextFacts.inlays`; последние варианты дополнения, отданные `Popup` (вместо `chrome.take_completion_items`).
- **Nav** - переходы и иерархия: `defs` (иерархия, ссылка под Ctrl, адрес, подсказка о переходе, номер показанного ответа о местах), `TextFacts.method_marks`/`method_signs`, скрытые виды мест (`usages_hidden` - из `Chrome`), списки мест по билетам меню.

## HintsMsg

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Pointer` | `pointed: Option<Cursor>, calm: bool, over_card: bool` | Mouse | указатель двинулся: подсказка у слова (`calm` - зона текста свободна, не тянут, без Ctrl, не над кнопкой; `over_card` - над карточкой подсказки или её ссылкой) |
| `HoverReady` | `id: u64, info: Info` | поток "подсказка" (свой; `lost` - пустые строки) | строки подсказки готовы |
| `Signature` | `Call` (`Invoked`) | Keymap (Ctrl+P) | подсказка параметров у курсора |
| `HideSignature` | - | Keymap (Escape, слой `Signature`) | погасить подсказку параметров |
| `TurnSignature` | `isize` | Keymap (стрелки, слой `Overloads`) | перегрузка по кругу |
| `ToggleDoc` | `line: usize` | Mouse (знак докблока, `sign_click`) | оформленный блок - текстом, текстовый - оформленным |
| `Docs` | `raw: bool` | Keymap (клавиша; пункт меню текста - `KeymapMsg::Act` от `Popup`, C24) | все докблоки показанной вкладки текстом или оформленными |
| `Crumb` | `part: usize` | Mouse | курсор в начало части крошек |
| `OpenLink` | `link: Link { url: String, doc: Option<usize> }, at: (f64, f64)` | Mouse (`Target::Link(index)`; ссылка - из карты попаданий прошлого кадра, `Cx.measure`) | ссылка карточки подсказки или оформленного докблока |
| `Moved` | `PathBuf` | старый путь до `Fact::Moved` (Т6б) | файл ушёл с пути: копия и известное о нём забыты (issues И103) |
| `Answered` | `Ticket, Answer` | Servers (`Info`, `Signature`, `Completed`, `Inlays`, `Symbols`, `Refused`), Popup (`Chosen`, `Dismissed` списка дополнения) | ответы сервера и выбор варианта |

Слушает: `Caret` (дополнение, параметры, подсказки в коде по видимым строкам - единственное место вопроса о них, крошки), `Opened`/`Edited` (вопрос о структуре, сдвиг своего), `Closed`/`Moved`, `Resynced` (копии текстов, 3.10), `Shown`, `Acted` (клавиша гасит подсказку у слова), `Configured` (`inlays`), `Frame` (раскладка докблоков), `Reset`.
Пишет: `ServersMsg::{Ask, Cancel}`, `TextsMsg::{Apply, Select, Inlays, Blocks}`, `PopupMsg::{Show, Close}` (дополнение; служба), `NoticeMsg::Show` (служба), `NavMsg::{Define, Tip, Outlined}`. Фактов не пишет. Адресаты (К14): Servers, Texts, Nav - 3.
