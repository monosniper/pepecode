//! Структура файла в панели файлов: дерево символов со стрелками свёртки.

use super::{Painter, RowBackground, RowState, Surface, visible_rows};
use crate::{
    draw::{
        Face, HAIRLINE_ALPHA, Icon, PixelRect, Rect, Size, UiStyle,
        layout::SPACE,
        parts::files::tree::{GAP, ICON, NAME_RIGHT, row_height},
    },
    syntax::HighlightKind,
};

/// Строка структуры: имя, значок и цвет вида, вложенность и развёрнута ли она; `None` - внутри
/// ничего нет.
#[derive(Clone, Copy, Debug)]
pub struct OutlineRow<'a> {
    pub name: &'a str,
    pub icon: Icon,
    pub class: Option<HighlightKind>,
    pub depth: usize,
    pub is_open: Option<bool>,
}

/// Что показывает структура файла.
pub struct OutlineView<'a, 'r> {
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> OutlineRow<'r>,
    /// До какой строки прокручена; число дробное: прокрутка плавная.
    pub top: f64,
    /// Строка, выбранная клавишами: видна, пока фокус у панели.
    pub selected: Option<usize>,
    /// Строка символа под курсором.
    pub current: Option<usize>,
    pub hovered: Option<usize>,
    /// Надпись вместо пустого списка.
    pub empty: &'a str,
}

/// Левый край стрелки строки с вложенностью `depth`.
fn arrow_left(style: &UiStyle, depth: usize) -> f32 {
    (SPACE + depth as f32 * (ICON + GAP)) * style.scale.ui
}

/// Стоит ли точка `x` от левого края панели на стрелке строки с вложенностью `depth` или левее.
pub fn is_outline_arrow(style: &UiStyle, depth: usize, x: f32) -> bool {
    x < arrow_left(style, depth) + (ICON + GAP / 2.0) * style.scale.ui
}

