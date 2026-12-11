//! Маршрутизация к спискам строки ввода: файлы проекта, ветки.

use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::notice::msg::NoticeMsg;
use std::path::Path;

use crate::editor::texts::msg::{Aim, How, TextsMsg};
use crate::{
    app::{App, Event, SearchEvent, screen},
    chrome::status::BackgroundWork,
    frame::derive,
    paint,
    search::{
        fuzzy,
        prompt::{
            files::{FILES, WALKED, by_tail, files, split_place},
            msg::{Hit, PromptKind, PromptMsg, RowTarget},
        },
    },
    text::Phrase,
};

impl App {
    /// Показывает список в панели файлов вместо дерева; список поиска файла - в
    /// окошке посреди редактора.
    pub(crate) fn offer(&mut self, mut hits: Vec<Hit>) {
        let (modal, popup) = (
            self.parts.prompt.listing_modal(),
            self.parts.prompt.branch_popup(),
        );
        // Окошки подсвечивают куски набранного - в имени файла, в имени ветки целиком: они
        // ищутся раз на список, а не в кадре.
        if let Some(prompt) = self.parts.prompt.line().filter(|_| modal || popup) {
            let typed = match popup {
                true => prompt.field.text.as_str(),
                false => split_place(&prompt.field.text, self.parts.files.tree().root()).0,
            };
            let query = fuzzy::Query::new(typed);
            for hit in &mut hits {
                let text = if popup { &hit.label } else { hit.parts("").0 };
                hit.letters = query.find(text).map_or(Vec::new(), |found| found.letters());
            }
        }
        self.parts.prompt.offer_hits(hits, !modal && !popup);
        if !modal && !popup {
            self.show_panel();
        }
    }

