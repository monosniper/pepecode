//! Клавиши, нажатия, перетаскивание и колесо экрана настроек.

use super::*;

impl SettingsScreen {
    /// Клавиша экрана (не поля): Esc закрывает, Tab - разделы, стрелки и страницы - строки,
    /// влево и вправо, Enter, пробел - значение или действие строки.
    pub(super) fn screen_key(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let Some((section, row)) = self.open.get(&()).map(|it| (it.section, it.row)) else {
            return;
        };
        match act {
            KeyAction::CommonCancel => return self.close(cx),
            // Показ вкладки открывает текст под экраном.
            KeyAction::TabsNext | KeyAction::TabsPrev => {
                self.close(cx);
                return cx.act(
                    crate::exec::input::Action::Key(act),
                    HitSpot::Keyboard,
                    crate::exec::view::EDITOR,
                );
            }
            KeyAction::FocusNext | KeyAction::FocusPrev => {
                let step = match act {
                    KeyAction::FocusPrev => SECTIONS.len() - 1,
                    _ => 1,
                };
                return self.show((section + step) % SECTIONS.len(), cx);
            }
            _ => {}
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
        let shape = (rows.len(), self.page(&inputs));
        let skip = |at: usize| rows[at].action == RowAction::Nothing;
        match pepe_lib::editor::list::next_selected(Some(act), row, shape, true, skip) {
            Some(row) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.row = row;
                }
                self.reveal(row, cx);
            }
            None if section == KEYS => {}
            None => match act {
                KeyAction::ChoicePrev => self.apply_row((section, row), (-1, None), cx),
                KeyAction::ChoiceNext => self.apply_row((section, row), (1, None), cx),
                _ => {}
            },
        }
    }

    /// Строка `row` раздела `section`: значение на шаг `step` (или карточка `card`) дальше
    /// нынешнего либо действие строки; строку "Окружения" решает `Requirements`.
    fn apply_row(
        &mut self,
        (section, row): (usize, usize),
        (step, card): (isize, Option<usize>),
        cx: &mut Cx<Self>,
    ) {
        if section == ENVIRONMENT {
            return cx.send(RequirementsMsg::Row(row));
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let rows = self.rows(section, &inputs, &EMPTY_INPUTS);
        let Some(act) = rows.get(row).map(|it| it.action) else {
            return;
        };
        match row_effect(act, step, card, &inputs.settings) {
            RowEffect::Store(key, value) => cx.send(ConfigMsg::Store(vec![(key, Some(value))])),
            RowEffect::OpenSettings | RowEffect::CheckCode(None) => cx.send(ConfigMsg::OpenFile),
            RowEffect::EditGitlab(text) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.gitlab = Some(Field::new(text));
                }
                self.sync(cx);
            }
            RowEffect::Connectors => self.check_connections(cx),
            RowEffect::CheckCode(Some(path)) => {
                self.close(cx);
                cx.send(ConfigMsg::OpenCheck(path));
            }
            RowEffect::AddCheck => {
                cx.send(ConfigMsg::AddCheck);
                self.close(cx);
            }
            RowEffect::Nothing => {}
        }
    }

    /// Нажатие по месту `spot`: идёт правка поля GitLab - набранное записывается (кроме нажатия в
    /// само поле); мимо вкладки "Клавиши" - её окошко записи закрыто; раздел, строка, закрытие,
    /// файл настроек, шапка.
    pub(super) fn click(
        &mut self,
        (spot, at, clicks): (Option<SettingsSpot>, Point, usize),
        cx: &mut Cx<Self>,
    ) {
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let section = open.section;
        let editing = matches!(spot, Some(SettingsSpot::Field(_))) && open.gitlab.is_some();
        if !editing {
            self.submit_gitlab(cx);
        }
        let keys = matches!(spot, Some(SettingsSpot::Spot(SettingsPart::Keys(_))));
        if !keys && let Some(open) = self.open.get_mut(&(), cx) {
            open.keys.close_popup();
        }
        match spot {
            Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => self.press_key_spot(spot, cx),
            Some(SettingsSpot::Spot(SettingsPart::Section(section))) => self.show(section, cx),
            Some(SettingsSpot::Spot(SettingsPart::Row(row, part))) => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.row = row;
                }
                let change = match part {
                    Some(RowPart::Less) => (-1, None),
                    Some(RowPart::More) | None => (1, None),
                    Some(RowPart::Pick(card)) => (1, Some(card)),
                };
                self.apply_row((section, row), change, cx);
            }
            Some(SettingsSpot::Field(index)) => self.field_press((index, at, clicks), cx),
            Some(SettingsSpot::Spot(SettingsPart::Close | SettingsPart::Outside)) => self.close(cx),
            Some(SettingsSpot::Spot(SettingsPart::File)) => cx.send(ConfigMsg::OpenFile),
            Some(SettingsSpot::Spot(SettingsPart::Head)) => {
                if clicks > 1 {
                    self.dialog_offset.remove(&(), cx);
                    if let Some(open) = self.open.get_mut(&(), cx) {
                        open.last_drag_point = None;
                    }
                } else if let Some(open) = self.open.get_mut(&(), cx) {
                    open.last_drag_point = Some(at);
                    cx.capture_pointer(PointerCapture::MoveDialog);
                }
            }
            None => {}
        }
        self.sync(cx);
    }

    /// Нажатие в поле: поиск вкладки "Клавиши" или поле узла GitLab (поле не правится - строка).
    fn field_press(&mut self, (index, at, clicks): (usize, Point, usize), cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (section, editing) = (open.section, open.gitlab.is_some());
        if section != KEYS && !editing {
            if let Some(open) = self.open.get_mut(&(), cx) {
                open.row = index;
            }
            return self.apply_row((section, index), (1, None), cx);
        }
        let Some(spot) = self.field_layout(open, &inputs, index, cx.now) else {
            return;
        };
        let by = (inputs.views.fonts(), inputs.style.scale);
        let extend = cx
            .read::<HeldModifiers>(&())
            .is_some_and(|mods| mods.has(pepe_ui::keys::Mods::SHIFT));
        if let Some(open) = self.open.get_mut(&(), cx) {
            if section == KEYS {
                open.keys.close_popup();
            }
            let field = match open.gitlab.as_mut() {
                Some(field) => field,
                None => open.keys.field_mut(),
            };
            field.press((at.x, spot), (clicks, extend), by);
            open.pressed = Some(spot);
            cx.capture_pointer(PointerCapture::FieldSelection);
        }
    }

    /// Перетаскивание: за шапку экран движется за указателем в пределах окна; поля - выделение.
    pub(super) fn drag(&mut self, at: Point, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let room = window(&inputs.views);
        let by = (inputs.views.fonts(), inputs.style.scale);
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        if let Some(spot) = open.pressed {
            let field = match open.gitlab.as_mut() {
                Some(field) => field,
                None => open.keys.field_mut(),
            };
            return field.drag_selection((at.x, spot), by);
        }
        let Some(from) = open.last_drag_point.replace(at) else {
            return;
        };
        let offset = self.offset();
        let shift = (
            offset.0 + (at.x - from.x) as f32,
            offset.1 + (at.y - from.y) as f32,
        );
        let offset = DialogOffset(SettingsLayout::new(inputs.style, room, shift).shift);
        self.dialog_offset.insert((), offset, cx);
    }

    /// Колесо над колонкой раздела: сдвиг с плавной прокруткой до края.
    pub(super) fn wheel(
        &mut self,
        wheel: (winit::event::MouseScrollDelta, winit::event::TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (total, view, spans) = self.extent(open, &inputs);
        let line = f64::from(pepe_ui::draw::line_height(inputs.style.scale.ui) as u32);
        let now = cx.now;
        if let Some(open) = self.open.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &spans,
                page: 1,
                view,
                max_top: (total - view).max(0.0),
            };
            open.list_scroll.wheel(wheel, line, rows, now);
        }
    }

    /// Зажатые модификаторы для подписи записи сочетания.
    pub(super) fn held_modifiers(views: &ViewReader) -> pepe_ui::keys::Mods {
        views
            .read::<HeldModifiers>(&())
            .copied()
            .unwrap_or(pepe_ui::keys::Mods::NONE)
    }
}