impl Painter<'_> {
    /// Рисует структуру файла в области размера `rect`.
    pub fn outline(&mut self, rect: PixelRect, view: &OutlineView) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let PixelRect { width, height, .. } = rect;
        self.out.fill((0.0, width as f32), 0, height, theme.chrome);
        let row_height = row_height(scale.ui);
        let edges = (self.scaled(SPACE), width as f32 - self.scaled(SPACE));
        if view.count == 0 {
            let text = self
                .fonts
                .fit(Face::Body, view.empty, edges.1 - edges.0, scale);
            let top = scale.centered(Face::Body, 0, row_height);
            self.out.text(&text, (edges.0, top), theme.dim);
        }
        let guide_color = self.style.on_chrome(HAIRLINE_ALPHA);
        for (index, top) in visible_rows(view.top, row_height, height, view.count) {
            let row = (view.row_at)(index);
            let thickness = scale.ui.round().max(1.0);
            for level in 0..row.depth {
                let middle = arrow_left(self.style, level) + (ICON / 2.0 - 1.0) * scale.ui;
                let left = middle.round();
                self.out
                    .fill((left, left + thickness), top, row_height, guide_color);
            }
            let mark = match () {
                _ if view.selected == Some(index) => RowState::Selected,
                _ if view.current == Some(index) => RowState::Shown,
                _ => RowState::Plain,
            };
            let faint = self
                .row(RowBackground {
                    rect: Rect {
                        left: edges.0,
                        top,
                        width: edges.1 - edges.0,
                        height: row_height,
                    },
                    mark,
                    hovered: view.hovered == Some(index),
                    surface: Surface::Chrome,
                })
                .faint;
            let left = arrow_left(self.style, row.depth);
            let step = self.scaled(ICON + GAP);
            if let Some(is_open) = row.is_open {
                let arrow = match is_open {
                    true => Icon::ChevronDown,
                    false => Icon::ChevronRight,
                };
                self.icon(arrow, Size::S16, (left, top, row_height), theme.dim);
            }
            let color = row.class.map_or(faint, |class| theme.syntax[class.index()]);
            self.icon(row.icon, Size::S16, (left + step, top, row_height), color);
            let name_left = left + 2.0 * step;
            let name_width = edges.1 - self.scaled(NAME_RIGHT) - name_left;
            let name = self.fonts.fit(Face::Body, row.name, name_width, scale);
            let name_top = scale.centered(Face::Body, top, row_height);
            self.out.text(&name, (name_left, name_top), theme.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    const AREA: PixelRect = PixelRect {
        left: 0,
        top: 0,
        width: 200,
        height: 96,
    };

    fn drawn(view: &OutlineView) -> DrawList {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        painter.outline(AREA, view);

        out
    }

    #[test]
    fn nested_symbols_step_to_the_right_of_their_arrows() {
        let row_at = |index: usize| OutlineRow {
            name: "имя",
            icon: Icon::Class,
            class: None,
            depth: index,
            is_open: [Some(true), Some(false), None][index],
        };
        let out = drawn(&OutlineView {
            count: 3,
            row_at: &row_at,
            top: 0.0,
            selected: None,
            current: None,
            hovered: None,
            empty: "",
        });
        let icons: Vec<_> = (out.items().iter())
            .filter_map(|item| match item {
                Item::Icon { icon, at, .. } => Some((*icon, at.0)),
                _ => None,
            })
            .collect();
        assert_eq!(
            icons,
            [
                (Icon::ChevronDown, 6.0),
                (Icon::Class, 28.0),
                (Icon::ChevronRight, 28.0),
                (Icon::Class, 50.0),
                (Icon::Class, 72.0),
            ]
        );
        let texts: Vec<_> = out.texts().iter().map(|it| it.left).collect();
        assert_eq!(texts, [50.0, 72.0, 94.0]);
        let is_arrow = |depth, x| is_outline_arrow(&DEFAULT_STYLE, depth, x);
        assert!(is_arrow(0, 24.0) && !is_arrow(0, 26.0));
        assert!(is_arrow(1, 46.0) && !is_arrow(1, 47.0));
        let mut large = DEFAULT_STYLE.clone();
        large.scale.ui = 2.0;
        assert!(is_outline_arrow(&large, 1, 93.0) && !is_outline_arrow(&large, 1, 94.0));
    }

    /// Линия вложенности идёт под серединой стрелки внешнего символа.
    #[test]
    fn guides_and_marks_are_on_their_rows() {
        let row_at = |index: usize| OutlineRow {
            name: "имя",
            icon: Icon::Class,
            class: None,
            depth: index.min(2),
            is_open: None,
        };
        let out = drawn(&OutlineView {
            count: 4,
            row_at: &row_at,
            top: 0.0,
            selected: Some(1),
            current: Some(2),
            hovered: Some(0),
            empty: "",
        });
        let height = row_height(1.0);
        let guide_color = DEFAULT_STYLE.on_chrome(HAIRLINE_ALPHA);
        let guides: Vec<_> = (out.items().iter())
            .filter_map(|item| match item {
                Item::Fill {
                    edges, top, color, ..
                } if *color == guide_color => Some((*edges, *top as usize / height)),
                _ => None,
            })
            .collect();
        let (first, second) = ((13.0, 14.0), (35.0, 36.0));
        assert_eq!(guides[..3], [(first, 1), (first, 2), (second, 2)]);
        let marks: Vec<_> = (out.items().iter())
            .filter_map(|item| match item {
                Item::Round {
                    edges, color, top, ..
                } => {
                    assert_eq!(*edges, (6.0, 194.0));
                    Some((*color, *top as usize / height))
                }
                _ => None,
            })
            .collect();
        let theme = &DEFAULT_STYLE.theme;
        assert_eq!(marks.len(), 3, "под указателем - тоже с подложкой");
        assert_eq!(marks[1..], [(theme.picked, 1), (theme.shown, 2)]);
    }

    #[test]
    fn long_names_and_reasons_stay_in_the_panel() {
        let name = "abcdefghij".repeat(10);
        let row_at = |_| OutlineRow {
            name: &name,
            icon: Icon::Class,
            class: None,
            depth: 0,
            is_open: None,
        };
        let view = |count| OutlineView {
            count,
            row_at: &row_at,
            top: 0.0,
            selected: Some(0),
            current: Some(0),
            hovered: None,
            empty: &name,
        };
        for (count, right) in [(1, 186.0), (0, 194.0)] {
            let out = drawn(&view(count));
            let texts = out.texts();
            assert_eq!(texts.len(), 1);
            let edge = texts[0].left + texts[0].width;
            assert!(edge <= right && edge > right - 16.0, "{edge}");
            assert!(texts[0].text.ends_with('…'));
        }
    }
}
