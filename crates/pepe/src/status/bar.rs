//! Рисование строки статуса и места под указателем в ней.

use pepe_lib::infra::{panics::NOTICE, util::relative};
use pepe_ui::{
    draw::{
        Area, DrawList, Face, Fonts, Icon, InputView, Item, Size, UiStyle,
        code::{FILL_ACTIVE, FILL_HOVER},
        pen::{FieldState, Pen, Status, Tone, status_field},
    },
    text::{CountNoun, Phrase, UiText, t},
};

use super::view::{NoticeView, STATUS, StatusInputView, open_input_line};
use crate::{
    claude_chats::view::PermissionRequest,
    config::view::Language,
    exec::{
        ViewReader,
        input::InputSource,
        view::{ActivityView, Point, Project, WorkIndicator},
    },
    search::view::Prompt,
    servers::view::LanguageServer,
    texts::view::{Caret, CaretView, Text, TextView, current_text, decorations},
    viewers::view::{ViewerContent, ViewerContentView},
};

/// Место нажимаемого в строке: края, верх и высота.
type ClickableItem = (InputSource, (f32, f32), (i32, usize));

/// Пункты показанного текста справа.
#[derive(Default)]
struct TextSummary {
    path: String,
    /// Ошибки и предупреждения.
    problems: (usize, usize),
    items: Vec<String>,
    /// Номер пункта с кодировкой.
    encoding: Option<usize>,
    /// Работает ли сервер языка: точка перед первым пунктом.
    has_server: bool,
    position: String,
}

pub(super) struct Bar<'a> {
    area: Area,
    text_summary: TextSummary,
    notice: Option<&'a NoticeView>,
    /// Значок работы и кадр его вращения.
    work_indicator: Option<(ActivityView, usize)>,
    /// Запрос разрешения чата: следом за значком.
    permission_text: Option<&'a str>,
    /// Место строки под указателем.
    hovered: Option<InputSource>,
    /// Строка ввода на месте сообщения.
    input_line: Option<&'a StatusInputView>,
    look: &'a UiStyle,
    fonts: &'a Fonts,
}

/// Подпись значка.
fn work_label(sign: WorkIndicator) -> &'static str {
    t(match sign {
        WorkIndicator::Chatting => return "Claude",
        WorkIndicator::Opening => UiText::WorkOpening,
        WorkIndicator::Listing => UiText::WorkListing,
        WorkIndicator::Saving => UiText::WorkSaving,
        WorkIndicator::Choosing => UiText::WorkChoosing,
        WorkIndicator::Searching => UiText::WorkSearching,
        WorkIndicator::Replacing => UiText::WorkReplacing,
        WorkIndicator::SavingSettings => UiText::WorkSavingSettings,
        WorkIndicator::Branching => UiText::WorkBranching,
        WorkIndicator::Viewing => UiText::WorkViewing,
        WorkIndicator::Switching => UiText::WorkSwitching,
        WorkIndicator::Connecting => UiText::WorkConnecting,
        WorkIndicator::Defining => UiText::WorkDefining,
        WorkIndicator::Providing => UiText::WorkProviding,
        WorkIndicator::Indexing => UiText::WorkIndexing,
        WorkIndicator::Referencing => UiText::WorkReferencing,
        WorkIndicator::ReadingVideoFrame => UiText::WorkReadingVideoFrame,
        WorkIndicator::Moving => UiText::WorkMoving,
        WorkIndicator::Copying => UiText::WorkCopying,
        WorkIndicator::CheckingEnvironment => UiText::WorkCheckingEnvironment,
        WorkIndicator::Installing => UiText::WorkInstalling,
    })
}

