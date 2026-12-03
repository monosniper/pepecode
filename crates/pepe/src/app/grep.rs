//! Поиск по проекту в окошке посреди экрана: ищет по мере набора, найденные строки - списком.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use pepe_core::{Cursor, Query};
use winit::keyboard::{Key, NamedKey};

use super::{App, Event, prompt::Ask};

/// Наибольшее число найденных строк в списке.
const LINES: usize = 1000;
/// Пауза после набранной буквы: поиск начинается, когда набор затих.
const SETTLE: Duration = Duration::from_millis(120);
/// Выбранная строка окошка `grep` и предпросмотр её файла, если он прочитан.
pub(super) fn shown(grep: &Grep) -> Option<(&Line, &Preview)> {
    let line = grep.lines.get(grep.picked)?;

    Some((line, grep.previews.get(&line.path)?))
}

/// Сколько байтов файлов держит кэш предпросмотра и сколько прошлых поисков помнит кэш
/// найденного: оба сбрасываются любым изменением на диске.
const PREVIEW_BYTES: usize = 16 << 20;
const SEARCHES: usize = 16;
/// Файл крупнее этого не просматривается.
const BIG: u64 = 2 << 20;

/// Найденная строка.
#[derive(Clone)]
pub struct Line {
    pub(super) path: PathBuf,
    /// Путь от корня проекта.
    pub(super) name: String,
    pub(super) line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub(super) column: usize,
    /// Строка без отступа и где в ней найденное: начало и конец в символах.
    pub(super) text: String,
    pub(super) found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub(super) colors: Vec<crate::syntax::Span>,
}

/// Состояние окошка поиска по проекту.
#[derive(Default)]
pub(super) struct Grep {
    pub(super) lines: Vec<Line>,
    /// Выбранная строка и первая видимая.
    pub(super) picked: usize,
    pub(super) top: usize,
    /// Найдено больше, чем показано.
    pub(super) more: bool,
    /// Поиск идёт.
    pub(super) busy: bool,
    /// Искомое, к которому относится список, и искомое поиска в работе.
    pub(super) query: String,
    pending: String,
    /// Прочитанные для предпросмотра файлы и те, что читаются сейчас.
    pub(super) previews: std::collections::HashMap<PathBuf, Preview>,
    loading: std::collections::HashSet<PathBuf>,
    /// Список мог устареть: диск менялся после поиска.
    stale: bool,
    /// Сколько байтов текста в кэше предпросмотра.
    preview_bytes: usize,
    /// Найденное прошлыми поисками: искомое, строки и было ли их больше; последний - в конце.
    searches: Vec<(String, Vec<Line>, bool)>,
    /// Первый видимый символ строк предпросмотра, заданный колесом вбок; `None` - строки
    /// сдвинуты сами так, чтобы найденное было видно.
    pub(super) left: Option<f64>,
    /// Первая видимая строка предпросмотра, заданная колесом; сбрасывается с выбором другой
    /// строки списка.
    pub(super) shift: Option<f64>,
    /// Прошлое нажатие на строку списка: второе на ту же строку подряд открывает её.
    clicked: Option<(std::time::Instant, usize)>,
    /// Номер последнего запроса: поток с другим номером свой ответ не присылает.
    latest: Arc<AtomicU64>,
}

/// Текст файла для предпросмотра.
pub struct Preview {
    pub(super) path: PathBuf,
    pub(super) lines: Vec<String>,
    pub(super) colors: Option<crate::syntax::Colors>,
}

/// Время, за которое второе нажатие на строку списка считается двойным.
const DOUBLE: Duration = Duration::from_millis(400);

impl Grep {
    /// Файлы на диске изменились: найденное и прочитанное для предпросмотра могло устареть.
    pub(super) fn forget(&mut self) {
        self.searches.clear();
        self.previews.clear();
        self.preview_bytes = 0;
        // Показанный список остаётся, но то же искомое при следующем открытии ищется заново.
        self.stale = true;
    }

    /// Окошко закрыто: поиск в работе отменяется, а найденное и выбранная строка остаются -
    /// окошко, открытое снова без выделения, показывает их же.
    pub(super) fn reset(&mut self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
        self.busy = false;
    }
}

impl App {
    /// Открыто окошко поиска по проекту.
    pub(super) fn grepping(&self) -> bool {
        self.prompt
            .as_ref()
            .is_some_and(|prompt| prompt.ask == Ask::Grep)
    }

