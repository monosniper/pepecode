# Mouse: сообщения (черновик `editor/pointer/msg.rs`, Г3)

Компонент: указатель - место, зона и цель под ним (карта попаданий прошлого кадра из `Cx.measure`), модификаторы, счёт нажатий, текущая протяжка (`Drag`), накопленное колесо масштаба. Слой: `Drag` (что-то тянут). Шлёт только из `dispatch.rs` (К14, вне предела).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Press` | `button: Button, at: (f64, f64), layers: Layers` | цикл | C27, C24, C37 |
| `Release` | `button: Button, at: (f64, f64)` | цикл | C27 |
| `Moved` | `at: (f64, f64), layers: Layers` | цикл | C27 |
| `Wheel` | `delta: Scroll, layers: Layers` (`Scroll { across, along, pixels, ended }` - сдвиг колеса или тачпада, как его дало окно; в `WheelInput` строк его переводит `Mouse` для владельца колеса, Т21в; И109) | цикл | C27 |
| `Pinch` | `delta: f64, phase: Phase` | цикл | C27 |
| `CancelDrag` | - (Esc в слое `Drag`: своя протяжка снята, отмена - её владельцу: `PanesMsg::DragTab(Cancel)`, `FilesMsg::CancelDrag`, отпускание `Popup`/`Viewers`/`Texts`/`Layout`) | Keymap | C26, C29 |

`Button = Left | Right | Middle | Back | Forward`; `Layers` - множество `Layer` (issues И3); типы winit в `Msg` не идут (К13: `Debug + Send`, свои копии).
Факты: не пишет. Принимает: `Acted { input: Key }` (счёт нажатий сброшен - вместо `ForgetClicks`), `Drawn` (новая карта, отложенное нажатие), `Modifiers` (свои модификаторы для протяжек), `PointerLeft` (протяжка снята - отмена её владельцу, наведение снято, C37), `Configured`, `Reset`, `Shown`, `Caret`, `Edited`, `Resynced` (только сброс своих нажатий и протяжки, issues И18); срок - шаг протяжки у края.
Эффекты: `Window(DragResize | DragMove | Minimize | ToggleMaximize)` (вид указателя - не эффект `Mouse`: производное `frame::derive::cursor(&Parts)`, ставит цикл после стека события, ревью 3 раздел 4), `Paint(Hover(Target))`, `Redraw`.
Исходящие (только из `dispatch.rs`, порядок строк нажатия - `overlay_press`, C27): владельцам целей под указателем (`Texts`, `Panes`, `Files`, `Prompt`, `Search`, `Viewers`, `Popup`, `Layout`, `Session`, `Setup`, `Vcs`, `Nav`, `Hints`, `Diag`, `FileOps`, `Disk`), `PanesMsg::Focus` (нажатие в дереве - `Tree`, в тексте, перед меню текста и вкладки - `Editor`), `PanesMsg::PanelFiles` (кнопка "спрятать" и полоска спрятанной панели: решает `Panes`, ревью 3 неблокирующее 3), `KeymapMsg::Act` (кнопки "назад/вперёд", "Вход действий"). `fx.ask` нет.
