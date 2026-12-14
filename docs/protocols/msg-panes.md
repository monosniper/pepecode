# Panes: сообщения и факты (черновик `editor/panes/msg.rs`, хозяин - Г1)

Компонент: раскладка основной области окна - одна или две панели редактора и доля между ними, вкладки каждой панели (порядок, ряды, прокрутка полосы, протяжка вкладки), какая вкладка показана в какой панели, куда идут клавиши (редактор или дерево), закрыта ли область экраном настроек. Тексты - `Texts` (msg-texts.md). Деление `Tabs` - plan.md "Ответ на ревью 2", Б6.

Типы данных: `Pick = Path(PathBuf) | Cycle(isize) | Pane(Option<bool>)`; `Closing = Active | Tab(PathBuf) | Pane | Menu { path, action: CloseAction } | Shown(CloseAction)` (`Shown` - пункт меню о показанной с клавишами: `TabsCloseOthers`/`TabsCloseRight` от `Keymap`, путь знает `Panes`); `TabDragStep = Pull { at: (f64, f64), from: (f64, f64), spot: (f32, f32) } | Drop | Cancel` (`from` - место нажатия, `spot` - угол вкладки при нажатии по карте `Mouse`); `Keys = Editor | Tree`; `PanesResume { tabs, sides, shown, other, share }`.

Слои (`layers()`): `Tree` (клавиши у дерева и панель файлов видна), `Setup` (область закрыта экраном настроек). Набор, а не один слой (plan.md 1.2, `layers() -> Layers`).

## Сообщения

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Switch` | `pick: Pick, record: bool` (выбор пользователя: клавиши уходят редактору, `covered` снят) | Keymap, Mouse | C2 |
| `Put` | `path: PathBuf, aside: bool, peek: bool, show: bool, record: bool, settled: bool` (новая вкладка при раскладке прошлого сеанса встаёт в свою панель, показанная сеанса показывается - `regroup`, C20 шаг 10; `settled` - других открытий у `Texts` нет: порядок сеанса забыт; вкладка открытого текста: нет - встаёт в панель клавиш, `aside` - в соседнюю; есть, `aside`, а она в панели клавиш - переезжает; `show` - показать, `covered` снят; `record` - уход с прежней в историю) | Texts, Search (предпросмотр поиска по проекту и возврат к `from`, без смены фокуса, как `show_tab`) | C1, C2, C20, C16 |
| `Focus` | `Keys` (нынешний `focus(true/false)`; у `Files` признака фокуса нет) | Texts (`Open` - как `go_to`), Keymap (`CommonCancel` в дереве), Mouse (нажатие в дереве и в тексте), Prompt (список в панели - `Tree`, `CloseListing` - `Editor`) | C1, C2, C24, C29, C17, C31 |
| `Cover` | `bool` (экран настроек открыт/закрыт; открытие - клавиши редактору, как `focus(false)` в `open_setup`) | Setup | C21 |
| `Close` | `Closing` -> `TextsMsg::Close { paths }` | Keymap, Mouse | C3 |
| `MoveTab` | `path: Option<PathBuf>, to: Option<bool>` (`None` - показанная с клавишами: `Keymap` пути не знает) | Keymap, Mouse (колесо); пункт меню вкладки - внутри `Panes` по ответу `Chosen` | C28 |
| `PullPanes` | `x: f64` | Mouse | C28 |
| `DragTab` | `TabDragStep` | Mouse | C28, C37 |
| `ScrollTabs` | `WheelInput` | Mouse | C28 |
| `TabMenu` | `index, at` -> клавиши редактору, `PopupMsg::Show { items, asker: Asker<Popup> }` (меню с данными) | Mouse | C24, C32 |
| `Keep` | `asker: Asker<Panes>` -> ответ `PartAnswer::Part(Vec<u8>)` (вкладки панелей, показанные, доля) | Session | C20 |
| `Resume` | `PanesResume` (окно пустое - решил `Texts`) | Texts | C20 |
| `PanelFiles` | - (клавиша "панель файлов" и полоска спрятанной панели; Р2 - решает `Panes` по `Cx.root`, `Cx.split.panel` и своему фокусу: без проекта - ничего; панель спрятана - `LayoutMsg::FlipPanel`, клавиши дереву; клавиши у дерева - `LayoutMsg::FlipPanel`, клавиши редактору на `Fact::Laid`; иначе клавиши дереву) | Keymap, Mouse | C26, C27, C29 |
| `CopyPath` | `PathForm` (путь показанной вкладки или вкладки меню в буфер, `BoardMsg::Copy`; итог - строкой статуса по ответу) | Keymap; пункт меню вкладки - внутри `Panes` | C26, C33 |
| `Answered` | `Ticket, Answer` (`Chosen`, `Dismissed` - Popup, меню вкладки; `Copied`, `Refused` - Board, копия пути) | Popup, Board | C24, C33 |

Ответы `PartAnswer` (по `Asker<Panes>`): `Part(Vec<u8>)`.

## Факты (пишет только `Panes`)

- `Shown { path: Option<PathBuf>, other: Option<PathBuf>, covered: bool }` - показанная с клавишами, показанная в другой панели, область закрыта экраном настроек. Пишется при смене любого поля. Факт состояния: повтор после сброса `Panes` (всем) и сброшенному держателю (только ему) - тот же `Shown`.

Слушает: `Closed` (вкладку убрать, показать соседнюю), `Moved` (путь вкладки), `Caret` (копия места показанного - для `Left`), `Resynced` (сверить вкладки с множеством текстов, копия `Caret`), `ProjectClosing` (вкладки и панели сброшены, `Shown` пустой), `Frame` (ряды по `Cx.measure`, доезд вкладок), `Laid` (панель файлов спрятана по `Cx.split` - клавиши у дерева уходят редактору, C29 шаг 13б), `Configured`, `Reset(p)` (меню вкладки `p`; `Reset(Setup)` - `covered` снят, `Shown`: обязательство перед `Setup`, C21).

## Адресаты (К14)

`Texts` (`Close`), `History` (`Left` при `Switch { record }` - место из копии `Caret`), `Files` (`ShowInTree` из меню вкладки), `Layout` (`FlipPanel` по `PanelFiles`) - 4; службы: `Popup`, `Board`, `Notice`.
