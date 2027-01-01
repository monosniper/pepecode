//! Проверяет `pepe-arch` на образцах: берёт дерево без нарушений, вносит в него по одной правке, и
//! проверка обязана назвать ровно то нарушение, которое эта правка создала.

use std::fs;
use std::path::PathBuf;

use pepe_arch::{RULES, check, unused_elements, unused_exceptions};

/// Файлы от `crates/pepe` и, с `../`, соседних крейтов.
const VALID_SOURCES: &[(&str, &str)] = &[
    (
        "../ui/src/draw/parts/modal.rs",
        "pub struct ModalLayout;
impl ModalLayout {
    pub fn paint(&self, painter: &mut Painter) {}
    fn width(&self) -> f32 { 0.0 }
}
impl Painter<'_> {
    pub fn files_head(&mut self) {}
    pub fn width(&self) -> f32 { 0.0 }
    fn inner(&mut self) {}
}
",
    ),
    (
        "../ui/src/draw/long_texts/surfaces.rs",
        "define_surfaces! { Modal => modal, FilesHead => files_head, }
",
    ),
    (
        "../ui/src/draw/label.rs",
        "pub struct Label { text: LabelText,
frame: Rect }
impl DrawList { fn text(&mut self) { self.push(Item::Text(row)); } }
",
    ),
    (
        "../ui/src/text/wording.rs",
        "pub enum Wording { Text(UiText), Phrase(Phrase) }
",
    ),
    (
        "../ui/src/text/phrase.rs",
        "pub enum Phrase { Because { text: Arc<Wording>, reason: Arc<Wording> }, NotSaved(Arc<str>) }
",
    ),
    (
        "../lib/src/failure.rs",
        "fn not_saved(path: &Path, error: Error) -> Failure { Failure::new(Phrase::NotSaved(shown(path)), error) }
",
    ),
    (
        "../lib/src/vcs/queries.rs",
        "fn conflicts() -> GitArgs {
    GitArgs::new(\"diff\").options(&[\"--name-only\", \"-z\"])
}
fn head() -> GitArgs { GitArgs::new(\"rev-parse\").option(\"HEAD\") }
",
    ),
    (
        "src/vcs/files.rs",
        "fn label(path: &RepoPath) -> String { path.shown().into_text() }
",
    ),
    (
        "src/status/mod.rs",
        "pub mod msg;
use crate::{config::view::Style, exec::view::Rect, panes::view::current_text};
use crate::texts::msg::TextsMsg;
",
    ),
    (
        "src/status/msg.rs",
        "pub enum StatusMsg { Notify(Notice),
Withdraw(Origin) }
pub struct Notice { pub text: Wording,
pub detail: Option<Detail> }
pub enum Detail { Output(Arc<str>) }
",
    ),
    (
        "src/exec/input.rs",
        "use crate::registry::default_handler;
pub enum Action { Save, Quit, Undo }
",
    ),
    (
        "src/system/mod.rs",
        "use crate::{exec::work::{SubscriptionSender, PendingReply}, registry};
pub trait System {}
",
    ),
    (
        "src/registry.rs",
        "use crate::{unsaved_changes::msg::UnsavedChangesMsg, texts::msg::TextsMsg};
fn default_handler(act: Action) -> Option<Msg> {
    Some(match act {
        Action::Quit => UnsavedChangesMsg::Quit.into(),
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
pub struct Texts { open: TrackedMap<Open>, left: usize }
const ACTS: &[Action] = &[Action::Save, Action::Undo]; const AREA: AreaView = AreaView { actions: ACTS };
impl Texts {
    pub fn new() -> Self { Texts::default() }
    fn go(&mut self, name: &'static str) {}
}
impl Component for Texts {
    fn handle(&mut self, msg: TextsMsg, cx: &mut Cx<Self>) {
        match msg {
            TextsMsg::Open => {}
            TextsMsg::Close => match self.left { 0 => {} _ => cx.send(UnsavedChangesMsg::Quit) },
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
pub fn text_position(seen: &mut TrackingReader) {}
",
    ),
    (
        "src/unsaved_changes/mod.rs",
        "pub mod msg;
pub struct UnsavedChanges {}
impl Component for UnsavedChanges {
    fn handle(&mut self, msg: UnsavedChangesMsg, cx: &mut Cx<Self>) {
        let UnsavedChangesMsg::Quit = msg;
    }
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = UnsavedChanges::default();
    }
}
",
    ),
    (
        "src/unsaved_changes/msg.rs",
        "pub enum UnsavedChangesMsg { Quit }
",
    ),
];

/// Правки дерева: файл, прежний текст, новый текст и ожидаемое нарушение.
const VIOLATIONS: &[(&str, &str, &str, &str)] = &[
    // Правило 1: видимость.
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
    (
        "src/texts/view.rs",
        "&mut TrackingReader",
        "&mut TextView",
        "Н1:2",
    ),
    (
        "src/texts/view.rs",
        "&mut TrackingReader",
        "&'a mut TextView",
        "Н1:2",
    ),
    // Правило 2: импорты.
    (
        "src/exec/input.rs",
        "crate::registry::default_handler",
        "crate::texts::Texts",
        "Н2:1",
    ),
    (
        "src/exec/input.rs",
        "crate::registry::default_handler",
        "super::super::texts::Texts",
        "Н2:1",
    ),
    (
        "src/system/mod.rs",
        "use crate::{exec",
        "use super::{unsaved_changes::msg::UnsavedChangesMsg, exec",
        "Н2:1",
    ),
    (
        "src/system/mod.rs",
        "registry}",
        "unsaved_changes::msg::UnsavedChangesMsg}",
        "Н2:1",
    ),
    // Правило 3: сброс.
    (
        "src/unsaved_changes/mod.rs",
        "*self = UnsavedChanges::default();",
        "self.left = 0;",
        "Н3:7",
    ),
    (
        "src/texts/mod.rs",
        "..Texts::default()",
        "..self.kept()",
        "Н3:17",
    ),
    // Правило 4: ячейки.
    ("src/texts/open.rs", "top: f64", "top: Cell<f64>", "Н4:1"),
    (
        "src/texts/mod.rs",
        "const ACTS",
        "static LEFT: AtomicU64 = 0; const ACTS",
        "Н4:5 Н4:5",
    ),
    // Правило 5: разбор сообщений.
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
        "src/unsaved_changes/mod.rs",
        "= msg;",
        "= msg else { return };",
        "Н5:5",
    ),
    (
        "src/unsaved_changes/mod.rs",
        "let UnsavedChangesMsg::Quit = msg;",
        "if let UnsavedChangesMsg::Quit = msg {}",
        "Н5:5",
    ),
    (
        "src/texts/mod.rs",
        "match msg {
            TextsMsg::Open => {}
            TextsMsg::Close =>",
        "match *msg {
            TextsMsg::Open => {}
            _ =>",
        "Н5:14",
    ),
    (
        "src/texts/mod.rs",
        "match msg {
            TextsMsg::Open => {}
            TextsMsg::Close =>",
        "match msg.clone() {
            TextsMsg::Open => {}
            _ =>",
        "Н5:14",
    ),
    (
        "src/unsaved_changes/mod.rs",
        "let UnsavedChangesMsg::Quit = msg;",
        "if matches!(msg, UnsavedChangesMsg::Quit) {}",
        "Н5:5",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: Box<TextsMsg>) { match *it { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "name: u8) { let take = |it: TextsMsg| match it { _ => {} }; }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { assert!(match it { _ => true }); }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "name: u8) { let it: TextsMsg = make(); match it { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: (u8, Arc<TextsMsg>)) { match &*it.1 { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { let (.., last) = (0, 0, it); match last { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { if std::matches!(it, TextsMsg::Open) {} }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { matches!(0, 0 if match it { _ => true }); }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "name: u8) { impl TextsMsg { fn is_open(&self) { match self { _ => {} } } } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "&(it): &TextsMsg) { match it { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { let whole @ (part, _) = (it, 0); match part { _ => {} } }",
        "Н5:8",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "name: u8) { impl TextsMsg { fn same(it: &Self) { match it { _ => {} } } } }",
        "Н5:8",
    ),
    // Имя, названное заново, - уже не сообщение.
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { let (first, .., last) = (0, it, 0); match last { _ => {} } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { struct A; impl A { fn other(it: u8) { match it { _ => {} } } } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { matches!(other(), Some(it) if match it { _ => true }); }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { let it; it = 0; match it { _ => {} } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { fn other(it: u8) { match it { _ => {} } } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { let (it, _) = pair(); match it { _ => {} } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { if let Some(it) = other() { match it { _ => {} } } }",
        "",
    ),
    (
        "src/texts/mod.rs",
        "name: &'static str) {}",
        "it: TextsMsg) { if let Some(it) = other() {} match it { _ => {} } }",
        "Н5:8",
    ),
    // Постоянную с действиями называют и путём.
    (
        "src/texts/mod.rs",
        "actions: ACTS",
        "actions: self::ACTS",
        "",
    ),
    // Правило 6: действие без владельца.
    (
        "src/exec/input.rs",
        "enum Action",
        "enum Renamed",
        "crates/pepe/src/exec:Н6:0",
    ),
    (
        "src/registry.rs",
        "Action::Quit => UnsavedChangesMsg::Quit.into(),",
        "Action::Quit => return None,",
        "crates/pepe/src/exec/input.rs:Н6:2",
    ),
    (
        "src/registry.rs",
        "Action::Quit =>",
        "Action::Quit if is_ready() =>",
        "crates/pepe/src/exec/input.rs:Н6:2",
    ),
    (
        "src/texts/mod.rs",
        "Action::Save, Action::Undo]",
        "Action::Save]; const OTHER: &[Action] = &[Action::Undo]",
        "crates/pepe/src/exec/input.rs:Н6:2",
    ),
    // Действие названо иначе, но владелец у него есть.
    (
        "src/registry.rs",
        "Action::Quit =>",
        "action @ (input::Action::Quit) =>",
        "",
    ),
    (
        "src/texts/mod.rs",
        "Action::Save, Action::Undo]",
        "Action::Save]; impl Texts { const OTHER: Vec<Action> = vec![Action::Undo]; } \
         const SECOND: Area = Area { actions: Self::OTHER }",
        "",
    ),
    // Правило 7: системное вне слоя платформы.
    (
        "src/texts/open.rs",
        "go(&mut self) {}",
        "go(&mut self) { run(\"pkexec\"); }",
        "Н7:2",
    ),
    (
        "src/texts/open.rs",
        "go(&mut self) {}",
        "go(&mut self) { log!(\"раз\n: sudo apt install x\"); }",
        "Н7:3 Н7:3",
    ),
    (
        "src/texts/open.rs",
        "go(&mut self) {}",
        "go(&mut self) { run(\"sh\", \"/proc/self\"); }",
        "Н7:2 Н7:2",
    ),
    (
        "src/texts/msg.rs",
        "pub enum",
        "use std::{fs, os::unix::fs::MetadataExt}; #[cfg(unix)] pub enum",
        "Н7:1 Н7:1",
    ),
    // Похожее, комментарии, тесты и сам слой - не нарушения.
    (
        "src/texts/open.rs",
        "go(&mut self) {}",
        "go(&mut self) { run(\"adapt\", \"a.sh\", \"vendor/bin/x\", \"node/.bin/x\"); }",
        "",
    ),
    (
        "src/texts/open.rs",
        "impl Open",
        "/// Как `sudo apt install`, пишет в /proc.
#[cfg(feature = \"tests\")] fn probe() { run(\"sh\") } impl Open",
        "",
    ),
    (
        "src/texts/mod.rs",
        "use std::cell::RefCell;",
        "const SHELL: &str = \"/bin/sh\";",
        "",
    ),
    (
        "src/system/mod.rs",
        "pub trait System {}",
        "pub trait System {} const SHELL: &str = \"/bin/sh\";",
        "",
    ),
    // Правило 8: рисующая часть вне перебора длинными текстами.
    (
        "../ui/src/draw/long_texts/surfaces.rs",
        "Modal => modal,",
        "",
        "crates/ui/src/draw/parts/modal.rs:Н8:3",
    ),
    (
        "../ui/src/draw/long_texts/surfaces.rs",
        "Modal => modal,",
        "Modal => modal, Toasts => toasts,",
        "Н8:1",
    ),
    (
        "../ui/src/draw/parts/modal.rs",
        "    fn inner(",
        "    pub fn inner(",
        "Н8:9",
    ),
    (
        "../ui/src/draw/parts/modal.rs",
        "    fn inner(",
        "    pub fn check_box(",
        "",
    ),
    (
        "../ui/src/draw/parts/modal.rs",
        "pub struct ModalLayout;",
        "pub fn tooltip(out: &mut DrawList) {} pub struct ModalLayout;",
        "Н8:1",
    ),
    // Правило 9: строка состояния читает чужой вид.
    (
        "src/status/mod.rs",
        "config::view::Style",
        "config::view::{Style, Keymap}",
        "Н9:2",
    ),
    (
        "src/status/mod.rs",
        "use crate::texts::msg::TextsMsg;",
        "fn text(views: &ViewReader) { views.read::<crate::texts::view::Text>(path); }",
        "Н9:3",
    ),
    (
        "src/status/mod.rs",
        "use crate::texts::msg::TextsMsg;",
        "use crate::texts::view::*;",
        "Н9:3",
    ),
    (
        "src/status/mod.rs",
        "use crate::texts::msg::TextsMsg;",
        "use crate::texts::view;",
        "Н9:3",
    ),
    (
        "src/status/mod.rs",
        "use crate::texts::msg::TextsMsg;",
        "use crate::texts::{msg::TextsMsg, view as texts};",
        "Н9:3",
    ),
    // Правило 10: в сообщении голая строка.
    (
        "../ui/src/text/wording.rs",
        "Phrase(Phrase)",
        "Phrase(Phrase), Raw(Arc<str>)",
        "Н10:1",
    ),
    (
        "../ui/src/text/phrase.rs",
        "reason: Arc<Wording>",
        "reason: Arc<str>",
        "Н10:1",
    ),
    (
        "src/status/msg.rs",
        "Withdraw(Origin)",
        "Withdraw(Origin), Fail(String)",
        "Н10:2",
    ),
    (
        "src/status/msg.rs",
        "pub text: Wording",
        "pub text: String",
        "Н10:3",
    ),
    (
        "../lib/src/failure.rs",
        "shown(path)",
        "shown(&error)",
        "Н10:1",
    ),
    (
        "../lib/src/failure.rs",
        "shown(path)",
        "error.into()",
        "Н10:1",
    ),
    // Правило 11: надпись без рамки.
    (
        "../ui/src/draw/parts/modal.rs",
        "fn width(&self) -> f32 { 0.0 }\n}\nimpl",
        "fn width(&self) -> f32 { out.push(Item::Text(row)); 0.0 }\n}\nimpl",
        "Н11:4",
    ),
    (
        "../ui/src/draw/label.rs",
        "frame: Rect",
        "pub(super) frame: Rect",
        "Н11:2",
    ),
    // Правило 13: имя файла показано мимо `shown_name`.
    (
        "src/system/mod.rs",
        "pub trait System {}",
        "fn title(root: &Path) -> String { root.to_string_lossy().into_owned() }",
        "Н13:2",
    ),
    (
        "../ui/src/draw/parts/modal.rs",
        "fn width(&self) -> f32 { 0.0 }\n}\nimpl",
        "fn width(&self) -> f32 { log!(\"{}\", a.display()); self.name.display(); 0.0 }\n}\nimpl",
        "Н13:4",
    ),
    (
        "../lib/src/vcs/queries.rs",
        "\"--name-only\", \"-z\"",
        "\"--name-only\"",
        "Н12:2",
    ),
    (
        "../lib/src/vcs/queries.rs",
        "option(\"HEAD\")",
        "option(\"--literal-pathspecs\")",
        "Н12:4",
    ),
    (
        "../lib/src/vcs/queries.rs",
        "option(\"HEAD\")",
        "word(path.to_str().unwrap_or_default())",
        "Н12:4",
    ),
    ("src/vcs/files.rs", "path.shown()", "path.to_str()", "Н12:1"),
    (
        "../lib/src/vcs/queries.rs",
        "option(\"HEAD\")",
        "word(path.to_string_lossy())",
        "Н12:4",
    ),
    (
        "../lib/src/vcs/queries.rs",
        "option(\"HEAD\")",
        "word(path.display().to_string())",
        "Н12:4",
    ),
    ("src/exec/input.rs", "Undo }", "Undo, Find }", "Н6:2"),
    (
        "src/registry.rs",
        "Action::Quit =>",
        "Action::Save =>",
        "crates/pepe/src/exec/input.rs:Н6:2",
    ),
];

/// Каталог, который удаляется и после упавшего теста.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Нарушения, которые проверка нашла в дереве `VALID_SOURCES` с правкой `edit`: "Н1:строка файла"
/// через пробел. Если файл не тот, что правился, перед нарушением стоит его путь.
fn errors(number: usize, edit: Option<(&str, &str, &str)>) -> String {
    let directory = tree(number, edit);
    let errors = check(&directory.0).unwrap().errors;

    let edited_file = edit.map(|(file, ..)| match file.strip_prefix("../") {
        Some(file) => format!("crates/{file}"),
        None => format!("crates/pepe/{file}"),
    });
    let lines = errors.iter().map(|finding| {
        let line = format!("{}:{}", finding.rule, finding.line);
        match edited_file.as_ref() == Some(&finding.file) {
            true => line,
            false => format!("{}:{line}", finding.file),
        }
    });
    lines.collect::<Vec<_>>().join(" ")
}

/// Дерево `VALID_SOURCES` с правкой `edit`.
fn tree(number: usize, edit: Option<(&str, &str, &str)>) -> Removed {
    let name = format!("pepe-arch-{}-{number}", std::process::id());
    let directory = Removed(std::env::temp_dir().join(name));
    let root = &directory.0;
    if let Some((edited_file, ..)) = edit {
        let is_known = VALID_SOURCES.iter().any(|(file, _)| *file == edited_file);
        assert!(is_known, "нет в образцах: {edited_file}");
    }
    for (file, text) in VALID_SOURCES {
        let text = match edit {
            Some((edited_file, old_text, new_text)) if edited_file == *file => {
                assert_eq!(text.matches(old_text).count(), 1, "{file}: {old_text}");
                text.replace(old_text, new_text)
            }
            _ => (*text).to_owned(),
        };
        let path = root.join("crates/pepe").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    directory
}

#[test]
fn ok_is_clean() {
    assert_eq!(errors(0, None), "");
}

#[test]
fn each_fixture_gives_its_error() {
    let mut mismatches = Vec::new();
    for (number, (file, old_text, new_text, expected_violations)) in VIOLATIONS.iter().enumerate() {
        let violations = errors(number + 1, Some((file, old_text, new_text)));
        if violations != *expected_violations {
            mismatches.push(format!(
                "{file}: {new_text}\n  нашлось: {violations}\n  надо: {expected_violations}"
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    for rule in RULES {
        assert!(
            VIOLATIONS
                .iter()
                .any(|(.., violations)| violations.contains(&format!("{rule}:"))),
            "нет образца {rule}"
        );
    }
}

/// Исключения сделаны для исходников репозитория: в дереве образцов, где этих мест нет, лишними
/// названы они сами.
#[test]
fn exceptions_without_their_places_are_unused() {
    let directory = tree(VIOLATIONS.len() + 1, None);
    let elements = unused_elements(&directory.0).unwrap();
    let exceptions = unused_exceptions(&directory.0).unwrap();
    assert!(elements.contains(&"DrawList"), "{elements:?}");
    let has = |name: &str| exceptions.iter().any(|it| it == name);
    assert!(has("updates::UPDATE_CARD"), "{exceptions:?}");
    // Этот вид строка состояния читает и в образцах.
    assert!(!has("config::Style"), "{exceptions:?}");
    let is_system_name = |it: &String| it.starts_with("crates/lib/");
    assert!(exceptions.iter().any(is_system_name), "{exceptions:?}");
}

/// Исходники репозитория границ не нарушают.
#[test]
fn repository_is_clean() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let errors = check(&root).unwrap().errors;
    assert!(errors.is_empty(), "{errors:#?}");
    assert_eq!(unused_elements(&root), Ok(Vec::new()));
    assert_eq!(unused_exceptions(&root), Ok(Vec::new()));
}
