use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    thread,
};

use pepe_core::{Command, Cursor, Query};
use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use super::{App, Event, Follow, SEARCHING};

/// Наибольшее число строк, найденных в проекте, и файлов в списке быстрого открытия.
const HITS: usize = 1000;
const FILES: usize = 200;
/// Файл крупнее этого в поиске по проекту пропускается.
const BIG: u64 = 2 << 20;
/// Наибольшая длина строки файла в списке найденного, в символах.
const PREVIEW: usize = 120;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];

/// О чём спрашивает строка ввода.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ask {
    /// Поиск в показанном файле.
    Find,
    /// Поиск по файлам проекта.
    Grep,
    /// Открытие файла проекта по части имени.
    File,
}

/// Строка ввода на месте строки статуса.
pub(super) struct Prompt {
    pub(super) ask: Ask,
    pub(super) text: String,
}

/// Строка списка в панели: найденное место или файл.
pub struct Hit {
    path: PathBuf,
    /// Место в файле, на которое встаёт курсор.
    place: Option<Cursor>,
    pub(super) label: String,
}

impl App {
    /// Открывает строку ввода. Поиск в файле требует показанного текста, остальное - проекта.
    pub(super) fn ask(&mut self, ask: Ask) {
        let text =
            (self.tabs.get(self.active)).is_some_and(|editor| editor.buffer().is_supported());
        if (ask == Ask::Find && !text) || (ask != Ask::Find && !self.has_project()) {
            return;
        }
        self.dismiss();
        self.prompt = Some(Prompt {
            ask,
            text: String::new(),
        });
        if ask == Ask::File {
            self.index();
        }
        self.refresh();
    }

