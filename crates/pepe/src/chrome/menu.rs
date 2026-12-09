//! Всплывающие списки в редакторе: меню по правой кнопке и выбор из нескольких мест.

use std::{ffi::OsStr, path::PathBuf};

use pepe_core::{Command, Cursor};
use winit::keyboard::{Key, NamedKey};

use crate::paint;
use crate::text::{Phrase, Text, t};
use crate::{
    app::App,
    editor::{commands::Follow, layout::layout, layout::scale},
    lang::completion::Completing,
    lsp::language_servers::{Places, Spot},
};

/// Действие меню по правой кнопке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Blame,
    Cut,
    Copy,
    Paste,
    /// Докблоки файла исходным текстом.
    DocsRaw,
    /// Докблоки файла оформленными.
    DocsRendered,
}

impl Action {
    const ALL: [Action; 6] = [
        Action::Blame,
        Action::Cut,
        Action::Copy,
        Action::Paste,
        Action::DocsRaw,
        Action::DocsRendered,
    ];

    /// Подпись строки и сочетание клавиш того же действия.
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Action::Blame => ("Git Blame", "Ctrl+Alt+A"),
            Action::Cut => (t(Text::Cut), "Ctrl+X"),
            Action::Copy => (t(Text::Copy), "Ctrl+C"),
            Action::Paste => (t(Text::Paste), "Ctrl+V"),
            Action::DocsRaw => (t(Text::DocsAsText), ""),
            Action::DocsRendered => (t(Text::DocsRendered), ""),
        }
    }
}

/// Строка меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabAction {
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
            Self::Close => (t(Text::CloseItem), "Ctrl+W"),
            Self::Others => (t(Text::CloseOthers), ""),
            Self::Right => (t(Text::CloseRight), ""),
            Self::All => (t(Text::CloseAll), "Ctrl+Shift+W"),
            Self::Carry if right => (t(Text::MoveToOtherPane), "Alt+Shift+←"),
            Self::Carry => (t(Text::MoveToOtherPane), "Alt+Shift+→"),
        }
    }

    /// Закрывает ли действие над вкладкой `index` вкладку `other`.
    pub(crate) fn closes(self, index: usize, other: usize) -> bool {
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
pub(crate) enum TreeAction {
    /// Открыть файл в соседней панели редактора.
    Aside,
    Create,
    /// Новая папка.
    Folder,
    Rename,
    Cut,
    Copy,
    Paste,
    Delete,
}

impl TreeAction {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Aside => (t(Text::OpenInOtherPane), "Shift+Enter"),
            Self::Create => (t(Text::NewFile), "Insert"),
            Self::Folder => (t(Text::NewFolder), ""),
            Self::Rename => (t(Text::Rename), "Shift+F6"),
            Self::Cut => (t(Text::Cut), "Ctrl+X"),
            Self::Copy => (t(Text::Copy), "Ctrl+C"),
            Self::Paste => (t(Text::Paste), "Ctrl+V"),
            Self::Delete => (t(Text::Delete), "Delete"),
        }
    }
}

/// Что за список и к чему ведут его строки (по номеру среди всех строк).
pub(crate) enum Kind {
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
    /// Меню недавнего проекта стартового экрана по правой кнопке.
    Recent(PathBuf),
    /// Меню вкладки с этим номером по правой кнопке.
    Tab(usize),
    /// Меню строки дерева файлов по правой кнопке.
    Tree(Vec<TreeAction>),
    /// Варианты дополнения.
    Completion(Completing),
}
/// Пункт меню и подсказка: убрать проект из недавних.
const FORGET: &str = t(Text::ForgetRecent);

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(crate) const FEW: usize = crate::paint::POPUP_ROWS;

/// Номера символов `text`, совпавших с набранным `filter` (общий нечёткий поиск);
/// `None` - не подходит.
pub(crate) fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    crate::search::fuzzy::find(filter, text).map(|found| found.letters())
}

/// Виды мест списка использований по тексту строки, переключатели в шапке по порядку (цифра -
/// номер + 1): подпись кнопки и что она скрывает.
pub(crate) const USAGES: [(&str, &str); 7] = [
    ("$this->", t(Text::ViaThis)),
    ("self::", t(Text::ViaSelf)),
    ("static::", t(Text::ViaStatic)),
    ("parent::", t(Text::ViaParent)),
    ("use", t(Text::InUseImports)),
    (t(Text::Reading), t(Text::Reading)),
    (t(Text::WritingShort), t(Text::Writing)),
];

