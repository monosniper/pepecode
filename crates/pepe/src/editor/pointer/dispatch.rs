//! Таблица мыши (C27): разобранное нажатие, шаг протяжки, отпускание и отмена -> сообщения
//! владельцам в порядке строк; строки, у которых владелец ещё без сообщений, - старый путь
//! (`old`).

use pepe_core::{Command, Cursor};
use pepe_ui::keys::{Act, Context, Mods};

use super::{Button, Dispatch, Drag, Left, Mouse, Pointer, Pull, commands::Sizing, old};
use crate::app::{Cx, Fx, Layer, Layers, Place};
use pepe_lib::keymap::Gesture;

use crate::{
    chrome::popup::msg::PopupMsg,
    chrome::setup::msg::SetupMsg,
    editor::panes::msg::{Keys, PanesMsg, TabDragStep},
    editor::texts::msg::{Edge, On, ScrollAfter, TextsMsg},
    files::disk::msg::DiskMsg,
    files::msg::FilesMsg,
    keymap::msg::KeymapMsg,
    lang::diag::msg::DiagMsg,
    lang::hints::msg::HintsMsg,
    lang::nav::msg::NavMsg,
    layout::msg::{LayoutMsg, Sizing as Border},
    lsp::language_servers::Places,
    paint::{HeadSpot, ModalSpot, Target, Zone},
    search::msg::SearchMsg,
    search::prompt::msg::PromptMsg,
    vcs::msg::VcsMsg,
    viewers::msg::ViewersMsg,
};

impl Dispatch for Mouse {
    /// Нажатие левой кнопки (C27 шаг 0): сначала закрыть то, мимо чего нажали, затем строка;
    /// строки старого пути закрывают сами, под кнопками-переключателями.
    fn press(&self, left: Left, layers: Layers, cx: &Cx, fx: &mut Fx<Mouse>) {
        if let Left::Old = left {
            return old(Pointer::Press(Button::Left), fx);
        }
        outside_first(self, layers, fx);
        let mods = self.mods;
        match left {
            Left::Field {
                id,
                at,
                clicks,
                setup: false,
            } => prompt_field(id, at, clicks, mods, fx),
            Left::Field { at, clicks, .. } => setup_field(at, clicks, mods, fx),
            Left::Line(row) => hit_press(row, mods, fx),
            Left::Text {
                place: Place::Peek,
                at,
                clicks,
            } => peek_press(at, clicks, mods, fx),
            Left::Text { place, at, clicks } => {
                text_press(Some((place, at, clicks)), mods, layers, fx)
            }
            Left::Missed if self.hot == Target::Peek => {}
            Left::Missed => text_press(None, mods, layers, fx),
            Left::Modal(spot) => modal_press(spot, fx),
            Left::Head(at) => head_press(at, fx),
            Left::Thumb(y) => {
                preview_leave(layers, fx);
                focus_editor(fx);
                thumb(y, true, fx);
            }
            Left::Answer(button) => answer(button, fx),
            Left::Sign(target) => sign_press(self, target, layers, cx, fx),
            Left::Panel(target) => self.panel(target, layers, cx, fx),
            Left::Old => {}
        }
    }

    /// Кнопки "назад" и "вперёд": шаг по истории переходов ("Вход действий").
    fn walk(&self, button: Button, fx: &mut Fx<Mouse>) {
        let act = match button {
            Button::Back => Act::NavBack,
            _ => Act::NavForward,
        };
        let context = Context::Global;
        fx.to(KeymapMsg::Act { act, context });
    }

    /// Шаг протяжки (C27 шаги 31, 32): только её владельцу.
    fn pull(&self, pull: Pull, cx: &Cx, fx: &mut Fx<Mouse>) {
        let at = pull.at;
        match self.drag {
            Some(Drag::Field { id, setup }) => {
                if let Some(char) = pull.char {
                    field_pull(id, setup, char, fx);
                }
            }
            Some(Drag::Text | Drag::Peek) => {
                if let Some((place, cursor)) = pull.place {
                    drag_to(place, cursor, pull.edge, fx);
                }
            }
            Some(Drag::Thumb) => thumb(at.1 - f64::from(cx.geometry.pane.0.top), true, fx),
            Some(Drag::Sizing(Sizing::Panes)) => pull_panes(at.0, fx),
            Some(Drag::Sizing(sizing)) => pull_border(sizing, at.0, cx, fx),
            Some(Drag::Tab { from, spot }) => tab_step(TabDragStep::Pull { at, from, spot }, fx),
            Some(Drag::Picture) => pan(at, fx),
            Some(Drag::Preview) => preview_drag(at, fx),
            Some(Drag::Head) => head_pull(at, fx),
            Some(Drag::Tree) => tree_pull(at, self.mods, cx, fx),
            None => {}
        }
    }

