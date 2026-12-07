//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту,
//! быстрое открытие файла, символы, ветки; список найденного в панели.

use std::{
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use pepe_core::{Command, Cursor, Query};
use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use super::{
    App, Event, Follow, Work,
    input::{Field, Step},
    keys::shortcut,
};
use crate::{fuzzy, git, paint, process::LOCAL, review::Target, scroll::List};

/// Наибольшее число файлов в списке быстрого открытия.
const FILES: usize = 200;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];
/// Больше стольких файлов обход проекта без git не собирает.
pub(super) const WALKED: usize = 200_000;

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
    /// Узел GitLab: значение настройки с экрана настроек.
    Gitlab,
}

impl Ask {
    /// Подпись строки ввода в строке статуса или заголовок её окошка.
    pub(super) fn label(self) -> &'static str {
        match self {
            Ask::Find => "Найти",
            Ask::Grep => "Найти в проекте",
            Ask::File => "Файл",
            Ask::Branch => "Показать ветку",
            Ask::Checkout => "Переключить ветку",
            Ask::Review => "Ссылка на merge request или pull request (Ctrl+V)",
            Ask::Chat => "Claude",
            Ask::Gitlab => "Узел GitLab, например git.example.ru",
            Ask::Create => "Новый файл (с / в конце - папка)",
            Ask::Rename => "Новое имя",
        }
    }
}

/// Строка ввода на месте строки статуса.
pub(super) struct Prompt {
    pub(super) ask: Ask,
    pub(super) field: Field,
    /// Номер строки ввода, свой у каждой открытой: по нему ответ буфера обмена находит ту,
    /// что его просила.
    pub(super) id: u64,
}

