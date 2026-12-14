//! Докблоки в файлах чужих библиотек (`pepe_core::is_outside_project`) PHP, JavaScript и TypeScript
//! показываются оформленными: блок - высокая строка свёртки (`Command::Tall`) в столько рядов,
//! сколько занимает его отрисовка при ширине области (раскладывает `Texts` по `Blocks`). Щелчок
//! по блоку или его знаку переключает вид блока, пункт меню - всего файла; правка и курсор
//! внутри блока разворачивают его свёрткой ядра. Вид помнится до конца сеанса.

use std::sync::Arc;

use pepe_core::Snapshot;

use crate::{lang::hints::docblock, paint};

/// Докблоки файла и их вид.
#[derive(Debug, Default)]
pub(crate) struct Docs {
    /// Номер текста, по которому найдены блоки.
    pub(crate) revision: Option<u64>,
    pub(crate) blocks: Arc<Vec<paint::DocBlock>>,
    /// Весь файл показан исходным текстом.
    pub(crate) raw: bool,
    /// Блоки оформлены после открытия или возврата к оформленному виду.
    pub(crate) started: bool,
    /// Ширина области, масштаб, размер кода (по нему кегль блока) и номер текста, при которых
    /// посчитаны высоты блоков.
    pub(crate) laid: Option<(usize, u32, u32, u64)>,
}

