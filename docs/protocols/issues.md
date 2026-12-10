# Проблемы модели: сводка трёх групп и решения

Источники: `issues-g1.md` (g1-N), `issues-g2.md` (g2-N), `issues-g3.md` (g3-N). Решения внесены в `plan.md` (3, 3.11, 4, 6, 7), протоколы и `msg-*.md`; заморозка - `plan.md` 3.11, сверка - `check_protocols.py`.

## Ключевые узлы

**И1. Службы и К14** (g1-7б, g2-4а, g3-1, g3-8).
Служба - компонент, который ничего не начинает сам: у неё 0 исходящих сообщений, кроме ответов `Msg::answer(asker, Answer)` тому, кто спросил, и фактов она не пишет. Службы: `Busy`, `Notice`, `Menu`, `Modal`, `Board`. Сообщения к службе не считаются адресатами отправителя (К14).
- `Menu`: меню действий отвечало `KeymapMsg::Act` - это исходящее. Решение: меню действий показывает спрашивающий с `asker: Asker { part: Keymap, .. }`; выбор - ответ `Answer::Act { act, context }` (`KeymapMsg::Answered`), `Keymap` шлёт по своей таблице, как от клавиши (один путь на действие). Ответ `Act` самодостаточен (Р1): `Keymap` не ждёт, билет не проверяет.
- `Modal`: `ModalMsg -> MenuMsg::Close` при открытии окошка - исходящее. Решение: убрано; меню остаётся под окошком (слой `Modal` выше `Menu`, ввод идёт окошку). Меняется: меню, открытое до окошка, видно под ним до закрытия окошка (раздел 7 плана).
- `Board`: объявление "скопировано" (`NoticeMsg`) - исходящее. Решение: `Board` отвечает `Copied`/`Refused`, строку статуса пишет спрашивающий; копирование с объявлением - всегда с `asker`.
- `Menu` просил цвета кусков у `Parse` - исходящее. Решение: цвета мест просит `Nav` (И16).
- `Busy`, `Notice` исходящих нет.
Причина: исключение из предела без определения - лазейка для координатора; определение проверяют `check_protocols.py` и `pepe-arch` (К14). `Finder` - не служба (строка ввода - его состояние с логикой), его считают адресатом.

**И2. Общий ответ по `Asker` и замороженный `Answer`** (g1-7а, g2-11, g3-2).
Принято: нейтральный модуль `app/ask.rs` - `Ticket`, `Asker { part, ticket }`, `Answer`; `Msg::answer(asker, Answer)` генерирует `components!` (вариант `Answered(Ticket, Answer)` у каждого). Отвечать по `Asker` может любой компонент на любой вопрос (Р3), ответ вне предела К14. Список вариантов `Answer` заморожен рядом с `Fact` (К12, `plan.md` 3.11). Убраны: `Answer::DocsShown` (И14), `Answer::Present` как отдельный вариант (это `Need(Present)`). Добавлен `Answer::Act` (И1). `Pasted` - одна форма `{ text: Option<String>, line: bool }`.
Причина: без заморозки `Answer` - вторая шина без надзора.

**И3. Слои ввода: `Layer`, а не `Context`; как `Keymap` узнаёт "взял ли клавишу"** (g1-8, g2-10, g3-6, g3-15).
Принято: `Part::layer() -> Option<Layer>`, `Layer` - замороженное перечисление слоёв компонентов (3.11), у каждого - контекст поиска сочетания `pepe_ui::keys::Context` (`Carets`, `Search`, `Signature`, `Overloads` -> `Editor`; `Keys`, `KeysRecording` -> `Settings`; `Permit` - свои `Fixed`-действия). Множество активных слоёв цикл кладёт во вход `KeymapMsg::Key`, `MouseMsg::{Press, Moved, Wheel}` (`layers: Layers`, Р1; не поле `Cx`). "Взял ли" решает статическая таблица `dispatch.rs`: строка есть у верхнего слоя - взято, нет - клавиша идёт следующему активному слою, до `Editor`. Список дополнения не держит буквы и Backspace (идут в текст, `Hints` фильтрует по `Caret.cause: Typed`); запись сочетания (`KeysRecording`) берёт всё. `KeymapMsg::Pass` и `Layer { takes }` отклонены: обратный вопрос компоненту - круг через стек на каждую клавишу. Имена слоёв в протоколах сведены: `Settings`/`Config` -> `Setup`, `Session` -> `Welcome`, `FileOps` -> `Question`. Кнопки-переключатели (`opened_now`) - по `layers` входа `Mouse`.

**И4. Геометрия прошлого кадра для `Mouse` и якоря всплывающего** (g2-6, g3-16, запрос g1 `Anchor::Caret`).
Принято: кадр оставляет в `Measure` карту попаданий и сетку текста показанных панелей и предпросмотра; `Cx.measure.hits()` - зона и цель, `Cx.measure.locate(at) -> Option<(Place, Cursor)>` - место текста без `Editor`; знаки у строк - отдельные цели карты. Методы `Measure` заморожены (3.11). Якорь всплывающего - `MenuView.at: Anchor`, `Anchor = Point(f64, f64) | Text(Cursor) | Encoding`; точку `Text`/`Encoding` считает кадр (`frame::derive`, Р4). Запрос g1 `Anchor::Caret(Cursor)` - это `Text(Cursor)`.
Причина: иначе `Mouse` шлёт `at` в `Tabs`, и `Pointer` частям `Lang` шлёт `Tabs` (+3 адресата у `Tabs`).

**И5. Ряды вкладок - у `Tabs`** (g1-1). Принято. `Layout` хранит ширину панели файлов (и для восстановления), ширину колонки авторов, долю предпросмотра, масштаб, есть ли проект; ряды считает и хранит `Tabs` (на `Frame` по `Cx.measure`), `derive::geometry` берёт число рядов из `tabs::view`. Причина: у `Layout` - петля `Tabs -> Layout -> Laid -> Tabs` каждый кадр.