    /// Сколько строк списка видно в окошке.
    pub(super) fn finder_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );

        self.painter.finder_frame(scale, area).rows
    }

    /// Нажатие мыши при открытом окошке: строка списка открывается, нажатие мимо окошка
    /// закрывает его. `true` - нажатие досталось окошку.
    pub(super) fn grep_click(&mut self) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let point = (self.pointer.x, self.pointer.y);
        let at = (self.zone == super::Zone::Pane)
            .then(|| self.painter.finder_at(point, scale, area))
            .flatten();
        match at {
            // Нажатие выбирает строку и показывает её в предпросмотре, второе подряд открывает.
            Some(Some(row)) => {
                let (index, now) = (self.grep.top + row, std::time::Instant::now());
                let double = (self.grep.clicked.replace((now, index)))
                    .is_some_and(|(at, was)| was == index && now - at <= DOUBLE);
                if double {
                    self.grep.clicked = None;
                    self.open_line(index);
                } else {
                    let page = self.finder_page();
                    self.pick_line(index, page);
                }
            }
            Some(None) => {}
            None => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Текст окошка изменился: после паузы набора ищется заново.
    pub(super) fn grep(&mut self) {
        let Some(text) = (self.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Grep)
            .map(|prompt| prompt.text.clone())
        else {
            return;
        };
        // Окошко открыто снова с прежним искомым: список уже есть, выбранная строка на месте.
        if text == self.grep.query && !self.grep.busy && !self.grep.stale {
            return self.redraw();
        }
        // Это уже искали, и диск с тех пор не менялся: список берётся из кэша.
        if let Some(at) = (self.grep.searches.iter()).position(|(query, ..)| *query == text) {
            self.grep.latest.fetch_add(1, Ordering::Relaxed);
            let (query, lines, more) = self.grep.searches[at].clone();
            (self.grep.lines, self.grep.more, self.grep.busy) = (lines, more, false);
            (
                self.grep.picked,
                self.grep.top,
                self.grep.shift,
                self.grep.left,
            ) = (0, 0, None, None);
            (self.grep.query, self.grep.stale) = (query, false);
            self.preview();
            return self.redraw();
        }
        let id = self.grep.latest.fetch_add(1, Ordering::Relaxed) + 1;
        if text.is_empty() {
            (self.grep.lines, self.grep.more, self.grep.busy) = (Vec::new(), false, false);
            self.grep.query.clear();
            return self.redraw();
        }
        // Список прежнего искомого к новому не относится: он убирается сразу.
        (
            self.grep.lines,
            self.grep.more,
            self.grep.picked,
            self.grep.top,
        ) = (Vec::new(), false, 0, 0);
        self.grep.busy = true;
        self.grep.pending = text.clone();
        let (root, proxy, latest) = (
            self.tree.root().to_owned(),
            self.proxy.clone(),
            self.grep.latest.clone(),
        );
        let enabled = self.languages;
        thread::spawn(move || {
            thread::sleep(SETTLE);
            if latest.load(Ordering::Relaxed) != id {
                return;
            }
            let (mut lines, more) = search(&root, &text);
            tint(&mut lines, &enabled);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Grepped(id, lines, more));
        });
        self.redraw();
    }

    /// Ответ поиска номер `id`; устаревший отбрасывается.
    pub(super) fn grepped(&mut self, id: u64, lines: Vec<Line>, more: bool) {
        if id != self.grep.latest.load(Ordering::Relaxed) {
            return;
        }
        (self.grep.lines, self.grep.more, self.grep.busy) = (lines, more, false);
        (
            self.grep.picked,
            self.grep.top,
            self.grep.shift,
            self.grep.left,
        ) = (0, 0, None, None);
        self.grep.query = std::mem::take(&mut self.grep.pending);
        self.grep.stale = false;
        let searches = &mut self.grep.searches;
        if searches.len() >= SEARCHES {
            searches.remove(0);
        }
        searches.push((self.grep.query.clone(), self.grep.lines.clone(), more));
        self.preview();
        self.redraw();
    }

    /// Клавиша списка в окошке: стрелки и страницы выбирают строку, Enter открывает её.
    /// `false` - клавиша не для списка, она правит текст поиска.
    pub(super) fn grep_key(&mut self, key: &Key, page: usize) -> bool {
        let count = self.grep.lines.len();
        let step = match key {
            Key::Named(NamedKey::ArrowDown) => 1,
            Key::Named(NamedKey::ArrowUp) => -1,
            Key::Named(NamedKey::PageDown) => page as isize,
            Key::Named(NamedKey::PageUp) => -(page as isize),
            Key::Named(NamedKey::Enter) => {
                self.open_line(self.grep.picked);

                return true;
            }
            _ => return false,
        };
        if count > 0 {
            let picked = (self.grep.picked as isize + step).clamp(0, count as isize - 1);
            self.pick_line(picked as usize, page);
        }

        true
    }

    /// Выбирает строку `index` списка; список прокручивается, чтобы она была видна среди
    /// `page` видимых.
    pub(super) fn pick_line(&mut self, index: usize, page: usize) {
        self.grep.picked = index;
        (self.grep.shift, self.grep.left) = (None, None);
        self.preview_glide.stop();
        self.preview_slide.stop();
        let page = page.max(1);
        self.grep.top = self.grep.top.clamp(index.saturating_sub(page - 1), index);
        self.preview();
        self.redraw();
    }

    /// Читает в фоновом потоке файл выбранной строки для предпросмотра, если он ещё не прочитан;
    /// текст и цвета приходят событием `Previewed`.
    /// Файлы соседних строк читаются заранее: переход к ним показывает предпросмотр сразу.
    fn preview(&mut self) {
        let picked = self.grep.picked;
        let near = picked.saturating_sub(2)..(picked + 3).min(self.grep.lines.len());
        // Сначала файл выбранной строки.
        let order = std::iter::once(picked).chain(near.filter(|&index| index != picked));
        let paths: Vec<PathBuf> = order
            .filter_map(|index| self.grep.lines.get(index))
            .map(|line| line.path.clone())
            .collect();
        paths.into_iter().for_each(|path| self.load_preview(path));
    }

    /// Читает файл для предпросмотра в фоновом потоке, если он не прочитан и не читается.
    fn load_preview(&mut self, path: PathBuf) {
        if self.grep.previews.contains_key(&path) || !self.grep.loading.insert(path.clone()) {
            return;
        }
        let language =
            crate::syntax::Language::of(&path).filter(|language| self.languages[language.module()]);
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let small = fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= BIG);
            let Some(bytes) = small.then(|| fs::read(&path).ok()).flatten() else {
                return;
            };
            let colors =
                language.and_then(|language| crate::syntax::preview_colors(language, &bytes));
            let text = String::from_utf8_lossy(&bytes);
            let lines = text
                .split('\n')
                .map(|line| line.trim_end_matches('\r').to_owned());
            let preview = Preview {
                path,
                lines: lines.collect(),
                colors,
            };
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Previewed(preview));
        });
    }

    /// Файл для предпросмотра прочитан: он показывается, если выбранная строка всё ещё из него.
    pub(super) fn previewed(&mut self, preview: Preview) {
        self.grep.loading.remove(&preview.path);
        // ponytail: кэш просто сбрасывается, когда разросся; LRU, если начнёт мешать.
        let bytes: usize = preview.lines.iter().map(|line| line.len() + 24).sum();
        if self.grep.preview_bytes + bytes > PREVIEW_BYTES {
            self.grep.previews.clear();
            self.grep.preview_bytes = 0;
        }
        self.grep.preview_bytes += bytes;
        let picked = self.grep.lines.get(self.grep.picked);
        let shown = picked.is_some_and(|line| line.path == preview.path);
        self.grep.previews.insert(preview.path.clone(), preview);
        if shown {
            self.redraw();
        }
    }

    /// Сдвигает предпросмотр на `lines` строк вниз и `columns` символов вправо, не дальше его
    /// пределов. Возвращает, сдвинулся ли он.
    pub(super) fn move_preview(&mut self, lines: f64, columns: f64) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let Some((line, preview)) = shown(&self.grep) else {
            return false;
        };
        let view = crate::paint::FoundPreview {
            lines: &preview.lines,
            colors: None,
            line: line.line,
            found: (line.column, line.column + line.found.1 - line.found.0),
            top: self.grep.shift,
            left: self.grep.left,
        };
        let bounds = self.painter.preview_bounds(scale, area, &view);
        let (top, left) = (
            self.grep.shift.unwrap_or(bounds.top),
            self.grep.left.unwrap_or(bounds.left),
        );
        let (next_top, next_left) = (
            (top + lines).clamp(0.0, bounds.bottom),
            (left + columns).clamp(0.0, bounds.right),
        );
        let moved = next_top != top || next_left != left;
        if lines != 0.0 {
            self.grep.shift = Some(next_top);
        }
        if columns != 0.0 {
            self.grep.left = Some(next_left);
        }
        if moved {
            self.redraw();
        }

        moved
    }

    /// Прокручивает список на `rows` строк, не дальше его краёв.
    pub(super) fn roll_lines(&mut self, rows: isize, page: usize) {
        let last = self.grep.lines.len().saturating_sub(page.max(1));
        self.grep.top = (self.grep.top as isize + rows).clamp(0, last as isize) as usize;
        self.redraw();
    }

    /// Открывает найденную строку `index` и закрывает окошко.
    pub(super) fn open_line(&mut self, index: usize) {
        let Some(line) = self.grep.lines.get(index) else {
            return;
        };
        let (path, place) = (
            line.path.clone(),
            Cursor {
                line: line.line,
                column: line.column,
            },
        );
        self.dismiss();
        self.go(path, Some(place));
    }
}

