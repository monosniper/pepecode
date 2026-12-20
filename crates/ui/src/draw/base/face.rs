//! Начертания текста: шрифт, кегль, высота строки, насыщенность.

use super::{FONT_SIZE, LINE_HEIGHT, code_zoom, size};

/// Начертание текста по стилям шрифтов дизайн-системы.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Код в редакторе и области, разложенные в его ячейках (`code`): кегль следует за
    /// размером кода.
    Code,
    /// Моноширинный текст интерфейса кеглем кода по умолчанию: поле и имена файлов поиска по
    /// проекту; за размером кода не следует.
    Plain,
    /// Основной текст интерфейса: дерево, вкладки (`ui-body`).
    Body,
    /// Активная вкладка, имя проекта в заголовке (`ui-body-strong`).
    Strong,
    /// Строка статуса и подписи (`ui-caption`).
    Caption,
    /// Сегменты переключателей (`ui-label`).
    Label,
    /// Счётчики, git-буквы, даты в колонке авторов (`code-micro`).
    Small,
    /// Код в списках, подсказках и полях поиска (`code-small`).
    Mono,
    /// Поле запроса окна поиска файла (JetBrains Mono 15/20).
    Query,
    /// Заголовок окна поиска по проекту (Onest 14/20, 600).
    Title,
    /// Заголовок окошка вопроса (`ui-dialog`: Onest 16/22, 600).
    Dialog,
    /// Знак "PepeCode" стартового экрана (`ui-display`: Onest 28/32, 600).
    Display,
    /// Текст оформленного докблока: кегль кода, строка 125% (как "Rendered view" IDEA);
    /// следует за размером кода.
    Doc,
    /// Полужирный текст оформленного докблока.
    DocStrong,
    /// Код оформленного докблока: 96% кегля кода, строка 120%.
    DocCode,
    /// Подсказка в коде на плашке: 85% кегля кода; следует за размером кода.
    Inlay,
    /// Текст предпросмотра Markdown (`ui-prose`: Onest 14/22).
    Prose,
    /// Жирное в тексте предпросмотра (Onest 14/22, 600).
    ProseStrong,
    /// Код в строке предпросмотра (JetBrains Mono 12, строка 22).
    ProseCode,
    /// Заголовки предпросмотра первого и второго уровня (`ui-title-l`, `ui-subheading`).
    Heading1,
    Heading2,
    /// Шапка таблицы предпросмотра (Onest 12/18, 560).
    TableHead,
}

impl Face {
    pub(crate) const ALL: [Self; 22] = [
        Self::Code,
        Self::Plain,
        Self::Body,
        Self::Strong,
        Self::Caption,
        Self::Label,
        Self::Small,
        Self::Mono,
        Self::Query,
        Self::Title,
        Self::Dialog,
        Self::Display,
        Self::Doc,
        Self::DocStrong,
        Self::DocCode,
        Self::Inlay,
        Self::Prose,
        Self::ProseStrong,
        Self::ProseCode,
        Self::Heading1,
        Self::Heading2,
        Self::TableHead,
    ];

    /// Семейство, кегль и высота строки при масштабе 1, вес.
    pub(super) const fn spec(self) -> (&'static str, f32, f32, u16) {
        match self {
            Self::Code | Self::Plain => ("JetBrains Mono", FONT_SIZE, LINE_HEIGHT, 400),
            Self::Body => ("Onest", 13.0, 18.0, 400),
            Self::Strong => ("Onest", 13.0, 18.0, 560),
            Self::Caption => ("Onest", 12.0, 16.0, 400),
            Self::Label => ("Onest", 12.0, 16.0, 560),
            Self::Small => ("JetBrains Mono", 11.0, 16.0, 400),
            Self::Mono => ("JetBrains Mono", 12.0, 18.0, 400),
            Self::Query => ("JetBrains Mono", 15.0, 20.0, 400),
            Self::Title => ("Onest", 14.0, 20.0, 600),
            Self::Dialog => ("Onest", 16.0, 22.0, 600),
            Self::Display => ("Onest", 28.0, 32.0, 600),
            Self::Doc => ("Onest", FONT_SIZE, FONT_SIZE * 1.25, 400),
            Self::DocStrong => ("Onest", FONT_SIZE, FONT_SIZE * 1.25, 700),
            Self::DocCode => (
                "JetBrains Mono",
                FONT_SIZE * 0.96,
                FONT_SIZE * 0.96 * 1.2,
                400,
            ),
            Self::Inlay => (
                "JetBrains Mono",
                FONT_SIZE * pepe_core::INLAY_SIZE,
                FONT_SIZE,
                400,
            ),
            Self::Prose => ("Onest", 14.0, 22.0, 400),
            Self::ProseStrong => ("Onest", 14.0, 22.0, 600),
            Self::ProseCode => ("JetBrains Mono", 12.0, 22.0, 400),
            Self::Heading1 => ("Onest", 22.0, 28.0, 600),
            Self::Heading2 => ("Onest", 18.0, 26.0, 600),
            Self::TableHead => ("Onest", 12.0, 18.0, 560),
        }
    }

    /// Высота строки начертания в пикселях.
    pub(crate) fn line(self, scale: f32) -> usize {
        self.line_at(scale, code_zoom::get())
    }

    /// Высота строки начертания в пикселях при размере кода `code`.
    pub(crate) fn line_at(self, scale: f32, code: f32) -> usize {
        size(self.spec().2, scale * self.zoom(code))
    }

    /// Во сколько раз начертание крупнее своего кегля при масштабе интерфейса: у кода - `code`,
    /// размер кода к размеру шрифта интерфейса.
    pub(super) fn zoom(self, code: f32) -> f32 {
        match self {
            Self::Code | Self::Doc | Self::DocStrong | Self::DocCode | Self::Inlay => code,
            _ => 1.0,
        }
    }

    /// Верх строки начертания, стоящей посередине полосы с верхом `top` и высотой `height`.
    pub(crate) fn centered(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.line(scale) as i32) / 2
    }
}
