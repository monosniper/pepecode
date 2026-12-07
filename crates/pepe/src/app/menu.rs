//! Всплывающие списки в редакторе: меню по правой кнопке и выбор из нескольких мест.

use std::path::PathBuf;

use pepe_core::{Command, Cursor};
use winit::keyboard::{Key, NamedKey};

use super::{
    App, Follow,
    complete::Completing,
    layout, pane, scale,
    servers::{Places, Spot},
};
use crate::paint;

/// Действие меню по правой кнопке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Blame,
    Cut,
    Copy,
    Paste,
}

impl Action {
    const ALL: [Action; 4] = [Action::Blame, Action::Cut, Action::Copy, Action::Paste];

    /// Подпись строки и сочетание клавиш того же действия.
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Action::Blame => ("Git Blame", "Ctrl+Alt+A"),
            Action::Cut => ("Вырезать", "Ctrl+X"),
            Action::Copy => ("Копировать", "Ctrl+C"),
            Action::Paste => ("Вставить", "Ctrl+V"),
        }
    }
}

/// Строка меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TabAction {
    Close,
    Others,
    Right,
    All,
    /// Перенести в соседнюю панель редактора.
    Carry,
}

impl TabAction {
    const ALL: [TabAction; 5] = [
        Self::Close,
        Self::Others,
        Self::Right,
        Self::All,
        Self::Carry,
    ];

    /// Подпись и сочетание; `right` - вкладка в правой панели.
    fn label(self, right: bool) -> (&'static str, &'static str) {
        match self {
            Self::Close => ("Закрыть", "Ctrl+W"),
            Self::Others => ("Закрыть другие", ""),
            Self::Right => ("Закрыть вкладки справа", ""),
            Self::All => ("Закрыть все", "Ctrl+Shift+W"),
            Self::Carry if right => ("Перенести в соседнюю панель", "Alt+Shift+←"),
            Self::Carry => ("Перенести в соседнюю панель", "Alt+Shift+→"),
        }
    }

    /// Закрывает ли действие над вкладкой `index` вкладку `other`.
    pub(super) fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::Close => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All => true,
            Self::Carry => false,
        }
    }
}

/// Строка меню дерева файлов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TreeAction {
    /// Открыть файл в соседней панели редактора.
    Aside,
    Create,
    Rename,
    Delete,
}

impl TreeAction {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Aside => ("Открыть в соседней панели", "Shift+Enter"),
            Self::Create => ("Новый файл", "Insert"),
            Self::Rename => ("Переименовать", "F2"),
            Self::Delete => ("Удалить", "Delete"),
        }
    }
}

/// Что за список и к чему ведут его строки (по номеру среди всех строк).
pub(super) enum Kind {
    /// Меню по правой кнопке.
    Actions(Vec<Action>),
    /// Места в файлах: ответ сервера на вопрос `method` об имени `name`; `id` - номер списка,
    /// по нему находят его строки кода, прочитанные в фоне.
    Places {
        places: Vec<(PathBuf, Cursor)>,
        method: Places,
        name: String,
        id: u64,
    },
    /// Недавние проекты; строка за ними - выбор папки.
    Projects(Vec<PathBuf>),
    /// Меню вкладки с этим номером по правой кнопке.
    Tab(usize),
    /// Меню строки дерева файлов по правой кнопке.
    Tree(Vec<TreeAction>),
    /// Варианты дополнения.
    Completion(Completing),
}
/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(super) const FEW: usize = crate::paint::POPUP_ROWS;

/// Номера символов `text`, совпавших с набранным `filter` (общий нечёткий поиск);
/// `None` - не подходит.
pub(super) fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    let found = crate::fuzzy::find(filter, text)?;

    Some(
        found
            .marks
            .into_iter()
            .flat_map(|(from, to)| from..to)
            .collect(),
    )
}

/// Обращение через сам объект или класс: текст строки перед именем кончается на `$this->`,
/// `self::`, `static::` (PHP), `self.`, `Self::` (Rust), `this.` (JavaScript, TypeScript, Java).
pub(super) fn through_self(before: &str) -> bool {
    const OWN: [&str; 7] = [
        "$this->", "$this?->", "self::", "static::", "self.", "Self::", "this.",
    ];
    let before = before.trim_end();
    // `$self.` и `myself.` - не обращение к себе: перед словом не должно быть буквы.
    OWN.iter().any(|own| {
        before.strip_suffix(own).is_some_and(|rest| {
            own.starts_with('$')
                || !rest.ends_with(|sign: char| sign.is_alphanumeric() || "_$".contains(sign))
        })
    })
}

