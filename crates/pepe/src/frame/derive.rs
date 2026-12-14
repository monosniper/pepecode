//! Производное: части окна из хранимой раскладки `Layout` и состояния компонентов, рисуется ли
//! курсор - чистые функции над `&Parts` (plan.md 3.9). Хранить и рассылать производное нельзя;
//! перед каждой доставкой исполнитель кладёт `geometry` в `Cx`.

use pepe_ui::keys::{Act, Context};

use crate::app::{
    Parts,
    component::{Has, Screen},
};
use crate::chrome::need::Need;
use crate::chrome::setup::Setup;
use crate::chrome::setup::settings_dialog::{ENVIRONMENT, RowAction, sections::Around};
use crate::editor::board::Board;
use crate::lang::syntax::Language;
use crate::lsp::language_servers::Servers;
use crate::paint::{self, Area, Rect};
use crate::search::prompt::msg::{PromptKind, RowTarget};
use crate::text::{Text, t};
use crate::viewers::{msg::Preview, picture_viewer::Spot, preview};
use crate::{chrome::busy::msg::BackgroundWork, frame::status::PanelHead};

/// Части окна при доставке: масштаб интерфейса, панель файлов, области текста своей и другой
/// панели, полосы вкладок, предпросмотр, заголовок; рисуется ли курсор текста.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geometry {
    pub(crate) scale: f64,
    pub(crate) panel: Rect,
    pub(crate) pane: (Rect, Option<Rect>),
    pub(crate) strips: (Rect, Option<Rect>),
    pub(crate) preview: Option<Rect>,
    pub(crate) title: Rect,
    #[expect(dead_code, reason = "курсор читает срок Blink (Т22а)")]
    pub(crate) caret_drawn: bool,
}

