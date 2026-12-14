# Popup: сообщения и ответы (`chrome/popup/msg.rs`, Г3; код списка - `chrome/popup/menu/`, виды окошек - `chrome/popup/modal/`, И102)

Служба: всплывающее поверх окна - список (меню действий, меню с данными, дополнение) и модальное окошко. Одна служба, потому что у них одно правило стопки: окошко снимает открытое меню (его спрашивающему - `Dismissed`), второе окошко того же спрашивающего снимает первое (первому - `Dismissed`), окошко другого спрашивающего ждёт ответа на открытое (очередь, issues И87). Слияние `Menu` и `Modal` - plan.md "Ответ на ревью 2", компромисс C25.
Слои (`layers()`): `Menu` (список), `Completion` (список дополнения), `Modal` (окошко).

## Сообщения

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Show` | `menu: MenuView { at: Anchor, over_window: bool, tall: bool, completing: Option<Typing { typed: String, summary: String }>, places: Option<(Places, String)>, filter: Option<u8> }, items: Vec<Item>, asker: Asker<Popup>` (меню с данными: строки - у спрашивающего; `completing` - список дополнения: набранное (буквы отмечены в строках) и сводка вариантов в шапке, слой `Completion`, И108; `places` - шапка списка мест: вид мест и имя; `filter` - скрытые виды мест использования, в шапке их переключатели; `Item.place: Option<(PathBuf, usize)>` - файл и строка места: знак файла, цвета строки кода, выбор той же строки после `Reload`; И95) | Panes (вкладка), Session (проекты, недавние), Disk (кодировки), Nav (места), Diag (исправления), Hints (дополнение) | C24, C4, C10, C12, C13 |
| `Offer` | `menu: MenuView, acts: Vec<Act>, on: Vec<Act>, context: Context` (меню действий: вопроса нет, выбор - `KeymapMsg::Act`; `on` - включённые переключатели, подпись - выключить) | Texts (меню текста), Files (меню дерева, "+") | C24 |
| `Reload` | `ticket: Ticket, items: Vec<Item>` (открыто меню этого билета - строки заменены; иначе ничего; `filter` нет: отметки вида в шапке `Popup` переключает сам, отвечая `Filter`) | Session, Nav | C24, C10 |
| `Key` | `MenuKey { act: Option<Act>, stroke: Option<Stroke>, text: Option<String>, repeat: bool, held: bool, shift: bool }` (`stroke` - цифра вида мест, И77) | Keymap (слой `Menu`/`Completion`) | C24 |
| `Press` | `spot: PopupSpot, aside: bool` (`aside` - Shift, Р1) | Mouse | C24 |
| `Close` | - (меню снято без выбора; спрашивающему - `Dismissed`) | Keymap, Mouse, Hints; Session (меню недавнего после `Forget`, И76) | C24 |
| `Wheel` | `WheelInput` | Mouse | C24 |
| `Recolor` | `path: PathBuf, colors: Arc<Colors>` | Parse | C16, C24 |
| `Ask` | `question: Box<Question { title: String, name: String, text: String, rows: Vec<(String, bool)>, paths: bool, buttons: Vec<(String, Role)>, cancel: Option<usize>, width: f32, warning: bool, save: Option<(usize, bool)> }>, focus: Focus, asker: Asker<Popup>` (`paths` - строки - пути от корня проекта; `save` - надпись кнопки по отмеченным строкам, И80) | Guard, Session; Disk, FileOps, Need, Setup - старым путём до своих задач (И80) | C25 (и C3, C4, C5, C7, C20, C22, C23) |
| `Dismiss` | `Ticket` (спрашивающий снимает своё окошко по своему билету) | спрашивающий (`Guard`: вопрос о текстах, правок в которых не осталось) | C25 |
| `ModalKey` | `Act` (`FocusNext/Prev`, `ChoicePrev/Next`, `ButtonPress`, `CommonCancel`) | Keymap | C25 |
| `ModalPress` | `ModalSpot` | Mouse | C25 |
| `HeadPress` | `at: (f64, f64)` | Mouse | C25 |
| `HeadPull` | `at: (f64, f64)` | Mouse | C25 |
| `Release` | - | Mouse | C25, C37 |

## Ответы `PopupAnswer` (по `Asker<Popup>`)

`Pressed { button: usize, checks: Vec<bool> }` - последний; `Chosen { item: usize, aside: bool }` - последний; `Forget(usize)` - промежуточный (крестик строки: меню остаётся, спрашивающий шлёт `Reload`); `Filter(u8)` - промежуточный (отметка вида в шапке: `Popup` сам скрывает строки этого вида, спрашивающий помнит выбор для следующих списков, И95); `Dismissed` - последний. После последнего `Popup` забывает `Asker`, меню или окошко снято (plan.md 3.4).
Замена дополнения дополнением: прежнему билету - `Dismissed`; спрашивающий (`Hints`) видит, что у него есть новый билет дополнения, и вопрос серверу не отменяет (поля `replaced` нет, решение - у спрашивающего).

## Исходящие

Ответы по `Asker<Popup>` и одно ребро ввода `Popup -> Keymap` (`KeymapMsg::Act { act, context }` - выбор в меню действий, как нажатие клавиши; замороженный список "Вход действий", plan.md 3.11). Фактов не пишет.
Слушает: `Reset(p)` (меню и окошко `p` снимаются без ответа), `Configured`.