/// Строки проекта `root`, где есть `text`, и есть ли их больше показанных. В репозитории git
/// отслеживаемые файлы просматривает `git grep` (параллельно и с учётом `.gitignore`),
/// неотслеживаемые - сам редактор; без git - обход каталогов.
/// Раскрашивает найденные строки по языкам их файлов, если модуль языка включён (`enabled`):
/// каждая строка разбирается отдельно, без остального файла.
fn tint(lines: &mut [Line], enabled: &[bool]) {
    use crate::syntax::{Language, preview_colors};
    for line in lines {
        let Some(language) = Language::of(&line.path).filter(|language| enabled[language.module()])
        else {
            continue;
        };
        // Код PHP без открывающего тега грамматика считает текстом страницы.
        let prefix = if language == Language::Php {
            "<?php "
        } else {
            ""
        };
        let source = format!("{prefix}{}", line.text);
        let Some(colors) = preview_colors(language, source.as_bytes()) else {
            continue;
        };
        let shift = prefix.len() as u32;
        let spans = colors.into_iter().next().unwrap_or_default().into_iter();
        line.colors = spans
            .filter(|&(start, ..)| start >= shift)
            .map(|(start, end, class)| (start - shift, end - shift, class))
            .collect();
    }
}

fn search(root: &Path, text: &str) -> (Vec<Line>, bool) {
    let query = Query::new(text);
    // `git grep` идёт, пока перечисляются неотслеживаемые файлы.
    let grepping = {
        let (root, text) = (root.to_owned(), text.to_owned());
        thread::spawn(move || tracked(&root, &text))
    };
    let untracked = Process::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-o", "--exclude-standard", "-z"])
        .output()
        .ok()
        .filter(|listed| listed.status.success());
    let Some(untracked) = untracked else {
        let mut files = Vec::new();
        super::prompt::walk(root, Path::new(""), &mut files);

        return limit(look_all(root, &files, &query));
    };
    let mut lines = grepping.join().unwrap_or_default();
    let files = untracked
        .stdout
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty());
    let files: Vec<PathBuf> = files
        .map(|file| PathBuf::from(String::from_utf8_lossy(file).into_owned()))
        .collect();
    lines.extend(look_all(root, &files, &query));

    limit(lines)
}

