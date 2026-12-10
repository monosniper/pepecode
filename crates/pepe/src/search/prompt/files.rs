//! Быстрое открытие файла и список найденного в панели: обход проекта, ранжирование имён,
//! выбор строки клавишами и нажатием.

use crate::app::SearchEvent;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;
use winit::keyboard::Key;

use super::{Hit, PromptKind, RowTarget};
use crate::text::Phrase;
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
};
use crate::{infra::process::LOCAL, paint, search::fuzzy, vcs::git};

/// Наибольшее число файлов в списке быстрого открытия.
pub(crate) const FILES: usize = 200;
/// Каталоги, в которые не заходит обход проекта без git.
const SKIPPED: [&str; 3] = ["target", "node_modules", "vendor"];
/// Больше стольких файлов обход проекта без git не собирает.
pub(crate) const WALKED: usize = 200_000;

impl App {
    /// Показывает список в панели файлов вместо дерева; список поиска файла - в
    /// окошке посреди редактора.
    pub(crate) fn offer(&mut self, mut hits: Vec<Hit>) {
        let (modal, popup) = (self.find.listing_modal(), self.find.branch_popup());
        // Окошки подсвечивают куски набранного - в имени файла, в имени ветки целиком: они
        // ищутся раз на список, а не в кадре.
        if let Some(prompt) = self.find.prompt.as_ref().filter(|_| modal || popup) {
            let typed = match popup {
                true => prompt.field.text.as_str(),
                false => split_place(&prompt.field.text, self.files.tree().root()).0,
            };
            let query = fuzzy::Query::new(typed);
            for hit in &mut hits {
                let text = if popup { &hit.label } else { hit.parts("").0 };
                hit.letters = query.find(text).map_or(Vec::new(), |found| found.letters());
            }
        }
        (self.find.hits, self.find.hit, self.find.listing) = (hits, 0, !modal && !popup);
        self.find.hits_scroll.reset();
        if !modal && !popup {
            self.show_panel();
        }
    }

