//! Отрицательные образцы `pepe-arch next`: дерево без нарушений и по одной правке в нём на
//! нарушение; проверка обязана назвать ровно его.

use std::fs;
use std::path::PathBuf;

use pepe_arch::next::{NS, check};

const OK: &[(&str, &str)] = &[
    (
        "src/exec/input.rs",
        "use crate::list::home;
pub enum Act { Save, Quit, Undo }
",
    ),
    (
        "src/world/mod.rs",
        "use crate::{exec::work::{Feed, Later}, list};
pub trait World {}
",
    ),
    (
        "src/list.rs",
        "use crate::{guard::msg::GuardMsg, texts::msg::TextsMsg};
fn home(act: Act) -> Option<Msg> {
    Some(match act {
        Act::Quit => GuardMsg::Quit.into(),
        _ => return None,
    })
}
",
    ),
    (
        "src/texts/mod.rs",
        "pub mod msg;
mod open;
pub mod view;
pub struct Texts { open: Tracked<Open>, left: usize }
const ACTS: &[Act] = &[Act::Save, Act::Undo];
impl Texts {
    pub fn new() -> Self { Texts::default() }
    fn go(&mut self, name: &'static str) {}
}
impl Component for Texts {
    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open => {}
            TextsMsg::Close => match self.left { 0 => {} _ => cx.to(GuardMsg::Quit) },
        }
    }
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Texts { open: take(&mut self.open), ..Texts::default() };
    }
}
#[cfg(test)]
pub mod tests { use std::cell::RefCell; }
",
    ),
    (
        "src/texts/open.rs",
        "pub(super) struct Open { pub(super) top: f64 }
impl Open { pub(super) fn go(&mut self) {} }
",
    ),
    (
        "src/texts/msg.rs",
        "pub enum TextsMsg { Open, Close }
",
    ),
    (
        "src/texts/view.rs",
        "pub struct TextView { pub dirty: bool }
pub fn beneath(seen: &mut Reader) {}
",
    ),
    (
        "src/guard/mod.rs",
        "pub mod msg;
pub struct Guard {}
impl Component for Guard {
    fn handle(&mut self, msg: GuardMsg, cx: &mut Cx<Self>) {
        let GuardMsg::Quit = msg;
    }
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Guard::default();
    }
}
",
    ),
    (
        "src/guard/msg.rs",
        "pub enum GuardMsg { Quit }
",
    ),
    (
        "Cargo.toml",
        "[package]
name = \"pepe-next\"
[dependencies]
pepe-core = { path = \"../core\" }
",
    ),
];

