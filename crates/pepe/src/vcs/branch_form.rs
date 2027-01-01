//! Окошко, в котором ветке дают имя: новая ветка от текущей, от свежей основной или от выбранной и
//! новое имя прежней.

use std::time::Instant;

use pepe_lib::{
    editor::scroll::wheel_of,
    vcs::{git::is_branch, repository::LocalBranch},
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{BranchForm, BranchFormFocus, BranchFormLayout, BranchFormSpot, Painter},
    },
    text::{Phrase, UiText, t},
};

use super::{
    Vcs,
    msg::{BranchBase, VcsMsg},
};
use crate::{
    config::view::Style,
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point, Rect,
            Window,
        },
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupRequest},
    },
    widget::{
        concat_actions,
        field::{self, Field},
        scroll::BodyScroll,
        with_measuring_pen,
    },
};

pub(super) const FORM_AREA: AreaKey = AreaKey {
    component: ComponentId::Vcs,
    area: AreaId::Modal,
};

const BASE_MENU: RequestSlot = RequestSlot::new("branch-base");

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListAccept,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Что делает окошко.
#[derive(Clone, Debug, PartialEq)]
enum FormPurpose {
    New { base: BranchBase, switches: bool },
    Rename(String),
}

pub(super) struct BranchFormState {
    number: u64,
    purpose: FormPurpose,
    field: Field,
    focus: BranchFormFocus,
    scroll: BodyScroll,
}

/// Почему имя `name` не годится новой ветке.
fn name_error(name: &str, locals: &[LocalBranch], old_name: Option<&str>) -> Option<UiText> {
    match () {
        () if name.is_empty() => None,
        () if name.contains(char::is_whitespace) => Some(UiText::SpaceInBranch),
        () if !is_branch(name) => Some(UiText::BadBranch),
        () if old_name != Some(name) && locals.iter().any(|branch| branch.name == name) => {
            Some(UiText::BranchTaken)
        }
        () => None,
    }
}

impl ComputeView<Area> for BranchFormState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTIONS,
            // Список, из которого выбирают начало ветки, открывается над окошком.
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: false,
                above_backdrop: true,
            })
        }
    }
}

impl ComputeView<Place> for BranchFormState {
    /// Занимает всё окно: под окошком затемнение.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let window = views.read::<Window>(&());

        window.map_or(PlaceView::default(), |window| {
            Rect::new(0.0, 0.0, window.width, window.height).into()
        })
    }
}

/// Как подписано то, от чего отводят ветку: имя и пояснение; `current` - текущая ветка.
fn base_label(base: &BranchBase, current: &str) -> (String, &'static str) {
    match base {
        BranchBase::Current => (current.to_owned(), t(UiText::CurrentBranchBase)),
        BranchBase::Main(branch) => (branch.to_string(), t(UiText::FreshFromServer)),
        BranchBase::Local(name) => (name.clone(), ""),
        BranchBase::Remote(branch) => (branch.name.clone(), ""),
    }
}

impl Vcs {
    pub(super) fn open_new_branch(&mut self, base: BranchBase, cx: &mut Cx<Self>) {
        let purpose = FormPurpose::New {
            base,
            switches: true,
        };
        self.open_form(purpose, Field::new(""), cx);
    }

    pub(super) fn open_rename(&mut self, name: String, cx: &mut Cx<Self>) {
        let mut field = Field::new(name.clone());
        field.select(0, name.chars().count());
        self.open_form(FormPurpose::Rename(name), field, cx);
    }

    fn open_form(&mut self, purpose: FormPurpose, field: Field, cx: &mut Cx<Self>) {
        if !self.local_branches.has_repo() {
            return cx.refuse(UiText::NoRepository);
        }
        self.opened_count += 1;
        let form = BranchFormState {
            number: self.opened_count,
            purpose,
            field,
            focus: BranchFormFocus::Name,
            scroll: BodyScroll::default(),
        };
        self.branch_form.insert((), form, cx);
        cx.focus(FORM_AREA);
    }

    fn form_error(&self, form: &BranchFormState) -> Option<UiText> {
        let old_name = match &form.purpose {
            FormPurpose::Rename(name) => Some(name.as_str()),
            FormPurpose::New { .. } => None,
        };

        name_error(form.field.text(), &self.local_branches.locals, old_name)
    }