**И6. Ревизия только растёт; перечитанный текст** (g1-5). Принято: `Editor::reload` и `replace_text` (`pepe_core`) берут новый номер ревизии из глобального счётчика в момент применения, а не чтения. Правка `pepe_core` - отдельный первый коммит Т4б (первый `Reload { force: true }`), с тестом "ревизия после `reload` больше прежней". После перечитывания `Tabs` пишет `Edited` с пустым `changes` (разрыв), `Doc.dirty = false`. Отдельного `Saved` после перечитывания нет (запрос g2: `Config`/`Vcs` реагируют на разрыв).

**И7. Одна очередь записей у `FileOps`** (g1-4, g2-15). Принято: все записи файлов - задания очереди `FileOps` (`Write` от `Tabs`, `WriteSettings` от `Config`), пишет по одному; поток записи и ожидание его при выходе - у `FileOps`. `Config` (Т15а, волна A) раньше очереди (Т4а): до Т4а `Config` пишет своим потоком, взаимное исключение с записью вкладок - мост `// мост: Т4а`. Причина: взаимное исключение через чужое состояние в `Busy` - скрытая шина.

**И8. Предпросмотр справа целиком у `Viewers`** (g3-5). Принято: разбор Markdown/таблицы/SVG по снимку из `Opened`/`Edited`, `Previewed`, масштаб, выделение, щелчки - у `Viewers`; `Parse` о предпросмотре не знает (`ask_preview`/`previewed` - Т16в). Причина: иначе колесо и кнопки масштаба - функция над двумя компонентами.

**И9. `Setup` - владелец и адресаты** (g2-1, g2-3, g2-4).
Принято: `Setup` (экран настроек и вкладка "Клавиши") - компонент Г2, строка Г2 в 5.3. Адресаты: `Config`, `Need`, `Finder` (поле GitLab) = 3; `Modal`, `Board` - службы (И1). Копия итога проверки окружения (g2-3): вариант (б) - раздел "Окружение" читает кадр из `need::view`, клавиши и щелчки раздела `Setup` пересылает `NeedMsg::Row`; `SetupMsg::Surveyed` удалён, правило копий 3.5 не расширяется. Причина: вариант (а) - копия чужого итога без `(path, revision)`, ровно то, что 3.5 запрещает.

**И10. `Need` выделяется в Т7б** (g2-2, g2-17). Принято: Т7б выделяет `Need` (нехватки и итог проверки окружения) из `Chrome`; Т24б делит остаток на `Menu`, `Modal`, `Setup`. Грамматика: на `Opened` без грамматики спрашивает `Need`, после установки - `ParseMsg::Restart`.

**И11. Авторы строк и изменённые строки - у `Vcs`** (g2-5). Принято: `Vcs` держит копии `(path, revision, dirty)` и сам сдвигает свои строки по `Edited.changes`; связь `Vcs -> Lang` исчезает. C8: держатель авторов - `Vcs`.

**И12. Точка "перед выходом"** (g1-11). Решение другое: седьмого метода `Part` нет. `Effect::Spawn(name, Job, Keep)`, `Keep = Detach | JoinOnExit`; `WindowOp::Exit` исполняется после стека события, исполнитель ждёт потоки `JoinOnExit` (с нынешним пределом ожидания). `Guard` перед выходом шлёт `SessionMsg::Exit` (запись сеанса - поток `JoinOnExit`); поток записи файлов у `FileOps` - тоже `JoinOnExit`. Причина: `on_exit` - ещё один метод у всех 27 компонентов ради двух; вариантов `Effect` по-прежнему 6.

**И13. Производное кадра в `Geometry`** (g1-9). Принято: `Geometry.caret_drawn`, `Geometry.bar_held` (3.11). Это производное в `Cx`, не рассылка. Поля `Geometry` заморожены: `scale`, `panel`, `pane`, `strips`, `preview`, `title`, `caret_drawn`, `bar_held`.

**И14. Поля фактов** (g1-2, g1-3, g1-13, g2-8, g2-13, запрос g2 `Caret.cause`, g3-3а). Принято поимённо (3.11): `Closed.placement: Option<Placement>`, `Doc.dirty`, `Doc.encoding`, `Saved { path, state, clean }`, `Shown { path, other }`, `Caret.cause: Typed(Option<Arc<str>>) | Command | Pointer | Scroll`, `Caret.peek`, `Acted { input: Key | Button | Wheel | Move }`. Всё - состояние отправителя в момент факта (3.2). `HintsMsg::DocsShown` и `Answer::DocsShown` удалены: пункты докблоков в меню текста - `derive::available` (Р4), выбор - `Act` через `Keymap` (иначе ребро `Tabs -> Hints`).

## Остальное

**И15. Функции не своих цепочек** (g1-6). Принято: `reread_view` -> Т16б (C30), `sync` -> Т5 (C6); `assign.py`, `appendix.md` пересчитаны (Т2а 76, Т4б 148, Т5 163, Т16б 276 строк).

**И16. Строки мест и цвета** (g3-10). Принято: ответ потока строк мест - `NavMsg::PlaceLines`; `Nav` шлёт `MenuMsg::Reload { asker, rows }` и `ParseMsg::Color { files, from_tabs: true }`. `MenuMsg::PlaceLines` удалён.

**И17. Перечитать вид не текста** (g3-3б, ответ Г1 на C6). Решение другое: `ViewersMsg::Reread` удалён. `Viewers` сам перечитывает вид на `Fact::DiskChanged` по своим путям и на `Answer::Need(Installed)`. Причина: `Tabs -> Viewers` - пятый адресат `Tabs`, `FileOps -> Viewers` - пятый у `FileOps`; держатель вида сам видит факт. Меняется: вид перечитывается на любое событие диска по его пути, без сверки отметки (лишнее чтение, не видно).

