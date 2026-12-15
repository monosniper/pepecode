//! Всплывающие списки в редакторе: список, его строки, фильтр набранным, клавиши и щелчок,
//! открытие и закрытие. Меню по правой кнопке - `actions`, выбор из нескольких мест - `places`.

use std::ffi::OsStr;

use pepe_ui::keys::{Act, Context};

use crate::app::ask::Asker;
use crate::chrome::popup::{
    Popup,
    msg::{Anchor, Item, MenuView, RowSign, Typing},
};
use crate::text::{Phrase, Text, t};
use crate::{lsp::language_servers::Places, paint};

pub(crate) mod actions;
pub(crate) mod keys;
pub(crate) mod places;

use places::USAGES;

/// Что за список и к чему ведут его строки (по номеру среди всех строк).
#[derive(Debug)]
pub(crate) enum Kind {
    /// Меню действий: выбор - действие раскладки в контексте `context`.
    Acts { acts: Vec<Act>, context: Context },
    /// Меню с данными: строки у спросившего, выбор - ответ ему.
    Asked(Asker<Popup>),
}

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(crate) const FEW: usize = crate::paint::POPUP_ROWS;

/// Номера символов `text`, совпавших с набранным `filter` (общий нечёткий поиск);
/// `None` - не подходит.
pub(crate) fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    pepe_lib::search::fuzzy::find(filter, text).map(|found| found.letters())
}

/// Всплывающий список у точки редактора.
#[derive(Debug)]
pub(crate) struct Menu {
    pub(crate) at: Anchor,
    pub(crate) picked: usize,
    /// Что за список.
    pub(crate) kind: Kind,
    /// Прокрутка длинного списка.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Набранное для быстрого поиска по строкам, все строки, номера видимых строк среди всех и
    /// совпавшие буквы текста и второй части каждой видимой строки.
    pub(crate) filter: String,
    pub(crate) all: Vec<Item>,
    pub(crate) origin: Vec<usize>,
    pub(crate) marks: Vec<(Vec<usize>, Vec<usize>)>,
    /// `at` - от угла окна, и список рисуется поверх всего окна (меню над панелью и
    /// вкладками), а не от угла редактора.
    pub(crate) window: bool,
    /// Пункты с подписью под текстом.
    pub(crate) tall: bool,
    /// Скрытые виды мест списка использований битами `USAGES`.
    pub(crate) hidden: u8,
    /// Список мест: вид мест и имя, о котором спросили.
    pub(crate) places: Option<(Places, String)>,
    /// В шапке - переключатели видов мест использования.
    pub(crate) usages: bool,
    /// Список дополнения: набранное и сводка вариантов.
    completing: Option<Typing>,
}

impl Menu {
    /// Список вида `kind` со строками `rows` у точки `at`.
    pub(crate) fn new(at: (f64, f64), rows: Vec<Item>, kind: Kind) -> Self {
        Self {
            at: Anchor::Point(at),
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![(Vec::new(), Vec::new()); rows.len()],
            all: rows,
            kind,
            scroll: crate::editor::scroll::List::default(),
            filter: String::new(),
            window: false,
            tall: false,
            hidden: 0,
            places: None,
            usages: false,
            completing: None,
        }
    }

    /// Список вида `kind` со строками `rows` там и так, как просит `view`; у дополнения в
    /// строках отмечены буквы набранного.
    pub(crate) fn shown(view: MenuView, rows: Vec<Item>, kind: Kind) -> Self {
        let mut menu = Self {
            at: view.at,
            window: view.over_window,
            tall: view.tall,
            hidden: view.filter.unwrap_or(0),
            places: view.places,
            usages: view.filter.is_some(),
            ..Self::new((0.0, 0.0), rows, kind)
        }
        .refiltered();
        if let Some(typing) = &view.completing {
            menu.marks = (menu.all.iter())
                .map(|row| {
                    (
                        letters(&row.text, &typing.typed).unwrap_or_default(),
                        Vec::new(),
                    )
                })
                .collect();
        }
        menu.completing = view.completing;

        menu
    }

    /// Скрытые виды мест уже сняты со строк.
    fn refiltered(mut self) -> Self {
        if self.hidden != 0 {
            self.refilter();
        }

        self
    }

    /// Число видимых строк.
    pub(crate) fn count(&self) -> usize {
        self.origin.len()
    }

    pub(crate) fn completing(&self) -> bool {
        self.completing.is_some()
    }

