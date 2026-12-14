# Layout: сообщения и факт (черновик `layout/msg.rs` вместо `split`, хозяин - Г1)

Хранимое (`Split`, 3.11): ширина панели файлов (и ширина для восстановления), ширина колонки авторов, доля предпросмотра, масштаб интерфейса, есть ли проект. Ряды вкладок - у `Panes` (3.9). Производное - `frame::derive::geometry` (3.9).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Pull` | `sizing: Sizing, at: f64` (`Sizing`: `Panel`, `Blame`, `Preview`) | Mouse | C28 |
| `ResetSize` | `Sizing` (двойной щелчок границы) | Mouse | C28, C29 |
| `FlipPanel` | - | Panes (`PanelFiles`: Alt+1 и полоска спрятанной панели - C29 шаг 13а), Mouse (кнопка "спрятать", C29 шаг 13б), Files (сеанс со спрятанной панелью, C20 шаг 8) | C29, C27, C20 |
| `ShowPanel` | - | Files | C29, C19 |
| `Keep` | `asker: Asker<Layout>` -> ответ `PartAnswer::Part(Vec<u8>)` (`hidden`, если панель спрятана) | Session | C20 |

Факт: `Laid(Split)` - после любого изменения хранимого; повтор после своего сброса - всем, после сброса держателя - только ему. Слушает: `Configured` (масштаб интерфейса `zoom` -> `Laid`; масштаб кода в `Split` не входит, `Painter` получает `PaintOp::Settings` от `Config`), `ProjectOpened` (`project = true`). Адресатов нет (ответ `Session` по `Asker`).
