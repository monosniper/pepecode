//! Текст вкладки: язык, что о тексте известно (подсветка, токены сервера, свёртки, знаки
//! интерфейсов, предпросмотр, git), и разбор, сервер и проверка после его изменения.

use std::{path::PathBuf, sync::Arc};

use crate::lang::{
    semantic_tokens::Token,
    syntax::{self, Colors, Contracts, Heirs, Language, Request},
};
use crate::{
    app::{App, Event},
    viewers::ViewKind,
};

impl App {
    /// Язык, которым подсвечивается вкладка `index`: он включён в настройках, а файл не больше
    /// порога.
    pub(crate) fn language(&self, index: usize) -> Option<Language> {
        let buffer = self.tabs[index].buffer();
        let language = Language::of(buffer.path())
            .filter(|language| self.settings.languages[language.module()]);

        language.filter(|language| buffer.len_bytes() <= language.limit())
    }

    /// Текст вкладки `index` новый (открыт, изменён, перечитан): он уходит в предпросмотр,
    /// потоку подсветки (цвета приходят событием `Colored`; файл выключенного языка и файл
    /// больше порога остаются без цветов), языковому серверу и на проверку.
    pub(crate) fn text_changed(&mut self, index: usize) {
        if !ViewKind::of(self.tabs[index].buffer().path()).edits_text() {
            return;
        }
        self.ask_preview();
        self.highlight(index);
        self.tell_server(index);
        self.check_soon(index);
    }

    /// Предпросмотр справа (Markdown, таблица, SVG) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен; у файла крупнее порога - надпись.
    /// Скрытые вкладки ждут показа.
    pub(crate) fn ask_preview(&mut self) {
        let Some(buffer) = self.tabs.get(self.active).map(pepe_core::Editor::buffer) else {
            return;
        };
        let path = buffer.path();
        if !self.preview_shown
            || !crate::viewers::preview::has(path)
            || !ViewKind::of(path).edits_text()
        {
            return;
        }
        let parsed = self.known.entry(path.to_owned()).or_default();
        if parsed.preview_asked == Some(buffer.revision()) {
            return;
        }
        parsed.preview_asked = Some(buffer.revision());
        if buffer.len_bytes() > crate::viewers::preview::LIMIT {
            parsed.preview = Some(crate::viewers::preview::too_large());
            return self.redraw();
        }
        let proxy = self.proxy.map(|(path, ready)| Event::Preview(path, ready));
        let queue = self
            .preview_queue
            .get_or_insert_with(|| crate::viewers::preview::worker(proxy));
        let _ = queue.send(buffer.snapshot());
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: crate::viewers::preview::Preview) {
        if self.tab_of(&path).is_some() {
            let known = self.known.entry(path).or_default();
            known.preview = Some(crate::viewers::preview::keep_last(
                known.preview.as_ref(),
                ready,
            ));
        }
        self.redraw();
    }