impl Prompt {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(super) fn new(ask: Ask, text: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        Self {
            ask,
            field: Field::new(text),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

/// Строка списка: подпись и то, к чему она ведёт.
pub struct Hit {
    pub(super) label: String,
    pub(super) aim: Aim,
    /// Куски набранного в имени (номера символов): считаются, когда список предложен.
    pub(super) pieces: Vec<(usize, usize)>,
}

/// К чему ведёт строка списка.
pub enum Aim {
    /// Файл и место в нём, на которое встаёт курсор.
    File {
        path: PathBuf,
        place: Option<Cursor>,
    },
    /// Ветка; `remote` - есть только в origin.
    Branch { name: String, remote: bool },
    /// Заголовок группы: не выбирается.
    Title,
}

impl Hit {
    /// Строка о файле `path`, с местом `place` в нём.
    pub(super) fn file(label: String, path: PathBuf, place: Option<Cursor>) -> Self {
        Self {
            label,
            aim: Aim::File { path, place },
            pieces: Vec::new(),
        }
    }

    /// Имя файла строки в окошке поиска файла и каталог, где он лежит (у файла в корне -
    /// `root_name`).
    pub(super) fn parts<'a>(&'a self, root_name: &'a str) -> (&'a str, &'a str) {
        let (dir, name) = (self.label.rsplit_once('/')).unwrap_or(("", &self.label));

        (name, if dir.is_empty() { root_name } else { dir })
    }

    /// Файл, к которому ведёт строка, если она о файле.
    pub(super) fn path(&self) -> Option<&Path> {
        match &self.aim {
            Aim::File { path, .. } => Some(path),
            _ => None,
        }
    }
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
        let one_line = |editor: &&pepe_core::Editor| {
            (editor.selection()).is_some_and(|(start, end)| start.line == end.line)
        };
        let selected = (self.tabs.get(self.active))
            .filter(|_| matches!(ask, Ask::Find | Ask::Grep))
            .filter(one_line)
            .and_then(|editor| editor.selected_text());
        // Поиск по проекту без выделения открывается с прежним искомым и его списком.
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, Ask::Grep) => self.find.grep.query.clone(),
            (None, _) => String::new(),
        };
        self.find.prompt = Some(Prompt::new(ask, selected));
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
        let modifiers = self.mouse.modifiers;
        let held = modifiers.control_key() || modifiers.alt_key() || modifiers.super_key();
        let Some(prompt) = &mut self.find.prompt else {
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
                prompt.field.go(step, modifiers.shift_key());
                return self.redraw();
            }
            (Key::Named(NamedKey::Backspace), _) => {
                prompt.field.erase(true, modifiers.control_key())
            }
            (Key::Named(NamedKey::Delete), _) => prompt.field.erase(false, modifiers.control_key()),
            _ if modifiers.control_key() => {
                match shortcut(&event.logical_key, event.physical_key) {
                    Some('a') => {
                        prompt.field.select_all();
                        return self.redraw();
                    }
                    Some(letter @ ('c' | 'x')) => {
                        let text = prompt.field.selected_text();
                        match super::keys::exchange(letter, self.pasting.is_some(), text.is_some())
                        {
                            super::keys::Exchange::Busy => {
                                return self.say(super::keys::CLIPBOARD_BUSY.into());
                            }
                            super::keys::Exchange::Copy { cut } => {
                                if let (Some(text), Some(clipboard)) = (text, &self.clipboard) {
                                    clipboard.copy(text);
                                    if cut {
                                        prompt.field.erase(true, false);
                                        self.refresh();
                                    }
                                }
                            }
                            _ => {}
                        }
                        return self.redraw();
                    }
                    // Сочетание, открывшее эту строку ввода, закрывает её.
                    Some(letter) if asked(letter, modifiers.shift_key()) == Some(prompt.ask) => {
                        return self.dismiss();
                    }
                    // Ctrl+V: текст из буфера обмена встаёт на место выделения, когда придёт.
                    Some('v') => {
                        if self.pasting.is_some() {
                            return self.say(super::keys::CLIPBOARD_BUSY.into());
                        }
                        if let Some(clipboard) = &self.clipboard {
                            self.pasting = Some(super::Pasting::Prompt(prompt.id));
                            clipboard.paste();
                        }
                        return;
                    }
                    _ => return,
                }
            }
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                prompt.field.insert(text)
            }
            _ => return,
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    pub(super) fn refresh(&mut self) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File | Ask::Branch | Ask::Checkout) => self.filter(),
            Some(Ask::Grep) => self.grep(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    fn submit(&mut self, back: bool) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.jump(if back { -1 } else { 1 }),
            Some(Ask::Grep) => self.open_line(self.find.grep.picked, back),
            // С Shift файл открывается в соседней панели.
            Some(Ask::File) => {
                self.open_hit(back);
                self.dismiss();
            }
            Some(Ask::Branch) => {
                // Ветка из списка, а без подходящих в списке - набранная как есть.
                let typed = self
                    .find
                    .prompt
                    .as_ref()
                    .map(|prompt| prompt.field.text.clone());
                let picked = self
                    .find
                    .hits
                    .get(self.find.hit)
                    .and_then(|hit| match &hit.aim {
                        Aim::Branch { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                let name = picked.or(typed);
                self.dismiss();
                name.into_iter()
                    .for_each(|name| self.view(Target::Branch(name)));
            }
            Some(Ask::Review) => {
                let link = (self.find.prompt.as_ref())
                    .map(|prompt| prompt.field.text.clone())
                    .unwrap_or_default();
                self.dismiss();
                match git::review(&link) {
                    Some(review) => self.view(Target::Review(review)),
                    None => self.say("не похоже на ссылку merge request или pull request".into()),
                }
            }
            Some(Ask::Checkout) => {
                let picked = self
                    .find
                    .hits
                    .get(self.find.hit)
                    .and_then(|hit| match &hit.aim {
                        Aim::Branch { name, remote } => Some((name.clone(), *remote)),
                        _ => None,
                    });
                self.dismiss();
                if let Some((name, remote)) = picked {
                    self.checkout(name, remote);
                }
            }
            Some(Ask::Chat) => self.tell(),
            Some(Ask::Gitlab) => self.typed_setting(),
            Some(Ask::Create) => self.create(),
            Some(Ask::Rename) => self.rename(),
            None => {}
        }
    }

    /// Закрывает строку ввода: подсветка найденного гаснет, список файлов уступает дереву,
    /// идущий поиск по проекту остаётся без получателя.
    pub(super) fn dismiss(&mut self) {
        if let Some(prompt) = self.find.prompt.take() {
            self.find.grep.reset();
            if prompt.ask == Ask::Grep {
                self.end_peek(false);
            }
            self.find.found = Arc::default();
            self.find.listing &= !matches!(prompt.ask, Ask::File | Ask::Branch | Ask::Checkout);
            self.redraw();
        }
    }

    /// Ищет текст строки ввода в показанном файле в фоновом потоке; вхождения приходят
    /// событием `Found`. Пустую строку искать незачем.
    fn seek(&mut self) {
        let (Some(prompt), Some(editor)) = (&self.find.prompt, self.tabs.get(self.active)) else {
            return;
        };
        let id = self.find.searched.fetch_add(1, Ordering::Relaxed) + 1;
        if prompt.field.text.is_empty() {
            self.find.found = Arc::default();
            return;
        }
        let snapshot = editor.buffer().snapshot();
        let query = Query::new(&prompt.field.text);
        let (proxy, searched) = (self.proxy.clone(), Arc::clone(&self.find.searched));
        self.begin(Work::Searching);
        // Поток на каждую букву; поиск, сменённый следующей буквой, бросается, но отвечает:
        // ответ снимает подпись поиска.
        proxy.spawn(move || {
            let wanted = || searched.load(Ordering::Relaxed) == id;
            let found = snapshot.find(&query, wanted).unwrap_or_default();
            Event::Found(id, found)
        });
    }

    /// Вхождения поиска `id` в показанном файле. Ответ на устаревший запрос и ответ, пришедший
    /// после закрытия строки поиска, отбрасываются.
    pub(super) fn found(&mut self, id: u64, found: Vec<(usize, usize, usize)>) {
        let finding = self.find.asking(&[Ask::Find]);
        if id == self.find.searched.load(Ordering::Relaxed) && finding {
            self.find.found = Arc::new(found);
            self.jump(0);
            self.redraw();
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу.
    fn jump(&mut self, step: isize) {
        let (Some(editor), false) = (self.tabs.get(self.active), self.find.found.is_empty()) else {
            return;
        };
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let index = next(&self.find.found, (at.line, at.column), step);
        let (line, start, end) = self.find.found[index];
        let place = |column, select| Command::Place {
            cursor: Cursor { line, column },
            select,
        };
        self.apply_silently(place(start, false), Follow::Stay);
        self.apply_silently(place(end, true), Follow::Reveal);
    }

    /// Нажатие в окошке поиска по файлу: кнопки ведут к предыдущему и следующему найденному
    /// и закрывают окошко. `true` - нажатие досталось окошку.
    pub(super) fn findbar_click(&mut self) -> bool {
        let finding = self.find.asking(&[Ask::Find]);
        let Some(surface) = self
            .surface
            .as_ref()
            .filter(|_| finding && self.mouse.zone == super::Zone::Pane)
        else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let point = (self.mouse.at.x, self.mouse.at.y);
        match self.painter.findbar_at(point, scale, area) {
            Some(Some(0)) => self.jump(-1),
            Some(Some(1)) => self.jump(1),
            Some(Some(_)) => self.dismiss(),
            Some(None) => {}
            None => return false,
        }

        true
    }

    /// Номер выделенного вхождения (от нуля) и число вхождений, для окошка поиска.
    pub(super) fn counter(&self) -> (Option<usize>, usize) {
        let start = (self.tabs.get(self.active)).and_then(|editor| editor.selection());
        let at = start.and_then(|(start, _)| {
            let at = (start.line, start.column);

            (self
                .find
                .found
                .binary_search_by_key(&at, |&(line, column, _)| (line, column)))
            .ok()
        });

        (at, self.find.found.len())
    }

    /// Показывает список в панели файлов вместо дерева; список поиска файла - в
    /// окошке посреди редактора.
    pub(super) fn offer(&mut self, mut hits: Vec<Hit>) {
        let modal = self.listing_modal();
        // Окошко подсвечивает в именах куски набранного: они ищутся раз на список, а не в кадре.
        if let Some(prompt) = self.find.prompt.as_ref().filter(|_| modal) {
            let query = fuzzy::Query::new(&prompt.field.text);
            for hit in &mut hits {
                let found = query.find(hit.parts("").0);
                hit.pieces = found.map_or(Vec::new(), |found| found.marks);
            }
        }
        let popup = self.branch_popup();
        (self.find.hits, self.find.hit, self.find.listing) = (hits, 0, !modal && !popup);
        self.find.hits_scroll.reset();
        if self.split.panel == 0.0 && !modal && !popup {
            self.split.panel = self.kept;
        }
    }

    /// Открыт выбор ветки: список - в окошке под кнопкой ветки.
    pub(super) fn branch_popup(&self) -> bool {
        self.find.asking(&[Ask::Checkout, Ask::Branch])
    }

    /// Окошко веток: левый край кнопки ветки и строки списка.
    pub(super) fn branch_lines(&mut self) -> (f32, Vec<(String, Option<bool>)>) {
        let scale = (self.surface.as_ref())
            .map_or(1.0, |surface| super::scale(surface.window(), self.split));
        let (project, branch) = self.heading();
        let heading = paint::Heading {
            project: &project,
            branch: &branch,
        };
        let left = self.painter.branch_left(scale, heading);
        let checkout = self.find.asking(&[Ask::Checkout]);
        let lines = (self.find.hits.iter())
            .map(|hit| match &hit.aim {
                Aim::Branch { name, remote } => {
                    let current = checkout && !remote && *name == self.review.head;
                    (hit.label.clone(), Some(current))
                }
                _ => (hit.label.clone(), None),
            })
            .collect();

        (left, lines)
    }

    /// Нажатие при открытом окошке веток: строка переключает ветку, нажатие мимо закрывает
    /// окошко. `true` - нажатие досталось окошку.
    pub(super) fn branch_click(&mut self) -> bool {
        let Some(window) = self
            .surface
            .as_ref()
            .filter(|_| self.branch_popup())
            .map(|surface| surface.window())
        else {
            return false;
        };
        let size = window.inner_size();
        let scale = super::scale(window, self.split);
        let title = super::layout(window, self.split).title.height;
        let (left, lines) = self.branch_lines();
        let point = (self.mouse.window.x, self.mouse.window.y - title as f64);
        let area = (
            size.width as usize,
            (size.height as usize).saturating_sub(title),
        );
        let top = self.find.hits_scroll.top();
        match self
            .painter
            .branches_at(point, scale, area, (left, lines.len(), top))
        {
            Some(Some(row)) => {
                if lines.get(row).is_some_and(|(_, branch)| branch.is_some()) {
                    self.pick_hit(row);
                }
                true
            }
            Some(None) => true,
            None => {
                self.dismiss();
                false
            }
        }
    }

    /// Строка окошка веток под указателем.
    pub(super) fn branch_under(&mut self) -> Option<usize> {
        let window = self
            .surface
            .as_ref()
            .filter(|_| self.branch_popup())?
            .window();
        let size = window.inner_size();
        let scale = super::scale(window, self.split);
        let title = super::layout(window, self.split).title.height;
        let (left, lines) = self.branch_lines();
        let point = (self.mouse.window.x, self.mouse.window.y - title as f64);
        let area = (
            size.width as usize,
            (size.height as usize).saturating_sub(title),
        );
        let top = self.find.hits_scroll.top();
        let row = self
            .painter
            .branches_at(point, scale, area, (left, lines.len(), top))??;

        lines[row].1.is_some().then_some(row)
    }

    /// Открыт поиск файла по имени: его список - в окошке посреди редактора.
    pub(super) fn listing_modal(&self) -> bool {
        self.find.asking(&[Ask::File])
    }

    /// Нажатие при открытом окошке поиска файла: строка открывается, нажатие мимо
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
        let point = (self.mouse.at.x, self.mouse.at.y);
        let at = (self.mouse.zone == super::Zone::Pane)
            .then(|| {
                let count = self.find.hits.len();
                let top = self.find.hits_scroll.top();
                (self.painter).finder_at(point, scale, (area, true, count), top)
            })
            .flatten();
        match at {
            Some(Some(index)) => {
                if index < self.find.hits.len() {
                    self.find.hit = index;
                    self.open_hit(false);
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
        self.begin(Work::Searching);
        proxy.spawn(move || {
            let (files, cut) = files(&root);
            let files = (files.into_iter())
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            Event::Files(root, files, cut)
        });
    }

    /// Список файлов проекта `root` прочитан; список проекта, сменённого за время чтения,
    /// отбрасывается.
    pub(super) fn files(&mut self, root: &Path, files: Vec<String>, cut: bool) {
        if root != self.tree.root() {
            return;
        }
        if cut {
            self.say(format!(
                "в проекте без git больше {WALKED} файлов: ищутся только первые"
            ));
        }
        // Прежний список совпал с прочитанным: показанный список и выбор в нём остаются.
        let changed = *self.find.files != files;
        self.find.files = Arc::new(files);
        if changed && self.find.asking(&[Ask::File]) {
            self.filter();
            self.redraw();
        }
    }

    /// Файлы проекта или ветки, подходящие под текст строки ввода, лучшие первыми. Файлы
    /// проекта ранжируются в фоновом потоке и приходят событием `Ranked`: на 50 тыс. путей это
    /// десятки миллисекунд (замер в `rank_time_on_a_project`); веток - сотни, они сразу.
    fn filter(&mut self) {
        let Some(prompt) = &self.find.prompt else {
            return;
        };
        match prompt.ask {
            Ask::Checkout => self.offer_branches(),
            Ask::Branch => {
                let names = rank(&self.review.branch_names, &prompt.field.text, false, FILES);
                let hits = (names.into_iter())
                    .map(|name| Hit {
                        label: name.clone(),
                        pieces: Vec::new(),
                        aim: Aim::Branch {
                            name: name.clone(),
                            remote: false,
                        },
                    })
                    .collect();
                self.offer(hits);
            }
            _ => {
                self.find.ranked += 1;
                let (id, files) = (self.find.ranked, self.find.files.clone());
                let (typed, proxy) = (prompt.field.text.clone(), self.proxy.clone());
                proxy.spawn(move || {
                    let found = rank(&files, &typed, true, FILES).into_iter().cloned();
                    Event::Ranked(id, found.collect())
                });
            }
        }
    }

    /// Файлы проекта по запросу `id`, лучшие первыми. Ответ на устаревший запрос и ответ после
    /// закрытия строки ввода отбрасываются.
    pub(super) fn ranked(&mut self, id: u64, files: Vec<String>) {
        let asking = self.find.asking(&[Ask::File]);
        if id != self.find.ranked || !asking {
            return;
        }
        let root = self.tree.root();
        let hits = (files.into_iter())
            .map(|file| {
                let path = root.join(&file);
                Hit::file(file, path, None)
            })
            .collect();
        self.offer(hits);
        self.redraw();
    }

    /// Двигает выбор в списке на `rows` строк и прокручивает список за ним.
    pub(super) fn step(&mut self, rows: isize) {
        let last = self.find.hits.len().saturating_sub(1);
        let mut hit = self.find.hit.saturating_add_signed(rows).min(last);
        // Заголовок группы не выбирается: выбор переступает его в ту же сторону,
        // а при `rows == 0` - вниз.
        while matches!(
            self.find.hits.get(hit).map(|hit| &hit.aim),
            Some(Aim::Title)
        ) {
            match (rows >= 0 && hit < last, rows < 0 && hit > 0) {
                (true, _) => hit += 1,
                (_, true) => hit -= 1,
                _ => break,
            }
        }
        if std::mem::replace(&mut self.find.hit, hit) != hit {
            self.reveal_hit();
            self.redraw();
        }
    }

    /// Прокручивает список так, чтобы выбранная строка была видна.
    pub(super) fn reveal_hit(&mut self) {
        let page = match self.listing_modal() {
            true => self.finder_page(),
            false => self.tree_page().floor().max(1.0) as usize,
        };
        self.find.hits_scroll.show(self.find.hit, page);
    }

    /// Выбирает строку списка `row` и открывает её; список файлов быстрого открытия на этом
    /// закрывается, как по Enter.
    pub(super) fn pick_hit(&mut self, row: usize) {
        if row < self.find.hits.len() {
            self.find.hit = row;
            // У списка веток строка - не файл: щелчок выбирает ветку, как Enter.
            if self.find.asking(&[Ask::Branch, Ask::Checkout]) {
                return self.submit(false);
            }
            self.open_hit(false);
            if self.find.asking(&[Ask::File]) {
                self.dismiss();
            }
        }
    }

    /// Открывает выбранную строку списка: файл, а в нём найденное место; `aside` - в соседней
    /// панели.
    pub(super) fn open_hit(&mut self, aside: bool) {
        let Some(Aim::File { path, place }) = self.find.hits.get(self.find.hit).map(|hit| &hit.aim)
        else {
            return;
        };
        match aside {
            true => self.go_aside(path.clone(), *place, false),
            false => self.go(path.clone(), *place),
        }
    }
}

/// Строка ввода, которую открывает Ctrl (`shift` - Ctrl+Shift) с буквой `letter`.
fn asked(letter: char, shift: bool) -> Option<Ask> {
    match (letter, shift) {
        ('f', false) => Some(Ask::Find),
        ('f', true) => Some(Ask::Grep),
        ('p', _) | ('n', true) => Some(Ask::File),
        ('b', true) => Some(Ask::Branch),
        ('g', true) => Some(Ask::Checkout),
        ('m', true) => Some(Ask::Review),
        _ => None,
    }
}

/// Не больше `limit` имён из `names`, подходящих к набранному `typed`, лучшие первыми; при
/// равных - короче и раньше по алфавиту. Если буквы по порядку не нашлись нигде, а `typos`, -
/// имена файлов, близкие к набранному: возможно, в нём опечатка.
fn rank<'a>(names: &'a [String], typed: &str, typos: bool, limit: usize) -> Vec<&'a String> {
    let query = fuzzy::Query::new(typed);
    let scored = names
        .iter()
        .filter_map(|file| Some((query.path(file)?, file)));
    let mut scored: Vec<_> = scored.collect();
    if scored.is_empty() && typed.chars().count() >= 3 && typos {
        let close = names.iter().filter_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let distance = fuzzy::typo(typed, name)?;

            Some((-(distance as i32), file))
        });
        scored = close.collect();
    }
    let order = |a: &(i32, &String), b: &(i32, &String)| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    };
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, order);
        scored.truncate(limit);
    }
    scored.sort_by(order);

    scored.into_iter().map(|(_, file)| file).collect()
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

