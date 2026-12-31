//! Окошко поиска по проекту: поле запроса с переключателями, поле замены, список найденного и место
//! под предпросмотр.

use std::borrow::Cow;

use super::{
    super::{
        FieldState, FilledButton, FilledButtonKind, FindSpot, LIST_FOOTER_HEIGHT, Painter,
        RowBackground, Surface,
        button::{QUIET, QuietButton},
        find::{QUERY_FIELD, REPLACE_FIELD, switch_rects},
        list::FOOT_PAD,
        visible_rows,
    },
    FinderSpot, KEYS, ListArea, row_state,
    scope::{DIRECTORY_FIELD, MASK_FIELD, PILL, SCOPE_ROW, ScopeLayout, ScopeSpot, ScopeView},
};
use crate::{
    draw::{
        Face, FieldLayout, Fit, FloatingShape, Icon, PixelRect, Rect, Size,
        buttons::{FindButton, SearchToggle},
        geom::scaled,
        parts::{
            button::CHECK, field::FieldBorder, find::switches::switches_width, finder::LIST_PAD,
        },
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

/// Раскладка окошка поиска по проекту. Места отсчитываются от угла области редактора.
pub struct GrepLayout {
    pub rect: Rect,
    query: FieldLayout,
    /// Плашка в поле запроса; `None` - поиск не сужен.
    pill: Option<Rect>,
    scope: ScopeLayout,
    replace: Option<(FieldLayout, Rect)>,
    switches: [(SearchToggle, Rect); 3],
    body: Rect,
    pub list: ListArea,
    preview_header: Rect,
    /// Помещается ли в шапке предпросмотра строка.
    has_preview_header: bool,
    /// Кнопка "Открыть" над предпросмотром; `None` - для неё нет места.
    open_button: Option<Rect>,
    /// Область предпросмотра; пустая, если места под него нет.
    pub preview: PixelRect,
    /// `None` - в низком окне места подвалу нет.
    footer: Option<Rect>,
    /// Кнопка "Заменить в проекте" в подвале; `None` - окно уже открыто заменой или нет места.
    replace_mode_button: Option<Rect>,
    area_width: usize,
}

impl GrepLayout {
    /// Раскладывает окошко посередине области `area`.
    pub fn new(painter: &Painter, area: PixelRect, shape: GrepShape) -> Self {
        let scale = painter.style.scale;
        let margin = scale.size(GREP_MARGIN);
        let width = painter
            .scaled(GREP_WIDTH)
            .min(area.width.saturating_sub(2 * margin) as f32);
        let height = scale
            .size(GREP_HEIGHT)
            .min(area.height.saturating_sub(2 * margin));
        let rect = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as i32 - height as i32) / 2).max(0),
            width,
            height,
        };
        let (padding, gap) = (painter.scaled(12.0), painter.scaled(8.0));
        let top = rect.top + scale.size(HEADER_HEIGHT) as i32;
        let full_field = Rect {
            left: rect.left + padding,
            top,
            width: width - 2.0 * padding - switches_width(scale) - gap,
            height: scale.size(FIELD),
        };
        let widest_status = Phrase::MatchesInFiles {
            matches: 99_999,
            has_more: true,
            files: 9_999,
        };
        let status_width = painter.width(Face::Small, &widest_status.to_string());
        let text_left = full_field.left + painter.scaled(32.0);
        let mut query = FieldLayout {
            rect: full_field,
            text: (
                text_left,
                (full_field.right() - status_width - painter.scaled(20.0) - text_left).max(0.0),
            ),
            face: Face::Plain,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        };
        let replace = shape.has_replace.then(|| {
            let cut_width = (full_field.width + gap) / 2.0;
            query.rect.width -= cut_width;
            query.text.1 = (query.text.1 - cut_width).max(0.0);
            let label = (None, t(UiText::ReplaceAll), None);
            let width = painter.solid_width(FIELD, label);
            // В узком окне кнопка, которой не хватило места, пропадает.
            let has_button = width <= full_field.width;
            let width = if has_button { width } else { 0.0 };
            let button = Rect {
                left: full_field.right() - width,
                width,
                ..full_field
            };
            let left = query.rect.right() + gap;
            let field_width = button.left - gap - left;
            let field = FieldLayout {
                rect: Rect {
                    left,
                    width: field_width.max(0.0),
                    ..full_field
                },
                text: (
                    left + painter.scaled(10.0),
                    (field_width - painter.scaled(20.0)).max(0.0),
                ),
                ..query
            };

            (field, button)
        });
        let status_width = painter.width(Face::Small, shape.status) + painter.scaled(PILL_GAP);
        let right = query.rect.right() - painter.scaled(8.0);
        let query_room = (right - status_width - painter.scaled(10.0) - text_left).max(0.0);
        // Место отведено под самую длинную сводку, но в узком поле запрос важнее.
        let min_query = painter.scaled(MIN_QUERY);
        query.text.1 = query.text.1.max(query_room.min(min_query));
        // В узком поле плашка обрезается, а если и на это нет места, о сужении говорит строка
        // параметров под полем.
        let pill_room = query_room - min_query;
        let has_pill = !shape.summary.is_empty() && pill_room >= painter.scaled(MIN_PILL);
        let pill = has_pill.then(|| {
            let width = painter.pill_width(shape.summary).min(pill_room);
            query.text.1 = query_room - width;
            let pill_height = scale.size(PILL);

            Rect {
                left: right - width,
                top: top + (full_field.height as i32 - pill_height as i32) / 2,
                width,
                height: pill_height,
            }
        });
        let scope_row = Rect {
            top: top + (scale.size(FIELD) + scale.size(FIELD_GAP)) as i32,
            width: width - 2.0 * padding,
            height: scale.size(SCOPE_ROW),
            ..full_field
        };
        let footer_height = scale.size(LIST_FOOTER_HEIGHT);
        let body = Rect {
            left: rect.left,
            top: top + scale.size(FIELD_BAND) as i32,
            width: painter.scaled(LIST_WIDTH).min(width * 0.4).max(0.0),
            height: grep_body(scale.ui, area.height),
        };
        let header_height = scale.size(PREVIEW_HEADER_HEIGHT).min(body.height);
        let has_preview_header = header_height == scale.size(PREVIEW_HEADER_HEIGHT);
        let preview_header = Rect {
            left: rect.left + body.width,
            width: rect.right() - (rect.left + body.width),
            height: header_height,
            ..body
        };
        let preview = PixelRect {
            left: preview_header.left as usize,
            top: (body.top + header_height as i32).max(0) as usize,
            width: preview_header.width.max(0.0) as usize,
            height: body.height - header_height,
        };
        let has_preview = preview.height >= painter.style.line() && preview_header.width >= 1.0;
        let row_height = scale.size(ROW);
        let footer_top = rect.top + height as i32 - footer_height as i32;
        let footer = (footer_top >= body.top).then_some(Rect {
            top: footer_top,
            height: footer_height,
            ..rect
        });
        // Кнопка у правого края полосы: в узкой или низкой её нет.
        let button_in = |bar: Rect, button: QuietButton, padding: f32| {
            let (width, height) = (painter.quiet_width(button), scale.size(QUIET));
            let has_room = bar.width >= width + 2.0 * padding && bar.height >= height;

            has_room.then(|| Rect {
                left: bar.right() - padding - width,
                top: bar.top + (bar.height as i32 - height as i32) / 2,
                width,
                height,
            })
        };
        let replace_mode_button = footer
            .filter(|_| !shape.has_replace)
            .and_then(|footer| button_in(footer, replace_mode_button(), painter.scaled(FOOT_PAD)));

        GrepLayout {
            rect,
            query,
            pill,
            scope: ScopeLayout::new(painter, (scope_row, rect), shape.has_directory),
            replace,
            switches: switch_rects(
                painter,
                (full_field.right() + gap, full_field.top, full_field.height),
            ),
            body,
            list: ListArea {
                top: body.top + scale.size(LIST_PAD) as i32,
                row: row_height,
                height: fitting_rows(scale.ui, area.height) * row_height,
            },
            preview_header,
            has_preview_header,
            open_button: button_in(preview_header, open_button(), painter.scaled(6.0)),
            preview: if has_preview {
                preview
            } else {
                PixelRect::default()
            },
            footer,
            replace_mode_button,
            area_width: area.width,
        }
    }

    /// Поле `id`: запрос, замена, директория или маска.
    pub fn field(&self, id: usize) -> Option<FieldLayout> {
        match id {
            DIRECTORY_FIELD | MASK_FIELD => self.scope.field(id),
            REPLACE_FIELD => self.replace.map(|(field, _)| field),
            _ => Some(self.query),
        }
    }

    /// Видно ли поле `id`: полям строки параметров места в узком окне может не хватить.
    pub fn is_field_shown(&self, id: usize) -> bool {
        match id {
            DIRECTORY_FIELD | MASK_FIELD => self.scope.has_field(id),
            _ => self.field(id).is_some(),
        }
    }

    /// Левый и правый край строк списка.
    fn row_edges(&self, painter: &Painter) -> (f32, f32) {
        let padding = painter.style.scale.size(LIST_PAD) as f32;

        (self.body.left + padding, self.body.right() - padding)
    }

    /// Место подсказки, которая предлагает искать похожее имя.
    fn hint_rect(&self, painter: &Painter) -> Rect {
        let row_edges = self.row_edges(painter);

        Rect {
            left: row_edges.0,
            top: self.list.top,
            width: row_edges.1 - row_edges.0,
            height: painter.style.scale.size(32.0),
        }
    }

    fn check_rect(&self, painter: &Painter, top: i32) -> Rect {
        Rect {
            left: self.row_edges(painter).0 + painter.scaled(4.0),
            top,
            width: painter.style.scale.size(CHECK) as f32 + painter.scaled(4.0),
            height: self.list.row,
        }
    }

    /// Что под точкой, место этой части и отключена ли она.
    pub fn under(
        &self,
        painter: &Painter,
        (x, y): (f64, f64),
        view: &GrepView,
    ) -> Option<(FinderSpot, Rect, bool)> {
        let at = (x, y);
        let is_disabled = view.is_replace_disabled();
        let find_part = |spot, rect, is_disabled| (FinderSpot::Find(spot), rect, is_disabled);
        let replace = self.replace.iter().flat_map(|(field, button)| {
            [
                find_part(FindSpot::Field(REPLACE_FIELD), field.rect, false),
                find_part(
                    FindSpot::Button(FindButton::ReplaceAll),
                    *button,
                    is_disabled,
                ),
            ]
        });
        let scope_part = |(rect, part)| match part {
            Ok(id) => find_part(FindSpot::Field(id), rect, false),
            Err(spot) => (FinderSpot::Scope(spot), rect, false),
        };
        let open_button = self.open_button.filter(|_| view.place.is_some());
        let actions = [
            (KeyAction::FindOpen, open_button),
            (KeyAction::ReplaceProject, self.replace_mode_button),
        ];
        let actions = actions
            .into_iter()
            .filter_map(|(action, rect)| Some((FinderSpot::Action(action), rect?, false)));
        let pill = (self.pill).map(|rect| (FinderSpot::Scope(ScopeSpot::Reset), rect, false));
        let mut parts = (pill.into_iter())
            .chain([find_part(
                FindSpot::Field(QUERY_FIELD),
                self.query.rect,
                false,
            )])
            .chain(replace)
            .chain(self.scope.parts().map(scope_part))
            .chain(
                (self.switches.iter())
                    .map(|&(switch, rect)| find_part(FindSpot::Switch(switch), rect, false)),
            )
            .chain(actions);
        if let Some(part) = parts.find(|(_, rect, _)| rect.contains(at)) {
            return Some(part);
        }
        if view.count == 0 {
            let hint_rect = self.hint_rect(painter);
            let is_on_hint = view.suggestion.is_some() && hint_rect.contains(at);

            return is_on_hint.then_some((FinderSpot::Line(0), hint_rect, false));
        }
        if !(self.body.left..self.body.right()).contains(&(x as f32)) {
            return None;
        }
        let index = self.list.under(y, view.top, view.count)?;
        let mut rows = visible_rows(view.top, self.list.row, self.list.height, view.count);
        let top = rows.find(|(row, _)| *row == index)?.1 + self.list.top;
        let check_rect = self.check_rect(painter, top);
        let has_check = matches!(
            (view.row_at)(index),
            GrepRow::File {
                is_checked: Some(_),
                ..
            }
        );
        if has_check && check_rect.contains(at) {
            return Some((FinderSpot::Check(index), check_rect, false));
        }
        let row = Rect {
            top,
            height: self.list.row,
            ..self.body
        };

        Some((FinderSpot::Line(index), row, false))
    }

    pub fn paint(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let theme = &painter.style.theme;
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        self.paint_header(painter, view, hovered);
        let border = painter.style.scale.size(1.0);
        let (border_width, border_color) = (border as f32, painter.raised_hair());
        let (body, preview_header) = (self.body, self.preview_header);
        painter
            .out
            .fill((rect.left, rect.right()), body.top, border, border_color);
        let divider_edges = (preview_header.left, preview_header.left + border_width);
        painter
            .out
            .fill(divider_edges, body.top, body.height, border_color);
        let preview_edges = (preview_header.left + border_width, preview_header.right());
        painter.out.fill(
            preview_edges,
            preview_header.top + border as i32,
            preview_header.height,
            theme.inset,
        );
        let bottom = preview_header.top + preview_header.height as i32 - border as i32;
        painter
            .out
            .fill(preview_edges, bottom, border, border_color);
        if let Some(preview_place) = view.place.filter(|_| self.has_preview_header) {
            let is_hovered = hovered == Some(FinderSpot::Action(KeyAction::FindOpen));
            self.draw_preview_header(painter, preview_place, is_hovered);
        }
        if view.count == 0 && self.has_empty_place(painter) {
            self.paint_empty(painter, view, hovered);
        }
        let ListArea {
            row: row_height,
            height,
            ..
        } = self.list;
        // Колонка номеров - по самому длинному номеру из видимых.
        let shown = visible_rows(view.top, row_height, height, view.count);
        let numbers = shown.filter_map(|(index, _)| match (view.row_at)(index) {
            GrepRow::Hit { line, .. } => Some(line + 1),
            GrepRow::File { .. } => None,
        });
        let longest = numbers.max().unwrap_or(0).to_string();
        let number_width = painter.scaled(NUMBER).max(
            painter.width(Face::Small, &longest) + painter.scaled(NUMBER_GAP) + painter.scaled(4.0),
        );
        self.list.viewport(painter, self.area_width, |painter| {
            for (index, row_top) in visible_rows(view.top, row_height, height, view.count) {
                self.paint_row(painter, (index, row_top, number_width), view, hovered);
            }
        });
        self.paint_footer(painter, view, hovered);
    }

    /// Рисует подвал: подсказки, надпись о пределе и кнопку, которая открывает замену. Если места
    /// мало, пропадают подсказки с конца: надпись важнее.
    fn paint_footer(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let Some(footer) = self.footer else {
            return;
        };
        let padding = painter.scaled(FOOT_PAD);
        let note_right = match self.replace_mode_button {
            Some(button) => button.left - padding,
            None => footer.right() - padding,
        };
        let note_left = note_right - painter.width(Face::Caption, view.truncation_note);
        let mut next_left = footer.left + padding;
        let [open, open_aside] = KEYS;
        let keys = [
            open,
            open_aside,
            (KeyAction::FindNextFile, UiText::NextFile),
        ];
        let keys: Vec<_> = (keys.into_iter())
            .map(|(action, label)| (action, t(label)))
            .take_while(|key| {
                next_left += painter.foot_key_width(*key);

                next_left <= note_left
            })
            .collect();
        painter.list_foot_before(footer, note_right, &keys, view.truncation_note);
        if let Some(rect) = self.replace_mode_button {
            let is_hovered = hovered == Some(FinderSpot::Action(KeyAction::ReplaceProject));
            let surface = painter.style.theme.raised;
            painter.quiet_button(replace_mode_button(), rect, (surface, is_hovered));
        }
    }

    /// Рисует верх окна: название с клавишей, поле запроса со сводкой, переключатели, поле и кнопку
    /// замены.
    fn paint_header(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (rect, header_height) = (self.rect, scale.size(HEADER_HEIGHT));
        let (title, action) = match view.replace {
            Some(_) => (UiText::ProjectReplace, KeyAction::ReplaceProject),
            None => (UiText::ProjectSearch, KeyAction::FindProject),
        };
        let padding = painter.scaled(16.0);
        let title_edges = (rect.left + padding, rect.right() - padding);
        painter.window_title(
            (Face::Title, t(title), action),
            (title_edges, rect.top, header_height),
            painter.scaled(8.0),
        );
        let hovered_spot = match hovered {
            Some(FinderSpot::Find(spot)) => Some(spot),
            _ => None,
        };
        let field_state = |index| FieldState {
            focus: view.focus
                && view.scope.focus.is_none()
                && view.on_replace == (index == REPLACE_FIELD),
            hovered: hovered_spot == Some(FindSpot::Field(index)),
            is_error: false,
        };
        painter.field(self.query, view.input, field_state(QUERY_FIELD));
        let field = self.query.rect;
        let at = (field.left + painter.scaled(8.0), field.top, field.height);
        painter.icon(Icon::Search, Size::S16, at, theme.dim);
        let status_right = match self.pill {
            Some(pill) => {
                let is_hovered = hovered == Some(FinderSpot::Scope(ScopeSpot::Reset));
                painter.pill(pill, view.summary, is_hovered);

                pill.left
            }
            None => field.right(),
        };
        let status_right = status_right - painter.scaled(10.0);
        let color = if view.bad { theme.error } else { theme.dim };
        let status_edges = (self.query.text.0 + self.query.text.1, status_right);
        let status_row = (status_edges, field.top, field.height);
        painter.row_aside((Face::Small, view.status), status_row, color);
        painter.switches(&self.switches, view.switches, hovered_spot);
        let hovered_part = match hovered {
            Some(FinderSpot::Scope(spot)) => Some(Err(spot)),
            Some(FinderSpot::Find(FindSpot::Field(id))) => Some(Ok(id)),
            _ => None,
        };
        let scope = ScopeView {
            focus: view.scope.focus.filter(|_| view.focus),
            ..view.scope
        };
        self.scope.paint(painter, &scope, hovered_part);
        if let Some((input, (field, button))) = view.replace.zip(self.replace) {
            painter.field(field, input, field_state(REPLACE_FIELD));
            if button.width <= 0.0 {
                return;
            }
            let disabled = view.is_replace_disabled();
            painter.solid(FilledButton {
                rect: button,
                kind: FilledButtonKind::Secondary,
                surface: theme.raised,
                hovered: hovered_spot == Some(FindSpot::Button(FindButton::ReplaceAll))
                    && !disabled,
                disabled,
                focus: false,
                icon: None,
                label: t(UiText::ReplaceAll),
                key: None,
            });
        }
    }

    /// Рисует шапку предпросмотра: каталог, имя и номер строки, кнопку "Открыть". В узкой шапке
    /// пропадает надпись о правках, затем обрезается каталог.
    fn draw_preview_header(
        &self,
        painter: &mut Painter,
        (dir, name, line): (&str, &str, usize),
        is_open_hovered: bool,
    ) {
        let (theme, header) = (&painter.style.theme, self.preview_header);
        let gap = painter.scaled(8.0);
        let right = match self.open_button {
            Some(button) => button.left - gap,
            None => header.right() - painter.scaled(12.0),
        };
        let row_of = |edges| (edges, header.top, header.height);
        let line = format!(":{line}");
        let line_width = painter.scaled(4.0) + painter.width(Face::Small, &line);
        let mut next_left = header.left + painter.scaled(12.0);
        let name_right = right - line_width;
        let name_width = (painter.width(Face::Mono, name)).min((name_right - next_left).max(0.0));
        let dir_row = row_of((next_left, name_right - name_width));
        next_left += painter.write_row((Face::Mono, dir), dir_row, Fit::CutStart, theme.dim);
        let name_row = row_of((next_left, name_right));
        next_left += painter.write_row((Face::Mono, name), name_row, Fit::CutEnd, theme.text);
        let line_left = next_left + painter.scaled(4.0);
        next_left += line_width;
        if next_left <= right {
            let line_row = row_of((line_left, right));
            painter.write_row((Face::Small, &line), line_row, Fit::CutEnd, theme.dim);
        }
        let note = t(UiText::EditsSaveToFile);
        let note_left = right - painter.width(Face::Caption, note);
        if next_left + gap <= note_left {
            let note_row = row_of((note_left, right));
            painter.write_row((Face::Caption, note), note_row, Fit::CutEnd, theme.dim);
        }
        if let Some(rect) = self.open_button {
            painter.quiet_button(open_button(), rect, (theme.inset, is_open_hovered));
        }
    }

    /// Есть ли место надписи пустого списка: в низком окне его нет.
    fn has_empty_place(&self, painter: &Painter) -> bool {
        let hint_rect = self.hint_rect(painter);
        let bottom = self.body.top + self.body.height as i32;

        hint_rect.top + hint_rect.height as i32 <= bottom
    }

    /// Рисует пустой список: надпись, а если есть похожее имя - подсказку искать его.
    fn paint_empty(&self, painter: &mut Painter, view: &GrepView, hovered: Option<FinderSpot>) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let Some(suggestion) = view.suggestion else {
            let placement = (self.row_edges(painter), 0, scale.size(ROW));
            return self.list.viewport(painter, self.area_width, |painter| {
                painter.list_empty(placement, view.empty);
            });
        };
        let rect = self.hint_rect(painter);
        let (edges, top, height) = ((rect.left, rect.right()), rect.top, rect.height);
        let fill = match hovered == Some(FinderSpot::Line(0)) {
            true => painter.raised_active(),
            false => painter.raised_hover(),
        };
        let radius = painter.scaled(6.0);
        painter.out.round(edges, (top, height), radius, fill);
        let next_left = rect.left + painter.scaled(12.0);
        painter.icon(Icon::Info, Size::S16, (next_left, top, height), theme.dim);
        let row_of = |edges| (edges, top, height);
        let left = next_left + painter.scaled(24.0);
        let right = rect.right() - painter.scaled(12.0);
        let action = (Face::Caption, t(UiText::SearchForIt));
        let key_width = painter.kbd_width(KeyAction::ListAccept);
        // В узкой плашке действию - не больше трети, а сочетания, которому нет места, не видно.
        let room = (right - left).max(0.0);
        let action_width = painter.width(action.0, action.1).min(room / 3.0);
        let action_left = right - action_width;
        let has_key = action_width + painter.scaled(6.0) + key_width <= room / 2.0;
        let key_left = match has_key {
            true => action_left - painter.scaled(6.0) - key_width,
            false => action_left,
        };
        let note = (Face::Caption, t(UiText::NothingFoundLooksLike));
        // Имя, которое предлагают искать, важнее надписи перед ним.
        let text_right = key_left - painter.scaled(12.0);
        let suggestion = (Face::Mono, suggestion);
        let suggestion_width = painter.width(suggestion.0, suggestion.1);
        let note_row = row_of((left, text_right - suggestion_width));
        let note_width = painter.write_row(note, note_row, Fit::CutEnd, theme.muted);
        let suggestion_row = row_of((left + note_width, text_right));
        painter.write_row(suggestion, suggestion_row, Fit::CutEnd, theme.text);
        if has_key {
            painter.kbd(KeyAction::ListAccept, (key_left, top, height), None);
        }
        let action_row = row_of((action_left, right));
        painter.write_row(action, action_row, Fit::CutEnd, theme.text);
    }

    /// Рисует строку списка `index` с верхом `top`, считая от верха полосы.
    fn paint_row(
        &self,
        painter: &mut Painter,
        (index, top, number_width): (usize, i32, f32),
        view: &GrepView,
        hovered: Option<FinderSpot>,
    ) {
        let scale = painter.style.scale;
        let (row_height, row_edges) = (self.list.row, self.row_edges(painter));
        let is_check_hovered = hovered == Some(FinderSpot::Check(index));
        let row_colors = painter.row(RowBackground {
            rect: Rect {
                left: row_edges.0,
                top,
                width: row_edges.1 - row_edges.0,
                height: row_height,
            },
            mark: row_state(index == view.selected),
            hovered: is_check_hovered || hovered == Some(FinderSpot::Line(index)),
            surface: Surface::Raised,
        });
        let faint = row_colors.faint;
        let right = row_edges.1 - painter.scaled(8.0);
        match (view.row_at)(index) {
            GrepRow::File {
                name,
                dir,
                count,
                is_checked,
                ..
            } => {
                let mut next_left = row_edges.0 + painter.scaled(4.0);
                if let Some(is_checked) = is_checked {
                    let check_side = scale.size(CHECK);
                    let check_top = top + (row_height as i32 - check_side as i32) / 2;
                    painter.check_box(
                        (next_left, check_top),
                        (is_checked, is_check_hovered),
                        row_colors.fill,
                    );
                    next_left += check_side as f32 + painter.scaled(6.0);
                }
                let (icon, color) = painter.file_icon(name, faint);
                let next_left = painter.row_icon(icon, (next_left, top, row_height), color);
                let count = count.to_string();
                let count_left = painter.row_aside(
                    (Face::Small, &count),
                    ((next_left, right), top, row_height),
                    faint,
                );
                let dir_right = count_left - painter.scaled(8.0);
                let row_of = |edges| (edges, top, row_height);
                let name_width = painter.write_row(
                    (Face::Strong, name),
                    row_of((next_left, dir_right)),
                    Fit::CutEnd,
                    painter.style.theme.text,
                );
                let dir_left = next_left + name_width + painter.scaled(8.0);
                let dir_row = row_of((dir_left, dir_right));
                painter.write_row((Face::Small, dir), dir_row, Fit::CutStart, faint);
            }
            GrepRow::Hit {
                line,
                text,
                colors,
                match_range,
            } => {
                let number = (line + 1).to_string();
                let text_left = row_edges.0 + painter.scaled(4.0) + number_width;
                let number_edges = (row_edges.0, text_left - painter.scaled(NUMBER_GAP));
                let number_row = (number_edges, top, row_height);
                painter.row_aside((Face::Small, &number), number_row, faint);
                let text_place = (text_left, scale.centered(Face::Mono, top, row_height));
                painter.code_in_row((&text, &colors, match_range), text_place, right - text_left);
            }
        }
    }
}

