# msg.rs: Servers (языковые серверы), Г2

Компонент - нынешний `lsp::language_servers::Servers` (поле `App::lsp`). Держит копии `(path, revision, snapshot, language, supported)` открытых текстов (3.5а: `Opened`/`Edited`/`Closed`/`Moved`/`Resynced`), вопросы спрашивающих `asked: HashMap<RequestId, (Asker<Servers>, Question)>`, ждущие отправки текста `Symbols`/`Inlays` (последний о файле), отложенный вопрос о местах, вопрос нехватке `needing: HashMap<Ticket, module>`, паузу набора `due` (срок). Признак окна просмотра (`review_base: bool`) - при создании (Р1, константа окна).

## Сообщения `ServersMsg`

| Вариант | Поля | Кто шлёт | Зачем |
|---|---|---|---|
| `Ask` | `question: Question, scan: bool, asker: Asker<Servers>, fresh: Option<Asker<Servers>>` | Nav, Hints, Diag | вопрос серверу о тексте `(question.file, question.revision)`; `Question { language, file, revision, text, position, at, kind: Kind }` строится спрашивающим по своей копии снимка (`Question::of(snapshot, ..)` вместо `Question::at(editor, ..)`); `scan` - только серверу, закончившему первый скан; `fresh` - право второго ответа (подсказка у слова, ссылка под Ctrl): ответил кэш - свежий ответ сервера, если он другой, иначе `Refused(Gone)`; ответа в кэше нет - `Refused(Gone)` сразу; отказ по `asker` - право брошено, спросивший снимает его билет сам |
| `Cancel` | `kind: Cancelled, ticket: Ticket` | Hints (дополнение снято без выбора) | отменить ждущий вопрос вида `kind` с билетом `ticket` (`lsp.cancel(..)`); вопрос того же вида от того же спрашивающего `Servers` отменяет сам (Р2) |
| `Provided` | `module: usize, command: Result<Option<Program>, String>` | поток "сервер языка" (свой; `lost` - `Err`) | команда готова или не поставилась |
| `Reply` | `id: u64, message: serde_json::Value` | поток чтения сервера (свой, `fx.stream`) | сообщение сервера |
| `Stopped` | `id: u64` | поток чтения сервера (свой; последний ответ, он же `lost`) | процесс сервера завершился |
| `Answered` | `Ticket, Answer` (`Present`, `Installed`, `Dropped` - Need) | Need | ответ на `NeedMsg::Server` (генерирует `components!`) |

`Kind` (нынешний `language_servers::Kind`, без `editor`): `Places(Places)` (место - `Question.at`, точку списка держит `Nav`), `Target(WordSpan)`, `Info(WordSpan)`, `Complete`, `Signature(Call)`, `Inlays(Range<usize>)`, `Symbols`, `Fixes(Vec<Problem>)`, `Resolve(Box<CodeAction>)`, `Hierarchy(Step, Value)` (шаг иерархии; у родителей и наследников - элемент типа от сервера JSON-значением, без элемента - вопроса нет, `Refused(Gone)`; текст файла вопроса серверу не уходит). Флаг `scan: bool` (только сервер, закончивший первый скан). `Places` (И95): Ctrl+B всегда разрешает запуск отложенного сервера (`allow_start`); команды нет - вопрос ждёт её (`deferred`, по готовности команды - `Deferred` спрашивающему, неудача - `Refused(NotReady)`); сервер не запущен или не готов (запуск, первый скан) - ждёт его готовности (`wanted`, отправка вслед за `Initialize` или концом скана), остановившийся запускается заново; новый вопрос о местах отменяет прежние у всех серверов (прежнему - `Refused(Gone)`). Право второго ответа (`fresh`) - у мест и шагов иерархии: свежий ответ после ответа из кэша.
`Cancelled`: `Complete`. Вопросы спрашивающего снимаются и на `Reset(<спрашивающий>)`.

## Ответы спрашивающим (`fx.answer(&asker, ServersAnswer::..)`)

`ServersAnswer` (заморожен, plan.md 3.11):
- `Refused(Why)` - спросить некого: `NoServer` (команда пустая), `NotReady`, `NotTrigger` (знак не вызывает подсказку параметров), `NoFixes` (сервер не даёт исправлений), `Gone` (сервер остановлен, вопрос пропал);
- `Deferred` - отложенный вопрос о местах: сервер готов, спрашивающий задаёт его заново по своей копии (C10);
- `Symbols`, `Inlays` о тексте, которого сервер ещё не знает (готовится, запускается, ждёт паузы набора), ждут отправки текста; у языка нет сервера - `Refused(NoServer)`;
- ответы: `Places(PlacesQuery, Result<Vec<(PathBuf, usize, usize)>, String>)`, `Target(PathBuf, u64, (usize, usize, usize), bool)`, `Info((PathBuf, u64, WordSpan), Option<Hover>)`, `Completed(PathBuf, u64, Option<CompletionResponse>)`, `Signature((PathBuf, u64, Cursor), Option<SignatureHelp>)`, `Inlays((PathBuf, u64, Range<usize>), Vec<InlayHint>)`, `Symbols(PathBuf, u64, Option<DocumentSymbolResponse>)`, `Fixes(FixesQuery, Vec<CodeActionOrCommand>)`, `Resolved(PathBuf, u64, Option<CodeAction>)`, `Hierarchy(Step, Value)` - нынешние варианты `replies::Answer` без `Started`/`Refused` (те - у самого `Servers`).

## Адресные сообщения, которые пишет Servers

- `NeedMsg::Server { language, asker }` (C9 -> C23);
- `DiagMsg::Diagnosed { server, file, problems }`, `DiagMsg::ServerGone { id }` (C13);
- `NavMsg::ServersReady` (C14, `Reply::Rested(true)`);
- `ParseMsg::Tokens(PathBuf, u64, Vec<Token>)` (C8, заявка Г1 в этом виде; вопрос о токенах задаёт сам `Servers` после паузы набора);
- службы: `BusyMsg::{Begin, End}` (`Providing`), `BusyMsg::Set` (`Defining`, `Indexing`, `Referencing` - подпись по `activity`, только при смене), `NoticeMsg::{Show, Fail}`.

Адресаты (К14): Need, Diag, Nav, Parse - 4.

Фактов не пишет. Слушает: `Opened`, `Edited`, `Closed`, `Moved`, `Resynced` (сверка копий и серверы языков копий, C9 шаг 15), `Configured`, `ProjectClosing`, `ProjectOpened`, `DiskChanged`, `Resync`, `Reset`.
