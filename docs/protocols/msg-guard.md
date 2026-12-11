# Guard: сообщения (черновик `files/save_and_close` -> `guard/msg.rs`, хозяин - Г1)

Сохранность правок: запись одна, повторная ждёт; выход ждёт записи; закрыть вкладки с правками, выйти с правками - вопрос "сохранить / не сохранять / отмена" и его исход. Держит копию `(path, revision, dirty)` открытых текстов (3.5, факты `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced`) - вопрос о правках не спрашивает `Texts` (ревью 3, Б1: вопросы о несохранённом из `Texts`).

Перечисления входа: нет.

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Save` | `Scope` (`None` - все с правками; открытых текстов нет - ничего, иначе строка статуса гаснет) | Keymap (Ctrl+S), Disk ("перезаписать", "сохранить в" кодировке, знак вне кодировки) | C4, C5 |
| `Written` | `failure: Option<String>` (записанные уже отмечены `Saved` - копия `dirty` новая) | Disk (после `TextsMsg::Saved`) | C4, C5 |
| `Close` | - (закрыть окно) | цикл (`CloseRequested`), Mouse (кнопка заголовка) | C5 |
| `Unsaved` | `paths: Vec<PathBuf>` (закрываемые тексты с правками - окошко "сохранить / не сохранять / отмена"; вопрос при закрытии окна задаёт сам `Guard` на `Close` по копии `dirty`) | Texts | C3 |
| `Answered` | `Ticket, Answer` (`Pressed`, `Dismissed` - Popup) | генерирует `components!` | C3, C5 |

Отвечать не на что (`type Answer = Never`).
Обязательства: окошки `Unsaved` (закрыть вкладки, выйти) by Guard -> снимаются на `Reset(Guard)`; вопрос, у текстов которого правок не осталось (`Saved`, `Closed`, `Resynced`), `Guard` снимает сам - `PopupMsg::Dismiss(ticket)`; ждущие закрытия после записи (`closing`) - своё, на сброс забываются.
Факты, которые слушает: `Opened`/`Edited`/`Saved`/`Closed`/`Moved`/`Resynced` (копия `dirty`), `Acted` (`acted`: отложенное закрытие отменено), `Reset(Disk)` (снять `saving`: `Written` не придёт). Фактов не пишет. Адресаты: `Texts` (`Write`, `Drop`), `Session` (`Exit`) - 2; службы: `Popup`, `Notice` (`Clear` на `Save`). `view`: `notice()` ("окно закроется после записи"), `failure()` - для строки статуса.
Поток записи - у `Disk` (очередь записей, C4, `JoinOnExit`); выход - `SessionMsg::Exit`, дальше `WindowOp::Exit` от `Session` (C5 шаг 6), у `Guard` потоков нет.
