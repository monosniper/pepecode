//! Карточка темы (превью с панелью и полосами кода) или стиля подсветки (образец кода).

use crate::{
    draw::{
        Face, HAIRLINE_ALPHA, Icon, PixelRect, Rect, Size,
        canvas::blend,
        parts::{Painter, settings::view::Card},
    },
    syntax::HighlightKind,
    text::{UiText, t},
    theme::{self, Theme},
};

/// Карточка `card` в месте `(x, y, width, height)`: выбрана, под указателем, в кольце фокуса.
pub(super) fn card(
    painter: &mut Painter,
    card: &Card,
    (x, y, width, height): (f32, f32, f32, f32),
    (chosen, hovered, focus): (bool, bool, bool),
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let radius = 10.0 * ui;
    let top = y.round() as i32;
    let ring = ui.max(1.0);
    let (edge, thick) = match (chosen, hovered) {
        (true, _) => (theme.accent, 2.0 * ring),
        (false, true) => (theme.dim, ring),
        (false, false) => (blend(theme.background, theme.text, 0x26), ring),
    };
    if focus {
        let tall = if card.code { height } else { 96.0 * ui };
        let rect = Rect {
            left: x,
            top,
            width,
            height: tall as usize,
        };
        painter.focus_ring(rect, radius, theme.background);
    }
    let caption_height = 28.0 * ui;
    match card.code {
        true => {
            painter.bordered_rect(
                (x, x + width),
                (top, height as usize),
                (radius, thick),
                (edge, theme.background),
            );
            let code_height = (height - caption_height - thick) as usize;
            let inner = (x + thick, x + width - thick);
            painter.out.round(
                inner,
                (top + thick as i32, code_height),
                radius - thick,
                card.background,
            );
            painter.out.fill(
                inner,
                top + thick as i32 + (code_height / 2) as i32,
                code_height - code_height / 2,
                card.background,
            );
            let clip = PixelRect {
                left: x as usize,
                top: top.max(0) as usize,
                width: (width - thick) as usize,
                height: code_height,
            };
            let line = sc.size(16.0);
            painter.part(clip, |painter| {
                for (number, pieces) in card.sample.iter().enumerate() {
                    let mut at = 12.0 * ui;
                    let row_top = (12.0 * ui) as i32 + (number * line) as i32;
                    for (text, color) in pieces {
                        at += painter.write(Face::Small, text, (at, row_top), *color);
                    }
                }
            });
            let line_top = top + (height - caption_height) as i32;
            painter.out.fill(
                inner,
                line_top,
                sc.size(1.0),
                blend(theme.background, theme.text, HAIRLINE_ALPHA),
            );
            let text_top = sc.centered(Face::Caption, line_top, caption_height as usize);
            painter.write(
                Face::Caption,
                &card.name,
                (x + 12.0 * ui, text_top),
                theme.text,
            );
            let note = painter.width(Face::Caption, &card.note);
            painter.write(
                Face::Caption,
                &card.note,
                (x + width - 12.0 * ui - note, text_top),
                theme.dim,
            );
        }
        false => {
            let preview = (96.0 * ui) as usize;
            painter.bordered_rect(
                (x, x + width),
                (top, preview),
                (radius, thick),
                (edge, card.background),
            );
            let inner = (x + thick, x + width - thick);
            let panel = width * 0.3;
            painter.out.fill(
                (inner.0 + 6.0 * ui, x + panel),
                top + (16.0 * ui) as i32,
                preview - (16.0 * ui + thick) as usize,
                card.chrome,
            );
            let bar = sc.size(3.0);
            for line in 0..5 {
                let y = top + (22.0 * ui) as i32 + (line * sc.size(8.0)) as i32;
                let length = [0.6, 0.45, 0.7, 0.5, 0.4][line];
                painter.out.fill(
                    (x + 12.0 * ui, x + 12.0 * ui + (panel - 18.0 * ui) * length),
                    y,
                    bar,
                    blend(card.chrome, card.text, 0x60),
                );
            }
            for (line, pieces) in card.sample.iter().enumerate() {
                let y = top + (22.0 * ui) as i32 + (line * sc.size(8.0)) as i32;
                let mut at = x + panel + 8.0 * ui;
                for (text, color) in pieces {
                    let length = text.chars().count() as f32 * 3.2 * ui;
                    if at + length > x + width - 8.0 * ui {
                        break;
                    }
                    painter.out.fill((at, at + length), y, bar, *color);
                    at += length + 3.0 * ui;
                }
            }
            let caption_top = top + preview as i32 + (8.0 * ui) as i32;
            let mut at = x + 2.0 * ui;
            if chosen {
                let sign_top = sc.icon_top(Size::S16, caption_top, sc.line(Face::Body));
                painter
                    .out
                    .icon(Icon::Check, Size::S16, (at, sign_top), theme.accent);
                at += sc.icon(Size::S16) + 4.0 * ui;
            }
            let color = if hovered || chosen {
                theme.text
            } else {
                theme.muted
            };
            painter.write(Face::Body, &card.name, (at, caption_top), color);
            let note = painter.width(Face::Caption, &card.note);
            let note_top = caption_top + ui as i32;
            painter.write(
                Face::Caption,
                &card.note,
                (x + width - 2.0 * ui - note, note_top),
                theme.dim,
            );
        }
    }
}

/// Подписи тем на карточках: имя и пояснение, по порядку `theme::NAMES`.
const THEMES: [(&str, &str); 5] = [
    (t(UiText::ThemeGraphite), t(UiText::ThemeDark)),
    (t(UiText::ThemePaper), t(UiText::ThemeLight)),
    (t(UiText::ThemeMidnight), t(UiText::ThemeForOled)),
    (t(UiText::ThemeSand), t(UiText::ThemeWarm)),
    (t(UiText::ThemeForest), t(UiText::ThemeDarkGreen)),
];

/// Карточки тем: имя, пояснение и образец кода в цветах темы.
pub fn theme_cards() -> Vec<Card> {
    theme::NAMES
        .iter()
        .zip(THEMES)
        .filter_map(|(name, (title, kind))| {
            let theme = Theme::named(name)?;
            let color = |class: HighlightKind| theme.syntax[class.index()];

            Some(Card {
                name: title.to_owned(),
                note: kind.to_owned(),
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

/// Карточки стилей подсветки поверх темы `base`: фон темы и образец кода цветами стиля.
pub fn style_cards(base: Theme) -> Vec<Card> {
    let cards = theme::STYLES.iter().map(|(name, style)| {
        let styled = base.styled(style);
        let color = |scope| {
            HighlightKind::of(scope).map_or(styled.text, |class| styled.syntax[class.index()])
        };
        let (keyword, function, punct, variable, comment, string) = (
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
                ("(", punct),
                ("$s", variable),
                (")", punct),
            ],
            vec![("{", punct)],
            vec![(t(UiText::SampleComment), comment)],
            vec![
                ("    $ttl", variable),
                (" = ", punct),
                ("config", function),
                ("(", punct),
                ("'session'", string),
                (");", punct),
            ],
            vec![("}", punct)],
        ];
        let note = match *name {
            "theme" => "PepeCode",
            "idea" => "IDEA",
            _ => "Helix",
        };

        Card {
            name: theme::label(style).to_owned(),
            note: note.to_owned(),
            background: base.background,
            chrome: base.chrome,
            text: base.text,
            sample,
            code: true,
        }
    });

    cards.collect()
}
