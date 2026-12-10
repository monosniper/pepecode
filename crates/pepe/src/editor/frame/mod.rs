//! Сборка кадра: шаги анимации и раскладка перед кадром, оформление текста вкладок, вид
//! нетекстовых вкладок, мигание курсора и угасание полосы прокрутки; отрисовка окна целиком -
//! `draw`.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Command, Editor};

use crate::{
    app::{App, BLINK},
    chrome::menu,
    viewers,
    viewers::pdf_viewer,
};
use crate::{
    editor::scroll::Scroller,
    paint::{self, Canvas, Painter},
};

mod draw;
#[cfg(test)]
mod drawn;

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
    /// интерфейсу. Их хватает проверке попадания указателя.
    pub(crate) fn signs(&self, editor: &Editor) -> paint::TextDecorations {
        let parsed = self.lang.text_facts(editor.buffer().path());

        parsed.map_or_else(Default::default, |parsed| paint::TextDecorations {
            foldable: Arc::clone(&parsed.foldable),
            contracts: Arc::clone(&parsed.contracts),
            interface_mark_lines: Arc::clone(&parsed.interface_mark_lines),
            docs: Arc::clone(&parsed.docs.blocks),
            ..paint::TextDecorations::default()
        })
    }

    /// Оформление текста редактора `editor` по состоянию его файла. Вхождения поиска, подпись
    /// строки и изменённые строки есть только у показанной вкладки.
    pub(crate) fn decor(&self, editor: &Editor) -> paint::TextDecorations {
        let path = editor.buffer().path();
        let mut decor = self.signs(editor);
        if let Some(parsed) = self.lang.text_facts(path) {
            decor.tints = parsed.plain.clone();
            decor.tokens = (parsed.tokens.as_ref())
                .filter(|known| known.fit(editor.buffer()))
                .map(|known| Arc::clone(&known.tokens));
        }
        (decor.problems, decor.starts) = self.lang.underlined(path).cloned().unwrap_or_default();
        decor.link = self
            .lang
            .link()
            .filter(|(file, _)| *file == path)
            .map(|(_, word)| word);
        let shown = self
            .tabs
            .get(self.tabs.active)
            .is_some_and(|tab| tab.buffer().path() == path);
        if shown {
            decor.marks = self.find.found();
            decor.note = self.note();
            decor.changed = self.changed();
        }

        decor
    }

    /// Рисуется ли курсор текста: показана вкладка с текстом, клавиши не у панели файлов, нет
    /// экрана настроек, а под окошком поиска по проекту - только у предпросмотра с фокусом.
    pub(crate) fn caret_drawn(&self) -> bool {
        let text = self
            .tabs
            .shown()
            .is_some_and(|editor| editor.buffer().is_supported());

        text && !self.files.browsing()
            && !self.chrome.setup_shown()
            && (!self.find.grepping() || self.find.peeking())
    }

    /// Шаги анимации и производное состояние перед кадром: мигание курсора, знак работы,
    /// колонки авторов и предпросмотра, доезды прокруток. `true` - что-то ещё едет.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        self.caret = self.caret_drawn() && caret(self.focused, now - self.blink_start);
        let spun = self.busy.spinner_frame().map(|(frame, _)| frame);
        self.busy.spin_drawn(spun);
        self.derive();
        let gliding = self.animate_lists(now)
            | self.pdf_step(now)
            | self.archive_step(now)
            | self.animate_tabs(now);
        // Доезды листают вкладку, которую начали листать; её панель закрылась - доезды стоят.
        if self.tabs.scroll_target.is_some()
            && self.tabs.scroll_target != self.tabs.panes.shown_other()
        {
            self.tabs.set_scroll_target(None);
        }
        let rolled = self.tabs.scroll_target.unwrap_or(self.tabs.active);
        // `slide` берёт всё приложение: доезд вбок на время шага вынут из него.
        let mut sideways =
            std::mem::replace(&mut self.tabs.horizontal_scroller, Scroller::new(now));
        sideways.animate(now, |columns| self.slide(rolled, columns));
        self.tabs.horizontal_scroller = sideways;
        let mut editor = self.tabs.list.get_mut(rolled);
        (self.tabs.scroller).animate(now, |lines| {
            (editor.as_deref_mut()).is_some_and(|editor| editor.apply(Command::Scroll(lines)))
        });
        if let Some(editor) = self.tabs.list.get(self.tabs.active)
            && std::mem::replace(&mut self.tabs.shown, editor.top()) != editor.top()
        {
            self.tabs.scrolled = Some(now);
        }
        if self.bar(now) == 0 {
            self.tabs.scrolled = None;
        }

        gliding
    }

    /// Раскладка из состояния: колонка авторов, предпросмотр, полоса просмотра, две панели,
    /// ряды вкладок.
    pub(crate) fn derive(&mut self) {
        let blamed = self.authors().is_some();
        self.split.blame = if blamed { self.split.blame_width } else { 0.0 };
        // Предпросмотр стоит справа, пока он включён и показан файл Markdown, таблица или SVG.
        let previewed = self
            .tabs
            .shown()
            .is_some_and(|editor| crate::viewers::preview::has(editor.buffer().path()));
        self.split.preview = self.viewers.preview_shown() && previewed && !self.find.grepping();
        self.split.viewer = self.viewing();
        self.split.crumbs = !self.find.grepping() && self.has_crumbs(self.tabs.active);
        self.split.island = self
            .tabs
            .shown()
            .is_some_and(|editor| crate::viewers::preview::is_table(editor.buffer().path()));
        self.halve();
        self.slide_tabs(0, false);
    }

    /// Непрозрачность полосы прокрутки показанной вкладки: видна при прокрутке и под мышью.
    pub(crate) fn bar(&self, now: Instant) -> u32 {
        if self.tabs.shown().is_none() {
            return 0;
        }
        let held = self.mouse.hovered() || self.mouse.thumb_grab_offset().is_some();

        bar_alpha(held, self.tabs.scrolled.map(|at| now - at))
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    pub(crate) fn frame_now(&self, path: &Path) -> Option<(usize, Duration)> {
        let view = self.viewers.picture(path)?;

        view.picture.frame_at(view.since.elapsed())
    }

    /// Шаг доезда списков и дерева в кадре; `true` - что-то ещё едет.
    pub(crate) fn animate_lists(&mut self, now: Instant) -> bool {
        let page = self.finder_page();
        let tree_page = self.tree_page();
        let hits_page = self.hits_page();
        let mut gliding = self.find.animate_list_scroll(now, hits_page, page);
        if let Some(menu) = self.chrome.menu_mut() {
            gliding |= menu.scroll.step(menu.count(), menu::FEW, now);
        }
        gliding |= self.animate_settings_scroll(now);
        gliding | self.files.animate_scroll(now, tree_page)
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

/// Виден ли курсор спустя `elapsed` после последнего действия с ним:
/// в окне без фокуса он не мигает.
pub(crate) fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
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
    use crate::{
        app::{next_wake, tests::with_tab},
        search::prompt::Prompt,
    };

    #[test]
    fn caret_blinks_only_where_it_is_drawn() {
        let (mut app, _events) = with_tab("blink.txt", "x");
        assert!(app.caret_drawn());
        app.chrome.set_setup(Some((0, 0)));
        assert!(!app.caret_drawn());
        app.chrome.set_setup(None);
        app.open_prompt(Prompt::new(PromptKind::Grep, String::new()));
        assert!(app.find.grepping() && !app.caret_drawn());
        let now = Instant::now();
        let later = now + Duration::from_secs(5);
        assert_eq!(next_wake(now, None, None, Some(later)), Some(later));
        assert_eq!(next_wake(now, None, Some(now), None), None);
        assert_eq!(
            next_wake(now, Some(now), None, Some(later)),
            Some(now + BLINK)
        );
    }

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(caret(true, Duration::ZERO));
        assert!(caret(true, BLINK - Duration::from_millis(1)));
        assert!(!caret(true, BLINK));
        assert!(caret(true, BLINK * 2));
        assert!(caret(false, BLINK));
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