/// Кнопка "Открыть" над предпросмотром.
fn open_button() -> QuietButton<'static> {
    QuietButton {
        icon: None,
        label: t(UiText::OpenButton),
        key: KeyAction::FindOpen,
    }
}

/// Кнопка подвала, которая переключает окно в замену.
fn replace_mode_button() -> QuietButton<'static> {
    QuietButton {
        icon: Some(Icon::Replace),
        label: t(UiText::ReplaceInProject),
        key: KeyAction::ReplaceProject,
    }
}

/// Что меняет раскладку окна поиска по проекту.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrepShape<'a> {
    /// Есть поле замены.
    pub has_replace: bool,
    /// Есть поле директории.
    pub has_directory: bool,
    /// Надпись плашки в поле запроса; пустая - плашки нет.
    pub status: &'a str,
    /// Сводка в поле запроса перед плашкой.
    pub summary: &'a str,
}

// Размеры окна поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв
// области, шапка, поле запроса и полоса под шапкой (поле, промежуток, строка параметров, поле),
// ширина списка, строка списка, шапка предпросмотра, колонка номеров строк.
pub(crate) const GREP_WIDTH: f32 = 1160.0;
pub(crate) const GREP_HEIGHT: f32 = 740.0;
pub(crate) const GREP_MARGIN: f32 = 12.0;
pub(crate) const HEADER_HEIGHT: f32 = 36.0;
pub(crate) const FIELD: f32 = 32.0;
pub(crate) const FIELD_BAND: f32 = FIELD + FIELD_GAP + SCOPE_ROW + 8.0;
const FIELD_GAP: f32 = 6.0;
pub(crate) const LIST_WIDTH: f32 = 464.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PREVIEW_HEADER_HEIGHT: f32 = 32.0;
/// Место между сводкой и плашкой в поле запроса вместе с полем до неё.
const PILL_GAP: f32 = 10.0;
/// Сколько ширины остаётся запросу.
const MIN_QUERY: f32 = 80.0;
/// Наименьшая ширина плашки.
const MIN_PILL: f32 = 56.0;
pub(crate) const NUMBER: f32 = 36.0;
/// Промежуток между номером строки и её текстом.
const NUMBER_GAP: f32 = 12.0;

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: имя, каталог, число найденного и, если идёт замена, отмечен ли он к замене.
    File {
        name: &'a str,
        dir: &'a str,
        count: usize,
        is_checked: Option<bool>,
    },
    /// Найденная строка: номер, текст (при замене - уже с заменой), цвета подсветки в байтах, место
    /// найденного или замены в символах.
    Hit {
        line: usize,
        text: Cow<'a, str>,
        colors: Cow<'a, [crate::syntax::Span]>,
        match_range: (usize, usize),
    },
}

