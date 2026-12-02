use std::{collections::HashMap, path::Path};

use cosmic_text::FontSystem;
use pepe_core::{Editor, Tree};

use super::{
    Area, BACKGROUND, Canvas, DIM, Laid, Painter, SELECTION, STATUS_BACKGROUND, TEXT, draw,
    line_height, shape,
};

/// Ширина панели файлов; в узком окне панель занимает не больше его половины.
const PANEL_WIDTH: f32 = 260.0;
const TABS_HEIGHT: f32 = 30.0;
/// Отступ строки дерева на каждый уровень вложенности, в символах.
const INDENT: usize = 2;
/// Символы вкладки помимо имени файла: пробел, имя, пробел, знак закрытия, пробел.
const TAB_PADDING: usize = 4;
/// Ширина знака закрытия с пробелами вокруг него, в символах.
const CLOSE_WIDTH: usize = 3;
/// Число подписей, после которого кэш подписей сбрасывается.
const LABELS: usize = 2048;

/// Части окна.
pub struct Layout {
    /// Панель файлов: слева, во всю высоту.
    pub panel: Area,
    /// Полоса вкладок: над редактором.
    pub tabs: Area,
    /// Редактор: текст и строка статуса.
    pub pane: Area,
}

pub fn layout(width: usize, height: usize, scale: f32) -> Layout {
    let panel = ((PANEL_WIDTH * scale) as usize).min(width / 2);
    let tabs = ((TABS_HEIGHT * scale) as usize).min(height);
    let area = |left, top, width, height| Area {
        left,
        top,
        width,
        height,
    };

    Layout {
        panel: area(0, 0, panel, height),
        tabs: area(panel, 0, width - panel, tabs),
        pane: area(panel, tabs, width - panel, height - tabs),
    }
}

/// Строка дерева под точкой на высоте `y` от верха панели.
pub fn tree_row(y: f64, scale: f32, tree: &Tree) -> usize {
    (y / line_height(scale) as f64 + tree.top()) as usize
}

/// Число строк дерева, помещающихся в панель высотой `height`.
pub fn tree_page(height: usize, scale: f32) -> f64 {
    height as f64 / line_height(scale) as f64
}

impl Painter {
    /// Вкладка под точкой в `x` пикселях от левого края полосы вкладок и то, стоит ли точка
    /// на знаке закрытия.
    pub fn tab_at(&mut self, x: f64, scale: f32, tabs: &[Editor]) -> Option<(usize, bool)> {
        let mut cell = x / f64::from(self.cell_width(scale));
        if cell < 0.0 {
            return None;
        }
        for (index, editor) in tabs.iter().enumerate() {
            let width = (name(editor).chars().count() + TAB_PADDING) as f64;
            if cell < width {
                return Some((index, cell >= width - CLOSE_WIDTH as f64));
            }
            cell -= width;
        }

        None
    }

    /// Рисует полосу вкладок: имена открытых файлов, вкладка `active` выделена.
    /// У файла с несохранёнными правками вместо знака закрытия стоит точка.
    pub fn tabs(&mut self, canvas: &mut Canvas, scale: f32, tabs: &[Editor], active: usize) {
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, STATUS_BACKGROUND);
        let cell = self.cell_width(scale);
        let top = (height as i32 - line_height(scale) as i32) / 2;
        let mut left = 0.0;
        for (index, editor) in tabs.iter().enumerate() {
            let mark = if editor.is_dirty() { '•' } else { '×' };
            let text = format!(" {} {mark} ", name(editor));
            let right = left + text.chars().count() as f32 * cell;
            let color = if index == active {
                canvas.fill(left, right, 0, height, BACKGROUND);

                TEXT
            } else {
                DIM
            };
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                left,
                top,
                color,
            );
            left = right;
        }
    }

    /// Рисует панель файлов: видимые строки дерева, строка файла `active` выделена.
    pub fn tree(&mut self, canvas: &mut Canvas, scale: f32, tree: &Tree, active: Option<&Path>) {
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, STATUS_BACKGROUND);
        let line_height = line_height(scale);
        let offset = (tree.top() * line_height as f64).round() as usize;
        let (first, hidden) = (offset / line_height, offset % line_height);
        let count = (height + hidden).div_ceil(line_height);
        for (row, node) in tree.nodes().iter().skip(first).take(count).enumerate() {
            let top = (row * line_height) as i32 - hidden as i32;
            if active == Some(&node.path) {
                canvas.fill(0.0, width as f32, top, line_height, SELECTION);
            }
            let mark = match (node.dir, node.open) {
                (true, true) => '▾',
                (true, false) => '▸',
                _ => ' ',
            };
            let indent = 1 + node.depth * INDENT;
            let text = format!("{:indent$}{mark} {}", "", node.name());
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                0.0,
                top,
                TEXT,
            );
        }
    }
}

