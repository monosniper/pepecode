use std::{path::Path, sync::Arc};

use pepe_lib::popup::shortcut_hint;
use pepe_ui::{
    draw::{
        self, PixelRect, UiStyle,
        parts::{
            ButtonKind, Check, Focus, ModalDialog, ModalFile, POPUP_ROWS, PopupKind, PopupLayout,
            PopupRow, PopupView, RowAside, RowIcon, popup_page,
        },
    },
    text::t,
};

use super::{
    menu::USAGE_KINDS,
    msg::{Anchor, Item, ItemIcon, QuestionAside, QuestionRow},
};
use crate::{
    exec::{
        SinglePublisher, TrackingReader, ViewReader, ViewType,
        view::{AreaId, ClampedPosition, MoveAnimationXY, PlaceView, Rect, Window},
    },
    panes::view::text_area,
    texts::view::{PositionOnScreen, text_position},
};

/// Окошко, которое задаёт вопрос.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogView {
    pub title: String,
    pub name: String,
    pub text: String,
    /// Строки с флажками: имя, директория, стоит ли флажок.
    pub checks: Vec<(String, String, bool)>,
    /// Сведения у правого края этих строк и приглушено ли имя, по их порядку.
    pub check_asides: Vec<(String, bool)>,
    /// Файлы и прочие строки, которые только показывают.
    pub files: Vec<QuestionRow>,
    /// Верхняя видимая строка с флажком или файл.
    pub first_row: usize,
    /// Подсказка под строками с флажками.
    pub note: String,
    pub buttons: Vec<(String, ButtonKind)>,
    /// Кнопка или строка, выбранная клавишами.
    pub focus: Focus,
    pub width: f32,
    pub warning: bool,
    /// Есть ли крестик.
    pub close: bool,
    /// Насколько окошко сдвинуто от середины окна.
    pub shift: (f32, f32),
}

impl DialogView {
    /// Сколько строк в списке окошка.
    pub(super) fn row_count(&self) -> usize {
        self.checks.len().max(self.files.len())
    }

    /// Листается ли список окошка: файлы - всегда, строки с флажками - когда видны не
    /// все, а только `page`.
    pub(super) fn is_scrollable(&self, page: usize) -> bool {
        !self.files.is_empty() || self.checks.len() > page
    }

    pub(super) fn with<R>(&self, callback: impl FnOnce(&ModalDialog) -> R) -> R {
        let asides = self
            .check_asides
            .iter()
            .map(|(text, is_muted)| (&text[..], *is_muted));
        let asides = asides.chain(std::iter::repeat(("", false)));
        let checks = self.checks.iter().zip(asides);
        let checks = checks.map(|((name, dir, is_checked), (aside, is_muted))| Check {
            name,
            dir,
            is_checked: *is_checked,
            aside,
            is_muted,
        });
        let checks: Vec<Check> = checks.collect();
        let files = self.files.iter().map(|row| ModalFile {
            icon: row.icon,
            name: &row.name,
            dir: &row.detail,
            aside: match &row.aside {
                QuestionAside::Text(text) => RowAside::Text(text),
                QuestionAside::Count(count) => RowAside::Count(*count),
                QuestionAside::Lines(added, deleted) => RowAside::Lines(*added, *deleted),
            },
        });
        let files: Vec<ModalFile> = files.collect();
        let buttons = self.buttons.iter().map(|(label, kind)| (&label[..], *kind));
        let buttons: Vec<(&str, ButtonKind)> = buttons.collect();

        callback(&ModalDialog {
            width: self.width,
            warning: self.warning,
            title: &self.title,
            close: self.close,
            name: &self.name,
            text: &self.text,
            checks: &checks,
            files: &files,
            first_row: self.first_row,
            note: &self.note,
            buttons: &buttons,
            focus: self.focus,
            shift: self.shift,
        })
    }
}

/// Видимая строка меню: её номер среди всех строк и буквы, которые совпали с набранным, - в самом
/// тексте и в подписи.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleItem {
    pub item: usize,
    pub marks: (Vec<usize>, Vec<usize>),
}

/// Открытое меню.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenuView {
    pub items: Arc<[Item]>,
    pub visible_items: Arc<[VisibleItem]>,
    /// Какие видимые строки сейчас нельзя выполнить.
    pub disabled: Vec<bool>,
    /// Номер видимой строки, выбранной клавишами.
    pub selected: usize,
    /// Верх видимой части в строках, без учёта плавной прокрутки.
    pub top: f64,
    pub two_line_rows: bool,
    /// Набранный текст: видны строки, которые с ним совпали.
    pub typed_text: String,
    pub places: Option<LocationsView>,
}