/// Сколько курсоров или выделенного; выделенное при строке ввода не показано.
fn selection_text(caret: &CaretView, seen: &ViewReader) -> Option<String> {
    let count = caret.carets.len();
    if count > 1 {
        return Some(Phrase::Count(CountNoun::Carets, count).to_string());
    }
    let (start, end) = caret.selection?;
    let selected = Phrase::Selected {
        chars: caret.selected,
        lines: end.line - start.line + 1,
    };

    seen.read::<Prompt>(&())
        .is_none()
        .then(|| selected.to_string())
}

fn language_label(language: Language, server: Option<&String>) -> String {
    match server {
        Some(server) => format!("{} · {server}", language.title()),
        None => language.title().to_owned(),
    }
}

impl TextSummary {
    /// Сведения о тексте перед пользователем; у файла не с текстом - только путь.
    fn shown(seen: &ViewReader) -> Option<TextSummary> {
        let file = current_text(seen)?;
        let (text, caret) = (seen.read::<Text>(file)?, seen.read::<Caret>(file)?);
        let path = seen
            .read::<Project>(&())
            .map_or(&**file, |root| relative(file, root));
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        let problems = decorations(file, seen).problems;
        let errors = problems.iter().filter(|problem| problem.3).count();
        let about = TextSummary {
            path: parts.join(" / "),
            problems: (errors, problems.len() - errors),
            ..TextSummary::default()
        };

        Some(match text.supported {
            true => about.text(text, caret, seen),
            false => about.viewed(file, seen),
        })
    }

    /// Место во вкладке не текста: страница PDF, размер и масштаб картинки.
    fn viewed(self, file: &std::path::PathBuf, seen: &ViewReader) -> TextSummary {
        let position = match seen.read::<ViewerContent>(file) {
            Some(ViewerContentView::Pdf {
                pages: Some(pages),
                current,
                ..
            }) => Phrase::PageOf {
                page: current + 1,
                pages: *pages,
            }
            .to_string(),
            Some(ViewerContentView::Picture {
                size: (width, height),
                scale,
                video,
                ..
            }) => {
                let video = video
                    .as_ref()
                    .map_or(String::new(), |info| format!(" · {info}"));
                let percent = scale.map_or(String::new(), |scale| {
                    let percent = scale * 100.0;
                    format!(" · {percent:.0}%")
                });
                format!("{width}x{height}{video}{percent}")
            }
            _ => String::new(),
        };

        TextSummary { position, ..self }
    }

    fn text(self, text: &TextView, caret: &CaretView, seen: &ViewReader) -> TextSummary {
        let server = text.language.map(Language::module);
        let server = server.and_then(|it| seen.read::<LanguageServer>(&it)?.name.as_ref());
        let language = text
            .language
            .map(|language| language_label(language, server));
        let mut items: Vec<String> = selection_text(caret, seen)
            .into_iter()
            .chain(language)
            .collect();
        let ending = match text.line_break {
            "\r\n" => "CRLF",
            "\r" => "CR",
            _ => "LF",
        };
        let indent = match caret.indent {
            "\t" => t(UiText::Tab).to_owned(),
            spaces => spaces.len().to_string(),
        };
        let encoding = Some(items.len());
        items.extend([
            text.snapshot.encoding().name(),
            format!("{ending} · {indent}"),
        ]);

        TextSummary {
            items,
            encoding,
            has_server: server.is_some(),
            position: format!("{}:{}", caret.cursor.line + 1, caret.cell + 1),
            ..self
        }
    }
}

impl<'a> Bar<'a> {
    pub(super) fn new(
        area: Area,
        notice: Option<&'a NoticeView>,
        job: Option<(ActivityView, usize)>,
        seen: &ViewReader<'a>,
    ) -> Self {
        let about = TextSummary::shown(seen).unwrap_or_default();
        let input_line = open_input_line(seen);
        // При строке ввода - только счётчики замечаний, подпись и поле.
        let (text_summary, notice, work_indicator) = match input_line {
            Some(_) => {
                let problems = about.problems;

                (
                    TextSummary {
                        problems,
                        ..TextSummary::default()
                    },
                    None,
                    None,
                )
            }
            None => (about, notice, job),
        };

        Bar {
            area,
            text_summary,
            notice,
            work_indicator,
            input_line,
            permission_text: seen
                .read::<PermissionRequest>(&())
                .and_then(Option::as_deref),
            hovered: seen.hovered_source(&STATUS),
            look: seen.look(),
            fonts: seen.fonts(),
        }
    }