fn name(editor: &Editor) -> std::borrow::Cow<'_, str> {
    editor
        .buffer()
        .path()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
}

/// Разложенная подпись из кэша: подписи вкладок и строк дерева повторяются из кадра в кадр.
fn label<'a>(
    labels: &'a mut (f32, HashMap<String, Laid>),
    fonts: &mut FontSystem,
    text: String,
    scale: f32,
) -> &'a Laid {
    if labels.0 != scale || labels.1.len() > LABELS {
        *labels = (scale, HashMap::new());
    }

    labels
        .1
        .entry(text)
        .or_insert_with_key(|text| shape(fonts, text, scale))
}

#[cfg(test)]
mod tests {
    use pepe_core::Entry;

    use super::{super::tests::editor, *};

    const WIDTH: usize = 600;
    const HEIGHT: usize = 200;

    #[test]
    fn layout_splits_the_window_without_gaps() {
        let Layout { panel, tabs, pane } = layout(1000, 500, 1.0);

        assert_eq!((panel.width, panel.height), (260, 500));
        assert_eq!(
            (tabs.left, tabs.top, tabs.width, tabs.height),
            (260, 0, 740, 30)
        );
        assert_eq!(
            (pane.left, pane.top, pane.width, pane.height),
            (260, 30, 740, 470)
        );
        // Узкое и низкое окно: панель не шире половины, вкладки не выше окна.
        let Layout { panel, tabs, pane } = layout(300, 20, 2.0);
        assert_eq!((panel.width, tabs.height, pane.height), (150, 20, 0));
        let Layout { pane, .. } = layout(0, 0, 1.0);
        assert_eq!((pane.width, pane.height), (0, 0));
    }

    #[test]
    fn tab_is_found_by_its_cells() {
        let mut painter = Painter::new();
        let tabs = [editor("ab.rs", ""), editor("c", "")];
        let cell = f64::from(painter.cell_width(1.0));
        // Имена файлов теста начинаются с общего префикса: ширина считается по полному имени.
        let first = (tabs[0].buffer().path().file_name().unwrap().len() + TAB_PADDING) as f64;
        let at = |painter: &mut Painter, cells: f64| painter.tab_at(cells * cell, 1.0, &tabs);

        assert_eq!(at(&mut painter, 0.5), Some((0, false)));
        assert_eq!(at(&mut painter, first - 3.5), Some((0, false)));
        assert_eq!(at(&mut painter, first - 2.5), Some((0, true)));
        assert_eq!(at(&mut painter, first + 0.5), Some((1, false)));
        assert_eq!(at(&mut painter, -1.0), None);
        assert_eq!(at(&mut painter, 1e4), None);
    }

    #[test]
    fn active_tab_and_active_tree_row_are_highlighted() {
        let mut painter = Painter::new();
        let tabs = [editor("one", ""), editor("two", "")];
        let area = Area {
            left: 100,
            top: 50,
            width: 500,
            height: 30,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        painter.tabs(&mut Canvas::new(&mut pixels, WIDTH, area), 1.0, &tabs, 1);
        let name = tabs[0].buffer().path().file_name().unwrap().len();
        let width = ((name + TAB_PADDING) as f32 * painter.cell_width(1.0)) as usize;

        // Вне области ничего не тронуто; первая вкладка тёмная, вторая - цвета редактора.
        assert_eq!(pixels[49 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 99], 0);
        assert_eq!(pixels[80 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[50 * WIDTH + 100 + width + 12], BACKGROUND);
        assert_eq!(pixels[50 * WIDTH + 599], STATUS_BACKGROUND);

        let mut tree = Tree::new("/p".into());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        tree.list(
            Path::new("/p"),
            vec![entry("src", true), entry("a.rs", false)],
        );
        let area = Area {
            left: 0,
            top: 0,
            width: 200,
            height: HEIGHT,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let active = Some(Path::new("/p/a.rs"));
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            &tree,
            active,
        );
        let row = line_height(1.0);

        assert_eq!(pixels[0], STATUS_BACKGROUND);
        assert_eq!(pixels[row * WIDTH], SELECTION);
        assert_eq!(pixels[2 * row * WIDTH], STATUS_BACKGROUND);
        assert_eq!(pixels[200], 0);
        // В первой строке есть текст.
        assert!(
            pixels[10 * WIDTH..][..200]
                .iter()
                .any(|&pixel| pixel != STATUS_BACKGROUND)
        );
        assert_eq!(tree_row(row as f64 * 1.5, 1.0, &tree), 1);
    }
}