**И18. `Mouse` и факты** (g1-10). Принято: `Mouse` принимает `Configured`, `Reset`, `Drawn`, а также `Shown`, `Caret`, `Edited` - только для сброса своих нажатий и протяжки; шлёт только из `dispatch.rs`. Входы `Keymap`: цикл (`Key`), `Mouse` (`Act`: кнопки назад/вперёд), ответ `Act` по `Asker` (И1).

**И19. Порядок на `ProjectClosing`** (g1-12). Принято предложение Г2: `Diag`, снимая свои проверки, сам сводит замечания; сведение после остановки сервера приходит позже (`DiagMsg::ServerGone`), итог один. Проверка - сценарий C19 в двух порядках.

**И20. `PaintOp`** (g2-9, g3-9). Принято: `PaintOp = Settings(Arc<Settings>) | Fonts(FontBase) | Favicon(Picture) | Hover(Target)`, заморожен (3.11). Тему, подписи клавиш, размер кода `Painter` получает только от `Config` (`PaintOp::Settings`); `Layout` `PaintOp` не шлёт. Ответы потоков `Fonts`/`Favicon` принимает `Config` (`ConfigMsg::{Fonts, Favicon}`). `PaintOp::ForgetRows`, `Keys`, `CodeZoom` не нужны: `Painter` забывает строки по `Settings`/кадру, подписи - из `Settings`.

**И21. Несимметрия ответов `Servers`** (g2-12). Отклонено как проблема: `ParseMsg::Tokens` адресно, у `Servers` 4 адресата (`Need`, `Diag`, `Nav`, `Parse`) - в пределе.

**И22. Сброс `Config`** (g2-14). Принято: контракт `Config::reset_after_panic` - `Arc<Settings>` сохраняется, файл перечитывается потоком и применяется заново; проверка в К10.

**И23. Флаги `Mouse` по чужим слоям** (g2-7). Принято: `calm`, `held`, `over_text` - Р1 от `Mouse` по карте попаданий и `layers`; проверить в Т21в, при расхождении - `derive::available`.

**И24. Сверка стенограммы чата** (g3-4). Принято: `TabsMsg::Live { path, live }` от `Talk`, на `Reset(Talk)` `Tabs` снимает метки.

**И25. Слой разрешения Claude** (g3-6). Принято: `Layer::Permit` у `Talk` (И3).

**И26. Кнопки-переключатели строки статуса** (g3-11). Принято: "нажата" - производное (Р4, вид оверлея в `view` владельца); `forget_opener` удаляется. Закрытие экрана настроек кнопкой - `SetupMsg::Close` от `Mouse`.

**И27. Счёт нажатий** (g3-12). Принято: считает `Mouse`, `clicks` - в сообщении (Р1).

**И28. Протяжки** (g3-13). Принято: `Mouse.drag: Option<Drag>` - единственный признак, владелец получает шаги; флаги `tab_drag`, `moving`, `tree_dragging` уходят в `Mouse.drag`.

**И29. Множество открытых путей** (g3-14). Принято: в 3.5 разрешённая копия (в) - множество открытых путей из `Opened`/`Closed`/`Moved`.

**И30. Переметка `Lang`** (g2-16). Сделано: в протоколах и `msg-*.md` компонент `Lang` заменён на `Parse` (разбор, подсветка, токены, цвета), `Diag` (замечания, проверки), `Hints` (подсказки, докблоки, дополнение, крошки), `Nav` (переходы, иерархия, места). `Lang` остаётся только как имя нынешнего кода (`Lang::follow`, `self.lang`) и в мостах до Т24а.

**И31. `Tabs` на пределе** (g1-7). Итог после И1, И14, И17: адресаты `Tabs` - `History`, `FileOps`, `Guard`, `Files` (`ShowInTree` из меню вкладки) = 4; `Modal`, `Menu`, `Board`, `Busy`, `Notice` - службы; `Session` - ответы по `Asker`. `Files` уходит из дерева на `Fact::Shown`, место закрытого - `Closed.placement`.

**И32. Видимые отличия** (g3-7 и строки "меняется" всех протоколов) - вопрос 6 раздела 7 плана.

## Ответ на ревью 2 (`review2.md`)

Решения - plan.md "Ответ на ревью 2", 1.2, 3.2-3.5, 3.10-3.12, 4, 4.1. Записи И1, И2, И18, И31 заменены записями ниже там, где расходятся.

**И33. Билет - тип, меню действий - ввод** (Б1, Н5). `fx.ask::<A>() -> (Ticket, Asker<A>)`, поля приватны (`app/ask.rs`), `Asker<A>` не `Clone`, поле `Asker<A>` - только в `<A>Msg`; ответ - `fx.answer(&Asker<Self>, Self::Answer)`: ответить может только спрошенный и только своим типом ответа. `Answer` - союз `type Answer` отвечающих (`Answer::Popup(PopupAnswer::..)`), пара вопрос-ответ связана типом. Меню действий - `PopupMsg::Offer { menu, acts, context }` без спрашивающего; выбор - `KeymapMsg::Act` от `Popup` (замороженный "Вход действий" вместе с `Mouse`); `Answer::Act`, `asker: Keymap`, `asker: None`, `Option<Asker>` удалены. `Keymap`/`Mouse` не спрашивают, `Answered` у них нет. Отменяет часть И1 (меню действий) и И2 ("отвечать может любой").
Причина: собранный руками `Asker` делал `Answered` каналом от любого к любому; "ответ" меню действий был ребром `Menu -> Keymap` под другим именем.