/// Файлы проекта, пути от его корня: по git, если это репозиторий (с учётом `.gitignore`),
/// иначе обходом каталогов.
fn files(root: &Path) -> (Vec<PathBuf>, bool) {
    let listed = ["ls-files", "-co", "--exclude-standard", "-z"];
    match git::output(root, &listed, LOCAL) {
        Ok(listed) => {
            let paths = listed.split(|&byte| byte == 0);
            let paths = paths.filter(|path| !path.is_empty());

            let paths = paths.map(|path| PathBuf::from(OsStr::from_bytes(path)));

            (paths.collect(), false)
        }
        _ => {
            let mut files = Vec::new();
            walk(root, Path::new(""), &mut files, &|| false);
            let cut = files.len() >= WALKED;

            (files, cut)
        }
    }
}

/// Собирает файлы каталога `dir` (путь от корня `root`) и его подкаталогов, кроме скрытых
/// и каталогов из `SKIPPED`, но не больше `WALKED`; `stale` - обход больше не нужен.
pub(super) fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, stale: &dyn Fn() -> bool) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= WALKED || stale() {
            return;
        }
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|name| !name.starts_with('.') && !SKIPPED.contains(&name));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && known => walk(root, &dir.join(name), files, stale),
            Ok(kind) if kind.is_file() => files.push(dir.join(name)),
            _ => {}
        }
    }
}