    /// Клавиша, нажатая при открытой строке ввода.
    pub(super) fn typed(&mut self, event: &KeyEvent) {
        let (ctrl, shift) = (self.modifiers.control_key(), self.modifiers.shift_key());
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        match (&event.logical_key, &event.text) {
            (Key::Named(NamedKey::Escape), _) => return self.dismiss(),
            (Key::Named(NamedKey::Enter), _) => return self.submit(shift),
            (Key::Named(NamedKey::ArrowDown), _) => return self.step(1),
            (Key::Named(NamedKey::ArrowUp), _) => return self.step(-1),
            (Key::Named(NamedKey::Backspace), _) => {
                prompt.text.pop();
            }
            (_, Some(text)) if !ctrl && !text.chars().any(char::is_control) => {
                prompt.text.push_str(text);
            }
            _ => return,
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    fn refresh(&mut self) {
        match self.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File) => self.filter(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    fn submit(&mut self, back: bool) {
        match self.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.jump(if back { -1 } else { 1 }),
            Some(Ask::Grep) => self.grep(),
            Some(Ask::File) => {
                self.open_hit();
                self.dismiss();
            }
            None => {}
        }
    }

    /// Закрывает строку ввода: подсветка найденного гаснет, список файлов уступает дереву.
    pub(super) fn dismiss(&mut self) {
        if let Some(prompt) = self.prompt.take() {
            self.found.clear();
            self.painter.mark(Vec::new());
            self.listing &= prompt.ask != Ask::File;
            self.redraw();
        }
    }

    /// Ищет текст строки ввода в показанном файле в фоновом потоке; вхождения приходят
    /// событием `Found`.
    fn seek(&mut self) {
        let (Some(prompt), Some(editor)) = (&self.prompt, self.tabs.get(self.active)) else {
            return;
        };
        self.searched += 1;
        let snapshot = editor.buffer().snapshot();
        let (id, query) = (self.searched, Query::new(&prompt.text));
        let proxy = self.proxy.clone();
        self.begin(SEARCHING);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Found(id, snapshot.find(&query)));
        });
    }

    /// Вхождения поиска `id` в показанном файле; ответ на устаревший запрос отбрасывается.
    pub(super) fn found(&mut self, id: u64, found: Vec<(usize, usize, usize)>) {
        if id == self.searched && self.prompt.is_some() {
            self.painter.mark(found.clone());
            self.found = found;
            self.jump(0);
            self.redraw();
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу.
    fn jump(&mut self, step: isize) {
        let (Some(editor), false) = (self.tabs.get(self.active), self.found.is_empty()) else {
            return;
        };
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let index = next(&self.found, (at.line, at.column), step);
        let (line, start, end) = self.found[index];
        let place = |column, select| Command::Place {
            cursor: Cursor { line, column },
            select,
        };
        self.act(place(start, false), Follow::Stay);
        self.act(place(end, true), Follow::Reveal);
    }

    /// Номер выделенного вхождения с единицы и их число, для строки ввода.
    pub(super) fn counter(&self) -> String {
        let start = (self.tabs.get(self.active)).and_then(|editor| editor.selection());
        let start = start.map(|(start, _)| (start.line, start.column));
        let at = self
            .found
            .iter()
            .position(|&(line, column, _)| Some((line, column)) == start);

        match (at, self.found.len()) {
            (_, 0) => String::new(),
            (Some(at), count) => format!("  {}/{count}", at + 1),
            (None, count) => format!("  {count}"),
        }
    }

    /// Ищет текст строки ввода по файлам проекта в фоновом потоке; найденные строки приходят
    /// событием `Hits`.
    fn grep(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        if prompt.text.is_empty() {
            return self.redraw();
        }
        self.searched += 1;
        let (id, root, proxy) = (
            self.searched,
            self.tree.root().to_owned(),
            self.proxy.clone(),
        );
        self.begin(SEARCHING);
        thread::spawn(move || {
            let query = Query::new(&prompt.text);
            let files = files(&root).into_iter();
            let hits = files
                .flat_map(|file| search(&root, &file, &query))
                .take(HITS)
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Hits(id, hits));
        });
    }

    /// Строки, найденные поиском по проекту `id`: встают списком в панель файлов.
    pub(super) fn hits(&mut self, id: u64, hits: Vec<Hit>) {
        if id != self.searched {
            return;
        }
        let found = match hits.len() {
            0 => "ничего не найдено".into(),
            HITS => format!("найдено строк: больше {HITS}, показаны первые"),
            count => format!("найдено строк: {count}"),
        };
        self.offer(hits);
        self.focus(true);
        self.say(found);
    }

    /// Показывает список в панели файлов вместо дерева.
    fn offer(&mut self, hits: Vec<Hit>) {
        (self.hits, self.hit, self.hits_top, self.listing) = (hits, 0, 0, true);
        if self.split.panel == 0.0 {
            self.split.panel = self.kept;
        }
    }

    /// Читает список файлов проекта в фоновом потоке; он приходит событием `Files`.
    fn index(&mut self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        self.begin(SEARCHING);
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Files(files(&root)));
        });
    }

    /// Список файлов проекта прочитан.
    pub(super) fn files(&mut self, files: Vec<PathBuf>) {
        self.files = files;
        if self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.ask == Ask::File)
        {
            self.filter();
            self.redraw();
        }
    }

    /// Файлы проекта, подходящие под текст строки ввода, лучшие первыми.
    fn filter(&mut self) {
        let Some(prompt) = &self.prompt else {
            return;
        };
        let scored = self.files.iter().filter_map(|file| {
            let label = file.to_string_lossy();

            Some((score(&prompt.text, &label)?, label.into_owned(), file))
        });
        let mut scored: Vec<_> = scored.collect();
        // Лучшие первыми; при равных - путь короче и раньше по алфавиту.
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.len().cmp(&b.1.len()))
                .then_with(|| a.1.cmp(&b.1))
        });
        let root = self.tree.root();
        let hits = scored.into_iter().take(FILES).map(|(_, label, file)| Hit {
            path: root.join(file),
            place: None,
            label,
        });
        let hits = hits.collect();
        self.offer(hits);
    }

    /// Двигает выбор в списке на `rows` строк и прокручивает список за ним.
    pub(super) fn step(&mut self, rows: isize) {
        let last = self.hits.len().saturating_sub(1);
        self.hit = self.hit.saturating_add_signed(rows).min(last);
        let page = (self.tree_page() as usize).max(1);
        self.hits_top = self
            .hits_top
            .clamp(self.hit.saturating_sub(page - 1), self.hit);
        self.redraw();
    }

    /// Выбирает строку списка `row`, считая от первой видимой, и открывает её.
    pub(super) fn pick_hit(&mut self, row: usize) {
        if self.hits_top + row < self.hits.len() {
            self.hit = self.hits_top + row;
            self.open_hit();
        }
    }

    /// Прокручивает список на `rows` строк.
    pub(super) fn roll_hits(&mut self, rows: isize) {
        let page = (self.tree_page() as usize).max(1);
        let last = self.hits.len().saturating_sub(page);
        self.hits_top = self.hits_top.saturating_add_signed(rows).min(last);
        self.redraw();
    }

    /// Открывает выбранную строку списка: файл, а в нём найденное место.
    pub(super) fn open_hit(&mut self) {
        let Some(hit) = self.hits.get(self.hit) else {
            return;
        };
        let (path, place) = (hit.path.clone(), hit.place);
        self.landing = place.map(|place| (path.clone(), place));
        self.focus(false);
        match self.tab_of(&path) {
            Some(index) => {
                self.activate(index);
                self.land();
            }
            None => self.open_file(path),
        }
    }

    /// Ставит курсор на место, ради которого открывали показанный файл.
    pub(super) fn land(&mut self) {
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        if let Some((_, cursor)) = self.landing.take_if(|(path, _)| shown == Some(path)) {
            let select = false;
            self.act(Command::Place { cursor, select }, Follow::Reveal);
        }
    }
}