/// Строка всплывающего списка.
#[derive(Clone, Default)]
pub(super) struct Item {
    pub(super) text: String,
    /// Путь места, пояснение варианта, подпись под пунктом.
    pub(super) sub: String,
    /// Клавиша пункта меню.
    pub(super) key: String,
    pub(super) sign: Option<paint::Sign>,
    /// `text` - строка кода места: участки подсветки и найденное имя (символы).
    pub(super) code: Option<(Vec<crate::syntax::Span>, (usize, usize))>,
    /// Место - обращение через сам объект или класс (`through_self`).
    pub(super) own: bool,
}

impl Item {
    /// Пункт меню с клавишей `key`.
    pub(super) fn plain(text: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            key: key.into(),
            ..Self::default()
        }
    }
}

/// Строка кода места, прочитанная в фоне: номер строки списка, текст без отступа, участки
/// подсветки, найденное имя и обращение ли это через сам объект.
pub struct PlaceLine {
    pub(super) row: usize,
    pub(super) text: String,
    pub(super) colors: Vec<crate::syntax::Span>,
    pub(super) found: (usize, usize),
    pub(super) own: bool,
}

/// Всплывающий список у точки редактора.
pub(super) struct Menu {
    pub(super) at: (f64, f64),
    pub(super) picked: usize,
    /// Что за список.
    pub(super) kind: Kind,
    /// Прокрутка длинного списка.
    pub(super) scroll: crate::scroll::List,
    /// Набранное для быстрого поиска по строкам, все строки, номера видимых строк среди всех и
    /// совпавшие буквы текста и второй части каждой видимой строки.
    pub(super) filter: String,
    pub(super) all: Vec<Item>,
    pub(super) origin: Vec<usize>,
    pub(super) marks: Vec<(Vec<usize>, Vec<usize>)>,
    /// `at` - от угла окна, и список рисуется поверх всего окна (меню над панелью и
    /// вкладками), а не от угла редактора.
    pub(super) window: bool,
    /// Пункты с подписью под текстом.
    pub(super) tall: bool,
    /// Обращения через сам объект или класс скрыты (список использований).
    pub(super) hide_own: bool,
}

impl Menu {
    /// Список вида `kind` со строками `rows` у точки `at`.
    pub(super) fn new(at: (f64, f64), rows: Vec<Item>, kind: Kind) -> Self {
        Self {
            at,
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![(Vec::new(), Vec::new()); rows.len()],
            all: rows,
            kind,
            scroll: crate::scroll::List::default(),
            filter: String::new(),
            window: false,
            tall: false,
            hide_own: false,
        }
    }

    /// Тот же список, но у точки `at` от угла окна, поверх панели и вкладок.
    fn over_window(self) -> Self {
        Self {
            window: true,
            ..self
        }
    }

    /// Число видимых строк.
    pub(super) fn count(&self) -> usize {
        self.origin.len()
    }

    pub(super) fn completing(&self) -> bool {
        matches!(self.kind, Kind::Completion(_))
    }

    /// Список использований: у него есть переключатель скрытия обращений через сам объект.
    fn usages(&self) -> bool {
        matches!(
            self.kind,
            Kind::Places {
                method: Places::References,
                ..
            }
        )
    }

