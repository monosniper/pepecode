//! Список языков с поиском: какие строки нашлись по набранному и какая из них выбрана. Что значит
//! выбор, решает владелец.

use std::time::Instant;

use pepe_lib::lang::syntax::Language;
use pepe_ui::{
    draw::{
        Icon, language_icon,
        parts::{LanguageListFoot, LanguageListView, LanguageOption, LanguageRow},
    },
    keys::KeyAction,
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    field::Field,
    list::{List, Rows},
};

/// Что можно выбрать в списке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageItem {
    PlainText,
    Language(Language),
    /// Язык результата не назван: его ищут по имени и тексту файла.
    ResultByFile,
}

impl LanguageItem {
    pub fn icon(self) -> Icon {
        match self {
            LanguageItem::PlainText | LanguageItem::ResultByFile => Icon::File,
            LanguageItem::Language(language) => language_icon(language.name()),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            LanguageItem::PlainText => t(UiText::PlainText),
            LanguageItem::Language(language) => language.title(),
            LanguageItem::ResultByFile => t(UiText::ResultByFile),
        }
    }

    /// Подходит ли язык под набранное строчными буквами: по названию или имени в настройках.
    fn matches(self, query: &str) -> bool {
        let name = match self {
            LanguageItem::Language(language) => language.name(),
            _ => "",
        };

        self.title().to_lowercase().contains(query) || name.contains(query)
    }
}

/// Группа списка: заголовок (без него - пустой) и языки.
pub struct LanguageGroup {
    pub title: String,
    pub items: Vec<LanguageItem>,
    /// Пометка у правого края каждой строки.
    pub aside: &'static str,
}

/// Языки шаблонов и остальные - двумя группами; у шаблонов пометка, что у них есть язык результата.
pub fn grouped_languages() -> [LanguageGroup; 2] {
    let items = |is_template: bool| {
        let languages = Language::ALL.into_iter();
        let languages = languages.filter(|it| it.template().is_some() == is_template);

        languages.map(LanguageItem::Language).collect()
    };

    [
        LanguageGroup {
            title: t(UiText::TemplateLanguages).to_owned(),
            items: items(true),
            aside: t(UiText::HasResultLanguage),
        },
        LanguageGroup {
            title: t(UiText::SectionLanguages).to_owned(),
            items: items(false),
            aside: "",
        },
    ]
}

/// Строки раскрытого списка и что выбирает каждая.
#[derive(Debug, Default)]
pub struct FoundLanguages {
    rows: Vec<LanguageRow>,
    /// `None` - заголовок.
    items: Vec<Option<LanguageItem>>,
}

impl FoundLanguages {
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    pub fn item(&self, row: usize) -> Option<LanguageItem> {
        *self.items.get(row)?
    }

    fn position(&self, item: LanguageItem) -> Option<usize> {
        self.items.iter().position(|it| *it == Some(item))
    }

    fn first(&self) -> usize {
        self.items.iter().position(Option::is_some).unwrap_or(0)
    }
}

#[derive(Debug)]
pub struct LanguageList {
    query: Field,
    list: List,
}

impl Default for LanguageList {
    fn default() -> Self {
        LanguageList {
            query: Field::new(""),
            list: List::default(),
        }
    }
}

impl LanguageList {
    /// Список, в котором выбрано `item`, а без него - первая строка. `page` - сколько строк видно.
    pub fn new(
        groups: &[LanguageGroup],
        item: Option<LanguageItem>,
        (page, now): (usize, Instant),
    ) -> Self {
        let mut list = LanguageList::default();
        let found = list.found(groups, item);
        let row = item.and_then(|item| found.position(item));
        let count = found.count();
        list.list.select(
            row.unwrap_or(found.first()),
            Rows::Even { count, page },
            now,
        );

        list
    }

    pub fn field_mut(&mut self) -> &mut Field {
        &mut self.query
    }

    /// Строки, в которых нашлось набранное; нынешний язык `chosen` отмечен. Группа, где ничего не
    /// нашлось, пропадает вместе с заголовком.
    pub fn found(&self, groups: &[LanguageGroup], chosen: Option<LanguageItem>) -> FoundLanguages {
        let query = self.query.text().trim().to_lowercase();
        let mut found = FoundLanguages::default();
        for group in groups {
            let mut items = (group.items.iter())
                .filter(|item| item.matches(&query))
                .peekable();
            if items.peek().is_some() && !group.title.is_empty() {
                found.rows.push(LanguageRow::Group(group.title.clone()));
                found.items.push(None);
            }
            for &item in items {
                found.rows.push(LanguageRow::Language(LanguageOption {
                    icon: item.icon(),
                    name: item.title().to_owned(),
                    aside: group.aside.to_owned(),
                    is_chosen: chosen == Some(item),
                }));
                found.items.push(Some(item));
            }
        }

        found
    }

    /// Набрано другое: выбрана первая из найденных строк.
    pub fn query_changed(&mut self, found: &FoundLanguages) {
        self.list = List::new(found.first());
    }

    pub fn selected(&self) -> usize {
        self.list.selected()
    }

    /// На какую строку переходит выбор по действию `action`; `None` - действие не о списке.
    pub fn step(&self, action: KeyAction, found: &FoundLanguages, page: usize) -> Option<usize> {
        let rows = Rows::Even {
            count: found.count(),
            page,
        };

        (self.list).step(action, rows, false, |row| found.item(row).is_none())
    }

    pub fn select(&mut self, row: usize, count: usize, (page, now): (usize, Instant)) {
        let rows = Rows::Even { count, page };
        // Вместе с первой строкой группы виден и её заголовок.
        self.list.show(row.saturating_sub(1), rows, now);
        self.list.select(row, rows, now);
    }

    pub fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        line_height: f64,
        count: usize,
        (page, now): (usize, Instant),
    ) {
        (self.list).wheel(wheel, line_height, Rows::Even { count, page }, now);
    }

    pub fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.animation_end(now)
    }

    pub fn view<'a>(
        &'a self,
        found: &'a FoundLanguages,
        (selected, foot): (Option<usize>, LanguageListFoot),
        now: Instant,
    ) -> LanguageListView<'a> {
        LanguageListView {
            input: self.query.input(),
            rows: &found.rows,
            selected,
            scroll: self.list.drawn_top(now) as f32,
            foot,
            has_checks: false,
        }
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use super::*;

    #[test]
    fn typed_text_leaves_matching_languages_with_their_groups() {
        let groups = grouped_languages();
        let mut list = LanguageList::new(&groups, None, (5, Instant::now()));
        let found = list.found(&groups, None);
        assert_eq!(found.count(), Language::ALL.len() + groups.len());
        assert_eq!(list.selected(), 1, "заголовок не выбирается");
        list.field_mut().set("GOTMPL");
        let found = list.found(&groups, None);
        let template = LanguageItem::Language(Language::Gotmpl);
        assert_eq!(found.items, [None, Some(template)]);
        list.field_mut().set("нет такого");
        assert_eq!(list.found(&groups, None).count(), 0);
    }

    #[test]
    fn chosen_language_is_selected_and_marked() {
        let groups = grouped_languages();
        let item = LanguageItem::Language(Language::Yaml);
        let list = LanguageList::new(&groups, Some(item), (5, Instant::now()));
        let found = list.found(&groups, Some(item));
        assert_eq!(found.item(list.selected()), Some(item));
        let is_marked = |row: &&LanguageRow| {
            matches!(
                row,
                LanguageRow::Language(LanguageOption {
                    is_chosen: true,
                    ..
                })
            )
        };
        assert_eq!(found.rows.iter().filter(is_marked).count(), 1);
    }
}