/// Строки файлов `files` проекта `root`, где есть искомое: файлы делятся между потоками по
/// числу ядер, порядок файлов сохраняется.
fn look_all(root: &Path, files: &[PathBuf], query: &Query) -> Vec<Line> {
    let threads = thread::available_parallelism().map_or(1, |count| count.get());
    let chunk = files.len().div_ceil(threads).max(1);

    thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .flat_map(|file| look(root, file, query))
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    })
}

fn limit(mut lines: Vec<Line>) -> (Vec<Line>, bool) {
    let more = lines.len() > LINES;
    lines.truncate(LINES);

    (lines, more)
}

/// Строки отслеживаемых файлов от `git grep`: без учёта регистра, если в искомом нет
/// заглавных. Чтение останавливается на `LINES + 1` строке.
fn tracked(root: &Path, text: &str) -> Vec<Line> {
    let mut command = Process::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["grep", "-n", "-I", "--column", "-z", "-F", "--no-color"]);
    if !text.chars().any(char::is_uppercase) {
        command.arg("-i");
    }
    // Своя группа процессов: остановка чтения завершает и всё, что запустил git.
    let child = std::os::unix::process::CommandExt::process_group(&mut command, 0)
        .arg("-e")
        .arg(text)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if let Some(output) = child.stdout.take() {
        for row in BufReader::new(output).split(b'\n').map_while(Result::ok) {
            lines.extend(parse(root, &row, text.chars().count()));
            if lines.len() > LINES {
                break;
            }
        }
    }
    crate::process::end(child);

    lines
}