**И34. Поток пишет только породившему** (Б2). `fx.background(name, job: FnOnce() -> C::Msg, lost: C::Msg)`, `fx.stream(.., Reply<C>)`. C1: отметка диска до чтения едет в `TextsMsg::Loaded { read: Ok((buffer, stamp)) }`, дальше `FileOpsMsg::Stamp` от `Texts`; вид не текста `Viewers` читает своим потоком на `Opened`; `FileOpsMsg::StampRead`, `ViewersMsg::<вид прочитан>` и `Fact::Closed` о неоткрытом файле удалены. `Effect::Spawn` несёт замыкание `Job` - единственное поимённое исключение К13 (`Effect` компонентам не доставляется и вне `app/` не строится).

**И35. Паника: поток, владелец, держатель, момент** (Б3). plan.md 3.10: `lost` у каждого потока; сброс - `reset_after_panic` (без эффектов), `Fact::Reset(p)` (снять обязательства перед `p` и билеты, выданные `p`), повтор фактов состояния (`Resynced`, `Shown`, `Configured`, `Laid`, `ProjectOpened`) - всем, если упал владелец, только `p`, если держатель; `Reset` и повтор - на вершину стека, а внутри рассылки - после доставки всем и до накопленных следствий, несколько `Reset` - в порядке `Part`. Новый факт `Resynced(TextsState)` вместо повтора `Opened` (у `Opened` событийные реакции). "Команда не применена" не обещается.

**И36. Трасса - дерево, сравнение точное** (Б4). plan.md 3.12: записи `to/fact/spawn/reply/panic/window/paint/legacy/deadline` (срок - И43), дети факта - группы по получателю без порядка между ними; сравнение - всё дерево для названной обстановки; два порядка - равные деревья, сводка `Debug`, эффекты окна мультимножеством; протокол - целевая трасса, сценарий - нынешняя с `legacy("имя")`, храповик `legacy(`. Исправлены трассы C1, C10, C37 (обстановка, вложенность, `reply` владельцу, `Popup`, `Mouse` слушает `PointerLeft`).

**И37. Заморозка вглубь** (Б5). plan.md 3.11, блоки ```frozen и ```types: поимённо до листьев - `Fact` с владельцами, ответы отвечающих, `Effect`, `Audience`, `Keep`, `WindowOp` (8), `PaintOp`, `Cx`, `Geometry` (без `bar_held`), `Screen`, `Split` (только хранимое), сигнатуры `Measure` (`hits`/`locate` - только `Mouse`), `DiskEventBatch` (как в коде: `stamps` нет - отметки у `FileOps`, `Recheck` на `DiskChanged` и `Focused(true)` шлёт `FileOps`), `SettingsDiff` (8 флагов, без `problem`), `Placement`, `Hit`, `RowTarget`, `ServersAnswer`, `Why`, `PlacesQuery`, `FixesQuery`, `WordSpan`; листья - непрозрачные списком или `код bebc3d6 <путь>`. `Dismissed { replaced }` нет: замену дополнения решает спрашивающий по своему новому билету. `PaintOp::ForgetRows` нет (И20).

**И38. `Tabs` = `Texts` + `Panes`** (Б6). `Texts` - тексты (открытие, правка, курсоры, прокрутка и перенос текста, подсказки в коде и докблоки, запись и сверка, кодировки, стенограммы), факты `Opened`, `Edited`, `Caret`, `Closed`, `OpenFailed`, `Saved`, `Resynced`; адресаты `History`, `FileOps`, `Guard`, `Panes`. `Panes` - раскладка основной области (панели и доля, вкладки и ряды, протяжка вкладки, что где показано, куда идут клавиши - редактор или дерево, закрыта ли область экраном настроек), факт `Shown { path, other, covered }`; адресаты `Texts`, `History`, `Files`. Варианты: `Texts` 40, `Panes` 13 (msg-texts.md, msg-panes.md; `TabsMsg::Docs` -> `TextsMsg::Blocks`, новые `TextsMsg::Close { paths }`, `PanesMsg::{Put, Focus, Cover}`). Оценка строк: `Texts` ~2 700 (нынешние файлы текста ~1 400 + перенос из `route/` ~1 300), `Panes` ~1 200 - в пределе К7 3 000; без деления ~3 900. Деление - Т1г, до Т1в. К19: вариантов `Msg` ≤ 40, отправителей ≤ 16.
Признак фокуса дерева переезжает из `Files` в `Panes` (`PanesMsg::Focus`): так `Texts` на `Open` отдаёт клавиши редактору в момент просьбы, как `focus(false)` в `go_to`, а показ прочитанного файла клавиши не трогает (компромисс C2 снят); экран настроек ставит `Cover(true)` - клавиши редактору, как `focus(false)` в `open_setup` (C21 снят), `Shown.covered` - отказ правки под экраном (п. 2.5 снят). `FilesMsg::{Focus, Blur}` удалены.

**И39. `Menu` + `Modal` = служба `Popup`** (компромисс C25). Окошко снимает открытое меню (его спрашивающему - `Dismissed`), второе окошко - первое: одно правило стопки внутри одной службы, ни у кого нет исходящих ради него. `MenuMsg::X` -> `PopupMsg::X`; `ModalMsg::{Ask, Close, Key, Press, HeadPress, HeadPull, Release}` -> `PopupMsg::{Ask, Dismiss(Ticket), ModalKey, ModalPress, HeadPress, HeadPull, Release}`; слои `Menu`, `Completion`, `Modal` - у `Popup`. Т24б делит остаток `Chrome` на `Popup` и `Setup`.

**И40. Остальные компромиссы.** C15: `Texts` при отказе `Apply` из-за "не правится" пишет `NoticeMsg::Show` с причиной (служба), при другой ревизии - молча (отправитель знал устаревшее). "Буфер занят": `BoardMsg::Copy` - всегда с `Asker<Board>`, спрашивающий пишет "скопировано"/"буфер занят"; вырезание применяется после `Copied` (в том же событии), при `Refused` - нет (данные не теряются). C30: таблица нажатий `Mouse` (C27) - упорядоченные строки ровно в порядке нынешней `overlay_press` (`pointer.rs:64-86`), строка закрытия меню мимо - "дальше" (как `menu_click -> false`), `preview_leave` - строка "любое не взятое нажатие"; отличия нет.