/// Номер вхождения для курсора в месте `at` (строка, столбец): ближайшее не раньше него
/// (`step` 0), следующее за ним (1) или предыдущее (-1), по кругу. `found` не пуст.
fn next(found: &[(usize, usize, usize)], at: (usize, usize), step: isize) -> usize {
    let count = found.len();
    let ahead = found.partition_point(|&(line, start, _)| (line, start) < at);
    let on = found
        .get(ahead)
        .is_some_and(|&(line, start, _)| (line, start) == at);
    match step {
        1 if on => (ahead + 1) % count,
        -1 => (ahead + count - 1) % count,
        _ => ahead % count,
    }
}

/// Насколько путь подходит под набранное: все знаки набранного идут в пути по порядку, без учёта
/// регистра. Знаки подряд и совпадение с начала имени файла ценятся выше; `None` - не подходит.
fn score(typed: &str, path: &str) -> Option<i32> {
    let name = path.rfind('/').map_or(0, |slash| slash + 1);
    let mut wanted = typed.chars().flat_map(char::to_lowercase).peekable();
    let (mut score, mut last) = (0, None);
    for (at, sign) in path.char_indices() {
        if wanted
            .peek()
            .is_some_and(|&next| sign.to_lowercase().next() == Some(next))
        {
            score += match last {
                Some(last) if last + 1 == at => 5,
                _ => 1,
            };
            score += if at == name { 10 } else { 0 };
            last = Some(at);
            wanted.next();
        }
    }

    wanted.peek().is_none().then_some(score)
}

/// Файлы проекта, пути от его корня: по git, если это репозиторий (с учётом `.gitignore`),
/// иначе обходом каталогов.
fn files(root: &Path) -> Vec<PathBuf> {
    let listed = Process::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-co", "--exclude-standard", "-z"])
        .output();
    match listed {
        Ok(listed) if listed.status.success() => {
            let paths = listed.stdout.split(|&byte| byte == 0);
            let paths = paths.filter(|path| !path.is_empty());

            paths
                .map(|path| String::from_utf8_lossy(path).into_owned().into())
                .collect()
        }
        _ => {
            let mut files = Vec::new();
            walk(root, Path::new(""), &mut files);

            files
        }
    }
}

