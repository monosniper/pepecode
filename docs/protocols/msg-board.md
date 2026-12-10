# Board: сообщения (черновик `editor/board/msg.rs`, Г3)

Компонент: буфер обмена ОС (поток), метка копии строки. Служба с ответом по `Asker<Board>` (issues И1, plan.md 3.4).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Copy` | `text: String, lines: bool, asker: Asker<Board>` (ответ всегда: `Copied` или `Refused`; "скопировано"/"буфер занят" пишет спрашивающий; вырезание применяется после `Copied`) | Texts, Panes (путь вкладки), Prompt, Files, Viewers, Need, Setup | C33 |
| `Paste` | `asker: Asker<Board>` | Texts, Prompt, Setup (вкладка "Клавиши") | C33, C22 |
| `Got` | `Result<Option<String>, String>` (`lost` упавшего потока - `Err`) | поток чтения буфера (свой) | C33, C37 |

Ответы `BoardAnswer` (по `Asker<Board>`): `Copied`, `Pasted { text: Option<String>, line: bool }`, `Refused` (буфер занят чтением или буфера ОС нет). `PasteTarget` удаляется.
Факты: не пишет. Принимает: `Reset` (вопрос сброшенного забывается).
Служба: исходящих нет, только ответы по `Asker<Board>`; строку статуса пишет спрашивающий (И40).
