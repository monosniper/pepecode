//! Сборка кадра: шаги анимации и раскладка перед кадром, оформление текста вкладок, вид
//! нетекстовых вкладок, мигание курсора и угасание полосы прокрутки; отрисовка окна целиком -
//! `draw`.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::Editor;

use crate::frame::derive;
use crate::paint::{self, Canvas, Painter};
use crate::{app::App, app::screen, viewers, viewers::pdf_viewer};

mod draw;
#[cfg(test)]
mod drawn;
mod status;

/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
pub(crate) const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);

impl App {
    pub(crate) fn draw(&mut self) -> crate::app::Outcome {
        // Без дисплея - в память: карта попаданий нового кадра нужна и прогону.
        #[cfg(test)]
        if self.surface.is_none() {
            return self.draw_to(&mut Vec::new());
        }
        self.compose(None)
    }

    /// Кадр в память `frame` под окно теста (`harness::window`) тем же путём, что в окно.
    #[cfg(test)]
    pub(crate) fn draw_to(&mut self, frame: &mut Vec<u32>) -> crate::app::Outcome {
        self.compose(Some(frame))
    }

    /// Знаки колонки номеров строк редактора `editor`: свёртки, реализации, переходы к
    /// родителям и наследникам. Их хватает проверке попадания указателя.
    pub(crate) fn signs(&self, editor: &Editor) -> paint::TextDecorations {
        let path = editor.buffer().path();
        let mut decor = paint::TextDecorations::default();
        if let Some(parsed) =
            crate::app::component::Has::<crate::lang::parse::Parse>::part(&self.parts)
                .text_facts(path)
        {
            decor.foldable = Arc::clone(&parsed.foldable);
            decor.contracts = Arc::clone(&parsed.contracts);
        }
        if let Some(marks) =
            crate::app::component::Has::<crate::lang::nav::Nav>::part(&self.parts).marks(path)
        {
            decor.method_signs = Arc::clone(&marks.method_signs);
        }
        if let Some(known) =
            crate::app::component::Has::<crate::lang::hints::Hints>::part(&self.parts).known(path)
        {
            decor.docs = Arc::clone(&known.docs.blocks);
        }

        decor
    }

