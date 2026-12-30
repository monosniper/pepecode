//! Чтение опубликованного и нарисованного.

use pepe_core::TextPosition;
use pepe_lib::editor::split_tree::PaneId;
use pepe_ui::{
    draw::{DrawList, Raster, parts::Tone},
    text::UiText,
};

use super::*;
use crate::{
    config::view::WrapSetting,
    exec::{
        ComponentId, StoredView,
        view::{AreaId, AreaKey, FileQuestion, QueryWorks, Rect, Stack, WorkView, Works},
    },
    files::view::{FileTree, TreeRowView},
    hints::view::Hover,
    panes::view::{ShownFiles, Tabs, tab_bar_area, text_area},
    popup::view::Dialog,
    search::view::{Prompt, PromptView},
    servers::view::{Outline, Problems, ProblemsView},
    status::view::BarNotice,
    texts::view::{Caret, Decorations, Text},
};

/// Надписи списка рисования без номеров строк: прямоугольник и текст.
pub fn lines(list: &DrawList) -> Vec<(Rect, String)> {
    let texts = list.texts().into_iter();
    // Номер строки отличается от кода только цветом: приглушённым или цветом курсора.
    let number_colors = [
        pepe_ui::draw::DEFAULT_STYLE.theme.dim,
        pepe_ui::draw::DEFAULT_STYLE.theme.accent,
    ];

    texts
        .filter(|it| {
            !number_colors.contains(&it.color) || !it.text.chars().all(|it| it.is_ascii_digit())
        })
        .map(|it| {
            let rect = Rect::new(it.left.into(), it.top.into(), it.width.into(), ROW_HEIGHT);

            (rect, it.text.to_owned())
        })
        .collect()
}

impl Harness {
    /// Место главного курсора в тексте `name`.
    pub fn caret_position(&self, name: &str) -> TextPosition {
        self.see::<Caret>(&self.path(name)).unwrap().position
    }

    /// `caret_position` парой: строка и столбец.
    pub fn caret_line_column(&self, name: &str) -> (usize, usize) {
        let position = self.caret_position(name);

        (position.line, position.column)
    }

    /// Полоса вкладок панели с номером `index`, считая слева направо и сверху вниз.
    pub fn tab_bar(&self, index: usize) -> AreaKey {
        let panes = &self.see::<Tabs>(&()).unwrap().panes;

        tab_bar_area(panes.get(index).map_or(PaneId(u32::MAX), |pane| pane.id))
    }

    /// Дерево разрезов редактора.
    pub fn splits(&self) -> String {
        self.see::<Tabs>(&()).unwrap().splits.to_text()
    }

    /// Вкладки панелей, например "!a *b|c": звёздочкой отмечены показанные, "!" - активная панель.
    /// После единственной панели тоже стоит "|".
    pub fn tabs(&self) -> String {
        let (tabs, shown_files) = self
            .see::<Tabs>(&())
            .zip(self.see::<ShownFiles>(&()))
            .unwrap();
        let mut words: Vec<String> = (tabs.panes.iter())
            .map(|pane| {
                let names = pane.tabs.iter().map(|path| {
                    let shown_mark = if pane.shown_path.as_ref() == Some(path) {
                        "*"
                    } else {
                        ""
                    };

                    format!(
                        "{shown_mark}{}",
                        path.file_name().unwrap().to_string_lossy()
                    )
                });
                let active_mark = if shown_files.active_pane == pane.id {
                    "!"
                } else {
                    ""
                };

                format!("{active_mark}{}", names.collect::<Vec<_>>().join(" "))
            })
            .collect();
        if words.len() == 1 {
            words.push(String::new());
        }

        words.join("|")
    }

    /// Надписи, нарисованные в первом месте области: прямоугольник ряда и текст.
    pub fn rows(&self, area: &AreaKey) -> Vec<(Rect, String)> {
        self.exec.drawn(area).next().map(lines).unwrap_or_default()
    }

    pub fn text_area(&self, name: &str) -> AreaKey {
        text_area(self.path(name))
    }

    /// Открытая строка поиска.
    pub fn prompt(&self) -> Option<&PromptView> {
        self.see::<Prompt>(&())
    }

    pub fn see<K: StoredView>(&self, id: &K::Id) -> Option<&K::Value> {
        self.exec.read::<K>(id)
    }

    pub fn text(&self, name: &str) -> String {
        self.see::<Text>(&self.path(name))
            .map_or("<закрыт>".into(), |it| it.snapshot.text())
    }

    /// Строки текста `name`, отмеченные добавленными или изменёнными.
    pub fn changed_lines(&self, name: &str) -> Vec<usize> {
        let decorations = self.see::<Decorations>(&(ComponentId::Changes, self.path(name)));
        let changes = decorations
            .into_iter()
            .flat_map(|it| match &it.inline_diff {
                Some(diff) => diff.changes.iter(),
                None => it.line_changes.iter(),
            });

        changes.flat_map(|change| change.new.clone()).collect()
    }