    pub(super) fn paint(&self, out: &mut DrawList) {
        out.part(self.area, |out| _ = self.draw(out));
    }

    /// Нажимаемое под точкой окна.
    pub(super) fn under(&self, at: Point) -> Option<InputSource> {
        let x = at.x as f32 - self.area.left as f32;
        let y = at.y - self.area.top as f64;
        let places = self.draw(&mut DrawList::default());
        let mut places = places.into_iter().flatten();

        places.find_map(|(spot, (left, right), (top, height))| {
            let down = f64::from(top)..f64::from(top) + height as f64;

            ((left..right).contains(&x) && down.contains(&y)).then_some(spot)
        })
    }

    /// Левый верхний угол места `source` в окне.
    pub(super) fn corner(&self, source: InputSource) -> Option<Point> {
        let places = self.draw(&mut DrawList::default());
        let (_, (left, _), (top, _)) = places.into_iter().flatten().find(|it| it.0 == source)?;

        Some(Point {
            x: self.area.left as f64 + f64::from(left),
            y: self.area.top as f64 + f64::from(top),
        })
    }

    /// Строка `text` с левого края `left`; итог - её ширина.
    fn write(&self, out: &mut DrawList, face: Face, text: &str, left: f32, color: u32) -> f32 {
        let (scale, height) = (self.look.scale, self.area.height);
        let line = self.fonts.lay(face, text, scale);
        out.text(&line, (left, scale.centered(face, 0, height)), color);

        line.width()
    }

    fn icon(&self, out: &mut DrawList, icon: Icon, left: f32, color: u32) -> f32 {
        let scale = self.look.scale;
        let top = scale.icon_top(Size::S16, 0, self.area.height);
        out.icon(icon, Size::S16, (left, top), color);

        scale.icon(Size::S16)
    }

    /// Слева - путь, счётчики замечаний, сообщение и значок работы, справа - пункты и место
    /// курсора. Итог - места нажимаемого.
    fn draw(&self, out: &mut DrawList) -> [Option<ClickableItem>; 2] {
        let (theme, ui) = (&self.look.theme, self.look.scale.ui);
        let Area { width, height, .. } = self.area;
        let gap = Status::GAP * ui;
        let TextSummary { path, problems, .. } = &self.text_summary;
        out.fill((0.0, width as f32), 0, height, theme.chrome);
        let mut left = Status::LEFT * ui;
        if !path.is_empty() {
            left += self.write(out, Face::Caption, path, left, theme.dim) + gap;
        }
        let counters = [
            (problems.0, Icon::Error, theme.error),
            (problems.1, Icon::Warning, theme.warning),
        ];
        for (count, sign, color) in counters.into_iter().filter(|counter| counter.0 > 0) {
            left += self.icon(out, sign, left, color) + 4.0 * ui;
            let count = count.to_string();
            left += self.write(out, Face::Caption, &count, left, theme.muted) + gap;
        }
        let mut link = None;
        if let Some(NoticeView { text, tone }) = self.notice {
            let start = left;
            let (sign, color) = match tone {
                Tone::Plain => (None, theme.muted),
                Tone::Error => (Some((Icon::Error, theme.error)), theme.error),
                Tone::Done => (Some((Icon::Check, theme.success)), theme.muted),
            };
            if let Some((sign, color)) = sign {
                left += self.icon(out, sign, left, color) + 6.0 * ui;
            }
            left += self.write(out, Face::Caption, text, left, color);
            link = (text == NOTICE).then_some((InputSource::Notice, (start, left), (0, height)));
            left += gap;
        }
        if let Some((lit, turn)) = self.work_indicator {
            left = self.paint_work_indicator(out, lit, turn, left) + gap;
        }
        if let Some(asks) = self.permission_text {
            self.write(out, Face::Caption, asks, left, theme.muted);
        }
        let encoding = self.items(out);
        if let Some(asking) = self.input_line {
            let label = format!("{}: ", asking.label);
            self.write(out, Face::Caption, &label, left, theme.muted);
            let (look, fonts) = (self.look, self.fonts);
            let input = InputView {
                text: &asking.text,
                caret: asking.caret,
                selection: asking.selection,
            };
            let focus = FieldState {
                focus: true,
                ..FieldState::default()
            };
            let spot = status_field((look, fonts), width, &label);
            Pen { out, look, fonts }.field(spot, input, focus);
        }

        [link, encoding]
    }

