//! Докблоки в файлах чужих библиотек (`pepe_core::is_outside_project`) PHP, JavaScript и TypeScript
//! показываются оформленными: блок - высокая строка свёртки (`Command::Tall`) в столько рядов,
//! сколько занимает его отрисовка при ширине области. Щелчок по блоку или его знаку
//! переключает вид блока, пункт меню - всего файла; правка и курсор внутри блока
//! разворачивают его свёрткой ядра. Вид помнится до конца сеанса.

use std::sync::Arc;

use pepe_core::{Buffer, Command, Editor};

use crate::{app::App, editor::commands::ScrollAfter};
use crate::{
    lang::{docblock, syntax::Language},
    paint,
};

/// Докблоки файла и их вид.
#[derive(Default)]
pub(crate) struct Docs {
    /// Номер текста, по которому найдены блоки.
    revision: Option<u64>,
    pub(crate) blocks: Arc<Vec<paint::DocBlock>>,
    /// Весь файл показан исходным текстом.
    raw: bool,
    /// Блоки оформлены после открытия или возврата к оформленному виду.
    started: bool,
    /// Ширина области, масштаб, размер кода (по нему кегль блока) и номер текста, при которых
    /// посчитаны высоты блоков.
    laid: Option<(usize, u32, u32, u64)>,
    /// Ширина области и масштаб прошлого кадра: по ним считается высота блока при щелчке.
    room: Option<(usize, f32)>,
}

/// Докблоки текста `buffer` с их разметкой.
fn blocks(buffer: &Buffer) -> Vec<paint::DocBlock> {
    let line = |index| buffer.line(index, 0..buffer.line_len(index));
    let found = docblock::find((0..buffer.line_count()).map(line));

    (found.into_iter())
        .map(|(head, last)| {
            let lines: Vec<_> = (head..=last).map(line).collect();

            paint::DocBlock {
                head,
                last,
                text: docblock::markdown(lines.iter().map(|text| text.as_ref())),
            }
        })
        .collect()
}

/// Показан ли блок `block` оформленным в редакторе `editor`.
fn rendered(editor: &Editor, block: &paint::DocBlock) -> bool {
    (editor.folds())
        .iter()
        .any(|fold| (fold.head, fold.last) == (block.head, block.last) && fold.rows > 1)
}

impl App {
    /// Оформляются ли докблоки вкладки `index`: файл чужой библиотеки на языке с докблоками.
    fn documented(&self, index: usize) -> bool {
        let languages = [
            Language::Php,
            Language::JavaScript,
            Language::TypeScript,
            Language::Tsx,
        ];
        let library = pepe_core::is_outside_project(
            self.tabs[index].buffer().path(),
            self.files.tree().root(),
        );

        library && (self.language(index)).is_some_and(|language| languages.contains(&language))
    }

    /// Перед кадром: докблоки вкладки `index` найдены по нынешнему тексту, высоты оформленных
    /// посчитаны по ширине области `width`; после открытия оформляются все, кроме блока под
    /// курсором.
    pub(crate) fn lay_docs(&mut self, index: usize, width: usize, scale: f32) {
        if index >= self.tabs.len() || !self.documented(index) {
            return;
        }
        let zoom = self.chrome.settings().code_zoom().to_bits();
        let editor = &mut self.tabs[index];
        let revision = editor.buffer().revision();
        let known = self
            .lang
            .text_facts
            .entry(editor.buffer().path().to_owned());
        let docs = &mut known.or_default().docs;
        if docs.revision != Some(revision) {
            docs.blocks = Arc::new(blocks(editor.buffer()));
            docs.revision = Some(revision);
        }
        docs.room = Some((width, scale));
        let key = (width, scale.to_bits(), zoom, revision);
        if docs.raw || (docs.started && docs.laid == Some(key)) {
            return;
        }
        let start = !std::mem::replace(&mut docs.started, true);
        docs.laid = Some(key);
        let cursor = editor.cursor().line;
        for block in docs.blocks.iter() {
            let open = (block.head + 1..=block.last).contains(&cursor);
            if (start && !open) || rendered(editor, block) {
                let rows = self.painter.doc_rows(editor, block, width, scale);
                let (head, last) = (block.head, block.last);
                editor.apply(Command::Tall { head, last, rows });
            }
        }
    }

