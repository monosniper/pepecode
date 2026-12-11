# Session: сообщения (черновик `project/welcome` -> `session/msg.rs`, хозяин - Г1)

Нынешний `Project` без полей, которые `Session` знает сам (`fit` - `Cx.geometry`, `current`/`open` - свой корень). Держит: корень (копия `ProjectOpened`/`ProjectClosing`), недавние, места закрытых файлов, множество открытых путей с `Doc.dirty` (копия `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced` - для восстановленного, стартового экрана и отказа сменить проект с правками, C19), сохранённое после сбоя, вопросы частей сеанса (`parts`), билеты окошка и меню.

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Recall` | - | цикл (запуск) | C38 |
| `Recent` | `Vec<(PathBuf, String)>` | поток (свой) | C38 |
| `WelcomeKey` | `act: Act, repeat: bool` (действия слоя `Welcome`: стрелки, Enter, Delete) | Keymap | C38 |
| `WelcomeClick` | `Target` | Mouse | C38 |
| `Forget` | `root: PathBuf` (крестик строки стартового экрана; крестик меню проекта - внутри `Session` по ответу `Forget`) | Mouse | C38 |
| `Choose` | - (выбор папки) | Keymap, Mouse (пункт "открыть папку") | C38 |
| `Chosen` | `Option<PathBuf>` | поток диалога (свой) | C38 |
| `ProjectMenu` / `RecentMenu` | `{ at }`, `{ index, at }` -> `PopupMsg::Show { items, asker: Asker<Popup> }` (до Т14б вход сеанса - перечисление `Project`, вариант `Project::Menu`, issues И76) | Mouse | C24, C19, C38 |
| `Switch` | `PathBuf` | сам `Session` (ответ своего меню проекта `Chosen`, стартовый экран, `Chosen`) | C19 |
| `Read` | `Box<Resume>` (нынешний, с корнем `root` прочитанного) | поток чтения сеанса (свой) | C20 |
| `Kept` | - (поток записи окна и сеанса кончил: ждущая запись - следом) | поток записи (свой) | C20 |
| `RecentKept` | - (поток записи недавних кончил: ждущие правки - следом) | поток записи недавних (свой) | C20, C19, C38 |
| `Rescue` | `Rescue` (нынешний `Found`; `Take`/`Saved` заменяют `Opened`/`Saved`) | поток поиска спасённого (свой) | C20 |
| `Exit` | - | Guard | C5 |
| `Answered` | `Ticket, Answer` (часть сеанса `Part(Vec<u8>)` от `Texts`, `Panes`, `Files`, `Layout` - чья часть, видно по билету; ответы окошка найденного после сбоя - `Pressed`, `Dismissed`, меню проекта и недавних - `Chosen`, `Forget` (промежуточный); часть сеанса - `Part`) | Texts, Panes, Files, Layout, Popup | C19, C20, C38 |

Фактов не пишет (`ProjectClosing` и `ProjectOpened` - факты `Files`, 3.11). Слушает: `Opened` (`TextsMsg::Place`, копия пути), `Edited` (копия `dirty`), `Closed (место - если есть корень; копия пути), `Saved` (`clean` -> поток удаления спасённого; копия `dirty`), `Moved` (места, копия пути), `Resynced` (множество открытых путей), `Acted` (пора писать), `ProjectClosing` (корня нет, места забыты, `set_read(false)`), `ProjectOpened` (корень, недавние, поиск спасённого, чтение сеанса), `Reset(Texts|Panes|Files|Layout|Popup)` (снять ожидание частей и билеты). Адресаты: `Texts`, `Panes`, `Files`, `Layout` - 4; службы: `Popup`, `Busy`.
`base` окна просмотра ветки - данные запуска, `Session` получает при создании.
