//! Дерево файлов проекта: строки раскрытых каталогов, раскрытие, выбранная строка, прокрутка;
//! с диска не читает.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// Каталоги чужих библиотек внутри проекта.
const LIBRARIES: [&str; 2] = ["vendor", "node_modules"];

/// Чужой ли файл `path` проекту с корнем `root`: вне каталога проекта или в чужой библиотеке.
pub fn is_outside_project(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).map_or(true, |inner| {
        inner
            .components()
            .any(|part| LIBRARIES.iter().any(|name| part.as_os_str() == *name))
    })
}

/// Запись каталога, прочитанная с диска.
#[derive(Debug)]
pub struct DiskEntry {
    pub name: OsString,
    pub dir: bool,
}

/// Видимая строка дерева файлов.
#[derive(Debug, Clone)]
pub struct Node {
    pub path: PathBuf,
    /// Число каталогов между строкой и корнем.
    pub depth: usize,
    pub dir: bool,
    /// Каталог раскрыт: его содержимое стоит ниже или читается с диска.
    pub open: bool,
}

impl Node {
    pub fn name(&self) -> Cow<'_, str> {
        self.path
            .file_name()
            .map_or(Cow::Borrowed(""), |name| name.to_string_lossy())
    }
}

/// Дерево файлов проекта: только строки раскрытых каталогов. С диска ядро не читает:
/// содержимое каталога приносит `list`.
#[derive(Debug)]
pub struct Tree {
    root: PathBuf,
    nodes: Vec<Node>,
    /// Строка, выбранная клавиатурой или щелчком; хранится путём, чтобы пережить вставку строк.
    selected: Option<PathBuf>,
    /// Номер строки `selected`, пересчитанный при каждой смене строк или выбора.
    row: Option<usize>,
    /// Выделенные строки (путями): выбранная и добавленные Ctrl и Shift.
    marked: HashSet<PathBuf>,
    /// Начало диапазона Shift: строка последнего выбора без Shift.
    anchor: Option<PathBuf>,
    /// Раскрытые каталоги внутри свёрнутых: раскрываются снова, когда их строка появится.
    open_inside_collapsed: HashSet<PathBuf>,
}

impl Tree {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            nodes: Vec::new(),
            selected: None,
            row: None,
            marked: HashSet::new(),
            anchor: None,
            open_inside_collapsed: HashSet::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Путь `old` переехал в `new`: раскрытые внутри свёрнутых переезжают за ним.
    pub fn follow_move(&mut self, old: &Path, new: &Path) {
        self.open_inside_collapsed = std::mem::take(&mut self.open_inside_collapsed)
            .into_iter()
            .map(|path| match path.strip_prefix(old) {
                Ok(rest) => new.join(rest),
                Err(_) => path,
            })
            .collect();
    }

    /// Номер выбранной строки.
    pub fn selected(&self) -> Option<usize> {
        self.row
    }

    fn find_selected(&mut self) {
        let selected = self.selected.as_deref();
        self.row = selected.and_then(|path| self.nodes.iter().position(|node| node.path == path));
    }

    /// Выбирает строку `index` одну, без прочих выделенных; номер за концом дерева - последнюю.
    pub fn select(&mut self, index: usize) {
        let last = self.nodes.len().saturating_sub(1);
        match self.nodes.get(index.min(last)) {
            Some(node) => self.choose(node.path.clone()),
            None => {
                (self.selected, self.anchor) = (None, None);
                self.marked.clear();
                self.find_selected();
            }
        }
    }

    /// Выбирает строку с путём `path` одну; её может ещё не быть в дереве: выбор встанет на неё,
    /// когда её каталог будет прочитан.
    pub fn choose(&mut self, path: PathBuf) {
        self.marked = HashSet::from([path.clone()]);
        self.anchor = Some(path.clone());
        self.selected = Some(path);
        self.find_selected();
    }

    /// Выбирает строки с путями `paths` (их может ещё не быть в дереве); выбрана - последняя.
    pub fn choose_all(&mut self, paths: Vec<PathBuf>) {
        let Some(last) = paths.last().cloned() else {
            return;
        };
        self.anchor = paths.first().cloned();
        self.marked = paths.into_iter().collect();
        self.selected = Some(last);
        self.find_selected();
    }

