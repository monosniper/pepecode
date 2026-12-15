use std::{path::Path, sync::Arc};

use pepe_ui::{
    draw::Look,
    paint::{Check, Dialog as Drawn, Focus, PopRow, PopupKind, PopupView, Role, Sign as Mark},
};

use super::{
    menu::USAGES,
    msg::{Item, Sign},
};
use crate::exec::{Key, One, view::AreaId};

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
    pub buttons: Vec<(String, Role)>,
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
    pub(super) fn with<R>(&self, using: impl FnOnce(&Drawn) -> R) -> R {
        let check = |(name, dir, on)| Check { name, dir, on };
        let checks = self
            .checks
            .iter()
            .map(|(name, dir, on)| (&name[..], &dir[..], *on));
        let checks: Vec<Check> = checks.map(check).collect();
        let buttons = self.buttons.iter().map(|(label, role)| (&label[..], *role));
        let buttons: Vec<(&str, Role)> = buttons.collect();

        using(&Drawn {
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
pub struct Shown {
    pub item: usize,
    pub marks: (Vec<usize>, Vec<usize>),
}

/// Меню.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    pub items: Arc<[Item]>,
    pub shown: Arc<[Shown]>,
    /// Видимые строки, которые сейчас не сработают.
    pub off: Vec<bool>,
    /// Выбранная клавишами видимая строка.
    pub picked: usize,
    /// Верх видимого в строках, без доезда.
    pub top: f64,
    pub tall: bool,
    /// Набранное.
    pub typed: String,
    pub places: Option<PlacesView>,
}

/// Шапка и счётчик списка мест.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacesView {
    pub title: String,
    pub name: String,
    pub counter: String,
    pub hidden: Option<u8>,
}

impl MenuView {
    /// Строка `item` серая.
    pub(super) fn is_off(&self, item: usize) -> bool {
        let mut rows = self.shown.iter().zip(&self.off);

        rows.any(|(shown, &off)| off && shown.item == item)
    }

    /// Подписи видимых строк.
    pub fn texts(&self) -> Vec<&str> {
        let text = |shown: &Shown| &self.items[shown.item].text[..];

        self.shown.iter().map(text).collect()
    }

    /// Список у точки `at` с нарисованным верхом `scrolled`.
    pub(super) fn with<R>(
        &self,
        (at, scrolled): ((f64, f64), f64),
        look: &Look,
        using: impl FnOnce(&PopupView) -> R,
    ) -> R {
        let rows: Vec<PopRow> = (self.shown.iter().enumerate())
            .map(|(row, shown)| {
                let item = &self.items[shown.item];

                PopRow {
                    text: &item.text,
                    sub: &item.sub,
                    key: item.key.map_or("", |act| look.keys.get(act)),
                    marks: (&shown.marks.0, &shown.marks.1),
                    sign: sign(item),
                    code: item.code.as_ref().map(|code| (&code.spans[..], code.found)),
                    forget: item.forget,
                    off: self.off.get(row).copied().unwrap_or_default(),
                }
            })
            .collect();
        let hidden = self.places.as_ref().and_then(|places| places.hidden);
        let filters: Vec<_> = hidden.map_or(Vec::new(), |hidden| {
            let usages = USAGES.iter().enumerate();

            usages
                .map(|(bit, &(icon, tip))| (icon, tip, hidden & 1 << bit != 0))
                .collect()
        });
        let kind = match &self.places {
            Some(places) => PopupKind::Places {
                title: &places.title,
                name: &places.name,
                typed: &self.typed,
                counter: &places.counter,
                filters: &filters,
                wide: self.items.iter().any(|item| item.code.is_some()),
            },
            None => PopupKind::Menu { tall: self.tall },
        };

        using(&PopupView {
            at,
            scrolled,
            rows: &rows,
            picked: self.picked,
            look: kind,
        })
    }
}

fn sign(item: &Item) -> Mark<'_> {
    use pepe_ui::draw::Icon;

    match (&item.place, item.sign) {
        (Some((file, _)), _) => {
            let name = Path::file_name(file).and_then(|name| name.to_str());

            Mark::File(name.unwrap_or_default())
        }
        (None, None) => Mark::None,
        (None, Some(Sign::Folder)) => Mark::Icon(Icon::Folder),
        (None, Some(Sign::FolderOpen)) => Mark::Icon(Icon::FolderOpen),
        (None, Some(Sign::Check)) => Mark::Icon(Icon::Check),
        (None, Some(Sign::Fix)) => Mark::Warm(Icon::Bulb),
    }
}

pub struct Dialog;

impl Key for Dialog {
    type Pub = One<super::Popup>;
    type Id = AreaId;
    type Value = DialogView;
}

pub struct Listed;

impl Key for Listed {
    type Pub = One<super::Popup>;
    type Id = ();
    type Value = MenuView;
}
