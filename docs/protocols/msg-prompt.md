# Prompt: сообщения (черновик `search/prompt/msg.rs`, Г3)

Компонент: строка ввода и список под ней (в окошке, во всплывающем списке веток, в панели файлов) - поле, выделение в поле, поле замены, выбор строки списка, прокрутка списка, буквы совпадений, куда идут клавиши (поле или текст под строкой). Строк "своих" нет: каждая строка и каждый список - по вопросу (`Asker<Prompt>`), что набрано и что выбрано - ответ спрашивающему. Искать, ранжировать, открывать - не его дело (`Search`, `Vcs`, `Talk`, `FileOps`, `Setup`). Деление `Finder` - plan.md "Ответ на ревью 3", Б1.
Слои: `Prompt` (клавиши у поля), `PromptList` (клавиши у списка). Копий текстов не держит.

Перечисления входа: нет (`PromptKind` - вид строки, параметр одного действия `Ask`: подпись и место показа).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Ask` | `kind: PromptKind, text: String, select: Option<(usize, usize)>, replace: Option<String>, close_on_submit: bool, asker: Asker<Prompt>` (прежняя строка - её спрашивающему `Answer::Dismissed`; строка со своим списком или полем в дереве (`File`, `Branch`, `Checkout`, `Create`, `Rename`) закрывает и список в панели - его спрашивающему `Dismissed`, И101; `replace` - поле замены с этим текстом, клавиши - ему, если оно пустое) | Search, FileOps, Vcs, Talk, Setup | C15, C16, C17, C7, C18, C31, C21 |
| `List` | `hits: Vec<Hit>, asker: Asker<Prompt>` (список в панели без строки; выбор - `Typed { picked }` промежуточный (список остаётся), закрытие - `Dismissed`; при открытой строке со своим списком или полем в дереве (`File`, `Branch`, `Checkout`, `Create`, `Rename`) - сразу `Dismissed`, И101) | Talk, Vcs (список изменённых файлов) | C31, C18 |
| `Offer` | `to: Ticket, seq: u64, hits: Vec<Hit>` (список строки с билетом `to`; `seq` - номер набора из `Typing`; не нынешняя строка или старый `seq` - отброшен) | Search, Vcs | C17, C18 |
| `Close` | `Ticket` (спрашивающий снимает свою строку без ответа) | Search, FileOps, Vcs, Talk | C17, C7, C16 |
| `Submit` | `Ticket` (отдать набранное своей строки, как Enter) | Setup (закрытие экрана настроек) | C21 |
| `Key` | `PromptKey { act: Option<Act>, text: Option<String>, repeat: bool, mods: Mods }` (`act` - в контексте `Prompt`; переключатели Alt с буквой - у `Keymap`, И98) | Keymap (слой `Prompt`) | C17 |
| `Dismiss` | - | Keymap (Esc), Mouse (мимо строки) | C16, C17 |
| `Outside` | - (нажатие мимо строки и её списков; Р2: что закрыть - решает `Prompt`) | Mouse | C27 |
| `Hit` | `Act` (стрелки и страницы списка в панели, Enter - выбранная строка спрашивающему, Esc - как `CloseListing`) | Keymap (слой `PromptList`; слой `Tree` при слое `PromptList`, кроме правки и копии) | C17 |
| `HitPress` | `row: usize, shift: bool` (строка окошка своего списка - выбор и Enter; строка списка в панели - `Typed` его спрашивающему) | Mouse | C17 |
| `FieldPress` | `id: usize, at: usize, clicks: usize, extend: bool` (поле `id`, символ `at` и нажатие подряд - `Mouse` по `Cx.measure.field`; курсор, слово, всё; `extend` - Shift; клавиши полю) | Mouse | C17, C27 |
| `FieldPull` | `id: usize, at: usize` (протяжка выделения в поле до символа) | Mouse | C17, C27 |
| `WheelHits` | `WheelInput` | Mouse (над списком окошка или панели) | C17, C29 |
| `CloseListing` | - (список в панели закрыт: спрашивающему `Dismissed`) | Mouse, Files (`ShowInTree`) | C17, C29 |
| `KeysTo` | `field: bool` (клавиши - полю или тексту под строкой: тексту при открытом поиске в файле, предпросмотру в окошке поиска по проекту) | Mouse | C15, C16 |
| `ToggleReplace` | - (поле замены открыто/закрыто; спрашивающему `Typing` с `with`) | Mouse, Keymap | C15 |
| `Answered` | `Ticket, Answer` (`Copied`, `Pasted`, `Refused` - Board) | генерирует `components!` | C33 |

Ответы `PromptAnswer` (по `Asker<Prompt>`, plan.md 3.11): `Typing { text, with, seq }` - промежуточный (набор, поле замены, выбор строки списка); `Typed { text, picked, back, entered }` - промежуточный, если `close_on_submit` ложно (строка остаётся, следующий Enter - снова `Typed`) и у списка в панели, иначе последний; `entered: Entered = Field | All | Replace` - Enter в поле, Alt+Enter в поле поиска строки `Find`, Enter и Alt+Enter в поле замены (И101); `Dismissed` - последний. После последнего ответа `Prompt` забывает `Asker`, строка закрыта.

Факты: не пишет. Принимает: `ProjectClosing` (до Т14а - `ProjectOpened` другого корня, копия корня: список прежнего проекта забыт, список в панели закрыт, его спрашивающему `Dismissed`; строка остаётся, И101), `Reset` (строка или список сброшенного спрашивающего закрыты без ответа - обязательство).
Адресаты (К14): Files (`Listing`), Panes (`Focus`) - 2; службы: Board; ответы по `Asker<Prompt>` (поле и сочетание Enter строки `Find` - `Typed.entered`, решает `Search`, И101).