    /// Набранное или переключатель изменились: остаются подходящие строки (общий нечёткий
    /// поиск по тексту, а без совпадения - по второй части), их порядок прежний; совпавшие
    /// буквы запоминаются.
    pub(super) fn refilter(&mut self) {
        (self.origin, self.marks) = (Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if self.hide_own && row.own {
                continue;
            }
            let marks = match row.code.is_some() {
                // В строке кода имя одно и то же у всех мест: набранное ищется в пути.
                true => letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks)),
                false => (letters(&row.text, &self.filter).map(|marks| (marks, Vec::new())))
                    .or_else(|| letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks))),
            };
            if let Some(marks) = marks {
                self.origin.push(index);
                self.marks.push(marks);
            }
        }
        self.picked = 0;
        self.scroll.reset();
    }

    /// Номер строки `row` видимого списка среди всех строк; `None` - такой строки нет.
    fn original(&self, row: usize) -> Option<usize> {
        self.origin.get(row).copied()
    }

    /// Строки кода мест пришли: встают в свои строки, скрытые обращения через сам объект
    /// уходят из списка.
    pub(super) fn place_lines(&mut self, lines: Vec<PlaceLine>) {
        for line in lines {
            if let Some(item) = self.all.get_mut(line.row) {
                item.text = line.text;
                item.code = Some((line.colors, line.found));
                item.own = line.own;
            }
        }
        let picked = self.original(self.picked);
        self.refilter();
        if let Some(row) =
            picked.and_then(|picked| self.origin.iter().position(|&row| row == picked))
        {
            self.picked = row;
        }
    }

    /// Вид списка для отрисовки и попадания указателя: отдаётся в `use`.
    pub(super) fn view<R>(&self, using: impl FnOnce(&paint::PopupView) -> R) -> R {
        let rows: Vec<paint::PopRow> = (self.origin.iter().zip(&self.marks))
            .map(|(&index, marks)| {
                let item = &self.all[index];
                paint::PopRow {
                    text: &item.text,
                    sub: &item.sub,
                    key: &item.key,
                    marks: (&marks.0, &marks.1),
                    sign: item.sign.unwrap_or(paint::Sign::None),
                    code: (item.code.as_ref()).map(|(colors, found)| (colors.as_slice(), *found)),
                }
            })
            .collect();
        let (title, counter, summary);
        let look = match &self.kind {
            Kind::Places { method, name, .. } => {
                title = format!(
                    "{} · {}",
                    match method {
                        Places::Definition => "Определения",
                        Places::Implementation => "Реализации",
                        Places::References => "Использования",
                    },
                    self.all.len()
                );
                counter = match self.count() == self.all.len() {
                    true => self.all.len().to_string(),
                    false => format!("{} из {}", self.count(), self.all.len()),
                };
                paint::Look::Places {
                    title: &title,
                    name,
                    typed: &self.filter,
                    counter: &counter,
                    filter: self.usages().then_some(self.hide_own),
                    wide: self.all.iter().any(|item| item.code.is_some()),
                }
            }
            Kind::Completion(completing) => {
                summary = completing.summary();
                paint::Look::Completion { summary: &summary }
            }
            _ => paint::Look::Menu { tall: self.tall },
        };
        let view = paint::PopupView {
            at: self.at,
            scrolled: self.scroll.top(),
            rows: &rows,
            picked: self.picked,
            look,
        };

        using(&view)
    }
}

