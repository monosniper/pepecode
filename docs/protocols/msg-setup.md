# msg.rs: Setup (экран настроек и вкладка "Клавиши"), Г2

Компонент выделяется из `Chrome` в Т24б (часть "экран настроек"; issues И9 - чей он: в 5.3 не назван, его цепочки C21, C22 - Г2). Держит `settings_dialog::Setup` без `pending`/`save_after`/`settings_writer`/`applied` (ушли в `Config`/`FileOps`) и без `needs` (у `Need`; здесь - копия строк раздела "Окружение", issues И9), вкладку "Клавиши" (`KeysTab`), модификаторы из `Fact::Modifiers` (подпись зажатых при записи), сдвиг и протяжку своей шапки, свой признак "идёт отчёт о подключениях" (вместо `busy.has(Connecting)`), билеты: поле GitLab у `Finder`, окошко сброса сочетаний, вставка из буфера.

`layers()`: `Setup` (экран показан), `Keys` (вкладка "Клавиши": её клавиши), `KeysRecording` (запись сочетания берёт все клавиши) - порядок слоёв - таблица C26.

## Сообщения `SetupMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Toggle` | `connections: bool` | Keymap (Ctrl+, / Ctrl+Shift+,) | открыть (раздел 0 или "Подключения") или закрыть |
| `Open` | `section: usize` | Mouse (подвал панели, `Target::Footer`), Keymap | открыть на разделе |
| `Close` | - | Mouse (кнопка строки статуса, `close_opened`, C32), Keymap | закрыть |
| `Key` | `Pressed` | Keymap (слои `Setup`, `Keys`, `KeysRecording`) | клавиша экрана или вкладки "Клавиши" (вместо `setup_key`, `keys_key`) |
| `Click` | `Spot` | Mouse (`Target::Form`/`Field` при слое `Setup`) | щелчок по месту экрана; `Spot::Keys(KeySpot)` - вкладка "Клавиши" |
| `Head` | `HeadDrag` (`Press { at }`, `Pull { at }`, `Release`) | Mouse | протяжка шапки экрана (нынешний `head_press(ModalDrag::Setup)`, C25 - Г3) |
| `Wheel` | `WheelInput` | Mouse | прокрутка колонки раздела |
| `Connections` | `Vec<String>` | поток "подключения" (свой; `lost` - пустой отчёт) | отчёт о подключениях |
| `Answered` | `Ticket, Answer` | Prompt (`Typed`, `Typing`, `Dismissed`), Popup (`Pressed`, `Dismissed`), Board (`Copied`, `Pasted { text, line }`, `Refused`) | поле GitLab, сброс сочетаний, копирование и вставка в поле поиска вкладки |

Срок: доезд колонки раздела (`animate_settings_scroll` - `next_deadline`/`on_deadline`, 3.8).

## Адресные сообщения, которые пишет Setup

- `ConfigMsg::{Store, OpenFile, OpenCheck, AddCheck}`;
- `NeedMsg::Survey`;
- `PopupMsg::Ask { question: ResetKeys(count), focus: Button(1), asker: Setup/t }`;
- `BoardMsg::Copy { text, lines: false, asker: Setup/t }` (Ctrl+C/X в поле поиска вкладки; строку "Окружения" копирует `Need` по `NeedMsg::Row`), `BoardMsg::Paste { asker: Setup/t }`;
- `PromptMsg::Ask { kind: Gitlab, text, select, close_on_submit: true, asker: Setup/t }`, `PromptMsg::Submit(t)` (закрытие экрана записывает набранное);
- `PanesMsg::Cover(bool)` - экран открыт (клавиши редактору, область закрыта) / закрыт не показом вкладки (C21);

Адресаты (К14): Config, Need, Prompt, Panes - 4 (issues И9);
- службы: `BusyMsg::{Begin, End}` (`Connecting`), `NoticeMsg::{Show, Done}`.

Слушает: `Configured` (карточки стилей, строки), `Shown` (`covered: false` при открытом экране - показ вкладки закрыл область, `show_tab` -> `close_setup`), `ProjectClosing` (закрыть), `Focused(false)` (запись сочетания прерывается), `Modifiers` (подпись зажатых), `Frame` (раскладка колонки по `Cx.measure`), `Reset`.
