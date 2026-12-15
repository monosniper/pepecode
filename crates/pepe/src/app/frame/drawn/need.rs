//! Окошко нехватки программы.

use super::*;
use crate::chrome::need::msg::NeedMsg;
use crate::paint::ModalSpot;
use crate::text::{Phrase, Text, t};
use std::path::Path;

#[test]
fn need_window_names_the_action_and_offers_install_and_cancel() {
    let (mut app, _events) = sized(1400);
    let dir = crate::infra::util::TempDir::new("need");
    std::fs::write(dir.join("a.php"), "<?php\n").unwrap();
    let buffer = pepe_core::Buffer::open(&dir.join("a.php")).unwrap();
    crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
    crate::app::tests::opened(&mut app, 0);
    let look = |name: &str| Some(std::path::PathBuf::from("/usr/bin").join(name));
    let servers =
        pepe_lib::lsp::registry::entries(&pepe_lib::config::settings::Settings::default().servers);
    let needs = crate::platform::environment::check_environment(
        "claude",
        &servers,
        look,
        |_| false,
        Path::new("/d"),
    );
    app.send(NeedMsg::Survey);
    app.send(NeedMsg::Surveyed(needs));
    let (_, list) = frame(&mut app);
    let title = Phrase::NeedFor {
        purpose: &Phrase::ForHighlight(&"PHP").to_string(),
        what: &Phrase::GrammarOf(&"php").to_string(),
    };
    assert!(drawn::text(&list, &title.to_string()).is_some());
    assert!(drawn::text(&list, t(Text::OwnInstallNote)).is_some());
    let cancel = drawn::text(&list, t(Text::Cancel)).expect("кнопка отмены");
    let install = drawn::text(&list, t(Text::Install)).expect("кнопка установки");
    assert!(
        cancel
            .place
            .within(&hit(&app, Target::Modal(ModalSpot::Button(0))))
    );
    assert!(
        install
            .place
            .within(&hit(&app, Target::Modal(ModalSpot::Button(1))))
    );
    // Установка - основная кнопка, справа от отмены.
    assert!(cancel.place.right <= install.place.left);
}
