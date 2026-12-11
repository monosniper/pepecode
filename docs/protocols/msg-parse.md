# msg.rs: Parse (разбор и известное о тексте), Г2

Часть `Lang` после деления Т24а; общее для четырёх частей:

Т24а делит `Lang` на четыре компонента (К7). Каждый держит свою копию `(path, revision, snapshot, language, supported)` открытых текстов из `Opened`/`Edited`/`Closed`/`Moved`/`Resynced` (3.5а, 3.10; `Snapshot` - клон `Rope`) и сам сдвигает своё за правками по `Edited.changes` (C8). Показанный путь и курсор - копия `Shown`/`Caret` у тех, кому нужны (Hints, Nav, Diag).

Раздел полей нынешнего `Lang`:
- **Parse** - разбор и известное о тексте: `text_facts` без `docs`, `inlays`, `method_marks`, `method_signs` (и без `blame`/`changes` - к `Vcs`, issues И11), `syntax`, `pieces`; предпросмотр справа - у `Viewers` (issues И8).
- **Diag** - замечания и проверки: `checks`, `problems` (сведённые, подчёркивания, подсказка замечания).
- **Hints** - подсказки: `hint` (подсказка у слова), `signature`, `phrasing` (фразы дополнения), `symbols` (крошки), `TextFacts.docs`, `TextFacts.inlays`; последние варианты дополнения, отданные `Popup` (вместо `chrome.take_completion_items`).
- **Nav** - переходы и иерархия: `defs` (иерархия, ссылка под Ctrl, адрес, подсказка о переходе, номер показанного ответа о местах), `TextFacts.method_marks`/`method_signs`, скрытые виды мест (`usages_hidden` - из `Chrome`), списки мест по билетам меню.

## ParseMsg (только то, что нужно цепочкам Г2; C8 - Г1)

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Highlighted` | `PathBuf, u64, Result<ParseResult, String>` | поток подсветки (свой; `lost` - `Err`) | цвета (C8) |
| `Tokens` | `PathBuf, u64, Vec<Token>` | Servers | семантические токены (C8) |
| `Restart` | - | Need | поставлены грамматики: поток подсветки заново, тексты подсвечиваются снова (`restart_highlighting`, C23) |
| `Color` | `files: Vec<PathBuf>, from_tabs: bool` | Search, Nav | цвета кусков кода (C16, C10) |
| `FileColored` | `PathBuf, Arc<Colors>` | поток цветов файлов (свой, запущен на `Color`) | ответ на `Color` -> `SearchMsg::Colored`, `PopupMsg::Recolor` |
| `Moved` | `PathBuf` | старый путь до `Fact::Moved` (Т6б) | файл ушёл с пути: известное о нём забыто (issues И103) |

Пишет: `SearchMsg::Colored`, `PopupMsg::Recolor` (служба), `NoticeMsg::Fail`. Фактов не пишет. Адресаты (К14): Search - 1.
Слушает: `Opened`, `Edited`, `Closed`, `Moved`, `Resynced` (копии текстов, 3.10: сверка без событийных реакций), `Configured` (`languages` - язык копий заново), `Reset`.
