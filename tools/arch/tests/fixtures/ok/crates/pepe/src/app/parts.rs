//! Список компонентов.

macro_rules! components {
    ($($vis:vis $field:ident: $part:ident),* $(,)?) => {
        pub(crate) struct Parts {
            $($vis $field: $part),*
        }
    };
}

components!(
    texts: Texts,
    pub(crate) panes: Panes,
    pub(crate) history: History,
    pub(crate) session: Session,
    pub(crate) guard: Guard,
    pub(crate) layout: Layout,
    pub(crate) blink: Blink,
    pub(crate) busy: Busy,
    pub(crate) notice: Notice,
    pub(crate) parse: Parse,
    pub(crate) diag: Diag,
    pub(crate) hints: Hints,
    pub(crate) nav: Nav,
    pub(crate) servers: Servers,
    pub(crate) vcs: Vcs,
    pub(crate) config: Config,
    pub(crate) need: Need,
    pub(crate) setup: Setup,
    pub(crate) files: Files,
    pub(crate) file_ops: FileOps,
    pub(crate) disk: Disk,
    pub(crate) prompt: Prompt,
    pub(crate) search: Search,
    pub(crate) viewers: Viewers,
    pub(crate) popup: Popup,
    pub(crate) talk: Talk,
    pub(crate) board: Board,
    pub(crate) mouse: Mouse,
    pub(crate) keymap: Keymap
);