**И41. `pepe-arch` и протоколы в репозитории** (Б7). plan.md 4.1: `syn`-разбор (уже в `Cargo.lock`), алгоритм каждого К, отрицательные образцы `tools/arch/tests/fixtures/`, нейтральные модули списком (3.11). На Т0 `protocols/` -> `docs/protocols/`, `check_protocols.py` -> подкоманда `pepe-arch protocols`. К9 по задаче снят (давил на сжатие, ревью 2 раздел 3), итог ≤ 46 800 остаётся.

**И42. Список спрашивающего в строке `Finder` - по билету, не по `Asker`** (C17, C31; заявки Г2/Г3). `FinderMsg::Offer { to: Option<Ticket>, seq: u64, hits: Vec<Hit> }`: `Asker<Finder>` спрашивающий отдал в `Ask` (не `Clone`, 3.4), у него остался `Ticket`; `Finder` сверяет `to` с билетом своей строки и `seq` с последним `Typing.seq` - чужой или устаревший список отброшен. `None` - список в панели без строки (чаты, C31). Нового типа нет: `Ticket` и `Hit` в заморозке 3.11, `FinderMsg` не заморожен. Указания ниже (C17, msg-finder.md: `Asker<Finder>` в `Offer`) заменены этим.

**И43. Срок в трассе** (заявка Г2). plan.md 3.12: запись `deadline(A, "имя")` - срабатывание срока `A`, корень дерева, дети - эффекты `on_deadline`; имя отдаёт `next_deadline() -> Option<(Instant, &'static str)>` (1.2, 3.8). Срок только с `Redraw` или без эффектов записи не даёт (доезды, угасания, мигание - C21 шаг 18, C29 шаг 16, C11 шаг 9); эффект в корне без события (`spawn`, `window`, `paint`) - ошибка `check_protocols.py`. Применено: C11 (подсказка у слова), C13 (проверка по затиханию), C16 (набор поиска по проекту), C20 (запись сеанса), C8, C27, msg-fileops (имена сроков в строках).

**И44. Кто пишет `ProjectClosing`** (заявка Г3). `Files` - как `ProjectOpened` (3.11 "Факты Files"): закрытие старого корня и открытие нового - один обработчик `FilesMsg::OpenProject` (C19 шаг 4); `Session` фактов не пишет, корень держит копией.

## Правки протоколов по ответу на ревью 2 (правщикам)

Сделано механически (`split_r2.py`): `TabsMsg`/`to(.., Tabs, ..)` -> `Texts`/`Panes` по варианту, `fact(Tabs, "Shown")` -> `Panes`, прочие `Tabs` -> `Texts`; `MenuMsg`/`ModalMsg` -> `PopupMsg`; `reply(Поток, X, ..)` -> `reply(X, ..)`. Таблицы `msg-texts.md`, `msg-panes.md`, `msg-popup.md` новые, `msg-tabs/menu/modal.md` удалены; правлены `msg-keymap`, `msg-mouse`, `msg-board`, `msg-files`, `msg-fileops`, `msg-session`. Переписаны C1 (образец), трассы C10, C37. Остальное - правщикам; `python3 check_protocols.py` показывает каждую точку.

Во всех протоколах:
- трасса - вложенный список 3.12 с обстановкой; дети фактов - все реакции получателей в этой обстановке (не "главный путь");
- "Паника" - по 3.10: что снимают на `Reset`, какой повтор (`Resynced`/`Shown`/`Configured`/`Laid`/`ProjectOpened`), "команда не применена" не писать; `Texts повторяет Opened/Shown только X` -> "владельцы повторяют состояние только X";
- прочие `Texts` из механической замены, которые по смыслу `Panes` (вкладки, ряды, панели, показ, фокус), - заменить; "Рёбра К14" пересчитать по таблице;
- потоки в таблицах `msg-*.md`: "Кто шлёт: поток" - только поток самого компонента (проверить строки `Reload` у `Texts`, `Fonts`/`Favicon` у `Config`, `FileColored` у `Parse`, `Installed` у `Need`).