    pub fn is_dirty(&self, name: &str) -> bool {
        self.see::<Text>(&self.path(name))
            .is_some_and(|text| text.is_dirty)
    }

    /// Видимые строки дерева с отступом по уровню: "src>" - каталог свёрнут, "src<" - раскрыт, "*"
    /// в конце - строка выделена.
    pub fn tree(&self) -> Vec<String> {
        let lines = self.see::<FileTree>(&()).expect("дерево").lines.iter();
        let row_words = |row: &TreeRowView| {
            let name = row.path.file_name().unwrap().to_string_lossy();
            let arrow = match (row.dir, row.open) {
                (false, _) => "",
                (true, false) => ">",
                (true, true) => "<",
            };
            let mark = if row.is_marked { "*" } else { "" };

            format!("{}{name}{arrow}{mark}", " ".repeat(row.depth))
        };

        lines.map(row_words).collect()
    }

    /// Переносятся ли строки в показанном тексте.
    pub fn is_wrapped(&self) -> bool {
        let path = self
            .see::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        let text = path.and_then(|path| self.see::<Text>(path));
        let default_wrap = self.see::<WrapSetting>(&()).is_some_and(|wraps| *wraps);

        text.is_some_and(|text| text.wraps.unwrap_or(default_wrap))
    }

    /// Опубликованные замечания к файлу: номер строки и слова.
    pub fn problem_messages(&self, name: &str) -> Vec<(usize, String)> {
        let problems = self.see::<Problems>(&self.path(name));
        let all = problems.into_iter().flat_map(ProblemsView::iter);

        all.map(|(start, _, it)| (start.line, it.message.clone()))
            .collect()
    }

    /// Структура открытого файла: ревизия и имя первого символа.
    pub fn outline(&self, name: &str) -> Option<(u64, String)> {
        let outline = self.see::<Outline>(&self.path(name))?;

        Some((
            outline.revision,
            outline.file_structure.symbols[0].name.clone(),
        ))
    }

    /// Подпись работы в строке состояния.
    pub fn shown_work(&self) -> Option<UiText> {
        crate::status::view::shown_work(&self.exec.views()).map(|work| work.label)
    }

    /// Работы, за которыми следит компонент `component`.
    pub fn works_of(&self, component: ComponentId) -> &[WorkView] {
        self.see::<Works>(&component).map_or(&[], Vec::as_slice)
    }

    /// Подписи идущих запросов, по порядку начала и без повторов.
    pub fn query_works(&self) -> Vec<UiText> {
        let works = self.see::<QueryWorks>(&()).unwrap();
        let mut labels: Vec<UiText> = Vec::new();
        for work in works {
            if !labels.contains(&work.label) {
                labels.push(work.label);
            }
        }

        labels
    }

    /// Сообщение строки статуса. Слова составлены сейчас и живут до конца прогона: проверкам удобнее
    /// ссылка.
    pub fn notice(&self) -> Option<(&'static str, Tone)> {
        let notice = self.see::<BarNotice>(&()).unwrap().as_ref()?;

        Some((notice.text.to_string().leak(), notice.tone))
    }

    pub fn hint(&self) -> Option<String> {
        self.see::<Hover>(&()).map(|hover| hover.text.clone())
    }

    pub fn focus(&self) -> AreaKey {
        self.see::<Stack>(&()).unwrap().focused_area.clone()
    }

    pub fn is_visible(&self, area: &AreaKey) -> bool {
        self.see::<Stack>(&()).unwrap().order.contains(area)
    }

    pub fn popup(&self, area: AreaId) -> bool {
        self.is_visible(&AreaKey::new(ComponentId::Popup, area))
    }

    /// Область окошка с вопросом о файле `name`.
    pub fn question(&self, name: &str) -> AreaKey {
        AreaKey::new(
            ComponentId::Popup,
            AreaId::FileQuestion((ComponentId::Disk, self.path(name))),
        )
    }

    pub fn questions(&self) -> usize {
        self.exec.views().ids::<FileQuestion>().count()
    }

    /// Заголовок открытого окошка вопроса.
    pub fn title(&self) -> Option<String> {
        self.see::<Dialog>(&AreaId::Modal)
            .map(|dialog| dialog.title.clone())
    }

    /// Точки нынешнего кадра.
    pub fn pixels(&self) -> Vec<u32> {
        let size = (WIDTH as usize, HEIGHT as usize);
        let (mut pixels, mut raster) = (vec![0; size.0 * size.1], Raster::default());
        for list in self.exec.frame() {
            let style_and_fonts = (&pepe_ui::draw::DEFAULT_STYLE, self.exec.views().fonts());
            raster.draw(list, style_and_fonts, &mut pixels, size);
        }

        pixels
    }
}
