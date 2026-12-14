# Texts: сообщения и факты (черновик `editor/texts/msg.rs`, хозяин - Г1)

Компонент: открытые тексты - чтение файла при открытии, правка, курсоры и выделение, прокрутка и перенос внутри текста, строки подсказок в коде и докблоков в раскладке текста, место в сеансе. Вкладки, панели и куда идут клавиши - `Panes` (msg-panes.md). Диск (сверка, вопросы, кодировки, очередь записи) - `Disk` (msg-disk.md): `Texts` принимает от него только итоги - прочитанное (`Reload`), записанное (`Saved`), путь под вопросом (`Hold`). Вопросы о несохранённом (закрыть, выйти, сменить проект) - `Guard` (msg-guard.md) по копиям `Doc.dirty`. Деление `Tabs` - plan.md "Ответ на ревью 2", Б6; диск и вопросы - "Ответ на ревью 3", Б1.

Типы данных: `Aim { start: Cursor, end: Option<Cursor>, utf16: bool, center: bool }`; `How { aside, record, skip_history, peek: bool, template: Option<String> }` (по умолчанию `record: true`, остальное ложь/`None`).
Перечисления входа: `Exchange = Copy | Cut | Paste` (C33; единственное поле `Exchange` - три команды); `On = Shown | Peek | At { path: PathBuf, revision: u64 }` (кому команда `Apply`; `Peek` - показанному в области предпросмотра поиска по проекту: строки и ширина области - `Cx.measure.peek_area` у `Texts`, И97); `ScrollAfter = Stay | Reveal | Glide(f64)` (код `editor/commands.rs`; считается как команда: разные поля у вариантов); `Edge { at: (f64, f64), seconds: f64 }` (шаг протяжки у края, C27 шаг 32).

Слои (`layers()`): `Opening` (файл читается - клавиши правки ждут), `Carets` (несколько курсоров), `Editor` (показанный текст; низ стека).