По цепочкам:
- C2: строка 5 (`Files` на `Shown` уходит из дерева) удалить - клавиши отдаёт `Texts`/`Keymap`/`Mouse` через `PanesMsg::Focus` в момент просьбы (И38); строка 4 - внутри `Panes`, `Effect::Paint(ForgetRows)` убрать; строка 6 - экран настроек закрывает `Panes` (`covered: false`) на `Switch`/`Put`; трасса деревом.
- C3: `Close` от `Keymap`/`Mouse` - `PanesMsg::Close(Closing)` -> `TextsMsg::Close { paths }` -> вопрос `PopupMsg::Ask` при правках -> `Fact::Closed` -> `Panes` убирает вкладку и показывает соседнюю (`Shown`); порядок `Closed` раньше `Shown` сохранить.
- C4: `StampRead` убрать (отметка записи - в ответе потока записи `FileOps`, он и владелец); меню кодировок - `PopupMsg::Show` от `Texts`.
- C5: `ForgetRows` убрать; вопрос о диске - `Texts` держит пути под своим вопросом (`questioned`), правка их отклоняется.
- C6: шаг 1 - `DiskEventBatch.tabs` - все изменённые пути без временных (`disk_changes.rs:138-161`), не "пути вкладок"; `stamps` в факт не добавлять - `TextsMsg::Recheck` с отметками шлёт `FileOps` (на `DiskChanged` и `Focused(true)`); шаг 2в - условие `Diag` (`foreign` пуст и нет `lost` - ничего, `disk.rs:96`).
- C7: `DirtyUnder` - ответ `TextsAnswer::Dirty`; `Clipped` - `FileOpsAnswer`.
- C8: отказ `Apply` - по 3.9 (`Texts`: вид файла, стенограмма, `questioned`, `Shown.covered`); при "не правится" - `NoticeMsg::Show`; "Паника" - частичное применение и `Resynced`.
- C10: таблица - `PopupMsg::Show`/`Reload { ticket, items }` от `Nav`, строки мест - ответ своего потока `NavMsg::PlaceLines`.
- C11: подсказки в коде - на `Caret` (видимые строки) или на `Frame`, одно место (ревью 2, п. 1.8 раздела Б8); `Redraw` из следствий `Frame` отбрасывается транзитивно (К17).
- C12: `Dismissed { replaced }` убрать - `Hints` сравнивает билет с последним своим вопросом дополнения; `MenuMsg` в прозе; `Caret { Typed }` -> `Caret.cause: Typed(..)`.
- C15: шаг 12 "Паника" - по 3.10; отказ замены в не правимой - `NoticeMsg::Show` (И40).
- C17: `asker: Option<Asker>` в `FinderMsg::Offer` -> `to: Option<Ticket>, seq` (И42); `FinderMsg::Close(Asker)` -> `Close(Ticket)`.
- C18: `Effect::Launch` -> `WindowOp::Launch`; `Answer::Dirty` - `TextsAnswer`.
- C19: `ForgetRows`, `Effect::SwitchProject` убрать (в столбец "Вместо"); `ProjectOpened` пишет `Files`; держатели идемпотентны по корню.
- C20: `SessionPart` -> `Part(Vec<u8>)` от `Texts`, `Panes`, `Files`, `Layout` (чья часть - по билету); `TextsMsg::Rescued` - заранее, по ответу потока поиска спасённого (3.5); `PanesMsg::{Keep, Resume}`.
- C21, C22: `FileOpsMsg::SettingsWritten` - не сообщение, а ответ `FileOpsAnswer::SettingsWritten` на `WriteSettings { asker }`; экран настроек - `PanesMsg::Cover`; вкладка "Клавиши": `PopupMsg::Ask` и `BoardMsg::Paste` шлёт `Setup` (не `Config`), в C25/C33 так же (Б8).
- C24: меню текста и дерева - `PopupMsg::Offer { acts, context }`, выбор - `to(Popup, Keymap, "Act")`; меню вкладки - `PanesMsg::TabMenu` -> `PopupMsg::Show` от `Panes`; `Rows`, `Answer::Act`, `asker: None`, `KeymapMsg::Answered`, `Dismissed { replaced }` убрать; `FilesMsg::Blur` -> `PanesMsg::Focus(Editor)` от `Mouse`; кто держит недоступные и скрытые пункты: `acts` строит владелец меню по своим данным (Р2) - скрытые пункты в `acts` не попадают; пункты докблоков "сырой/оформленный" `Texts` решает сам: какие блоки показаны оформленными, он знает из `TextsMsg::Blocks` (C11 шаг 22), `derive::docs_shown_raw` не нужен; `derive::available` - только серый вид в кадре, `Popup` ходит клавишами по всем строкам `acts`, выбор серого - сообщение уходит, отказывает владелец (Р2, ревью 2 п. 2.10).
- C25: `Popup` снимает меню при `Ask`; слой `Modal`; `ModalMsg::Close(Asker)` -> `PopupMsg::Dismiss(Ticket)`; `Question.paths_under` - в msg-popup.md есть.
- C26: `Answered(t, Act)` -> `KeymapMsg::Act` от `Popup`; `Fact::Edited { cause }` -> `Caret.cause`; слой `Drag`: Esc -> `MouseMsg::CancelDrag` (вариант добавить в msg-mouse.md), отмену владельцу шлёт `Mouse` (Б8, п. 2.6); порядок слоёв - единственная таблица C26.
- C27: `MouseMsg::{Left, Modifiers}` (строка 34) - факты `PointerLeft`/`Modifiers`; `FilesMsg::Blur` -> `PanesMsg::Focus`; строки - порядок `overlay_press` (И40), строка закрытия меню - "дальше"; слои `Finder`/`Settings` -> `Prompt`/`Setup`; строки 6, 24, 25 - порядок сообщений внутри строки явно; принимаемые факты `Mouse` - по msg-mouse.md.
- C28: `Geometry.{other_pane, page_rows, peek, line_px, halves}` - нет в заморозке: ряды и половины - `panes::view` (кадр) или `Cx.measure`; строки на страницу - `Texts` по `Cx.geometry.pane` и `Cx.measure.line_height`; при нужде нового поля `Geometry` - заявка мастеру строкой 3.11.
- C29: `Focus`/`Blur` у `Files` -> `PanesMsg::Focus` (И38); `ShowInTree` от `Panes`.
- C31, C33: `asker: Option<..>` -> всегда `Asker<Board>`; "скопировано"/"буфер занят" - спрашивающий (И40); вырезание после `Copied`.
- C36: `bar_held` убрать (захват полосы - `TextsMsg::Thumb`); `Hints` раскладывает докблоки на `Frame` по `Cx.geometry` - ряды `Panes` меняет на том же `Frame`: разложить в два шага или ряды на `Laid`/`Shown` (ревью 2, п. 2.11).
- C37: строки 6, 8 переписаны; `Acted` - только для событий с видом ввода (`Key`, `Button`, `Wheel`, `Move`), `PointerLeft` без `Acted` - решить и записать (трасса сейчас с `Acted`, как раньше).
- C38: `Effect::{ReloadProjectMenu, Launch}` - в столбец "Вместо"/`WindowOp::Launch`.
- msg-*.md, держащие копии текстов (`Blink`, `Config`, `Files`, `Finder`, `Guard`, `Need`, `Servers`, `Session`, `Talk`, `Vcs`, `Viewers`): слушать `Resynced` (3.10).
- msg-finder.md: `Offer { asker: Option<Asker> }` -> `to: Option<Ticket>, seq` (И42); `Setup` среди отправителей `Ask` (поле GitLab), иначе ответ `Finder -> Setup` без вопроса.
- msg-layout.md: `SessionPart` -> `PartAnswer::Part`; msg-config.md: `SettingsDiff.problem` нет (3.11).
- Б8 и раздел 2 ревью (кроме решённого здесь): отправители `PopupMsg::Close` (`Keymap`, `Mouse`, `Hints`); `lang::detect(path, &Cx.settings)` (без `len`) в C1, C8; C1 шаг 10 - "свёртки и прокрутку" (сделано в C1).

