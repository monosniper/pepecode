//! Отрисовка окна целиком: данные кадра, затем слои по порядку - фон и рамка, редакторы,
//! вкладки, панель файлов и строка статуса, края и полосы просмотра, подсказки, окошки.

use std::{num::NonZeroU32, ops::Range, sync::Arc};

use super::OtherPane;
use crate::{
    app::component::Has,
    app::screen,
    app::{App, Outcome},
    chrome::popup::modal,
    frame::derive::{layout, scale},
    frame::status,
    lang::{diag::Diag, hints::Hints},
    paint::{self, Canvas, Painter},
    viewers::pdf_viewer::Frame,
};

mod bars;
mod over;
mod pane;
mod scene;

/// Кадр, в который рисуют слои: пиксели, ширина их строки, масштаб и раскладка окна.
struct Sheet<'f> {
    pixels: Pixels<'f>,
    scale: f32,
    /// Высота строки кода: меню над кодировкой встаёт на неё выше строки статуса.
    line: f64,
    layout: paint::Layout,
    window: paint::Area,
    maximized: bool,
}

/// Пиксели кадра и ширина их строки.
struct Pixels<'f> {
    frame: &'f mut [u32],
    stride: usize,
}

impl Pixels<'_> {
    fn canvas(&mut self, area: paint::Area) -> Canvas<'_> {
        Canvas::new(self.frame, self.stride, area)
    }
}

/// Владельцы, которых слои только читают.
struct ReadOnlyOwners<'a> {
    texts: &'a crate::editor::Texts,
    panes: &'a crate::editor::Panes,
    /// Тексты вкладок по порядку.
    tabs: Vec<&'a pepe_core::Editor>,
    /// Файлы с замечаниями для отметок в дереве.
    flagged: Arc<Vec<(std::path::PathBuf, bool)>>,
    /// Подсказка у слова под указателем и текст замечаний под ним.
    info: Option<crate::lang::hints::msg::Info>,
    tip: Option<crate::lang::diag::problems::Tip>,
    file_ops: crate::files::file_ops::view::TreeView,
    disk: &'a crate::files::disk::Disk,
    session: &'a crate::session::state::Session,
    prompt: &'a crate::search::prompt::Prompt,
    search: &'a crate::search::Search,
    files: &'a crate::files::Files,
    review: &'a crate::vcs::Vcs,
    caret: bool,
}

