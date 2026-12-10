//! Окошко нехватки программы.

use super::*;
use crate::chrome::need::{Again, Lack, Missing, Purpose};
use crate::paint::ModalSpot;
use crate::text::{Text, t};

#[test]
fn need_window_names_the_action_and_offers_install_and_cancel() {
    let (mut app, _events) = sized(1400);
    let missing = Missing::Package {
        program: "7z",
        package: "p7zip-full",
    };
    let purpose = Purpose::Archive(".7z");
    app.need(Lack { missing, purpose }, Again::Nothing);
    let (_, list) = frame(&mut app);
    assert!(drawn::text(&list, "Для архивов .7z нужен 7z").is_some());
    assert!(drawn::text(&list, "пакет p7zip-full").is_some());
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