/// Строка вывода `git grep -n --column -z`: путь, номер строки, столбец в байтах и текст через
/// нулевые байты; `length` - длина искомого в символах.
fn parse(root: &Path, row: &[u8], length: usize) -> Option<Line> {
    let mut parts = row.splitn(4, |&byte| byte == 0);
    let name = String::from_utf8_lossy(parts.next()?).into_owned();
    let number = |part: &[u8]| std::str::from_utf8(part).ok()?.parse::<usize>().ok();
    let line = number(parts.next()?)?.checked_sub(1)?;
    let byte = number(parts.next()?)?.checked_sub(1)?;
    let source = String::from_utf8_lossy(parts.next()?);
    let column = source.get(..byte).map_or(0, |head| head.chars().count());

    Some(found(root.join(&name), name, line, &source, column, length))
}

/// Найденная строка: текст без отступа и место найденного в нём.
fn found(
    path: PathBuf,
    name: String,
    line: usize,
    source: &str,
    column: usize,
    length: usize,
) -> Line {
    let indent = source
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .count();
    let text = source.trim().to_owned();
    let start = column.saturating_sub(indent);

    Line {
        path,
        name,
        line,
        column,
        text,
        found: (start, start + length),
        colors: Vec::new(),
    }
}

/// Строки файла `file` проекта `root`, где есть искомое. Файл, который не читается, велик или
/// не похож на текст, пропускается.
fn look(root: &Path, file: &Path, query: &Query) -> Vec<Line> {
    let path = root.join(file);
    // Ссылка на устройство или канал читалась бы без конца.
    let small = fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= BIG);
    let Some(bytes) = small.then(|| fs::read(&path).ok()).flatten() else {
        return Vec::new();
    };
    if bytes.contains(&0) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let name = file.to_string_lossy().into_owned();
    let lines = text.split(['\n', '\r']).enumerate();

    lines
        .filter_map(|(line, source)| {
            let (start, end) = *query.matches(source).first()?;

            Some(found(
                path.clone(),
                name.clone(),
                line,
                source,
                start,
                end - start,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_grep_row_gives_the_place_in_characters() {
        let row = "app/Валидация.php\x0051\x0015\x00    $код = MATCHES;".as_bytes();
        let line = parse(Path::new("/p"), row, 7).unwrap();
        assert_eq!(line.path, Path::new("/p/app/Валидация.php"));
        assert_eq!((line.line, line.column), (50, 11));
        assert_eq!(line.text, "$код = MATCHES;");
        assert_eq!(line.found, (7, 14));
    }

    #[test]
    fn project_files_are_walked_and_searched() {
        let root = std::env::temp_dir().join(format!("pepe-grep-{}", std::process::id()));
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(
            root.join("src/a.rs"),
            "fn main() {}\r    let Needle = 1;\r\n",
        )
        .unwrap();
        fs::write(root.join("src/deep/b.rs"), "needle\n").unwrap();
        fs::write(root.join("src/bin.dat"), b"needle\0").unwrap();
        fs::write(root.join("target/c.rs"), "needle\n").unwrap();
        fs::write(root.join(".hidden/d.rs"), "needle\n").unwrap();
        let mut listed = Vec::new();
        super::super::prompt::walk(&root, Path::new(""), &mut listed);
        listed.sort();
        let query = Query::new("needle");
        let hits: Vec<_> = listed
            .iter()
            .flat_map(|file| look(&root, file, &query))
            .collect();
        fs::remove_dir_all(&root).unwrap();

        let names = ["src/a.rs", "src/bin.dat", "src/deep/b.rs"];
        assert_eq!(listed, names.map(PathBuf::from));
        let found: Vec<_> = (hits.iter())
            .map(|hit| {
                (
                    hit.name.as_str(),
                    hit.line,
                    hit.column,
                    hit.text.as_str(),
                    hit.found,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("src/a.rs", 1, 8, "let Needle = 1;", (4, 10)),
                ("src/deep/b.rs", 0, 0, "needle", (0, 6)),
            ]
        );
    }
}