## Решения ревью 3 (`review3.md`, plan.md раздел 11)

**И45. `Disk` - открытые файлы против диска** (Б1). Отметки, слежка, своя запись и её очередь (тексты и настройки), сверка, вопросы о переменах, кодировки чтения и записи - компонент `Disk` (`files/disk`), не `FileOps` и не `Texts`. Сверка - по копии `(path, revision, snapshot, dirty, encoding)` у `Disk`; `Texts` принимает итоги `Reload { path, revision, buffer, force }`, `Saved { done, failed }`, `Hold { path, hold }`. `Write(Scope)` у `Texts`: снимок для записи - `Editor::snapshot` с номером состояния (закрывает склейку набора). Кодировка записи - `TextsMsg::Apply { Command::Encode }` от `Disk`. Факт `DiskChanged` - `Disk`; `Moved` - `FileOps`. Ответ `DiskAnswer::SettingsWritten`.

**И46. `Finder` -> `Prompt` + `Search`** (Б1). `Prompt` - строка ввода и списки, всё по вопросу (`Ask`, `List`), ответы `PromptAnswer::{Typing { text, with, seq }, Typed, Dismissed}`; `Offer { to: Ticket, seq, hits }` - только к строке с билетом. `Search` - поиск в файле, по проекту, файла по имени; строку спрашивает у `Prompt`. Поле замены - у `Prompt` (`ToggleReplace`, `Typing.with`), куда идут клавиши (поле или текст) - `PromptMsg::KeysTo { field }`. Кнопки окошка поиска - строками таблицы `Mouse` (C27 строка 4).

**И47. Вопросы о несохранённом - `Guard`** (Б1). `GuardMsg::Unsaved { paths }` от `Texts` (закрыть вкладки с правками), `GuardMsg::Close` (выход) - вопрос и исход у `Guard` по копии `Doc.dirty`; закрытие после записи (`closing`) - у `Guard` по `Written.done`. `TextsMsg::{DirtyUnder, LeaveProject, Quit}` и `TextsAnswer` нет: `FileOps`, `Vcs`, `Session` решают по своей копии `dirty`. Ответ `Texts` - `PartAnswer::Part`.

**И48. Состав входа `Texts`** (Б1). `Run` + `Apply` -> `Apply { on: Shown | At { path, revision }, command, scroll }`; `Cancel` -> `DropClean` (снимает и открытие с `how.peek`); `Trace` -> первый `Select { record: true }` строки поиска; `Peek` -> `Select { row }`; `DragScroll` -> `DragTo { edge }`; `Live` -> `DiskMsg::Live`; `CopyPath` -> `PanesMsg::CopyPath`.

**И49. Листья К19 и пределы** (Б1, раздел 4 plan.md). Лист - вариант плюс (листья - 1) за вложенное перечисление-команду (единственное поле или разные поля у вариантов, только во входе этого компонента, не `pepe_core`, не непрозрачное); `Answered` - по видам принимаемых ответов, строка `Answered` таблицы их перечисляет. Пределы - из принципа: листьев ≤ 38 (К8), адресатов ≤ 4 (мера задачи 6.1), входящие без предела. `Zone` - непрозрачен.

**И50. Ввод и `dispatch.rs`** (Б2, неблокирующее 3). Параметры функций `dispatch.rs`: `&Self`/части по `&`, `&Cx`, значения, ровно один `&mut Fx<Self>`. Несколько `.to` - список "Ввод несколько" (`Mouse::{outside_first, peek_press, tree_row_press, tab_close_press, sign_press, text_press, right_press}`). `PanelFiles` - `PanesMsg::PanelFiles` (Р2 у `Panes`), `FlipPanel` шлёт `Panes`.

**И51. Виды ответов и жизнь билета** (Б3). "Промежуточные": `Typing`, `Forget`, `Filter` (`fx.update`); "Любые": `Typed`; остальные - последние (`fx.answer`, `Asker` поглощён). Билет - до последнего ответа, своего снятия или `Reset(отвечающий)`; неизвестный билет - ошибка. Сообщения с билетом - только от спрашивающих.

**И52. Вид указателя** (раздел 4 ревью). `frame::derive::cursor(&Parts)` после стека каждого события; `WindowOp::Cursor` нет.

**И53. Временная вкладка после сбоя `Search`** (раздел 4 ревью). На `Reset(Search)` `Texts` закрывает тексты с меткой `peek` без правок и отменяет открытие с `how.peek`; метку снимает `Open` без `peek`.