    /// Текст вкладки `index` уходит потоку подсветки; без языка снимается всё полученное
    /// разбором.
    fn highlight(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let Some(language) = self.language(index) else {
            let had = (self.known.get_mut(buffer.path())).is_some_and(Known::forget_syntax);
            if had && index == self.active {
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        let sent = (self.syntax.as_ref()).map(|syntax| syntax.send(Request { language, text }));
        if sent.is_some_and(|sent| sent.is_err()) {
            // Поток завершён паникой: она уже в логе. Новые просьбы не шлются, а прежние цвета
            // и знаки снимаются: без него они разошлись бы с текстом.
            self.syntax = None;
            self.known.values_mut().for_each(|parsed| {
                parsed.forget_syntax();
            });
            self.fail("поток подсветки синтаксиса остановился: подробности в логе".into());
        }
    }

    /// Цвета подсветки файла `path`. Ответ для текста, уже изменённого, тоже применяется: он
    /// ближе к тексту, чем прежние цвета, а за ним идёт ответ для нынешнего.
    pub(crate) fn colored(&mut self, path: PathBuf, colored: Result<syntax::Parsed, String>) {
        // Вкладку закрыли, язык выключили или файл перерос порог, пока текст разбирался.
        let Some(index) = self
            .tab_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(syntax::Parsed {
                colors,
                folds,
                contracts,
                heirs,
            }) => {
                let parsed = self.known.entry(path.clone()).or_default();
                parsed.heirs = heirs;
                parsed.foldable = Arc::new(folds);
                parsed.contracts = Arc::new(contracts);
                parsed.plain = Some(Arc::new(colors));
                self.resolve(&path);
                if index == self.active {
                    self.redraw();
                }
            }
            Err(error) => self.fail(error),
        }
    }

    /// Семантические токены файла `file` с номером текста `revision` пришли от сервера.
    pub(crate) fn tokens_arrived(
        &mut self,
        file: PathBuf,
        revision: u64,
        tokens: Vec<crate::lang::semantic_tokens::Token>,
    ) {
        let Some(index) = (self.tab_of(&file)).filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        let lines = self.tabs[index].buffer().line_count();
        self.known.entry(file.clone()).or_default().tokens = Some(Tokens {
            revision,
            lines,
            tokens: tokens.into(),
        });
        if index == self.active {
            self.redraw();
        }
    }
}

/// Семантические токены сервера и текст, к которому они относятся: его номер и число строк.
pub(crate) struct Tokens {
    pub(crate) revision: u64,
    pub(crate) lines: usize,
    pub(crate) tokens: Arc<[Token]>,
}

impl Tokens {
    /// Годятся ли токены для текста `buffer`: пока ответ о новом тексте не пришёл, остаются
    /// прежние токены, если строк столько же, иначе цвета сервера мигали бы на каждую букву.
    pub(crate) fn fit(&self, buffer: &pepe_core::Buffer) -> bool {
        self.revision == buffer.revision() || self.lines == buffer.line_count()
    }
}

/// Знак у метода, реализующего метод интерфейса: строка метода, файл и место метода
/// интерфейса.
#[derive(Clone)]
pub(crate) struct Up {
    pub(crate) line: usize,
    pub(crate) file: PathBuf,
    pub(crate) at: pepe_core::Cursor,
}

/// Что известно о тексте файла вкладки из подсветки, сервера и git.
#[derive(Default)]
pub(crate) struct Known {
    /// Подсветка грамматики: токены сервера накладываются на неё при отрисовке строки.
    pub(crate) plain: Option<Arc<Colors>>,
    pub(crate) tokens: Option<Tokens>,
    /// Места свёртки: первая и последняя строка.
    pub(crate) foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у них знак реализаций.
    pub(crate) contracts: Arc<Contracts>,
    /// Методы классов, реализующих интерфейс.
    pub(crate) heirs: Heirs,
    /// Знаки перехода к методу интерфейса.
    pub(crate) ups: Vec<Up>,
    /// Строки этих знаков для отрисовки: считаются вместе с ними, а не на каждом кадре.
    pub(crate) up_lines: Arc<Vec<usize>>,
    /// Готовое для предпросмотра справа (Markdown, таблица, SVG), разобранное в фоне.
    pub(crate) preview: Option<crate::viewers::preview::Preview>,
    /// Номер текста, разбор которого для предпросмотра уже спрошен.
    pub(crate) preview_asked: Option<u64>,
    /// Масштаб картинки SVG в предпросмотре; `None` - вписана целиком.
    pub(crate) zoom: Option<crate::paint::Zoom>,
    /// Строки, изменённые от ревизии просмотра, по сведениям git.
    pub(crate) changes: Arc<Vec<usize>>,
    /// Кто менял каждую строку, по сведениям git; `None` - не спрашивали.
    pub(crate) blame: Option<Arc<crate::vcs::git::Blames>>,
    /// Номер последнего вопроса git о строках файла: ответы на прежние отбрасываются.
    pub(crate) blame_asked: u64,
    /// Докблоки файла чужой библиотеки и их вид.
    pub(crate) docs: crate::lang::docs::Docs,
}

impl Known {
    /// Снимает всё, что получено разбором текста и ответами сервера о нём: цвета, токены,
    /// свёртки и знаки интерфейсов. `true` - что-то было.
    pub(crate) fn forget_syntax(&mut self) -> bool {
        let had = self.plain.is_some()
            || !self.foldable.is_empty()
            || !self.contracts.is_empty()
            || !self.up_lines.is_empty();
        (self.plain, self.tokens) = (None, None);
        (self.foldable, self.contracts) = Default::default();
        (self.heirs, self.ups, self.up_lines) = Default::default();

        had
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn large_file_gets_a_note_instead_of_a_preview() {
        let text = "слово ".repeat(crate::viewers::preview::LIMIT / 10);
        let (mut app, _events) = crate::app::tests::with_tab("large.md", &text);
        app.preview_shown = true;
        app.ask_preview();
        let path = app.tabs[0].buffer().path();
        assert!(app.known[path].preview.is_some() && app.preview_queue.is_none());
    }

    #[test]
    fn forgotten_syntax_leaves_no_signs_and_no_colors() {
        let (mut app, _events) = crate::app::tests::with_tab("forget.php", "<?php\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let known = app.known.entry(path.clone()).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([])]));
        known.foldable = Arc::new(vec![(0, 1)]);
        known.up_lines = Arc::new(vec![0]);
        known.changes = Arc::new(vec![1]);
        assert!(known.forget_syntax() && !known.forget_syntax());
        let decor = app.decor(&app.tabs[0]);
        assert!(decor.foldable.is_empty() && decor.contracts.is_empty() && decor.ups.is_empty());
        assert!(decor.tints.is_none() && !app.known[&path].changes.is_empty());
    }

    #[test]
    fn tokens_of_an_older_text_stay_while_the_line_count_holds() {
        let (mut app, _events) = crate::app::tests::with_tab("tokens.php", "<?php\n$a;\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let known = app.known.entry(path).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([]); 3]));
        let buffer = app.tabs[0].buffer();
        known.tokens = Some(Tokens {
            revision: buffer.revision(),
            lines: buffer.line_count(),
            tokens: Arc::from([]),
        });
        let tokens = |app: &App| app.decor(&app.tabs[0]).tokens.is_some();
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Type("b".into()));
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Insert("\n".into()));
        assert!(!tokens(&app));
    }
}