## Сообщения

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Open` | `path: PathBuf, at: Option<Aim>, how: How` | Files, Search, Nav, History, Session, Talk, Config, Mouse (журнал), FileOps (созданный), Vcs (список изменённых файлов, C18) | C1, C2, C34, C18 |
| `Loaded` | `path: PathBuf, read: Result<(Buffer, Option<Stamp>), String>` (отметка диска до чтения - здесь, дальше `DiskMsg::Stamp`; отказ потока - `Err(ReadFailed)`, Б3) | поток чтения (свой) | C1 |
| `Place` | `path, revision: u64, placement: Placement` | Session | C1 |
| `Rescued` | `path, text: String` (открыт - заменить; читается или будет открыт - держать до `Loaded`, 3.5) | Session | C20 |
| `Close` | `paths: Vec<PathBuf>` (вкладки решил `Panes`; без правок - `Closed`, показанные последними; с правками - `GuardMsg::Unsaved { paths }`) | Panes | C3 |
| `Drop` | `Vec<PathBuf>` (без вопроса: файлы удалены, ответ "не сохранять", записанные ждавшие закрытия, "закрыть вкладку" вопроса о диске) | FileOps, Guard, Disk | C3, C4, C5, C7 |
| `DropClean` | `under: PathBuf` (тексты без правок с путём `under` или под ним закрываются; открытие с `how.peek` этого пути, ещё не прочитанное, отменяется - запись `opening` снята, ответ потока отброшен) | Search, FileOps | C1, C3, C7, C16 |
| `Apply` | `on: On, command: Command, scroll: ScrollAfter` (команда редактора; `Shown` - показанному тексту, ввод; `At` - по ревизии: другая ревизия - молча; не правится - `NoticeMsg::Show` с причиной) | Keymap, Mouse, Hints (дополнение), Diag (исправление), Search, Talk, Disk (`Command::Encode` - кодировка записи) | C4, C8, C15, C16, C26, C27, C33 |
| `Select` | `path, revision: u64, from: Cursor, to: Option<Cursor>, center: bool, record: bool, row: Option<usize>` (отказ: другая ревизия или путь не показанного; `row` - строка выделения встаёт на эту строку области, сдвиг влево 0: предпросмотр поиска по проекту) | Search, Diag, Hints, Nav, Vcs | C8, C15, C16, C1 |
| `Append` | `path, text: String` (стенограмма) | Talk | C31 |
| `Exchange` | `Exchange` | Keymap (клавиша; пункт меню текста - `KeymapMsg::Act` от `Popup`) | C33 |
| `Write` | `Scope` (снимки текстов с правками из `scope` - `Editor::snapshot` и номер состояния -> `DiskMsg::Write`) | Guard | C4 |
| `Saved` | `Vec<(PathBuf, u64)>` (записанные - `Command::Saved(state)`, `Fact::Saved`; отказы сюда не идут: вопрос о диске и знак вне кодировки - у `Disk`) | Disk | C4 |
| `Reload` | `path, revision: u64, buffer: Buffer, force: bool` (прочитанное с диска заменяет текст: `!force` и ревизия другая - отброшено; `Command::Reload`, `Fact::Edited` с пустым `changes`) | Disk | C5, C6 |
| `Hold` | `path, hold: bool, by: By` (путь под вопросом о диске: правка отклоняется, как `editable()`; снимает `Disk` ответом на вопрос, `Reload`, записью; `by` - обязательство перед `Disk`, снимается на его `Reset`) | Disk | C4, C5, C6 |
| `Keep` | `asker: Asker<Texts>` -> ответ `PartAnswer::Part(Vec<u8>)` | Session | C20 |
| `Resume` | `TextsResume { tabs, sides, shown, other, share, encodings, wraps }` (окно пустое - раскладку панелей `PanesMsg::Resume`) | Session | C20 |
| `Slide` | `path, columns: f64` (сдвиг текста вбок) | Mouse | C28 |
| `Wrap` | - (перенос показанного текста) | Keymap (клавиша и пункт меню) | C35 |
| `Press` | `place: Place, at: Cursor, clicks: usize, mods: Mods` (место по `Cx.measure.locate` у `Mouse`; у второго нажатия - символ под указателем; Alt - курсор добавлен или убран, 2 - слово, 3 - строка, Shift - выделение; `Fact::Caret` с `CaretCause::Pointer`) | Mouse | C27, C16 |
| `DragTo` | `place: Place, at: Cursor, edge: Option<Edge>` (шаг протяжки выделения: конец выделения в `at`, `Fact::Caret` с `CaretCause::Pointer`; `edge` - указатель за краем: сначала прокрутка вниз и вбок, скорость по расстоянию от точки `Edge.at` (от левого верха области) до края текста, путь - скорость x `Edge.seconds`) | Mouse | C27, C16 |
| `Thumb` | `y: f64, grab: bool` (ползунок показанного текста, `y` - от верха области; `grab` - первый раз ползунок взят: место хвата - в месте нажатия, мимо ползунка - серединой, полоса видна; затем едет за указателем, доезд стоит; `false` - отпущен; на `Reset(Mouse)` и смену показанного - отпущен) | Mouse | C27 |
| `Wheel` | `pane, wheel: WheelInput, ctrl: bool` | Mouse | C27 |
| `ContextMenu` | `at, pointed: Option<Cursor>` (`pointed` - место текста под указателем по `Cx.measure.locate`, только у `Mouse`; одинокий курсор без выделения встаёт туда; пункт вида докблоков - по своим данным из `Blocks`) -> `PopupMsg::Offer { acts, context: Editor }` (меню действий, без вопроса) | Mouse | C24 |
| `Inlays` | `path, revision: u64, list: Vec<Inlay>` | Hints | C11 |
| `Blocks` | `path, revision: u64, blocks: Arc<Vec<DocBlock>>, shape: Lay { start: bool } \| Toggle(usize) \| Raw(bool)` (три команды: разложить, переключить блок, все сырые/оформленные - вид блока это свёртка редактора, `Fold`/`Tall`, состояние `Texts`; `DocBlock` - блок `pepe_ui` с разметкой: высоту блока считает отрисовка по тексту блока; блок под курсором - по курсору своего редактора, ширина области - `Cx.geometry`; имя `Docs` занято типом `Doc`) | Hints | C11 |
| `Answered` | `Ticket, Answer` (`Copied`, `Pasted`, `Refused` - Board, C33; генерирует `components!`) | Board | C33 |

В протоколах `TextsMsg::Apply { path, revision, .. }` - краткая запись `Apply { on: At { path, revision }, .. }`.
Ответы `Texts` (по `Asker<Texts>`): `PartAnswer::Part(Vec<u8>)` - последний.

## Факты (пишет только `Texts`)

- `Opened(Doc)`, `Edited { doc, changes }` (пустой `changes` - разрыв), `Caret(Caret)`, `Closed { path, dir_still_open, placement }`, `OpenFailed(PathBuf)`, `Saved { path, state, clean }` - поля - plan.md 3.11.
- `Resynced(TextsState)` - повтор состояния (3.10): `TextsState { docs: Arc<[Doc]>, caret: Option<Caret> }`; после своего сброса - всем, после сброса держателя - только ему; держатели сверяют копии без событийных реакций.
- `Caret` пишется при смене любого его поля - курсор, выделение, видимые строки показанного и другой панели (`other_visible`; прокрутка, доезд, перенос на `Frame`, добавленное `Append` с прокруткой за концом: `cause: Scroll`; подсказки в коде `Hints` спрашивает только на `Caret`, C11 шаг 16) - и при смене показанного (`Shown` с другим путём): курсор нового показанного, `cause: Command`; показанного нет - `Caret` не пишется.
- `Moved(from, to)` у `Texts`: путь текста сменён, затем `Fact::Edited` с пустым `changes` (новый `Doc`: `language`/`supported` по новому пути, `lang::detect`) - держатели берут язык нового пути без своего `detect` (ревью 3, неблокирующее 7).

## Адресаты (К14)

`History` (`Left`), `Disk` (`Write`, `Stamp`), `Guard` (`Save`, `Unsaved`), `Panes` (`Put`, `Focus`) - 4; службы: `Busy`, `Notice`, `Popup` (`Offer` - меню действий), `Board`. Ответы по `Asker<Texts>`: `Session`.
Держит копию `Shown` от `Panes` (показанный путь, другая панель, `covered`) и пути под вопросом `Disk` (`Hold`) - правка отклоняется (вместе с `covered`, видом файла и стенограммой - нынешний `editable()`, 3.9).
Слушает: `Shown` (копия; смена пути - доезд стоп, `Caret` нового), `Moved` (путь текста, затем правка с разрывом - новый `Doc`), `ProjectClosing` (все тексты закрываются, факт о каждом), `Configured` (перенос по умолчанию, кодировки), `Frame` (перенос, доезд прокрутки), `Reset(p)` (билеты, выданные `p`: вставка `Board`; `Reset(Search)` - тексты с меткой `peek` без правок закрываются, как `DropClean`, и открытие с `how.peek` отменяется; `Reset(Disk)` - все `Hold` с `by` от `Disk` сняты).
