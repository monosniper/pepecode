//! Переходы по коду: вопросы языковому серверу о местах определения, реализации,
//! использования, о слове под указателем, о родителях и наследниках классов, и ответы
//! на них. Сами серверы ведёт `language_servers`.

use std::{borrow::Cow, path::PathBuf};

pub(crate) mod hierarchy;
#[cfg(test)]
mod links;
pub(crate) mod marks;

pub(crate) use hierarchy::Step;
pub(crate) use pepe_lib::nav::{
    JITTER, NOTHING, TOLD, after_new, is_own_definition, namespace_at, namespace_dir, own_places,
};

/// Подсказка о переходе у курсора: текст, до каких пор она держится, и первое место указателя
/// в окне после её появления.
#[derive(Debug)]
pub(crate) struct NavHint {
    pub(crate) text: Cow<'static, str>,
    pub(crate) until: std::time::Instant,
    pub(crate) from: Option<(f64, f64)>,
}

/// Место ссылки: файл, строка и границы слова.
pub(crate) type LinkPlace = (PathBuf, (usize, usize, usize));

impl crate::lang::nav::Nav {
    /// Подсказка о переходе гаснет; `true` - была видна.
    pub(crate) fn hide_nav_hint(&mut self) -> bool {
        self.defs.nav_hint.take().is_some()
    }

    /// Видимая подсказка о переходе.
    pub(crate) fn nav_hint(&self) -> Option<&NavHint> {
        self.defs.nav_hint.as_ref()
    }

    /// Ответ о слове `word` файла `file` под указателем с Ctrl: оно становится ссылкой, если
    /// `found` (определение есть, текст тот же), а указатель с него не ушёл и Ctrl не отпущен
    /// (слово под Ctrl то же).
    pub(crate) fn ctrl_answered(&mut self, place: LinkPlace, found: bool) {
        let word = place.1;
        let pointed = self.defs.hovering == Some((word.0, word.1));
        self.defs.link = (found && pointed).then_some(place);
    }

    /// Под указателем с Ctrl ссылка `address` в тексте на месте `place`; `true` - ссылка сменилась.
    pub(crate) fn point_url(&mut self, place: LinkPlace, address: String) -> bool {
        self.defs.hovering = None;
        if self.defs.link.as_ref() == Some(&place) {
            return false;
        }
        (self.defs.link, self.defs.url) = (Some(place), Some(address));

        true
    }

    /// Под указателем не ссылка в тексте: прежняя гаснет; `true` - она была.
    pub(crate) fn drop_url(&mut self) -> bool {
        if self.defs.url.take().is_none() {
            return false;
        }
        self.defs.link = None;

        true
    }

    /// Под указателем с Ctrl слово `word` (строка и начало); `None` - о нём уже спрашивали,
    /// иначе погасла ли прежняя ссылка.
    pub(crate) fn point_word(&mut self, word: Option<(usize, usize)>) -> Option<bool> {
        if word == self.defs.hovering {
            return None;
        }
        self.defs.hovering = word;

        Some(self.defs.link.take().is_some())
    }
}

/// Переходы к определениям: ссылка под указателем с Ctrl, родители и наследники классов,
/// место списка мест.
#[derive(Debug, Default)]
pub(crate) struct Definitions {
    /// Иерархия типов от сервера: по ней у методов встают знаки.
    pub(crate) hierarchy: hierarchy::Hierarchy,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    pub(crate) link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    pub(crate) hovering: Option<(usize, usize)>,
    /// Адрес ссылки под указателем при зажатом Ctrl: `link` - её место.
    pub(crate) url: Option<String>,
    pub(crate) nav_hint: Option<NavHint>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
    use crate::lang::nav::msg::NavMsg;
    use pepe_core::Cursor;

    fn nav(app: &App) -> &crate::lang::nav::Nav {
        crate::app::component::Has::part(&app.parts)
    }

