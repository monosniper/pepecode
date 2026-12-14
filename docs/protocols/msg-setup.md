# msg.rs: Setup (экран настроек и вкладка "Клавиши"), Г2

Компонент выделен из `Chrome` в Т24б (`chrome/setup/`, часть "экран настроек"; issues И9 - чей он: в 5.3 не назван, его цепочки C21, C22 - Г2; И102). Держит `settings_dialog::Dialog` без `pending`/`save_after`/`settings_writer`/`applied` (ушли в `Config`/`FileOps`) и без `needs` (у `Need`; здесь - копия строк раздела "Окружение", issues И9), вкладку "Клавиши" (`KeysTab`), модификаторы из `Fact::Modifiers` (подпись зажатых при записи), сдвиг и протяжку своей шапки, свой признак "идёт отчёт о подключениях" (вместо `busy.has(Connecting)`), билеты: поле GitLab у `Prompt` (с набранным по последнему `Typing`), окошко сброса сочетаний, вставка из буфера. До Т21г держит и место, открывшее открытое (`opener`, кнопки-переключатели), - его переносит `Mouse`.

`layers()`: `Setup` (экран показан), `Keys` (вкладка "Клавиши": её клавиши), `KeysRecording` (запись сочетания берёт все клавиши) - порядок слоёв - таблица C26.

## Сообщения `SetupMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Toggle` | `connections: bool` | Keymap (Ctrl+, / Ctrl+Shift+,) | открыть (раздел 0 или "Подключения") или закрыть |
| `Open` | `section: usize` | Mouse (подвал панели, `Target::Footer`), Keymap | открыть на разделе |
| `Close` | - | Mouse (кнопка строки статуса, `close_opened`, C32), Keymap | закрыть |
| `Key` | `Pressed` | Keymap (слои `Setup`, `Keys`, `KeysRecording`) | клавиша экрана или вкладки "Клавиши" (вместо `setup_key`, `keys_key`) |
| `Click` | `Spot` | Mouse (`Target::Form` при слое `Setup`) | щелчок по месту экрана; `Spot::Keys(KeySpot)` - вкладка "Клавиши" |
| `FieldPress` | `at: usize, clicks: usize, extend: bool` | Mouse (`Target::Field` при слое `Keys`/`KeysRecording`) | нажатие в поле поиска вкладки "Клавиши": символ и счёт нажатий - `Mouse` по `Cx.measure.field` (C27 строка 2, И109) |
| `FieldPull` | `at: usize` | Mouse | протяжка выделения в поле поиска вкладки "Клавиши" (C27 шаг 31) |
| `Head` | `HeadDrag` (`Press { at }`, `Pull { at }`, `Release`) | Mouse | протяжка шапки экрана (нынешний `head_press(ModalDrag::Setup)`, C25 - Г3) |
| `Wheel` | `WheelInput` | Mouse | прокрутка колонки раздела |
| `Connections` | `Vec<String>` | поток "подключения" (свой; `lost` - пустой отчёт) | отчёт о подключениях |
| `Answered` | `Ticket, Answer` | Prompt (`Typed`, `Typing`, `Dismissed`), Popup (`Pressed`, `Dismissed`), Board (`Copied`, `Pasted { text, line }`, `Refused`) | поле GitLab (`Typing` - набранное помнится; `Typed` и `Dismissed` - набранное записывается, C21 шаг 15), сброс сочетаний, копирование и вставка в поле поиска вкладки |

Срок: доезд колонки раздела (`animate_settings_scroll` - `next_deadline`/`on_deadline`, 3.8).

## Адресные сообщения, которые пишет Setup

- `ConfigMsg::{Store, OpenFile, OpenCheck, AddCheck}`;
- `NeedMsg::Survey` (раздел "Окружение" без итога), `NeedMsg::Row { row }` (клавиша и щелчок по строке раздела "Окружение": что делать по строке, решает `Need`, issues И9);
- `PopupMsg::Ask { question: ResetKeys(count), focus: Button(1), asker: Setup/t }`;
- `BoardMsg::Copy { text, lines: false, asker: Setup/t }` (Ctrl+C/X в поле поиска вкладки; строку "Окружения" копирует `Need` по `NeedMsg::Row`), `BoardMsg::Paste { asker: Setup/t }`;
- `PromptMsg::Ask { kind: Gitlab, text, select, close_on_submit: true, asker: Setup/t }`, `PromptMsg::Submit(t)` (закрытие экрана записывает набранное);
- `PanesMsg::Cover(bool)` - экран открыт (клавиши редактору, область закрыта) / закрыт не показом вкладки (C21);

Адресаты (К14): Config, Need, Prompt, Panes - 4 (issues И9);
- службы: `BusyMsg::{Begin, End}` (`Connecting`), `NoticeMsg::{Show, Done}`.

Слушает: `Configured` (карточки стилей, строки), `Shown` (`covered: false` при открытом экране - показ вкладки закрыл область, `show_tab` -> `close_setup`), `ProjectClosing` (закрыть), `Focused(false)` (запись сочетания прерывается), `Modifiers` (подпись зажатых), `Frame` (раскладка колонки по `Cx.measure`), `Reset`.

На Т24б (И102) переведены: `Answered` (поле GitLab, буфер обмена вкладки "Клавиши") и `Connections` (C21 шаг 16). На Т20б (И104) - вкладка "Клавиши" (C22): `Key` (слои `Keys`, `KeysRecording`; строку слоя `Keys` решает таблица `Keymap`), `Click(Spot::Keys)` (от старого пути `setup_click` до Т21а), `Answered` окошка сброса (`PopupMsg::Ask` со своим `Asker`, вид `Ask::ResetKeys` у `Popup` удалён), факты `Focused(false)`, `Modifiers`, `Configured` с `diff.keymap`; раздел (Tab) и закрытие экрана из вкладки - мост Т15в. `Toggle`, `Open`, `Close`, `Key` слоя `Setup`, `Click` вне вкладки, `Head`, `Wheel` - старым путём до Т15в (поле GitLab спрашивает и отдаёт `PromptMsg::Submit` `Setup` под своей границей из старого пути `edit`, `close_setup`, `setup_click`).

На Т15б (И106) переведены: значение строки (C21 шаг 10: `Key` слоя `Setup` - влево, вправо, Enter; `Click(Spot::Row)` - выбор строки и значение; поле GitLab, отчёт о подключениях, код и новая проверка - `ConfigMsg::{OpenFile, OpenCheck, AddCheck}`), закрытие экрана (шаг 14, `close`: старый путь `close_setup` зовёт его под границей `Setup`), `Configured` - карточки стилей показанного экрана; строки для показа - `frame::derive::setup_rows`. Выбор строки, разделы и закрытие клавишей, щелчки вне строк, открытие экрана - старым путём до Т15в (`setup_key`, `setup_click`, `open_setup` шлют `SetupMsg::{Key, Click}`).