/// Собирает файлы каталога `dir` (путь от корня `root`) и его подкаталогов, кроме скрытых
/// и каталогов из `SKIPPED`.
fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !SKIPPED.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && known => walk(root, &dir.join(name), files),
            Ok(kind) if kind.is_file() => files.push(dir.join(name)),
            _ => {}
        }
    }
}

/// Строки файла `file` проекта `root`, в которых есть искомое. Файл, который не читается, велик
/// или не похож на текст, пропускается.
fn search(root: &Path, file: &Path, query: &Query) -> Vec<Hit> {
    let path = root.join(file);
    let small = fs::metadata(&path).is_ok_and(|file| file.len() <= BIG);
    let Some(text) = small.then(|| fs::read(&path).ok()).flatten() else {
        return Vec::new();
    };
    if text.contains(&0) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&text);
    let lines = text.lines().enumerate();
    let hits = lines.filter_map(|(line, text)| {
        let (column, _) = *query.matches(text).first()?;
        let preview: String = text.trim().chars().take(PREVIEW).collect();

        Some(Hit {
            path: path.clone(),
            place: Some(Cursor { line, column }),
            label: format!("{}:{}  {preview}", file.display(), line + 1),
        })
    });

    hits.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_steps_over_matches_in_a_circle() {
        let found = [(1, 4, 6), (1, 9, 11), (5, 0, 2)];

        // Ближайшее не раньше курсора; с конца файла - первое.
        assert_eq!(next(&found, (0, 0), 0), 0);
        assert_eq!(next(&found, (1, 4), 0), 0);
        assert_eq!(next(&found, (1, 5), 0), 1);
        assert_eq!(next(&found, (9, 0), 0), 0);
        // Следующее и предыдущее от выделенного вхождения.
        assert_eq!(next(&found, (1, 4), 1), 1);
        assert_eq!(next(&found, (5, 0), 1), 0);
        assert_eq!(next(&found, (1, 4), -1), 2);
        assert_eq!(next(&found, (5, 0), -1), 1);
        // Курсор между вхождениями.
        assert_eq!(next(&found, (3, 0), 1), 2);
        assert_eq!(next(&found, (3, 0), -1), 1);
    }

    #[test]
    fn path_is_scored_by_its_letters_in_order() {
        assert_eq!(score("xyz", "src/app.rs"), None);
        assert_eq!(score("", "src/app.rs"), Some(0));
        assert!(score("APP", "src/app.rs").is_some());
        // Начало имени файла и знаки подряд ценятся выше разбросанных по пути.
        assert!(score("app", "src/app.rs") > score("app", "assets/pepe.desktop"));
        assert!(score("paint", "src/paint.rs") > score("paint", "src/paint/chrome.rs"));
    }

    #[test]
    fn project_files_are_walked_and_searched() {
        let root = std::env::temp_dir().join(format!("pepe-grep-{}", std::process::id()));
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join("src/a.rs"), "fn main() {}\n    let Needle = 1;\n").unwrap();
        fs::write(root.join("src/deep/b.rs"), "needle\n").unwrap();
        fs::write(root.join("src/bin.dat"), b"needle\0").unwrap();
        fs::write(root.join("target/c.rs"), "needle\n").unwrap();
        fs::write(root.join(".hidden/d.rs"), "needle\n").unwrap();
        let mut listed = Vec::new();
        walk(&root, Path::new(""), &mut listed);
        listed.sort();
        let query = Query::new("needle");
        let hits: Vec<_> = listed
            .iter()
            .flat_map(|file| search(&root, file, &query))
            .collect();
        fs::remove_dir_all(&root).unwrap();

        let names = ["src/a.rs", "src/bin.dat", "src/deep/b.rs"];
        assert_eq!(listed, names.map(PathBuf::from));
        let labels: Vec<_> = hits.iter().map(|hit| hit.label.as_str()).collect();
        assert_eq!(
            labels,
            ["src/a.rs:2  let Needle = 1;", "src/deep/b.rs:1  needle"]
        );
        assert_eq!(hits[0].place, Some(Cursor { line: 1, column: 8 }));
    }
}
