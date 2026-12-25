## Мелкие

| № | файл:строка | суть | как чинить |
|---|---|---|---|
| 21 | `crates/lib/src/files/file_moves.rs:256` | `let _ = copy_attributes(...)` сознательно: по докблоку владельца и атрибуты передают "если файловая система их хранит", chown без прав всегда падает; содержимое не теряется, теряется лишь запись в журнал | `if let Err(e) = ... { log!(...) }` для ошибок, кроме EPERM/ENOTSUP |
| 22 | `crates/lib/src/infra/process.rs:316` | было в прогоне 1 (#23, спорное): без `watch` после выхода программы цикл ждёт закрытия каналов до `timeout` (OUTPUT_GRACE только при `watch`); ожидание вывода сознательное, сценарий с фоновым потомком без наблюдения (git) не показан | при желании `deadline.min(elapsed + OUTPUT_GRACE)` и без `watch` |
| 30 | `crates/lib/src/search/files.rs:74` | `output_in_repository(root, &arguments, timeout)` не знает об `is_stale`: устаревший `ls-files` работает до конца, обычно доли секунды, а предел 20 с | читать через `git::command` и убивать процесс, когда `is_stale()` |
| 34 | `crates/lib/src/search/project_search/scan.rs:311` | Было в прогоне 1 (#40, спорное): что файлы больше 2 МБ и нечитаемые пропускаются, написано в докблоке `search_file`; показывать ли их счётчик, решается в интерфейсе |  |
| 49 | `crates/pepe/mut/mixed_bugs.txt:40` | мутант 07: `.is_none_or(...)` даёт `bool`, у него нет `.filter(\ | _\ |
| 57 | `crates/pepe/src/disk/mod.rs:677–689` | Комментарий "итоги идущих записей не придут" неверен: записи `Writes` обязательны и `cancel_all_of` их не роняет (works.rs:323). Сверка до итога не страшна: нынешний текст считается своим (`contents`, check.rs:78) | поправить комментарий |
| 62 | `crates/pepe/src/scenarios/acceptance.rs:82` | `set_mode(0o000)` без `permissions_are_enforced()`: под root тест пустой (как #72 прогона 1 в rules.rs, там исправлено) | `if !permissions_are_enforced() { return; }` |
| 63 | `crates/pepe/src/scenarios/disk.rs:575` | Было в прогоне 1 (#260): общий `total_count > 0` проверяется, ноль паник на отдельном пути не ловится | `assert!(panic_count > 0, "{path_name}")` на путь |
| 64 | `crates/pepe/src/scenarios/git_changes.rs, git_branches.rs:49, 50` | `output()` зовёт `git` с настройками машины; в прогоне 1 (#258) починен только помощник vcs.rs:159 (`GIT_CONFIG_GLOBAL=/dev/null`), здесь его не взяли | общий помощник git из vcs.rs |
| 65 | `crates/pepe/src/scenarios/git_merge.rs:83, 323` | `Command::new("git")` для merge/cherry-pick без `GIT_CONFIG_GLOBAL=/dev/null`, как в `vcs::git` (vcs.rs:159); то же git_points.rs:234, git_remote.rs:53: глобальный gpgsign/rerere на машине ломает тест | общий помощник с изоляцией из vcs.rs |
| 66 | `crates/pepe/src/scenarios/harness/fake_system.rs:508, 526` | `is_truncated` из настоящего `project_files` перетирается `state.scan_is_truncated` (`..project_files(...)` после явного поля); `is_incomplete` - так же: подделка, сценария в тестах нет | `is_truncated: is_truncated \ |
| 67 | `crates/pepe/src/scenarios/input_routing.rs:493` | `hovered == None` в точке `WIDTH - 88.0` без проверки, что без окошка там кнопка заголовка: тест пройдёт и при сдвиге кнопок | сначала навести без окошка и увидеть кнопку |
| 68 | `crates/pepe/src/scenarios/nav.rs:726-730` | после `panic_component(Nav)` проверено только `[]`, возврат значков после новой структуры не проверен | ответить новой структурой и ждать `[(5, true)]` |
| 69 | `crates/pepe/src/scenarios/panics.rs:727, 780` | `(_, Deadline) => Err(NO_DEADLINE)`, `(_, Subscribed) => Err(...)`: новый компонент со сроком/подпиской молча без сценария | перечислить компоненты явно |
| 70 | `crates/pepe/src/scenarios/replay.rs:634` | `create_dir_all` + `changed(&[(path, appeared)])`: новые каталоги не сообщаются, настоящее наблюдение сообщило бы; достоверность записи теста | сообщать созданные каталоги |
| 71 | `crates/pepe/src/scenarios/servers.rs:743-775` | было в прогоне 1 (#286), не исправлено: `for reversed in [false, true]` с `Harness::new` и без `h.check()` | `h.check()` в конце круга |
| 72 | `crates/pepe/src/scenarios/session.rs:1305, 1343` | `has_panicked` только печатается; не проверено, что хоть один шаг сработал и что шаг 11 уже не срабатывает | assert, что последняя точка не сработала |
| 73 | `crates/pepe/src/scenarios/status.rs:757-768` | после неудачной первой записи не проверено, что ошибка показывалась (`notice()` до второй записи) | assert notice после `finish(first_write)` |
| 74 | `crates/pepe/src/scenarios/status.rs:786-789` | `for right_text in right_texts` пустой - тест проходит без сведений справа | `assert!(right_texts.count() > 0)` |
| 75 | `crates/pepe/src/scenarios/texts.rs:602` | после правого щелчка не проверено, что меню открылось; Esc фокус вернёт и без меню | `open_menu(h).expect(...)` |
| 76 | `crates/pepe/src/scenarios/updates.rs:710` | при `is_interrupted` проверено `should_restart() == false`, но не `should_close() == false` после settle | assert `!should_close()` |
| 82 | `crates/pepe/src/settings_screen/view.rs:21` | вид живёт в памяти процесса, читают его только сценарии (`scenarios/harness/words.rs:43`); в журнал/файлы не пишется, токен и так лежит в поле того же процесса; реально только неверный смысл поля (подписан как узел) | публиковать `gitlab` только при `!edits_token`, поправить doc |
| 99 | `crates/ui/src/draw/parts/settings/mod.rs:109` | было в прогоне 1 (#376, СПОРНОЕ): единственный создатель `settings_screen/form.rs:121 pinned: 0`, возможность не используется | убрать `pinned` из вида и раскладки или начать пользоваться |
| 100 | `crates/ui/src/draw/parts/settings/row.rs:129` | мёртвый код: в pepe/lib нет ни одного `Control::Value(` (есть Button, Cards, Group, Link, Note, Segments, StatusIcon, Stepper, Tile, Toggle) | удалить вариант `Control::Value` и его ветки (row.rs:26, 129, 183, 404) |
| 110 | `.github/workflows/ci.yml:44` | `PEPE_MEASURE: frames,floats,drag,live`, а в measure/mod.rs:50-61 ещё diff, request, redraw, wrap, completion, ranking, grammars, highlighting; выбор похож на сознательный, но регрессии времени этих групп CI не ловит | добавить нужные группы в `PEPE_MEASURE` или комментарием назвать, почему их нет |
| 111 | `.github/workflows/release.yml:72, 110` | шапка: "Запуск вручную только собирает и проверяет", а `draft` и attest стоят на `if: github.ref_type == 'tag'`: workflow_dispatch, выбранный на метке, заведёт черновик | условие `github.event_name == 'push' && github.ref_type == 'tag'` или поправить комментарий |
| 112 | `CLAUDE.local.md:8` | было в прогоне 1 (#127), не исправлено: "(необязательные зависимости `crates/lib/Cargo.toml`)", а там только `tree-sitter = "0.27"`; версии в `[grammar] version` языков (ARCHITECTURE.md:18, 162) | "запускать после смены `[grammar] version` в `languages/*/language.toml`" |
| 114 | `README.md:55` | README: "Первая установка держится на HTTPS и контрольной сумме", а install.sh:74-79 сверяет подпись `minisign` и пишет, что без него подпись не проверена | одной фразой упомянуть `minisign` в README |
| 115 | `crates/core/src/buffer.rs:525` | было в прогоне 1 (#129, спорное), не исправлено: `line.to_string().trim_end_matches(['\n', '\r']).to_owned()` - две аллокации; рядом уже есть `without_line_break` | `without_line_break(line).to_string()` |
| 116 | `crates/core/src/buffer.rs:563` | `between` делает `self.text.slice(char_index(start)..char_index(end))`: ropey паникует при start > end или за концом; в докблоке не сказано | дописать в докблоки "паникует, если ..." |
| 117 | `crates/core/src/buffer.rs:679` | было в прогоне 1 (#130, спорное): `of_bytes` - то же тело, что `buffer` (607) | `buffer(name, content: impl AsRef<[u8]>)`, `of_bytes` удалить |
| 120 | `crates/core/src/editor/mod.rs:618-625` | было в прогоне 1 (#133, спорное), не менялось: O(свёртки × курсоры) в `folds.retain`, заметно только на тысячах курсоров и свёрток | отсортировать `caret_lines` и искать `partition_point` |
| 121 | `crates/core/src/editor/typing.rs:731` | цикл из четырёх `Command::Move` без ассертов: тест ловит только панику на `\r\r\n` | после каждого движения `assert_eq!(editor.caret_position(), ...)` |
| 122 | `crates/core/src/editor/wrap.rs:544` | было в прогоне 1 (#134, спорное): `entries.remove/insert` по `breaks_by_line` только для строк со сменившимися подсказками (`rewrap_lines` из `set_inlays`), K и N малы | собрать новый Vec слиянием, если замер покажет |
| 123 | `crates/core/src/editor/wrap.rs:606` | `step_by(97)` - сознательная выборка на 60 000+ строк, имя `every_line_...` обещает больше | переименовать или сравнивать все строки |
| 125 | `crates/lib/src/chat/mod.rs:495` | у NotebookEdit нет ключа из `keys`, и `main_text` отдаёт `other.to_string()` - весь JSON, обрезанный до 160: путь виден, хоть и некрасиво | добавить `"notebook_path"` в `keys` |
| 126 | `crates/lib/src/chat/mod.rs:508` | `.filter_map(block["text"]).collect()` склеивает блоки без разделителя; от итога берётся только первая строка для сводки | `.collect::<Vec<_>>().join("\n")` |
| 127 | `crates/lib/src/config/settings.rs:485` | `set` пишет `{key} = {value}` как есть; значение с " #" (команда `claude`, `gitlab`) при чтении обрежется `strip_comment`, с переводом строки - разорвёт файл; значения из страницы настроек такого обычно не дают | проверять `strip_comment(value) == value` и отсутствие `\n`, иначе брать в кавычки или отказывать |
| 129 | `crates/lib/src/config/settings.rs:644` | `template_names_every_setting` проверяет три ключа и цвета, а не "каждую настройку" | сверять с полным списком ключей `plain`/`indent`/... или переименовать |
| 131 | `crates/lib/src/diag/checks.rs:735` | `changed("planted");` без ассерта; суть теста (жертва цела) проверяется следующей строкой | `assert_eq!(changed("planted"), Some(HashSet::from([1])))` |
| 132 | `crates/lib/src/diag/checks.rs:744` | литерал `Check { name: "тест", ..., extensions: vec!["php"] }` повторяет `php_check` (596) | `php_check("for f in {files}; ...")` |
| 133 | `crates/lib/src/editor/blink.rs:9` | единственный вызов (texts/visibility.rs:27) стоит после `filter(\ | _\ |
| 134 | `crates/lib/src/editor/tabs.rs:21` | все вызовы `let (rows, _) = tab_row(...)` (tab_bar_layout.rs:45, 89, 94, scenarios/tabs.rs:856) | вернуть только `rows` |
| 137 | `crates/lib/src/files/disk/save.rs:607` | тесты зовут Linux-функции без `cfg`; проект только под Linux (как #146 прогона 1) | `#[cfg(target_os = "linux")]` на такие тесты |
| 138 | `crates/lib/src/files/disk/save.rs:687` | `assert!(...is_ok())` теряет текст ошибки | `.unwrap()` |
| 140 | `crates/lib/src/files/file_ops.rs:130` | `rename_path` всегда отдаёт `FileOpResult::DestinationsChecked`, тип шире нужного | вернуть `Transfer` |
| 141 | `crates/lib/src/infra/clipboard.rs:21` | было в прогоне 1 (#158, спорное): `EMPTY_ANSWERS` - тексты ошибок smithay-clipboard, другого признака библиотека не даёт | тест на текст ошибки при обновлении крейта |
| 142 | `crates/lib/src/infra/clipboard.rs:115` | `if stop(...) == TimedOut { std::process::abort() }` без записи в журнал | `log!` перед `abort()` |
| 143 | `crates/lib/src/infra/process.rs:571` | `touch {}` с `marker.display()` без кавычек; TMPDIR с пробелом сломает тест | `quoted(&marker.to_string_lossy())` |
| 144 | `crates/lib/src/infra/process.rs:575` | `started.elapsed() < 1900ms` при `sleep 2` - запас 100 мс, под нагрузкой ложное падение | сравнивать с появлением маркера или поднять `sleep` |
| 145 | `crates/lib/src/infra/process.rs:649` | `let _ = launch(...)`: если `sh` не запустился, тест падает на "канал потомка закрыт" | `launch(...).unwrap()` или ассерт на ожидаемую ошибку срока |
| 146 | `crates/lib/src/infra/util.rs:82` | было в прогоне 1 (#160): текст исправлен - `Kind::read` для текста идёт через `read_regular` (открытый файл); `regular` остался у нетекстовых видов (kind.rs:57), а архив открывается заново `File::open` (archive.rs:202): подмена каналом между ними - надуманный случай | отдавать `File` из проверки или звать `read_regular` у просмотрщиков |
| 147 | `crates/lib/src/infra/util.rs:177` | `is_process_alive` в platform/other.rs - всегда `true`, брошенные каталоги вне Linux не убираются; проект только под Linux | - |
| 148 | `crates/lib/src/keymap/defaults.rs:575` | `self.shortcuts(action)` = `shortcuts_in(&self.table(), ..)` на каждое действие, но `labels()` зовётся один раз на чтение настроек (config/mod.rs:72) | собрать `table()` один раз перед циклом |
| 149 | `crates/lib/src/keymap/defaults.rs:648` | `start` всегда `index + 1` прошлой запятой, а следующая запятая не раньше: `if index < start { continue; }` недостижимо | убрать ветку |
| 150 | `crates/lib/src/keymap/edit.rs:6` | единственный вызов `edit(action, false)` (texts/edit.rs:110): ветки `CaretSelectNext if ctrl` и `CaretDropLast if !ctrl` мёртвые | убрать параметр `ctrl` |
| 151 | `crates/lib/src/keymap/keys_page.rs:178` | `Bindings::default().overlaps()` в каждом `ChipData::new`, но он строится раз на сборку вида и на щелчок (`slot`), не на кадр | кэшировать перекрытия умолчания в `OnceLock` |
| 152 | `crates/lib/src/keymap/keys_page/shortcut_check.rs:53` | `ShortcutCheck::Forbidden(Phrase::FixedAct(&action.name()).to_string())` повторено со строки 31 | общий помощник `fixed(action)` |
| 153 | `crates/lib/src/lang/completion/words.rs:185` | выше `line - N..line` (N строк), ниже `line + 1..line + N` (N-1 строк); на подбор слов почти не влияет | `line + 1..line + 1 + NEARBY_LINES` |
| 155 | `crates/lib/src/lang/grammars.rs:132` | `read_text(...).unwrap_or_default()`: ошибка чтения `.scm` неотличима от отсутствия, а `load` кэширует такой `Ok` (grammars.rs:68-69) до перезапуска; сценарий - EIO/EACCES на одном файле, редкость; check_grammars (#124) по той же причине не называет причину | вернуть ошибку чтения, кроме NotFound, и не кэшировать её |
| 156 | `crates/lib/src/lang/mod.rs:1` | первая строка - 125 символов при обычных 100 | перенести по ширине |
| 159 | `crates/lib/src/lsp/questions.rs:20` | `parse(...).flatten()` - ошибка разбора ответа неотличима от пустого, пользователь видит "ничего не найдено" вместо ошибки сервера | `Result<Option<..>, String>` и запись ошибки в журнал |
| 160 | `crates/lib/src/lsp/registry/install.rs:554` | абсолютное имя код уже отвергает (`dir.strip_prefix(servers)` в install.rs:117-127), не хватает только случая в тесте | добавить `"/etc"` в список имён теста |
| 161 | `crates/lib/src/lsp/registry/install.rs:584` | `sleep(200ms)` и `!install.is_finished()`: под нагрузкой тест может только ложно пройти, не упасть | ждать маркер начала ожидания замка со сроком |
| 162 | `crates/lib/src/lsp/registry/install.rs:597` | тест проверяет строку `--speed-limit 1024 --speed-time 60` в аргументах подставного curl, а не поведение - для подставного curl иначе и нельзя | - |
| 163 | `crates/lib/src/lsp/registry/mod.rs:164` | `builtin()` собирает `SERVERS.iter().map(entry).collect()` на каждый `entry(module, ..)`, но зовётся при разборе настроек/запуске сервера, не на горячем пути | `static BUILTIN: LazyLock<Vec<ServerEntry>>` |
| 164 | `crates/lib/src/lsp/registry/mod.rs:636` | `self.command.split_whitespace()` (mod.rs:326, process.rs:482): путь с пробелом в команде сервера не задать; обход - ссылка или `~/` | разбор слов с кавычками (shell-words) в обоих местах |
| 165 | `crates/lib/src/lsp/rename.rs:76` | клиент не объявляет `workspace.workspaceEdit.documentChanges`, а разбор его понимает; лишний разбор безвреден, серверы и так шлют `changes` | объявить `document_changes: Some(true)` или не держать лишнюю ветку |
| 166 | `crates/lib/src/lsp/rename.rs:93` | `text_edits(edit, uri)` (diag/fixes.rs:45) на каждый URI заново фильтрует все `documentChanges`, плюс `edits.contains` квадратичен; даже на тысяче файлов это миллионы сравнений, заметной задержки нет | собрать правки за один проход в `HashMap<&Uri, Vec<_>>` |
| 167 | `crates/lib/src/lsp/sync.rs:18` | при `change = NONE` `accepts_ranges` даёт false, и серверу, который просил не синхронизировать, уходит весь текст; ломаться тут нечему, сервер лишний `didChange` проигнорирует | вернуть из `accepts_ranges` перечисление None/Full/Incremental и при None не слать `didChange` |
| 168 | `crates/lib/src/nav/locations.rs:23` | Было в прогоне 1 (#181, спорное). Связь с `USAGE_KINDS` из pepe/src/popup/menu.rs:28 держится только на комментарии, ошибки нет | тест, что число битов `usage_kinds` равно `USAGE_KINDS.len()` |
| 169 | `crates/lib/src/platform/linux.rs:510` | `if setxattr(...).is_err() { return; }`: и EINVAL от неверного формата ACL, и любая другая ошибка засчитывают тест как пройденный | пропускать только при `ENOTSUP`/`EOPNOTSUPP`, на остальном падать |
| 170 | `crates/lib/src/platform/linux.rs:545` | `format!("echo $$ > '{}'", file.display())`: путь из TempDir в одинарных кавычках, тест сломается, только если в TMPDIR есть `'` | передать путь сценарию аргументом: `sh -c 'echo $$ > "$1"' sh <путь>` |
| 171 | `crates/lib/src/platform/linux.rs:562` | `let _ = chown(...)`: без root владелец не меняется, и проверка `owner == old_owner` проходит сама собой | честно назвать это в имени теста или проверять отдельно под root |
| 172 | `crates/lib/src/platform/linux.rs:577` | `USER == "root" \ | \ |
| 173 | `crates/lib/src/platform/mod.rs:52` | в ci.yml собирается только ubuntu; вариант `other.rs` не компилируется ни разу, отсюда #174 | добавить `cargo check --target x86_64-pc-windows-gnu -p pepe-lib` или `cfg`-проверку в CI |
| 175 | `crates/lib/src/platform/other.rs:87` | заглушка `true` бережёт чужие каталоги: недокачанное на этих системах не удаляется. Остальное в `other.rs` тоже не работает (`home()` возвращает None) |  |
| 176 | `crates/lib/src/platform/other.rs:111` | `false` в files/file_moves.rs:167 запрещает переименование только со сменой регистра на нечувствительной к регистру ФС; на неподдерживаемой системе это неважно | `std::fs::canonicalize` или `same-file`, если понадобится |
| 177 | `crates/lib/src/platform/other.rs:115` | `Ok(())` без сброса на диск: `copy_and_remove` (file_moves.rs:324) удалит исходник до того, как копия окажется на диске. Касается только неподдерживаемых систем | `File::open(dir)?.sync_all()`, где это работает |
| 179 | `crates/lib/src/popup.rs:9` | одни модули импортируют `pepe_ui::text`, другие `crate::text`; это только единообразие |  |
| 180 | `crates/lib/src/search/files.rs:78` | обход, оборванный `is_stale`, неотличим от полного, но такой ответ вызывающий отбрасывает; последствий нет | описать в докблоке |
| 183 | `crates/lib/src/search/project_search/replace.rs:88` | `save::replace` ставит `encoding: None`, и кодировка влияет только на резервную копию HeldCopy (save.rs:452). Кодировку и так угадали по тем же байтам, угадается та же | вариант `replace` с `Some(self.encoding)` |
| 186 | `crates/lib/src/session/projects.rs:28` | `.ok()`: отказ в доступе к списку недавних неотличим от его отсутствия; данные не теряются, список просто пуст | писать в журнал всё, кроме NotFound |
| 187 | `crates/lib/src/updates/description.rs:102` | старый curl не соблюдает `--max-filesize` при chunked-ответе, и тогда предел - общий `OUTPUT` 256 МБ; адрес свой, по https | ограничить чтение в `fetch` своим пределом |
| 189 | `crates/lib/src/updates/public_key.rs:15` | `PUBLIC_KEY.is_empty() \ | \ |
| 190 | `crates/lib/src/updates/tests.rs:492` | `mkdir {running} \ | \ |
| 191 | `crates/lib/src/updates/tests.rs:585` | код 77 есть в download.rs:51, а в списке теста `[22, 23, 35, 37, 51, 58, 60]` его нет | добавить 77 |
| 192 | `crates/lib/src/updates/tests.rs:628` | PID завершённого `true` могут занять снова между `wait` и проверкой; на практике почти невозможно |  |
| 193 | `crates/lib/src/updates/tests.rs:632` | в тесте `.{OLD}.{process}.pepe-update` без номера попытки, а рабочий формат `.{version}.{attempt}.{pid}.pepe-update`; разбор `rsplit_once('.')` понимает оба | собирать имя той же функцией, что и `new_download_directory` |
| 194 | `crates/lib/src/vcs/git.rs:194` | `(digits / 100 * 60 + digits % 100) * 60` переполняется при поясе больше ~1.5e17. Паника только в debug, в release значение заворачивается, и время коммита выходит неверным | `checked_mul`, а пояс вне ±2400 считать нулём |
| 195 | `crates/lib/src/vcs/git.rs:560` | `hostile.has_program_run();` без пояснения: вызов сбрасывает метку перед проверкой | комментарий или отдельный метод `reset` |
| 196 | `crates/lib/src/vcs/git.rs:727` | комментарий "Полосы изменённых строк удаление не красит." стоит в конце теста, а ассерта под ним нет | дописать ассерт или удалить комментарий |
| 199 | `crates/lib/src/vcs/merge_requests.rs:531` | в цикле адресов `result =` перезаписывается, и ошибка ssh пропадает, остаётся только ошибка https | склеивать ошибки всех адресов |
| 202 | `crates/lib/src/vcs/user_command.rs:166` | `"ssh" -i key` или `'/usr/bin/ssh'` в кавычках не узнаются, и `BatchMode` не добавляется; stdin закрыт, будет отказ или ожидание до срока | снимать кавычки с первого слова |
| 203 | `crates/lib/src/viewers/archive.rs:492` | `let _ = fs::remove_dir_all(target)`: недоудалённое остаётся без сообщения, следующая попытка упадёт на `create_dir` с понятной ошибкой | писать ошибку удаления в журнал |
| 205 | `crates/lib/src/viewers/archive.rs:557` | `7z x -y` без `-p`: stdin - /dev/null, запрос пароля кончится ошибкой или сроком `UNPACK_TIMEOUT` | `-p-` как у unrar |
| 206 | `crates/lib/src/viewers/archive.rs:585` | `File::create_new(target)`, потом `File::create(target)` по пути: подменить его на ссылку может только тот, кто пишет в каталог пользователя | передавать в `gunzip` файл, открытый `create_new` |
| 207 | `crates/pepe/mut/mixed_bugs.txt:88` | заголовок `## Переходы, реализации, значки методов.` последней строкой, мутантов под ним нет | удалить или перенести |
| 209 | `crates/pepe/src/changes/index.rs:252` | `Refused { log, .. }` отбрасывает `output`: если git пишет в stdout, сообщение пустое. У add/restore такое редко | как в user_command.rs:120: при пустом `log` брать `output` |
| 213 | `crates/pepe/src/config/msg.rs:13` | Было в прогоне 1 (#224, спорное), в коде то же: `ToggleLanguage` шлют только сценарии, прод-`handle` его штатно обрабатывает | пометить вариант как тестовый или убрать, если переключение языка не нужно в UI |
| 214 | `crates/pepe/src/diag/fixes.rs:108` | `Refused(_) => Vec::new()` ведёт к подсказке "исправлять нечего"; отказ сервера по сути то же для пользователя, текст причины теряется | при `Refused` показать причину вместо `NothingToFix` |
| 216 | `crates/pepe/src/diffs/comparison.rs:187–196` | `longest_line` проходит обе версии, но зовётся только из `max_left` (page.rs:553) на горизонтальную прокрутку; заметно лишь на очень больших файлах | считать один раз при сборке `ComparedTexts` |
| 217 | `crates/pepe/src/diffs/comparison.rs:552` | `committed` при каждом `refresh` читает версию заново, но через постоянный `cat-file`-процесс (`Objects`, lib/vcs/objects.rs:118): дёшево | хранить прежнюю версию по `(commit, old_name, encoding)` |
| 223 | `crates/pepe/src/exec/area_stack.rs:54` | Было в прогоне 1 (#229): исправлено на `sort_by_cached_key`, остался `Vec` предков ради `.pop()` по разу на область; областей немного | отдельная функция корневого предка без `Vec` |
| 224 | `crates/pepe/src/exec/component.rs:106` | `Texts::next_deadline` выбирает срок сам (`min_by_key((redraw != UntilDeadline, at))`), поведение равноценно, расходится лишь с комментарием | `Deadline::nearest(...)` |
| 225 | `crates/pepe/src/exec/input/keys.rs:503` | длинная функция, стиль | вынести цикл по `handlers` |
| 226 | `crates/pepe/src/exec/input/keys.rs:504` | `Bindings::find` строит `table()` на каждый поиск, пара поисков на нажатие - копейки | кэшировать таблицу при смене `Bindings` |
| 229 | `crates/pepe/src/exec/input/pointer.rs:503` | имя `closes_menu_only` не совпадает с тем, что закрываются и строки ввода; поведение намеренное | переименовать флаг/уточнить комментарий |
| 230 | `crates/pepe/src/exec/mod.rs:514` | `Nothing` раньше `AtDeadline` у одного компонента прячет кадр только до своего срока, после него `next_deadline` пересчитывается; компонента с такой парой нет | при желании хранить время кадра в `Deadline` отдельно |
| 232 | `crates/pepe/src/exec/view.rs:255` | `f64::clamp` с перевёрнутыми границами паникует, но единственное место создания (popup/view.rs:339) границы упорядочивает: защита на будущее | конструктор `ClampedPosition` с проверкой |
| 234 | `crates/pepe/src/file_ops/mod.rs:502` | `PopupAnswer::Button { option: 1, .. }` - номер кнопки числом, сценарий files.rs:942 поведение держит | именованная константа для кнопки |
| 235 | `crates/pepe/src/files/acts.rs:203` | `_ =>` внутри ветки `TreeRename \ | TreeDelete` - это только `TreeDelete`; стиль |
| 237 | `crates/pepe/src/files/tree.rs:159` | `marked_nodes().len()` строит `Vec` ради счёта; копейки | метод счёта отмеченных |
| 239 | `crates/pepe/src/hints/breadcrumbs.rs:50` | структура может отстать от текста до нового ответа сервера - крошки неверны доли секунды и сами исправляются | сдвигать символы за правками (как в #52 прогона 1) |
| 240 | `crates/pepe/src/hints/card.rs:36, 119, 149` | карточка раскладывается и для места, и для ссылок; дешёвая раскладка нескольких строк | считать раскладку один раз и хранить |
| 242 | `crates/pepe/src/layout/view.rs:159` | `&crate::exec::ViewReader` вместо короткого имени; стиль | `views: &ViewReader` |
| 243 | `crates/pepe/src/measure/frames.rs:138` | Было в прогоне 1 (#245/246, спорное), в коде то же: `[1, 30, 3_000][index]` связано с `frame_files()` только порядком | держать множитель рядом с описанием файла |
| 245 | `crates/pepe/src/measure/work.rs:94` | запасной `.` задокументирован (комментарий над `ranking`), инструмент разработчика | печатать каталог, по которому идёт замер |
| 246 | `crates/pepe/src/nav/locations.rs:520` | Было в прогоне 1 (#248): добавлен `is_changed`, клон остаётся только на ответ, менявший строки; уйдёт вместе с починкой #61 | слать только цвета, а не все строки |
| 247 | `crates/pepe/src/nav/locations.rs:552` | `_ =>` закрывает меню на любой прочий ответ; сейчас это ровно отказ/закрытие | перечислить варианты явно |
| 249 | `crates/pepe/src/panes/mod.rs:655` | Было в прогоне 1 (#250, спорное): подсказка строится лениво (`.then(\ | \ |
| 250 | `crates/pepe/src/panes/view.rs:191, 216` | Было в прогоне 1 (#251, спорное), в коде то же: устройство API | - |
| 252 | `crates/pepe/src/popup/mod.rs:497, 502` | `dialog_state` берёт `get_mut` и помечает вид, даже если колесо/отпускание ничего не поменяли; лишний пересчёт | менять через `get` и `get_mut` только при изменении |
| 253 | `crates/pepe/src/preview/mod.rs:470` | `String::from_utf8_lossy` - имена не в UTF-8 в ссылках markdown практически не встречаются | декодировать в `OsString` (`OsStringExt::from_vec`) |
| 254 | `crates/pepe/src/preview/mod.rs:512` | `Answer::Failed => {}` - только паника `open_url` | показать `internal_error` |
| 257 | `crates/pepe/src/scenarios/appearance.rs:509` | `_ => unreachable!()` после фильтра по иконкам; стиль | `find_map` с `if let Mark::Icon` |
| 258 | `crates/pepe/src/scenarios/appearance.rs:675` | `for reversed in [false, true]` повторяет `in_both_orders` | использовать помощник |
| 259 | `crates/pepe/src/scenarios/branches.rs:156` | `h.path("")` кончается на `/`, поэтому `-origin.git` лежит внутри проекта, ручной `remove_dir_all` после ассертов; на работу теста не влияет | `h.path("").parent()` или отдельный tempdir с guard |
| 260 | `crates/pepe/src/scenarios/claude_chats.rs:550` | дубль подготовки стенограммы в тестах | помощник |
| 261 | `crates/pepe/src/scenarios/colors.rs:647` | `assert_eq!(h.run_works().len(), 4)` - число без пояснения, итоги отброшены | именованное число/проверка состава |
| 263 | `crates/pepe/src/scenarios/diag.rs:677` | берётся `["diagnostics"][0]` без проверки длины | `assert_eq!(...len(), 1)` |
| 264 | `crates/pepe/src/scenarios/diag.rs:730` | повтор построения `long_text` | помощник |
| 265 | `crates/pepe/src/scenarios/diag.rs:811` | нет шага "сломанная проверка починилась - замечания вернулись" | добавить шаг |
| 267 | `crates/pepe/src/scenarios/files.rs:147` | права каталога не вернутся при панике до `set_permissions` - уборка tempdir падает | guard, возвращающий права в `Drop` |
| 268 | `crates/pepe/src/scenarios/files.rs:1539` | `h.listed().len() == 2` вместо путей | сравнить пути |
| 269 | `crates/pepe/src/scenarios/files.rs:1689` | `is_in_sight` проверяет только нижний край | проверять и верх |
| 270 | `crates/pepe/src/scenarios/files.rs:1711` | `while count < 40` без предела: при регрессии зависнет | предел кругов с `panic!` |
| 271 | `crates/pepe/src/scenarios/git_changes.rs:523` | не проверено, что окошки ветвей/поиска открывались | `assert!` после каждого открытия |
| 272 | `crates/pepe/src/scenarios/git_history.rs:37, 43` | `refresh`/`press` повторяются в соседних файлах сценариев: дубль тестовых помощников | вынести в harness |
| 273 | `crates/pepe/src/scenarios/git_points.rs:38, 70, 74` | `output`/`write`/`read` повторяют помощники других сценариев, сигнатуры `read` разные | вынести в harness |
| 274 | `crates/pepe/src/scenarios/harness/fake_system.rs:662–664` | было в прогоне 1 (#266), не менялось: `_ if computed_reply.is_some() => ...unwrap()` | `if let Some(..) = computed_reply` до match |
| 275 | `crates/pepe/src/scenarios/harness/fake_system.rs:574` | было в прогоне 1 (#268): `from_initialize(&mut capabilities.clone())` на уже собственном значении | `mut capabilities` без clone |
| 276 | `crates/pepe/src/scenarios/harness/fake_system.rs:646` | `visible_bytes` обходит каталог на каждый `ask_server`, нужен только `default_reply`: скорость тестов | считать лениво в ветке default_reply |
| 277 | `crates/pepe/src/scenarios/harness/fake_system.rs:943` | `&token[token.len() - 4..]` - байтовый срез, маска отличается от `connections::masked`; токены в тестах ASCII | звать `masked` из lib |
| 278 | `crates/pepe/src/scenarios/hints.rs:630` | `assert_ne!(block_rows, narrow_rows)` после Ctrl+колесо: не проверено, в какую сторону сменился кегль | `assert!(<)`/`>` |
| 279 | `crates/pepe/src/scenarios/hints.rs:642` | ссылка ищется точкой `rect.x + 14.0`: при смене отступов карточки тест упадёт не по делу | брать место ссылки из нарисованного |
| 280 | `crates/pepe/src/scenarios/hints.rs:661` | `send_problems` собирает замечания вручную, частично как `Harness::problems` | использовать помощник |
| 281 | `crates/pepe/src/scenarios/hints.rs:721` | ручной `for reversed` без `pepe_core::local_revisions(1)`, в отличие от `in_both_orders` (harness/mod.rs:102); `check()` есть | сбросить ревизии в начале круга |
| 282 | `crates/pepe/src/scenarios/input_routing.rs:520` | отпускание при скрытии и `release` у теста идут подряд, тест их не различает | проверить захват до `release` |
| 283 | `crates/pepe/src/scenarios/keys_table.rs:485` | `var_os("PEPE_ACCEPT").is_some()`: и `PEPE_ACCEPT=0` переписывает таблицы | сравнивать с "1" |
| 285 | `crates/pepe/src/scenarios/keys_table.rs:492` | `filter_map(split_once(" \ | "))` молча выкидывает строку без разделителя в принятой таблице |
| 286 | `crates/pepe/src/scenarios/keys_table.rs:612` | `search::ACTS` и `viewers::view::ACTS` сразу в `owned_actions`, без видимой области; тот же тип, что #271 прогона 1 | брать действия только видимых областей |
| 287 | `crates/pepe/src/scenarios/kinds.rs:510-526` | `count_preview_works` повторяет цикл `Harness::work` ради счёта: дубль | хук-счётчик в `Harness::work` |
| 288 | `crates/pepe/src/scenarios/language.rs:644-670` | у C `supertypes: ["B","I"]`, а у B/I `subtypes: []`: тестовые данные несимметричны; вопрос о подтипах B сейчас не задаётся | дописать обратные связи или assert симметрии |
| 289 | `crates/pepe/src/scenarios/language.rs:706-714` | `lines` по `max(method lines) + 2`: тип с `line` ниже методов или без методов дал бы выход за границы; таких данных нет | учесть `file_type.line` в max |
| 290 | `crates/pepe/src/scenarios/nav.rs:605-608` | отброшенный ответ проверен по `current_location == c.rs`, без проверки, что курсор не прыгнул в b.rs скрыто | проверить b.rs не открыт/вкладки |
| 291 | `crates/pepe/src/scenarios/nav.rs:61, 75` | было в прогоне 1 (#275), не менялось: одноимённые помощники в соседних модулях | вынести в harness |
| 292 | `crates/pepe/src/scenarios/pane_sideways.rs:509` | `end < place.x + place.width` - только сверху: прокрутка далеко за конец строки проходит | проверить и нижнюю границу (конец у правого края) |
| 294 | `crates/pepe/src/scenarios/preview.rs:538` | `assert_ne!(changed_zoom.scale, initial_zoom.scale)`: направление колеса не проверено | `>` |
| 295 | `crates/pepe/src/scenarios/preview.rs:619` | `click_times(moved_divider, 2)` в конце круга, его итог не проверяется | assert после двойного щелчка или убрать |
| 296 | `crates/pepe/src/scenarios/preview.rs:752` | перебор области с шагом 4 px без выхода по найденному: скорость теста | ранний выход |
| 297 | `crates/pepe/src/scenarios/preview.rs:776` | после Out проверено `zoom < larger`, не `== initial_zoom` | `assert_eq!(zoom(h), initial_zoom)` |
| 298 | `crates/pepe/src/scenarios/probes.rs:505` | `rows[list.selected()]` в пробном компоненте теста; пустой список в сценариях не открывается | `rows.get(..)` |
| 299 | `crates/pepe/src/scenarios/project_symbols.rs:520` | после `advance_and_wake(TYPING_DELAY - 1ms)` не проверено `queries(h) == ["ru"]`: преждевременный запрос не заметят | assert на queries до колеса |
| 300 | `crates/pepe/src/scenarios/real_system.rs:581` | `Disconnected => panic!("завершение цикла упало")` без текста паники потока (Timeout/Disconnected из #279 прогона 1 уже разделены) | передать payload через join |
| 301 | `crates/pepe/src/scenarios/rules.rs:62` | `caret_position` объявлена в нескольких сценариях | вынести в harness |
| 302 | `crates/pepe/src/scenarios/rules.rs:515` | было в прогоне 1 (#282): `thread::sleep(20ms)` ради разницы mtime, без пояснения | комментарий или поддельное время |
| 303 | `crates/pepe/src/scenarios/rules.rs:559` | `use std::os::unix::fs::PermissionsExt;` уже есть в rules.rs:4 | убрать |
| 304 | `crates/pepe/src/scenarios/rules.rs:567` | замыкание `set_mode` вместо `pepe_lib::platform::set_mode` | звать готовую |
| 305 | `crates/pepe/src/scenarios/scripts.rs:589` | ручной `filter_map(Item::Fill ...)` повторяет `exact_fills` (scripts.rs:608) | `exact_fills` + фильтр пустых |
| 306 | `crates/pepe/src/scenarios/scripts.rs:697` | `for _ in ["без переноса", "с переносом"]`: имя режима не попадает в assert | `for mode in` и `"{mode}"` в сообщениях |
| 307 | `crates/pepe/src/scenarios/search.rs:47` | три помощника с теми же сигнатурами есть в search_results.rs | общий модуль |
| 308 | `crates/pepe/src/scenarios/servers.rs:743, 767` | `if case == 0 { ... }`: поведение случая по номеру | флаг в кортеже случая |
| 309 | `crates/pepe/src/scenarios/servers.rs:813` | `while h.exec.receive_background() {}` без предела; то же status.rs:643: при регрессии зависание вместо паники | предел кругов, как MAX_WORK_ROUNDS |
| 310 | `crates/pepe/src/scenarios/session.rs:1220-1221` | было в прогоне 1 (#287), не исправлено: `0..6`/`0..12` без проверки достаточности | assert, что последняя точка не сработала |
| 311 | `crates/pepe/src/scenarios/session.rs:1283` | ручной `for reversed` без `check()` и без сброса ревизий | `in_both_orders` |
| 312 | `crates/pepe/src/scenarios/session_contents.rs:38, 46, 276, 300` | было в прогоне 1 (#288): одноимённые помощники в session.rs | вынести |
| 313 | `crates/pepe/src/scenarios/settings_screen.rs:876, 1094` | `git@git.amocrm.ru:core/core_backend.git` - настоящий рабочий адрес в исходниках редактора | `git@git.example.org:team/app.git` |
| 314 | `crates/pepe/src/scenarios/status.rs:735-740` | `UNUSED_INDICATORS = &[]` (registry.rs:311): тест сейчас пустой, это страховка на будущее |  |
| 315 | `crates/pepe/src/scenarios/symbol_rename.rs:584` | `place.y + place.height < 700.0` - только нижний край окошка | проверить и верх/лево/право |
| 316 | `crates/pepe/src/scenarios/tabs.rs:1082` | было в прогоне 1 (#293): `format!("{key:?}").contains("Pane")` | список действий явно |
| 317 | `crates/pepe/src/scenarios/tabs.rs:1114` | `resize(500, 200)` и сразу обратно, проверок в сжатом окне нет (только что не паникует, `check()` в конце) | assert раскладки в сжатом окне |
| 318 | `crates/pepe/src/scenarios/texts.rs:694` | было в прогоне 1 (#295): `let path = path.clone();` | убрать clone |
| 319 | `crates/pepe/src/scenarios/updates.rs:729` | `Harness::new(..., false)` один раз и без `check()` (тип #296 прогона 1, другой тест) | оба порядка + `check()` |
| 320 | `crates/pepe/src/scenarios/vcs.rs:696` | `}` и `///` следующей функции без пустой строки | пустая строка |
| 321 | `crates/pepe/src/scenarios/viewers.rs:847` | `assert!(a.len() == b + c)` без значений в сообщении | `assert_eq!` |
| 322 | `crates/pepe/src/search/grep.rs:589` | `grep.version += 1` при любом переносе, даже не задевшем найденное: лишняя перерисовка на редком событии | наращивать при изменении |
| 323 | `crates/pepe/src/search/mod.rs:568` | строка doc-комментария `next_deadline` длиннее соседних (>100 символов) | перенести |
| 328 | `crates/pepe/src/session/storage.rs:519` | `Fresh(true)` любого файла сбрасывает `is_copy_failure_reported`: при постоянном сбое копии одного файла сообщение повторяется после удачной копии другого; данных не теряет | признак по файлам |
| 331 | `crates/pepe/src/settings_screen/view.rs:24` | `keys_search` вне `view.rs`/`mod.rs:199` не читается никем (только мутант в `mut/mixed_bugs.txt`) | удалить поле |
| 332 | `crates/pepe/src/status/bar.rs:516` | `scale.size(6.0)` и `6.0 * scale.ui` повторены в рисовании (507-508) и в `dot_width` | вынести в константы |
| 333 | `crates/pepe/src/status/mod.rs:246` | `can_stop: true` ставит только Vcs (`vcs/msg.rs:212`), остальные издатели `false`; ошибки нет, связь на будущее | передавать владельца работы в `ActivityView` |
| 334 | `crates/pepe/src/status/view.rs:11` | было в прогоне 1 (#314, status/view.rs:11): копия осталась в `measure/redraw.rs:29` | импортировать `status::view::SPINNER_INTERVAL` |
| 335 | `crates/pepe/src/symbol_rename/mod.rs:664` | только после паники; поведение заявлено в doc `reset_after_panic` ("итога не будет") | при непустом `writes` перед сбросом `StatusMsg::Fail` "итог записи неизвестен" |
| 340 | `crates/pepe/src/texts/mod.rs:562` | было в прогоне 1 (#324, texts/mod.rs:545): `text_area(path.clone())` строится дважды, лишний clone | собрать ключ один раз |
| 342 | `crates/pepe/src/texts/open.rs:523` | при другом конце выделения на другой строке `cell_of` даёт колонку курсора - видно только курсор, без бокового сдвига; намеренное поведение, расходится лишь doc | уточнить комментарий |
| 343 | `crates/pepe/src/texts/paint.rs:731` | было в прогоне 1 (#326, paint.rs:588): `debug_assert_eq!(docs[index].head, row.line)` повторяет гарантию `binary_search_by_key` | `let Ok(_) = …` и убрать assert |
| 344 | `crates/pepe/src/texts/pointer.rs:633` | `caret_position_at` до `autoscroll`: конец выделения отстаёт на шаг прокрутки и догоняет на следующем тике; видимого вреда не подтверждено | сначала `autoscroll`, потом позиция |
| 346 | `crates/pepe/src/updates/mod.rs:572` | одинаковая сборка внутренней ошибки в нескольких местах | общий помощник |
| 348 | `crates/pepe/src/vcs/branch_actions.rs:496` | `map_err(\ | _\ |
| 349 | `crates/pepe/src/vcs/branch_actions.rs:516` | `Answer::Failed` бывает только при панике работы/закрытии очереди (`exec/work/works.rs:245`) | `StatusMsg::Fail(internal_error())` |
| 350 | `crates/pepe/src/vcs/branches.rs:493` | повторный расчёт границ строк, без замера | считать один раз |
| 351 | `crates/pepe/src/vcs/branches/rows.rs:143` | было в прогоне 1 (#333, rows.rs:118, спорное): `is_known` линейно по локальным для каждой серверной | `HashSet` имён |
| 352 | `crates/pepe/src/vcs/branches/views.rs:33` | в прогоне 1 (#336) было ложным для Window/Project/BranchLabel; `OpenedRequest`, который читает `HeadingTexts::new` (`layout/view.rs:51`), действительно не регистрируется, но сценария смены сведений запроса при открытом окошке не найдено | `views.read::<OpenedRequest>(&())` до `branches_anchor` |
| 353 | `crates/pepe/src/vcs/project.rs:442-444` | `ServiceReset` - только после паники `Requirements`; флаг сбрасывается сменой проекта (`project.rs:112`) | на `ServiceReset` сбросить `git_requirement_asked` |
| 354 | `crates/pepe/src/vcs/remote.rs:536` | `let _ = system.git(fetch…)` задумано: "Без связи остаются коммиты, известные с прошлого раза" (стр. 533) | при желании пометка "без связи" в окошке |
| 355 | `crates/pepe/src/vcs/remote.rs:600` | при `operation.is_some()` репозиторий прочитан и `git_dirs` не пуст; пустой - вырожденный случай | `close_toasts` после проверки `git_dirs` |
| 356 | `crates/pepe/src/vcs/remote.rs:616` | запись прерывания не `stoppable()` (`GitWrite::new` даёт `can_stop: false`), `Stopped` на обычном пути не приходит | отдельная ветка `Stopped` -> `OperationStopped` |
| 359 | `crates/pepe/src/viewers/mod.rs:517` | doc `next_deadline` перечисляет картинку, архив и PDF, прокрутку Markdown не упоминает | дополнить комментарий |
| 360 | `crates/pepe/src/widget/scroll.rs:506` | пробел в тестах инерции и `wheel_by_axis` | добавить тесты |
| 362 | `crates/pepe/src/widget/text_box.rs:83` | раскладка по `text()`, курсор из `input()` с неподтверждённым текстом; нужно, чтобы стрелка дошла до поля посреди набора IME, обычно её забирает IME - сценарий не подтверждён | брать курсор и раскладку из одного текста |
| 363 | `crates/pepe/tests/command.rs:8` | бинарь собран с `local-language` из dev-зависимостей, на ответы ключей не влияет (archexa сам это признаёт) |  |
| 364 | `crates/ui/build.rs:84` | все значки используют только `fill="currentColor"` (126) и `fill="none"` (300); защита на будущее | `Err` на неизвестный `fill` |
| 365 | `crates/ui/src/blame.rs:60` | тест с `-8 * 3600` ожидает ту же дату, что UTC - отрицательный сдвиг не проверен | случай, где минус меняет дату |
| 366 | `crates/ui/src/draw/canvas.rs:536-545` | было в прогоне 1 (#345, canvas.rs:538, спорное): косметика сглаживания `scrim` у пологой части скругления |  |
| 367 | `crates/ui/src/draw/canvas.rs:711-720` | было в прогоне 1 (#347, спорное): обход всей ширины волны, `fill` всё равно отсекает | пересечь `left..right` с видимыми столбцами |
| 368 | `crates/ui/src/draw/canvas.rs:509` | было в прогоне 1 (#346, спорное): `atan2` до проверки `coverage > 0.0` | сначала покрытие |
| 369 | `crates/ui/src/draw/canvas.rs:510` | было в прогоне 1 (#344, спорное): торцы дуги без сглаживания, doc "Край сглажен" | сгладить торцы или уточнить doc |
| 370 | `crates/ui/src/draw/code/inline_diff.rs:150, 195` | пословный Myers в рисовании, строки ограничены 2000 байт (`core/diff.rs:193`), замера нет | кэш по паре строк, если профиль покажет |
| 371 | `crates/ui/src/draw/code/inline_diff.rs:22` | `MAX_LINE_LEN = 10_000` и в `parts/diff.rs:34` | общая константа |
| 372 | `crates/ui/src/draw/fonts/glyphs.rs:556` | `span_index = 0` - перебор участков с начала строки до `base`; участков в строке немного | `partition_point` |
| 374 | `crates/ui/src/draw/fonts/glyphs.rs:720` | тест: `image` при промахе растеризует сам, `is_some()` не доказывает попадания в кэш | `image_cache.contains_key(&key)` |
| 376 | `crates/ui/src/draw/hover_card/text_layout.rs:137-139` | `split_word` мерит весь кусок на каждом символе - квадратично только на длинных словах без пробелов | бинарный поиск, как `Fonts::fit` |
| 377 | `crates/ui/src/draw/hover_card/text_layout.rs:392` | как #101 прогона 1 (спорное): двойная раскладка описания, ширины из кэша `Fonts` |  |
| 378 | `crates/ui/src/draw/icons.rs:38` | 1.35 px в `spec` против `stroke-width="1.35"` в сетке 16 у SVG 20 (~1.69 px) - расхождение исходника и приложения | выровнять SVG или `spec` |
| 379 | `crates/ui/src/draw/layout.rs:124` | лишняя видимость `pub` | `fn` |
| 380 | `crates/ui/src/draw/overlays.rs:506` | пробел в тесте `ShadowMask` | добавить проверку растягивания/сдвига |
| 381 | `crates/ui/src/draw/parts/blame.rs:24` | `time_range(blames)` по всем строкам файла на каждой отрисовке, на обычных файлах незаметно | считать при получении `Blames` |
| 382 | `crates/ui/src/draw/parts/changes.rs:745–748` | тест проверяет только имя и `+14`, а обещает все части | дописать проверки |
| 384 | `crates/ui/src/draw/parts/empty.rs:103` | `shrink` в рисовании без кэша, замера нет |  |
| 385 | `crates/ui/src/draw/parts/files/tree.rs:71` | `Option<bool>` для трёх режимов - читаемость | enum |
| 386 | `crates/ui/src/draw/parts/files/tree.rs:160` | было в прогоне 1 (#360, спорное): коэффициент `170` в трёх местах | константа |
| 387 | `crates/ui/src/draw/parts/find.rs:369` | `WIDEST_COUNTER` - и текст "нет совпадений", и мерка минимума; ширина берётся `max` с настоящим текстом, сбоя нет | переименовать/разделить |
| 388 | `crates/ui/src/draw/parts/find/switches.rs:15` | было в прогоне 1 (#362, СПОРНОЕ): порядок `SWITCHES` совпадает с `switches: [bool; 3]` только по договорённости, сейчас совпадает | хранить флаги в структуре с полями case/word/regex или индексировать `[bool; 3]` через `SearchToggle as usize` |
| 389 | `crates/ui/src/draw/parts/find/switches.rs:19` | было в прогоне 1 (#363, СПОРНОЕ): `UiText::MatchCase` и `KeyAction::FindCase` - одинаковые подписи двумя ключами | брать название из `KeyAction::name()` и убрать `UiText` из таблицы |
| 392 | `crates/ui/src/draw/parts/key_chip.rs:32` | было в прогоне 1 (#366, СПОРНОЕ): `self.removable && self.state != ChipState::Fixed` повторено в `width` и `remove_button` | вынести в `fn has_cross(&self) -> bool` |
| 393 | `crates/ui/src/draw/parts/key_chip.rs:45` | было в прогоне 1 (#366): Recording не исключён, но в окошке `removable: is_editable` уже без Recording, а в строках настроек Recording не бывает - сейчас не проявляется | исключить Recording в общем `has_cross` |
| 395 | `crates/ui/src/draw/parts/merge.rs:555` | `code(&Arc::clone(&laid), ..)` - лишнее увеличение счётчика, хватает `&laid` | `painter.out.code(&laid, ...)` |
| 397 | `crates/ui/src/draw/parts/modal.rs:503` | группы раскладываются от краёв без проверки, но ширина окошка задаётся вызывающим под свои постоянные надписи; сценария наложения не найдено | при пересечении ужимать или переносить правую группу |
| 398 | `crates/ui/src/draw/parts/modal.rs:633` | "Есть кнопка закрытия: тогда окошко закрывается и по Esc", а scenarios/popup.rs:188 проверяет, что без `cancel` Esc окошко не закрывает | поправить комментарий: Esc закрывает, только если у вопроса есть отказ |
| 399 | `crates/ui/src/draw/parts/popup.rs:626` | тестовая `fn window_area()` есть в popup.rs:626 и modal.rs:700 | вынести в общий тестовый модуль |
| 401 | `crates/ui/src/draw/parts/settings/card.rs:191` | `theme::NAMES.iter().zip(THEMES)`: оба `[_; 5]`, сейчас ничего не теряется; при новой теме без подписи она молча пропадёт | `const THEMES: [(UiText, UiText); theme::NAMES.len()]` - тогда компилятор потребует подпись |
| 403 | `crates/ui/src/draw/parts/settings/row.rs:588` | `blend(theme.raised, theme.text, 0x26)` - число без имени, рядом свои константы долей | константа `CHOSEN_BORDER_ALPHA` |
| 404 | `crates/ui/src/draw/parts/settings/row.rs:625` | было в прогоне 1 (#379, СПОРНОЕ): `_ => {}` в конце `match control` | перечислить варианты явно |
| 405 | `crates/ui/src/draw/parts/settings/view.rs:196` | `form_span` раскладывает все строки на каждую (form.rs:270), выходит n², но раскладка - арифметика без измерения текста, строк в разделе десятки | вернуть края всех строк одним вызовом |
| 406 | `crates/ui/src/draw/parts/viewer.rs:104` | `(height - border) as i32` в usize: при полосе высотой 0 в релизе обёртка даёт -1 и черта уходит за край, паника только в отладочной сборке | `height.saturating_sub(border)` |
| 410 | `crates/ui/src/draw/scrollbar.rs:40` | `mark_at((row, rows), (height, line), scale)` и `thumb_at(height, scale, line, (top, rows))` - разный порядок одних величин, пары одного типа | общий порядок аргументов или структура |
| 411 | `crates/ui/src/keys.rs:497` | `NONE` (пустой Vec) != `new([])` (вектор пустых строк), но сравнения `UiStyle`/`ShortcutLabels` в коде нет - последствий нет | `new` без сочетаний возвращает `NONE` или ручной `PartialEq` |
| 412 | `crates/ui/src/markdown/moved.rs:39` | при пустом коде `shorter_len == 0` и `0 >= 0` - совпадение с любым блоком, но переносится только горизонтальная прокрутка блока, у пустого её нет; видимого эффекта не найдено | `shorter_len == 0` считать совпадением, только если пусты оба |
| 413 | `crates/ui/src/table.rs:116` | `cells` создаёт `String` на каждую ячейку, но только для видимых строк (parts/table.rs:193), стоимость мала | отдавать `Cow<str>`/срезы и прерываться на последней видимой колонке |
| 414 | `crates/ui/src/text/en/mod.rs:716` | "14 days" в тексте, срок задан `POINT_LIFETIME` (vcs/points.rs:17) | фраза с числом дней из `POINT_LIFETIME` |
| 415 | `crates/ui/src/text/en/mod.rs:718` | регистр заголовков вопросов разный ("Abort the Merge?" против "Revert everything since the point?") | привести к одному стилю |
| 416 | `crates/ui/src/text/en/mod.rs:769` | "GitHub MRs do not open" - у GitHub pull requests | "GitHub pull requests do not open in the editor" |
| 418 | `crates/ui/src/text/en/phrase.rs:654` | `if value == 1 { "line" } else { "lines" }` при готовой `plural` (строка 22) | `plural(value, "line", "lines")` |
| 419 | `crates/ui/src/text/phrase.rs:535` | стиль вариантов `{ value }` против кортежных - единообразие | привести к одному виду |
| 420 | `crates/ui/src/text/phrase.rs:577` | `CheckedAt(u8, u8)` - два безымянных числа | `CheckedAt { hour, minute }` |
| 428 | `tools/arch/src/bounds.rs:515` | `to_token_stream().to_string().ends_with("Msg")`: `Box<TextsMsg>` даёт "Box < TextsMsg >" и не считается сообщением; таких аргументов сейчас нет | брать последний сегмент типа, снимая `Box`/`&` |
| 429 | `tools/arch/src/bounds.rs:586` | `visit_block` не сбрасывает `names` на вложенной `fn`: её `msg` другого типа под `match` даст ложную находку; случаев нет | в `visit_item_fn` начинать с пустых имён |
| 430 | `tools/arch/src/bounds.rs:599` | `closure.inputs.iter().for_each(shadow)` - аргумент ` | msg: FooMsg |
| 431 | `tools/arch/src/bounds.rs:628` | `visit_macro` разбирает только `matches!`, `match` внутри других макросов (`assert!`, свои) не виден | разбирать тело макросов как выражения, где получается |
| 432 | `tools/arch/src/bounds.rs:665` | `let Some(initializer) = &local.init else { return; }` до `bind`: `let msg;` не затеняет прежнее имя | вызывать `shadow(&local.pat)` и при пустом `init` |
| 433 | `tools/arch/src/bounds.rs:767` | `DefaultHandlers::visit_arm` засчитывает ветку с `if`-условием как обработчик целиком | ветки с `arm.guard.is_some()` не считать |
| 434 | `tools/replay/src/record.rs:670–676` | второе `повтор N`/`данные X` молча заменяет первое; инструмент записи сценариев | ошибка при повторе опции |
| 435 | `tools/replay/src/record.rs:728–730` | `split('+').all(is_modifier)` принимает `Ctrl+Ctrl` | проверять отсутствие повторов частей |
| 436 | `tools/replay/src/record.rs:693–694` | `.trim_end_matches('\n')` в ветке повтора и ещё раз в `Ok(..)` | оставить одно |
| 437 | `tools/replay/src/record.rs:546` | `"надо: щипок <место> 0.08"`, а `["конец"]` тоже принимается | "надо: щипок <место> 0.08 или конец" |
| 438 | `tools/replay/src/record.rs:574` | для "указатель" `PointerOptions::parse` с `(false, false, false)` отвергает любое слово, так что `rest.is_empty()` всегда истинно | убрать условие |
| 439 | `tools/replay/src/record.rs:690` | `(1..=0)` даёт пустой текст: `повтор 0` молча пишет пустой файл | ошибка при 0 |
| 440 | `tools/replay/src/record.rs:717` | `split_once(' ')` - таб после команды не делит, в остальном разборе `split_whitespace` | `split_once(char::is_whitespace)` |
| 441 | `tools/replay/src/record.rs:723` | `word.parse::<f64>()` принимает `NaN`/`inf` | проверять `is_finite()` для дробных |
| 442 | `tools/texts.py:121` | у `find_literals` нет своих тестов и шага CI - тесты | добавить проверку на образцах |

