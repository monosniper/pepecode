# msg.rs: Nav (переходы и иерархия), Г2

Часть `Lang` после деления Т24а; общее для четырёх частей:

Т24а делит `Lang` на четыре компонента (К7). Каждый держит свою копию `(path, revision, snapshot, language, supported)` открытых текстов из `Opened`/`Edited`/`Closed`/`Moved`/`Resynced` (3.5а, 3.10; `Snapshot` - клон `Rope`) и сам сдвигает своё за правками по `Edited.changes` (C8). Показанный путь и курсор - копия `Shown`/`Caret` у тех, кому нужны (Hints, Nav, Diag).

Раздел полей нынешнего `Lang`:
- **Parse** - разбор и известное о тексте: `text_facts` без `docs`, `inlays`, `method_marks`, `method_signs` (и без `blame`/`changes` - к `Vcs`, issues И11), `syntax`, `pieces`; предпросмотр справа - у `Viewers` (issues И8).
- **Diag** - замечания и проверки: `checks`, `problems` (сведённые, подчёркивания, подсказка замечания).
- **Hints** - подсказки: `hint` (подсказка у слова), `signature`, `phrasing` (фразы дополнения), `symbols` (крошки), `TextFacts.docs`, `TextFacts.inlays`; последние варианты дополнения, отданные `Popup` (вместо `chrome.take_completion_items`).
- **Nav** - переходы и иерархия: `defs` (иерархия, ссылка под Ctrl, адрес, подсказка о переходе, номер показанного ответа о местах), `TextFacts.method_marks`/`method_signs`, скрытые виды мест (`usages_hidden` - из `Chrome`), списки мест по билетам меню.

## NavMsg

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Define` | `method: Places, at: Spot, from: Option<Cursor>` | Keymap (Alt+F7, Shift+F12, Alt+B), Mouse (знак интерфейса, `contract_click`), Hints (имя кода в докблоке) | места определения, реализации, использований; `from: None` - курсор |
| `FollowLink` | - | Keymap (Ctrl+B), Mouse (Ctrl+щелчок после `TextsMsg::Press` с местом курсора) | ссылка под курсором - браузеру, пространство имён PHP - дерево, иначе `Define` |
| `MarkClick` | `line: usize, at: Option<(f64, f64)>` | Mouse (знак у метода) | переход по знаку родителя/наследника |
| `Pointer` | `at: (f64, f64), pointed: Option<Cursor>, held: bool` | Mouse (движение, смена модификаторов) | ссылка или слово под указателем с Ctrl; подсказка о переходе гаснет, если указатель ушёл дальше дрожания |
| `Tip` | `Cow<'static, str>` | Diag, Hints | короткая подсказка о переходе у курсора |
| `Outlined` | `file: PathBuf, revision: u64, types: Vec<Type>` (`Type { name, class: bool, range, at, methods }` в `nav/msg.rs`, без `lsp_types::SymbolKind`: К13, И95) | Hints | структура файла: типы для иерархии |
| `PlaceLines` | `id: u64, lines: Vec<PlaceLine>` | поток "строки мест" (свой; `lost` - без строк) | строки мест для меню (C10) |
| `ServersReady` | - | Servers | сервер закончил скан: знаки у методов всех вкладок заново |
| `Moved` | `PathBuf` | старый путь до `Fact::Moved` (Т6б) | файл ушёл с пути: копия, его типы и знаки забыты (issues И103) |
| `Answered` | `Ticket, Answer` | Servers (`Places`, `Target`, `Hierarchy`, `Deferred`, `Refused`), Popup (`Chosen { item, aside }`, `Filter(bit)`, `Dismissed`) | ответы сервера (места и шаги иерархии - с правом второго ответа, И95); выбор места; `Filter` - вид мест скрыт или возвращён: `Nav` помнит его для следующих списков, список уже отфильтровал `Popup` |

Срок: подсказка о переходе гаснет сама (`TOLD`).
Слушает: `Opened`, `Edited`, `Closed`, `Moved`, `Resynced` (копии текстов, 3.10), `Shown`, `Caret`, `DiskChanged` (`forget_hierarchy`), `Acted` (нажатие, кнопка, колесо гасят подсказку), `Configured` (`languages` - язык копий заново, знаки у методов файла без языка разбора сняты; issues И82), `ProjectOpened`, `Reset`.
Пишет: `ServersMsg::Ask`, `TextsMsg::Open` (C1), `PopupMsg::{Show, Reload}` (места; служба), `FilesMsg::ShowInTree` (C29); поток "строки мест" отвечает `NavMsg::PlaceLines`, `Nav` шлёт `PopupMsg::Reload` и `ParseMsg::Color { files, from_tabs: true }` (issues И16). Адресаты (К14): Servers, Texts, Files, Parse - 4; службы: Popup, Notice. Фактов не пишет.