    /// Вкладка PHP с текстом `text` в проекте - её каталоге - и курсором на символе `column`
    /// второй строки.
    fn php_tab(text: &str, column: usize) -> App {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", text);
        let root = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .parent()
            .unwrap()
            .to_owned();
        crate::app::tests::open_project(&mut app, root);
        crate::app::tests::opened(&mut app, 0);
        let cursor = Cursor { line: 1, column };
        let command = pepe_core::Command::Place {
            cursor,
            select: false,
        };
        app.send(TextsMsg::Apply {
            on: On::Shown,
            command,
            scroll: ScrollAfter::Stay,
        });

        app
    }

    #[test]
    fn missing_namespace_dir_leaves_tree_and_tells_at_cursor() {
        let mut app = php_tab("<?php\nnamespace Nope\\Here;\n", 11);
        app.send(NavMsg::FollowLink);
        assert!(
            crate::app::tests::files(&app).tree().nodes().is_empty()
                && crate::app::tests::files(&app).tree().selected().is_none()
        );
        assert!(
            crate::app::tests::files(&app).pending().0.is_empty()
                && crate::app::tests::files(&app).pending().1.is_none()
        );
        assert_eq!(
            nav(&app)
                .defs
                .nav_hint
                .as_ref()
                .map(|told| told.text.as_ref()),
            Some(NOTHING)
        );
        // Подсказка держится до срока и гаснет сама.
        let now = std::time::Instant::now();
        app.deadlines(now);
        let due = crate::app::Component::next_deadline(nav(&app)).map(|(at, _)| at);
        assert!(due.is_some() && nav(&app).defs.nav_hint.is_some());
        app.deadlines(now + TOLD * 2);
        assert!(nav(&app).defs.nav_hint.is_none());
    }

    #[test]
    fn tip_goes_out_on_pointer_move_beyond_jitter() {
        let mut app = php_tab("<?php\nnamespace Nope;\n", 11);
        app.send(NavMsg::FollowLink);
        let pointer = |x: f64| {
            let (at, pointed, held) = ((x, 10.0), None, false);

            crate::lang::nav::msg::NavMsg::Pointer { at, pointed, held }
        };
        // Отсчёт - от первой точки указателя после появления подсказки.
        app.send(pointer(100.0));
        app.send(pointer(100.0 + JITTER / 2.0));
        assert!(nav(&app).defs.nav_hint.is_some());
        app.send(pointer(100.0 + JITTER * 2.0));
        assert!(nav(&app).defs.nav_hint.is_none());
    }

    #[test]
    fn found_namespace_dir_is_shown_in_tree() {
        let mut app = php_tab("<?php\nnamespace Crm\\Bots\\Model;\n", 15);
        let root = crate::app::tests::files(&app).tree().root().to_owned();
        std::fs::create_dir_all(root.join("Crm/Bots/Model")).unwrap();
        app.send(crate::layout::msg::LayoutMsg::FlipPanel);
        assert_eq!(crate::app::tests::split(&app).panel, 0.0);
        app.send(NavMsg::FollowLink);
        let bots = root.join("Crm/Bots");
        let panel = crate::app::tests::split(&app).panel;
        assert!(panel > 0.0 && nav(&app).defs.nav_hint.is_none());
        assert_eq!(
            crate::app::tests::files(&app).pending().1,
            Some(bots.as_path())
        );
        // Строка выбрана и видна выбранной без фокуса панели до первой клавиши в дереве.
        let found = crate::app::tests::files(&app).found();
        assert!(!app.parts.panes.browsing() && found == Some(bots.as_path()));
        let step = pepe_ui::keys::Act::ListUp;
        app.send(crate::files::msg::FilesMsg::Step(step));
        assert!(crate::app::tests::files(&app).found().is_none());
        assert!(
            crate::app::tests::files(&app).pending().0.contains(&bots)
                && crate::app::tests::files(&app)
                    .pending()
                    .0
                    .contains(&root.join("Crm"))
        );
        assert!(
            !crate::app::tests::files(&app)
                .pending()
                .0
                .contains(&root.join("Crm/Bots/Model"))
        );
    }
}
