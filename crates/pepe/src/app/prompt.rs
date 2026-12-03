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

use super::{App, Event, Follow, SEARCHING, input::Step, keys::shortcut, vcs::Target};
use crate::git;

/// Наибольшее число файлов в списке быстрого открытия.
const FILES: usize = 200;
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
    /// Класс, метод, свойство или константа проекта по части имени: у языкового сервера.
    Symbol,
    /// Ссылка на merge request или pull request.
    Review,
    /// Сообщение Claude.
    Chat,
    /// Узел GitLab и команда Claude Code: значения настроек с экрана настроек.
    Gitlab,
    Claude,
}

impl Ask {
    /// Подпись строки ввода.
    pub(super) fn label(self) -> &'static str {
        match self {
            Ask::Find => "Найти",
            Ask::Grep => "Найти в проекте",
            Ask::File => "Открыть файл",
            Ask::Symbol => "Класс, метод, константа",
            Ask::Branch => "Показать ветку",
            Ask::Checkout => "Переключить ветку",
            Ask::Review => "Ссылка на merge request или pull request (Ctrl+V)",
            Ask::Chat => "Claude",
            Ask::Gitlab => "Узел GitLab, например git.example.ru",
            Ask::Claude => "Команда запуска Claude Code",
            Ask::Create => "Новый файл (с / в конце - папка)",
            Ask::Rename => "Новое имя",
        }
    }
}