/// Шапка списка мест и счётчик в ней.
#[derive(Clone, Debug, PartialEq)]
pub struct LocationsView {
    pub title: String,
    pub name: String,
    pub counter: String,
    pub hidden_kinds: Option<u8>,
}

/// Список в своём окошке: меню или дополнение. Место для него находит `place_list`, а раскладывает
/// его `lay_list`.
pub(crate) trait PopupContent {
    /// Строит список с углом в точке `at.0`, прокрученный до `at.1`, и передаёт его в `callback`.
    fn with<R>(
        &self,
        at: ((f64, f64), f64),
        style: &UiStyle,
        callback: impl FnOnce(&PopupView) -> R,
    ) -> R;
}

impl PopupContent for OpenMenuView {
    fn with<R>(
        &self,
        at: ((f64, f64), f64),
        style: &UiStyle,
        callback: impl FnOnce(&PopupView) -> R,
    ) -> R {
        OpenMenuView::with(self, at, style, callback)
    }
}

impl OpenMenuView {
    /// Серая ли строка `item`.
    pub(super) fn is_disabled(&self, item: usize) -> bool {
        let mut rows = self.visible_items.iter().zip(&self.disabled);

        rows.any(|(visible_item, &is_disabled)| is_disabled && visible_item.item == item)
    }

    /// Тексты видимых строк.
    pub fn texts(&self) -> Vec<&str> {
        let text = |visible_item: &VisibleItem| &self.items[visible_item.item].text[..];

        self.visible_items.iter().map(text).collect()
    }

    /// Строит список с углом в точке `at`, прокрученный до `scrolled`, и передаёт его в `callback`.
    pub(super) fn with<R>(
        &self,
        (at, scroll_offset): ((f64, f64), f64),
        style: &UiStyle,
        callback: impl FnOnce(&PopupView) -> R,
    ) -> R {
        let rows: Vec<PopupRow> = (self.visible_items.iter().enumerate())
            .map(|(row, visible_item)| {
                let item = &self.items[visible_item.item];

                PopupRow {
                    text: &item.text,
                    sub: &item.detail,
                    is_tall: item.is_tall,
                    key: item.key.map_or("", |action| {
                        shortcut_hint(action, |action| style.keys.get(action))
                    }),
                    marks: (&visible_item.marks.0, &visible_item.marks.1),
                    icon: row_icon(item),
                    code: item
                        .code
                        .as_ref()
                        .map(|code| (&code.spans[..], code.match_range)),
                    forget: item.removable,
                    disabled: self.disabled.get(row).copied().unwrap_or_default(),
                }
            })
            .collect();
        let hidden_kinds = self.places.as_ref().and_then(|places| places.hidden_kinds);
        let filters: Vec<_> = hidden_kinds.map_or(Vec::new(), |hidden_kinds| {
            let usages = USAGE_KINDS.iter().enumerate();

            usages
                .map(|(bit, &(icon, tip))| (icon, t(tip), hidden_kinds & 1 << bit != 0))
                .collect()
        });
        let kind = match &self.places {
            Some(places) => PopupKind::Locations {
                title: &places.title,
                name: &places.name,
                typed_text: &self.typed_text,
                counter: &places.counter,
                filters: &filters,
                is_wide: self.items.iter().any(|item| item.code.is_some()),
            },
            None => PopupKind::Menu {
                is_tall: self.two_line_rows,
                tall_rows: rows.iter().filter(|row| row.is_tall).count(),
            },
        };

        callback(&PopupView {
            at,
            scroll_offset,
            rows: &rows,
            selected: self.selected,
            kind,
        })
    }
}

fn row_icon(item: &Item) -> RowIcon<'_> {
    use pepe_ui::draw::Icon;

    match (&item.location, item.icon) {
        (Some((file, _)), _) => {
            let name = Path::file_name(file).and_then(|name| name.to_str());

            RowIcon::File(name.unwrap_or_default())
        }
        (None, None) => RowIcon::None,
        (None, Some(ItemIcon::Folder)) => RowIcon::Icon(Icon::Folder),
        (None, Some(ItemIcon::FolderOpen)) => RowIcon::Icon(Icon::FolderOpen),
        (None, Some(ItemIcon::Check)) => RowIcon::Icon(Icon::Check),
        (None, Some(ItemIcon::Search)) => RowIcon::Icon(Icon::Search),
        (None, Some(ItemIcon::Action(icon))) => RowIcon::Icon(icon),
        (None, Some(ItemIcon::Fix)) => RowIcon::Warning(Icon::Bulb),
    }
}