    /// Набранное или переключатель изменились: остаются подходящие строки (общий нечёткий
    /// поиск по тексту, а без совпадения - по второй части), их порядок прежний; совпавшие
    /// буквы запоминаются.
    pub(crate) fn refilter(&mut self) {
        (self.origin, self.marks) = (Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if row.kinds & self.hidden != 0 {
                continue;
            }
            let marks = match row.code.is_some() {
                // В строке кода имя одно и то же у всех мест: набранное ищется в пути.
                true => letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks)),
                false => (letters(&row.text, &self.filter).map(|marks| (marks, Vec::new())))
                    .or_else(|| letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks))),
            };
            if let Some(marks) = marks {
                self.origin.push(index);
                self.marks.push(marks);
            }
        }
        self.picked = 0;
        self.scroll.reset();
    }

    /// Номер строки `row` видимого списка среди всех строк; `None` - такой строки нет.
    pub(crate) fn original(&self, row: usize) -> Option<usize> {
        self.origin.get(row).copied()
    }

    /// Строки `rows` вместо прежних: набранное остаётся, выбор - на строке того же места в
    /// файле, если она видна, иначе на том же месте или на последней строке.
    pub(crate) fn reload(&mut self, rows: Vec<Item>) {
        let picked = self.picked;
        let place = (self.original(picked)).and_then(|row| self.all[row].place.clone());
        self.all = rows;
        self.refilter();
        let same = place.and_then(|place| {
            (self.all.iter()).position(|item| item.place.as_ref() == Some(&place))
        });
        let kept = same.and_then(|row| self.origin.iter().position(|&at| at == row));
        self.picked = kept.unwrap_or(picked.min(self.count().saturating_sub(1)));
        self.scroll.show(self.picked, FEW);
    }

    /// Вид списка у точки `at` для отрисовки и попадания указателя, `off` - серые видимые
    /// строки: отдаётся в `use`.
    pub(crate) fn view<R>(
        &self,
        at: (f64, f64),
        off: &[bool],
        using: impl FnOnce(&paint::PopupView) -> R,
    ) -> R {
        let rows: Vec<paint::PopRow> = (self.origin.iter().zip(&self.marks).enumerate())
            .map(|(row, (&index, marks))| {
                let item = &self.all[index];
                paint::PopRow {
                    text: &item.text,
                    sub: &item.sub,
                    key: &item.key,
                    marks: (&marks.0, &marks.1),
                    sign: match &item.place {
                        Some((file, _)) => {
                            let file = file.file_name().and_then(OsStr::to_str);
                            paint::Sign::File(file.unwrap_or_default())
                        }
                        None => item.sign.map_or(paint::Sign::None, RowSign::sign),
                    },
                    code: (item.code.as_ref())
                        .map(|(colors, found, _)| (colors.as_slice(), *found)),
                    forget: item.forget,
                    off: off.get(row).copied().unwrap_or(false),
                }
            })
            .collect();
        let (title, counter);
        let filters: Vec<(paint::Icon, &str, bool)> = match self.usages {
            true => (USAGES.iter().enumerate())
                .map(|(bit, &(sign, tip))| (sign, tip, self.hidden & 1 << bit != 0))
                .collect(),
            false => Vec::new(),
        };
        let look = match (&self.places, &self.kind) {
            (Some((method, name)), _) => {
                title = format!(
                    "{} · {}",
                    match method {
                        Places::Definition => t(Text::Definitions),
                        Places::Implementation => t(Text::Implementations),
                        Places::References => t(Text::Usages),
                    },
                    self.all.len()
                );
                let hidden = (self.all.iter())
                    .filter(|item| item.kinds & self.hidden != 0)
                    .count();
                counter = match (self.count() == self.all.len(), hidden) {
                    (true, _) => self.all.len().to_string(),
                    (false, 0) => Phrase::OfTotal {
                        at: self.count(),
                        total: self.all.len(),
                    }
                    .to_string(),
                    (false, _) => Phrase::OfTotalHidden {
                        at: self.count(),
                        total: self.all.len(),
                        hidden,
                    }
                    .to_string(),
                };
                paint::PopupKind::Places {
                    title: &title,
                    name,
                    typed: &self.filter,
                    counter: &counter,
                    filters: &filters,
                    wide: self.all.iter().any(|item| item.code.is_some()),
                }
            }
            (None, _) if let Some(typing) = &self.completing => paint::PopupKind::Completion {
                summary: &typing.summary,
            },
            _ => paint::PopupKind::Menu { tall: self.tall },
        };
        let view = paint::PopupView {
            at,
            scrolled: self.scroll.top(),
            rows: &rows,
            picked: self.picked,
            look,
        };

        using(&view)
    }
}

/// Слой всплывающего списка `menu` с серыми видимыми строками `off`; `line` - высота строки
/// кода: меню кодировки встаёт на неё ниже верха кодировки; `text` - точка места текста, у
/// которого встаёт меню (кадр считает её по `Anchor::Text`).
pub(crate) fn paint_menu(
    painter: &mut paint::Painter,
    pane: &mut paint::Canvas,
    (scale, line): (f32, f64),
    (menu, off, text): (&Menu, &[bool], Option<(f64, f64)>),
) {
    let at = match menu.at {
        Anchor::Point(at) => at,
        Anchor::Text(_) => match text {
            Some(at) => at,
            None => return,
        },
        Anchor::Encoding => match painter.hits().find(paint::Target::Encoding) {
            Some(hit) => (f64::from(hit.rect.left), f64::from(hit.rect.top) + line),
            None => return,
        },
    };
    menu.view(at, off, |view| painter.popup(pane, scale, *view));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_letters_filter_rows_and_mark_matches() {
        let row = |text: &str, sub: &str| Item {
            text: text.into(),
            sub: sub.into(),
            ..Item::default()
        };
        let rows = vec![row("Foo.php", "a:1"), row("Bar.php", "b:2")];
        let mut menu = Menu::new(
            (0.0, 0.0),
            rows,
            Kind::Acts {
                acts: Vec::new(),
                context: pepe_ui::keys::Context::Editor,
            },
        );
        menu.filter = "bar".into();
        menu.refilter();
        assert_eq!(menu.origin, [1]);
        assert_eq!(menu.marks[0], (vec![0, 1, 2], Vec::new()));
        assert_eq!(menu.original(1), None);
        // Без совпадения в тексте набранное ищется во второй части.
        menu.filter = "b2".into();
        menu.refilter();
        assert_eq!(menu.marks[0], (Vec::new(), vec![0, 2]));
    }
}
