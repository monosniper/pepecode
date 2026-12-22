use std::{path::Path, sync::Arc};

use pepe_ui::draw::{
    self, PixelRect, UiStyle,
    parts::{
        ButtonKind, Check, Focus, ModalDialog, PopupKind, PopupLayout, PopupRow, PopupView, RowIcon,
    },
};

use super::{
    menu::USAGE_KINDS,
    msg::{Anchor, Item, ItemIcon},
};
use crate::{
    exec::{
        SinglePublisher, TrackingReader, ViewReader, ViewType,
        view::{AreaId, ClampedPosition, MoveAnimationXY, PlaceView, Rect, Window},
    },
    panes::view::text_area,
    texts::view::{PositionOnScreen, text_position},
};

/// Окошко вопроса.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogView {
    pub title: String,
    pub name: String,
    pub text: String,
    /// Имя, папка, флажок.
    pub checks: Vec<(String, String, bool)>,
    /// Подпись под строками.
    pub note: String,
    pub buttons: Vec<(String, ButtonKind)>,
    /// Выбранное клавишами.
    pub focus: Focus,
    pub width: f32,
    pub warning: bool,
    /// Есть крестик.
    pub close: bool,
    /// Сдвиг от места посреди окна.
    pub shift: (f32, f32),
}

impl DialogView {
    pub(super) fn with<R>(&self, using: impl FnOnce(&ModalDialog) -> R) -> R {
        let check = |(name, dir, on)| Check { name, dir, on };
        let checks = self
            .checks
            .iter()
            .map(|(name, dir, on)| (&name[..], &dir[..], *on));
        let checks: Vec<Check> = checks.map(check).collect();
        let buttons = self.buttons.iter().map(|(label, role)| (&label[..], *role));
        let buttons: Vec<(&str, ButtonKind)> = buttons.collect();

        using(&ModalDialog {
            width: self.width,
            warning: self.warning,
            title: &self.title,
            close: self.close,
            name: &self.name,
            text: &self.text,
            checks: &checks,
            note: &self.note,
            buttons: &buttons,
            focus: self.focus,
            shift: self.shift,
        })
    }
}

/// Видимая строка меню: номер среди всех и совпавшие с набранным буквы текста и второй части.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleItem {
    pub item: usize,
    pub marks: (Vec<usize>, Vec<usize>),
}

/// Меню.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenuView {
    pub items: Arc<[Item]>,
    pub visible_items: Arc<[VisibleItem]>,
    /// Видимые строки, которые сейчас не сработают.
    pub disabled: Vec<bool>,
    /// Выбранная клавишами видимая строка.
    pub selected: usize,
    /// Верх видимого в строках, без плавной прокрутки.
    pub top: f64,
    pub two_line_rows: bool,
    /// Набранное.
    pub typed: String,
    pub places: Option<LocationsView>,
}

/// Шапка и счётчик списка мест.
#[derive(Clone, Debug, PartialEq)]
pub struct LocationsView {
    pub title: String,
    pub name: String,
    pub counter: String,
    pub hidden: Option<u8>,
}

/// Список в своём окошке: меню и дополнение; место ему - `place_list`, раскладка - `lay_list`.
pub(crate) trait PopupContent {
    /// Список у точки `at` с нарисованным верхом `scrolled`.
    fn with<R>(
        &self,
        at: ((f64, f64), f64),
        style: &UiStyle,
        using: impl FnOnce(&PopupView) -> R,
    ) -> R;
}

impl PopupContent for OpenMenuView {
    fn with<R>(
        &self,
        at: ((f64, f64), f64),
        style: &UiStyle,
        using: impl FnOnce(&PopupView) -> R,
    ) -> R {
        OpenMenuView::with(self, at, style, using)
    }
}

impl OpenMenuView {
    /// Строка `item` серая.
    pub(super) fn is_disabled(&self, item: usize) -> bool {
        let mut rows = self.visible_items.iter().zip(&self.disabled);

        rows.any(|(shown, &off)| off && shown.item == item)
    }

    /// Подписи видимых строк.
    pub fn texts(&self) -> Vec<&str> {
        let text = |shown: &VisibleItem| &self.items[shown.item].text[..];

        self.visible_items.iter().map(text).collect()
    }