/// Собранное до отрисовки: всё, что слои берут не у владельцев, а у `App`.
struct Scene {
    animating: bool,
    bar: u32,
    drop_zone: Option<paint::Area>,
    branch_view: Option<Branches>,
    drop_row: Option<usize>,
    tree_ghost: Option<(String, usize)>,
    other_parts: Option<(paint::Layout, usize)>,
    other: Option<OtherPane>,
    own: Range<usize>,
    other_span: Range<usize>,
    grip: Option<(bool, paint::BorderDrag)>,
    grip_tip: Option<GripTip>,
    status: status::StatusLine,
    welcome: bool,
    status_input: bool,
    setup: Option<Setup>,
    steps: Option<(usize, Vec<(String, String)>)>,
    head: status::PanelHead,
    authors: Option<Arc<crate::vcs::git::Blames>>,
    pdf_frame: Option<Frame>,
    animated: Option<(std::path::PathBuf, usize, std::time::Instant)>,
    heading: (String, String),
    info_at: Option<(f64, f64)>,
    nav_hint: Option<(std::borrow::Cow<'static, str>, (f64, f64))>,
    signature: Option<crate::lang::hints::signature::Tip>,
    question: Option<modal::View>,
    window_modal: Option<modal::View>,
    grepping: bool,
    modal: bool,
    /// Вкладка под окошком поиска по проекту.
    from: Option<usize>,
    counter: (Option<usize>, usize),
    shown_decor: paint::TextDecorations,
    other_pane_decor: paint::TextDecorations,
    notice: Option<paint::Notice>,
    pill: Option<String>,
    bar_texts: Option<crate::viewers::BarTexts>,
    chosen: Option<(paint::MarkdownSpot, paint::MarkdownSpot)>,
    /// Хлебные крошки показанной вкладки.
    crumbs: Option<Vec<String>>,
    /// Серые строки открытого меню действий.
    menu_off: Vec<bool>,
    /// Точка места текста, у которого встаёт меню (`Anchor::Text`).
    menu_at: Option<(f64, f64)>,
}

/// Окошко веток: левый край кнопки ветки и строки списка.
type Branches = (f32, Vec<(String, Option<bool>)>);
/// Подпись у границы: ширина и подсказка.
type GripTip = (String, String);
/// Экран настроек для кадра.
struct Setup {
    section: usize,
    row: usize,
    rows: Vec<paint::Field<crate::chrome::setup::settings_dialog::RowAction>>,
    /// Путь файла настроек.
    file: String,
    /// Вид вкладки "Клавиши", когда показана она.
    keys: Option<paint::KeysView>,
    /// Верх колонки раздела.
    top: f32,
    /// Сдвиг экрана от места посреди окна.
    shift: (f32, f32),
}

impl App {
    /// Рисует кадр в окно, а с `memory` - в память.
    pub(super) fn compose(&mut self, memory: Option<&mut Vec<u32>>) -> Outcome {
        let Some(screen) = screen(&self.surface) else {
            return Ok(());
        };
        let scene = self.scene(screen);
        let line = crate::frame::derive::line_px(&self.parts, Some(screen));
        let (maximized, scale, layout) = (
            screen.maximized,
            scale(&self.parts, screen),
            layout(&self.parts, screen),
        );
        let (Some(width), Some(height)) = (
            NonZeroU32::new(screen.width),
            NonZeroU32::new(screen.height),
        ) else {
            return Ok(());
        };
        let stride = screen.width as usize;
        let (diag, hints) = (
            Has::<Diag>::part(&self.parts),
            Has::<Hints>::part(&self.parts),
        );
        let (flagged, info, tip) = (
            diag.flagged(),
            hints.hint_info().cloned(),
            diag.problem_tip().cloned(),
        );
        let file_ops = Has::<crate::files::file_ops::FileOps>::part(&self.parts).tree_view();
        let App {
            painter,
            surface,
            parts:
                crate::app::Parts {
                    texts,
                    panes,
                    viewers,
                    disk,
                    session,
                    popup,
                    config,
                    prompt,
                    search,
                    files,
                    review,
                    mouse,
                    blink,
                    ..
                },
            ..
        } = self;
        let mut buffer = None;
        let frame: &mut [u32] = match (memory, surface) {
            (Some(memory), _) => {
                memory.clear();
                memory.resize(stride * screen.height as usize, 0);
                memory
            }
            (None, Some(surface)) => {
                surface.resize(width, height)?;
                // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно
                // недоступно.
                surface.window().pre_present_notify();
                buffer.insert(surface.buffer_mut()?)
            }
            (None, None) => return Ok(()),
        };
        let window = paint::Area {
            left: 0,
            top: 0,
            width: stride,
            height: screen.height as usize,
        };
        let mut sheet = Sheet {
            pixels: Pixels { frame, stride },
            scale,
            line,
            layout,
            window,
            maximized,
        };
        let parts = ReadOnlyOwners {
            texts,
            panes,
            tabs: texts.ordered(panes.tabs()),
            flagged,
            info,
            tip,
            file_ops,
            disk,
            session,
            prompt,
            search,
            files,
            review,
            caret: blink.visible(),
        };
        backdrop(painter, &mut sheet, &parts);
        let folders = config.settings().changed_folders;
        painter.names(files.tree().root(), review.statuses(), folders);
        pane::editor(painter, &mut sheet, (&scene, &parts), (viewers, popup));
        pane::preview(painter, &mut sheet, &scene, (&parts, viewers));
        bars::tabs(painter, &mut sheet, (&scene, &parts), (viewers, mouse));
        bars::panel(painter, &mut sheet, &scene, &parts);
        bars::edges(painter, &mut sheet, &scene);
        let due = over::hints(painter, &mut sheet, &scene);
        mouse.tip_due_by(due);
        over::modals(painter, &mut sheet, (&scene, &parts), (popup, mouse));
        if let Some(buffer) = buffer {
            buffer.present()?;
        }
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        let moving = self.parts.texts.gliding();
        if moving || scene.animating || (1..255).contains(&scene.bar) {
            self.redraw();
        }

        Ok(())
    }
}

/// Фон и рамка: карта попаданий кадра начинается с частей окна, поверх них - элементы по
/// ходу отрисовки.
fn backdrop(painter: &mut Painter, sheet: &mut Sheet, parts: &ReadOnlyOwners) {
    painter.begin();
    let (scale, maximized, window) = (sheet.scale, sheet.maximized, sheet.window);
    let layout = &sheet.layout;
    let mut whole = sheet.pixels.canvas(window);
    painter.regions(&mut whole, scale, layout, maximized);
    painter.flagged(Arc::clone(&parts.flagged));
}