pub(crate) fn geometry(parts: &Parts, screen: Screen) -> Geometry {
    let (own, other) = (layout(parts, screen), other_layout(parts, screen));

    Geometry {
        scale: f64::from(scale(parts, screen)),
        panel: own.panel.into(),
        pane: (
            own.pane.into(),
            other.as_ref().map(|other| other.pane.into()),
        ),
        strips: (
            own.tabs.into(),
            other.as_ref().map(|other| other.tabs.into()),
        ),
        preview: (own.preview.width > 0).then(|| own.preview.into()),
        title: own.title.into(),
        caret_drawn: caret_drawn(parts),
    }
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
pub(crate) fn scale(parts: &Parts, screen: impl Into<Screen>) -> f32 {
    screen.into().factor as f32 * parts.layout.split().zoom
}

/// Части окна при показе панели с клавишами.
pub(crate) fn layout(parts: &Parts, screen: impl Into<Screen>) -> paint::Layout {
    let screen = screen.into();
    let (split, scale) = (parts.layout.split(), scale(parts, screen));
    let shown = parts.texts.shown();
    let blame = match parts.review.authors(shown) {
        Some(_) => split.blame_width,
        None => 0.0,
    };
    let share = if previewed(parts) { split.share } else { 0.0 };
    let layout = paint::layout(
        screen.width as usize,
        screen.height as usize,
        scale,
        split.panel,
        split.project,
        parts.panes.rows().0,
        blame,
        share,
        halves(parts),
    );
    // Таблица в предпросмотре стоит отдельным островом.
    let island = shown.is_some_and(|editor| preview::is_table(editor.buffer().path()));
    let layout = match island {
        true => layout.with_island(scale),
        false => layout,
    };
    let grepping = parts.prompt.grepping();
    let viewer = shown.is_some_and(|editor| !editor.buffer().is_supported()) && !grepping;
    match viewer {
        true => layout.with_view_bar(scale),
        false if !grepping && has_crumbs(parts, parts.panes.active()) => layout.with_crumbs(scale),
        false => layout,
    }
}

/// Части окна при показе другой панели редактора; без неё - `None`.
pub(crate) fn other_layout(parts: &Parts, screen: impl Into<Screen>) -> Option<paint::Layout> {
    let halves = halves(parts)?;
    let other = parts.panes.sides().shown_other()?;
    let screen = screen.into();
    let (split, scale) = (parts.layout.split(), scale(parts, screen));
    let layout = paint::layout(
        screen.width as usize,
        screen.height as usize,
        scale,
        split.panel,
        split.project,
        parts.panes.rows().1,
        0.0,
        0.0,
        Some(paint::PaneSplit {
            right: !halves.right,
            ..halves
        }),
    );
    let viewer = (parts.texts.at(parts.panes.get(other)))
        .is_some_and(|editor| !editor.buffer().is_supported());

    Some(match viewer {
        true => layout.with_view_bar(scale),
        false if has_crumbs(parts, other) => layout.with_crumbs(scale),
        false => layout,
    })
}

/// Две панели редактора: доля левой и раскладывается ли правая; `None` - в другой панели нет
/// открытого текста.
pub(crate) fn halves(parts: &Parts) -> Option<paint::PaneSplit> {
    let sides = parts.panes.sides();
    let other = sides.shown_other()?;
    parts.texts.at(parts.panes.get(other))?;

    Some(paint::PaneSplit {
        share: sides.share,
        right: sides.right(parts.panes.active()),
    })
}

/// Справа от редактора - предпросмотр: он включён, показан файл Markdown, таблица или SVG и нет
/// окошка поиска по проекту.
pub(crate) fn previewed(parts: &Parts) -> bool {
    let shown = parts.texts.shown();

    parts.viewers.preview_shown()
        && shown.is_some_and(|editor| preview::has(editor.buffer().path()))
        && !parts.prompt.grepping()
}

/// Масштабируемая картинка показанной вкладки: картинка во вкладке на всю область редактора,
/// SVG - в предпросмотре.
pub(crate) fn zoom_spot(parts: &Parts, screen: impl Into<Screen>) -> Option<Spot> {
    let path = parts.panes.shown()?;
    let layout = layout(parts, screen);
    let (pane, area) = (layout.pane, layout.preview);
    if let Some(view) = parts.viewers.picture(path) {
        return Some(Spot::new(
            &view.picture,
            view.zoom,
            (pane.width, pane.height),
            (0.0, 0.0),
        ));
    }
    let known = parts.viewers.previewed_of(path)?;
    let Some(Preview::Svg(svg)) = &known.preview else {
        return None;
    };
    let picture = svg.picture.as_ref().filter(|_| area.width > 0)?;
    let origin = (
        area.left as f64 - pane.left as f64,
        area.top as f64 - pane.top as f64,
    );

    Some(Spot::new(
        picture,
        known.zoom,
        (area.width, area.height),
        origin,
    ))
}

/// Подсказка о переходе для кадра: текст и курсор показанной вкладки, у которого она встаёт.
pub(crate) fn told(parts: &Parts) -> Option<(std::borrow::Cow<'static, str>, pepe_core::Cursor)> {
    let text = crate::app::component::Has::<crate::lang::nav::Nav>::part(parts)
        .nav_hint()?
        .text
        .clone();

    Some((text, parts.texts.shown()?.cursor()))
}

/// Подсказка параметров показанной вкладки для кадра: подпись, текущий параметр, номер
/// перегрузки и место, о котором ответ.
pub(crate) fn signature(
    parts: &Parts,
) -> Option<(
    String,
    Option<std::ops::Range<usize>>,
    String,
    pepe_core::Cursor,
)> {
    let file = parts.texts.shown()?.buffer().path();

    crate::app::component::Has::<crate::lang::hints::Hints>::part(parts).signature_tip(file)
}

/// У вкладки `index` хлебные крошки: текст, а готовый сервер его языка отдаёт структуру.
pub(crate) fn has_crumbs(parts: &Parts, index: usize) -> bool {
    let Some(editor) = parts.texts.at(parts.panes.get(index)) else {
        return false;
    };

    editor.buffer().is_supported()
        && language(parts, index).is_some_and(|language| servers(parts).provides_symbols(language))
}

/// Крошки вкладки `index`: имена частей структуры у её курсора от внешней; `None` - крошек нет.
pub(crate) fn crumbs(parts: &Parts, index: usize) -> Option<Vec<String>> {
    if !has_crumbs(parts, index) {
        return None;
    }
    let editor = &parts.texts[&parts.panes[index]];
    let known = crate::app::component::Has::<crate::lang::hints::Hints>::part(parts)
        .symbols(editor.buffer().path());
    let names = known.map_or_else(Vec::new, |(_, symbols)| {
        (crate::lang::hints::crumbs::path(symbols, editor.cursor()).into_iter())
            .map(|symbol| symbol.name.clone())
            .collect()
    });

    Some(names)
}

/// Язык вкладки `index`: включённый в настройках и с текстом не больше его предела.
pub(crate) fn language(parts: &Parts, index: usize) -> Option<Language> {
    let buffer = parts.texts[&parts.panes[index]].buffer();
    let language = Language::of(buffer.path())
        .filter(|language| parts.config.settings().languages[language.module()]);

    language.filter(|language| buffer.len_bytes() <= language.limit())
}

/// Рисуется ли курсор текста: показана вкладка с текстом, клавиши не у панели файлов, нет
/// экрана настроек, а под окошком поиска по проекту - только у предпросмотра с фокусом.
pub(crate) fn caret_drawn(parts: &Parts) -> bool {
    let text = (parts.texts.shown()).is_some_and(|editor| editor.buffer().is_supported());

    text && !parts.panes.browsing()
        && !setup_shown(parts)
        && (!parts.prompt.grepping() || !parts.prompt.typing())
}

/// Показан экран настроек.
pub(crate) fn setup_shown(parts: &Parts) -> bool {
    Has::<Setup>::part(parts).setup_shown()
}

/// Раздел экрана настроек для показа: номер, выбранная строка и верх колонки; раздел
/// "Окружение" выбирает строку и листает у `Need`.
pub(crate) fn setup_place(parts: &Parts) -> Option<(usize, usize, f64)> {
    let setup = Has::<Setup>::part(parts);
    let (section, row) = setup.setup_place()?;

    Some(match section {
        ENVIRONMENT => {
            let (row, top) = Has::<Need>::part(parts).section();
            (section, row, top)
        }
        _ => (section, row, setup.setup_top()),
    })
}

/// Счётчик окошка поиска в файле: номер выделенного вхождения (от нуля) и число вхождений.
pub(crate) fn find_counter(parts: &Parts) -> (Option<usize>, usize) {
    let found = parts.search.found();
    let start = (parts.texts.shown()).and_then(|editor| editor.selection());
    let at = start.and_then(|(start, _)| {
        let at = (start.line, start.column);

        (found.binary_search_by_key(&at, |&(line, column, _)| (line, column))).ok()
    });

    (at, found.len())
}

/// Область текста панели, в которой показана вкладка `tab`, и масштаб; `None` - окна нет или
/// вкладка не показана.
pub(crate) fn sheet(parts: &Parts, screen: Option<Screen>, tab: usize) -> Option<(Area, f32)> {
    let screen = screen?;
    let area = match tab == parts.panes.active() {
        true => layout(parts, screen).pane,
        false if parts.panes.sides().shown_other() == Some(tab) => {
            other_layout(parts, screen)?.pane
        }
        false => return None,
    };

    Some((area, scale(parts, screen)))
}

/// Область текста панели с клавишами.
pub(crate) fn pane(parts: &Parts, screen: impl Into<Screen>) -> Area {
    layout(parts, screen).pane
}

/// Высота области текста в пикселях, включая неполную нижнюю строку: по ней можно кликнуть, и
/// автопрокрутка с неё не начинается.
pub(crate) fn text_height(parts: &Parts, screen: impl Into<Screen>) -> f64 {
    layout(parts, screen).pane.height as f64
}

/// Переносятся ли строки показанного текста: сводка тестов клавиш.
#[cfg(test)]
pub(crate) fn wrapped(parts: &Parts) -> bool {
    let wrap = parts.config.settings().wrap;
    (parts.panes.shown()).is_some_and(|path| parts.texts.wraps(path, wrap))
}

/// Сработает ли действие `act` в контексте `context` сейчас - только для вида (серый пункт
/// меню); выбор уходит всегда, отказывает владелец. Буфер обмена занят чтением - копия,
/// вырезание и вставка текста не сработают.
pub(crate) fn available(parts: &Parts, act: Act, context: Context) -> bool {
    let busy = Has::<Board>::part(parts).busy();
    match act {
        Act::EditCut | Act::EditCopy | Act::EditPaste => context != Context::Editor || !busy,
        _ => true,
    }
}

/// Пункты открытого меню действий, которые сейчас не сработают (`available`), по видимым
/// строкам.
pub(crate) fn menu_off(parts: &Parts) -> Vec<bool> {
    let Some(menu) = parts.popup.menu() else {
        return Vec::new();
    };
    let crate::chrome::popup::menu::Kind::Acts { acts, context } = &menu.kind else {
        return Vec::new();
    };
    let on = |row: usize| {
        acts.get(row)
            .is_some_and(|&act| available(parts, act, *context))
    };

    menu.origin.iter().map(|&row| !on(row)).collect()
}

/// Высота строки кода в пикселях; окна ещё нет - 20.
/// Точка редактора под местом `cursor` показанного текста (якорь всплывающего у курсора):
/// левый край ячейки места, низ его строки; `None` - окна или показанного текста нет.
pub(crate) fn spot(
    parts: &Parts,
    screen: Option<Screen>,
    painter: &mut paint::Painter,
    cursor: pepe_core::Cursor,
) -> Option<(f64, f64)> {
    let (screen, editor) = (screen?, parts.texts.shown()?);
    let scale = scale(parts, screen);
    let column = editor.row_column(cursor) as f64 - editor.left();
    let cell = f64::from(painter.cell_width(scale));
    let x = f64::from(painter.gutter(editor, scale)) + column * cell;
    let y = (editor.row_at(cursor) as f64 - editor.top() + 1.0) * paint::line_height(scale) as f64;

    Some((x, y))
}

pub(crate) fn line_px(parts: &Parts, screen: Option<Screen>) -> f64 {
    screen.map_or(20.0, |screen| {
        paint::line_height(scale(parts, screen)) as f64
    })
}

/// Ширина левой панели редактора при масштабе 1 - для подписи у границы.
pub(crate) fn left_pane_width(parts: &Parts, screen: Screen) -> Option<usize> {
    let layout = layout(parts, screen);
    let left = match layout.own.left < layout.other.left {
        true => layout.own,
        false => other_layout(parts, screen)?.own,
    };

    Some((left.width as f32 / scale(parts, screen)).round() as usize)
}

/// Строк списка окошка поиска по проекту: оно посреди области текста панели с клавишами.
pub(crate) fn finder_page(geometry: &Geometry) -> usize {
    paint::grep_rows(geometry.scale as f32, geometry.pane.0.height)
}

/// Строк списка окошка строки ввода: поиска файла посреди области текста панели с клавишами
/// или веток (`branches`) под заголовком окна `screen`; `count` - строк в списке.
pub(crate) fn hits_page(
    geometry: &Geometry,
    screen: Screen,
    branches: bool,
    count: usize,
) -> usize {
    let scale = geometry.scale as f32;
    match branches {
        true => {
            let height = (screen.height as usize).saturating_sub(geometry.title.height);
            paint::branches_rows(scale, height, count)
        }
        false => paint::files_rows(scale, geometry.pane.0.height, usize::MAX),
    }
}

/// Строк списка строки ввода `prompt`: в окошке поиска файла, веток или в панели файлов
/// (`project` - открыт проект: у панели шапка).
pub(crate) fn prompt_page(
    geometry: &Geometry,
    screen: Screen,
    prompt: &crate::search::prompt::Prompt,
    project: bool,
) -> usize {
    let branches = prompt.branch_popup();
    match prompt.listing_modal() || branches {
        true => hits_page(geometry, screen, branches, prompt.hits().len()),
        false => tree_page(geometry, project).floor().max(1.0) as usize,
    }
}

/// Строк дерева в панели файлов: её высота без шапки (`head` - она есть) и подвала.
pub(crate) fn tree_page(geometry: &Geometry, head: bool) -> f64 {
    let scale = geometry.scale as f32;
    let footer = paint::footer_height(scale);
    let taken = footer + if head { footer } else { 0 };

    paint::tree_page(geometry.panel.height.saturating_sub(taken), scale)
}

/// Строки окошка веток: подпись и у ветки - текущая ли она (при переходе на ветку).
pub(crate) fn branch_lines(parts: &Parts) -> Vec<(String, Option<bool>)> {
    let checkout = parts.prompt.asking(&[PromptKind::Checkout]);

    (parts.prompt.hits().iter())
        .map(|hit| match &hit.aim {
            RowTarget::Branch { name, remote } => {
                let current = checkout && !remote && *name == parts.review.head();
                (hit.label.clone(), Some(current))
            }
            _ => (hit.label.clone(), None),
        })
        .collect()
}

/// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
/// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта шапки
/// нет.
pub(crate) fn panel_head(parts: &Parts) -> PanelHead {
    if !parts.files.has_project() {
        return PanelHead::default();
    }
    let files = (t(Text::Files).to_owned(), None);
    let reviewed = parts.review.label().is_some() && parts.review.base().is_some();
    let second = match reviewed {
        true => (
            t(Text::Changes).to_owned(),
            Some(parts.review.reviewed_files()),
        ),
        false => (t(Text::List).to_owned(), Some(parts.prompt.hits().len())),
    };
    let listing = parts.prompt.listing();
    let segments = match reviewed || listing {
        true => vec![files, second],
        false => vec![files],
    };

    PanelHead {
        segments,
        on: usize::from(listing),
        add: !reviewed && !listing,
    }
}

/// Идущая фоновая работа для строки статуса: подпись, проценты индексации и кадр знака.
pub(crate) fn job(parts: &Parts) -> Option<(String, Option<u64>, usize)> {
    let (work, _) = Has::<crate::chrome::busy::Busy>::part(parts).shown()?;
    let indexing = matches!(work, BackgroundWork::Indexing | BackgroundWork::Referencing);
    let percent = servers(parts).indexed().filter(|_| indexing);
    let turn = (Has::<crate::chrome::busy::Busy>::part(parts).spinner_frame())
        .map_or(0, |(frame, _)| frame);

    Some((work.label().to_owned(), percent, turn))
}

/// Языковые серверы - для чтения.
fn servers(parts: &Parts) -> &Servers {
    Has::<Servers>::part(parts)
}

/// Строки раздела `section` экрана настроек для показа (C21 шаг 19): значения из настроек,
/// подписи клавиш `keys`, состояние серверов, набранное в поле узла GitLab; раздел "Окружение" -
/// итог проверки у `Need`.
pub(crate) fn setup_rows(
    parts: &Parts,
    keys: &paint::Painter,
    section: usize,
) -> Vec<paint::Field<RowAction>> {
    if section == ENVIRONMENT {
        return Has::<Need>::part(parts).rows();
    }
    let typed = (parts.prompt.line()).filter(|prompt| prompt.ask == PromptKind::Gitlab);
    let around = Around {
        keys: &|act| keys.key(act).to_owned(),
        lsp: Some(servers(parts)),
        typed_gitlab: typed.map(|prompt| prompt.field.text.as_str()),
    };

    Has::<Setup>::part(parts).setup_rows(section, parts.config.settings(), &around)
}
