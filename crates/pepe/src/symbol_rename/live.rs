//! Набранное имя на остальных местах своего текста и подсказка под полем. Сам текст до согласия не
//! меняется: новые имена рисуются поверх прежних строк.

use std::{ops::Range, sync::Arc, time::Instant};

use pepe_core::TextPosition;
use pepe_ui::{
    draw::{
        DrawList, Face, FieldLayout, Fit, FloatingShape, Label, LineColors, PixelRect, Rect,
        UiStyle, parts::Painter,
    },
    keys::KeyAction,
    text::{Phrase, UiText, t},
};

use super::field::{ForeseenPlaces, RenameField};
use crate::{
    exec::{ViewReader, view::Window},
    panes::view::text_area,
    texts::view::{Grid, Row, Text, Viewport, decorations},
};

/// Размеры подсказки при масштабе 1: высота, поля, промежутки между частями и внутри них, отступ
/// от поля.
const HINT_HEIGHT: f32 = 32.0;
const HINT_PAD: f32 = 12.0;
const HINT_GAP: f32 = 12.0;
const KEY_GAP: f32 = 4.0;
const HINT_MARGIN: f32 = 6.0;

/// Кусок ряда на прежнем месте или новое имя вместо символов `chars`.
struct Piece {
    chars: Range<usize>,
    is_name: bool,
}

/// Делит символы ряда `row` на имена из `names` и то, что между ними; начинается с первого имени.
fn pieces(row: &Row, names: &[(TextPosition, TextPosition)]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut end = None;
    for (start, name_end) in names {
        let is_in_row = start.line == row.line
            && name_end.line == row.line
            && row.start <= start.column
            && name_end.column <= row.end;
        if !is_in_row {
            continue;
        }
        if let Some(previous_end) = end {
            pieces.push(Piece {
                chars: previous_end..start.column,
                is_name: false,
            });
        }
        pieces.push(Piece {
            chars: start.column..name_end.column,
            is_name: true,
        });
        end = Some(name_end.column);
    }
    if let Some(end) = end {
        pieces.push(Piece {
            chars: end..row.end.min(row.to),
            is_name: false,
        });
    }

    pieces
}

impl RenameField {
    /// Места имени в своём тексте: известные от сервера, а без них - только то, где стоит поле.
    fn own_names(&self) -> Vec<(TextPosition, TextPosition)> {
        let known_names = self.places.as_ref().map(|places| places.own_places.clone());

        known_names
            .filter(|names| !names.is_empty())
            .unwrap_or_else(|| {
                let end = TextPosition {
                    column: self.start.column + self.old_name.chars().count(),
                    ..self.start
                };

                vec![(self.start, end)]
            })
    }

    /// Рисует ряды с именем так, будто оно уже заменено набранным.
    pub(super) fn paint_names(
        &self,
        field_layout: FieldLayout,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let path = &self.request.path;
        let (Some(viewport), Some(text), Some((_, place))) = (
            views.read::<Viewport>(path),
            views.read::<Text>(path),
            views.place(&text_area(path.clone())),
        ) else {
            return;
        };
        let place = place.at(now);
        let area = place.area();
        let is_moving =
            viewport.vertical_animation.is_some() || viewport.horizontal_animation.is_some();
        if is_moving || area.is_empty() {
            return;
        }
        let names = self.own_names();
        // Код стоит правее колонок номеров и значков.
        let gutter = (viewport.grid.gutter.round() as usize).min(area.width);
        let clip = PixelRect {
            left: area.left + gutter,
            width: area.width - gutter,
            ..area
        };
        let grid = Grid {
            gutter: viewport.grid.gutter - gutter as f32,
            ..viewport.grid
        };
        out.viewport(clip, |out| {
            let fonts = views.fonts();
            let painter = &mut Painter { out, style, fonts };
            for row in &viewport.rows {
                let pieces = pieces(row, &names);
                if !pieces.is_empty() {
                    let field = field_layout.rect;
                    let edges = (field.right() - clip.left as f32, (clip.width, clip.height));
                    self.paint_row(painter, (row, grid), &pieces, edges, (text, views));
                }
            }
        });
    }