    fn with_form<R>(&self, callback: impl FnOnce(&BranchForm) -> R) -> Option<R> {
        let form = self.branch_form.get(&())?;
        let error = self.form_error(form);
        let current = &self.local_branches.current_branch;
        let changed_count = self.changed_file_count();
        let stay_note = match changed_count {
            0 => String::new(),
            count => Phrase::EditsStay(count).to_string(),
        };
        let base_name;
        let (title, accept, base, check, note) = match &form.purpose {
            FormPurpose::New { base, switches } => {
                let (name, about) = base_label(base, current);
                base_name = name;

                (
                    UiText::NewBranchTitle,
                    UiText::CreateButton,
                    Some((t(UiText::BranchFrom), &*base_name, about)),
                    Some((t(UiText::SwitchToNew), *switches)),
                    if *switches { &*stay_note } else { "" },
                )
            }
            FormPurpose::Rename(_) => (
                UiText::RenameBranchTitle,
                UiText::RenameButton,
                None,
                None,
                "",
            ),
        };

        Some(callback(&BranchForm {
            title: t(title),
            base,
            name_label: t(UiText::Name),
            input: form.field.input(),
            error: error.map_or("", t),
            fix: match error {
                Some(UiText::SpaceInBranch) => t(UiText::ReplaceSpaces),
                _ => "",
            },
            check,
            note,
            cancel: t(UiText::Cancel),
            accept: t(accept),
            can_accept: error.is_none() && !form.field.text().is_empty(),
            focus: form.focus,
            scroll_top: form.scroll.top(),
        }))
    }

    fn with_form_layout<R>(
        &self,
        views: &ViewReader,
        callback: impl FnOnce(&Painter, &BranchForm, &BranchFormLayout) -> R,
    ) -> Option<R> {
        let area = views.place(&FORM_AREA)?.1.rect.area();

        self.with_form(|form| {
            with_measuring_pen(views.style(), views.fonts(), |painter| {
                let layout = BranchFormLayout::new(painter, form, area);

                callback(painter, form, &layout)
            })
        })
    }

    /// Части окошка по порядку обхода.
    fn form_parts(&self) -> Vec<BranchFormFocus> {
        let is_new = (self.branch_form.get(&()))
            .is_some_and(|form| matches!(form.purpose, FormPurpose::New { .. }));
        let parts = [
            (BranchFormFocus::Name, true),
            (BranchFormFocus::Check, is_new),
            (BranchFormFocus::Cancel, true),
            (BranchFormFocus::Accept, true),
            (BranchFormFocus::Base, is_new),
        ];

        (parts.into_iter())
            .filter_map(|(part, is_shown)| is_shown.then_some(part))
            .collect()
    }

    fn move_form_focus(&mut self, step: isize, cx: &mut Cx<Self>) {
        let parts = self.form_parts();
        if let Some(form) = self.branch_form.get_mut(&(), cx) {
            let index = parts.iter().position(|part| *part == form.focus);
            let index = index.unwrap_or(0) as isize + step;
            form.focus = parts[index.rem_euclid(parts.len() as isize) as usize];
        }
        self.reveal_focus(cx);
    }

    /// Прокручивает тело низкого окошка к части, у которой клавиши.
    fn reveal_focus(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let shown = self.with_form_layout(&views, |_, form, layout| {
            Some((layout.focus_span(form.focus)?, layout.body.clone()))
        });
        if let Some((form, (span, body))) = self.branch_form.get_mut(&(), cx).zip(shown.flatten()) {
            form.scroll.reveal(span, &body);
        }
    }

    fn toggle_switches(&mut self, cx: &mut Cx<Self>) {
        if let Some(form) = self.branch_form.get_mut(&(), cx)
            && let FormPurpose::New { switches, .. } = &mut form.purpose
        {
            *switches = !*switches;
        }
    }