pub struct Dialog;

impl ViewType for Dialog {
    type Publisher = SinglePublisher<super::Popup>;
    type Id = AreaId;
    type Value = DialogView;
}

pub struct OpenMenu;

impl ViewType for OpenMenu {
    type Publisher = SinglePublisher<super::Popup>;
    type Id = ();
    type Value = OpenMenuView;
}

/// Прямоугольник всего окна.
pub(super) fn window(views: &ViewReader) -> PixelRect {
    let view = views.read::<Window>(&());
    let rect = view.map_or(Rect::default(), |view| {
        Rect::new(0.0, 0.0, view.width, view.height)
    });

    rect.area()
}

pub(super) fn offset_rect(rect: draw::Rect, (x, y): (f64, f64)) -> Rect {
    let (left, top) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(x + left, y + top, f64::from(rect.width), rect.height as f64)
}

/// Область, за которую список не выходит: область текста или та, над которой его открыли, а иначе
/// всё окно.
fn available_area(anchor: &Anchor, views: &ViewReader) -> Option<PixelRect> {
    match anchor {
        Anchor::Point(_) => Some(window(views)),
        Anchor::Area(area, _) => Some(views.place(area)?.1.rect.area()),
        Anchor::Text(path, _) => {
            let (_, place) = views.place(&text_area(path.clone()))?;

            Some(place.rect.area())
        }
    }
}

/// Сколько строк списка вида `kind` у якоря `anchor` видно сразу.
pub(crate) fn page_at(anchor: &Anchor, kind: PopupKind, views: &ViewReader) -> usize {
    available_area(anchor, views).map_or(POPUP_ROWS, |area| {
        popup_page(views.style(), kind, area.height)
    })
}

/// Место списка `content` у якоря `anchor`. Список у места текста стоит под ним и сдвигается вместе
/// с текстом; если этого места не видно, он встаёт у края текста.
pub(crate) fn place_list(
    anchor: &Anchor,
    content: &impl PopupContent,
    views: &mut TrackingReader,
) -> PlaceView {
    let (point, animation) = match anchor {
        Anchor::Point(at) => {
            views.read::<Window>(&());
            (*at, MoveAnimationXY::default())
        }
        Anchor::Area(area, at) => {
            views.place(area);
            (*at, MoveAnimationXY::default())
        }
        Anchor::Text(path, at) => match text_position(path, *at, views) {
            Some(PositionOnScreen::Visible(at, animation)) => (at, animation),
            Some(PositionOnScreen::OutOfView(at)) => (at, MoveAnimationXY::default()),
            None => return PlaceView::default(),
        },
    };
    let Some(available) = available_area(anchor, &views.views()) else {
        return PlaceView::default();
    };
    let (style, fonts) = (views.style(), views.fonts());
    let origin = (available.left as f64, available.top as f64);
    let point = (point.x - origin.0, point.y - origin.1);
    let layout = content.with((point, 0.0), style, |list| {
        PopupLayout::new((style, fonts), list, available)
    });

    let mut rect = offset_rect(layout.rect, origin);
    rect.y += point.1.fract();
    let max_left = (origin.0 + available.width as f64 - rect.width).max(origin.0);

    PlaceView {
        animation,
        clamp: Some(ClampedPosition {
            left: origin.0 + point.0,
            within: (origin.0, max_left),
        }),
        ..rect.into()
    }
}

/// Раскладывает список `content`, прокрученный до `scrolled`, на его месте `rect` в окне и передаёт
/// раскладку в `callback`.
pub(crate) fn lay_list<R>(
    (anchor, content): (&Anchor, &impl PopupContent),
    (rect, scrolled): (Rect, f64),
    (style, views): (&UiStyle, &ViewReader),
    callback: impl FnOnce(&pepe_ui::draw::parts::PopupView, PopupLayout, PixelRect) -> R,
) -> Option<R> {
    let available = available_area(anchor, views)?;
    let at = (
        rect.x - available.left as f64,
        rect.y - available.top as f64,
    );

    Some(content.with((at, scrolled), style, |list| {
        let mut layout = PopupLayout::new((style, views.fonts()), list, available);
        layout.rect.left = at.0 as f32;
        layout.rect.top = (at.1 - 0.5).ceil() as i32;

        callback(list, layout, available)
    }))
}
