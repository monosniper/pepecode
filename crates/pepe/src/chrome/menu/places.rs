//! Список мест: переключатели видов мест использования в шапке, цвета строк кода мест.

use std::path::Path;

use super::Menu;
use crate::lang::syntax::Colors;
use crate::paint;
use crate::text::{Text, t};

/// Виды мест списка использований по тексту строки, переключатели в шапке по порядку (цифра -
/// номер + 1): значок кнопки и её подсказка - что она скрывает.
pub(crate) const USAGES: [(paint::Icon, &str); 7] = [
    (paint::Icon::Object, t(Text::ViaThis)),
    (paint::Icon::Class, t(Text::ViaSelf)),
    (paint::Icon::ClassStatic, t(Text::ViaStatic)),
    (paint::Icon::ImplUp, t(Text::ViaParent)),
    (paint::Icon::Import, t(Text::InUseImports)),
    (paint::Icon::Eye, t(Text::Reading)),
    (paint::Icon::Pencil, t(Text::Writing)),
];

impl crate::chrome::popup::Popup {
    /// Цвета строк файла `path` готовы: строки кода его мест в открытом списке
    /// перекрашиваются. `true` - такие строки есть.
    pub(crate) fn recolor(&mut self, path: &Path, colors: &Colors) -> bool {
        let Some(Menu { all, .. }) = &mut self.menu else {
            return false;
        };
        let mut any = false;
        for item in all {
            let Some((file, line)) = &item.place else {
                continue;
            };
            if let Some((spans, _, spot)) = item.code.as_mut().filter(|_| file == path) {
                *spans = colors
                    .get(*line)
                    .map_or_else(Vec::new, |line| spot.cut(line));
                any = true;
            }
        }

        any
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Menu};
    use crate::chrome::popup::msg::Item;

    #[test]
    fn hidden_usage_kinds_leave_the_list_and_typing_filters_the_rest() {
        let (this, read, write) = (1, 1 << 5, 1 << 6);
        let row = |sub: &str, kinds| Item {
            sub: sub.into(),
            code: Some((Vec::new(), (0, 1), Default::default())),
            kinds,
            ..Item::default()
        };
        let rows = vec![
            row("a/One.php:1", this | read),
            row("b/Two.php:2", write),
            row("c/Two.php:3", read),
        ];
        let mut menu = Menu::new(
            (0.0, 0.0),
            rows,
            Kind::Acts {
                acts: Vec::new(),
                context: pepe_ui::keys::Context::Editor,
            },
        );
        menu.hidden = this;
        menu.refilter();
        assert_eq!(menu.origin, [1, 2]);
        menu.hidden = this | write;
        menu.refilter();
        assert_eq!(menu.origin, [2]);
        menu.filter = "b".into();
        menu.refilter();
        assert!(menu.origin.is_empty());
    }

    #[test]
    fn place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file() {
        use crate::app::{Event, Msg};
        use crate::lang::parse::msg::ParseMsg;
        let dir = crate::infra::util::TempDir::new("place-colors");
        let file = dir.join("a.php");
        std::fs::write(&file, "<?php\n/*\n  $a\n */\n").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        let spot = crate::lang::syntax::pieces::Spot {
            from: 2,
            to: 4,
            at: 0,
        };
        let item = Item {
            text: "$a".into(),
            code: Some((Vec::new(), (0, 2), spot)),
            place: Some((file.clone(), 2)),
            ..Item::default()
        };
        let acts = Kind::Acts {
            acts: Vec::new(),
            context: pepe_ui::keys::Context::Editor,
        };
        crate::app::tests::open_list(&mut app, Menu::new((0.0, 0.0), vec![item], acts));
        app.send(ParseMsg::Color {
            files: vec![file],
            from_tabs: true,
        });
        let wait = std::time::Duration::from_secs(10);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Reply(msg @ Msg::Parse(ParseMsg::FileColored(..))) = event {
                app.send(msg);
                break;
            }
        }
        let comment = crate::lang::syntax::Class::of("comment").unwrap();
        let code = app.parts.popup.menu().unwrap().all[0]
            .code
            .as_ref()
            .unwrap();
        assert_eq!(code.0, [(0, 2, comment)]);
    }
}
