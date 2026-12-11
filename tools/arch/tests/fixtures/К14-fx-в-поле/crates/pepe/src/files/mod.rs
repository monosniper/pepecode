//! Дерево файлов.

pub(crate) mod msg;

use crate::editor::texts::msg::TextsMsg;
use msg::FilesMsg;

pub(crate) struct Files {
    root: Option<PathBuf>,
    later: Option<Fx<Files>>,
}

impl Files {
    fn handle(&mut self, msg: FilesMsg, fx: &mut Fx<Files>) {
        let FilesMsg::List { path } = msg;
        fx.to(TextsMsg::Open { path });
        // мост: Т2а
        fx.legacy("показ вкладки", |app| app.show());
    }
}
