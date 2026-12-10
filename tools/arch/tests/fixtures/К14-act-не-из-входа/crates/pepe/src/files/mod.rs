//! Дерево файлов.

pub(crate) mod msg;

use crate::editor::texts::msg::TextsMsg;
use msg::FilesMsg;

pub(crate) struct Files {
    root: Option<PathBuf>,
}

impl Files {
    fn handle(&mut self, msg: FilesMsg, fx: &mut Fx<Files>) {
        let FilesMsg::List { path } = msg;
        fx.to(TextsMsg::Open { path });
        fx.to(KeymapMsg::Act { act: Act::Back });
        // мост: Т2а
        fx.legacy("показ вкладки", |app| app.show());
    }
}
