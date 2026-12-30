//! Карточка на экране настроек: тема с уменьшенным окном редактора или стиль подсветки с образцом
//! кода.

use super::BORDER_ALPHA;
use crate::{
    draw::{
        Face, Fit, HAIRLINE_ALPHA, Icon, PixelRect, Rect, Size,
        canvas::blend,
        parts::{Painter, settings::view::Card},
    },
    syntax::HighlightKind,
    text::{UiText, t},
    theme::{self, Theme},
};

/// Рисует карточку `card` в месте `(x, y, width, height)`. Состояние: выбрана ли, под указателем
/// ли, в фокусе ли.
pub(super) fn paint_card(
    painter: &mut Painter,
    card: &Card,
    (x, y, width, height): (f32, f32, f32, f32),
    (is_chosen, is_hovered, is_focused): (bool, bool, bool),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let radius = 10.0 * ui;
    let top = y.round() as i32;
    let line_width = ui.max(1.0);
    let (border_color, border) = match (is_chosen, is_hovered) {
        (true, _) => (theme.accent, 2.0 * line_width),
        (false, true) => (theme.dim, line_width),
        (false, false) => (
            blend(theme.background, theme.text, BORDER_ALPHA),
            line_width,
        ),
    };
    if is_focused {
        let focus_height = if card.code { height } else { 96.0 * ui };
        let rect = Rect {
            left: x,
            top,
            width,
            height: focus_height as usize,
        };
        painter.focus_ring(rect, radius, theme.background);
    }
    let caption_height = 28.0 * ui;
    match card.code {
        true => {
            painter.bordered_rect(
                (x, x + width),
                (top, height as usize),
                (radius, border),
                (border_color, theme.background),
            );
            let code_height = (height - caption_height - border) as usize;
            let inner_edges = (x + border, x + width - border);
            painter.out.round(
                inner_edges,
                (top + border as i32, code_height),
                radius - border,
                card.background,
            );
            painter.out.fill(
                inner_edges,
                top + border as i32 + (code_height / 2) as i32,
                code_height - code_height / 2,
                card.background,
            );
            // Карточка, ушедшая вверх за край, обрезается сверху, а строки сдвигаются вместе с ней.
            let hidden_above = (-top).max(0);
            let clip = PixelRect {
                left: x as usize,
                top: top.max(0) as usize,
                width: (width - border) as usize,
                height: code_height.saturating_sub(hidden_above as usize),
            };
            let line_height = scale.size(16.0);
            painter.viewport(clip, |painter| {
                for (line_index, words) in card.sample.iter().enumerate() {
                    let mut word_left = 12.0 * ui;
                    let row_top =
                        (12.0 * ui) as i32 + (line_index * line_height) as i32 - hidden_above;
                    let height = scale.line(Face::Small);
                    for (text, color) in words {
                        let word_width = painter.width(Face::Small, text);
                        let word_row = ((word_left, word_left + word_width), row_top, height);
                        // Образец кода уходит за край карточки, как длинная строка за край панели.
                        if word_left < clip.width as f32 {
                            painter.write_row((Face::Small, text), word_row, Fit::CutEnd, *color);
                        }
                        word_left += word_width;
                    }
                }
            });
            let line_top = top + (height - caption_height) as i32;
            painter.out.fill(
                inner_edges,
                line_top,
                scale.size(1.0),
                blend(theme.background, theme.text, HAIRLINE_ALPHA),
            );
            let text_top = scale.centered(Face::Caption, line_top, caption_height as usize);
            let edges = (x + 12.0 * ui, x + width - 12.0 * ui);
            let name = (Face::Caption, text_top, theme.text);
            paint_caption(painter, card, edges, name, text_top);
        }
        false => {
            let preview_height = (96.0 * ui) as usize;
            painter.bordered_rect(
                (x, x + width),
                (top, preview_height),
                (radius, border),
                (border_color, card.background),
            );
            let inner_edges = (x + border, x + width - border);
            let panel_width = width * 0.3;
            painter.out.fill(
                (inner_edges.0 + 6.0 * ui, x + panel_width),
                top + (16.0 * ui) as i32,
                preview_height - (16.0 * ui + border) as usize,
                card.chrome,
            );
            let bar_height = scale.size(3.0);
            for line_index in 0..5 {
                let y = top + (22.0 * ui) as i32 + (line_index * scale.size(8.0)) as i32;
                let width_share = [0.6, 0.45, 0.7, 0.5, 0.4][line_index];
                painter.out.fill(
                    (
                        x + 12.0 * ui,
                        x + 12.0 * ui + (panel_width - 18.0 * ui) * width_share,
                    ),
                    y,
                    bar_height,
                    blend(card.chrome, card.text, 0x60),
                );
            }
            for (line_index, words) in card.sample.iter().enumerate() {
                let y = top + (22.0 * ui) as i32 + (line_index * scale.size(8.0)) as i32;
                let mut word_left = x + panel_width + 8.0 * ui;
                for (text, color) in words {
                    let bar_width = text.chars().count() as f32 * 3.2 * ui;
                    if word_left + bar_width > x + width - 8.0 * ui {
                        break;
                    }
                    painter
                        .out
                        .fill((word_left, word_left + bar_width), y, bar_height, *color);
                    word_left += bar_width + 3.0 * ui;
                }
            }
            let caption_top = top + preview_height as i32 + (8.0 * ui) as i32;
            let mut name_left = x + 2.0 * ui;
            if is_chosen {
                let icon_top = scale.icon_top(Size::S16, caption_top, scale.line(Face::Body));
                painter
                    .out
                    .icon(Icon::Check, Size::S16, (name_left, icon_top), theme.accent);
                name_left += scale.icon(Size::S16) + 4.0 * ui;
            }
            let color = if is_hovered || is_chosen {
                theme.text
            } else {
                theme.muted
            };
            let edges = (name_left, x + width - 2.0 * ui);
            let name = (Face::Body, caption_top, color);
            paint_caption(painter, card, edges, name, caption_top + ui as i32);
        }
    }
}

