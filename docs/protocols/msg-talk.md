# Talk: сообщения (черновик `chat/msg.rs`, Г3)

Компонент: чаты Claude, запросы разрешений. Слой: `Permit` (есть запрос разрешения, issues И25). Держит первые строки открытых стенограмм (`Opened`/`Edited`/`Resynced`) и показанный путь (`Shown`) (3.5).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Ask` | - | Keymap (Ctrl+L) | C31 |
| `Answered` | `Ticket, Answer` (`Typing`, `Typed`, `Dismissed` - Prompt; `Present`/`Installed`/`Dropped` - Need) | генерирует `components!` | C31 |
| `Launched` | `script: PathBuf, launch: Result<Launch, String>` | поток чата (свой) | C31 |
| `Update` | `PathBuf, ChatUpdate` (`lost` упавшего потока - конец чата) | поток чата (свой) | C31 |
| `Permit` | `bool` | Keymap (слой `Permit`) | C31 |
| `List` | - | Keymap | C31 |
| `Chats` | `Vec<Hit>` (список -> `PromptMsg::List` с билетом) | поток списка (свой) | C31 |

Нынешние `Claude::Tell`, `ScriptShown`, `TabClosed` уходят: их заменяют `Answered(Typed)`, `Fact::Opened`, `Fact::Closed`/`OpenFailed`.
Факты: не пишет. Принимает: `Opened`, `Edited`, `Closed`, `OpenFailed`, `Moved`, `Resynced` (копия открытых путей и первой строки), `Shown`, `Reset`.
Адресаты (К14): Texts, Prompt (`Ask`, `List`, `Close`), Disk (`Recheck`, `Live`), Need - 4; службы: Busy, Notice.
