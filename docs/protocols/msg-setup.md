# msg.rs: Setup (экран настроек и вкладка "Клавиши"), Г2

Компонент выделен из `Chrome` в Т24б (`chrome/setup/`, часть "экран настроек"; issues И9 - чей он: в 5.3 не назван, его цепочки C21, C22 - Г2; И102). Держит `settings_dialog::Dialog` без `pending`/`save_after`/`settings_writer`/`applied` (ушли в `Config`/`FileOps`) и без `needs` (у `Need`; здесь - копия строк раздела "Окружение", issues И9), вкладку "Клавиши" (`KeysTab`), модификаторы из `Fact::Modifiers` (подпись зажатых при записи), сдвиг и протяжку своей шапки, свой признак "идёт отчёт о подключениях" (вместо `busy.has(Connecting)`), билеты: поле GitLab у `Prompt` (с набранным по последнему `Typing`), окошко сброса сочетаний, вставка из буфера. Место, открывшее открытое (`opener`, кнопки-переключатели), - поле `Mouse` (с Т15в; по слоям - Т21г). Выбор строки и колонка раздела "Окружение" - у `Need` (его строки, issues И9, И110).

`layers()`: `Setup` (экран показан), `Keys` (вкладка "Клавиши": её клавиши), `KeysRecording` (запись сочетания берёт все клавиши) - порядок слоёв - таблица C26.

## Сообщения `SetupMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Toggle` | `connections: bool` | Keymap (Ctrl+, / Ctrl+Shift+,) | открыть (раздел 0 или "Подключения") или закрыть |
| `Open` | `section: usize` | Mouse (подвал панели, `Target::Footer`), Keymap | открыть на разделе |
| `Close` | - | Mouse (кнопка строки статуса, `close_opened`, C32), Keymap | закрыть |
| `Key` | `Pressed` | Keymap (слои `Setup`, `Keys`, `KeysRecording`) | клавиша экрана или вкладки "Клавиши" (вместо `setup_key`, `keys_key`) |
| `Click` | `Option<Spot>` | Mouse (`Target::Form` при слое `Setup`; старый путь мыши до Т21г) | щелчок по месту экрана; `Spot::Keys(KeySpot)` - вкладка "Клавиши"; `None` - мимо мест экрана, не по всплывающей поверхности вкладки (поле GitLab записывается, поверхность вкладки закрыта; issues И110) |
| `FieldPress` | `at: usize, clicks: usize, extend: bool` | Mouse (`Target::Field` при слое `Keys`/`KeysRecording`) | нажатие в поле поиска вкладки "Клавиши": символ и счёт нажатий - `Mouse` по `Cx.measure.field` (C27 строка 2, И109) |
| `FieldPull` | `at: usize` | Mouse | протяжка выделения в поле поиска вкладки "Клавиши" (C27 шаг 31) |
| `Head` | `HeadDrag` (`Press { at }`, `Pull { at }`, `Release`) | Mouse | протяжка шапки экрана (нынешний `head_press(ModalDrag::Setup)`, C25 - Г3) |
| `Wheel` | `WheelInput` | Mouse | прокрутка колонки раздела; раздел "Окружение" - `NeedMsg::Wheel` |
| `Connections` | `Vec<String>` | поток "подключения" (свой; `lost` - пустой отчёт) | отчёт о подключениях |
| `Answered` | `Ticket, Answer` | Prompt (`Typed`, `Typing`, `Dismissed`), Popup (`Pressed`, `Dismissed`), Board (`Copied`, `Pasted { text, line }`, `Refused`) | поле GitLab (`Typing` - набранное помнится; `Typed` и `Dismissed` - набранное записывается, C21 шаг 15), сброс сочетаний, копирование и вставка в поле поиска вкладки |

Срок: доезд колонки раздела - шаг на `Fact::Frame`, срок "доезд колонки" через кадр даёт `Redraw` (3.8).

## Адресные сообщения, которые пишет Setup