/// Подписывает карточку между краями `edges`: слева имя - начертание, верх и цвет, - справа
/// пояснение с верхом `note_top`. В узкой карточке укорачивается пояснение, за ним имя.
fn paint_caption(
    painter: &mut Painter,
    card: &Card,
    (left, right): (f32, f32),
    (face, name_top, color): (Face, i32, u32),
    note_top: i32,
) {
    let (scale, dim) = (painter.style.scale, painter.style.theme.dim);
    let name_row = ((left, right), name_top, scale.line(face));
    let name_width = painter.write_row((face, &card.name), name_row, Fit::CutEnd, color);
    let note_left = left + name_width + painter.scaled(NOTE_GAP);
    let note_row = ((note_left, right), note_top, scale.line(Face::Caption));
    painter.row_aside((Face::Caption, &card.note), note_row, dim);
}

/// Просвет между именем карточки и пояснением при масштабе 1.
const NOTE_GAP: f32 = 6.0;

/// Подписи тем на карточках - имя и пояснение - в порядке `theme::NAMES`.
const THEMES: [(UiText, UiText); theme::NAMES.len()] = [
    (UiText::ThemeGraphite, UiText::ThemeDark),
    (UiText::ThemePaper, UiText::ThemeLight),
    (UiText::ThemeMidnight, UiText::ThemeForOled),
    (UiText::ThemeSand, UiText::ThemeWarm),
    (UiText::ThemeForest, UiText::ThemeDarkGreen),
];

/// Карточки тем: имя, пояснение и образец кода в цветах темы.
pub fn theme_cards() -> Vec<Card> {
    theme::NAMES
        .iter()
        .zip(THEMES)
        .filter_map(|(name, (title, note))| {
            let theme = Theme::named(name)?;
            let color = |kind: HighlightKind| theme.syntax[kind.index()];

            Some(Card {
                name: t(title).to_owned(),
                note: t(note).to_owned(),
                background: theme.background,
                chrome: theme.chrome,
                text: theme.text,
                sample: vec![
                    vec![
                        ("public", color(HighlightKind::Keyword)),
                        ("function", color(HighlightKind::Keyword)),
                        ("logout", color(HighlightKind::Function)),
                    ],
                    vec![
                        ("$ttl", theme.text),
                        ("=", theme.dim),
                        ("config", color(HighlightKind::Function)),
                    ],
                    vec![
                        ("// TTL", color(HighlightKind::Comment)),
                        (t(UiText::SampleFrom), color(HighlightKind::Comment)),
                    ],
                    vec![
                        ("return", color(HighlightKind::Keyword)),
                        ("'ok'", color(HighlightKind::String)),
                    ],
                ],
                code: false,
            })
        })
        .collect()
}

/// Карточки стилей подсветки поверх темы `theme`: на её фоне - образец кода в цветах стиля.
pub fn style_cards(theme: Theme) -> Vec<Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = theme.styled(style);
        let color = |scope| {
            HighlightKind::of(scope).map_or(styled.text, |kind| styled.syntax[kind.index()])
        };
        let (keyword, function, punctuation, variable, comment, string) = (
            color("keyword"),
            color("function"),
            color("punctuation"),
            color("variable"),
            color("comment"),
            color("string"),
        );
        let sample = vec![
            vec![
                ("public ", keyword),
                ("function ", keyword),
                ("logout", function),
                ("(", punctuation),
                ("$s", variable),
                (")", punctuation),
            ],
            vec![("{", punctuation)],
            vec![(t(UiText::SampleComment), comment)],
            vec![
                ("    $ttl", variable),
                (" = ", punctuation),
                ("config", function),
                ("(", punctuation),
                ("'session'", string),
                (");", punctuation),
            ],
            vec![("}", punctuation)],
        ];
        let note = match *name {
            "theme" => "PepeCode",
            "idea" => "IDEA",
            _ => "Helix",
        };

        Card {
            name: theme::label(name, style).to_owned(),
            note: note.to_owned(),
            background: theme.background,
            chrome: theme.chrome,
            text: theme.text,
            sample,
            code: true,
        }
    });

    cards.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    /// Карточка стиля, ушедшая вверх за край области, обрезает код сверху: строки остаются на своих
    /// местах и не заходят на подпись.
    #[test]
    fn card_above_the_edge_keeps_its_lines_in_place() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let style = DEFAULT_STYLE.clone();
        let card = style_cards(style.theme).remove(0);
        let mut painter = Painter {
            out: &mut out,
            style: &style,
            fonts: &fonts,
        };
        let (top, height) = (-20.0, 160.0);
        paint_card(
            &mut painter,
            &card,
            (10.0, top, 200.0, height),
            (false, false, false),
        );
        let first_word = card.sample[0][0].0;
        let first = out
            .texts()
            .into_iter()
            .find(|it| it.text == first_word)
            .unwrap();
        assert_eq!(first.top, top as i32 + 12, "строка на своём месте");
        let clip_bottom = out.items().iter().find_map(|item| match item {
            Item::BeginClip(area, _) => Some(area.top + area.height),
            _ => None,
        });
        let caption_top = (top + height - 28.0) as usize;
        assert!(
            clip_bottom.unwrap() <= caption_top,
            "код не заходит на подпись"
        );
    }
}