/// Что показывает окно поиска по проекту.
pub struct GrepView<'a, 'r> {
    pub input: crate::draw::InputView<'a>,
    /// Поле замены, если окно открыто заменой. При `on_replace` фокус у него.
    pub replace: Option<crate::draw::InputView<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// В выражении ошибка: сводка о ней показывается красным.
    pub bad: bool,
    /// Фокус у полей окна, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub selected: usize,
    /// Сводка справа в поле запроса ("13 совпадений в 7 файлах", "поиск…").
    pub status: &'a str,
    /// Где ищут: строка параметров и надпись плашки за сводкой.
    pub scope: ScopeView<'a>,
    pub summary: &'a str,
    /// Набрана не та директория, в которой искали.
    pub is_scope_pending: bool,
    /// Надпись вместо пустого списка и похожее имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub suggestion: Option<&'a str>,
    /// Надпись справа в подвале: найдено больше, чем показано.
    pub truncation_note: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

impl GrepView<'_, '_> {
    /// Заменять нечего или ещё рано.
    fn is_replace_disabled(&self) -> bool {
        self.bad || self.is_scope_pending || self.count == 0
    }
}

/// Страница списка в окне поиска по проекту, если высота области текста - `height`: сколько строк в
/// нём помещается, но не меньше одной.
pub fn grep_rows(scale: f32, height: usize) -> usize {
    fitting_rows(scale, height).max(1)
}

/// Сколько строк списка помещается в теле окна; в очень низком - ни одной.
fn fitting_rows(scale: f32, height: usize) -> usize {
    let padding = scaled(LIST_PAD, scale);

    grep_body(scale, height).saturating_sub(2 * padding) / scaled(ROW, scale)
}

/// Высота тела окна поиска по проекту (список и предпросмотр) в области высотой `height`.
pub(crate) fn grep_body(scale: f32, height: usize) -> usize {
    let margin = scaled(GREP_MARGIN, scale);
    let height = scaled(GREP_HEIGHT, scale).min(height.saturating_sub(2 * margin));
    let fixed_height = scaled(HEADER_HEIGHT, scale)
        + scaled(FIELD_BAND, scale)
        + scaled(LIST_FOOTER_HEIGHT, scale);

    height.saturating_sub(fixed_height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, InputView, Item};

    /// Подпись "Заменить все" помещается в кнопку и при мелком шрифте.
    #[test]
    fn replace_all_is_whole_at_any_font_size() {
        let fonts = Fonts::new();
        let input = || InputView {
            text: "id",
            caret: None,
            selection: None,
            preedit: None,
        };
        for font_size in 8..=32 {
            let view = GrepView {
                input: input(),
                replace: Some(input()),
                on_replace: false,
                switches: [false; 3],
                bad: false,
                focus: true,
                count: 0,
                row_at: &|_| unreachable!("строк нет"),
                top: 0.0,
                selected: 0,
                status: "",
                scope: ScopeView {
                    directory: None,
                    is_directory_wrong: false,
                    is_nested: true,
                    mask: input(),
                    is_mask_wrong: false,
                    has_vendor: false,
                    focus: None,
                },
                summary: "",
                is_scope_pending: false,
                empty: "",
                suggestion: None,
                truncation_note: "",
                place: None,
            };
            let shape = GrepShape {
                has_replace: true,
                has_directory: false,
                status: "",
                summary: "",
            };
            let mut style = DEFAULT_STYLE.clone();
            style.scale.ui = font_size as f32 / 13.0;
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &style,
                fonts: &fonts,
            };
            let area = PixelRect {
                left: 0,
                top: 0,
                width: 3000,
                height: 2000,
            };
            GrepLayout::new(painter, area, shape).paint(painter, &view, None);
            let is_label = |label: &str| out.texts().iter().any(|it| it.text == label);
            assert!(is_label(t(UiText::ReplaceAll)), "{font_size}");
        }
    }

