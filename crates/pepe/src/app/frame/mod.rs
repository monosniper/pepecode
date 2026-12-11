//! Сборка кадра: шаги анимации и раскладка перед кадром, оформление текста вкладок, вид
//! нетекстовых вкладок, мигание курсора и угасание полосы прокрутки; отрисовка окна целиком -
//! `draw`.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::Editor;

use crate::paint::{self, Canvas, Painter};
use crate::{app::App, viewers, viewers::pdf_viewer};

mod draw;
#[cfg(test)]
mod drawn;
mod status;

/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
pub(crate) const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);

impl App {
    pub(crate) fn draw(&mut self) -> crate::app::Outcome {
        self.compose(None)
    }

    /// Кадр в память `frame` под окно теста (`Split::screen`) тем же путём, что в окно.
    #[cfg(test)]
    pub(crate) fn draw_to(&mut self, frame: &mut Vec<u32>) -> crate::app::Outcome {
        self.compose(Some(frame))
    }

    /// Знаки колонки номеров строк редактора `editor`: свёртки, реализации, переходы к
    /// родителям и наследникам. Их хватает проверке попадания указателя.
    pub(crate) fn signs(&self, editor: &Editor) -> paint::TextDecorations {
        let parsed = self.parts.lang.text_facts(editor.buffer().path());

        parsed.map_or_else(Default::default, |parsed| paint::TextDecorations {
            foldable: Arc::clone(&parsed.foldable),
            contracts: Arc::clone(&parsed.contracts),
            method_signs: Arc::clone(&parsed.method_signs),
            docs: Arc::clone(&parsed.docs.blocks),
            ..paint::TextDecorations::default()
        })
    }

    /// Оформление текста редактора `editor` по состоянию его файла. Вхождения поиска, подпись
    /// строки и изменённые строки есть только у показанной вкладки.
    pub(crate) fn decor(&self, editor: &Editor) -> paint::TextDecorations {
        let path = editor.buffer().path();
        let mut decor = self.signs(editor);
        if let Some(parsed) = self.parts.lang.text_facts(path) {
            decor.tints = parsed.plain.clone();
            decor.tokens = (parsed.tokens.as_ref())
                .filter(|known| known.fit(editor.buffer()))
                .map(|known| Arc::clone(&known.tokens));
        }
        (decor.problems, decor.starts) = self
            .parts
            .lang
            .underlined(path)
            .cloned()
            .unwrap_or_default();
        decor.link = self
            .parts
            .lang
            .link()
            .filter(|(file, _)| *file == path)
            .map(|(_, word)| word);
        let shown = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .is_some_and(|tab| tab.buffer().path() == path);
        if shown {
            decor.marks = self.parts.search.found();
            decor.note = crate::lang::git_facts::note(
                self.parts.texts.at(self.parts.panes.shown()),
                &self.parts.lang,
            );
            decor.changed = crate::lang::git_facts::changed(
                self.parts.texts.at(self.parts.panes.shown()),
                &self.parts.lang,
            );
        }

        decor
    }

    /// Рисуется ли курсор текста: показана вкладка с текстом, клавиши не у панели файлов, нет
    /// экрана настроек, а под окошком поиска по проекту - только у предпросмотра с фокусом.
    pub(crate) fn caret_drawn(&self) -> bool {
        let text = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .is_some_and(|editor| editor.buffer().is_supported());

        text && !self.parts.panes.browsing()
            && !self.parts.chrome.setup_shown()
            && (!self.parts.prompt.grepping() || self.parts.search.peeking(true))
    }

    /// Шаги анимации и производное состояние перед кадром: мигание курсора, знак работы,
    /// колонки авторов и предпросмотра, доезды прокруток. `true` - что-то ещё едет.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let drawn = self.caret_drawn();
        self.parts.blink.frame(drawn, now);
        let spun = self.parts.busy.spinner_frame().map(|(frame, _)| frame);
        self.parts.busy.spin_drawn(spun);
        self.derive();
        let gliding = self.animate_lists(now)
            | self.pdf_step(now)
            | self.archive_step(now)
            | self.animate_tabs(now);
        let (shown, other) = (self.parts.panes.shown(), self.parts.panes.shown_other());
        let rolled = self.parts.texts.rolled(shown, other);
        let rolled = rolled.as_deref();
        // Сколько колонок вкладки уходит за край: столько можно листать вбок.
        let index = rolled.and_then(|path| self.parts.panes.index_of(path));
        let room = index
            .and_then(|index| self.sheet(index))
            .and_then(|(area, scale)| {
                let editor = self.parts.texts.at(rolled)?;
                let visible = self.painter.text_columns(area.width, scale, editor);

                Some(editor.buffer().longest_line() as f64 - visible)
            });
        let held = self.parts.mouse.hovered() || self.parts.mouse.thumb_grab_offset().is_some();
        let shown = self.parts.panes.shown();
        let text =
            (self.parts.texts.at(shown)).is_some_and(|editor| editor.buffer().is_supported());
        (self.parts.texts).glide(now, (rolled, room), (shown, held, text), bar_alpha);