/// Строка ввода и списки поиска: файлы проекта, найденное в файле и по проекту, предпросмотр.
#[derive(Default)]
pub(super) struct Finder {
    /// Строка ввода, открытая на месте строки статуса.
    pub(super) prompt: Option<Prompt>,
    /// Список в панели файлов: найденное в проекте или файлы для быстрого открытия.
    pub(super) hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    pub(super) hit: usize,
    pub(super) hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    pub(super) listing: bool,
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    pub(super) found: Arc<Vec<(usize, usize, usize)>>,
    /// Номер последнего запроса поиска в файле: ответы на прежние отбрасываются.
    pub(super) searched: Arc<AtomicU64>,
    /// Окошко поиска по проекту: найденное и выбранное.
    pub(super) grep: super::grep::Grep,
    /// Файлы проекта для быстрого открытия, пути от его корня.
    pub(super) files: Arc<Vec<String>>,
    /// Номер последнего запроса быстрого открытия файла: ответы на прежние отбрасываются.
    pub(super) ranked: u64,
    /// Место, на которое встанет предпросмотр поиска, когда покажется его файл: файл, начало
    /// и конец найденного.
    pub(super) peek_at: Option<(PathBuf, Cursor, Cursor)>,
}

impl Finder {
    /// Открыта строка ввода одного из видов `asks`.
    pub(super) fn asking(&self, asks: &[Ask]) -> bool {
        (self.prompt.as_ref()).is_some_and(|prompt| asks.contains(&prompt.ask))
    }

