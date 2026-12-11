# msg.rs: Vcs (git, просмотр ветки), Г2

Компонент уже есть (`vcs::Vcs`, сообщение `Git`); `Git` переименовывается в `VcsMsg`, эффекты `NeedGit`, `RefreshPrompt`, `BranchesChanged`, `Resync`, `Launch`, `BlameAsked`, `Blamed`, `BlameShown`, `ChangedLines` уходят. Авторы строк и изменённые от ревизии просмотра строки переезжают из `Lang` (`TextFacts.blame`, `changes`, `blame_asked`, `blame_text`) в `Vcs` (issues И11): `Vcs` держит копии `(path, revision, dirty)` из `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced` (3.10), правки `Edited.changes` от ревизии вопроса до ответа и сам сдвигает свои строки за правками (как `Lang::follow`, `TextFacts::caught_up`). Показанный путь и курсор - копия `Shown`/`Caret` (3.5а). Последние предложенные ветки (`offered: Vec<Hit>`) - свои, для ответа `Typed { picked }`.

## Сообщения `VcsMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Prompt` | `PromptKind` (`Branch`, `Checkout`, `Review`) | Keymap (клавиша; пункт меню - `KeymapMsg::Act` от `Popup`), Mouse (кнопка ветки в шапке) | открыть строку выбора ветки, перехода на ветку или ссылки на изменения (вместо `ask(Branch/Checkout/Review)` + `git(Branches)`, `git(Heads)`) |
| `Review` | `list: bool` | Keymap, Mouse (сегмент шапки панели; заявка Г3 `ReviewList` - это он, C27, C29), цикл при запуске окна просмотра | перечитать изменённые от ревизии просмотра файлы; `list` - списком |
| `ToggleBlame` | - | Keymap (Ctrl+Alt+A; пункт меню - `KeymapMsg::Act` от `Popup`, C24) | колонка авторов строк |
| `JumpToChange` | `step: isize` | Keymap (F7, Shift+F7) | курсор к следующему/предыдущему изменённому месту показанного файла |
| `Stale` | `heads: bool` | старый путь `sync` (фокус окна, Т25а) и `disk_changed` (Т5) | состояния файлов - спросить скоро, `heads` - и ветки перечитать; уходит с `Fact::Focused` и `Fact::DiskChanged` (И89) |
| `Done` | `VcsEvent` | потоки git (свои; `lost` - пустой итог своего вида: `BlameReady` без строк, `Branches(None)`, `Switched(Err)`, ...) | итог фонового вопроса (как сейчас) |
| `Answered` | `Ticket, Answer` | Prompt (`Typing { text, with, seq }`, `Typed { text, picked, back }`, `Dismissed`), Need (`Present`, `Installed`, `Dropped`) | набор и выбор в строке ветки; нехватка git |

`StatusSoon`, `Heads`, `Branches`, `Project`, `Diff`, `Blame`, `Checkout`, `View` перестают быть входящими (до Т5/Т25а `StatusSoon`/`Heads` старого пути - `Stale { heads }`): `Project` - на `Fact::ProjectOpened`; `StatusSoon`/`Heads` - на `DiskChanged`, `Saved`, `Focused(true)`; `Diff`/`Blame` - на `Opened`, `Saved`, `Shown`, `Moved`; `Checkout`/`View`/`Branches` - внутри `Vcs` по ответу строки ввода.

## Факт

`Fact::Resync` (3.2): всё на диске могло смениться (переключена ветка, поставлен git) - ответы устарели, дерево перечитывается, открытые тексты сверяются с диском (получатели - `Files`, `FileOps`, `Finder`, `Servers`, как `sync`/`outdate_all`; C18 шаг 16).

## Адресные сообщения, которые пишет Vcs

- `TextsMsg::Select { path, revision, from, to: None, center, record }` (Г1, C8): F7; курсор только что открытого файла на первую изменённую строку;
- `PromptMsg::Ask { kind, text, select, close_on_submit, asker: Vcs/t }`, `PromptMsg::Offer { to: t, seq, hits }` - сразу после `Ask` по известным веткам, затем на набор, ветки и текущую ветку (Г3, C17);
- `NeedMsg::Lacking { programs: ["git"], purpose: Git, asker: Vcs/t }` (C23);
- `Effect::Window(WindowOp::Launch { root, base, label })` - окно просмотра ветки;
- службы: `BusyMsg::{Begin, End}` (`Switching`, `Branching`, просмотр), `NoticeMsg::{Show, Fail, Done}`.

Адресаты (К14): Texts, Prompt, Need - 3.

Слушает: `ProjectOpened`, `Opened`, `Edited`, `Saved`, `Closed`, `Moved`, `Resynced` (копии, 3.10), `Shown`, `Caret`, `DiskChanged`, `Focused`, `Reset`. Получатели `Resync`: `Files` (корень и раскрытые), `Search` (`mark_stale`); `Disk` и `Servers` - мосты Т5, Т7а в `Vcs` (И89).