/// Виды места использования битами по порядку `USAGES`: `before` - текст строки перед именем,
/// `after` - после него. Обращение через объект или класс: PHP `$this->`, `self::`,
/// `static::`, `parent::`; Rust `self.`, `Self::`; JavaScript, TypeScript, Java `this.`.
/// Строка `use` - импорт; запись - присваивание, `+=` и подобные, `++`, `--`; остальное - чтение.
pub(crate) fn usage_kinds(before: &str, after: &str) -> u8 {
    const THROUGH: [(&str, u8); 9] = [
        ("$this->", 0),
        ("$this?->", 0),
        ("self.", 0),
        ("this.", 0),
        ("self::", 1),
        ("Self::", 1),
        ("static::", 2),
        ("parent::", 3),
        ("super.", 3),
    ];
    let trimmed = before.trim_end();
    // `$self.` и `myself.` - не обращение к себе: перед словом не должно быть буквы.
    let through = THROUGH.iter().find(|(own, _)| {
        trimmed.strip_suffix(own).is_some_and(|rest| {
            own.starts_with('$')
                || !rest.ends_with(|sign: char| sign.is_alphanumeric() || "_$".contains(sign))
        })
    });
    let mut kinds = through.map_or(0, |(_, bit)| 1 << bit);
    // Текст перед получателем: `++` перед `$this->x` - тоже запись.
    let base = through
        .and_then(|(own, _)| trimmed.strip_suffix(own))
        .unwrap_or(trimmed)
        .trim_end();
    let line = before.trim_start();
    if line.starts_with("use ") || line.starts_with("import ") {
        return kinds | 1 << 4;
    }
    let rest = after.trim_start();
    let assigned = rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>");
    let compound = [
        "+=", "-=", "*=", "/=", ".=", "%=", "??=", "**=", "|=", "&=", "^=", "<<=", ">>=",
    ];
    let write = assigned
        || compound.iter().any(|sign| rest.starts_with(sign))
        || rest.starts_with("++")
        || rest.starts_with("--")
        || base.ends_with("++")
        || base.ends_with("--")
        // `$this->prop[] = ` и `$a['k'] = `: присваивание в элемент.
        || rest.starts_with('[') && rest.split_once(']').is_some_and(|(_, tail)| {
            let tail = tail.trim_start();
            tail.starts_with('=') && !tail.starts_with("==") && !tail.starts_with("=>")
        });
    kinds |= if write { 1 << 6 } else { 1 << 5 };

    kinds
}

/// Строка всплывающего списка.
#[derive(Clone, Default)]
pub(crate) struct Item {
    pub(crate) text: String,
    /// Путь места, пояснение варианта, подпись под пунктом.
    pub(crate) sub: String,
    /// Клавиша пункта меню.
    pub(crate) key: String,
    pub(crate) sign: Option<paint::Sign<'static>>,
    /// `text` - строка кода места: участки подсветки и найденное имя (символы).
    pub(crate) code: Option<(Vec<crate::lang::syntax::Span>, (usize, usize))>,
    /// Виды места использования битами (`usage_kinds`); у строки без кода - ноль.
    pub(crate) kinds: u8,
    /// Недавний проект: у строки крестик "Убрать из недавних".
    pub(crate) forget: bool,
}

impl Item {
    /// Пункт меню с клавишей `key`.
    pub(crate) fn plain(text: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            key: key.into(),
            ..Self::default()
        }
    }
}

/// Строка кода места, прочитанная в фоне: номер строки списка, текст без отступа, участки
/// подсветки, найденное имя и виды места использования.
pub struct PlaceLine {
    pub(crate) row: usize,
    pub(crate) text: String,
    pub(crate) colors: Vec<crate::lang::syntax::Span>,
    pub(crate) found: (usize, usize),
    pub(crate) kinds: u8,
}

