# msg.rs: Config (настройки), Г2

Компонент с Т15а: владелец `Arc<Settings>` (вместе с `Keymap` внутри `Settings`), текст файла настроек, применённый последним (`applied`), копия вкладки файла настроек `(path, revision, snapshot)` из `Opened`/`Edited`/`Closed`/`Resynced` (3.5а, 3.10). Запись файла - задание очереди `FileOps` (заявка Г1 в C4: одна очередь записей вкладок и настроек), отложенных значений (`pending`) и `save_after` у `Config` нет. Экрана настроек у `Config` нет - он `Setup` (msg-setup.md).

## Сообщения `ConfigMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Store` | `Vec<(String, Option<String>)>` | Setup (значение строки, поле GitLab, вкладка "Клавиши", сброс сочетаний), Keymap/Mouse (размер кода, Ctrl+0/Ctrl+колесо, C35 - Г1) | записать значения (`None` удаляет строки ключа) |
| `CodeSize` | `step: Option<i32>` | Keymap, Mouse (C35, Г1) | размер кода: сразу в `Settings` и `Configured`, затем `Store` себе |
| `OpenFile` | - | Setup (строка "файл настроек", подвал), Keymap | вкладка файла настроек; нет файла - с образцом (`open_settings`) |
| `OpenCheck` | `String` | Setup (`Change::CheckCode(Some)`) | вкладка кода своей проверки (путь от `Cx.root`, `~` раскрыт) |
| `AddCheck` | - | Setup | новая проверка: две строки настроек и вкладка образца |
| `Fonts` | `FontBase` | поток шрифтов (свой: `Config` запускает его на первом `Fact::Resized` - окно создано; сейчас `resumed`) | `Effect::Paint(PaintOp::Fonts)` (issues И20) |
| `Favicon` | `Picture` | поток значка (свой, там же; размер - по `Cx.screen.factor`; `lost` - значка нет, ничего) | `Effect::Paint(PaintOp::Favicon)` |
| `Answered` | `Ticket, Answer` | Disk (`SettingsWritten`) | файл настроек записан |

## До очереди записей `Disk` (Т4а) и фактов `Saved`/`Edited` (Т4а, Т4б)

Т15а: файл настроек пишет свой поток `Config` с отложенными значениями (`pending`, номер записи), запись вкладок проверяет мост `// мост: Т4а`, получателей новых настроек обходит мост `apply_settings` (`// мост: Т15б`), открытую вкладку файла сверяет мост `// мост: Т5` (issues И67). Варианты ниже уходят с этими задачами.

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `OnDisk` | `String` | маршрутизатор (`saved`, `reloaded`) | текст файла настроек на диске: вкладка записала или перечитала его; не тот, что применён, - применить (шаг 4 C21) |
| `Write` | - | мост "запись вкладок", цикл (запись вкладок кончилась) | запись вкладок не идёт: отложенные значения пишутся своим потоком |
| `Written` | `u64, Result<String, String>` | поток записи (свой; `lost` - `Err`) | ответ записи с этим номером: шаг 3 C21 (`SettingsDone` очереди); номер не нынешний (запись до сброса) - отброшен |
| `Reread` | `u64, Option<String>` | поток чтения (свой, после своего сброса; `lost` - `None`) | перечитанный файл; число применений на запуске не нынешнее - устарел |
| `Flush` | - | цикл (окно закрывается, после ожидания потоков) | отложенные значения пишутся сразу |

## Факт

`Fact::Configured(Arc<Settings>, SettingsDiff)` (3.2), `SettingsDiff { checks: bool, inlays: bool, languages: bool, servers: bool, theme: bool, keymap: bool, zoom: bool, code_zoom: bool }` (plan.md 3.11) - что сменилось против прежних (`checks` - проверки или `whole_project`); первая строка неразобранного уходит `NoticeMsg::Show`, остальные в журнал. Пишется после замены `Settings` и `Effect::Paint(PaintOp::Settings)`: все видят новый `Cx.settings` (3.6). Факт состояния: после сброса `Config` - повтор всем, держателю после его сброса - только ему, со всеми полями `SettingsDiff` истинными (3.10).

## Адресные сообщения, которые пишет Config

- `TextsMsg::Open { path, how: How { template: Some(..), .. } }` (C1: файл настроек, образец проверки, код проверки);
- `DiskMsg::WriteSettings { values, asker: Config/t }` (очередь записей), `DiskMsg::Recheck(path)` - вкладка файла настроек сверяется после записи (заявка Г3);
- `Effect::Paint(PaintOp::Settings(Arc<Settings>))` - тема, подписи клавиш, размер кода у `Painter` (issues И20);
- службы: `NoticeMsg::{Show, Fail}`.

Адресаты (К14): Texts, Disk - 2.

Слушает: `Opened`, `Edited`, `Closed`, `Resynced` (копия файла настроек, 3.10; `Edited` с разрывом и `!dirty` - перечитан, применить), `Saved` (`clean` - применить записанный файл, `configure`), `Resized` (первый - потоки шрифтов и значка), `Reset` (свой: `Paint(Settings)`, поток чтения файла, отложенные значения - в запись; issues И22, И67).
