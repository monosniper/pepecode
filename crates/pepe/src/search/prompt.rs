//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту,
//! быстрое открытие файла, символы, ветки; список найденного в панели.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use pepe_core::{Cursor, Query};
use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use crate::{
    app::{App, Event},
    chrome::status::Work,
    editor::{
        input_field::{Field, Keyed},
        keys::shortcut,
    },
};
use crate::{
    editor::scroll::List,
    infra::process::LOCAL,
    paint,
    search::fuzzy,
    vcs::{branch_review::Target, git},
};

/// Наибольшее число файлов в списке быстрого открытия.
const FILES: usize = 200;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];
/// Больше стольких файлов обход проекта без git не собирает.
pub(crate) const WALKED: usize = 200_000;

/// О чём спрашивает строка ввода.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ask {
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
    pub(crate) fn label(self) -> &'static str {
        match self {
            Ask::Find => "Найти",
            Ask::Grep => "Найти в проекте",
            Ask::File => "Файл",
            Ask::Branch => "Показать ветку",
            Ask::Checkout => "Переключить ветку",
            Ask::Review => "Ссылка на merge request или pull request (Ctrl+V)",
            Ask::Chat => "Claude",
            Ask::Gitlab => "Узел GitLab, например git.example.ru",
            Ask::Create | Ask::Rename => "Имя",
        }
    }
}

/// Строка ввода на месте строки статуса.
pub(crate) struct Prompt {
    pub(crate) ask: Ask,
    pub(crate) field: Field,
    /// Номер строки ввода, свой у каждой открытой: по нему ответ буфера обмена находит ту,
    /// что его просила.
    pub(crate) id: u64,
}

impl Prompt {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(crate) fn new(ask: Ask, text: String) -> Self {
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
    pub(crate) label: String,
    pub(crate) aim: Aim,
    /// Номера символов набранного в имени: считаются, когда список предложен.
    pub(crate) letters: Vec<usize>,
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
    pub(crate) fn file(label: String, path: PathBuf, place: Option<Cursor>) -> Self {
        Self {
            label,
            aim: Aim::File { path, place },
            letters: Vec::new(),
        }
    }

    /// Имя файла строки в окошке поиска файла и каталог, где он лежит (у файла в корне -
    /// `root_name`).
    pub(crate) fn parts<'a>(&'a self, root_name: &'a str) -> (&'a str, &'a str) {
        let (dir, name) = (self.label.rsplit_once('/')).unwrap_or(("", &self.label));

        (name, if dir.is_empty() { root_name } else { dir })
    }

    /// Файл, к которому ведёт строка, если она о файле.
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.aim {
            Aim::File { path, .. } => Some(path),
            _ => None,
        }
    }
}