    /// Кольцо хода, подпись и проценты с левого края `left`; без процентов кольцо вращается.
    /// Итог - правый край.
    fn paint_work_indicator(
        &self,
        out: &mut DrawList,
        lit: ActivityView,
        turn: usize,
        left: f32,
    ) -> f32 {
        let (ui, muted) = (self.look.scale.ui, self.look.theme.muted);
        let (from, sweep) = match lit.percent {
            Some(percent) => (0.0, percent.min(100) as f32 / 100.0),
            None => ((turn % 12) as f32 / 12.0, 0.25),
        };
        let track = self.look.on_frame(FILL_ACTIVE);
        for (from, sweep, color) in [(0.0, 1.0, track), (from, sweep, muted)] {
            out.push(Item::Ring {
                center: (left + 6.0 * ui, self.area.height as f32 / 2.0),
                radius: 5.0 * ui,
                thick: 1.5 * ui,
                from,
                sweep,
                color,
            });
        }
        let left = left + 12.0 * ui + 6.0 * ui;
        let right = left + self.write(out, Face::Caption, work_label(lit.indicator), left, muted);
        match lit.percent {
            Some(percent) => {
                let percent = format!("{percent}%");
                right + 4.0 * ui + self.write(out, Face::Small, &percent, right + 4.0 * ui, muted)
            }
            None => right,
        }
    }

    /// Пункты справа; итог - место кодировки.
    fn items(&self, out: &mut DrawList) -> Option<ClickableItem> {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let (height, about) = (self.area.height, &self.text_summary);
        let measure = |text: &str| self.fonts.width(Face::Caption, text, scale);
        let mut right = self.area.width as f32 - Status::LEFT * scale.ui;
        right -= measure(&about.position);
        self.write(out, Face::Caption, &about.position, right, theme.accent);
        let mut encoding = None;
        for (index, item) in about.items.iter().enumerate().rev() {
            let width = measure(item);
            right -= Status::GAP * scale.ui + width;
            let mut color = theme.muted;
            if about.encoding == Some(index) {
                let (pad, tall) = (Status::ITEM_PAD * scale.ui, scale.size(Status::ITEM));
                let top = (height as i32 - tall as i32) / 2;
                let edges = (right - pad, right + width + pad);
                if self.hovered == Some(InputSource::Encoding) {
                    let radius = 4.0 * scale.ui;
                    out.round(edges, (top, tall), radius, self.look.on_frame(FILL_HOVER));
                    color = theme.text;
                }
                encoding = Some((InputSource::Encoding, edges, (top, tall)));
            }
            self.write(out, Face::Caption, item, right, color);
            if index == 0 && about.has_server {
                let side = scale.size(6.0);
                let dot = right - 6.0 * scale.ui - side as f32;
                let top = (height as i32 - side as i32) / 2;
                let edges = (dot, dot + side as f32);
                out.round(edges, (top, side), side as f32, theme.success);
            }
        }

        encoding
    }
}