impl App {
    /// Правая кнопка в редакторе: меню у указателя. Без выделения курсор встаёт под указатель,
    /// чтобы действия меню относились к этому месту.
    pub(super) fn open_menu(&mut self) {
        // Под вопросом о файле меню с правкой текста не открывается.
        if self.question().is_some() {
            return;
        }
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.tabs.get(self.active).filter(text) else {
            return;
        };
        if let (None, Some(cursor)) = (editor.selection(), self.pointed(self.mouse.at.y)) {
            self.apply_silently(
                Command::Place {
                    cursor,
                    select: false,
                },
                Follow::Stay,
            );
        }
        self.focus(false);
        // Без выделения вырезать и копировать нечего, в неправимой вкладке нечего вырезать
        // и некуда вставить: этих строк в меню нет.
        let selected = self
            .tabs
            .get(self.active)
            .is_some_and(|editor| editor.selection().is_some());
        let editable = self.editable();
        let actions: Vec<Action> = (Action::ALL.into_iter())
            .filter(|action| selected || ![Action::Cut, Action::Copy].contains(action))
            .filter(|action| editable || ![Action::Cut, Action::Paste].contains(action))
            .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, hint) = action.label();
                Item::plain(label, hint)
            })
            .collect();
        let at = (self.mouse.at.x, self.mouse.at.y);
        self.menu = Some(Menu::new(at, rows, Kind::Actions(actions)));
        self.redraw();
    }

    /// Щелчок по кнопке проекта в заголовке: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(super) fn project_menu(&mut self) {
        let root = self.tree.root();
        let recent = self
            .session
            .recent
            .iter()
            .filter(|(path, _)| path != root)
            .take(FEW);
        let (mut rows, projects): (Vec<_>, Vec<_>) = recent
            .map(|(path, label)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let item = Item {
                    text: name.unwrap_or_else(|| label.clone()),
                    sub: label.clone(),
                    sign: Some(paint::Sign::Icon(crate::paint::FOLDER)),
                    ..Item::default()
                };

                (item, path.clone())
            })
            .unzip();
        rows.push(Item {
            sub: "в новом окне".into(),
            sign: Some(paint::Sign::Icon(crate::paint::FOLDER_OPEN)),
            ..Item::plain("Открыть папку…", "Ctrl+O")
        });
        // Список встаёт под заголовком, у точки нажатия.
        let Some(surface) = &self.surface else {
            return;
        };
        let top = layout(surface.window(), self.split).title.height;
        let at = (self.mouse.window.x, top as f64);
        let mut menu = Menu::new(at, rows, Kind::Projects(projects)).over_window();
        menu.tall = true;
        self.menu = Some(menu);
        self.redraw();
    }

    /// Правая кнопка на вкладке: меню закрытия у указателя.
    pub(super) fn tab_menu(&mut self) {
        let Some(index) = self.tab_under() else {
            return;
        };
        self.focus(false);
        let right = self.panes.right(index);
        let rows = (TabAction::ALL.iter())
            .map(|action| {
                let (label, hint) = action.label(right);
                Item::plain(label, hint)
            })
            .collect();
        let at = (self.mouse.window.x, self.mouse.window.y);
        self.menu = Some(Menu::new(at, rows, Kind::Tab(index)).over_window());
        self.redraw();
    }

    /// Правая кнопка на строке дерева файлов: строка выбирается, меню у указателя.
    pub(super) fn tree_menu(&mut self) {
        let paint::Hover::Row(row) = self.mouse.hot else {
            return;
        };
        let Some(node) = self.tree.nodes().get(row).filter(|_| !self.find.listing) else {
            return;
        };
        let file = !node.dir;
        self.tree.select(row);
        self.focus(true);
        let actions: Vec<TreeAction> = [
            TreeAction::Aside,
            TreeAction::Create,
            TreeAction::Rename,
            TreeAction::Delete,
        ]
        .into_iter()
        .filter(|action| file || *action != TreeAction::Aside)
        .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, hint) = action.label();
                Item::plain(label, hint)
            })
            .collect();
        let at = (self.mouse.window.x, self.mouse.window.y);
        self.menu = Some(Menu::new(at, rows, Kind::Tree(actions)).over_window());
        self.redraw();
    }

    /// Щелчок по имени проекта над деревом.
    fn on_project_name(&self) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let window = surface.window();
        let panel = layout(window, self.split).panel;
        let line = paint::row_height(scale(window, self.split)) as f64;
        let (x, y) = (self.mouse.window.x, self.mouse.window.y - panel.top as f64);

        x >= panel.left as f64 && x < (panel.left + panel.width) as f64 && (0.0..line).contains(&y)
    }

    /// Место открытого списка под указателем.
    pub(super) fn menu_spot(&mut self) -> Option<paint::PopupSpot> {
        let (menu, surface) = (self.menu.as_ref()?, self.surface.as_ref()?);
        let window = surface.window();
        let scale = scale(window, self.split);
        let (area, point) = match menu.window {
            true => {
                let size = window.inner_size();
                let area = paint::Area {
                    left: 0,
                    top: 0,
                    width: size.width as usize,
                    height: size.height as usize,
                };

                (area, (self.mouse.window.x, self.mouse.window.y))
            }
            false => (pane(window, self.split), (self.mouse.at.x, self.mouse.at.y)),
        };
        let painter = &mut self.painter;

        menu.view(|view| painter.popup_at(point, scale, view, area))
    }

    /// Строка открытого списка под указателем.
    pub(super) fn menu_row(&mut self) -> Option<usize> {
        match self.menu_spot()? {
            paint::PopupSpot::Row(row) => Some(row),
            _ => None,
        }
    }

    /// Указатель над открытым списком.
    pub(super) fn over_menu(&mut self) -> bool {
        self.menu_spot().is_some()
    }

    /// Указатель двинулся над открытым списком: строка под ним становится выбранной.
    pub(super) fn menu_hover(&mut self) {
        let row = self.menu_row();
        if let (Some(row), Some(menu)) = (row, &mut self.menu)
            && std::mem::replace(&mut menu.picked, row) != row
        {
            self.redraw();
        }
    }

    /// Несколько мест - ответ на вопрос `method` об имени `name`: список у точки `at`, без
    /// неё - под курсором; выбранное открывается. Строки кода мест читаются в фоне и
    /// дорисовываются по приходу.
    pub(super) fn choose_place(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        (method, name): (Places, String),
        at: Spot,
    ) {
        let Some(cursor) = self.tabs.get(self.active).map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let root = self.tree.root().to_owned();
        let rows = (places.iter())
            .map(|(file, place)| {
                let shown = file.strip_prefix(&root).unwrap_or(file);
                let name = shown
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let dir = shown
                    .parent()
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_default();
                let sub = match dir.is_empty() {
                    true => format!(":{}", place.line + 1),
                    false => format!("{dir}:{}", place.line + 1),
                };
                let sign =
                    paint::Sign::Icon(crate::paint::file_icon(&name.clone().unwrap_or_default()));

                Item {
                    text: name.unwrap_or_default(),
                    sub,
                    sign: Some(sign),
                    ..Item::default()
                }
            })
            .collect();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (x, y) = at.unwrap_or((x, y));
        self.read_places(id, &places, &name);
        let kind = Kind::Places {
            places,
            method,
            name,
            id,
        };
        self.menu = Some(Menu::new((x.max(0.0), y.max(0.0)), rows, kind));
        self.redraw();
    }

    /// Читает в фоне строки кода мест `places` списка `id` (открытые во вкладках - из их
    /// текста): они приходят событием `PlaceLines`.
    fn read_places(&mut self, id: u64, places: &[(PathBuf, Cursor)], name: &str) {
        let known: Vec<Option<String>> = (places.iter())
            .map(|(file, place)| {
                let editor = &self.tabs[self.tab_of(file)?];
                let buffer = editor.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect();
        let (places, name) = (places.to_vec(), name.chars().count());
        let enabled = self.settings.languages;
        self.proxy.clone().spawn(move || {
            let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();
            let lines = (places.iter().zip(known).enumerate())
                .filter_map(|(row, ((file, place), known))| {
                    let line = match known {
                        Some(line) => line,
                        None => {
                            let text = files
                                .entry(file.clone())
                                .or_insert_with(|| std::fs::read_to_string(file).ok());
                            text.as_deref()?.lines().nth(place.line)?.to_owned()
                        }
                    };

                    Some(place_line(row, file, &line, place.column, (name, &enabled)))
                })
                .collect();

            super::Event::PlaceLines(id, lines)
        });
    }

    /// Строки кода мест списка `id` прочитаны: встают в список, если он ещё открыт.
    pub(super) fn place_lines(&mut self, id: u64, lines: Vec<PlaceLine>) {
        if let Some(menu) = &mut self.menu
            && matches!(menu.kind, Kind::Places { id: open, .. } if open == id)
        {
            menu.place_lines(lines);
            self.redraw();
        }
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(super) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
        let (surface, editor) = (self.surface.as_ref()?, self.tabs.get(self.active)?);
        let scale = scale(surface.window(), self.split);
        let column = cursor.column as f64 - editor.left();
        let cell = f64::from(self.painter.cell_width(scale));
        let x = f64::from(self.painter.gutter(editor, scale)) + column * cell;
        let y = (editor.row_of(cursor.line) as f64 - editor.top() + 1.0)
            * paint::line_height(scale) as f64;

        Some((x, y))
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(super) fn menu_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        physical: winit::keyboard::PhysicalKey,
    ) {
        let held = self.mouse.modifiers.control_key() || self.mouse.modifiers.alt_key();
        let Some(menu) = &mut self.menu else {
            return;
        };
        // Alt+S в списке использований скрывает и возвращает обращения через сам объект.
        if menu.usages()
            && self.mouse.modifiers.alt_key()
            && super::keys::shortcut(key, physical) == Some('s')
        {
            return self.toggle_own();
        }
        // Набранное, пока список открыт, - быстрый поиск по его строкам.
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) if !menu.filter.is_empty() => {
                menu.filter.pop();
                menu.refilter();
                return self.redraw();
            }
            (Key::Named(NamedKey::Escape), _) => {
                self.menu = None;
                return self.redraw();
            }
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                menu.filter.push_str(text);
                menu.refilter();
                return self.redraw();
            }
            _ => {}
        }
        let count = menu.count();
        let enter = matches!(key, Key::Named(NamedKey::Enter));
        match key {
            // Пустой после фильтра список остальные клавиши не трогают: правят набранное или Esc.
            _ if count == 0 => return self.redraw(),
            Key::Named(NamedKey::ArrowDown) => menu.picked = (menu.picked + 1) % count,
            Key::Named(NamedKey::ArrowUp) => menu.picked = (menu.picked + count - 1) % count,
            Key::Named(NamedKey::PageDown) => menu.picked = (menu.picked + FEW).min(count - 1),
            Key::Named(NamedKey::PageUp) => menu.picked = menu.picked.saturating_sub(FEW),
            _ if enter => {
                let aside = self.mouse.modifiers.shift_key();
                if let Some(menu) = self.menu.take() {
                    self.choose_item(menu, None, aside);
                }
                return;
            }
            _ => {
                self.menu = None;
                return self.redraw();
            }
        }
        // Выбранная строка остаётся видимой.
        menu.scroll.show(menu.picked, FEW);
        self.redraw();
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(super) fn menu_click(&mut self) -> bool {
        if self.surface.is_none() {
            return false;
        }
        let spot = self.menu_spot();
        match spot {
            Some(paint::PopupSpot::Filter) => {
                self.toggle_own();

                return true;
            }
            Some(paint::PopupSpot::Inside) => return true,
            _ => {}
        }
        let row = self.menu_row();
        // Повторное нажатие на имя проекта закрывает его список, а не открывает снова.
        let toggled = row.is_none()
            && matches!(
                self.menu.as_ref().map(|menu| &menu.kind),
                Some(Kind::Projects(_))
            )
            && self.on_project_name();
        let Some(menu) = self.menu.take() else {
            return false;
        };
        self.redraw();
        if row.is_some() {
            self.choose_item(menu, row, false);
        }

        row.is_some() || toggled
    }

    /// Скрывает или возвращает в списке использований обращения через сам объект.
    fn toggle_own(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.hide_own = !menu.hide_own;
            menu.refilter();
            self.redraw();
        }
    }

    /// Выполняет строку `row` списка, а без неё - выбранную клавишами; место из списка мест
    /// с `aside` открывается в соседней панели.
    fn choose_item(&mut self, menu: Menu, row: Option<usize>, aside: bool) {
        let Some(item) = menu.original(row.unwrap_or(menu.picked)) else {
            return;
        };
        self.redraw();
        match menu.kind {
            Kind::Completion(_) => self.insert_completion(menu, row),
            Kind::Projects(projects) => match projects.get(item) {
                Some(root) => self.switch_project(root.clone()),
                None => self.choose(),
            },
            Kind::Places { mut places, .. } if item < places.len() => {
                let (file, place) = places.swap_remove(item);
                match aside {
                    true => self.go_aside(file, Some(place), true),
                    false => self.go_served(file, place),
                }
            }
            Kind::Places { .. } => {}
            Kind::Tab(index) => match TabAction::ALL.get(item) {
                Some(TabAction::Carry) => self.carry(index, None),
                // Вкладки закрываются в панели той, что под меню.
                Some(&action) => {
                    let pane = self.panes.own(index, self.tabs.len());
                    self.close_tabs(|other| pane.contains(&other) && action.closes(index, other));
                }
                None => {}
            },
            Kind::Tree(actions) => match actions.get(item) {
                Some(TreeAction::Aside) => self.open_aside_picked(),
                Some(TreeAction::Create) => self.ask_create(),
                Some(TreeAction::Rename) => self.ask_rename(),
                Some(TreeAction::Delete) => self.trash(),
                None => {}
            },
            Kind::Actions(actions) => match actions.get(item) {
                Some(Action::Blame) => self.toggle_blame(),
                Some(Action::Cut) => self.exchange('x'),
                Some(Action::Copy) => self.exchange('c'),
                Some(Action::Paste) => self.exchange('v'),
                None => {}
            },
        }
    }
}