/// Правка дерева: файл, что, на что, ожидаемое нарушение.
const BAD: &[(&str, &str, &str, &str)] = &[
    // Н1: видимость.
    ("src/texts/mod.rs", "mod open;", "pub mod open;", "Н1:2"),
    ("src/texts/mod.rs", "const ACTS", "pub const ACTS", "Н1:5"),
    (
        "src/texts/mod.rs",
        "    fn go",
        "    pub(crate) fn go",
        "Н1:8",
    ),
    (
        "src/texts/mod.rs",
        "    fn go",
        "    pub(super) fn go",
        "Н1:8",
    ),
    ("src/texts/mod.rs", "left: usize", "pub left: usize", "Н1:4"),
    (
        "src/texts/open.rs",
        "pub(super) struct",
        "pub(crate) struct",
        "Н1:1",
    ),
    ("src/texts/open.rs", "pub(super) fn", "pub fn", "Н1:2"),
    ("src/texts/view.rs", "&mut Reader", "&mut TextView", "Н1:2"),
    (
        "src/texts/view.rs",
        "&mut Reader",
        "&'a mut TextView",
        "Н1:2",
    ),
    // Н2: импорты.
    (
        "src/exec/input.rs",
        "crate::list::home",
        "crate::texts::Texts",
        "Н2:1",
    ),
    (
        "src/exec/input.rs",
        "crate::list::home",
        "super::super::texts::Texts",
        "Н2:1",
    ),
    (
        "src/world/mod.rs",
        "use crate::{exec",
        "use super::{guard::msg::GuardMsg, exec",
        "Н2:1",
    ),
    ("src/world/mod.rs", "list}", "guard::msg::GuardMsg}", "Н2:1"),
    ("Cargo.toml", "pepe-core =", "pepe =", "Н2:4"),
    // Н3: сброс.
    (
        "src/guard/mod.rs",
        "*self = Guard::default();",
        "self.left = 0;",
        "Н3:7",
    ),
    (
        "src/texts/mod.rs",
        "..Texts::default()",
        "..self.kept()",
        "Н3:17",
    ),
    // Н4: ячейки.
    ("src/texts/open.rs", "top: f64", "top: Cell<f64>", "Н4:1"),
    (
        "src/texts/mod.rs",
        "const ACTS",
        "static LEFT: AtomicU64 = 0; const ACTS",
        "Н4:5 Н4:5",
    ),
    // Н5: разбор сообщений.
    ("src/texts/mod.rs", "TextsMsg::Close =>", "_ =>", "Н5:14"),
    (
        "src/texts/mod.rs",
        "TextsMsg::Close =>",
        "other =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "TextsMsg::Close =>",
        "TextsMsg::Close | _ =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open => {}
            TextsMsg::Close =>",
        "it: TextsMsg, cx: &mut Cx<Self>) {
        match it {
            TextsMsg::Open => {}
            _ =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "match msg {
            TextsMsg::Open => {}
            TextsMsg::Close =>",
        "match (msg, 0) {
            (TextsMsg::Open, _) => {}
            (_, _) =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "match msg {
            TextsMsg::Open => {}
            TextsMsg::Close =>",
        "let it = (0, msg); match it {
            (_, TextsMsg::Open) => {}
            (0, ..) =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { match it { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/guard/mod.rs",
        "= msg;",
        "= msg else { return };",
        "Н5:5",
    ),
    (
        "src/guard/mod.rs",
        "let GuardMsg::Quit = msg;",
        "if let GuardMsg::Quit = msg {}",
        "Н5:5",
    ),
    // Н6: действие без владельца.
    ("src/exec/input.rs", "Undo }", "Undo, Find }", "Н6:2"),
    ("src/list.rs", "Act::Quit =>", "Act::Save =>", "Н6:2"),
];

/// Нарушения дерева `OK` с правкой `edit`: "Н1:строка файла" через пробел.
fn errors(number: usize, edit: Option<(&str, &str, &str)>) -> String {
    let name = format!("pepe-arch-next-{}-{number}", std::process::id());
    let root: PathBuf = std::env::temp_dir().join(name);
    for (file, text) in OK {
        let text = match edit {
            Some((of, from, to)) if of == *file => {
                assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
                text.replace(from, to)
            }
            _ => (*text).to_owned(),
        };
        let path = root.join("crates/next").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let report = check(&root);
    fs::remove_dir_all(&root).unwrap();
    let errors = report.unwrap().errors;

    let lines = errors.iter().map(|it| format!("{}:{}", it.k, it.line));
    lines.collect::<Vec<_>>().join(" ")
}

#[test]
fn ok_is_clean() {
    assert_eq!(errors(0, None), "");
}

#[test]
fn each_fixture_gives_its_error() {
    for (number, (file, from, to, expected)) in BAD.iter().enumerate() {
        let got = errors(number + 1, Some((file, from, to)));
        assert_eq!(got, *expected, "{file}: {to}");
    }
    for k in NS {
        assert!(
            BAD.iter().any(|(.., it)| it.starts_with(k)),
            "нет образца {k}"
        );
    }
}

/// Граница нынешнего крейта цела.
#[test]
fn crate_is_clean() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let errors = check(&root).unwrap().errors;
    assert!(errors.is_empty(), "{errors:#?}");
}