    /// Щелчок по докблоку с первой строкой `line` или по его знаку: оформленный блок
    /// показывается исходным текстом, исходный - оформленным.
    pub(crate) fn toggle_doc(&mut self, line: usize) {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return;
        };
        let Some(docs) =
            (self.lang.text_facts.get_mut(editor.buffer().path())).map(|known| &mut known.docs)
        else {
            return;
        };
        let Some(block) = docs.blocks.iter().find(|block| block.head == line).cloned() else {
            return;
        };
        let Some((width, scale)) = docs.room else {
            return;
        };
        // Один блок оформленным - файл больше не весь текстом; высоты остальных не пересчитаны.
        (docs.raw, docs.started, docs.laid) = (false, true, None);
        let command = match rendered(editor, &block) {
            true => Command::Fold(block.head, block.last),
            false => Command::Tall {
                head: block.head,
                last: block.last,
                rows: self.painter.doc_rows(editor, &block, width, scale),
            },
        };
        self.apply_silently(command, ScrollAfter::Stay);
    }

    /// Есть ли у показанной вкладки докблоки и показаны ли они текстом.
    pub(crate) fn docs_shown_raw(&self) -> Option<bool> {
        let editor = self.tabs.shown()?;
        let docs = &self.lang.text_facts.get(editor.buffer().path())?.docs;

        (self.documented(self.tabs.active()) && !docs.blocks.is_empty()).then_some(docs.raw)
    }

    /// Докблоки показанной вкладки - исходным текстом при `raw`, иначе оформленными.
    pub(crate) fn show_docs_raw(&mut self, raw: bool) {
        let Some(editor) = self.tabs.shown_mut() else {
            return;
        };
        let Some(docs) =
            (self.lang.text_facts.get_mut(editor.buffer().path())).map(|known| &mut known.docs)
        else {
            return;
        };
        (docs.raw, docs.started, docs.laid) = (raw, false, None);
        if raw {
            for block in docs.blocks.iter() {
                if rendered(editor, block) {
                    editor.apply(Command::Fold(block.head, block.last));
                }
            }
        }
        self.redraw();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pepe_core::{Cursor, Motion};

    use super::*;
    use crate::{
        app::tests::{text, with_tab},
        lang::code_nav::LinkTarget,
    };

    const SOURCE: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

    /// Вкладка библиотечного файла (вне проекта) с оформленным докблоком строк 3-7.
    fn library() -> App {
        let (mut app, _events) = with_tab("lib.php", SOURCE);
        app.files.open_project(PathBuf::from("/project"));
        app.lay_docs(0, 600, 1.0);

        app
    }

    fn rendered(app: &App) -> bool {
        (app.tabs[0].folds())
            .iter()
            .any(|fold| fold.head == 3 && fold.last == 7 && fold.rows > 1)
    }

    #[test]
    fn library_docblocks_are_rendered_and_toggled_by_click_and_menu() {
        let mut app = library();
        assert!(rendered(&app));
        assert_eq!(app.docs_shown_raw(), Some(false));
        assert!(
            app.lang.text_facts[app.tabs[0].buffer().path()].docs.blocks[0]
                .text
                .contains("| Параметры: | `int $a` \u{2013} первый |")
        );
        // Щелчок по блоку - текстом, по знаку - снова оформленным.
        app.toggle_doc(3);
        assert!(app.tabs[0].folds().is_empty());
        app.lay_docs(0, 600, 1.0);
        assert!(!rendered(&app));
        app.toggle_doc(3);
        assert!(rendered(&app));
        // Весь файл текстом и обратно.
        app.show_docs_raw(true);
        assert!(app.tabs[0].folds().is_empty());
        app.lay_docs(0, 600, 1.0);
        assert_eq!((rendered(&app), app.docs_shown_raw()), (false, Some(true)));
        app.show_docs_raw(false);
        app.lay_docs(0, 600, 1.0);
        assert!(rendered(&app));
        // Ширина меняет высоту блока.
        let rows = app.tabs[0].rows_of(3);
        app.lay_docs(0, 200, 1.0);
        assert!(app.tabs[0].rows_of(3) >= rows);
    }

    #[test]
    fn jump_or_edit_inside_opens_the_block_and_it_stays_open() {
        let mut app = library();
        // Переход на строку внутри блока раскрывает его.
        let inside = Cursor { line: 6, column: 8 };
        app.apply_silently(
            Command::Place {
                cursor: inside,
                select: false,
            },
            ScrollAfter::Reveal,
        );
        assert!(!rendered(&app));
        app.lay_docs(0, 600, 1.0);
        assert!(!rendered(&app));
        // Правка в первой строке оформленного блока раскрывает его, текст правится.
        app.toggle_doc(3);
        let head = Cursor { line: 3, column: 0 };
        app.apply_silently(
            Command::Place {
                cursor: head,
                select: false,
            },
            ScrollAfter::Reveal,
        );
        assert!(rendered(&app));
        app.apply_silently(Command::Type("x".into()), ScrollAfter::Reveal);
        assert!(!rendered(&app));
        assert!(text(&app).contains("x    /**"));
        // Курсор проходит оформленный блок одним шагом.
        app.apply_silently(Command::Undo, ScrollAfter::Reveal);
        app.toggle_doc(3);
        let above = Cursor { line: 2, column: 0 };
        app.apply_silently(
            Command::Place {
                cursor: above,
                select: false,
            },
            ScrollAfter::Reveal,
        );
        let step = || Command::Move {
            motion: Motion::Lines(1),
            select: false,
        };
        app.apply_silently(step(), ScrollAfter::Reveal);
        app.apply_silently(step(), ScrollAfter::Reveal);
        assert_eq!(app.tabs[0].cursor().line, 8);
        assert!(rendered(&app));
    }

    #[test]
    fn link_in_a_block_opens_the_page_or_asks_where_the_name_is_defined() {
        let source = "<?php\nclass A\n{\n    /**\n     * См. {@link https://x.y сайт}.\n     *\n     * @see Builder::make()\n     */\n    function a() {}\n}\n";
        let (mut app, _events) = with_tab("links.php", source);
        // Корень проекта - существующий каталог: в нём запускается языковой сервер.
        app.files
            .open_project(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        app.lay_docs(0, 600, 1.0);
        let block = app.lang.text_facts[app.tabs[0].buffer().path()].docs.blocks[0].clone();
        let editor = &app.tabs[0];
        let decor = paint::TextDecorations {
            docs: Arc::new(vec![block]),
            ..paint::TextDecorations::default()
        };
        let (width, height) = (600, 400);
        let mut pixels = vec![0u32; width * height];
        let area = paint::Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        app.painter.begin();
        let canvas = &mut paint::Canvas::new(&mut pixels, width, area);
        (app.painter).pane(canvas, 1.0, (Some(editor), &decor, None, None), false);
        assert_eq!(
            app.link_goal(0),
            Some(LinkTarget::Page("https://x.y".into()))
        );
        // Имя кода - вопрос об определении в месте имени в тексте блока, курсор и блок на месте.
        let make = Cursor {
            line: 6,
            column: 21,
        };
        assert_eq!(app.link_goal(1), Some(LinkTarget::Code(make)));
        let php = Language::Php.module();
        let command: crate::lsp::Program = vec!["cat".into()];
        app.lsp.provide(php, command.clone());
        app.open_link(1);
        let asked = app.lsp.service(&command).unwrap().wanted.as_ref().unwrap();
        assert_eq!(asked.position, (6, 21));
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 0, column: 0 });
        assert!(rendered(&app));
    }

    #[test]
    fn project_files_keep_their_docblocks_as_text() {
        let (mut app, _events) = with_tab("own.php", SOURCE);
        let path = app.tabs[0].buffer().path().to_owned();
        app.files.open_project(path.parent().unwrap().to_owned());
        app.lay_docs(0, 600, 1.0);
        assert!(app.tabs[0].folds().is_empty());
        assert_eq!(app.docs_shown_raw(), None);
    }

    /// Снимок оформленных докблоков PHP-файла `PEPE_DOC_SHOT` темами Графит и светлой рядом в
    /// PNG `PEPE_DOC_SHOT_PNG`:
    /// `PEPE_DOC_SHOT=<файл> PEPE_DOC_SHOT_PNG=<снимок> cargo test -- --ignored doc_shot`.
    #[test]
    #[ignore = "нужен файл на диске"]
    fn doc_shot() {
        let (Ok(file), Ok(out)) = (
            std::env::var("PEPE_DOC_SHOT"),
            std::env::var("PEPE_DOC_SHOT_PNG"),
        ) else {
            return;
        };
        let text = std::fs::read_to_string(&file).unwrap();
        let (width, height, scale) = (1000, 1600, 1.0);
        let mut pixels = vec![0u32; 2 * width * height];
        for (place, name) in ["dark", "light"].into_iter().enumerate() {
            let mut painter = paint::Painter::new();
            painter.set_theme(pepe_ui::theme::Theme::named(name).unwrap());
            let mut editor = Editor::new(Buffer::open(std::path::Path::new(&file)).unwrap());
            let found = blocks(editor.buffer());
            for block in &found {
                let rows = painter.doc_rows(&editor, block, width, scale);
                let (head, last) = (block.head, block.last);
                editor.apply(Command::Tall { head, last, rows });
            }
            // Тег `<?php` цвета снимают сами: строка тега - без цветов.
            let body = text.split_once('\n').map_or("", |(_, body)| body);
            let mut colors = crate::lang::syntax::snippet_colors(Language::Php, body);
            colors.insert(0, Default::default());
            let decor = paint::TextDecorations {
                docs: Arc::new(found),
                tints: Some(Arc::new(colors)),
                ..paint::TextDecorations::default()
            };
            let mut part = vec![0u32; width * height];
            let area = paint::Area {
                left: 0,
                top: 0,
                width,
                height,
            };
            let canvas = &mut paint::Canvas::new(&mut part, width, area);
            painter.pane(canvas, scale, (Some(&editor), &decor, None, None), false);
            for (row, line) in part.chunks(width).enumerate() {
                let at = row * 2 * width + place * width;
                pixels[at..at + width].copy_from_slice(line);
            }
        }
        let file = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
        let mut encoder = png::Encoder::new(file, (2 * width) as u32, height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let data: Vec<u8> = (pixels.iter())
            .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
            .collect();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
    }
}