- `ConfigMsg::{Store, OpenFile, OpenCheck, AddCheck}`;
- `NeedMsg::Survey` (раздел "Окружение" показан: выбор и колонка с начала, итога нет - проверка; решает `Need`), `NeedMsg::Key(press)` (клавиша раздела, кроме Esc и Tab), `NeedMsg::Wheel(w)`, `NeedMsg::Row { row }` (щелчок по строке раздела: что делать по строке, решает `Need`, issues И9, И110);
- `PopupMsg::Ask { question: ResetKeys(count), focus: Button(1), asker: Setup/t }`;
- `BoardMsg::Copy { text, lines: false, asker: Setup/t }` (Ctrl+C/X в поле поиска вкладки; строку "Окружения" копирует `Need` по `NeedMsg::Row`), `BoardMsg::Paste { asker: Setup/t }`;
- `PromptMsg::Ask { kind: Gitlab, text, select, close_on_submit: true, asker: Setup/t }`, `PromptMsg::Submit(t)` (закрытие экрана записывает набранное);
- `PanesMsg::Cover(bool)` - экран открыт (клавиши редактору, область закрыта) / закрыт не показом вкладки (C21);

Адресаты (К14): Config, Need, Prompt, Panes - 4 (issues И9);
- службы: `BusyMsg::{Begin, End}` (`Connecting`), `NoticeMsg::{Show, Done}`.

Слушает: `Configured` (карточки стилей, строки), `Shown` (`covered: false` при открытом экране - показ вкладки закрыл область: экран снят без `Cover(false)`, набранное GitLab записывается), `ProjectClosing` (закрыть, как `Close`: набранное GitLab записывается, `Cover(false)`), `Focused(false)` (запись сочетания прерывается), `Modifiers` (подпись зажатых), `Frame` (шаг доезда колонки), `Reset`.

На Т24б (И102) переведены: `Answered` (поле GitLab, буфер обмена вкладки "Клавиши") и `Connections` (C21 шаг 16). На Т20б (И104) - вкладка "Клавиши" (C22): `Key` (слои `Keys`, `KeysRecording`; строку слоя `Keys` решает таблица `Keymap`), `Click(Spot::Keys)` (от старого пути `setup_click` до Т21а), `Answered` окошка сброса (`PopupMsg::Ask` со своим `Asker`, вид `Ask::ResetKeys` у `Popup` удалён), факты `Focused(false)`, `Modifiers`, `Configured` с `diff.keymap`; раздел (Tab) и закрытие экрана из вкладки - мост Т15в. `Toggle`, `Open`, `Close`, `Key` слоя `Setup`, `Click` вне вкладки, `Head`, `Wheel` - старым путём до Т15в (поле GitLab спрашивает и отдаёт `PromptMsg::Submit` `Setup` под своей границей из старого пути `edit`, `close_setup`, `setup_click`).

На Т15б (И106) переведены: значение строки (C21 шаг 10: `Key` слоя `Setup` - влево, вправо, Enter; `Click(Spot::Row)` - выбор строки и значение; поле GitLab, отчёт о подключениях, код и новая проверка - `ConfigMsg::{OpenFile, OpenCheck, AddCheck}`), закрытие экрана (шаг 14, `close`: старый путь `close_setup` зовёт его под границей `Setup`), `Configured` - карточки стилей показанного экрана; строки для показа - `frame::derive::setup_rows`. Выбор строки, разделы и закрытие клавишей, щелчки вне строк, открытие экрана - старым путём до Т15в (`setup_key`, `setup_click`, `open_setup` шлют `SetupMsg::{Key, Click}`).

На Т15в (И110) переведены: `Toggle`, `Open`, `Close`, `Key` слоя `Setup` (`Keymap`: Ctrl+, и Ctrl+Shift+, - `Toggle`, строка слоя `Setup` - `Key`, не взятое вкладкой "Клавиши" - ничьё), `Click` вне вкладки, `Head`, `Wheel` (мышь старого пути `route/pointer.rs`, `route/text_click.rs` шлёт сообщения до Т21а/Т21г), закрытие на `Shown { covered: false }` (мост `Panes` "экран настроек" снят) и `ProjectClosing`; раздел и закрытие из вкладки "Клавиши" - свои (мост "экран настроек" снят). Кадр читает экран через `Has<Setup>` и `frame::derive::setup_place`, в `Setup` не пишет (сдвиг шапки в пределах окна считает `Setup`). Старый путь `route/setup.rs` удалён.
