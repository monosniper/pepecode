# msg.rs: Need (нехватка программ и проверка окружения), Г2

Компонент выделяется из `Chrome` в Т7б (issues И10): `Needs` (`declined`, `allowed`, `install: fn(Missing) -> Installed` - состояние, не сообщение) плюс итог проверки окружения (`setup.needs` сейчас) плюс очередь ждущих вопросов `pending: Vec<(Lack, Asker<Need>)>`. `Again` исчезает: "что сделать после установки" знает спрашивающий (ответ по `Asker`). Языки открытых файлов - копия `(path, language)` из `Opened`/`Closed`/`Moved`/`Resynced` (грамматики, 3.5а, 3.10).

## Сообщения `NeedMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Lacking` | `programs: Vec<&'static str>, purpose: Purpose, asker: Asker<Need>` | Vcs (git), Viewers (архив, видео), Talk (Claude) | есть ли программы; нет первой недостающей - окошко установки; ответ `Present` / `Installed` / `Dropped`. Объединяет заявленные Г3 `Lacking` и `Have` (requests.md) |
| `Server` | `language: Language, asker: Asker<Need>` | Servers | можно ли запускать сервер языка (нынешний `server_ready`): пакет, разрешение ставить, инструменты установки |
| `Survey` | - | Setup (раздел "Окружение" показан) | выбор - первая выбираемая строка раздела, колонка с начала; итога нет и проверка не идёт - проверка (Р2: `Setup` итога не видит, issues И110) |
| `Key` | `Press` | Setup (клавиша раздела "Окружение", кроме Esc и Tab) | стрелки и страницы - выбор строки по своим строкам, колонка к строке (`paint::form_span`, `Cx.screen`, `Cx.geometry.scale`); влево, вправо, Enter, пробел - строка выбранная, как `Row` (issues И110) |
| `Wheel` | `WheelInput` | Setup (колесо над колонкой раздела "Окружение") | сдвиг колонки с доездом: шаг на `Fact::Frame`, срок "доезд колонки окружения" - `Redraw` (issues И110) |
| `Surveyed` | `Vec<Requirement>` | поток "проверка окружения" (свой; `lost` - без итога) | итог проверки |
| `Row` | `row: usize` | Setup (щелчок по строке раздела "Окружение"; `row` - номер строки раздела, она же становится выбранной) | по своим строкам раздела (`need::view`): строка нужного - копировать найденный путь или команду установки (`BoardMsg::Copy`); "Проверить снова" - проверить окружение заново; строки раздела кадр читает из `need::view` (issues И9) |
| `Installed` | `ticket: Ticket, installed: Installed` | поток "установка" (свой; `lost` - `Failed`) | итог установки |
| `Answered` | `Ticket, Answer` | Popup (`Pressed { button, .. }`, `Dismissed`), Board (`Copied`, `Refused`) | кнопка окошка нехватки; итог копирования |

Ответ спрашивающему (`fx.answer(&asker, ..)`): `NeedAnswer = Present | Installed | Dropped` (plan.md 3.11) (`Present` - программа есть или установка разрешена, делать сейчас; `Installed` - поставлено, делать снова; `Dropped` - отказ или окошко снято, забыть вопрос).

## Адресные сообщения, которые пишет Need

- `PopupMsg::Ask { question: Question (вид `Asked`), focus, asker: Need/t }` (C25);
- `BoardMsg::Copy { text, lines: false, asker: Need/t }` - команда установки для терминала, строка "Окружения" (C33);
- `ParseMsg::Restart` - поставлены грамматики (на `Opened` без грамматики вопрос задаёт сам `Need`, как в C1);
- службы: `BusyMsg::{Begin, End}` (`CheckingEnvironment`, `Installing`), `NoticeMsg::{Fail, Done}`.

Адресаты (К14): Parse - 1.

Фактов не пишет. Слушает: `Opened`, `Closed`, `Moved`, `Edited` с пустым `changes` (язык переехавшего текста по новому пути), `Resynced` (языки открытых, 3.10: без событийных реакций), `ProjectOpened` (проверка окружения), `Configured` (реестр серверов), `Frame` (шаг доезда колонки раздела "Окружение"), `Reset`. Срок: доезд колонки раздела.

Кадр читает раздел "Окружение" из `need::view`: строки (`rows`), выбранную строку и верх колонки (`section`).