**И54. Модули компонентов и места типов заморозки** (Т0, 4.1). План называет путь модуля не у всех компонентов. `frozen.rs` `MODULES`: где путь есть в плане или черновике `msg-*.md` - он (`Texts` -> `editor/texts`, `Panes` -> `editor/panes`, `History` -> `history`, `Session` -> `session`, `Guard` -> `guard`, `Layout` -> `layout`, `Files` -> `files`, `FileOps` -> `files/file_ops`, `Disk` -> `files/disk`, `Prompt` -> `search/prompt`, `Search` -> `search`, `Viewers` -> `viewers`, `Popup` -> `chrome/popup`, `Talk` -> `chat`, `Board` -> `editor/board`, `Mouse` -> `editor/pointer`, `Keymap` -> `keymap`, `Vcs` -> `vcs`); остальные - по нынешнему месту владельца: `Blink` -> `editor/blink`, `Busy` -> `chrome/busy`, `Notice` -> `chrome/notice`, `Servers` -> `lsp`, `Config` -> `config` (нейтральный `config/settings.rs` внутри), `Need` -> `chrome/need`, `Setup` -> `chrome/setup`, деление `Lang` (Т24а) - `lang/parse`, `lang/diag`, `lang/hints`, `lang/nav`. Файл модуля - самый длинный совпавший путь (нейтральный внутри компонента, как `search/fuzzy.rs`, - нейтральный). Места типов 3.11 (`PLACES`): `Fact`, `Effect`, `Audience`, `Keep`, `WindowOp`, `PaintOp`, `InputKind` - `app/effect.rs`; `Cx`, `Screen`, `Layer` - `app/component.rs`; `Geometry` - `frame/derive.rs`; `Measure`, `Place` - `app/measure.rs`; `Ticket`, `Asker`, `By`, `PartAnswer` - `app/ask.rs`; `Part`, `Answer` - `components!` в `app/parts.rs`; данные фактов и ответов - `msg.rs` их владельца (`Doc`, `Caret`, `CaretCause`, `TextsState`, `Placement` - `editor/texts`, `DiskEventBatch`, `DiskAnswer` - `files/disk`, `SettingsDiff` - `config`, `Split` - `layout`, `Hit`, `RowTarget`, `PromptAnswer` - `search/prompt`, `ServersAnswer`, `Why`, `PlacesQuery`, `FixesQuery`, `WordSpan` - `lsp`, ответы остальных - их модули); `код bebc3d6` - путь из заморозки. Смена пути - строка задания мастера.

**И55. Храповики Т0** (4.1, К18). Нарушение - (критерий, ключ: файл, модуль, поле `App`, компонент); `frozen.rs` `RATCHET` - нынешнее число по ключу, `COUNTS` - числа К1, К2, К5, К6, К16, `legacy(` в сценариях, строки `route/`+`requests.rs`+`event.rs` (только вниз) и К7, К10, К11, К12, К15, К17 (прогресс: только вверх). Сверка - равенство: сверх храповика - ошибка своего критерия, откат прогресса - ошибка своего критерия, "меньше храповика" и "больше прогресса" - ошибка К18 "сократи/подними" (задача правит число строкой задания). Без храповика действует предел раздела 4 (так работают образцы). `pepe-arch --ratchets` печатает нынешние таблицы.

**И56. Числа Т0 против плана** (раздел 4, по `syn`). К1 12 797 (у `lines.py` 12 836: он считает лишнюю пустую строку в конце каждого файла), строк `route/`+`requests.rs`+`event.rs` 10 498 (10 529, то же); К2 592 (593: `fn components` генерирует макрос, разбору его не видно); К9 42 423 (42 258: `lines.py` обрезал файл на первом `#[cfg(test)]` перед любой `{`, в том числе перед тестовой функцией посреди файла; правило 4.1 - только `mod .. {`); К5: сверх шести - 29 (`Redraw` и `Spawn` из шести есть); К8 - 25, как в плане; К15 - 898 обращений `app.<поле>` (913 у `grep`: в счёт не входят `parts`, `painter`, `window`, `fuse`; внутри макросов `assert!` и т.п. выражения разбираются); К6 - 1 041 нарушение по 89 ключам (файлы модулей компонентов и недостающие `msg.rs`); К7 - 67 непомеченных файлов, 14 из 29 `impl Component` на имена 3.11 (5 - на старые: `Chrome`, `Tabs`, `Lang`, `Finder`, `Fuse`).

**И57. Мелкие решения `pepe-arch`** (Т0). (а) `CELLS` (К7) - по коду: к списку плана добавлены `chat/mod.rs` (`OnceLock`) и `platform/linux/watch.rs` (`Mutex`), `infra/*` и `lsp/registry/*` - поимённо. (б) `Step` (`код bebc3d6`) несёт `TypeKey = (PathBuf, Cursor)` - перенесён тоже (`CODE`), иначе замыкание не до листьев. (в) Матрица К14/К19 в `ARCHITECTURE.md` сверяется, когда в нём есть метки `<!-- pepe-arch: матрицы -->` (вписывает `--write-matrix` по заданию мастера, до Т23 её нет). (г) Пометка приватности в `components!(..)`: поле `pub(crate) имя: Тип` - открыто, без `pub` - приватно (К15); список полей - ровно `Part` по порядку (К12). (д) Задача моста (К16): текущая - первая в `ORDER` (6.3 подряд) не из `DONE`; метка - строго позже текущей и не слита. (е) Сценарий цепочки - `scenarios/c<N>.rs`. (ж) Файл, где только `mod x;`, - не модуль с кодом (К7 не требует ему владельца); `pub(crate) mod msg;`/`view` - двери модуля (К6). (з) К13: корни - ещё и типы ответов 3.11 на своих местах (до `type Answer`), `Part`/`Answer` от `components!` не разрешаются разбором и допустимы; лишние варианты `Effect` считает К5, не К12. (и) К10, К7 относятся к любому `impl Component for <имя 3.11>`, в том числе к нынешним компонентам (через храповик). (к) `impl App` вне `app/` - ошибка К2 (правило бывшего `owners.py`). (л) `appendix.md` (функции по задачам, проверка 2 протоколов) переехал в `docs/protocols/` вместе с протоколами.