    /// Нажатие при открытом окошке поиска файла или веток: строка открывается (ветка - ответом
    /// строки по вопросу), нажатие мимо закрывает окошко. `true` - нажатие досталось окошку.
    pub(crate) fn list_click(&mut self) -> bool {
        let branches = self.parts.prompt.branch_popup();
        if !self.parts.prompt.listing_modal() && !branches {
            return false;
        }
        let shift = self.parts.mouse.modifiers().shift_key();
        match self.parts.mouse.hovered_target() {
            paint::Target::Line(row) if branches => {
                self.send(PromptMsg::HitPress { row, shift: false });
            }
            paint::Target::Line(row) => self.open_hit(row, shift),
            _ if self.parts.mouse.zone() == paint::Zone::Float => {}
            _ => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Читает список файлов проекта в фоновом потоке; он приходит событием `Files`.
    pub(crate) fn index(&mut self) {
        let (root, proxy) = (
            self.parts.files.tree().root().to_owned(),
            self.proxy.clone(),
        );
        let by = crate::app::ask::by(crate::app::Part::Search);
        self.send(BusyMsg::Begin {
            work: BackgroundWork::Searching,
            by,
        });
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
        if root != self.parts.files.tree().root() {
            return;
        }
        if cut {
            self.send(NoticeMsg::Show(Phrase::WalkLimit(WALKED).to_string()));
        }
        // Прежний список совпал с прочитанным: показанный список и выбор в нём остаются.
        if self.parts.search.set_files(files) && self.parts.prompt.asking(&[PromptKind::File]) {
            self.filter();
            self.redraw();
        }
    }

    /// Файлы проекта, подходящие под текст строки ввода, лучшие первыми. Они ранжируются в
    /// фоновом потоке и приходят событием `FilesRanked`: на 50 тыс. путей это десятки
    /// миллисекунд (замер в `rank_time_on_a_project`).
    pub(crate) fn filter(&mut self) {
        let Some(text) = (self.parts.prompt.line()).map(|prompt| prompt.field.text.clone()) else {
            return;
        };
        let (id, files) = self.parts.search.next_rank();
        let absolute = text.trim_start().starts_with('/');
        let typed = split_place(&text, self.parts.files.tree().root()).0;
        let (typed, proxy) = (typed.to_owned(), self.proxy.clone());
        proxy.spawn(move || {
            let mut found = match absolute {
                true => by_tail(&files, &typed),
                false => Vec::new(),
            };
            for file in fuzzy::rank(&files, &typed, true, FILES) {
                if found.len() < FILES && !found.contains(&file) {
                    found.push(file);
                }
            }
            let found = found.into_iter().cloned().collect();
            Event::Search(SearchEvent::FilesRanked(id, found))
        });
    }

    /// Файлы проекта по запросу `id`, лучшие первыми. Ответ на устаревший запрос и ответ после
    /// закрытия строки ввода отбрасываются.
    pub(crate) fn ranked(&mut self, id: u64, files: Vec<String>) {
        let asking = self.parts.prompt.asking(&[PromptKind::File]);
        if !self.parts.search.rank_current(id) || !asking {
            return;
        }
        let root = self.parts.files.tree().root();
        let typed = self
            .parts
            .prompt
            .line()
            .map_or("", |prompt| &prompt.field.text);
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
    pub(crate) fn hit_key(&mut self, act: Option<pepe_ui::keys::Act>, edges: bool) -> bool {
        let shape = (self.parts.prompt.hits().len(), self.hits_page());
        let hits = &self.parts.prompt.hits();
        let title = |row: usize| matches!(hits[row].aim, RowTarget::Title);
        let Some(hit) =
            crate::editor::keys::pick(act, self.parts.prompt.hit(), shape, edges, title)
        else {
            return false;
        };
        self.hit_to(hit);

        true
    }

    /// Выбор встаёт на строку `hit` и прокручивает список за ней.
    pub(crate) fn hit_to(&mut self, hit: usize) {
        if self.parts.prompt.hit() != hit {
            self.parts.prompt.pick_hit(hit);
            self.reveal_hit();
            self.redraw();
        }
    }

    /// Сколько строк списка найденного видно: в окошке поиска файла, окошке веток или панели.
    pub(crate) fn hits_page(&mut self) -> usize {
        if self.parts.prompt.listing_modal() {
            let Some((area, scale)) = derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            ) else {
                return 1;
            };
            let count = self.parts.prompt.hits().len();

            return self.painter.finder_page(scale, area, (true, count));
        }
        if self.parts.prompt.branch_popup() {
            let Some(surface) = &self.surface else {
                return 1;
            };
            let window = surface.window();
            let (title, scale) = (
                derive::layout(&self.parts, window).title,
                derive::scale(&self.parts, window),
            );
            let size = window.inner_size();
            let area = (
                size.width as usize,
                (size.height as usize).saturating_sub(title.height),
            );

            return (self.painter).branches_page(scale, area, self.parts.prompt.hits().len());
        }

        self.tree_page().floor().max(1.0) as usize
    }

    /// Прокручивает список так, чтобы выбранная строка была видна.
    pub(crate) fn reveal_hit(&mut self) {
        let page = self.hits_page();
        self.parts.prompt.reveal_hit(page);
    }

    /// Список найденного прячется из панели, клавиши остаются, где были; место, открывшее
    /// его, забывается.
    pub(crate) fn hide_listing(&mut self) {
        self.parts.prompt.hide_listing();
        (self.parts.chrome).forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Listing);
    }

    /// Убрать список найденного из панели (Esc в панели и в редакторе, сегмент шапки, повторное
    /// нажатие открывшего) - единственная точка: на месте списка - дерево, клавиши - редактору.
    pub(crate) fn close_listing(&mut self) {
        self.hide_listing();
        self.focus(false);
        self.redraw();
    }

    /// Открывает строку `row` списка найденного - Enter и щелчок в окошке быстрого открытия и
    /// списке в панели: файл, а в нём найденное место (`aside` - в соседней панели). Окошко
    /// быстрого открытия на этом закрывается.
    pub(crate) fn open_hit(&mut self, row: usize, aside: bool) {
        let Some(hit) = self.parts.prompt.hits().get(row) else {
            return;
        };
        let file = match &hit.aim {
            RowTarget::File { path, place } => Some((path.clone(), *place)),
            _ => None,
        };
        self.parts.prompt.pick_hit(row);
        if self.parts.prompt.asking(&[PromptKind::File]) {
            self.dismiss();
        }
        if let Some((path, place)) = file {
            self.acted();
            let how = How::jump(self.records(), aside);
            let at = place.map(|place| Aim::center(place, false));
            self.send(TextsMsg::Open { path, at, how });
        }
    }
}