    /// Список у точки `at` с нарисованным верхом `scrolled`.
    pub(super) fn with<R>(
        &self,
        (at, scrolled): ((f64, f64), f64),
        style: &UiStyle,
        using: impl FnOnce(&PopupView) -> R,
    ) -> R {
        let rows: Vec<PopupRow> = (self.visible_items.iter().enumerate())
            .map(|(row, shown)| {
                let item = &self.items[shown.item];

                PopupRow {
                    text: &item.text,
                    sub: &item.detail,
                    key: item.key.map_or("", |act| style.keys.get(act)),
                    marks: (&shown.marks.0, &shown.marks.1),
                    icon: row_icon(item),
                    code: item.code.as_ref().map(|code| (&code.spans[..], code.found)),
                    forget: item.removable,
                    disabled: self.disabled.get(row).copied().unwrap_or_default(),
                }
            })
            .collect();
        let hidden = self.places.as_ref().and_then(|places| places.hidden);
        let filters: Vec<_> = hidden.map_or(Vec::new(), |hidden| {
            let usages = USAGE_KINDS.iter().enumerate();

            usages
                .map(|(bit, &(icon, tip))| (icon, tip, hidden & 1 << bit != 0))
                .collect()
        });
        let kind = match &self.places {
            Some(places) => PopupKind::Locations {
                title: &places.title,
                name: &places.name,
                typed: &self.typed,
                counter: &places.counter,
                filters: &filters,
                wide: self.items.iter().any(|item| item.code.is_some()),
            },
            None => PopupKind::Menu {
                tall: self.two_line_rows,
            },
        };

        using(&PopupView {
            at,
            scrolled,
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

/// Окно целиком.
pub(super) fn window(views: &ViewReader) -> PixelRect {
    let window = views.read::<Window>(&());

    let window = window.map_or(Rect::default(), |it| {
        Rect::new(0.0, 0.0, it.width, it.height)
    });

    window.area()
}

pub(super) fn offset_rect(rect: draw::Rect, (x, y): (f64, f64)) -> Rect {
    let (left, top) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(x + left, y + top, f64::from(rect.width), rect.height as f64)
}

/// Область, в которой стоит меню: у места текста - его, над областью - её, иначе всё окно.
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

/// Место списка `view` у якоря `anchor`: под своим местом текста и сдвигается с ним; место вне
/// текста - у края текста.
pub(crate) fn place_list(
    anchor: &Anchor,
    view: &impl PopupContent,
    views: &mut TrackingReader,
) -> PlaceView {
    let (at, slide) = match anchor {
        Anchor::Point(at) => {
            views.read::<Window>(&());
            (*at, MoveAnimationXY::default())
        }
        Anchor::Area(area, at) => {
            views.place(area);
            (*at, MoveAnimationXY::default())
        }
        Anchor::Text(path, at) => match text_position(path, *at, views) {
            Some(PositionOnScreen::Visible(at, slide)) => (at, slide),
            Some(PositionOnScreen::OutOfView(at)) => (at, MoveAnimationXY::default()),
            None => return PlaceView::default(),
        },
    };
    let Some(room) = available_area(anchor, &views.views()) else {
        return PlaceView::default();
    };
    let by = (views.style(), views.fonts());
    let corner = (room.left as f64, room.top as f64);
    let at = (at.x - corner.0, at.y - corner.1);
    let place = view.with((at, 0.0), by.0, |it| PopupLayout::new(by, it, room));

    let mut rect = offset_rect(place.rect, corner);
    rect.y += at.1.fract();
    let last = (corner.0 + room.width as f64 - rect.width).max(corner.0);

    PlaceView {
        animation: slide,
        clamp: Some(ClampedPosition {
            left: corner.0 + at.0,
            within: (corner.0, last),
        }),
        ..rect.into()
    }
}

/// Список `view` у якоря `anchor` с нарисованным верхом `scrolled` и его место `rect` в окне.
pub(crate) fn lay_list<R>(
    (anchor, view): (&Anchor, &impl PopupContent),
    (rect, scrolled): (Rect, f64),
    (style, views): (&UiStyle, &ViewReader),
    using: impl FnOnce(&pepe_ui::draw::parts::PopupView, PopupLayout, PixelRect) -> R,
) -> Option<R> {
    let room = available_area(anchor, views)?;
    let at = (rect.x - room.left as f64, rect.y - room.top as f64);

    Some(view.with((at, scrolled), style, |list| {
        let mut place = PopupLayout::new((style, views.fonts()), list, room);
        place.rect.left = at.0 as f32;
        place.rect.top = (at.1 - 0.5).ceil() as i32;

        using(list, place, room)
    }))
}
