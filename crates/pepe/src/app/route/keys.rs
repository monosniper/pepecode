//! Старый путь строк таблицы клавиш (`keymap/dispatch.rs`): слои, чьи владельцы ещё без
//! сообщений.

use crate::chrome::notice::msg::NoticeMsg;
use pepe_core::Command;
use pepe_ui::keys::{Act, Mods};

use crate::{
    app::{App, Layer, Layers},
    editor::{
        panes::msg::{PanesMsg, TabDragStep},
        texts::msg::{Exchange, ScrollAfter, TextsMsg},
    },
    keymap::msg::{KeymapMsg, Press},
    lsp::language_servers::Places,
    search::prompt::msg::{PromptKind, PromptMsg},
    text::{Text, t},
    viewers::msg::ViewersMsg,
};

impl App {
    /// Строка таблицы клавиш старым путём: слой `layer` (`None` - сочетания окна). Нажатие, которое
    /// слою не нужно, уходит слоям под ним `below`.
    pub(crate) fn keyed(&mut self, layer: Option<Layer>, press: Press, below: Layers) {
        let taken = match layer {
            None => self.global_key(&press),
            // мост: Т20б
            Some(Layer::KeysRecording | Layer::Keys) => self.keys_pressed(&press),
            // мост: Т17в, Т21а
            Some(Layer::Drag) => self.cancel_drag(),
            // мост: Т9б
            Some(Layer::Completion) => self.completion_key(&press),
            // мост: Т11в
            Some(Layer::Peek) => {
                self.dismiss();
                true
            }
            // мост: Т12в
            Some(Layer::PromptList) => {
                self.close_listing();
                true
            }
            // мост: Т12а
            Some(Layer::Prompt) => self.prompt_key(&press),
            // мост: Т15в
            Some(Layer::Setup) => self.setup_key(&press),
            // мост: Т14в
            Some(Layer::Welcome) => self.welcome_key(&press),
            // мост: Т17в, Т6б
            Some(Layer::Tree) => self.tree_edit(&press) || self.browse(&press),
            // мост: Т16в
            Some(Layer::Viewer) => self.viewer_key(&press),
            Some(Layer::Editor) => self.editor_key(&press),
            Some(_) => true,
        };
        if !taken {
            let press = Press { act: None, ..press };
            self.send(KeymapMsg::Key {
                press,
                layers: below,
            });
        }
    }

    /// Сочетания окна старым путём.
    fn global_key(&mut self, press: &Press) -> bool {
        match press.act {
            // мост: Т15в
            Some(Act::SettingsOpen) => self.setup_shortcut(false),
            Some(Act::SettingsConnections) => self.setup_shortcut(true),
            // мост: Т12а, Т11б
            Some(Act::FindFile) => self.ask(PromptKind::File),
            Some(Act::FindProject) => self.ask(PromptKind::Grep),
            // Окошко поиска по проекту сразу с полем замены.
            Some(Act::ReplaceProject) => {
                self.ask(PromptKind::Grep);
                let bare = (self.parts.prompt.line()).is_some_and(|line| line.replace.is_none());
                if self.parts.prompt.grepping() && bare {
                    self.send(PromptMsg::ToggleReplace);
                }
            }
            // Предпросмотр Markdown справа от текста. мост: Т16в
            Some(Act::ViewPreview) => {
                self.parts.viewers.toggle_preview();
                self.ask_preview();
                self.redraw();
            }
            // мост: Т17в
            Some(Act::PanelFiles) => self.toggle_panel(),
            _ => {}
        }

        true
    }

    /// Действия показанного текста старым путём.
    fn editor_key(&mut self, press: &Press) -> bool {
        match press.act {
            // мост: Т8
            Some(Act::CodeDefinition) => self.follow_link(),
            Some(Act::CodeImplementation) => self.define(Places::Implementation, None),
            Some(Act::CodeUsages) => self.define(Places::References, None),
            // мост: Т10
            Some(Act::CodeFixes) => self.offer_fixes(),
            // Страница предпросмотра поиска по проекту - его высота. мост: Т11в
            Some(
                act @ (Act::CaretPageUp
                | Act::CaretPageDown
                | Act::CaretPageUpSelect
                | Act::CaretPageDownSelect),
            ) => {
                let Some((page, _)) = self.peek_view() else {
                    return true;
                };
                let sign = match act {
                    Act::CaretPageUp | Act::CaretPageUpSelect => -1,
                    _ => 1,
                };
                let lines = sign * page as isize;
                let select = matches!(act, Act::CaretPageUpSelect | Act::CaretPageDownSelect);
                let motion = pepe_core::Motion::Lines(lines);
                self.edit_shown(
                    Command::Move { motion, select },
                    ScrollAfter::Glide(lines as f64),
                );
            }
            _ => {}
        }

        true
    }

    /// Esc при протяжке: отменяется протяжка нажатой вкладки, иначе - строк дерева.
    fn cancel_drag(&mut self) -> bool {
        match self.parts.mouse.take_tab_press() {
            true => self.send(PanesMsg::DragTab(TabDragStep::Cancel)),
            false => {
                self.cancel_tree_drag();
            }
        }

        true
    }

    /// Правка в панели файлов: Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Z, Ctrl+Y - о файлах дерева; при
    /// списке найденного и с Shift (кроме копирования) - отказ. `false` - нажатие не о правке.
    fn tree_edit(&mut self, press: &Press) -> bool {
        let (shift, listing) = (press.held(Mods::SHIFT), self.parts.prompt.listing());
        let act = match press.act {
            Some(act @ (Act::EditSelectAll | Act::EditCopy | Act::EditCut | Act::EditPaste)) => act,
            Some(act @ (Act::EditUndo | Act::EditRedo)) => act,
            _ => return false,
        };
        match act {
            // Копия с Shift и при списке найденного - о тексте вкладки, как без панели.
            Act::EditCopy if shift || listing => self.send(TextsMsg::Exchange(Exchange::Copy)),
            _ if listing || shift && act == Act::EditCut => {
                self.send(NoticeMsg::Show(t(Text::EditInFiles).into()));
            }
            Act::EditSelectAll => {
                self.parts.files.mark_all();
                self.redraw();
            }
            Act::EditCopy | Act::EditCut => self.clip_files(act == Act::EditCut),
            Act::EditPaste => self.paste_files(),
            // Отмена и повтор без списка найденного - у `Files` (`FilesMsg::Step`).
            _ => {}
        }

        true
    }

    /// Показанный вид (масштаб картинки, архив, PDF); `false` - нажатие не его.
    fn viewer_key(&mut self, press: &Press) -> bool {
        match press.act {
            // `)` на месте нуля - не масштаб.
            Some(Act::ViewZoomToggle) if press.held(Mods::SHIFT) => false,
            Some(act) if self.parts.viewers.takes(act) => {
                // Удержание Enter не распаковывает снова.
                if !(press.repeat && act == Act::ArchiveUnpack) {
                    self.send(ViewersMsg::Act(act));
                }
                true
            }
            _ => false,
        }
    }
}