    /// Ctrl+щелчок: строка `index` добавляется к выделенным или убирается из них и становится
    /// выбранной и началом диапазона.
    pub fn toggle_mark(&mut self, index: usize) {
        let Some(path) = self.nodes.get(index).map(|node| node.path.clone()) else {
            return;
        };
        if !self.marked.remove(&path) {
            self.marked.insert(path.clone());
        }
        self.anchor = Some(path.clone());
        self.selected = Some(path);
        self.find_selected();
    }

    /// Shift+щелчок и Shift+стрелка: выделены строки от начала диапазона до `index`, выбрана
    /// `index`.
    pub fn extend(&mut self, index: usize) {
        let Some(path) = self.nodes.get(index).map(|node| node.path.clone()) else {
            return;
        };
        let anchor = self.anchor.as_deref();
        let from = anchor.and_then(|anchor| self.nodes.iter().position(|node| node.path == anchor));
        let from = from.or(self.row).unwrap_or(index);
        let span = from.min(index)..=from.max(index);
        self.marked = self.nodes[span]
            .iter()
            .map(|node| node.path.clone())
            .collect();
        if self.anchor.is_none() {
            self.anchor = Some(self.nodes[from].path.clone());
        }
        self.selected = Some(path);
        self.find_selected();
    }

    /// Ctrl+A: выделены все видимые строки.
    pub fn mark_all(&mut self) {
        self.marked = self.nodes.iter().map(|node| node.path.clone()).collect();
        if self.row.is_none() {
            self.selected = self.nodes.first().map(|node| node.path.clone());
            self.find_selected();
        }
    }

    /// Строка `index` выделена.
    pub fn is_marked(&self, index: usize) -> bool {
        (self.nodes.get(index)).is_some_and(|node| self.marked.contains(&node.path))
    }

    /// Выделенные строки по порядку дерева.
    pub fn selected_nodes(&self) -> Vec<&Node> {
        let marked = self.nodes.iter();

        marked
            .filter(|node| self.marked.contains(&node.path))
            .collect()
    }

    /// Строка каталога, в котором лежит строка `index`.
    pub fn parent(&self, index: usize) -> Option<usize> {
        let depth = self.nodes.get(index)?.depth.checked_sub(1)?;

        self.nodes[..index]
            .iter()
            .rposition(|node| node.depth == depth)
    }

    /// Содержимое каталога `dir` прочитано: его строки встают под ним, каталоги первыми,
    /// по имени без учёта регистра. Каталог, который был раскрыт под ним, остаётся раскрытым
    /// со своими строками, раскрытый внутри свёрнутого раскрывается снова; каталог, свёрнутый
    /// за время чтения, не трогается.
    /// Возвращает каталоги, раскрытые снова, - их надо прочитать с диска; `None` - каталога
    /// в дереве нет.
    pub fn list(&mut self, dir: &Path, mut entries: Vec<DiskEntry>) -> Option<Vec<PathBuf>> {
        let (at, depth) = if dir == self.root {
            (0, 0)
        } else {
            let index = (self.nodes.iter()).position(|node| node.open && node.path == dir)?;

            (index + 1, self.nodes[index].depth + 1)
        };
        entries
            .sort_by_cached_key(|entry| (!entry.dir, entry.name.to_string_lossy().to_lowercase()));
        let end = self.subtree_end(at, depth);
        let old: Vec<Node> = self.nodes.drain(at..end).collect();
        let opened = old
            .iter()
            .enumerate()
            .filter(|(_, node)| node.depth == depth && node.open);
        let opened: HashMap<&Path, usize> = opened.map(|(at, node)| (&*node.path, at)).collect();
        // Раскрытое внутри пропавшего с диска каталога забывается.
        let dirs: HashSet<&OsStr> = (entries.iter())
            .filter(|entry| entry.dir)
            .map(|entry| entry.name.as_os_str())
            .collect();
        self.open_inside_collapsed.retain(|path| {
            let mut rest = path.strip_prefix(dir).map(Path::components);
            let name = rest.as_mut().ok().and_then(Iterator::next);
            name.is_none_or(|name| dirs.contains(name.as_os_str()))
        });
        let mut fresh = Vec::with_capacity(old.len().max(entries.len()));
        let mut unread = Vec::new();
        for entry in entries {
            let path = dir.join(entry.name);
            let kept = opened.get(&*path).copied().filter(|_| entry.dir);
            let under = kept.map_or(&[][..], |at| &old[at + 1..]);
            let reopened = kept.is_none() && entry.dir && self.open_inside_collapsed.remove(&path);
            if reopened {
                unread.push(path.clone());
            }
            fresh.push(Node {
                path,
                depth,
                dir: entry.dir,
                open: kept.is_some() || reopened,
            });
            fresh.extend(under.iter().take_while(|node| node.depth > depth).cloned());
        }
        self.nodes.splice(at..at, fresh);
        self.find_selected();

        Some(unread)
    }