    /// Открывает список того, от чего можно отвести ветку.
    fn ask_base(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let corner = self.with_form_layout(&views, |_, _, layout| layout.base_corner());
        let Some((left, top)) = corner.flatten() else {
            return;
        };
        let bases = self.bases();
        let item = |base: &BranchBase| {
            let (text, detail) = base_label(base, &self.local_branches.current_branch);

            Item {
                text,
                detail: detail.into(),
                icon: Some(ItemIcon::Action(pepe_ui::draw::Icon::Branch)),
                ..Item::default()
            }
        };
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(Point {
                x: left.into(),
                y: top.into(),
            }),
            items: bases.iter().map(item).collect(),
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(request), BASE_MENU, move |reply| {
            VcsMsg::BaseChosen(bases.clone(), reply)
        });
    }

    /// Текущая ветка, основная с сервера и выбранная, если она другая.
    fn bases(&self) -> Vec<BranchBase> {
        let mut bases = vec![BranchBase::Current];
        bases.extend(
            self.local_branches
                .main_branch
                .clone()
                .map(BranchBase::Main),
        );
        if let Some(BranchFormState {
            purpose: FormPurpose::New { base, .. },
            ..
        }) = self.branch_form.get(&())
            && !bases.contains(base)
        {
            bases.push(base.clone());
        }

        bases
    }

    pub(super) fn base_chosen(
        &mut self,
        bases: &[BranchBase],
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(PopupAnswer::Item { item, .. }) = reply else {
            return;
        };
        if let Some(form) = self.branch_form.get_mut(&(), cx)
            && let FormPurpose::New { base, .. } = &mut form.purpose
            && let Some(chosen_base) = bases.get(item)
        {
            *base = chosen_base.clone();
            form.focus = BranchFormFocus::Name;
        }
    }

    fn submit_form(&mut self, cx: &mut Cx<Self>) {
        let can_accept = self.with_form(|form| form.can_accept).unwrap_or(false);
        if !can_accept {
            return;
        }
        let Some(form) = self.branch_form.remove(&(), cx) else {
            return;
        };
        let name = form.field.text().to_owned();
        match form.purpose {
            FormPurpose::New { base, switches } => self.start_creation(name, base, switches, cx),
            FormPurpose::Rename(old_name) if old_name == name => {}
            FormPurpose::Rename(old_name) => self.rename_branch(old_name, name, cx),
        }
    }

    /// Предлагает ли окошко замену пробелов в имени.
    fn has_form_fix(&self) -> bool {
        (self.branch_form.get(&()))
            .is_some_and(|form| self.form_error(form) == Some(UiText::SpaceInBranch))
    }

    /// Заменяет пробелы в имени дефисами.
    fn fix_name(&mut self, cx: &mut Cx<Self>) {
        if let Some(form) = self.branch_form.get_mut(&(), cx) {
            let words: Vec<&str> = form.field.text().split_whitespace().collect();
            let name = words.join("-");
            form.field.set(name);
            form.focus = BranchFormFocus::Name;
        }
    }

    /// Нажимает часть окошка, у которой клавиши или указатель.
    fn press_form(&mut self, part: BranchFormFocus, cx: &mut Cx<Self>) {
        match part {
            BranchFormFocus::Base => self.ask_base(cx),
            BranchFormFocus::Check => self.toggle_switches(cx),
            BranchFormFocus::Cancel => _ = self.branch_form.remove(&(), cx),
            // Предложенную замену принимают там же, где набирают имя.
            BranchFormFocus::Name if self.has_form_fix() => self.fix_name(cx),
            BranchFormFocus::Name | BranchFormFocus::Accept => self.submit_form(cx),
        }
    }

    fn form_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some((focus, number)) = (self.branch_form.get(&())).map(|it| (it.focus, it.number))
        else {
            return;
        };
        match action {
            KeyAction::CommonCancel => _ = self.branch_form.remove(&(), cx),
            KeyAction::FocusNext => self.move_form_focus(1, cx),
            KeyAction::FocusPrev => self.move_form_focus(-1, cx),
            // Enter на флажке создаёт ветку: переключает его пробел.
            KeyAction::ListAccept if focus == BranchFormFocus::Check => self.submit_form(cx),
            KeyAction::ListAccept => self.press_form(focus, cx),
            _ if focus == BranchFormFocus::Name => {
                if let Some(form) = self.branch_form.get_mut(&(), cx) {
                    form.field.act_with_clipboard(
                        action,
                        move |clipboard| VcsMsg::Pasted(number, clipboard),
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn form_pasted(&mut self, number: u64, text: &str, cx: &mut Cx<Self>) {
        if let Some(form) = self.branch_form.get_mut(&(), cx)
            && form.number == number
        {
            form.field.paste(text);
        }
    }

    fn form_press(&mut self, spot: BranchFormSpot, x: f64, clicks: usize, cx: &mut Cx<Self>) {
        match spot {
            BranchFormSpot::Close => _ = self.branch_form.remove(&(), cx),
            BranchFormSpot::Base => self.press_form(BranchFormFocus::Base, cx),
            BranchFormSpot::Check => self.press_form(BranchFormFocus::Check, cx),
            BranchFormSpot::Cancel => self.press_form(BranchFormFocus::Cancel, cx),
            BranchFormSpot::Accept => self.press_form(BranchFormFocus::Accept, cx),
            BranchFormSpot::Fix => self.fix_name(cx),
            BranchFormSpot::Name => {
                self.with_name_field(x, cx, |field, pointer, metrics| {
                    field.press(pointer, (clicks, false), metrics);
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
        }
    }

    fn with_name_field(
        &mut self,
        x: f64,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(
            &mut Field,
            (f64, pepe_ui::draw::FieldLayout),
            (&pepe_ui::draw::Fonts, pepe_ui::draw::Scale),
        ),
    ) {
        let views = cx.views();
        let layout = self.with_form_layout(&views, |painter, _, layout| layout.name_field(painter));
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some((form, layout)) = self.branch_form.get_mut(&(), cx).zip(layout) {
            form.focus = BranchFormFocus::Name;
            apply(&mut form.field, (x, layout), (fonts, scale));
        }
    }

    pub(super) fn form_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.form_action(action, cx),
            Input::Text(text) => {
                let Some(form) = self.branch_form.get_mut(&(), cx) else {
                    return;
                };
                let focus = form.focus;
                if focus == BranchFormFocus::Name {
                    form.field.insert_typed(&text);
                } else if matches!(&text, pepe_lib::editor::input_field::TextInput::Typed(text)
                    if text == " ")
                {
                    self.press_form(focus, cx);
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::BranchForm(spot),
                clicks,
            } => self.form_press(spot, at.x, clicks, cx),
            Input::Drag {
                at,
                spot: HitSpot::BranchForm(BranchFormSpot::Name),
                ..
            } => self.with_name_field(at.x, cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => {
                let line = cx.style().line() as f32;
                let wheel = wheel_of(delta, phase, line.into());
                let views = cx.views();
                let body = self.with_form_layout(&views, |_, _, layout| layout.body.clone());
                if let Some((form, body)) = self.branch_form.get_mut(&(), cx).zip(body) {
                    form.scroll.wheel(wheel, line, &body);
                }
            }
            _ => {}
        }
    }

    pub(super) fn form_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let spot = self.with_form_layout(views, |_, _, layout| layout.under((at.x, at.y)))?;

        Some(match spot {
            Some(spot) => HitInfo {
                spot: HitSpot::BranchForm(spot),
                cursor_icon: match spot {
                    BranchFormSpot::Name => CursorIcon::Text,
                    _ => CursorIcon::Pointer,
                },
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        })
    }

    pub(super) fn form_paint(
        &self,
        rect: Rect,
        _: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let hovered = match views.hovered_spot(&FORM_AREA) {
            Some(HitSpot::BranchForm(spot)) => Some(spot),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        self.with_form(|form| {
            BranchFormLayout::new(painter, form, rect.area()).paint(painter, form, hovered);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_before_git_sees_them() {
        let locals = [LocalBranch {
            name: "main".into(),
            ..LocalBranch::default()
        }];
        let error = |name, old_name| name_error(name, &locals, old_name);
        assert_eq!(error("feature/x", None), None);
        assert_eq!(error("", None), None);
        assert_eq!(error("a b", None), Some(UiText::SpaceInBranch));
        assert_eq!(error("a..b", None), Some(UiText::BadBranch));
        assert_eq!(error("a.lock", None), Some(UiText::BadBranch));
        assert_eq!(error("main", None), Some(UiText::BranchTaken));
        assert_eq!(error("main", Some("main")), None);
        assert_eq!(error("main", Some("dev")), Some(UiText::BranchTaken));
    }
}