    /// Отпускание левой кнопки (C27 шаг 30): протяжка `drag` кончилась, её владельцу - одно
    /// сообщение; выделение после шагов у края встаёт по месту отпускания.
    fn release(&self, drag: Drag, pull: Pull, fx: &mut Fx<Mouse>) {
        match drag {
            Drag::Text => {
                if let Some((place, cursor)) = pull.place {
                    drag_to(place, cursor, None, fx);
                }
            }
            Drag::Thumb => thumb(0.0, false, fx),
            Drag::Head => popup_release(fx),
            Drag::Tab { .. } => tab_step(TabDragStep::Drop, fx),
            Drag::Picture | Drag::Preview => viewers_release(fx),
            Drag::Sizing(Sizing::Panes) => fx.redraw(),
            Drag::Tree => tree_release(Gesture::TreeCopy.held(self.mods), fx),
            Drag::Peek | Drag::Field { .. } | Drag::Sizing(_) => {}
        }
    }

    /// Esc при протяжке (C27 шаг 38): вкладку (`drag`) или строки дерева отменили.
    fn cancel(&self, drag: Option<Drag>, fx: &mut Fx<Mouse>) {
        match drag {
            Some(Drag::Tab { .. }) => tab_step(TabDragStep::Cancel, fx),
            _ => cancel_tree(fx),
        }
    }

    /// Строка 21: панель файлов (C29 шаги 5-7, 13); при открытом меню нажатие только закрывает
    /// его (строка 9).
    fn panel(&self, target: Target, layers: Layers, cx: &Cx, fx: &mut Fx<Mouse>) {
        if layers.has(Layer::Menu) {
            return;
        }
        match target {
            Target::Row(row) if layers.has(Layer::PromptList) => hit_press(row, self.mods, fx),
            Target::Row(row) => tree_row_press(row, self.mods, (self.window.x, self.window.y), fx),
            // Меню встаёт под кнопкой.
            Target::Head(spot @ HeadSpot::Add) => {
                if let Some(button) = cx.measure.hits().find(target) {
                    let rect = button.rect;
                    let at = (
                        f64::from(rect.left),
                        f64::from(rect.top) + rect.height as f64,
                    );
                    panel_head_press(spot, at, fx);
                }
            }
            // Клавиши у спрятанного дерева `Panes` отдаёт редактору сам (`Fact::Laid`).
            Target::Head(HeadSpot::Hide) => hide_panel(fx),
            Target::Rail => panel_files(fx),
            Target::Head(HeadSpot::Segment(0)) => close_listing(fx),
            Target::Head(_) => review_list(fx),
            _ => {}
        }
    }
}

/// Строки 1 и 9: нажатие мимо строки ввода и её списков (что закрыть - решает `Prompt`), мимо
/// открытого меню - оно закрыто; нажатие идёт дальше.
fn outside_first(mouse: &Mouse, layers: Layers, fx: &mut Fx<Mouse>) {
    let (target, float) = (mouse.hot, mouse.zone == Zone::Float);
    if (layers.has(Layer::Prompt) || layers.has(Layer::Peek)) && !target.of_prompt() && !float {
        fx.to(PromptMsg::Outside);
    }
    if layers.has(Layer::Menu) && !matches!(target, Target::Popup(_)) && !float {
        fx.to(PopupMsg::Close);
    }
}

/// Строка 2: поле строки ввода - курсор, слово, всё; с Shift - выделение до места.
fn prompt_field(id: usize, at: usize, clicks: usize, mods: Mods, fx: &mut Fx<Mouse>) {
    let extend = Gesture::Extend.held(mods);
    fx.to(PromptMsg::FieldPress {
        id,
        at,
        clicks,
        extend,
    });
}

/// Строка 2: поле поиска вкладки "Клавиши".
fn setup_field(at: usize, clicks: usize, mods: Mods, fx: &mut Fx<Mouse>) {
    let extend = Gesture::Extend.held(mods);
    fx.to(SetupMsg::FieldPress { at, clicks, extend });
}

/// Строка 31: протяжка выделения в поле ввода `id` (`setup` - поле вкладки "Клавиши") до символа
/// `at`.
fn field_pull(id: usize, setup: bool, at: usize, fx: &mut Fx<Mouse>) {
    match setup {
        true => setup_pull(at, fx),
        false => prompt_pull(id, at, fx),
    }
}

fn prompt_pull(id: usize, at: usize, fx: &mut Fx<Mouse>) {
    fx.to(PromptMsg::FieldPull { id, at });
}

fn setup_pull(at: usize, fx: &mut Fx<Mouse>) {
    fx.to(SetupMsg::FieldPull { at });
}