    /// Указатель на флажке - всё ещё на строке: её подсветка не гаснет.
    #[test]
    fn row_stays_lit_under_its_check() {
        let fonts = Fonts::new();
        let row_at = |_: usize| GrepRow::File {
            name: "a.rs",
            dir: "src",
            count: 1,
            is_checked: Some(true),
        };
        let input = || InputView {
            text: "id",
            caret: None,
            selection: None,
            preedit: None,
        };
        let view = GrepView {
            input: input(),
            replace: Some(input()),
            on_replace: false,
            switches: [false; 3],
            bad: false,
            focus: true,
            count: 2,
            row_at: &row_at,
            top: 0.0,
            selected: 0,
            status: "",
            scope: ScopeView {
                directory: None,
                is_directory_wrong: false,
                is_nested: true,
                mask: input(),
                is_mask_wrong: false,
                has_vendor: false,
                focus: None,
            },
            summary: "",
            is_scope_pending: false,
            empty: "",
            suggestion: None,
            truncation_note: "",
            place: None,
        };
        let shape = GrepShape {
            has_replace: true,
            has_directory: false,
            status: "",
            summary: "",
        };
        // Широкие подложки: подсветка выбранной строки и той, что под указателем.
        let wide_fills = |hovered| {
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let area = PixelRect {
                left: 0,
                top: 0,
                width: 1200,
                height: 800,
            };
            GrepLayout::new(painter, area, shape).paint(painter, &view, hovered);
            let is_wide = |item: &&Item| {
                matches!(item, Item::Round { edges, height, .. }
                    if edges.1 - edges.0 > 200.0 && *height < 40)
            };

            out.items().iter().filter(is_wide).count()
        };
        let lit = wide_fills(Some(FinderSpot::Line(1)));
        assert_eq!(lit, wide_fills(None) + 1);
        assert_eq!(wide_fills(Some(FinderSpot::Check(1))), lit);
    }
}
