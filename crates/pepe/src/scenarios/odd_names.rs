//! Файлы с необычными именами: байты не из UTF-8, переводы строк, знаки направления письма.

use std::fs;

use pepe_lib::platform::os_str;
use pepe_ui::draw::DEFAULT_STYLE;

use super::{
    harness::{Harness, in_both_orders},
    vcs::{text_color, words},
};
use crate::files::view::TREE;

/// Каталог с файлами `names`, показанный в дереве.
fn tree_with(h: &mut Harness, names: &[&[u8]]) {
    for name in names {
        fs::write(h.path("").join(os_str(name).unwrap()), "x\n").unwrap();
    }
    h.return_to_window();
    h.settle();
}

/// Имя занимает в дереве одну строку, в которой видно каждый знак.
#[test]
fn tree_shows_every_sign_of_a_name() {
    in_both_orders(&[("a.txt", "")], |h| {
        tree_with(
            h,
            &[b"a\nb", b"back\\slash", b"\xff.txt", "\u{202e}z".as_bytes()],
        );
        let texts = words(h, &TREE);
        for name in [r"a\nb", r"back\slash", r"\xFF.txt", r"\u{202E}z"] {
            let shown = texts.concat();
            assert!(shown.contains(name), "{name}: {texts:?}");
        }
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(text_color(h, &TREE, r"\n"), Some(theme.escape()));
        assert_eq!(text_color(h, &TREE, r"back\slash"), Some(theme.text));
    });
}