/// Докблоки текста `text` с их разметкой.
pub(crate) fn blocks(text: &Snapshot) -> Vec<paint::DocBlock> {
    let lines: Vec<String> = (0..text.line_count())
        .map(|index| text.line(index))
        .collect();
    let found = docblock::find(lines.iter());

    (found.into_iter())
        .map(|(head, last)| paint::DocBlock {
            head,
            last,
            text: docblock::markdown(lines[head..=last].iter().map(String::as_str)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pepe_core::{Buffer, Cursor, Editor, Motion};

    use super::*;
    use crate::app::App;
    use crate::app::tests::{text, with_tab};
    use crate::editor::texts::msg::ScrollAfter;
    use crate::lang::hints::msg::HintsMsg;
    use crate::lang::syntax::Language;
    use pepe_core::Command;

    const SOURCE: &str = "<?php\nclass A\n{\n    /**\n     * Описание.\n     *\n     * @param int $a первый\n     */\n    function a($a) {}\n}\n";

    /// Окно шириной `width`: по нему такт кадра раскладывает докблоки.
    fn window(width: u32) {
        crate::app::harness::window(crate::app::component::Screen {
            width,
            height: 800,
            factor: 1.0,
            maximized: false,
        });
    }

    /// Вкладка библиотечного файла (вне проекта) с оформленным докблоком строк 3-7.
    fn library() -> App {
        let (mut app, _events) = with_tab("lib.php", SOURCE);
        crate::app::tests::open_project(&mut app, PathBuf::from("/project"));
        crate::app::tests::opened(&mut app, 0);
        window(1000);
        app.frame_fact();

        app
    }

    fn raw(app: &App) -> Option<bool> {
        app.parts.texts.docs_raw()
    }

    fn rendered(app: &App) -> bool {
        (crate::app::tests::tab(app, 0).folds())
            .iter()
            .any(|fold| fold.head == 3 && fold.last == 7 && fold.rows > 1)
    }

    #[test]
    fn library_docblocks_are_rendered_and_toggled_by_click_and_menu() {
        let mut app = library();
        assert!(rendered(&app));
        assert_eq!(raw(&app), Some(false));
        assert!(
            crate::app::component::Has::<crate::lang::hints::Hints>::part(&app.parts).known
                [crate::app::tests::tab(&app, 0).buffer().path()]
            .docs
            .blocks[0]
                .text
                .contains("| Параметры: | `int $a` \u{2013} первый |")
        );
        // Щелчок по блоку - текстом, по знаку - снова оформленным.
        app.send(HintsMsg::ToggleDoc(3));
        assert!(crate::app::tests::tab(&app, 0).folds().is_empty());
        window(1000);
        app.frame_fact();
        assert!(!rendered(&app));
        app.send(HintsMsg::ToggleDoc(3));
        assert!(rendered(&app));
        // Весь файл текстом и обратно.
        app.send(HintsMsg::Docs { raw: true });
        assert!(crate::app::tests::tab(&app, 0).folds().is_empty());
        window(1000);
        app.frame_fact();
        assert_eq!((rendered(&app), raw(&app)), (false, Some(true)));
        app.send(HintsMsg::Docs { raw: false });
        window(1000);
        app.frame_fact();
        assert!(rendered(&app));
        // Ширина меняет высоту блока.
        let rows = app.parts.texts[&app.parts.panes[0]].rows_of(3);
        window(500);
        app.frame_fact();
        assert!(crate::app::tests::tab(&app, 0).rows_of(3) >= rows);
    }

    #[test]
    fn jump_or_edit_inside_opens_the_block_and_it_stays_open() {
        let mut app = library();
        // Переход на строку внутри блока раскрывает его.
        let inside = Cursor { line: 6, column: 8 };
        app.edit_shown(
            Command::Place {
                cursor: inside,
                select: false,
            },
            ScrollAfter::Reveal,
        );
        assert!(!rendered(&app));
        window(1000);
        app.frame_fact();
        assert!(!rendered(&app));
        // Правка в первой строке оформленного блока раскрывает его, текст правится.
        app.send(HintsMsg::ToggleDoc(3));
        let head = Cursor { line: 3, column: 0 };
        app.edit_shown(
            Command::Place {
                cursor: head,
                select: false,
            },
            ScrollAfter::Reveal,
        );
        assert!(rendered(&app));
        app.edit_shown(Command::Type("x".into()), ScrollAfter::Reveal);
        assert!(!rendered(&app));
        assert!(text(&app).contains("x    /**"));
        // Курсор проходит оформленный блок одним шагом.
        app.edit_shown(Command::Undo, ScrollAfter::Reveal);
        app.send(HintsMsg::ToggleDoc(3));
        let above = Cursor { line: 2, column: 0 };
        app.edit_shown(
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
        app.edit_shown(step(), ScrollAfter::Reveal);
        app.edit_shown(step(), ScrollAfter::Reveal);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor().line, 8);
        assert!(rendered(&app));
    }

    #[test]
    fn link_in_a_block_opens_the_page_or_asks_where_the_name_is_defined() {
        let source = "<?php\nclass A\n{\n    /**\n     * См. {@link https://x.y сайт}.\n     *\n     * @see Builder::make()\n     */\n    function a() {}\n}\n";
        // Файл библиотеки (блоки оформлены); сервер PHP запущен и не готов: вопрос об
        // определении ждёт его.
        let scene = (crate::app::harness::Scene::new().project(&[("vendor/links.php", source)]))
            .settings("server.php = intelephense --stdio\ninlay_hints = off\n")
            .server("php", crate::app::harness::fake::Replies::new())
            .open("vendor/links.php");
        let mut h = scene.build(crate::app::harness::Order::Forward);
        h.with_app(|app| {
            app.frame_fact();
            let block = crate::app::component::Has::<crate::lang::hints::Hints>::part(&app.parts)
                .known[crate::app::tests::tab(app, 0).buffer().path()]
            .docs
            .blocks[0]
                .clone();
            let editor = &app.parts.texts[&app.parts.panes[0]];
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
            let link = |index| app.painter.link(index).cloned().unwrap();
            let (page, name) = (link(0), link(1));
            assert_eq!(
                (page.url.as_str(), name.doc.is_some()),
                ("https://x.y", true)
            );
            // Имя кода - вопрос об определении в месте имени в тексте блока, курсор и блок на месте.
            let at = (10.0, 10.0);
            app.send(HintsMsg::OpenLink { link: name, at });
            let servers = crate::lsp::language_servers::tests::servers(app);
            let asked = servers.wanted().expect("вопрос ждёт сервер");
            assert_eq!(asked.position, (6, 21));
            assert_eq!(
                crate::app::tests::tab(app, 0).cursor(),
                Cursor { line: 0, column: 0 }
            );
            assert!(rendered(app));
        });
    }

    #[test]
    fn project_files_keep_their_docblocks_as_text() {
        let (mut app, _events) = with_tab("own.php", SOURCE);
        let path = app.parts.panes[0].to_owned();
        crate::app::tests::open_project(&mut app, path.parent().unwrap().to_owned());
        window(1000);
        app.frame_fact();
        assert!(crate::app::tests::tab(&app, 0).folds().is_empty());
        assert_eq!(raw(&app), None);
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
            let found = blocks(&editor.buffer().snapshot());
            for block in &found {
                let rows = painter.doc_rows(&editor, block, width, scale);
                let (head, last) = (block.head, block.last);
                editor.apply(Command::Tall { head, last, rows });
            }
            let colors = crate::lang::syntax::snippet_colors(Language::Php, &text);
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
