//! Старый путь строк таблицы клавиш (`keymap/dispatch.rs`): слои, чьи владельцы ещё без
//! сообщений; буфер обмена.

use crate::chrome::notice::msg::NoticeMsg;
use pepe_core::Command;
use pepe_ui::keys::{Act, Mods};

use crate::{
    app::{App, Layer, Layers, PasteTarget},
    chrome::menu::actions::PathForm,
    editor::{
        keys::clipboard::{CLIPBOARD_BUSY, Exchange, PASTE_DROPPED, exchange, place},
        panes::msg::{PanesMsg, TabDragStep},
        texts::msg::ScrollAfter,
    },
    keymap::msg::{KeymapMsg, Press},
    lsp::language_servers::Places,
    search::prompt::msg::{PromptKey, PromptKind, PromptMsg},
    text::{Phrase, Text, t},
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
                self.send(PromptMsg::Dismiss);
                true
            }
            // мост: Т12в
            Some(Layer::PromptList) => {
                self.close_listing();
                true
            }
            // мост: Т18б, Т24б
            Some(Layer::Prompt) => self.prompt_old(&press),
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
        let shown = (self.parts.panes.shown()).map(|path| path.to_owned());
        let paths = |form| (shown.clone().into_iter().collect::<Vec<_>>(), form);
        match press.act {
            // мост: Т15в
            Some(Act::SettingsOpen) => self.setup_shortcut(false),
            Some(Act::SettingsConnections) => self.setup_shortcut(true),
            // Предпросмотр Markdown справа от текста. мост: Т16в
            Some(Act::ViewPreview) => {
                self.parts.viewers.toggle_preview();
                self.ask_preview();
                self.redraw();
            }
            // мост: Т17в
            Some(Act::PanelFiles) => self.toggle_panel(),
            // мост: Т18б
            Some(act @ (Act::PathCopy | Act::PathCopyFromRoot | Act::PathCopyName)) => {
                let (paths, form) = paths(match act {
                    Act::PathCopy => PathForm::Full,
                    Act::PathCopyFromRoot => PathForm::FromRoot,
                    _ => PathForm::Name,
                });
                self.copy_paths(&paths, form);
            }
            _ => {}
        }

        true
    }

    /// Копия и вставка в поле строки ввода; Enter и Esc в поле значения настройки записывают
    /// набранное (удержание Enter - не снова), в другой строке - её клавиши.
    fn prompt_old(&mut self, press: &Press) -> bool {
        match press.act {
            Some(Act::EditCopy | Act::EditCut | Act::EditPaste) => self.prompt_exchange(press),
            _ if self.parts.prompt.asking(&[PromptKind::Gitlab]) => {
                if (!press.repeat || press.act == Some(Act::CommonCancel))
                    && let Some(text) = self.parts.prompt.take_setting()
                {
                    self.typed_setting(text);
                }
                true
            }
            _ => {
                self.send(PromptMsg::Key(PromptKey {
                    act: press.act,
                    text: press.text.clone(),
                    repeat: press.repeat,
                    mods: press.mods(),
                }));
                true
            }
        }
    }

    /// Ctrl+C, Ctrl+X, Ctrl+V в поле строки ввода: выделенное поля - в буфер обмена, вырезанное
    /// стирается; вставка - первой строкой текста из буфера.
    fn prompt_exchange(&mut self, press: &Press) -> bool {
        let Some((id, text)) = self.parts.prompt.selection() else {
            return true;
        };
        let letter = match press.act {
            Some(Act::EditCut) => 'x',
            Some(Act::EditPaste) => 'v',
            _ => 'c',
        };
        match exchange(letter, self.parts.board.busy(), text.is_some()) {
            Exchange::Busy => self.send(NoticeMsg::Show(CLIPBOARD_BUSY.into())),
            Exchange::Paste => {
                self.parts.board.ask_paste(PasteTarget::Prompt(id));
            }
            Exchange::Copy { cut } if let (Some(text), true) = (text, self.parts.board.ready()) => {
                self.parts.board.copy_selected(text);
                if cut {
                    self.parts.prompt.cut_typed();
                    self.within(|parts| &mut parts.prompt, |prompt, fx| prompt.retyped(fx));
                }
            }
            _ => {}
        }
        self.redraw();

        true
    }

    /// Действия показанного текста старым путём.
    fn editor_key(&mut self, press: &Press) -> bool {
        match press.act {
            // мост: Т18б
            Some(Act::EditCopy) => self.exchange('c'),
            Some(Act::EditCut) => self.exchange('x'),
            Some(Act::EditPaste) => self.exchange('v'),
            Some(Act::ViewWrap) if self.parts.texts.shown().is_some() => self.toggle_wrap(),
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
            Act::EditCopy if shift || listing => self.exchange('c'),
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

    /// Выделение в предпросмотре и показанный вид (масштаб картинки, архив, PDF); `false` -
    /// нажатие не их.
    fn viewer_key(&mut self, press: &Press) -> bool {
        match press.act {
            Some(Act::EditCopy) => !press.held(Mods::SHIFT) && self.preview_copy(),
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

impl App {
    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(crate) fn exchange(&mut self, letter: char) {
        let (true, Some(editor)) = (self.parts.board.ready(), self.parts.texts.shown()) else {
            return;
        };
        match exchange(letter, self.parts.board.busy(), editor.has_selection()) {
            Exchange::Paste if !self.parts.texts.editable() => {
                self.send(NoticeMsg::Show(t(Text::PasteNotEditable).into()));
            }
            Exchange::Paste => {
                self.parts
                    .board
                    .ask_paste(PasteTarget::Editor(place(editor)));
            }
            Exchange::Copy { cut: true } if !self.parts.texts.editable() => {
                self.send(NoticeMsg::Show(t(Text::CutNotEditable).into()));
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    self.parts.board.copy_selected(text);
                }
                // Курсоры без выделения ничего не стирают.
                if cut {
                    self.edit_shown(Command::Insert(String::new()), ScrollAfter::Reveal);
                }
            }
            Exchange::Line { cut: true } if !self.parts.texts.editable() => {
                self.send(NoticeMsg::Show(t(Text::CutNotEditable).into()));
            }
            Exchange::Line { cut } => {
                self.copy_line(editor.line_text(), cut);
            }
            Exchange::Busy => self.send(NoticeMsg::Show(CLIPBOARD_BUSY.into())),
        }
    }

    /// Строки курсоров `text` - в буфер обмена строчной копией; при `cut` они удаляются, иначе
    /// строка единственного курсора выделяется.
    pub(crate) fn copy_line(&mut self, text: String, cut: bool) {
        self.parts.board.copy_lines(text);
        match (cut, self.parts.texts.shown()) {
            (true, _) => self.edit_shown(Command::CutLine, ScrollAfter::Reveal),
            (false, Some(editor)) if editor.caret_count() == 1 => {
                self.select_line(editor.cursor().line)
            }
            (false, Some(_)) => {}
            (false, None) => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    pub(crate) fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        let asked = match self.parts.board.answered() {
            // Вставку просила строка ввода: в неё идёт первая строка текста, если она ещё
            // открыта.
            Some(PasteTarget::Prompt(id)) => {
                if let Ok(Some(text)) = &pasted
                    && self.parts.prompt.paste_typed(id, text)
                {
                    self.within(|parts| &mut parts.prompt, |prompt, fx| prompt.retyped(fx));
                }
                return;
            }
            Some(PasteTarget::Keys) => return self.keys_pasted(pasted.ok().flatten()),
            Some(PasteTarget::Editor(place)) => place,
            // Ответ, которого никто не ждёт.
            None => return,
        };
        let now = self.parts.texts.shown().map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if Some(&asked) == now.as_ref()
                    && !self.parts.panes.browsing()
                    && !self.parts.prompt.typing() =>
            {
                let command = match asked.3 {
                    None if self.parts.board.is_line_copy(&text) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.edit_shown(command, ScrollAfter::Reveal);
            }
            Ok(Some(_)) => self.send(NoticeMsg::Show(PASTE_DROPPED.into())),
            Ok(None) => {}
            Err(error) => self.send(NoticeMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}