/// Слой всплывающего списка `menu` над редактором.
pub(super) fn paint_menu(
    painter: &mut paint::Painter,
    pane: &mut paint::Canvas,
    scale: f32,
    menu: &Menu,
) {
    menu.view(|view| painter.popup(pane, scale, *view));
}

/// Строка кода места в строке `row` списка: `line` файла `file`, имя длиной `name` символов
/// в позиции `units` (UTF-16, как считает сервер); подсветка - если модуль языка включён.
fn place_line(
    row: usize,
    file: &std::path::Path,
    line: &str,
    units: usize,
    (name, enabled): (usize, &[bool]),
) -> PlaceLine {
    let column = crate::lsp::column(line, units);
    let indent = line.chars().take_while(|sign| sign.is_whitespace()).count();
    let text: String = line.chars().skip(indent).take(MAX_CODE).collect::<String>();
    let text = text.trim_end().to_owned();
    let start = column.saturating_sub(indent);
    let before: String = line.chars().take(column).collect();

    PlaceLine {
        row,
        colors: super::grep::colors_of(file, &text, enabled),
        found: (start, start + name),
        own: through_self(&before),
        text,
    }
}

/// Сколько символов строки кода места остаётся в списке.
const MAX_CODE: usize = 300;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_menu_closes_the_right_tabs() {
        let closed = |action: TabAction| -> Vec<usize> {
            (0..4).filter(|&other| action.closes(1, other)).collect()
        };
        assert_eq!(closed(TabAction::Close), [1]);
        assert_eq!(closed(TabAction::Others), [0, 2, 3]);
        assert_eq!(closed(TabAction::Right), [2, 3]);
        assert_eq!(closed(TabAction::All), [0, 1, 2, 3]);
    }

    #[test]
    fn typed_letters_filter_rows_and_mark_matches() {
        assert_eq!(letters("Broadcasting.php:12", "bcp"), Some(vec![0, 5, 13]));
        assert_eq!(letters("abc", "ABC"), Some(vec![0, 1, 2]));
        assert_eq!(letters("abc", "abd"), None);
        let row = |text: &str, sub: &str| Item {
            text: text.into(),
            sub: sub.into(),
            ..Item::default()
        };
        let rows = vec![row("Foo.php", "a:1"), row("Bar.php", "b:2")];
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Projects(Vec::new()));
        menu.filter = "bar".into();
        menu.refilter();
        assert_eq!(menu.origin, [1]);
        assert_eq!(menu.marks[0], (vec![0, 1, 2], Vec::new()));
        assert_eq!(menu.original(1), None);
        // Без совпадения в тексте набранное ищется во второй части.
        menu.filter = "b2".into();
        menu.refilter();
        assert_eq!(menu.marks[0], (Vec::new(), vec![0, 2]));
    }

    #[test]
    fn usages_through_the_object_itself_are_told_apart() {
        assert!(through_self("        $this->"));
        assert!(through_self("return self::"));
        assert!(through_self("static::"));
        assert!(through_self("$this?->"));
        assert!(through_self("let x = self."));
        assert!(through_self("Self::"));
        assert!(through_self("this."));
        assert!(!through_self("$this->tokens->"));
        assert!(!through_self("$repo->"));
        assert!(!through_self("Repo::"));
        assert!(!through_self("myself."));
        assert!(!through_self("$self."));
        let place = place_line(
            3,
            std::path::Path::new("a.txt"),
            "    $this->revokeAll();",
            11,
            (9, &[]),
        );
        assert_eq!(
            (place.row, place.text.as_str(), place.found, place.own),
            (3, "$this->revokeAll();", (7, 16), true)
        );
        // Фильтр прячет такие места, набранное фильтрует поверх.
        let row = |sub: &str, own| Item {
            sub: sub.into(),
            code: Some((Vec::new(), (0, 1))),
            own,
            ..Item::default()
        };
        let rows = vec![
            row("a/One.php:1", true),
            row("b/Two.php:2", false),
            row("c/Two.php:3", false),
        ];
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Projects(Vec::new()));
        menu.hide_own = true;
        menu.refilter();
        assert_eq!(menu.origin, [1, 2]);
        menu.filter = "c".into();
        menu.refilter();
        assert_eq!(menu.origin, [2]);
    }
}
