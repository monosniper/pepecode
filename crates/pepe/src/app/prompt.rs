use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    sync::Arc,
    thread,
};

use pepe_core::{Command, Cursor, Query};
use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use super::{App, Event, Follow, SEARCHING, keys::shortcut, vcs::Target};
use crate::git;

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
    /// Имя нового файла или каталога.
    Create,
    /// Новое имя файла или каталога.
    Rename,
    /// Ветка из origin для быстрого просмотра.
    Branch,
    /// Ветка, на которую переключается проект: локальная либо из origin.
    Checkout,
    /// Ссылка на merge request или pull request.
    Review,
    /// Сообщение Claude.
    Chat,
    /// Узел GitLab и команда Claude Code: значения настроек с экрана настроек.
    Gitlab,
    Claude,
}

/// Строка ввода на месте строки статуса.
pub(super) struct Prompt {
    pub(super) ask: Ask,
    pub(super) text: String,
}

/// Строка списка в панели: найденное место или файл.
pub struct Hit {
    pub(super) path: PathBuf,
    /// Место в файле, на которое встаёт курсор.
    pub(super) place: Option<Cursor>,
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
        self.prompt = Some(Prompt {
            ask,
            text: String::new(),
        });
        match ask {
            Ask::File => self.index(),
            Ask::Branch => self.branches(),
            Ask::Checkout => {
                self.branches();
                self.heads();
            }
            _ => {}
        }
        self.refresh();
    }

    /// Клавиша, нажатая при открытой строке ввода. Мимо строки проходит только Alt+1:
    /// остальные сочетания ждут её закрытия.
    pub(super) fn typed(&mut self, event: &KeyEvent) {
        let modifiers = self.modifiers;
        let held = modifiers.control_key() || modifiers.alt_key() || modifiers.super_key();
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let listed = matches!(prompt.ask, Ask::File | Ask::Branch | Ask::Checkout);
        match (&event.logical_key, &event.text) {
            (Key::Named(NamedKey::Escape), _) => return self.dismiss(),
            // Удержание Enter не запускает поиск по проекту раз за разом.
            (Key::Named(NamedKey::Enter), _)
                if listed || !event.repeat || prompt.ask == Ask::Find =>
            {
                return self.submit(modifiers.shift_key());
            }
            (Key::Named(NamedKey::Enter), _) => return,
            // По вхождениям поиска в файле ходят и стрелки, и F3.
            (Key::Named(NamedKey::ArrowDown), _) if prompt.ask == Ask::Find => return self.jump(1),
            (Key::Named(NamedKey::ArrowUp), _) if prompt.ask == Ask::Find => return self.jump(-1),
            (Key::Named(NamedKey::F3), _) if prompt.ask == Ask::Find => {
                return self.jump(if modifiers.shift_key() { -1 } else { 1 });
            }
            // Список под строкой ввода есть у быстрого открытия и выбора ветки.
            (Key::Named(NamedKey::ArrowDown), _) if listed => return self.step(1),
            (Key::Named(NamedKey::ArrowUp), _) if listed => return self.step(-1),
            (Key::Named(NamedKey::Backspace), _) => {
                prompt.text.pop();
            }
            // Ctrl+V: текст из буфера обмена дописывается в строку, когда придёт.
            _ if modifiers.control_key()
                && shortcut(&event.logical_key, event.physical_key) == Some('v') =>
            {
                if let Some(clipboard) = &self.clipboard {
                    self.pasting_prompt = true;
                    clipboard.paste();
                }
                return;
            }
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                prompt.text.push_str(text);
            }
            _ => return,
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    pub(super) fn refresh(&mut self) {
        match self.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File | Ask::Branch | Ask::Checkout) => self.filter(),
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
            Some(Ask::Branch) => {
                // Ветка из списка, а без подходящих в списке - набранная как есть.
                let typed = self.prompt.as_ref().map(|prompt| prompt.text.clone());
                let name = self
                    .hits
                    .get(self.hit)
                    .map(|hit| hit.label.clone())
                    .or(typed);
                self.dismiss();
                name.into_iter()
                    .for_each(|name| self.view(Target::Branch(name)));
            }
            Some(Ask::Review) => {
                let link = self
                    .prompt
                    .take()
                    .map(|prompt| prompt.text)
                    .unwrap_or_default();
                match git::review(&link) {
                    Some(review) => self.view(Target::Review(review)),
                    None => self.say("не похоже на ссылку merge request или pull request".into()),
                }
            }
            Some(Ask::Checkout) => {
                let row = self.switching.get(self.hit).cloned().flatten();
                self.dismiss();
                if let Some((name, remote)) = row {
                    self.checkout(name, remote);
                }
            }
            Some(Ask::Chat) => self.tell(),
            Some(Ask::Gitlab | Ask::Claude) => self.typed_setting(),
            Some(Ask::Create) => self.create(),
            Some(Ask::Rename) => self.rename(),
            None => {}
        }
    }

    /// Закрывает строку ввода: подсветка найденного гаснет, список файлов уступает дереву,
    /// идущий поиск по проекту остаётся без получателя.
    pub(super) fn dismiss(&mut self) {
        if let Some(prompt) = self.prompt.take() {
            self.found = Arc::default();
            self.painter.mark(Arc::default());
            self.listing &= !matches!(prompt.ask, Ask::File | Ask::Branch | Ask::Checkout);
            self.grepped += 1;
            // Ответ буфера обмена, запрошенный этой строкой, в следующую не попадёт.
            self.pasting_prompt = false;
            self.redraw();
        }
    }

    /// Ищет текст строки ввода в показанном файле в фоновом потоке; вхождения приходят
    /// событием `Found`. Пустую строку искать незачем.
    fn seek(&mut self) {
        let (Some(prompt), Some(editor)) = (&self.prompt, self.tabs.get(self.active)) else {
            return;
        };
        self.searched += 1;
        if prompt.text.is_empty() {
            self.found = Arc::default();
            return self.painter.mark(Arc::default());
        }
        let snapshot = editor.buffer().snapshot();
        let (id, query) = (self.searched, Query::new(&prompt.text));
        let proxy = self.proxy.clone();
        self.begin(SEARCHING);
        // ponytail: поток на каждую букву, без отмены прежних; общий поток с очередью,
        // если быстрый набор на огромном файле займёт все ядра.
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Found(id, snapshot.find(&query)));
        });
    }

    /// Вхождения поиска `id` в показанном файле. Ответ на устаревший запрос и ответ, пришедший
    /// после закрытия строки поиска, отбрасываются.
    pub(super) fn found(&mut self, id: u64, found: Vec<(usize, usize, usize)>) {
        let finding = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.ask == Ask::Find);
        if id == self.searched && finding {
            self.found = Arc::new(found);
            self.painter.mark(self.found.clone());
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
        let at = start.and_then(|(start, _)| {
            let at = (start.line, start.column);

            (self
                .found
                .binary_search_by_key(&at, |&(line, column, _)| (line, column)))
            .ok()
        });
        match (at, self.found.len()) {
            (_, 0) => String::new(),
            (Some(at), count) => format!("  {}/{count}", at + 1),
            (None, count) => format!("  {count}"),
        }
    }

    /// Ищет текст строки ввода по файлам проекта в фоновом потоке; найденные строки приходят
    /// событием `Hits`. Строка ввода остаётся открытой, пока они не придут: клавиши не уходят
    /// в текст, повторный Enter начинает поиск заново.
    fn grep(&mut self) {
        let Some(prompt) = self
            .prompt
            .as_ref()
            .filter(|prompt| !prompt.text.is_empty())
        else {
            return;
        };
        self.grepped += 1;
        let (id, root, proxy) = (
            self.grepped,
            self.tree.root().to_owned(),
            self.proxy.clone(),
        );
        let query = Query::new(&prompt.text);
        self.begin(SEARCHING);
        thread::spawn(move || {
            let files = files(&root).into_iter();
            let hits = files.flat_map(|file| search(&root, &file, &query));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Hits(id, hits.take(HITS + 1).collect()));
        });
    }

    /// Строки, найденные поиском по проекту `id`: встают списком в панель файлов, клавиши
    /// переходят к ней. Ответ на устаревший или отменённый запрос отбрасывается.
    pub(super) fn hits(&mut self, id: u64, mut hits: Vec<Hit>) {
        if id != self.grepped {
            return;
        }
        let found = match hits.len() {
            0 => "ничего не найдено".into(),
            count if count > HITS => format!("найдено строк: больше {HITS}, показаны первые"),
            count => format!("найдено строк: {count}"),
        };
        hits.truncate(HITS);
        self.prompt = None;
        self.offer(hits);
        self.focus(true);
        self.say(found);
    }

    /// Показывает список в панели файлов вместо дерева.
    pub(super) fn offer(&mut self, hits: Vec<Hit>) {
        (self.hits, self.hit, self.hits_top, self.listing) = (hits, 0, 0.0, true);
        if self.split.panel == 0.0 {
            self.split.panel = self.kept;
        }
    }

    /// Читает список файлов проекта в фоновом потоке; он приходит событием `Files`.
    fn index(&mut self) {
        let (root, proxy) = (self.tree.root().to_owned(), self.proxy.clone());
        self.begin(SEARCHING);
        thread::spawn(move || {
            let files = files(&root).into_iter();
            let files = files
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Files(files));
        });
    }

    /// Список файлов проекта прочитан.
    pub(super) fn files(&mut self, files: Vec<String>) {
        // Прежний список совпал с прочитанным: показанный список и выбор в нём остаются.
        let changed = self.files != files;
        self.files = files;
        if changed && (self.prompt.as_ref()).is_some_and(|prompt| prompt.ask == Ask::File) {
            self.filter();
            self.redraw();
        }
    }

    /// Файлы проекта или ветки, подходящие под текст строки ввода, лучшие первыми.
    // ponytail: оценка всех путей на каждую букву в UI-потоке; в фоновый поток с номером
    // запроса, когда проект в сотни тысяч файлов выйдет за бюджет кадра.
    fn filter(&mut self) {
        let Some(prompt) = &self.prompt else {
            return;
        };
        if prompt.ask == Ask::Checkout {
            return self.offer_branches();
        }
        let (branch, names) = match prompt.ask {
            Ask::Branch => (true, &self.branch_names),
            _ => (false, &self.files),
        };
        let scored = names
            .iter()
            .filter_map(|file| Some((score(&prompt.text, file)?, file)));
        let mut scored: Vec<_> = scored.collect();
        // Лучшие первыми; при равных - путь короче и раньше по алфавиту.
        let order = |a: &(i32, &String), b: &(i32, &String)| {
            (b.0.cmp(&a.0))
                .then_with(|| a.1.len().cmp(&b.1.len()))
                .then_with(|| a.1.cmp(b.1))
        };
        if scored.len() > FILES {
            scored.select_nth_unstable_by(FILES, order);
            scored.truncate(FILES);
        }
        scored.sort_by(order);
        let root = self.tree.root();
        let hits = scored.into_iter().map(|(_, file)| Hit {
            path: if branch {
                PathBuf::new()
            } else {
                root.join(file)
            },
            place: None,
            label: file.clone(),
        });
        let hits = hits.collect();
        self.offer(hits);
    }

    /// Двигает выбор в списке на `rows` строк и прокручивает список за ним.
    pub(super) fn step(&mut self, rows: isize) {
        let last = self.hits.len().saturating_sub(1);
        let hit = self.hit.saturating_add_signed(rows).min(last);
        if std::mem::replace(&mut self.hit, hit) != hit {
            self.reveal_hit();
            self.redraw();
        }
    }

    /// Прокручивает список так, чтобы выбранная строка была видна.
    pub(super) fn reveal_hit(&mut self) {
        // Список рисуется целыми строками: страница считается в целых.
        let (hit, page) = (self.hit as f64, self.tree_page().floor().max(1.0));
        self.hits_top = self.hits_top.clamp((hit + 1.0 - page).max(0.0), hit);
    }

    /// Выбирает строку списка `row`, считая от первой видимой, и открывает её; список файлов
    /// быстрого открытия на этом закрывается, как по Enter.
    pub(super) fn pick_hit(&mut self, row: usize) {
        let row = self.hits_top as usize + row;
        if row < self.hits.len() {
            self.hit = row;
            // У списка веток строка - не файл: щелчок выбирает ветку, как Enter.
            let branch = |prompt: &Prompt| matches!(prompt.ask, Ask::Branch | Ask::Checkout);
            if self.prompt.as_ref().is_some_and(branch) {
                return self.submit(false);
            }
            self.open_hit();
            if (self.prompt.as_ref()).is_some_and(|prompt| prompt.ask == Ask::File) {
                self.dismiss();
            }
        }
    }

    /// Прокручивает список на `rows` строк, не дальше его концов.
    pub(super) fn roll_hits(&mut self, rows: f64) {
        let last = (self.hits.len() as f64 - self.tree_page().floor()).max(0.0);
        let top = (self.hits_top + rows).clamp(0.0, last);
        if std::mem::replace(&mut self.hits_top, top) != top {
            self.redraw();
        }
    }

    /// Открывает выбранную строку списка: файл, а в нём найденное место.
    pub(super) fn open_hit(&mut self) {
        let Some(hit) = self.hits.get(self.hit) else {
            return;
        };
        self.go(hit.path.clone(), hit.place);
    }

    /// Показывает файл `path`, а в нём ставит курсор на место `place`.
    pub(super) fn go(&mut self, path: PathBuf, place: Option<Cursor>) {
        self.trace();
        // Место прошлого открытия, которое не состоялось, забывается.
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
            // Место перехода встаёт в середину экрана, если оно не видно целиком с запасом:
            // у самого края его не видно в окружении.
            if let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) {
                let page = super::rows(surface.window(), self.split) as f64;
                let row = editor.row_of(editor.cursor().line) as f64;
                let edge = (page / 4.0).floor();
                if row < editor.top() + edge || row > editor.top() + page - 1.0 - edge {
                    editor.apply(Command::Scroll(row - (page / 2.0).floor() - editor.top()));
                    self.redraw();
                }
            }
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
    let lower = |sign: char| sign.to_lowercase().next().unwrap_or(sign);
    let name = path
        .rfind('/')
        .map_or(0, |slash| path[..=slash].chars().count());
    let mut wanted = typed.chars().map(lower).peekable();
    let (mut score, mut last) = (0, None);
    for (at, sign) in path.chars().enumerate() {
        if wanted.peek() == Some(&lower(sign)) {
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
    // Ссылка на устройство или канал читалась бы без конца.
    let small = fs::metadata(&path).is_ok_and(|file| file.is_file() && file.len() <= BIG);
    let Some(text) = small.then(|| fs::read(&path).ok()).flatten() else {
        return Vec::new();
    };
    if text.contains(&0) {
        return Vec::new();
    }
    // Строки делятся так же, как в редакторе: `\n`, `\r\n` и одиночный `\r`.
    let text = String::from_utf8_lossy(&text).replace("\r\n", "\n");
    let lines = text.split(['\n', '\r']).enumerate();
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
        // Знаки подряд считаются по знакам, а не по байтам.
        assert_eq!(score("аб", "аб"), score("ab", "ab"));
        assert!(score("отчёт", "доки/отчёт.md") > score("отчёт", "о/т/ч/ё/т.md"));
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