    /// Щелчок по строке `index`: раскрытый каталог сворачивается, помня раскрытые внутри,
    /// свёрнутый раскрывается. Возвращает каталог, содержимое которого надо прочитать с диска.
    pub fn toggle(&mut self, index: usize) -> Option<&Path> {
        let node = self.nodes.get_mut(index).filter(|node| node.dir)?;
        node.open = !node.open;
        if !node.open {
            let end = self.subtree_end(index + 1, self.nodes[index].depth + 1);
            let opened = self.nodes[index + 1..end].iter().filter(|node| node.open);
            self.open_inside_collapsed
                .extend(opened.map(|node| node.path.clone()));
            // Выбранная строка внутри свёрнутого каталога: выбор переходит на сам каталог.
            if self
                .selected()
                .is_some_and(|row| (index + 1..end).contains(&row))
            {
                self.select(index);
            }
            self.nodes.drain(index + 1..end);
            self.find_selected();

            return None;
        }

        Some(&self.nodes[index].path)
    }

    /// Конец поддерева, начинающегося со строки `at` на глубине `depth`.
    fn subtree_end(&self, at: usize, depth: usize) -> usize {
        at + self.nodes[at..]
            .iter()
            .take_while(|node| node.depth >= depth)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_files_are_outside_the_project_or_in_libraries() {
        let root = Path::new("/w/vendor/app");
        assert!(!is_outside_project(
            Path::new("/w/vendor/app/src/a.php"),
            root
        ));
        assert!(is_outside_project(
            Path::new("/w/vendor/app/vendor/x/b.php"),
            root
        ));
        assert!(is_outside_project(
            Path::new("/w/vendor/app/web/node_modules/c.js"),
            root
        ));
        assert!(is_outside_project(Path::new("/w/other/d.php"), root));
    }

    fn entries(names: &[&str]) -> Vec<DiskEntry> {
        names
            .iter()
            .map(|name| DiskEntry {
                name: name.trim_end_matches('/').into(),
                dir: name.ends_with('/'),
            })
            .collect()
    }

    /// Строки дерева: отступ по глубине, имя, у каталога - значок раскрытия.
    fn rows(tree: &Tree) -> Vec<String> {
        tree.nodes()
            .iter()
            .map(|node| {
                let mark = match (node.dir, node.open) {
                    (true, true) => "/-",
                    (true, false) => "/+",
                    _ => "",
                };

                format!("{}{}{mark}", " ".repeat(node.depth), node.name())
            })
            .collect()
    }

    fn tree() -> Tree {
        let mut tree = Tree::new("/p".into());
        tree.list(Path::new("/p"), entries(&["b.rs", "src/", "A.md", ".git/"]));

        tree
    }

    #[test]
    fn listing_puts_directories_first_and_ignores_case() {
        assert_eq!(rows(&tree()), [".git/+", "src/+", "A.md", "b.rs"]);
    }

    #[test]
    fn opened_directory_shows_its_listing_and_collapses_with_its_subtree() {
        let mut tree = tree();
        assert_eq!(tree.toggle(1), Some(Path::new("/p/src")));
        assert!(
            tree.list(Path::new("/p/src"), entries(&["main.rs", "app/"]))
                .is_some()
        );
        assert_eq!(tree.toggle(2), Some(Path::new("/p/src/app")));
        assert!(
            tree.list(Path::new("/p/src/app"), entries(&["keys.rs"]))
                .is_some()
        );
        assert_eq!(
            rows(&tree),
            [
                ".git/+",
                "src/-",
                " app/-",
                "  keys.rs",
                " main.rs",
                "A.md",
                "b.rs"
            ]
        );
        assert_eq!(tree.nodes()[3].path, Path::new("/p/src/app/keys.rs"));

        // Повторное чтение каталога заменяет его строки, а не дублирует их.
        assert!(
            tree.list(Path::new("/p/src/app"), entries(&["keys.rs", "guard.rs"]))
                .is_some()
        );
        assert_eq!(tree.nodes().len(), 8);
        // Повторное чтение каталога выше оставляет раскрытые под ним каталоги раскрытыми,
        // а пропавшие с диска убирает вместе со строками под ними.
        assert!(
            tree.list(Path::new("/p"), entries(&["src/", "new.rs", ".git/"]))
                .is_some()
        );
        assert_eq!(
            rows(&tree),
            [
                ".git/+",
                "src/-",
                " app/-",
                "  guard.rs",
                "  keys.rs",
                " main.rs",
                "new.rs"
            ]
        );
        assert!(
            tree.list(Path::new("/p/src"), entries(&["main.rs"]))
                .is_some()
        );
        assert_eq!(rows(&tree), [".git/+", "src/-", " main.rs", "new.rs"]);
        // Раскрытый каталог стал файлом: строк под ним нет.
        tree.list(Path::new("/p"), entries(&["src", "new.rs"]));
        assert_eq!(rows(&tree), ["new.rs", "src"]);
        // Выбор по пути встаёт на строку, когда она появляется.
        tree.choose("/p/b.rs".into());
        assert_eq!(tree.selected(), None);
        tree.list(Path::new("/p"), entries(&["b.rs", "src/", "A.md", ".git/"]));
        assert_eq!(tree.selected(), Some(3));
        assert_eq!(tree.toggle(1), Some(Path::new("/p/src")));
        assert_eq!(tree.toggle(1), None);
        assert_eq!(rows(&tree), [".git/+", "src/+", "A.md", "b.rs"]);
    }

    #[test]
    fn listing_of_a_collapsed_directory_and_a_click_on_a_file_change_nothing() {
        let mut tree = tree();
        tree.toggle(1);
        tree.toggle(1);

        assert!(
            tree.list(Path::new("/p/src"), entries(&["main.rs"]))
                .is_none()
        );
        assert_eq!(tree.toggle(3), None);
        assert_eq!(tree.toggle(99), None);
        assert_eq!(rows(&tree), [".git/+", "src/+", "A.md", "b.rs"]);
    }

    fn marked(tree: &Tree) -> Vec<String> {
        tree.selected_nodes()
            .iter()
            .map(|node| node.name().into())
            .collect()
    }

    #[test]
    fn ctrl_adds_shift_spans_and_plain_choice_drops_the_rest() {
        let mut tree = tree();
        tree.select(0);
        tree.toggle_mark(2);
        assert_eq!(marked(&tree), [".git", "A.md"]);
        assert_eq!(tree.selected(), Some(2));
        // Ctrl по выделенной убирает её.
        tree.toggle_mark(0);
        assert_eq!(marked(&tree), ["A.md"]);
        // Shift - от последней строки Ctrl до указанной, в любую сторону.
        tree.toggle_mark(2);
        tree.toggle_mark(2);
        tree.extend(0);
        assert_eq!(marked(&tree), [".git", "src", "A.md"]);
        tree.extend(3);
        assert_eq!(marked(&tree), ["A.md", "b.rs"]);
        assert!(tree.is_marked(3) && !tree.is_marked(1));
        tree.mark_all();
        assert_eq!(marked(&tree).len(), 4);
        assert_eq!(tree.selected(), Some(3));
        tree.select(1);
        assert_eq!(marked(&tree), ["src"]);
        // Shift без начала диапазона - от выбранной строки.
        let mut fresh = self::tree();
        fresh.extend(2);
        assert_eq!(marked(&fresh), ["A.md"]);
        fresh.extend(1);
        assert_eq!(marked(&fresh), ["src", "A.md"]);
        // Выделенные внутри свёрнутого каталога не видны и в выделенные не входят.
        tree.toggle(1);
        tree.list(Path::new("/p/src"), entries(&["main.rs"]));
        tree.select(2);
        tree.extend(3);
        tree.toggle(1);
        assert_eq!(marked(&tree), ["A.md"]);
    }
}