impl App {
    /// Открывает строку ввода. Поиск в файле требует показанного текста, остальное - проекта.
    pub(crate) fn ask(&mut self, ask: Ask) {
        // Другая строка ввода из предпросмотра поиска по проекту закрывает его окошко.
        if self.grepping() && ask != Ask::Grep {
            self.dismiss();
        }
        let text = self
            .shown_tab()
            .is_some_and(|editor| editor.buffer().is_supported());
        if (ask == Ask::Find && !text) || (ask != Ask::Find && !self.has_project()) {
            return;
        }
        // Поиск начинается с выделенного текста, если он в одну строку.
        let one_line = |editor: &&pepe_core::Editor| {
            (editor.selection()).is_some_and(|(start, end)| start.line == end.line)
        };
        let selected = self
            .shown_tab()
            .filter(|_| matches!(ask, Ask::Find | Ask::Grep))
            .filter(one_line)
            .and_then(|editor| editor.selected_text());
        // Поиск по проекту без выделения открывается с прежним искомым и его списком.
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, Ask::Grep) => self.find.grep.query.clone(),
            (None, _) => String::new(),
        };
        if ask == Ask::Find {
            self.trace();
        }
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
    pub(crate) fn typed(&mut self, event: &KeyEvent) {
        if self.grepping() {
            let page = self.finder_page();
            if self.grep_key(&event.logical_key, page) {
                return;
            }
        }
        let modifiers = self.mouse.modifiers;
        let letter = shortcut(&event.logical_key, event.physical_key);
        // Список под строкой ввода есть у быстрого открытия и выбора ветки.
        let listed = self.find.asking(&[Ask::File, Ask::Branch, Ask::Checkout]);
        if listed && self.hit_key(&event.logical_key, false) {
            return;
        }
        let Some(prompt) = &mut self.find.prompt else {
            return;
        };
        match (&event.logical_key, &event.text) {
            // Набранное в поле настройки не теряется ни одним путём закрытия.
            (Key::Named(NamedKey::Escape), _) if prompt.ask == Ask::Gitlab => {
                return self.typed_setting();
            }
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
            // Сочетание, открывшее эту строку ввода, закрывает её.
            _ if modifiers.control_key()
                && letter
                    .filter(|letter| !matches!(letter, 'a' | 'c' | 'x' | 'v'))
                    .and_then(|letter| asked(letter, modifiers.shift_key()))
                    == Some(prompt.ask) =>
            {
                return self.dismiss();
            }
            _ => {}
        }
        let text = event.text.as_deref();
        match prompt
            .field
            .key(&event.logical_key, text, letter, modifiers)
        {
            Keyed::Passed => return,
            Keyed::Moved => return self.redraw(),
            Keyed::Edited => {}
            Keyed::Copy(cut) => {
                let text = prompt.field.selected_text();
                match crate::editor::keys::exchange(
                    if cut { 'x' } else { 'c' },
                    self.pasting.is_some(),
                    text.is_some(),
                ) {
                    crate::editor::keys::Exchange::Busy => {
                        return self.say(crate::editor::keys::CLIPBOARD_BUSY.into());
                    }
                    crate::editor::keys::Exchange::Copy { cut } => {
                        if let (Some(text), Some(clipboard)) = (text, &self.clipboard) {
                            clipboard.copy(text);
                            self.line_copy = None;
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
            Keyed::Paste => {
                if self.pasting.is_some() {
                    return self.say(crate::editor::keys::CLIPBOARD_BUSY.into());
                }
                if let Some(clipboard) = &self.clipboard {
                    self.pasting = Some(crate::app::Pasting::Prompt(prompt.id));
                    clipboard.paste();
                }
                return;
            }
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    pub(crate) fn refresh(&mut self) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File | Ask::Branch | Ask::Checkout) => self.filter(),
            Some(Ask::Grep) => self.grep(),
            Some(Ask::Create | Ask::Rename) => self.file_ops.error = None,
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
            Some(Ask::File) => self.open_hit(self.find.hit, back),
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
    pub(crate) fn dismiss(&mut self) {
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
        let (Some(prompt), Some(editor)) = (&self.find.prompt, self.shown_tab()) else {
            return;
        };
        let id = self.find.searched.next();
        if prompt.field.text.is_empty() {
            self.find.found = Arc::default();
            return;
        }
        let snapshot = editor.buffer().snapshot();
        let query = Query::new(&prompt.field.text);
        let (proxy, searched) = (self.proxy.clone(), self.find.searched.clone());
        self.begin(Work::Searching);
        // Поток на каждую букву; поиск, сменённый следующей буквой, бросается, но отвечает:
        // ответ снимает подпись поиска.
        proxy.spawn(move || {
            let wanted = || searched.is_current(id);
            let found = snapshot.find(&query, wanted).unwrap_or_default();
            Event::Found(id, found)
        });
    }

    /// Вхождения поиска `id` в показанном файле. Ответ на устаревший запрос и ответ, пришедший
    /// после закрытия строки поиска, отбрасываются.
    pub(crate) fn found(&mut self, id: u64, found: Vec<(usize, usize, usize)>) {
        let finding = self.find.asking(&[Ask::Find]);
        if self.find.searched.is_current(id) && finding {
            self.find.found = Arc::new(found);
            self.jump(0);
            self.redraw();
        }
    }

    /// Выделяет вхождение: ближайшее от курсора (`step` 0), следующее (1) или предыдущее (-1),
    /// по кругу.
    fn jump(&mut self, step: isize) {
        let (Some(editor), false) = (self.shown_tab(), self.find.found.is_empty()) else {
            return;
        };
        let at = (editor.selection()).map_or(editor.cursor(), |(start, _)| start);
        let index = next(&self.find.found, (at.line, at.column), step);
        let (line, start, end) = self.find.found[index];
        let at = |column| Cursor { line, column };
        self.reach(at(start), Some(at(end)));
    }

    /// Нажатие в окошке поиска по файлу: кнопки ведут к предыдущему и следующему найденному
    /// и закрывают окошко. `true` - нажатие досталось окошку.
    pub(crate) fn findbar_click(&mut self) -> bool {
        match self.mouse.hot {
            paint::Target::Find(paint::FindButton::Previous) => self.jump(-1),
            paint::Target::Find(paint::FindButton::Next) => self.jump(1),
            paint::Target::Find(paint::FindButton::Close) => self.dismiss(),
            _ => return false,
        }

        true
    }

    /// Номер выделенного вхождения (от нуля) и число вхождений, для окошка поиска.
    pub(crate) fn counter(&self) -> (Option<usize>, usize) {
        let start = self.shown_tab().and_then(|editor| editor.selection());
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
    pub(crate) fn offer(&mut self, mut hits: Vec<Hit>) {
        let (modal, popup) = (self.listing_modal(), self.branch_popup());
        // Окошки подсвечивают куски набранного - в имени файла, в имени ветки целиком: они
        // ищутся раз на список, а не в кадре.
        if let Some(prompt) = self.find.prompt.as_ref().filter(|_| modal || popup) {
            let query = fuzzy::Query::new(&prompt.field.text);
            for hit in &mut hits {
                let text = if popup { &hit.label } else { hit.parts("").0 };
                hit.letters = query.find(text).map_or(Vec::new(), |found| found.letters());
            }
        }
        (self.find.hits, self.find.hit, self.find.listing) = (hits, 0, !modal && !popup);
        self.find.hits_scroll.reset();
        if self.split.panel == 0.0 && !modal && !popup {
            self.split.panel = self.kept;
        }
    }

    /// Открыт выбор ветки: список - в окошке под кнопкой ветки.
    pub(crate) fn branch_popup(&self) -> bool {
        self.find.asking(&[Ask::Checkout, Ask::Branch])
    }

    /// Окошко веток: левый край кнопки ветки и строки списка.
    pub(crate) fn branch_lines(&mut self) -> (f32, Vec<(String, Option<bool>)>) {
        let scale = (self.surface.as_ref()).map_or(1.0, |surface| {
            crate::editor::layout::scale(surface.window(), self.split)
        });
        let (project, branch) = self.heading();
        let heading = paint::Heading {
            project: &project,
            branch: &branch,
            checkout: true,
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

    /// Сколько строк видно в окошке веток.
    fn branches_page(&mut self) -> usize {
        let Some(surface) = &self.surface else {
            return 1;
        };
        let window = surface.window();
        let (title, scale) = (
            crate::editor::layout::layout(window, self.split).title,
            crate::editor::layout::scale(window, self.split),
        );
        let size = window.inner_size();
        let area = (
            size.width as usize,
            (size.height as usize).saturating_sub(title.height),
        );

        self.painter
            .branches_page(scale, area, self.find.hits.len())
    }

    /// Нажатие при открытом окошке веток: строка переключает ветку, нажатие мимо закрывает
    /// окошко. `true` - нажатие досталось окошку.
    pub(crate) fn branch_click(&mut self) -> bool {
        if !self.branch_popup() {
            return false;
        }
        match self.mouse.hot {
            paint::Target::Line(row) => self.open_hit(row, false),
            _ if self.mouse.zone == paint::Zone::Float => {}
            _ => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Открыт поиск файла по имени: его список - в окошке посреди редактора.
    pub(crate) fn listing_modal(&self) -> bool {
        self.find.asking(&[Ask::File])
    }

    /// Нажатие при открытом окошке поиска файла: строка открывается, нажатие мимо
    /// закрывает окошко. `true` - нажатие досталось окошку.
    pub(crate) fn list_click(&mut self) -> bool {
        if !self.listing_modal() {
            return false;
        }
        match self.mouse.hot {
            paint::Target::Line(row) => self.open_hit(row, self.mouse.modifiers.shift_key()),
            _ if self.mouse.zone == paint::Zone::Float => {}
            _ => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Читает список файлов проекта в фоновом потоке; он приходит событием `Files`.
    pub(crate) fn index(&mut self) {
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
    pub(crate) fn files(&mut self, root: &Path, files: Vec<String>, cut: bool) {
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
                        letters: Vec::new(),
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
    pub(crate) fn ranked(&mut self, id: u64, files: Vec<String>) {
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

    /// Клавиша выбора в списке найденного (`keys::pick`): заголовок группы не выбирается.
    /// `edges` - Home и End тоже для списка, а не для строки ввода. `false` - клавиша не
    /// для списка.
    pub(crate) fn hit_key(&mut self, key: &Key, edges: bool) -> bool {
        let shape = (self.find.hits.len(), self.hits_page());
        let hits = &self.find.hits;
        let title = |row: usize| matches!(hits[row].aim, Aim::Title);
        let Some(hit) = crate::editor::keys::pick(key, self.find.hit, shape, edges, title) else {
            return false;
        };
        self.hit_to(hit);

        true
    }

    /// Выбор встаёт на строку `hit` и прокручивает список за ней.
    fn hit_to(&mut self, hit: usize) {
        if std::mem::replace(&mut self.find.hit, hit) != hit {
            self.reveal_hit();
            self.redraw();
        }
    }

    /// Выбор сходит с заголовка группы на ближайшую строку под ним.
    pub(crate) fn settle_hit(&mut self) {
        let hits = &self.find.hits;
        let last = hits.len().saturating_sub(1);
        let title = |row: usize| matches!(hits.get(row).map(|hit| &hit.aim), Some(Aim::Title));
        let hit = crate::editor::keys::settle(self.find.hit.min(last), 1, last, title);
        self.hit_to(hit);
    }

    /// Сколько строк списка найденного видно: в окошке поиска файла, окошке веток или панели.
    pub(crate) fn hits_page(&mut self) -> usize {
        if self.listing_modal() {
            return self.finder_page();
        }
        if self.branch_popup() {
            return self.branches_page();
        }

        self.tree_page().floor().max(1.0) as usize
    }

    /// Прокручивает список так, чтобы выбранная строка была видна.
    pub(crate) fn reveal_hit(&mut self) {
        let page = self.hits_page();
        self.find.hits_scroll.show(self.find.hit, page);
    }

    /// Убрать список найденного из панели (Esc в панели и в редакторе, сегмент шапки, повторное
    /// нажатие открывшего) - единственная точка: на месте списка - дерево, клавиши - редактору.
    pub(crate) fn close_listing(&mut self) {
        self.find.listing = false;
        self.focus(false);
        self.redraw();
    }

    /// Открывает строку `row` списка найденного - Enter и щелчок в окошке быстрого открытия,
    /// окошке веток и списке в панели: файл, а в нём найденное место (`aside` - в соседней
    /// панели), ветку переключает. Окошко быстрого открытия на этом закрывается.
    pub(crate) fn open_hit(&mut self, row: usize, aside: bool) {
        let Some(hit) = self.find.hits.get(row) else {
            return;
        };
        let file = match &hit.aim {
            Aim::File { path, place } => Some((path.clone(), *place)),
            _ => None,
        };
        self.find.hit = row;
        if self.find.asking(&[Ask::Branch, Ask::Checkout]) {
            return self.submit(false);
        }
        if self.find.asking(&[Ask::File]) {
            self.dismiss();
        }
        match file {
            Some((path, place)) if aside => self.go_aside(path, place, false),
            Some((path, place)) => self.go(path, place),
            None => {}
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

            let paths = paths.map(|path| PathBuf::from(crate::platform::os_str(path)));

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
pub(crate) fn walk(root: &Path, dir: &Path, files: &mut Vec<PathBuf>, stale: &dyn Fn() -> bool) {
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
pub(crate) struct Finder {
    /// Строка ввода, открытая на месте строки статуса.
    pub(crate) prompt: Option<Prompt>,
    /// Список в панели файлов: найденное в проекте или файлы для быстрого открытия.
    pub(crate) hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    pub(crate) hit: usize,
    pub(crate) hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    pub(crate) listing: bool,
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    pub(crate) found: Arc<Vec<(usize, usize, usize)>>,
    /// Номер последнего запроса поиска в файле: ответы на прежние отбрасываются.
    pub(crate) searched: crate::infra::work_queue::Latest,
    /// Окошко поиска по проекту: найденное и выбранное.
    pub(crate) grep: crate::search::project_search::Grep,
    /// Файлы проекта для быстрого открытия, пути от его корня.
    pub(crate) files: Arc<Vec<String>>,
    /// Номер последнего запроса быстрого открытия файла: ответы на прежние отбрасываются.
    pub(crate) ranked: u64,
    /// Место, на которое встанет предпросмотр поиска, когда покажется его файл: файл, начало
    /// и конец найденного.
    pub(crate) peek_at: Option<(PathBuf, Cursor, Cursor)>,
}

impl Finder {
    /// Открыта строка ввода одного из видов `asks`.
    pub(crate) fn asking(&self, asks: &[Ask]) -> bool {
        (self.prompt.as_ref()).is_some_and(|prompt| asks.contains(&prompt.ask))
    }

    /// Проект сменился: найденное и файлы прежнего проекта забываются, ответы на запросы
    /// о нём отбрасываются.
    pub(crate) fn forget_project(&mut self) {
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
    pub(crate) fn hit_row<'a>(&'a self, index: usize, root_name: &'a str) -> paint::FileRow<'a> {
        let hit = &self.hits[index];
        let (name, dir) = hit.parts(root_name);

        paint::FileRow {
            name,
            dir,
            letters: &hit.letters,
        }
    }

    /// Надпись на месте пустого списка окна поиска файла и сводка в его подвале.
    pub(crate) fn hit_heading(&self) -> (&'static str, String) {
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
            crate::infra::util::plural(files, ["файла", "файлов", "файлов"])
        );

        (empty, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_click_in_quick_open_opens_aside_and_closes_the_window() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        let path = app.tabs[0].buffer().path().to_owned();
        let dir = crate::infra::util::TempDir::new("prompt");
        let other = dir.join("b.txt");
        fs::write(&other, "b").unwrap();
        app.tabs.push(pepe_core::Editor::new(
            pepe_core::Buffer::open(&other).unwrap(),
        ));
        app.find.prompt = Some(Prompt::new(Ask::File, String::new()));
        app.find.hits = vec![Hit::file("a.txt".into(), path.clone(), None)];
        app.mouse.modifiers = winit::keyboard::ModifiersState::SHIFT;
        app.mouse.hot = paint::Target::Line(0);
        assert!(app.list_click());
        assert!(app.find.prompt.is_none());
        // Файл уехал в соседнюю панель, как по Shift+Enter.
        let index = app.tab_of(&path).unwrap();
        assert!(app.panes.right(index) != app.panes.right(1 - index));
    }

    #[test]
    fn any_listing_close_gives_the_keys_to_the_editor() {
        let (mut app, _events) = crate::app::tests::headless();
        (app.find.listing, app.browsing) = (true, true);
        app.mouse.hot = paint::Target::Head(paint::HeadSpot::Segment(0));
        app.pick();
        assert!(!app.find.listing && !app.browsing);
    }

    #[test]
    fn search_in_file_returns_back_to_where_it_started() {
        let (mut app, _events) = crate::app::tests::with_tab("found.txt", "a\nb\nfoo\nfoo\n");
        app.ask(Ask::Find);
        app.find.found = Arc::new(vec![(2, 0, 3), (3, 0, 3)]);
        app.jump(0);
        app.jump(1);
        app.dismiss();
        assert_eq!(app.tabs[0].cursor().line, 3);
        app.travel(true);
        assert_eq!(app.tabs[0].cursor().line, 0);
    }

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