    /// Проект сменился: найденное и файлы прежнего проекта забываются, ответы на запросы
    /// о нём отбрасываются.
    pub(super) fn forget_project(&mut self) {
        self.grep.clear();
        self.files = Arc::default();
        self.hits.clear();
        self.hit = 0;
        self.hits_scroll.reset();
        self.listing = false;
        self.peek_at = None;
        self.ranked += 1;
    }

    /// Строка `index` окна поиска файла: имя, каталог, куски набранного в имени.
    pub(super) fn hit_row<'a>(&'a self, index: usize, root_name: &'a str) -> paint::FileRow<'a> {
        let hit = &self.hits[index];
        let (name, dir) = hit.parts(root_name);

        paint::FileRow {
            name,
            dir,
            pieces: &hit.pieces,
        }
    }

    /// Надпись на месте пустого списка окна поиска файла и сводка в его подвале.
    pub(super) fn hit_heading(&self) -> (&'static str, String) {
        let typed = (self.prompt.as_ref()).is_some_and(|prompt| !prompt.field.text.is_empty());
        let empty = match (self.files.is_empty(), typed) {
            (true, _) => "читаю список файлов…",
            (false, false) => "имя файла или его части: SesLoTe",
            (false, true) => "ничего не найдено",
        };
        let files = self.files.len();
        let total = format!(
            "{} из {files} {}",
            self.hits.len(),
            crate::util::plural(files, ["файла", "файлов", "файлов"])
        );

        (empty, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_ranked_best_first_and_cut_to_the_limit() {
        let names = ["src/b.rs", "src/a.rs", "lib/deep/a.rs", "readme.md"].map(String::from);
        assert_eq!(
            rank(&names, "a.rs", true, 10),
            ["src/a.rs", "lib/deep/a.rs"]
        );
        assert_eq!(rank(&names, "rs", true, 2).len(), 2);
        // Опечатка: близкое имя файла, но не у веток.
        assert_eq!(rank(&names, "raedme", true, 10), ["readme.md"]);
        assert!(rank(&names, "raedme", false, 10).is_empty());
    }

    /// Замер `rank` на файлах проекта `PEPE_RANK_PROJECT` (git ls-files); файлы ранжируются
    /// в фоновом потоке, бюджет кадра к замеру не относится:
    /// `PEPE_RANK_PROJECT=<каталог> cargo test --release -- --ignored --nocapture rank_`.
    #[test]
    #[ignore = "нужен проект на диске"]
    fn rank_time_on_a_project() {
        let Ok(root) = std::env::var("PEPE_RANK_PROJECT") else {
            return;
        };
        let listed = std::process::Command::new("git")
            .args(["-C", &root, "ls-files"])
            .output()
            .unwrap();
        let names: Vec<String> = (String::from_utf8_lossy(&listed.stdout).lines())
            .map(String::from)
            .collect();
        // Набор по буквам, как в строке ввода; последние два - без совпадений и с опечаткой.
        for typed in [
            "AccountService",
            "acsrv",
            "controller.php",
            "qqzzxxw",
            "Acountsrevice",
        ] {
            let mut times: Vec<f64> = (1..=typed.chars().count())
                .flat_map(|count| std::iter::repeat_n(count, 20))
                .map(|count| {
                    let part: String = typed.chars().take(count).collect();
                    let started = std::time::Instant::now();
                    std::hint::black_box(rank(&names, &part, true, FILES));
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let (median, p99) = (times[times.len() / 2], times[times.len() * 99 / 100]);
            println!(
                "{} файлов, {typed}: медиана {median:.2} мс, p99 {p99:.2} мс",
                names.len()
            );
        }
    }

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
}