/// Строки 31 и 32: выделение в тексте или предпросмотре поиска тянется до места `at`; у края -
/// сначала прокрутка.
fn drag_to(place: Place, at: Cursor, edge: Option<Edge>, fx: &mut Fx<Mouse>) {
    fx.to(TextsMsg::DragTo { place, at, edge });
}

/// Строки 27, 30 и 31: ползунок полосы прокрутки на высоте `y` от верха области текста; `grab` -
/// кнопка зажата.
fn thumb(y: f64, grab: bool, fx: &mut Fx<Mouse>) {
    fx.to(TextsMsg::Thumb { y, grab });
}

/// Строка 10: нажатие мимо предпросмотра Markdown снимает его фокус.
fn preview_leave(layers: Layers, fx: &mut Fx<Mouse>) {
    if layers.has(Layer::Preview) {
        fx.to(ViewersMsg::PreviewLeave);
    }
}

/// Строка 25: нажатие в области редактора - клавиши редактору.
fn focus_editor(fx: &mut Fx<Mouse>) {
    fx.to(PanesMsg::Focus(Keys::Editor));
}

/// Строка 31: граница между панелями редактора - к точке окна `x`.
fn pull_panes(x: f64, fx: &mut Fx<Mouse>) {
    fx.to(PanesMsg::PullPanes { x });
}

/// Строка 31: граница панели файлов, предпросмотра или колонки авторов (от её левого края -
/// левого края полосы вкладок) - к точке окна `x`.
fn pull_border(sizing: Sizing, x: f64, cx: &Cx, fx: &mut Fx<Mouse>) {
    let (sizing, at) = match sizing {
        Sizing::Blame => (Border::Blame, x - f64::from(cx.geometry.strips.0.left)),
        Sizing::Aside => (Border::Preview, x),
        Sizing::Panel | Sizing::Panes => (Border::Panel, x),
    };
    fx.to(LayoutMsg::Pull { sizing, at });
}

/// Строки 30, 31 и 38: шаг протяжки вкладки.
fn tab_step(step: TabDragStep, fx: &mut Fx<Mouse>) {
    fx.to(PanesMsg::DragTab(step));
}

/// Строка 31: картинку тянут за указателем.
fn pan(at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(ViewersMsg::Pan { at });
}

/// Строка 31: выделение в предпросмотре Markdown тянется за указателем.
fn preview_drag(at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(ViewersMsg::PreviewDrag { at });
}

/// Строка 30: картинку или выделение в предпросмотре отпустили.
fn viewers_release(fx: &mut Fx<Mouse>) {
    fx.to(ViewersMsg::Release);
}

/// Строка 12: шапку окошка взяли в точке окна `at`.
fn head_press(at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(PopupMsg::HeadPress { at });
}

/// Строка 31: окошко едет за указателем.
fn head_pull(at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(PopupMsg::HeadPull { at });
}

/// Строка 30: шапку окошка отпустили.
fn popup_release(fx: &mut Fx<Mouse>) {
    fx.to(PopupMsg::Release);
}

/// Строка 38: протяжку строк дерева отменили.
/// Строка 31: нажатые строки дерева идут за указателем в точку окна `at`.
fn tree_pull(at: (f64, f64), mods: Mods, cx: &Cx, fx: &mut Fx<Mouse>) {
    let hits = cx.measure.hits();
    let over = match hits.pointer_hit(at).hot {
        Target::Row(row) => Some(row),
        _ => None,
    };
    let zone = hits.zone(at).unwrap_or(Zone::Pane);
    let copy = Gesture::TreeCopy.held(mods);
    fx.to(FilesMsg::Pull {
        at,
        over,
        zone,
        copy,
    });
}

/// Строка 30: нажатые строки дерева отпущены (`copy` - с Ctrl).
fn tree_release(copy: bool, fx: &mut Fx<Mouse>) {
    fx.to(FilesMsg::Release { copy });
}

/// Строка 21: строка дерева - клавиши дереву, нажатие `Files`.
fn tree_row_press(row: usize, mods: Mods, at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(PanesMsg::Focus(Keys::Tree));
    fx.to(FilesMsg::Press { row, mods, at });
}

/// Строка 21: кнопка шапки панели (`at` - низ кнопки): меню "+".
fn panel_head_press(spot: HeadSpot, at: (f64, f64), fx: &mut Fx<Mouse>) {
    fx.to(FilesMsg::Head { spot, at });
}

/// Строка 21: кнопка "спрятать панель".
fn hide_panel(fx: &mut Fx<Mouse>) {
    fx.to(LayoutMsg::FlipPanel);
}