    /// Нажатие при открытом окошке поиска файла: строка открывается, нажатие мимо
    /// закрывает окошко. `true` - нажатие досталось окошку.
    pub(crate) fn list_click(&mut self) -> bool {
        if !self.find.listing_modal() {
            return false;
        }
        match self.mouse.hovered_target() {
            paint::Target::Line(row) => self.open_hit(row, self.mouse.modifiers().shift_key()),
            _ if self.mouse.zone() == paint::Zone::Float => {}
            _ => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Читает список файлов проекта в фоновом потоке; он приходит событием `Files`.
    pub(crate) fn index(&mut self) {
        let (root, proxy) = (self.files.tree().root().to_owned(), self.proxy.clone());
        self.begin(BackgroundWork::Searching);
        proxy.spawn(move || {
            let (files, cut) = files(&root);
            let files = (files.into_iter())
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            Event::Search(SearchEvent::Files(root, files, cut))
        });
    }

    /// Список файлов проекта `root` прочитан; список проекта, сменённого за время чтения,
    /// отбрасывается.
    pub(crate) fn files(&mut self, root: &Path, files: Vec<String>, cut: bool) {
        if root != self.files.tree().root() {
            return;
        }
        if cut {
            self.show_notice(Phrase::WalkLimit(WALKED).to_string());
        }
        // Прежний список совпал с прочитанным: показанный список и выбор в нём остаются.
        let changed = *self.find.files != files;
        self.find.files = Arc::new(files);
        if changed && self.find.asking(&[PromptKind::File]) {
            self.filter();
            self.redraw();
        }
    }

    /// Файлы проекта или ветки, подходящие под текст строки ввода, лучшие первыми. Файлы
    /// проекта ранжируются в фоновом потоке и приходят событием `FilesRanked`: на 50 тыс. путей это
    /// десятки миллисекунд (замер в `rank_time_on_a_project`); веток - сотни, они сразу.
    pub(super) fn filter(&mut self) {
        let Some(prompt) = &self.find.prompt else {
            return;
        };
        match prompt.ask {
            PromptKind::Checkout => self.offer_branches(),
            PromptKind::Branch => {
                let names = rank(self.review.branch_names(), &prompt.field.text, false, FILES);
                let hits = (names.into_iter())
                    .map(|name| Hit {
                        label: name.clone(),
                        letters: Vec::new(),
                        aim: RowTarget::Branch {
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
                let text = &prompt.field.text;
                let absolute = text.trim_start().starts_with('/');
                let typed = split_place(text, self.files.tree().root()).0;
                let (typed, proxy) = (typed.to_owned(), self.proxy.clone());
                proxy.spawn(move || {
                    let mut found = match absolute {
                        true => by_tail(&files, &typed),
                        false => Vec::new(),
                    };
                    for file in rank(&files, &typed, true, FILES) {
                        if found.len() < FILES && !found.contains(&file) {
                            found.push(file);
                        }
                    }
                    let found = found.into_iter().cloned().collect();
                    Event::Search(SearchEvent::FilesRanked(id, found))
                });
            }
        }
    }

    /// Файлы проекта по запросу `id`, лучшие первыми. Ответ на устаревший запрос и ответ после
    /// закрытия строки ввода отбрасываются.
    pub(crate) fn ranked(&mut self, id: u64, files: Vec<String>) {
        let asking = self.find.asking(&[PromptKind::File]);
        if id != self.find.ranked || !asking {
            return;
        }
        let root = self.files.tree().root();
        let typed = self.find.prompt().map_or("", |prompt| &prompt.field.text);
        let place = split_place(typed, root).1;
        let hits = (files.into_iter())
            .map(|file| {
                let path = root.join(&file);
                Hit::file(file, path, place)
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
        let title = |row: usize| matches!(hits[row].aim, RowTarget::Title);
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
    pub(crate) fn skip_group_header(&mut self) {
        let hits = &self.find.hits;
        let last = hits.len().saturating_sub(1);
        let title =
            |row: usize| matches!(hits.get(row).map(|hit| &hit.aim), Some(RowTarget::Title));
        let hit = crate::editor::keys::nearest_selectable(self.find.hit.min(last), 1, last, title);
        self.hit_to(hit);
    }

    /// Сколько строк списка найденного видно: в окошке поиска файла, окошке веток или панели.
    pub(crate) fn hits_page(&mut self) -> usize {
        if self.find.listing_modal() {
            return self.finder_page();
        }
        if self.find.branch_popup() {
            return self.branches_page();
        }

        self.tree_page().floor().max(1.0) as usize
    }

    /// Прокручивает список так, чтобы выбранная строка была видна.
    pub(crate) fn reveal_hit(&mut self) {
        let page = self.hits_page();
        self.find.hits_scroll.show(self.find.hit, page);
    }

    /// Список найденного прячется из панели, клавиши остаются, где были; место, открывшее
    /// его, забывается.
    pub(crate) fn hide_listing(&mut self) {
        self.find.hide_listing();
        (self.chrome).forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Listing);
    }

    /// Убрать список найденного из панели (Esc в панели и в редакторе, сегмент шапки, повторное
    /// нажатие открывшего) - единственная точка: на месте списка - дерево, клавиши - редактору.
    pub(crate) fn close_listing(&mut self) {
        self.hide_listing();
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
            RowTarget::File { path, place } => Some((path.clone(), *place)),
            _ => None,
        };
        self.find.hit = row;
        if self
            .find
            .asking(&[PromptKind::Branch, PromptKind::Checkout])
        {
            return self.submit(false);
        }
        if self.find.asking(&[PromptKind::File]) {
            self.dismiss();
        }
        match file {
            Some((path, place)) if aside => self.go_aside(path, place, false),
            Some((path, place)) => self.go(path, place),
            None => {}
        }
    }
}

/// Не больше `limit` имён из `names`, подходящих к набранному `typed`, лучшие первыми; при
/// равных - короче и раньше по алфавиту. Если буквы по порядку не нашлись нигде, а `typos`, -
/// имена файлов, близкие к набранному: возможно, в нём опечатка.
pub(crate) fn rank<'a>(
    names: &'a [String],
    typed: &str,
    typos: bool,
    limit: usize,
) -> Vec<&'a String> {
    let query = fuzzy::Query::new(typed);
    let scored = names
        .iter()
        .filter_map(|file| Some((query.path(file)?, file)));
    let mut scored: Vec<_> = scored.collect();
    if scored.is_empty() && typed.chars().count() >= 3 && typos {
        let close = names.iter().filter_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let distance = fuzzy::typo_distance(typed, name)?;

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

/// Файлы из `names`, у которых совпадает с концом пути `typed` хотя бы имя: путь с другой машины
/// или из стектрейса. Первыми - с самым длинным совпавшим хвостом по каталогам, при равных -
/// короче и раньше по алфавиту; не больше `FILES`.
fn by_tail<'a>(names: &'a [String], typed: &str) -> Vec<&'a String> {
    let typed: Vec<&str> = typed.split('/').filter(|part| !part.is_empty()).collect();
    let tail = |file: &String| {
        let parts = file.split('/').rev().zip(typed.iter().rev());
        parts.take_while(|(part, typed)| part == *typed).count()
    };
    let mut found: Vec<_> = (names.iter())
        .map(|file| (tail(file), file))
        .filter(|(tail, _)| *tail > 0)
        .collect();
    found.sort_by(|a, b| {
        (b.0.cmp(&a.0))
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    });
    found.truncate(FILES);

    found.into_iter().map(|(_, file)| file).collect()
}

/// Набранное в поиске файла без хвоста места (`путь:строка`, `путь:строка:колонка`,
/// `путь(строка)`, `путь#Lстрока`; строка и колонка с единицы) и место с нуля. Путь внутри
/// проекта `root` и путь от его корня с `/` в начале - от корня.
pub(crate) fn split_place<'a>(typed: &'a str, root: &Path) -> (&'a str, Option<Cursor>) {
    let typed = typed.trim();
    let number = |text: &str| {
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        digits
            .then(|| text.parse::<usize>().ok())?
            .map(|n| n.saturating_sub(1))
    };
    let tail = |rest: &'a str, line: Option<usize>, column| Some((rest, line?, column));
    let split = typed
        .strip_suffix(')')
        .and_then(|head| head.rsplit_once('('))
        .and_then(|(rest, line)| tail(rest, number(line), 0))
        .or_else(|| {
            let (rest, line) = typed.rsplit_once("#L")?;
            tail(rest, number(line), 0)
        })
        .or_else(|| {
            let (rest, last) = typed.rsplit_once(':')?;
            match rest
                .rsplit_once(':')
                .map(|(path, line)| (path, number(line)))
            {
                Some((path, Some(line))) => tail(path, Some(line), number(last)?),
                _ => tail(rest, number(last), 0),
            }
        });
    let (path, place) = match split {
        Some((path, line, column)) => (path, Some(Cursor { line, column })),
        None => (typed, None),
    };
    let inside = (root.to_str())
        .and_then(|root| path.strip_prefix(root.trim_end_matches('/')))
        .filter(|rest| rest.starts_with('/'));
    let path = inside.unwrap_or(path).trim_start_matches('/');

    (path, place)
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

#[cfg(test)]
mod tests {
    use super::super::Prompt;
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
        app.find.prompt = Some(Prompt::new(PromptKind::File, String::new()));
        app.find.hits = vec![Hit::file("a.txt".into(), path.clone(), None)];
        app.mouse
            .modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
        app.mouse.set_hot(paint::Target::Line(0));
        assert!(app.list_click());
        assert!(app.find.prompt.is_none());
        // Файл уехал в соседнюю панель, как по Shift+Enter.
        let index = app.tabs.index_of(&path).unwrap();
        assert!(app.tabs.panes().right(index) != app.tabs.panes().right(1 - index));
    }

    #[test]
    fn place_tail_is_split_off_the_typed_path() {
        let root = Path::new("/home/me/proj");
        let at = |line, column| Some(Cursor { line, column });
        let split = |typed| split_place(typed, root);
        assert_eq!(split("app/x.php:158"), ("app/x.php", at(157, 0)));
        assert_eq!(split(" x.php:3:7 "), ("x.php", at(2, 6)));
        assert_eq!(split("x.php(12)"), ("x.php", at(11, 0)));
        assert_eq!(split("x.php#L5"), ("x.php", at(4, 0)));
        assert_eq!(split("x.php:0"), ("x.php", at(0, 0)));
        // Абсолютный путь внутри проекта и путь от корня с `/` - от корня проекта.
        assert_eq!(split("/home/me/proj/app/x.php:2"), ("app/x.php", at(1, 0)));
        assert_eq!(split("/app/x.php"), ("app/x.php", None));
        assert_eq!(
            split("/home/me/project/x.php"),
            ("home/me/project/x.php", None)
        );
        // Без числа хвоста нет.
        assert_eq!(split("std::fs"), ("std::fs", None));
        assert_eq!(split("x.php:"), ("x.php:", None));
        assert_eq!(split("f(a)"), ("f(a)", None));
    }

    /// Окошко поиска файла с набранным `typed` и одной строкой - файлом вкладки `0`.
    fn quick_open(app: &mut App, typed: &str) {
        let path = app.tabs[0].buffer().path().to_string_lossy().into_owned();
        app.find.prompt = Some(Prompt::new(PromptKind::File, typed.into()));
        app.find.ranked += 1;
        app.ranked(app.find.ranked, vec![path]);
    }

    #[test]
    fn path_with_line_and_column_jumps_there_and_past_the_end_stops_at_the_edge() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "one\ntwo\nthree\n");
        quick_open(&mut app, "a.txt:2:3");
        let row = app.find.hit_row(0, "");
        assert_eq!(row.place, Some(Cursor { line: 1, column: 2 }));
        app.open_hit(0, false);
        assert!(app.find.prompt.is_none());
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 1, column: 2 });
        // Переход в уже открытом файле - в истории, как обычный.
        app.go_back_or_forward(true);
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 0, column: 0 });
        // Колонка за концом строки - конец строки; строка за концом файла - последняя.
        quick_open(&mut app, "a.txt:1:99");
        app.open_hit(0, false);
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 0, column: 3 });
        quick_open(&mut app, "a.txt:99");
        app.open_hit(0, false);
        assert_eq!(app.tabs[0].cursor().line, 3);
    }

    #[test]
    fn path_with_line_opens_a_closed_file_on_that_line() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("prompt");
        let path = dir.join("b.txt");
        fs::write(&path, "a\nb\nc\n").unwrap();
        app.find.prompt = Some(Prompt::new(PromptKind::File, "b.txt(3)".into()));
        app.find.ranked += 1;
        app.ranked(app.find.ranked, vec![path.to_string_lossy().into_owned()]);
        app.open_hit(0, false);
        app.show(pepe_core::Buffer::open(&path).unwrap());
        assert_eq!(
            app.tabs[app.tabs.active()].cursor(),
            Cursor { line: 2, column: 0 }
        );
    }

    #[test]
    fn any_listing_close_gives_the_keys_to_the_editor() {
        let (mut app, _events) = crate::app::tests::headless();
        app.find.listing = true;
        app.focus(true);
        app.mouse
            .set_hot(paint::Target::Head(paint::HeadSpot::Segment(0)));
        app.pick();
        assert!(!app.find.listing && !app.files.browsing());
    }

    #[test]
    fn foreign_path_finds_project_files_by_the_longest_tail() {
        let names = [
            "app/libs/x.php",
            "old/libs/x.php",
            "src/x.php",
            "x.php",
            "app/libs/y.php",
        ]
        .map(String::from);
        let tail = |typed| by_tail(&names, typed);
        // Однозначный хвост: файл первым.
        assert_eq!(tail("var/www/project/app/libs/x.php")[0], "app/libs/x.php");
        // Одинаковый хвост у нескольких: все первыми, дальше - по длине совпадения.
        assert_eq!(
            tail("var/www/libs/x.php"),
            ["app/libs/x.php", "old/libs/x.php", "x.php", "src/x.php"]
        );
        assert!(tail("var/www/z.php").is_empty());
    }

    #[test]
    fn foreign_path_with_line_opens_the_project_file_there() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "one\ntwo\nthree\n");
        let path = app.tabs[0].buffer().path().to_string_lossy().into_owned();
        let name = path.rsplit('/').next().unwrap().to_owned();
        let found = by_tail(std::slice::from_ref(&path), &format!("/var/www/{name}"));
        assert_eq!(found, [&path]);
        app.find.prompt = Some(Prompt::new(PromptKind::File, format!("/var/www/{name}:2")));
        app.find.ranked += 1;
        app.ranked(app.find.ranked, vec![path]);
        app.open_hit(0, false);
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 1, column: 0 });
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
}
