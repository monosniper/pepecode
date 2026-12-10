//! Быстрое открытие файла и список найденного в панели: обход проекта, ранжирование имён,
//! выбор строки клавишами и нажатием.

use crate::app::SearchEvent;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use winit::keyboard::Key;

use super::{Hit, PromptKind, RowTarget};
use crate::text::Phrase;
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
};
use crate::{infra::process::LOCAL, paint, search::fuzzy, vcs::git};

/// Наибольшее число файлов в списке быстрого открытия.
pub(super) const FILES: usize = 200;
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
            let query = fuzzy::Query::new(&prompt.field.text);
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
                let (typed, proxy) = (prompt.field.text.clone(), self.proxy.clone());
                proxy.spawn(move || {
                    let found = rank(&files, &typed, true, FILES).into_iter().cloned();
                    Event::Search(SearchEvent::FilesRanked(id, found.collect()))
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
pub(super) fn rank<'a>(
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
}
