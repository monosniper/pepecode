# Viewers: сообщения и факты (черновик `viewers/msg.rs`, Г3)

Компонент: виды вкладок без текста (картинка, видео, PDF, архив), кадр анимации, предпросмотр справа (разбор, выделение, масштаб - issues И8). Слои: `Viewer` (показан вид), `Preview` (фокус у предпросмотра, И100). Держит показанное в обеих панелях (`Fact::Shown { path, other }` от `Panes`) и копию открытых текстов для предпросмотра (`Opened`/`Edited`/`Closed`/`Resynced`).

| Вариант | Поля | Кто шлёт | Цепочка |
|---|---|---|---|
| `Act` | `Act` (`ViewZoomIn/Out/Toggle`, `ArchiveUnpack`, `Caret*`/`List*` для прокрутки) | Keymap | C30 |
| `Press` | `target: ViewTarget (Play / Zoom(ZoomButton) / Picture / Unpack / Thumb(usize) / Player), at: (f64, f64)` (точка окна) | Mouse | C30 |
| `Pan` | `at: (f64, f64)` (точка окна; сдвиг - от прошлой точки у `Viewers`) | Mouse (протяжка картинки) | C30 |
| `Wheel` | `pane: Pane (Own / Other - панель `Shown.path` / `Shown.other`), at: (f64, f64), wheel: WheelInput` | Mouse | C30, C27 |
| `PreviewPress` | `at: (f64, f64), link: Option<usize>` (номер ссылки кадра; нажатия подряд считает `Viewers`, И100) | Mouse | C30 |
| `PreviewDrag` | `at: (f64, f64)` | Mouse | C30 |
| `Release`, `PreviewLeave` | - | Mouse | C30, C37 |
| `Copy` | - | Keymap (`EditCopy` в слое `Preview`) | C30, C33 |
| `TogglePreview` | - | Keymap (`ViewPreview`) | C30 |
| `Decoded` | `path: PathBuf, picture: Result<Picture, String>` | поток (свой) | C30 |
| `PdfOpened` | `path: PathBuf, read: u64, pages: Result<Vec<(f32, f32)>, String>` (номер чтения; очередь просьб потоку отрисовки остаётся у `Viewers` - `Sender` в сообщении запрещён, К13) | поток (свой) | C30 |
| `PdfPage` | `path: PathBuf, job: Job, picture: Arc<Picture>` | поток (свой) | C30 |
| `ArchiveListed` | `path: PathBuf, listing: Result<Listing, String>, target: String` | поток (свой) | C30 |
| `Video` | `path: PathBuf, frame: Result<Picture, String>, info: String` | поток (свой) | C30 |
| `Unpacked` | `path: PathBuf, done: Result<PathBuf, String>, next: String` | поток (свой) | C30 |
| `Previewed` | `path: PathBuf, revision: u64, preview: Option<Preview>, images: Images` (`None` - разбор упал; кэш картинок разбора возвращается, И100) | поток (свой) | C30 |
| `Answered` | `Ticket, Answer` (`Present`/`Installed`/`Dropped` - Need; `Copied`/`Refused` - Board) | генерирует `components!` | C30, C33 |

Факты: не пишет. Принимает: `Opened`, `Edited`, `Closed`, `Resynced` (виды открытых не текстов, которых нет, читаются заново - после своего сброса), `Shown`, `Moved`, `DiskChanged` (вид по пути из `tabs` читается заново, `lost` - все, issues И17), `Configured`, `Reset`; срок - шаги PDF и архива.
Адресаты (К14): Need - 1; службы: Busy, Notice, Board.