/// Строка 21: полоска спрятанной панели - показать её, клавиши дереву (решает `Panes`).
fn panel_files(fx: &mut Fx<Mouse>) {
    fx.to(PanesMsg::PanelFiles);
}

/// Строка 21: сегмент "Файлы" шапки над списком найденного - снова дерево.
fn close_listing(fx: &mut Fx<Mouse>) {
    fx.to(PromptMsg::CloseListing);
}

/// Строка 21: сегмент изменённых файлов просмотра ветки (без просмотра `Vcs` ничего не делает).
fn review_list(fx: &mut Fx<Mouse>) {
    fx.to(VcsMsg::Review { list: true });
}

fn cancel_tree(fx: &mut Fx<Mouse>) {
    fx.to(FilesMsg::CancelDrag);
}

/// Строки 3 и 7: строка списка окошка или списка веток - выбор (с Shift - в соседней панели).
fn hit_press(row: usize, mods: Mods, fx: &mut Fx<Mouse>) {
    let shift = Gesture::Aside.held(mods);
    fx.to(PromptMsg::HitPress { row, shift });
}

/// Строка 5: предпросмотр окошка поиска по проекту - клавиши ему, нажатие тексту; Ctrl - файл
/// открыт насовсем и переход по слову.
fn peek_press(at: Cursor, clicks: usize, mods: Mods, fx: &mut Fx<Mouse>) {
    fx.to(PromptMsg::KeysTo { field: false });
    let place = Place::Peek;
    fx.to(TextsMsg::Press {
        place,
        at,
        clicks,
        mods,
    });
    if Gesture::Jump.held(mods) && clicks == 1 {
        fx.to(SearchMsg::Leave { at });
        fx.to(NavMsg::FollowLink);
    }
}

/// Строка 12: место открытого окошка - ему.
fn modal_press(spot: ModalSpot, fx: &mut Fx<Mouse>) {
    fx.to(PopupMsg::ModalPress(spot));
}

/// Строка 12: кнопка вопроса о файле без окошка - `Disk`.
fn answer(button: usize, fx: &mut Fx<Mouse>) {
    fx.to(DiskMsg::Answer(button));
}

/// Строки 10, 25 и 29: нажатие в тексте панели - фокус предпросмотра снят, клавиши редактору и
/// тексту под строкой поиска, нажатие тексту (`None` - места нет); Ctrl - переход, пока файл не
/// открывается.
fn text_press(
    pressed: Option<(Place, Cursor, usize)>,
    mods: Mods,
    layers: Layers,
    fx: &mut Fx<Mouse>,
) {
    if layers.has(Layer::Preview) {
        fx.to(ViewersMsg::PreviewLeave);
    }
    fx.to(PanesMsg::Focus(Keys::Editor));
    let Some((place, at, clicks)) = pressed else {
        return;
    };
    if layers.has(Layer::Search) {
        fx.to(PromptMsg::KeysTo { field: false });
    }
    fx.to(TextsMsg::Press {
        place,
        at,
        clicks,
        mods,
    });
    if Gesture::Jump.held(mods) && clicks == 1 && !layers.has(Layer::Opening) {
        fx.to(NavMsg::FollowLink);
    }
}

/// Строки 10, 25, 26 и 28: знак у строки - клавиши редактору, затем владельцу знака; списки мест
/// - у точки на полстроки ниже указателя.
fn sign_press(mouse: &Mouse, target: Target, layers: Layers, cx: &Cx, fx: &mut Fx<Mouse>) {
    if layers.has(Layer::Preview) {
        fx.to(ViewersMsg::PreviewLeave);
    }
    fx.to(PanesMsg::Focus(Keys::Editor));
    let line = cx.measure.line_height(cx.geometry.scale as f32) as f64;
    let below = Some((mouse.at.x, mouse.at.y + line / 2.0));
    match target {
        Target::Mark(line) => fx.to(DiagMsg::MarkClick(line)),
        Target::Sign(line) => fx.to(NavMsg::MarkClick { line, at: below }),
        Target::Contract(line, column) => {
            let at = Cursor { line, column };
            let (place, clicks, mods) = (Place::Pane(false), 1, Mods::NONE);
            fx.to(TextsMsg::Press {
                place,
                at,
                clicks,
                mods,
            });
            fx.to(NavMsg::Define {
                method: Places::Implementation,
                at: below,
                from: Some(at),
            });
        }
        Target::Fold(head, last) | Target::Plate(head, last) => fx.to(TextsMsg::Apply {
            on: On::Shown,
            command: Command::Fold(head, last),
            scroll: ScrollAfter::Stay,
        }),
        Target::Doc(line) => fx.to(HintsMsg::ToggleDoc(line)),
        _ => {}
    }
}