    /// Оформление текста редактора `editor` по состоянию его файла. Вхождения поиска, подпись
    /// строки и изменённые строки есть только у показанной вкладки.
    pub(crate) fn decor(&self, editor: &Editor) -> paint::TextDecorations {
        let path = editor.buffer().path();
        let mut decor = self.signs(editor);
        if let Some(parsed) =
            crate::app::component::Has::<crate::lang::parse::Parse>::part(&self.parts)
                .text_facts(path)
        {
            decor.tints = parsed.plain.clone();
            decor.tokens = (parsed.tokens.as_ref())
                .filter(|known| known.fit(editor.buffer()))
                .map(|known| Arc::clone(&known.tokens));
        }
        (decor.problems, decor.starts) =
            crate::app::component::Has::<crate::lang::diag::Diag>::part(&self.parts)
                .underlined(path)
                .cloned()
                .unwrap_or_default();
        decor.link = crate::app::component::Has::<crate::lang::nav::Nav>::part(&self.parts)
            .link()
            .filter(|(file, _)| *file == path)
            .map(|(_, word)| word);
        let shown = self
            .parts
            .texts
            .shown()
            .is_some_and(|tab| tab.buffer().path() == path);
        if shown {
            decor.marks =
                (crate::app::component::Has::<crate::search::Search>::part(&self.parts)).found();
            decor.note = (crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts))
                .note(self.parts.texts.shown());
            decor.changed = (crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts))
                .changed(self.parts.texts.shown());
        }

        decor
    }

    /// Шаги анимации и производное состояние перед кадром: мигание курсора, знак работы,
    /// колонки авторов и предпросмотра, доезды прокруток. `true` - что-то ещё едет.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let drawn = derive::caret_drawn(&self.parts);
        self.parts.blink.frame(drawn, now);
        self.derive();
        let gliding = self.animate_lists(now);
        // Доезд PDF и архива и страницы под экран - шаг `Viewers` перед кадром; до `Fact::Frame`
        // (Т22а) - отсюда.
        self.command_cx(
            |parts| &mut parts.viewers,
            |viewers, cx, _| viewers.step(cx),
        );
        let rolled = self.parts.texts.rolled();
        let rolled = rolled.as_deref();
        // Сколько колонок вкладки уходит за край: столько можно листать вбок.
        let index = rolled.and_then(|path| self.parts.panes.index_of(path));
        let room = index
            .and_then(|index| derive::sheet(&self.parts, screen(&self.surface), index))
            .and_then(|(area, scale)| {
                let editor = self.parts.texts.at(rolled)?;
                let visible = self.painter.text_columns(area.width, scale, editor);

                Some(editor.buffer().longest_line() as f64 - visible)
            });
        let held = self.parts.mouse.hovered() || self.parts.texts.thumb_held();
        let text = (self.parts.texts.shown()).is_some_and(|editor| editor.buffer().is_supported());
        (self.parts.texts).glide(now, (rolled, room), (held, text), bar_alpha);
        // Прокрутка, доезд, перенос и протяжка старого пути сменили видимые строки мимо `Texts`.
        let scrolled = |texts: &mut crate::editor::Texts, cx: &mut super::Cx, fx: &mut _| {
            texts.tell_caret(crate::editor::texts::msg::CaretCause::Scroll, cx, fx);
        };
        self.command_cx(|parts| &mut parts.texts, scrolled);

        gliding
    }

    /// Раскладка перед кадром: такт `Fact::Frame` (ряды вкладок и их доезд - у `Panes`),
    /// разложенные строки панели с клавишами у отрисовки.
    pub(crate) fn derive(&mut self) {
        self.frame_fact();
        if let Some(halves) = derive::halves(&self.parts) {
            self.painter.side(halves.right);
        }
    }

    /// Непрозрачность полосы прокрутки показанной вкладки: видна при прокрутке и под мышью.
    pub(crate) fn bar(&self, now: Instant) -> u32 {
        if self.parts.texts.shown().is_none() {
            return 0;
        }
        let held = self.parts.mouse.hovered() || self.parts.texts.thumb_held();

        bar_alpha(held, self.parts.texts.scrolled().map(|at| now - at))
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    pub(crate) fn frame_now(&self, path: &Path) -> Option<(usize, Duration)> {
        let view = self.parts.viewers.picture(path)?;

        let elapsed = crate::app::clock().saturating_duration_since(view.since);

        view.picture.frame_at(elapsed)
    }

    /// Шаг доезда списков в кадре; `true` - что-то ещё едет.
    pub(crate) fn animate_lists(&mut self, now: Instant) -> bool {
        let hits_page = screen(&self.surface).map_or(1, |at| {
            let geometry = derive::geometry(&self.parts, at);
            let project = (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
                .has_project();
            derive::prompt_page(&geometry, at, &self.parts.prompt, project)
        });
        let gliding = self.parts.prompt.animate_hits(now, hits_page);
        gliding | self.parts.popup.step_menu(now)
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
    use crate::search::prompt::msg::PromptKind;
    use crate::{app::tests::with_tab, search::prompt::Line};

    #[test]
    fn caret_blinks_only_where_it_is_drawn() {
        let (mut app, _events) = with_tab("blink.txt", "x");
        assert!(derive::caret_drawn(&app.parts));
        app.send(crate::chrome::setup::msg::SetupMsg::Open(0));
        assert!(!derive::caret_drawn(&app.parts));
        app.send(crate::chrome::setup::msg::SetupMsg::Close);
        app.within(
            |parts| &mut parts.prompt,
            |prompt, _| _ = prompt.replace_line(Line::new(PromptKind::Grep, String::new())),
        );
        let grepping = crate::app::tests::prompt(&app).grepping();
        assert!(grepping && !derive::caret_drawn(&app.parts));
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