/// Строка ввода на месте строки статуса.
pub(super) struct Prompt {
    pub(super) ask: Ask,
    pub(super) text: String,
    /// Курсор и другой конец выделения, номера символов.
    pub(super) caret: usize,
    pub(super) anchor: Option<usize>,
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
        // Другая строка ввода из предпросмотра поиска по проекту закрывает его окошко.
        if self.grepping() && ask != Ask::Grep {
            self.dismiss();
        }
        let text =
            (self.tabs.get(self.active)).is_some_and(|editor| editor.buffer().is_supported());
        if (ask == Ask::Find && !text) || (ask != Ask::Find && !self.has_project()) {
            return;
        }
        // Поиск начинается с выделенного текста, если он в одну строку.
        let selected = (self.tabs.get(self.active))
            .and_then(|editor| editor.selected_text())
            .filter(|text| matches!(ask, Ask::Find | Ask::Grep) && !text.contains(['\n', '\r']));
        // Поиск по проекту без выделения открывается с прежним искомым и его списком.
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, Ask::Grep) => self.grep.query.clone(),
            (None, _) => String::new(),
        };
        self.prompt = Some(Prompt::new(ask, selected));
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
        if self.grepping() {
            let page = self.finder_page();
            if self.grep_key(&event.logical_key, page) {
                return;
            }
        }
        let modifiers = self.modifiers;
        let held = modifiers.control_key() || modifiers.alt_key() || modifiers.super_key();
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let listed = matches!(
            prompt.ask,
            Ask::File | Ask::Branch | Ask::Checkout | Ask::Symbol
        );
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
            // Строка ввода - как обычное поле: курсор, выделение, правка.
            (
                Key::Named(
                    key @ (NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Home
                    | NamedKey::End),
                ),
                _,
            ) => {
                let ctrl = modifiers.control_key();
                let step = match key {
                    NamedKey::ArrowLeft if ctrl => Step::WordLeft,
                    NamedKey::ArrowLeft => Step::Left,
                    NamedKey::ArrowRight if ctrl => Step::WordRight,
                    NamedKey::ArrowRight => Step::Right,
                    NamedKey::Home => Step::Home,
                    _ => Step::End,
                };
                prompt.go(step, modifiers.shift_key());
                return self.redraw();
            }
            (Key::Named(NamedKey::Backspace), _) => prompt.erase(true, modifiers.control_key()),
            (Key::Named(NamedKey::Delete), _) => prompt.erase(false, modifiers.control_key()),
            _ if modifiers.control_key() => {
                match shortcut(&event.logical_key, event.physical_key) {
                    Some('a') => {
                        prompt.select_all();
                        return self.redraw();
                    }
                    Some(letter @ ('c' | 'x')) => {
                        if let (Some(text), Some(clipboard)) =
                            (prompt.selected_text(), &self.clipboard)
                        {
                            clipboard.copy(text);
                            if letter == 'x' {
                                prompt.erase(true, false);
                                self.refresh();
                            }
                        }
                        return self.redraw();
                    }
                    // Ctrl+V: текст из буфера обмена встаёт на место выделения, когда придёт.
                    Some('v') => {
                        if let Some(clipboard) = &self.clipboard {
                            self.pasting_prompt = true;
                            clipboard.paste();
                        }
                        return;
                    }
                    _ => return,
                }
            }
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => prompt.insert(text),
            _ => return,
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    pub(super) fn refresh(&mut self) {
        match self.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File | Ask::Branch | Ask::Checkout) => self.filter(),
            Some(Ask::Symbol) => self.ask_symbols(),
            Some(Ask::Grep) => self.grep(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    fn submit(&mut self, back: bool) {
        match self.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.jump(if back { -1 } else { 1 }),
            Some(Ask::Grep) => self.open_line(self.grep.picked),
            Some(Ask::File | Ask::Symbol) => {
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
            self.grep.reset();
            if prompt.ask == Ask::Grep {
                self.end_peek(false);
            }
            self.found = Arc::default();
            self.painter.mark(Arc::default());
            self.listing &= !matches!(
                prompt.ask,
                Ask::File | Ask::Branch | Ask::Checkout | Ask::Symbol
            );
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
    /// Нажатие в окошке поиска по файлу: кнопки ведут к предыдущему и следующему найденному
    /// и закрывают окошко. `true` - нажатие досталось окошку.
    pub(super) fn findbar_click(&mut self) -> bool {
        let finding = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.ask == Ask::Find);
        let Some(surface) = self
            .surface
            .as_ref()
            .filter(|_| finding && self.zone == super::Zone::Pane)
        else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let point = (self.pointer.x, self.pointer.y);
        match self.painter.findbar_at(point, scale, area) {
            Some(Some(0)) => self.jump(-1),
            Some(Some(1)) => self.jump(1),
            Some(Some(_)) => self.dismiss(),
            Some(None) => {}
            None => return false,
        }

        true
    }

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

    /// Показывает список в панели файлов вместо дерева.
    /// Список поиска файла или символа идёт в окошко посреди редактора, а не в панель.
    pub(super) fn offer(&mut self, hits: Vec<Hit>) {
        let modal = self.listing_modal();
        (self.hits, self.hit, self.hits_top, self.listing) = (hits, 0, 0.0, !modal);
        if self.split.panel == 0.0 && !modal {
            self.split.panel = self.kept;
        }
    }

    /// Открыт поиск файла по имени или символа: его список - в окошке посреди редактора.
    pub(super) fn listing_modal(&self) -> bool {
        self.prompt
            .as_ref()
            .is_some_and(|prompt| matches!(prompt.ask, Ask::File | Ask::Symbol))
    }

    /// Нажатие при открытом окошке поиска файла или символа: строка открывается, нажатие мимо
    /// закрывает окошко. `true` - нажатие досталось окошку.
    pub(super) fn list_click(&mut self) -> bool {
        let Some(surface) = self.surface.as_ref().filter(|_| self.listing_modal()) else {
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
            Some(Some(row)) => {
                let index = self.hits_top as usize + row;
                if index < self.hits.len() {
                    self.hit = index;
                    self.open_hit();
                    self.dismiss();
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
        // Буквы по порядку не нашлись нигде - набранное, возможно, с опечаткой: подходят имена
        // файлов, близкие к нему (чем меньше правок, тем выше).
        if scored.is_empty() && prompt.text.chars().count() >= 3 && !branch {
            let close = names.iter().filter_map(|file| {
                let name = file.rsplit('/').next().unwrap_or(file);
                let distance = typo(&prompt.text, name)?;

                Some((-(distance as i32), file))
            });
            scored = close.collect();
        }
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
        let page = match self.listing_modal() {
            true => self.finder_page() as f64,
            false => self.tree_page().floor().max(1.0),
        };
        let hit = self.hit as f64;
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

/// Сколько правок (вставка, удаление, замена, перестановка соседних знаков) отделяет набранное
/// `typed` от начала имени файла `name` той же длины, без учёта регистра; `None` - больше, чем
/// допустимо для такой длины: одна правка на каждые четыре знака, не меньше одной.
fn typo(typed: &str, name: &str) -> Option<usize> {
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<Vec<char>>()
    };
    let (typed, name) = (lower(typed), lower(name));
    let limit = (typed.len() / 4).max(1);
    // Начало имени длиной с набранное плюс-минус допуск: набранное - начало имени.
    let lengths = typed.len().saturating_sub(limit)..=(typed.len() + limit).min(name.len());

    lengths
        .map(|length| distance(&typed, &name[..length]))
        .min()
        .filter(|&distance| distance <= limit)
}

/// Расстояние Дамерау - Левенштейна между `a` и `b`.
pub(super) fn distance(a: &[char], b: &[char]) -> usize {
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }

    rows[a.len()][b.len()]
}

/// Насколько путь подходит под набранное, без учёта регистра; `None` - не подходит. По
/// убыванию: набранное - начало имени файла, подстрока имени, буквы по порядку в имени,
/// подстрока пути, буквы по порядку в пути. Внутри каждого вида короче имя - выше.
fn score(typed: &str, path: &str) -> Option<i32> {
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    // Набрано с заглавными: где регистр совпал точно, те выше в своей ступени.
    let exact = match typed.chars().any(char::is_uppercase) && path.contains(typed) {
        true => 500,
        false => 0,
    };
    // Горбы CamelCase видны только в исходном регистре.
    let original = (typed, path.rsplit('/').next().unwrap_or(path));
    let (typed, path) = (lower(typed), lower(path));
    let name = path.rsplit('/').next().unwrap_or(&path);
    let short = exact - (name.chars().count() as i32);
    if name.starts_with(&typed) {
        return Some(5000 + short);
    }
    if name.contains(&typed) {
        return Some(4000 + short);
    }
    // Куски с начал слов, как в IDEA: `TOTPServ` - `TOTPSomethingService`.
    if let Some(pieces) = humps(original.0, original.1) {
        return Some(3500 - 10 * pieces.len() as i32 + short);
    }
    if let Some(letters) = in_order(&typed, name) {
        return Some(3000 + letters + short);
    }
    if path.contains(&typed) {
        return Some(2000 + short);
    }

    in_order(&typed, &path).map(|letters| 1000 + letters + short)
}

/// Куски `typed` в `text` (без учёта регистра), каждый новый - с начала слова: горб
/// CamelCase, после разделителя или цифры. Участки - номера символов `text`, кусков как можно
/// меньше; `None` - так не складывается.
pub(super) fn humps(typed: &str, text: &str) -> Option<Vec<(usize, usize)>> {
    let low = |sign: char| sign.to_lowercase().next().unwrap_or(sign);
    let typed: Vec<char> = typed.chars().map(low).collect();
    let raw: Vec<char> = text.chars().collect();
    let text: Vec<char> = raw.iter().copied().map(low).collect();
    let start = |at: usize| {
        let Some(&before) = at.checked_sub(1).and_then(|at| raw.get(at)) else {
            return true;
        };
        let sign = raw[at];
        let next_lower = raw.get(at + 1).is_some_and(|next| next.is_lowercase());
        !before.is_alphanumeric()
            || (before.is_numeric() != sign.is_numeric())
            || (sign.is_uppercase() && (before.is_lowercase() || next_lower))
    };
    if typed.is_empty() {
        return None;
    }
    // best[i][j]: меньше всего кусков, чтобы уложить typed[i..], когда typed[i] стоит на
    // text[j]; usize::MAX - нельзя.
    let (n, m) = (typed.len(), text.len());
    let mut best = vec![vec![usize::MAX; m + 1]; n];
    let starts: Vec<bool> = (0..m).map(start).collect();
    for i in (0..n).rev() {
        // after[k]: лучший новый кусок для typed[i + 1] с начала слова не раньше k.
        let mut after = vec![usize::MAX; m + 2];
        if i + 1 < n {
            for k in (0..m).rev() {
                let here = match starts[k] {
                    true => best[i + 1][k].saturating_add(1),
                    false => usize::MAX,
                };
                after[k] = here.min(after[k + 1]);
            }
        }
        for j in (0..m).rev() {
            if text[j] != typed[i] {
                continue;
            }
            // Следующий знак - сразу за этим (тот же кусок) или с начала слова дальше.
            best[i][j] = match i + 1 == n {
                true => 0,
                false => best[i + 1][j + 1].min(after[j + 2]),
            };
        }
    }
    let first = (0..m)
        .filter(|&j| start(j) && best[0][j] != usize::MAX)
        .min_by_key(|&j| best[0][j])?;
    let mut pieces = vec![(first, first + 1)];
    let (mut i, mut j) = (0, first);
    while i + 1 < n {
        let left = best[i][j];
        let next = match best[i + 1].get(j + 1) {
            Some(&cost) if cost == left => j + 1,
            _ => ((j + 2)..m).find(|&k| start(k) && best[i + 1][k].saturating_add(1) == left)?,
        };
        match pieces.last_mut() {
            Some(piece) if piece.1 == next => piece.1 += 1,
            _ => pieces.push((next, next + 1)),
        }
        (i, j) = (i + 1, next);
    }

    Some(pieces)
}

/// Что подсветить в имени `text` под набранное `typed`: подстрока, куски с начал слов или
/// буквы по порядку. Участки - номера символов.
pub(super) fn lit(typed: &str, text: &str) -> Vec<(usize, usize)> {
    let low = |text: &str| -> Vec<char> {
        text.chars()
            .map(|sign| sign.to_lowercase().next().unwrap_or(sign))
            .collect()
    };
    let (wanted, letters) = (low(typed), low(text));
    if wanted.is_empty() {
        return Vec::new();
    }
    if let Some(at) = (letters.windows(wanted.len())).position(|window| window == wanted) {
        return vec![(at, at + wanted.len())];
    }
    if let Some(pieces) = humps(typed, text) {
        return pieces;
    }
    let mut next = wanted.iter().peekable();
    let mut found = Vec::new();
    for (at, sign) in letters.iter().enumerate() {
        if next.peek() == Some(&sign) {
            found.push((at, at + 1));
            next.next();
        }
    }

    match next.peek() {
        Some(_) => Vec::new(),
        None => found,
    }
}

/// Идут ли знаки `typed` в `text` по порядку; число - насколько плотно: знаки подряд и
/// с начала слова ценятся выше.
fn in_order(typed: &str, text: &str) -> Option<i32> {
    let mut wanted = typed.chars().peekable();
    let (mut score, mut last, mut before) = (0, None, None);
    for (at, sign) in text.chars().enumerate() {
        if wanted.peek() == Some(&sign) {
            score += match last {
                Some(last) if last + 1 == at => 5,
                _ => 1,
            };
            // Начало слова: после разделителя или в начале текста.
            if before.is_none_or(|before: char| !before.is_alphanumeric()) {
                score += 3;
            }
            last = Some(at);
            wanted.next();
        }
        before = Some(sign);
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
pub(super) fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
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
    fn file_name_with_a_typo_is_still_found() {
        assert_eq!(typo("Brodcast", "BroadcastingService.php"), Some(1));
        assert_eq!(typo("servcie", "ServiceProvider.php"), Some(1));
        assert_eq!(typo("bcast", "BroadcastingService.php"), None);
        assert_eq!(typo("xyzzy", "BroadcastingService.php"), None);
    }

    #[test]
    fn path_is_scored_by_its_letters_in_order() {
        assert_eq!(score("xyz", "src/app.rs"), None);
        assert!(score("", "src/app.rs").is_some());
        // Подстрока имени файла выше букв, разбросанных по пути.
        let deep = "app/src/Security/src/Service/MFA/TOTPSecretEncryptor.php";
        assert!(score("TOTP", deep) > score("TOTP", "app/src/tests/output/ping.php"));
        assert!(score("TOTP", deep) > score("TOTP", "app/totp/Service.php"));
        // Куски с начал слов: TOTPServ - TOTP и Serv, без Something.
        assert_eq!(
            humps("TOTPServ", "TOTPSomethingService.php"),
            Some(vec![(0, 4), (13, 17)])
        );
        assert_eq!(
            lit("totpserv", "TOTPSomethingService.php"),
            [(0, 4), (13, 17)]
        );
        assert!(
            score("TOTPServ", "a/TOTPSomethingService.php")
                > score("TOTPServ", "a/TOTPxSxexrxv.php")
        );
        assert!(
            score("TOTPServ", "a/TOTPService.php")
                > score("TOTPServ", "a/TOTPSomethingService.php")
        );
        assert_eq!(humps("ab", "xaxb"), None);
        // Набрано заглавными - точный регистр выше.
        assert!(score("TOTP", "a/TOTPService.php") > score("TOTP", "a/TotpService.php"));
        assert_eq!(
            score("totp", "a/TOTPService.php"),
            score("totp", "a/TotpService.php")
        );
        assert!(score("APP", "src/app.rs").is_some());
        // Начало имени файла и знаки подряд ценятся выше разбросанных по пути.
        assert!(score("app", "src/app.rs") > score("app", "assets/pepe.desktop"));
        assert!(score("paint", "src/paint.rs") > score("paint", "src/paint/chrome.rs"));
        // Знаки подряд считаются по знакам, а не по байтам.
        assert_eq!(score("аб", "аб"), score("ab", "ab"));
        assert!(score("отчёт", "доки/отчёт.md") > score("отчёт", "о/т/ч/ё/т.md"));
    }
}