/// Всплывающий список у точки редактора.
pub(crate) struct Menu {
    pub(crate) at: (f64, f64),
    pub(crate) picked: usize,
    /// Что за список.
    pub(crate) kind: Kind,
    /// Прокрутка длинного списка.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Набранное для быстрого поиска по строкам, все строки, номера видимых строк среди всех и
    /// совпавшие буквы текста и второй части каждой видимой строки.
    pub(crate) filter: String,
    pub(crate) all: Vec<Item>,
    pub(crate) origin: Vec<usize>,
    pub(crate) marks: Vec<(Vec<usize>, Vec<usize>)>,
    /// `at` - от угла окна, и список рисуется поверх всего окна (меню над панелью и
    /// вкладками), а не от угла редактора.
    pub(crate) window: bool,
    /// Пункты с подписью под текстом.
    pub(crate) tall: bool,
    /// Скрытые виды мест списка использований битами `USAGES`.
    pub(crate) hidden: u8,
}

impl Menu {
    /// Список вида `kind` со строками `rows` у точки `at`.
    pub(crate) fn new(at: (f64, f64), rows: Vec<Item>, kind: Kind) -> Self {
        Self {
            at,
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![(Vec::new(), Vec::new()); rows.len()],
            all: rows,
            kind,
            scroll: crate::editor::scroll::List::default(),
            filter: String::new(),
            window: false,
            tall: false,
            hidden: 0,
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
    pub(crate) fn count(&self) -> usize {
        self.origin.len()
    }

    pub(crate) fn completing(&self) -> bool {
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
    pub(crate) fn refilter(&mut self) {
        (self.origin, self.marks) = (Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if row.kinds & self.hidden != 0 {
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

    /// Строки `rows` вида `kind` вместо прежних: набранное остаётся, выбор - на том же
    /// месте или на последней строке.
    fn reload(&mut self, rows: Vec<Item>, kind: Kind) {
        let picked = self.picked;
        (self.all, self.kind) = (rows, kind);
        self.refilter();
        self.picked = picked.min(self.count().saturating_sub(1));
        self.scroll.show(self.picked, FEW);
    }

    /// Строки кода мест пришли: встают в свои строки, скрытые обращения через сам объект
    /// уходят из списка.
    pub(crate) fn place_lines(&mut self, lines: Vec<PlaceLine>) {
        for line in lines {
            if let Some(item) = self.all.get_mut(line.row) {
                item.text = line.text;
                item.code = Some((line.colors, line.found));
                item.kinds = line.kinds;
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
    pub(crate) fn view<R>(&self, using: impl FnOnce(&paint::PopupView) -> R) -> R {
        let rows: Vec<paint::PopRow> = (self.origin.iter().zip(&self.marks))
            .map(|(&index, marks)| {
                let item = &self.all[index];
                paint::PopRow {
                    text: &item.text,
                    sub: &item.sub,
                    key: &item.key,
                    marks: (&marks.0, &marks.1),
                    sign: match &self.kind {
                        Kind::Places { places, .. } => {
                            let file = places.get(index).and_then(|(file, _)| file.file_name());
                            paint::Sign::File(file.and_then(OsStr::to_str).unwrap_or_default())
                        }
                        _ => item.sign.unwrap_or(paint::Sign::None),
                    },
                    code: (item.code.as_ref()).map(|(colors, found)| (colors.as_slice(), *found)),
                    forget: item.forget,
                }
            })
            .collect();
        let (title, counter, summary);
        let filters: Vec<(&str, bool)> = match self.usages() {
            true => (USAGES.iter().enumerate())
                .map(|(bit, (label, _))| (*label, self.hidden & 1 << bit != 0))
                .collect(),
            false => Vec::new(),
        };
        let look = match &self.kind {
            Kind::Places { method, name, .. } => {
                title = format!(
                    "{} · {}",
                    match method {
                        Places::Definition => t(Text::Definitions),
                        Places::Implementation => t(Text::Implementations),
                        Places::References => t(Text::Usages),
                    },
                    self.all.len()
                );
                let hidden = (self.all.iter())
                    .filter(|item| item.kinds & self.hidden != 0)
                    .count();
                counter = match (self.count() == self.all.len(), hidden) {
                    (true, _) => self.all.len().to_string(),
                    (false, 0) => Phrase::OfTotal {
                        at: self.count(),
                        total: self.all.len(),
                    }
                    .to_string(),
                    (false, _) => Phrase::OfTotalHidden {
                        at: self.count(),
                        total: self.all.len(),
                        hidden,
                    }
                    .to_string(),
                };
                paint::Look::Places {
                    title: &title,
                    name,
                    typed: &self.filter,
                    counter: &counter,
                    filters: &filters,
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
    pub(crate) fn open_menu(&mut self) {
        // Под вопросом о файле меню с правкой текста не открывается.
        if self.question().is_some() {
            return;
        }
        let text = |editor: &&pepe_core::Editor| editor.buffer().is_supported();
        let Some(editor) = self.shown_tab().filter(text) else {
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
        let docs = self.docs_shown_raw();
        let actions: Vec<Action> = (Action::ALL.into_iter())
            .filter(|action| match action {
                Action::DocsRaw => docs == Some(false),
                Action::DocsRendered => docs == Some(true),
                _ => true,
            })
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
        self.show_menu(Menu::new(at, rows, Kind::Actions(actions)));
    }

    /// Щелчок по кнопке проекта в заголовке: недавние проекты (открываются в этом окне) и выбор
    /// папки (она открывается в новом окне).
    pub(crate) fn project_menu(&mut self) {
        let (rows, projects) = self.project_rows();
        // Список встаёт под заголовком, у точки нажатия.
        let Some(surface) = &self.surface else {
            return;
        };
        let top = layout(surface.window(), self.split).title.height;
        let at = (self.mouse.window.x, top as f64);
        let mut menu = Menu::new(at, rows, Kind::Projects(projects)).over_window();
        menu.tall = true;
        self.show_menu(menu);
    }

    /// Строки меню проекта: недавние проекты, кроме текущего, и выбор папки.
    pub(crate) fn project_rows(&self) -> (Vec<Item>, Vec<PathBuf>) {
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
                    sign: Some(paint::Sign::Icon(paint::Icon::Folder)),
                    forget: true,
                    ..Item::default()
                };

                (item, path.clone())
            })
            .unzip();
        rows.push(Item {
            sub: t(Text::InNewWindow).into(),
            sign: Some(paint::Sign::Icon(paint::Icon::FolderOpen)),
            ..Item::plain(t(Text::OpenFolderDots), "Ctrl+O")
        });

        (rows, projects)
    }

    /// Открытое меню проекта вслед за списком недавних.
    pub(crate) fn reload_project_menu(&mut self) {
        if !(self.menu.as_ref()).is_some_and(|menu| matches!(menu.kind, Kind::Projects(_))) {
            return;
        }
        let (rows, projects) = self.project_rows();
        if let Some(menu) = &mut self.menu {
            menu.reload(rows, Kind::Projects(projects));
        }
    }

    /// Правая кнопка на недавнем проекте стартового экрана: строка выбирается, меню
    /// у указателя.
    pub(crate) fn recent_menu(&mut self) {
        let index = match self.mouse.hot {
            paint::Target::Welcome(
                paint::WelcomeSpot::Recent(index) | paint::WelcomeSpot::Forget(index),
            ) => index,
            _ => return,
        };
        let Some((root, _)) = self.session.recent.get(index) else {
            return;
        };
        let kind = Kind::Recent(root.clone());
        self.session.picked = index + 1;
        let rows = vec![Item::plain(FORGET, "Delete")];
        let at = (self.mouse.window.x, self.mouse.window.y);
        self.show_menu(Menu::new(at, rows, kind).over_window());
    }

    /// Убирает из недавних проект строки `row` видимого меню проекта; у других строк и
    /// других списков ничего не делает.
    pub(crate) fn forget_menu_row(&mut self, row: usize) {
        let Some(menu) = &self.menu else {
            return;
        };
        let root = match &menu.kind {
            Kind::Projects(projects) => menu.original(row).and_then(|item| projects.get(item)),
            _ => None,
        };
        if let Some(root) = root.cloned() {
            self.forget_recent(&root);
        }
    }

    /// Правая кнопка на вкладке: меню закрытия у указателя.
    pub(crate) fn tab_menu(&mut self) {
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
        self.show_menu(Menu::new(at, rows, Kind::Tab(index)).over_window());
    }

    /// Правая кнопка на строке дерева файлов: строка выбирается, меню у указателя.
    pub(crate) fn tree_menu(&mut self) {
        let paint::Target::Row(row) = self.mouse.hot else {
            return;
        };
        let Some(node) = self.tree.nodes().get(row).filter(|_| !self.find.listing) else {
            return;
        };
        let file = !node.dir;
        // Строка среди выделенных оставляет выделение: пункты - о нём.
        if !self.tree.is_marked(row) {
            self.tree.select(row);
        }
        self.focus(true);
        let clip = self.file_ops.clip.is_some();
        let actions: Vec<TreeAction> = [
            TreeAction::Aside,
            TreeAction::Create,
            TreeAction::Folder,
            TreeAction::Rename,
            TreeAction::Cut,
            TreeAction::Copy,
            TreeAction::Paste,
            TreeAction::Delete,
        ]
        .into_iter()
        .filter(|action| file || *action != TreeAction::Aside)
        .filter(|action| clip || *action != TreeAction::Paste)
        .collect();
        let rows = (actions.iter())
            .map(|action| {
                let (label, hint) = action.label();
                Item::plain(label, hint)
            })
            .collect();
        let at = (self.mouse.window.x, self.mouse.window.y);
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Кнопка "+" в шапке панели файлов: меню "Новый файл / Новая папка" под ней.
    pub(crate) fn add_menu(&mut self) {
        let Some(button) = (self.painter.hits())
            .find(paint::Target::Head(paint::HeadSpot::Add))
            .map(|hit| hit.rect)
        else {
            return;
        };
        let actions = vec![TreeAction::Create, TreeAction::Folder];
        let rows = (actions.iter())
            .map(|action| {
                let (label, hint) = action.label();
                Item::plain(label, hint)
            })
            .collect();
        let at = (
            f64::from(button.left),
            f64::from(button.top) + button.height as f64,
        );
        self.show_menu(Menu::new(at, rows, Kind::Tree(actions)).over_window());
    }

    /// Место открытого списка под указателем.
    pub(crate) fn menu_spot(&self) -> Option<paint::PopupSpot> {
        match self.mouse.hot {
            paint::Target::Popup(spot) if self.menu.is_some() => Some(spot),
            _ => None,
        }
    }

    /// Строка открытого списка под указателем.
    pub(crate) fn menu_row(&self) -> Option<usize> {
        match self.menu_spot()? {
            paint::PopupSpot::Row(row) => Some(row),
            paint::PopupSpot::Filter(_) | paint::PopupSpot::Forget(_) => None,
        }
    }

    /// Указатель над открытым списком.
    pub(crate) fn over_menu(&self) -> bool {
        self.menu.is_some() && (self.menu_spot().is_some() || self.mouse.zone == paint::Zone::Float)
    }

    /// Несколько мест - ответ на вопрос `method` об имени `name`: список у точки `at`, без
    /// неё - под курсором; выбранное открывается. Строки кода мест читаются в фоне и
    /// дорисовываются по приходу.
    pub(crate) fn choose_place(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        (method, name): (Places, String),
        at: Spot,
    ) {
        let Some(cursor) = self.shown_tab().map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let root = self.tree.root().to_owned();
        let rows = (places.iter())
            .map(|(file, place)| {
                let (name, dir) = (
                    crate::infra::util::name(file),
                    crate::infra::util::folder(file, &root),
                );
                let sub = match dir.is_empty() {
                    true => format!(":{}", place.line + 1),
                    false => format!("{dir}:{}", place.line + 1),
                };
                Item {
                    text: name,
                    sub,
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
        let mut menu = Menu::new((x.max(0.0), y.max(0.0)), rows, kind);
        menu.hidden = self.usages_hidden;
        self.show_menu(menu);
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
                                .or_insert_with(|| crate::infra::util::read_text(file).ok());
                            text.as_deref()?.lines().nth(place.line)?.to_owned()
                        }
                    };

                    Some(place_line(row, file, &line, place.column, (name, &enabled)))
                })
                .collect();

            crate::app::Event::PlaceLines(id, lines)
        });
    }

    /// Строки кода мест списка `id` прочитаны: встают в список, если он ещё открыт.
    pub(crate) fn place_lines(&mut self, id: u64, lines: Vec<PlaceLine>) {
        if let Some(menu) = &mut self.menu
            && matches!(menu.kind, Kind::Places { id: open, .. } if open == id)
        {
            menu.place_lines(lines);
            self.redraw();
        }
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(crate) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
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
    pub(crate) fn menu_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        (physical, repeat): (winit::keyboard::PhysicalKey, bool),
    ) {
        let held = self.mouse.modifiers.control_key() || self.mouse.modifiers.alt_key();
        let Some(menu) = &mut self.menu else {
            return;
        };
        // Цифра в списке использований переключает вид мест, а не набирается.
        let digit = match physical {
            winit::keyboard::PhysicalKey::Code(code) => {
                DIGITS.iter().position(|&place| place == code)
            }
            _ => None,
        };
        if menu.usages()
            && !held
            && let Some(bit) = digit
        {
            return self.toggle_usage(bit);
        }
        // Delete в меню проекта и в меню недавнего проекта убирает проект из недавних.
        if *key == Key::Named(NamedKey::Delete)
            && matches!(menu.kind, Kind::Projects(_) | Kind::Recent(_))
        {
            let picked = menu.picked;
            match &menu.kind {
                _ if repeat => {}
                Kind::Projects(_) => self.forget_menu_row(picked),
                _ => {
                    if let Some(menu) = self.menu.take() {
                        self.choose_item(menu, None, false);
                    }
                }
            }
            return;
        }
        // Набранное, пока список открыт, - быстрый поиск по его строкам.
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) if !menu.filter.is_empty() => {
                menu.filter.pop();
                menu.refilter();
                return self.redraw();
            }
            (Key::Named(NamedKey::Escape), _) => return self.close_menu(),
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                menu.filter.push_str(text);
                menu.refilter();
                return self.redraw();
            }
            _ => {}
        }
        let count = menu.count();
        let enter = matches!(key, Key::Named(NamedKey::Enter));
        let moved = crate::editor::keys::pick(key, menu.picked, (count, FEW), true, |_| false);
        match key {
            // Пустой после фильтра список остальные клавиши не трогают: правят набранное или Esc.
            _ if count == 0 => return self.redraw(),
            _ if let Some(picked) = moved => menu.picked = picked,
            _ if enter => {
                let aside = self.mouse.modifiers.shift_key();
                if let Some(menu) = self.menu.take() {
                    self.choose_item(menu, None, aside);
                }
                return;
            }
            _ => return self.close_menu(),
        }
        // Выбранная строка остаётся видимой.
        menu.scroll.show(menu.picked, FEW);
        self.redraw();
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(crate) fn menu_click(&mut self) -> bool {
        if self.surface.is_none() {
            return false;
        }
        match self.menu_spot() {
            Some(paint::PopupSpot::Filter(bit)) => {
                self.toggle_usage(bit);

                return true;
            }
            Some(paint::PopupSpot::Forget(row)) => {
                self.forget_menu_row(row);

                return true;
            }
            None if self.over_menu() => return true,
            _ => {}
        }
        let row = self.menu_row();
        if row.is_none() {
            self.close_menu();

            return false;
        }
        if let Some(menu) = self.menu.take() {
            self.choose_item(menu, row, self.mouse.modifiers.shift_key());
        }

        true
    }

    /// Открывает список `menu` вместо открытого.
    fn show_menu(&mut self, menu: Menu) {
        self.drop_menu();
        self.menu = Some(menu);
        self.redraw();
    }

    /// Закрывает открытый список любым путём; место, открывшее его, забывается.
    pub(crate) fn close_menu(&mut self) {
        if self.drop_menu() {
            self.opener
                .take_if(|(_, opened)| *opened == crate::chrome::toggle_buttons::Opened::Menu);
            self.redraw();
        }
    }

    /// Убирает открытый список; у списка дополнения ответ сервера на прежний вопрос его уже
    /// не откроет. `true` - список был.
    fn drop_menu(&mut self) -> bool {
        let Some(menu) = self.menu.take() else {
            return false;
        };
        if menu.completing() {
            self.cancel(|asked| matches!(asked, crate::lsp::language_servers::Asked::Complete(..)));
        }

        true
    }

    /// Скрывает или возвращает в списке использований места вида `bit` (`USAGES`); выбор
    /// помнится до закрытия редактора.
    fn toggle_usage(&mut self, bit: usize) {
        if let Some(menu) = &mut self.menu {
            menu.hidden ^= 1 << bit;
            self.usages_hidden = menu.hidden;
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
            Kind::Recent(root) => self.forget_recent(&root),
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
                Some(TreeAction::Create) => self.ask_create(false),
                Some(TreeAction::Folder) => self.ask_create(true),
                Some(TreeAction::Rename) => self.ask_rename(),
                Some(TreeAction::Cut) => self.clip_files(true),
                Some(TreeAction::Copy) => self.clip_files(false),
                Some(TreeAction::Paste) => self.paste_files(),
                Some(TreeAction::Delete) => self.trash(),
                None => {}
            },
            Kind::Actions(actions) => match actions.get(item) {
                Some(Action::Blame) => self.toggle_blame(),
                Some(Action::Cut) => self.exchange('x'),
                Some(Action::Copy) => self.exchange('c'),
                Some(Action::Paste) => self.exchange('v'),
                Some(Action::DocsRaw) => self.show_docs_raw(true),
                Some(Action::DocsRendered) => self.show_docs_raw(false),
                None => {}
            },
        }
    }
}

/// Слой всплывающего списка `menu` над редактором.
pub(crate) fn paint_menu(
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
    let after: String = line.chars().skip(column + name).collect();

    PlaceLine {
        row,
        colors: crate::lang::syntax::line_colors(file, &text, enabled),
        found: (start, start + name),
        kinds: usage_kinds(&before, &after),
        text,
    }
}

/// Клавиши цифр по месту: переключатели видов мест списка использований.
const DIGITS: [winit::keyboard::KeyCode; 7] = {
    use winit::keyboard::KeyCode::*;
    [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7]
};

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
    fn usages_are_sorted_by_the_text_of_their_line() {
        let kinds = |before: &str, after: &str| usage_kinds(before, after);
        let (this, own, stat, parent, import, read, write) =
            (1, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6);
        assert_eq!(kinds("        $this->", "->revokeAll();"), this | read);
        assert_eq!(kinds("$this?->", " ?? null"), this | read);
        assert_eq!(kinds("return self::", ";"), own | read);
        assert_eq!(kinds("static::", "();"), stat | read);
        assert_eq!(kinds("parent::", "($a);"), parent | read);
        assert_eq!(kinds("let x = Self::", "::new()"), own | read);
        assert_eq!(kinds("this.", " = 1;"), this | write);
        assert_eq!(kinds("use App\\Models\\", ";"), import);
        assert_eq!(kinds("$this->", " = $value;"), this | write);
        assert_eq!(kinds("$this->", " += 2;"), this | write);
        assert_eq!(kinds("$this->", "++;"), this | write);
        assert_eq!(kinds("++$this->", ";"), this | write);
        assert_eq!(kinds("$a->", "[] = 1;"), write);
        assert_eq!(kinds("if ($a->", " === 1)"), read);
        assert_eq!(kinds("['k' => $", ", 'x' => 1]"), read);
        assert_eq!(kinds("$this->tokens->", "();"), read);
        assert_eq!(kinds("myself.", ""), read);
        assert_eq!(kinds("$self.", ""), read);
        let place = place_line(
            3,
            std::path::Path::new("a.txt"),
            "    $this->revokeAll();",
            11,
            (9, &[]),
        );
        assert_eq!(
            (place.row, place.text.as_str(), place.found, place.kinds),
            (3, "$this->revokeAll();", (7, 16), this | read)
        );
        // Скрытые виды уходят из списка, набранное фильтрует поверх.
        let row = |sub: &str, kinds| Item {
            sub: sub.into(),
            code: Some((Vec::new(), (0, 1))),
            kinds,
            ..Item::default()
        };
        let rows = vec![
            row("a/One.php:1", this | read),
            row("b/Two.php:2", write),
            row("c/Two.php:3", read),
        ];
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Projects(Vec::new()));
        menu.hidden = this;
        menu.refilter();
        assert_eq!(menu.origin, [1, 2]);
        menu.hidden = this | write;
        menu.refilter();
        assert_eq!(menu.origin, [2]);
        menu.filter = "b".into();
        menu.refilter();
        assert!(menu.origin.is_empty());
    }
}