        gliding
    }

    /// Раскладка из состояния: колонка авторов, предпросмотр, полоса просмотра, две панели,
    /// ряды вкладок.
    pub(crate) fn derive(&mut self) {
        let blamed = crate::lang::git_facts::authors(
            &self.parts.review,
            self.parts.texts.at(self.parts.panes.shown()),
            &self.parts.lang,
        )
        .is_some();
        self.split.blame = if blamed { self.split.blame_width } else { 0.0 };
        // Предпросмотр стоит справа, пока он включён и показан файл Markdown, таблица или SVG.
        let previewed = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .is_some_and(|editor| crate::viewers::preview::has(editor.buffer().path()));
        self.split.preview =
            self.parts.viewers.preview_shown() && previewed && !self.parts.prompt.grepping();
        self.split.viewer = self.viewing();
        self.split.crumbs =
            !self.parts.prompt.grepping() && self.has_crumbs(self.parts.panes.active());
        self.split.island = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .is_some_and(|editor| crate::viewers::preview::is_table(editor.buffer().path()));
        self.halve();
        self.slide_tabs(0, false);
    }

    /// Непрозрачность полосы прокрутки показанной вкладки: видна при прокрутке и под мышью.
    pub(crate) fn bar(&self, now: Instant) -> u32 {
        if self.parts.texts.at(self.parts.panes.shown()).is_none() {
            return 0;
        }
        let held = self.parts.mouse.hovered() || self.parts.mouse.thumb_grab_offset().is_some();

        bar_alpha(held, self.parts.texts.scrolled().map(|at| now - at))
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    pub(crate) fn frame_now(&self, path: &Path) -> Option<(usize, Duration)> {
        let view = self.parts.viewers.picture(path)?;

        view.picture.frame_at(view.since.elapsed())
    }

    /// Шаг доезда списков и дерева в кадре; `true` - что-то ещё едет.
    pub(crate) fn animate_lists(&mut self, now: Instant) -> bool {
        let page = self.finder_page();
        let tree_page = self.tree_page();
        let hits_page = self.hits_page();
        let mut gliding = self.parts.prompt.animate_hits(now, hits_page);
        gliding |= self.parts.search.animate_grep(now, page);
        gliding |= self.parts.chrome.step_menu(now);
        gliding |= self.animate_settings_scroll(now);
        gliding | self.parts.files.animate_scroll(now, tree_page)
    }
}

/// Что нужно для кадра другой панели, кроме её вкладок.
struct OtherPane {
    decor: paint::TextDecorations,
    notice: Option<paint::Notice>,
    pill: Option<String>,
    bar: viewers::BarTexts,
    crumbs: Option<Vec<String>>,
    bytes: Option<u64>,
    frame: pdf_viewer::Frame,
}

/// Рисует на холсте редактора `pane` вид файла `path` не с текстом: страницы PDF в рамке
/// `frame` или архив с карточкой (`bytes` - размер файла).
pub(crate) fn paint_views(
    painter: &mut Painter,
    pane: &mut Canvas,
    scale: f32,
    (views, path, bytes): (&viewers::Viewers, &Path, Option<u64>),
    frame: Option<pdf_viewer::Frame>,
) {
    if let (Some(view), Some(frame)) = (views.pdf(path), frame) {
        let placed = view.pages(frame);
        let pages = paint::PdfPages {
            placed: &placed,
            drawn: &view.drawn,
            left: frame.left,
            width: frame.width,
            top: view.scroll.top() * frame.line as f64,
        };
        painter.pdf(pane, scale, pages);
        let thumbs = view.thumbs_placed(frame);
        let strip = paint::PdfStrip {
            placed: &thumbs,
            thumbs: &view.thumbs,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: view.strip.top() * frame.line as f64,
            current: view.current,
        };
        painter.pdf_strip(pane, scale, strip);
    }
    if let Some(view) = views.archive(path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let (summary, button, notice) = (view.summary(bytes), view.button(), view.notice());
        let sheet = paint::ArchiveSheet {
            name: &name,
            summary: &summary,
            button: &button,
            busy: view.unpacking,
            entries: view.entries(),
            top: view.scroll.top(),
            notice: notice.as_ref(),
        };
        painter.archive(pane, scale, sheet);
    }
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_HOLD` после прокрутки, затем гаснет за `BAR_FADE`; `idle` - время с прокрутки.
pub(crate) fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded = idle.saturating_sub(BAR_HOLD).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::prompt::PromptKind;
    use crate::{app::tests::with_tab, search::prompt::Line};

    #[test]
    fn caret_blinks_only_where_it_is_drawn() {
        let (mut app, _events) = with_tab("blink.txt", "x");
        assert!(app.caret_drawn());
        app.parts.chrome.set_setup(Some((0, 0)));
        assert!(!app.caret_drawn());
        app.parts.chrome.set_setup(None);
        app.open_prompt(Line::new(PromptKind::Grep, String::new()));
        assert!(app.parts.prompt.grepping() && !app.caret_drawn());
    }

    #[test]
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_HOLD * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD * 9)), 0);
    }
}
