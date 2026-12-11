# Prompt: сообщения (черновик `search/prompt/msg.rs`, Г3)

Компонент: строка ввода и список под ней (в окошке, во всплывающем списке веток, в панели файлов) - поле, выделение в поле, поле замены, выбор строки списка, прокрутка списка, буквы совпадений, куда идут клавиши (поле или текст под строкой). Строк "своих" нет: каждая строка и каждый список - по вопросу (`Asker<Prompt>`), что набрано и что выбрано - ответ спрашивающему. Искать, ранжировать, открывать - не его дело (`Search`, `Vcs`, `Talk`, `FileOps`, `Setup`). Деление `Finder` - plan.md "Ответ на ревью 3", Б1.
Слои: `Prompt` (клавиши у поля), `PromptList` (клавиши у списка). Копий текстов не держит.

Перечисления входа: нет (`PromptKind` - вид строки, параметр одного действия `Ask`: подпись и место показа).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Ask` | `kind: PromptKind, text: String, select: Option<(usize, usize)>, replace: Option<String>, close_on_submit: bool, asker: Asker<Prompt>` (прежняя строка или список - их спрашивающему `Answer::Dismissed`; `replace` - поле замены с этим текстом, клавиши - ему, если оно пустое) | Search, FileOps, Vcs, Talk, Setup | C15, C16, C17, C7, C18, C31, C21 |
| `List` | `hits: Vec<Hit>, asker: Asker<Prompt>` (список в панели без строки; выбор - `Typed { picked }`, закрытие - `Dismissed`; при открытой строке - сразу `Dismissed`) | Talk | C31 |
| `Offer` | `to: Ticket, seq: u64, hits: Vec<Hit>` (список строки с билетом `to`; `seq` - номер набора из `Typing`; не нынешняя строка или старый `seq` - отброшен) | Search, Vcs | C17, C18 |
| `Close` | `Ticket` (спрашивающий снимает свою строку без ответа) | Search, FileOps, Vcs, Talk | C17, C7, C16 |
| `Submit` | `Ticket` (отдать набранное своей строки, как Enter) | Setup (закрытие экрана настроек) | C21 |
| `Key` | `PromptKey { act: Option<Act>, text: Option<String>, repeat: bool, mods: Mods }` (`act` - в контексте `Prompt`; переключатели Alt с буквой - у `Keymap`, И95) | Keymap (слой `Prompt`) | C17 |
| `Dismiss` | - | Keymap (Esc), Mouse (мимо строки) | C16, C17 |
| `Outside` | - (нажатие мимо строки и её списков; Р2: что закрыть - решает `Prompt`) | Mouse | C27 |
| `Hit` | `Act` (стрелки и страницы списка) | Keymap (слой `PromptList`) | C17 |
| `HitPress` | `row: usize, shift: bool` | Mouse | C17 |
| `FieldPress` | `at: (f64, f64), mods: Mods` | Mouse | C17 |
| `FieldPull` | `at: (f64, f64)` | Mouse | C17 |
| `WheelHits` | `WheelInput` | Mouse (над списком окошка или панели) | C17, C29 |
| `CloseListing` | - (список в панели закрыт: спрашивающему `Dismissed`) | Mouse, Keymap, Files (`ShowInTree`) | C17, C29 |
| `KeysTo` | `field: bool` (клавиши - полю или тексту под строкой: тексту при открытом поиске в файле, предпросмотру в окошке поиска по проекту) | Mouse | C15, C16 |
| `ToggleReplace` | - (поле замены открыто/закрыто; спрашивающему `Typing` с `with`) | Mouse, Keymap | C15 |
| `Answered` | `Ticket, Answer` (`Copied`, `Pasted`, `Refused` - Board) | генерирует `components!` | C33 |

Ответы `PromptAnswer` (по `Asker<Prompt>`, plan.md 3.11): `Typing { text, with, seq }` - промежуточный (набор, поле замены, выбор строки списка); `Typed { text, picked, back }` - промежуточный, если `close_on_submit` ложно (строка остаётся, следующий Enter - снова `Typed`), иначе последний; `Dismissed` - последний. После последнего ответа `Prompt` забывает `Asker`, строка закрыта.

Факты: не пишет. Принимает: `ProjectClosing` (строка и список закрыты, спрашивающим `Dismissed`), `Reset` (строка или список сброшенного спрашивающего закрыты без ответа - обязательство).
Адресаты (К14): Files (`Listing`), Panes (`Focus`), Search (`ReplaceOne`, `SelectFound` - Enter и Alt+Enter строки `Find` по полю, у которого клавиши, И95) - 3; службы: Board; ответы по `Asker<Prompt>`.
