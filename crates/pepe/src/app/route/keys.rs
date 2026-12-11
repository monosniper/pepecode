//! Старый путь строк таблицы клавиш (`keymap/dispatch.rs`): слои, чьи владельцы ещё без
//! сообщений; буфер обмена.

use pepe_core::Command;
use pepe_ui::keys::{Act, Mods};

use crate::{
    app::{App, Layer, Layers, PasteTarget},
    chrome::menu::actions::PathForm,
    editor::{
        keys::clipboard::{CLIPBOARD_BUSY, Exchange, PASTE_DROPPED, exchange, place},
        panes::msg::{CloseAction, Closing, PanesMsg, Pick},
        texts::msg::ScrollAfter,
    },
    keymap::msg::{KeymapMsg, Press},
    lsp::language_servers::Places,
    search::prompt::PromptKind,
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
            // мост: Т17б, Т17в
            Some(Layer::Drag) => self.cancel_drag(),
            // мост: Т9б
            Some(Layer::Completion) => self.completion_key(&press),
            // мост: Т19б
            Some(Layer::Modal) => self.modal_key(&press),
            // мост: Т19в
            Some(Layer::Menu) => self.menu_key(&press),
            // мост: Т4б
            Some(Layer::Question) => self.question_key(&press),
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
            // мост: Т17в, Т6а, Т6б
            Some(Layer::Tree) => self.tree_edit(&press) || self.browse(&press),
            // мост: Т16б, Т16в
            Some(Layer::Viewer) => self.viewer_key(&press),
            // мост: Т9а
            Some(Layer::Signature) => {
                self.hide_signature();
                true
            }
            // мост: Т9а
            Some(Layer::Overloads) => {
                self.turn_signature(match press.act {
                    Some(Act::SignaturePrev) => -1,
                    _ => 1,
                });
                true
            }
            // мост: Т11а
            Some(Layer::Search) => self.search_key(&press),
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
            // Удержание клавиши не ставит запись в очередь повторно. мост: Т4а
            Some(Act::FileSave) if !press.repeat && !self.parts.panes.is_empty() => {
                // Предупреждение о закрытии вкладки гаснет: после отказа записи закрытие
                // начинается с него заново, а ошибка записи видна в строке статуса.
                self.parts.notice.clear();
                let next = self.parts.guard.save(None);
                self.follow(next);
            }
            // мост: Т12а, Т11а, Т11б, Т13
            Some(Act::FindFile) => self.ask(PromptKind::File),
            Some(Act::FindProject) => self.ask(PromptKind::Grep),
            Some(Act::ReplaceProject) => self.ask_replace(PromptKind::Grep),
            Some(Act::FindInFile) => self.ask(PromptKind::Find),
            Some(Act::ReplaceInFile) => self.ask_replace(PromptKind::Find),
            Some(Act::GitBranches) => self.ask(PromptKind::Branch),
            Some(Act::GitCheckout) => self.ask(PromptKind::Checkout),
            // В окне просмотра сочетание возвращает список изменённых файлов.
            Some(Act::GitReview) if self.parts.review.base().is_some() => {
                self.git(crate::vcs::Git::Review { list: true })
            }
            Some(Act::GitReview) => self.ask(PromptKind::Review),
            // Предпросмотр Markdown справа от текста. мост: Т16в
            Some(Act::ViewPreview) => {
                self.parts.viewers.toggle_preview();
                self.ask_preview();
                self.redraw();
            }
            // мост: Т17в
            Some(Act::PanelFiles) => self.toggle_panel(),
            // мост: Т17б
            Some(Act::PaneLeft) => self.pick_tab(Pick::Pane(Some(false))),
            Some(Act::PaneRight) => self.pick_tab(Pick::Pane(Some(true))),
            Some(Act::TabsNext) => self.pick_tab(Pick::Cycle(1)),
            Some(Act::TabsPrev) => self.pick_tab(Pick::Cycle(-1)),
            Some(Act::TabsToLeftPane) => {
                self.move_tab_to_other_pane(self.parts.panes.active(), Some(false))
            }
            Some(Act::TabsToRightPane) => {
                self.move_tab_to_other_pane(self.parts.panes.active(), Some(true))
            }
            Some(act @ (Act::TabsCloseOthers | Act::TabsCloseRight)) if !press.repeat => {
                let action = match act {
                    Act::TabsCloseOthers => CloseAction::Others,
                    _ => CloseAction::Right,
                };
                if let Some(path) = shown {
                    self.send(PanesMsg::Close(Closing::Menu { path, action }));
                }
            }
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
            // мост: Т9а
            Some(Act::CodeSignature) => self.ask_signature(crate::lang::signature::Call::Invoked),
            // мост: Т10
            Some(Act::CodeFixes) => self.offer_fixes(),
            // мост: Т9в
            Some(Act::DocsRaw) => self.show_docs_raw(true),
            Some(Act::DocsRendered) => self.show_docs_raw(false),
            // мост: Т13
            Some(Act::CodeNextChange) => self.jump_to_change(1),
            Some(Act::CodePrevChange) => self.jump_to_change(-1),
            // мост: Т18а
            Some(Act::NavBack) => self.go_back_or_forward(true),
            Some(Act::NavForward) => self.go_back_or_forward(false),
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

    /// F3, Shift+F3 и Esc при открытой строке поиска в файле, клавиши - у текста.
    fn search_key(&mut self, press: &Press) -> bool {
        match press.act {
            Some(Act::FindNext) => self.jump(1),
            Some(Act::FindPrev) => self.jump(-1),
            _ => self.dismiss(),
        }

        true
    }

    /// Esc при протяжке: отменяется протяжка вкладки, иначе - строк дерева.
    fn cancel_drag(&mut self) -> bool {
        match self.parts.panes.tab_drag().is_some() {
            true => self.cancel_tab_drag(),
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
                self.show_notice(t(Text::EditInFiles).into());
            }
            Act::EditSelectAll => {
                self.parts.files.mark_all();
                self.redraw();
            }
            Act::EditCopy | Act::EditCut => self.clip_files(act == Act::EditCut),
            Act::EditPaste => self.paste_files(),
            _ => self.undo_files(act == Act::EditUndo),
        }

        true
    }

    /// Картинка, архив, PDF и выделение в предпросмотре; `false` - нажатие не их.
    fn viewer_key(&mut self, press: &Press) -> bool {
        match press.act {
            Some(Act::EditCopy) => !press.held(Mods::SHIFT) && self.preview_copy(),
            Some(act @ (Act::ViewZoomIn | Act::ViewZoomOut | Act::ViewZoomToggle)) => {
                // `)` на месте нуля - не масштаб.
                !(act == Act::ViewZoomToggle && press.held(Mods::SHIFT)) && self.zoom_key(act)
            }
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
                self.show_notice(t(Text::PasteNotEditable).into());
            }
            Exchange::Paste => {
                self.parts
                    .board
                    .ask_paste(PasteTarget::Editor(place(editor)));
            }
            Exchange::Copy { cut: true } if !self.parts.texts.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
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
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Line { cut } => {
                self.copy_line(editor.line_text(), cut);
            }
            Exchange::Busy => self.show_notice(CLIPBOARD_BUSY.into()),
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
                    self.refresh();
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
                    && !(self.parts.prompt.typing()
                        && !(self.parts.search).peeking(self.parts.prompt.grepping())) =>
            {
                let command = match asked.3 {
                    None if self.parts.board.is_line_copy(&text) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.edit_shown(command, ScrollAfter::Reveal);
            }
            Ok(Some(_)) => self.show_notice(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.fail(Phrase::Clipboard(&error).to_string()),
        }
    }
}