    /// Рисует ряд от первого имени до края. На месте поля имя рисует само поле.
    fn paint_row(
        &self,
        painter: &mut Painter,
        (row, grid): (&Row, Grid),
        pieces: &[Piece],
        (field_right, size): (f32, (usize, usize)),
        (text, views): (&crate::texts::view::TextView, &ViewReader),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let origin = grid.gutter + row.continuation_indent - grid.shift;
        let mut left = origin + row.char_edge(pieces[0].chars.start);
        let line = text.snapshot.line(row.line);
        let colors = decorations(&self.request.path, views).syntax_colors;
        let spans = colors.and_then(|colors| colors.get(row.line).cloned());
        let is_own_row = row.line == self.start.line;
        let background = match is_own_row {
            true => theme.current,
            false => theme.background,
        };
        let edges = (left, size.0 as f32);
        painter.out.fill(edges, row.top, grid.line, background);
        for piece in pieces {
            if piece.is_name && is_own_row && piece.chars.start == self.start.column {
                left = field_right;
                continue;
            }
            let chars = piece.chars.clone();
            let old: String = line.chars().take(chars.end).skip(chars.start).collect();
            let shown_text = match piece.is_name {
                true => self.field.text().trim().to_owned(),
                false => old.replace('\t', &" ".repeat(text.indentation.tab_width)),
            };
            let base = line.chars().take(chars.start).map(char::len_utf8).sum();
            let laid_line = painter.fonts.lay(Face::Code, &shown_text, scale);
            let tint = spans.as_ref().map(|spans| match piece.is_name {
                false => LineColors {
                    spans: Arc::clone(spans),
                    base,
                },
                // Новое имя целиком того цвета, каким было начало прежнего.
                true => LineColors {
                    spans: (spans.iter())
                        .filter(|span| (span.0..span.1).contains(&(base as u32)))
                        .map(|&(_, _, kind)| (0, shown_text.len() as u32, kind))
                        .collect(),
                    base: 0,
                },
            });
            let code = Label::scrolled(&laid_line, (left, row.top), size);
            painter.out.code_label(&code, theme.text, tint);
            left += laid_line.width();
        }
    }

    /// Рисует подсказку: что сделает Enter, сколько мест в других файлах и как отказаться.
    pub(super) fn paint_hint(
        &self,
        field: Rect,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(window) = views.read::<Window>(&()) else {
            return;
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let (theme, scale) = (style.theme, style.scale);
        let px = |size: f32| size * scale.ui;
        let places = self
            .places
            .as_ref()
            .map_or(String::new(), ForeseenPlaces::text);
        let margin = px(HINT_MARGIN);
        let max_width = (window.width as f32 - 2.0 * (margin + px(HINT_PAD))).max(0.0);
        let width_of = |painter: &Painter, key: Option<KeyAction>, text: &str| {
            let key_width = key.map_or(0.0, |key| painter.kbd_width(key) + px(KEY_GAP));

            key_width + painter.width(Face::Caption, text)
        };
        let keys = [
            (KeyAction::ListAccept, t(UiText::RenameHere)),
            (KeyAction::CommonCancel, t(UiText::RenameCancel)),
        ];
        let [accept, cancel] = keys.map(|(key, text)| {
            (
                Some(key),
                text,
                theme.text,
                width_of(painter, Some(key), text),
            )
        });
        // Сколько мест сменит имя, в узком окне уступает место клавишам.
        let places_room = max_width - accept.3 - cancel.3 - 2.0 * px(HINT_GAP);
        let places_width = width_of(painter, None, &places).min(places_room).max(0.0);
        let mut parts = vec![accept, (None, &*places, theme.dim, places_width), cancel];
        parts.retain(|part| part.3 > 0.0);
        let gaps = parts.len().saturating_sub(1) as f32 * px(HINT_GAP);
        let content = parts.iter().map(|part| part.3).sum::<f32>() + gaps;
        let content = content.min(max_width);
        let width = (content + 2.0 * px(HINT_PAD)).ceil();
        let height = scale.size(HINT_HEIGHT);
        let left = (field.left - margin)
            .min(window.width as f32 - width - margin)
            .max(0.0);
        let top_below = field.top + field.height as i32 + margin as i32;
        let is_below = top_below + height as i32 <= window.height as i32;
        let top = match is_below {
            true => top_below,
            false => field.top - margin as i32 - height as i32,
        };
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        painter.float(rect, FloatingShape::Popup);
        let mut left = left + px(HINT_PAD);
        let right = left + content;
        for (key, text, color, part_width) in parts {
            let part_right = (left + part_width).min(right);
            if let Some(key) = key {
                if left + painter.kbd_width(key) > right {
                    break;
                }
                left += painter.kbd(key, (left, top, height), None) + px(KEY_GAP);
            }
            let row = ((left, part_right.max(left)), top, height);
            painter.write_row((Face::Caption, text), row, Fit::CutEnd, color);
            left = part_right + px(HINT_GAP);
        }
    }
}

impl ForeseenPlaces {
    /// Сколько ещё мест сменит имя.
    fn text(&self) -> String {
        let own_count = self.own_places.len().saturating_sub(1);
        match (self.other_count, own_count) {
            (0, 0) => String::new(),
            (0, count) => Phrase::PlacesInThisFile(count).to_string(),
            (count, _) => Phrase::PlacesElsewhere {
                count,
                files: self.other_files,
            }
            .to_string(),
        }
    }
}
