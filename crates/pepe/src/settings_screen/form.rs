//! Строки разделов и экран: рисунок, попадание, колонка раздела.

use super::*;

impl SettingsScreen {
    /// Строки раздела `section` с чужим `around` (у "Окружения" - строки `Need`).
    pub(super) fn rows(
        &self,
        section: usize,
        sees: &ScreenInputs,
        around: &RowInputs,
    ) -> Vec<SettingRow<RowAction>> {
        if section == ENVIRONMENT {
            let needs = sees
                .seen
                .read::<Environment>(&())
                .and_then(Option::as_deref);
            let rows = need::rows(needs).into_iter();

            return rows
                .map(|row| SettingRow {
                    label: row.label,
                    caption: row.caption,
                    control: row.control,
                    action: match row.action {
                        need::Row::Nothing => RowAction::Nothing,
                        _ => RowAction::Requirement,
                    },
                })
                .collect();
        }
        let cards = self.cards.as_ref();

        rows::rows(section, &sees.settings, (cards, &self.report), around)
    }

    /// Строки раздела, какими их видит пользователь: подписи клавиш, серверы, набранное.
    pub(super) fn shown_rows(
        &self,
        open: &OpenScreen,
        sees: &ScreenInputs,
    ) -> Vec<SettingRow<RowAction>> {
        let label = |act: KeyAction| sees.look.keys.get(act).to_owned();
        let served = |module: usize| sees.seen.read::<LanguageServer>(&module).cloned();
        let typed = open.gitlab.as_ref().map(Field::text);
        let around = RowInputs {
            keys: &label,
            served: &served,
            typed_gitlab: typed,
        };

        self.rows(open.section, sees, &around)
    }

    /// Карточки стилей - под тему действующих настроек.
    pub(super) fn update_cards(&mut self, now: &Settings) {
        if (self.cards.as_ref()).is_none_or(|(theme, _)| *theme != now.theme_name) {
            let cards = style_cards(Theme::named(&now.theme_name).unwrap_or(now.theme));
            self.cards = Some((now.theme_name.clone(), cards));
        }
    }

    /// Экран для рисунка и попадания.
    pub(super) fn form<'a, R>(
        &self,
        open: &OpenScreen,
        (sees, now): (&'a ScreenInputs, Instant),
        body: Body<'a, R>,
        editing: Option<InputView<'a>>,
    ) -> SettingsView<'a, R> {
        SettingsView {
            sections: &SECTIONS,
            section: open.section,
            body,
            pinned: 0,
            picked: open.row,
            scroll: open.sight.drawn_top(now) as f32,
            file: &sees.file,
            editing,
            shift: self.dialog_offset,
        }
    }

    /// Нарисованный экран: что под точкой `at`.
    pub(super) fn spot(
        &self,
        open: &OpenScreen,
        (sees, now): (&ScreenInputs, Instant),
        at: Point,
    ) -> Option<SettingsSpot> {
        let fonts = sees.seen.fonts();
        let place = SettingsLayout::new(sees.look, window(&sees.seen), self.dialog_offset);
        let mut out = DrawList::default();
        let pen = Pen {
            out: &mut out,
            look: sees.look,
            fonts,
        };
        let at = (at.x, at.y);
        match open.section {
            KEYS => {
                let view = keys::view(open, sees);
                let form = self.form(open, (sees, now), Body::<()>::Keys(&view), None);

                place.under(&pen, &form, at)
            }
            _ => {
                let rows = self.shown_rows(open, sees);
                let form = self.form(open, (sees, now), Body::Rows(&rows), None);

                place.under(&pen, &form, at)
            }
        }
    }

    /// Поле строки `index` или поиска вкладки в точках окна.
    pub(super) fn field_spot(
        &self,
        open: &OpenScreen,
        sees: &ScreenInputs,
        index: usize,
        now: Instant,
    ) -> Option<FieldLayout> {
        let fonts = sees.seen.fonts();
        let place = SettingsLayout::new(sees.look, window(&sees.seen), self.dialog_offset);
        let mut out = DrawList::default();
        let pen = Pen {
            out: &mut out,
            look: sees.look,
            fonts,
        };
        match open.section {
            KEYS => {
                let view = keys::view(open, sees);
                let form = self.form(open, (sees, now), Body::<()>::Keys(&view), None);

                place.field(&pen, &form, index)
            }
            _ => {
                let rows = self.shown_rows(open, sees);
                let form = self.form(open, (sees, now), Body::Rows(&rows), None);

                place.field(&pen, &form, index)
            }
        }
    }

    /// Колонка раздела: высота, видимая часть, места строк.
    pub(super) fn extent(
        &self,
        open: &OpenScreen,
        sees: &ScreenInputs,
    ) -> (f64, f64, Vec<(f64, f64)>) {
        let (area, ui) = (
            pepe_ui::draw::pen::settings_area(
                {
                    let room = window(&sees.seen);
                    (room.width, room.height)
                },
                sees.look.scale.ui,
            ),
            sees.look.scale.ui,
        );
        if open.section == KEYS {
            let view = keys::view(open, sees);
            let (total, visible) = pepe_ui::draw::pen::keys_extent(ui, &view, area);
            let spans = (0..view.lines.len())
                .map(|line| pepe_ui::draw::pen::keys_span(ui, &view, line).unwrap_or_default())
                .map(|(from, to)| (f64::from(from), f64::from(to)))
                .collect();

            return (f64::from(total), f64::from(visible), spans);
        }
        let rows = self.rows(open.section, sees, &EMPTY_INPUTS);
        let (total, visible) = pepe_ui::draw::pen::form_extent(ui, (&rows, 0), area);
        let spans = (0..rows.len())
            .map(|row| pepe_ui::draw::pen::form_span(ui, (&rows, 0, row), area).unwrap_or_default())
            .map(|(from, to)| (f64::from(from), f64::from(to)))
            .collect();

        (f64::from(total), f64::from(visible), spans)
    }

    /// Строка `row` раздела видна.
    pub(super) fn reveal(&mut self, row: usize, cx: &mut Cx<Self>) {
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let Some(open) = self.open.get(&()) else {
            return;
        };
        let (total, view, spans) = self.extent(open, &sees);
        let now = cx.now;
        if let Some(open) = self.open.get_mut(&(), cx) {
            let rows = Rows::Uneven {
                edges: &spans,
                page: 1,
                view,
                max_top: (total - view).max(0.0),
            };
            if row < spans.len() {
                open.sight.show(row, rows, now);
            }
        }
    }

    /// Строк 32 в видимой части колонки: страница PgUp и PgDn.
    pub(super) fn page(&self, sees: &ScreenInputs) -> usize {
        let room = window(&sees.seen);
        let ui = sees.look.scale.ui;
        let area = pepe_ui::draw::pen::settings_area((room.width, room.height), ui);
        let (_, view) = pepe_ui::draw::pen::form_extent::<()>(ui, (&[], 0), area);

        (view / (pepe_ui::draw::pen::FORM_ROW * ui)).max(1.0) as usize
    }
}
