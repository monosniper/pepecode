//! Рисует строку статуса и определяет, что в ней под указателем.

use pepe_core::{IndentStyle, Indentation};
use pepe_lib::{
    files::untitled::{is_untitled, untitled_title},
    infra::{panics::internal_error, util::relative},
    viewers::{kind::media_type, markdown_page::is_own_page},
};
use pepe_ui::{
    draw::{
        DrawList, Face, Fonts, Icon, Item, PixelRect, Size, UiStyle,
        code::{FILL_ACTIVE, FILL_HOVER},
        parts::{Painter, Status, Tone},
    },
    text::{CountNoun, Phrase, UiText, t},
};

use super::view::{NoticeView, STATUS_AREA};
use crate::{
    claude_chats::view::PermissionRequest,
    config::view::Language,
    exec::{
        ViewReader,
        input::HitSpot,
        view::{ActivityView, Point, Project, WorkIndicator},
    },
    panes::view::ShownFiles,
    search::view::Prompt,
    servers::view::LanguageServer,
    texts::view::{Caret, CaretView, Text, TextView, current_text, decorations},
    updates::view::{UpdateMark, UpdateNotice},
    vcs::view::OpenedRequest,
    viewers::view::{ViewerContent, ViewerContentView},
};

/// Промежуток между меткой об обновлении и сведениями о тексте при масштабе 1.
const MARK_GAP: f32 = 14.0;
/// Точка у языка с сервером: сторона и отступ от названия.
const SERVER_DOT: f32 = 6.0;
const SERVER_DOT_GAP: f32 = 6.0;
/// Ход скачивания: полоса (ширина и высота) и промежуток между частями.
const DOWNLOAD_BAR: (f32, f32) = (48.0, 3.0);
const DOWNLOAD_GAP: f32 = 6.0;

/// Нажимаемый участок строки: что это, левый и правый край, верх и высота.
type ClickableItem = (HitSpot, (f32, f32), (i32, usize));

/// Сведения о показанном тексте.
#[derive(Default)]
struct TextSummary {
    path: String,
    /// Ошибки и предупреждения.
    problems: (usize, usize),
    items: Vec<String>,
    /// Номер кодировки среди `items`.
    encoding: Option<usize>,
    /// Работает ли сервер языка: тогда перед первым из `items` стоит точка.
    has_server: bool,
    position: String,
}

pub(super) struct Bar<'a> {
    area: PixelRect,
    text_summary: TextSummary,
    notice: Option<&'a NoticeView>,
    /// Идущая работа и кадр вращения её значка.
    work_indicator: Option<(ActivityView, usize)>,
    /// Запрос разрешения от чата; стоит после значка работы.
    permission_text: Option<&'a str>,
    /// Метка об обновлении; стоит справа перед сведениями о тексте.
    update_mark: Option<&'a UpdateMark>,
    /// Что под указателем.
    hovered: Option<HitSpot>,
    /// Открытый запрос на слияние и меняет ли он показанный файл.
    request: Option<String>,
    style: &'a UiStyle,
    fonts: &'a Fonts,
}

fn work_label(indicator: WorkIndicator) -> &'static str {
    t(match indicator {
        WorkIndicator::Chatting => return "Claude",
        WorkIndicator::Opening => UiText::WorkOpening,
        WorkIndicator::Listing => UiText::WorkListing,
        WorkIndicator::Saving => UiText::WorkSaving,
        WorkIndicator::Formatting => UiText::WorkFormatting,
        WorkIndicator::ChoosingFolder => UiText::WorkChoosing,
        WorkIndicator::ChoosingFile => UiText::WorkChoosingFile,
        WorkIndicator::Searching | WorkIndicator::ReadingChats => UiText::WorkSearching,
        WorkIndicator::Replacing => UiText::WorkReplacing,
        WorkIndicator::SavingSettings => UiText::WorkSavingSettings,
        WorkIndicator::LoadingBranches => UiText::WorkBranching,
        WorkIndicator::PreparingReview => UiText::WorkViewing,
        WorkIndicator::SwitchingBranch => UiText::WorkSwitching,
        WorkIndicator::Pushing => UiText::WorkPushing,
        WorkIndicator::Fetching => UiText::WorkFetching,
        WorkIndicator::Merging => UiText::WorkMerging,
        WorkIndicator::Committing => UiText::WorkCommitting,
        WorkIndicator::PullingLfs => UiText::WorkPullingLfs,
        WorkIndicator::Connecting => UiText::WorkConnecting,
        WorkIndicator::QueryingServer => UiText::WorkDefining,
        WorkIndicator::InstallingServer => UiText::WorkProviding,
        WorkIndicator::ScanningProject => UiText::WorkIndexing,
        WorkIndicator::IndexingUsages => UiText::WorkReferencing,
        WorkIndicator::ReadingVideoFrame => UiText::WorkReadingVideoFrame,
        WorkIndicator::Moving => UiText::WorkMoving,
        WorkIndicator::Copying => UiText::WorkCopying,
        WorkIndicator::CheckingEnvironment => UiText::WorkCheckingEnvironment,
        WorkIndicator::Installing => UiText::WorkInstalling,
    })
}

/// Сколько стоит курсоров или сколько выделено; выделенное не показывается, пока открыта строка
/// поиска.
fn selection_text(caret: &CaretView, views: &ViewReader) -> Option<String> {
    let count = caret.carets.len();
    if count > 1 {
        return Some(Phrase::Count(CountNoun::Carets, count).to_string());
    }
    let (start, end) = caret.selection?;
    let selected = Phrase::Selected {
        chars: caret.selected,
        lines: end.line - start.line + 1,
    };

    views
        .read::<Prompt>(&())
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
    /// Сведения о показанном файле; если открыт не текст, только путь и сведения о просмотре.
    fn for_shown_file(views: &ViewReader) -> Option<TextSummary> {
        let file = current_text(views)?;
        let (text, caret) = (views.read::<Text>(file)?, views.read::<Caret>(file)?);
        let path = views
            .read::<Project>(&())
            .map_or(&**file, |root| relative(file, root));
        let path_parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        let summary = TextSummary {
            // Где лежит страница, пользователю неважно: её пишет сам редактор.
            path: match untitled_title(file) {
                _ if is_own_page(file) => String::new(),
                Some(title) => title,
                None => path_parts.join(" / "),
            },
            problems: decorations(file, views).problem_counts,
            ..TextSummary::default()
        };

        Some(match text.is_supported {
            true => summary.with_text(text, caret, views),
            false => summary.with_viewer(file, views),
        })
    }

    /// Добавляет сведения о просмотре: страницу PDF или размер и масштаб картинки.
    fn with_viewer(self, file: &std::path::PathBuf, views: &ViewReader) -> TextSummary {
        let position = match views.read::<ViewerContent>(file) {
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
            Some(ViewerContentView::Lfs { .. }) => {
                let content = format!("{} · LFS", media_type(file));

                return TextSummary {
                    items: vec![content],
                    ..self
                };
            }
            _ => String::new(),
        };

        TextSummary { position, ..self }
    }

    fn with_text(self, text: &TextView, caret: &CaretView, views: &ViewReader) -> TextSummary {
        let server = text.language.map(Language::module);
        let server = server.and_then(|it| views.read::<LanguageServer>(&it)?.name.as_ref());
        let language = text
            .language
            .map(|language| language_label(language, server))
            .or_else(|| is_untitled(text.snapshot.path()).then(|| t(UiText::PlainText).to_owned()));
        let mut items: Vec<String> = selection_text(caret, views)
            .into_iter()
            .chain(language)
            .collect();
        let line_break = match text.line_break {
            "\r\n" => "CRLF",
            "\r" => "CR",
            _ => "LF",
        };
        let Indentation {
            style,
            size,
            tab_width,
        } = text.indentation;
        let indent = match style {
            IndentStyle::Tabs => format!("{} {tab_width}", t(UiText::Tab)),
            IndentStyle::Spaces => size.to_string(),
        };
        let encoding = Some(items.len());
        items.extend([
            text.snapshot.encoding().name(),
            format!("{line_break} · {indent}"),
        ]);

        TextSummary {
            items,
            encoding,
            has_server: server.is_some(),
            position: format!("{}:{}", caret.position.line + 1, caret.cell + 1),
            ..self
        }
    }
}

/// Номер открытого запроса; если показанный файл он не меняет, это сказано рядом.
fn request_text(views: &ViewReader) -> Option<String> {
    let request = views.read::<OpenedRequest>(&())?;
    let active_path = views
        .read::<ShownFiles>(&())
        .and_then(|shown_files| shown_files.active());
    let name = active_path.and_then(|path| path.strip_prefix(&request.worktree).ok());
    let is_untouched = name.is_some_and(|name| {
        let name = name.to_string_lossy();

        !request.files.iter().any(|file| file.file.path == name)
    });

    Some(match is_untouched {
        true => Phrase::UntouchedInRequest(request.number).to_string(),
        false => Phrase::RequestInStatus(request.number).to_string(),
    })
}

impl<'a> Bar<'a> {
    pub(super) fn new(
        rect: PixelRect,
        notice: Option<&'a NoticeView>,
        indicator: Option<(ActivityView, usize)>,
        views: &ViewReader<'a>,
    ) -> Self {
        let text_summary = TextSummary::for_shown_file(views).unwrap_or_default();
        Bar {
            area: rect,
            text_summary,
            notice,
            work_indicator: indicator,
            request: request_text(views),
            permission_text: views
                .read::<PermissionRequest>(&())
                .and_then(Option::as_deref),
            update_mark: views
                .read::<UpdateNotice>(&())
                .and_then(|notice| notice.mark.as_ref()),
            hovered: views.hovered_spot(&STATUS_AREA),
            style: views.style(),
            fonts: views.fonts(),
        }
    }

    pub(super) fn paint(&self, out: &mut DrawList) {
        out.part(self.area, |out| _ = self.paint_all(out));
    }

    /// Нажимаемый участок под точкой окна `at`.
    pub(super) fn hit_spot(&self, at: Point) -> Option<HitSpot> {
        let x = at.x as f32 - self.area.left as f32;
        let y = at.y - self.area.top as f64;
        let items = self.paint_all(&mut DrawList::default());
        let mut items = items.into_iter().flatten();

        items.find_map(|(spot, (left, right), (top, height))| {
            let rows = f64::from(top)..f64::from(top) + height as f64;

            ((left..right).contains(&x) && rows.contains(&y)).then_some(spot)
        })
    }

    /// Левый верхний угол участка `spot` в координатах окна.
    pub(super) fn corner(&self, spot: HitSpot) -> Option<Point> {
        let items = self.paint_all(&mut DrawList::default());
        let (_, (left, _), (top, _)) = items.into_iter().flatten().find(|it| it.0 == spot)?;

        Some(Point {
            x: self.area.left as f64 + f64::from(left),
            y: self.area.top as f64 + f64::from(top),
        })
    }

    /// Рисует `text` между `left` и `right`, укорачивая с многоточием, и возвращает его ширину.
    fn write_within(
        &self,
        out: &mut DrawList,
        (face, text): (Face, &str),
        (left, right): (f32, f32),
        color: u32,
    ) -> f32 {
        let (scale, height) = (self.style.scale, self.area.height);
        let line = self.fonts.fit(face, text, (right - left).max(0.0), scale);
        out.text(&line, (left, scale.centered(face, 0, height)), color);

        line.width()
    }

    /// Рисует `text` от левого края `left` и возвращает его ширину.
    fn write(&self, out: &mut DrawList, face: Face, text: &str, left: f32, color: u32) -> f32 {
        let (scale, height) = (self.style.scale, self.area.height);
        let line = self.fonts.lay(face, text, scale);
        out.text(&line, (left, scale.centered(face, 0, height)), color);

        line.width()
    }

    fn icon(&self, out: &mut DrawList, icon: Icon, left: f32, color: u32) -> f32 {
        let scale = self.style.scale;
        let top = scale.icon_top(Size::S16, 0, self.area.height);
        out.icon(icon, Size::S16, (left, top), color);

        scale.icon(Size::S16)
    }

    /// Рисует строку: слева путь, счётчики замечаний, сообщение и значок работы, справа сведения о
    /// тексте и место курсора. Возвращает нажимаемые участки.
    fn paint_all(&self, out: &mut DrawList) -> [Option<ClickableItem>; 4] {
        let (theme, ui) = (&self.style.theme, self.style.scale.ui);
        let PixelRect { width, height, .. } = self.area;
        let gap = Status::GAP * ui;
        let TextSummary { path, problems, .. } = &self.text_summary;
        out.fill((0.0, width as f32), 0, height, theme.chrome);
        let mut right_part = DrawList::default();
        let (encoding_item, items_left) = self.paint_items(&mut right_part);
        let mark_item = self.paint_update_mark(&mut right_part, items_left);
        // Левая часть кончается перед правой: длинное сообщение укорачивается.
        let limit = mark_item.map_or(items_left, |(_, (mark_left, _), _)| mark_left) - gap;
        let mut left = Status::LEFT * ui;
        if !path.is_empty() {
            left += self.write(out, Face::Caption, path, left, theme.dim) + gap;
        }
        let counters = [
            (problems.0, Icon::Error, theme.error),
            (problems.1, Icon::Warning, theme.warning),
        ];
        for (count, icon, color) in counters.into_iter().filter(|counter| counter.0 > 0) {
            left += self.icon(out, icon, left, color) + 4.0 * ui;
            let count = count.to_string();
            left += self.write(out, Face::Caption, &count, left, theme.muted) + gap;
        }
        let mut notice_item = None;
        if let Some(NoticeView { text, tone }) = self.notice {
            let notice_left = left;
            let (icon, color) = match tone {
                Tone::Plain => (None, theme.muted),
                Tone::Error => (Some((Icon::Error, theme.error)), theme.error),
                Tone::Done => (Some((Icon::Check, theme.success)), theme.muted),
            };
            if let Some((icon, icon_color)) = icon {
                left += self.icon(out, icon, left, icon_color) + 6.0 * ui;
            }
            left += self.write_within(out, (Face::Caption, text), (left, limit), color);
            notice_item = (text == internal_error()).then_some((
                HitSpot::Notice,
                (notice_left, left),
                (0, height),
            ));
            left += gap;
        }
        let mut work_item = None;
        if let Some((activity, spinner_frame)) = self.work_indicator {
            let work_left = left;
            left = self.paint_work_indicator(out, activity, spinner_frame, left);
            work_item = (activity.can_stop).then_some((
                HitSpot::WorkIndicator,
                (work_left, left),
                (0, height),
            ));
            left += gap;
        }
        if let Some(permission_text) = self.permission_text {
            left = self.write_within(
                out,
                (Face::Caption, permission_text),
                (left, limit),
                theme.muted,
            ) + gap;
        }
        if let Some(request) = &self.request {
            let icon_top = self.style.scale.icon_top(Size::S16, 0, height);
            out.icon(Icon::Merge, Size::S16, (left, icon_top), theme.muted);
            let text_left = left + self.style.scale.icon(Size::S16) + gap / 2.0;
            self.write_within(out, (Face::Small, request), (text_left, limit), theme.muted);
        }
        for item in right_part.items() {
            out.push(item.clone());
        }

        [notice_item, work_item, encoding_item, mark_item]
    }

    /// Рисует кольцо хода работы, подпись и проценты от левого края `left` и возвращает правый
    /// край. Если процентов нет, кольцо вращается.
    fn paint_work_indicator(
        &self,
        out: &mut DrawList,
        activity: ActivityView,
        spinner_frame: usize,
        left: f32,
    ) -> f32 {
        let (ui, muted) = (self.style.scale.ui, self.style.theme.muted);
        if activity.indicator == WorkIndicator::PullingLfs {
            return self.paint_download(out, activity, left);
        }
        let (from, sweep) = match activity.percent {
            Some(percent) => (0.0, percent.min(100) as f32 / 100.0),
            None => ((spinner_frame % 12) as f32 / 12.0, 0.25),
        };
        let track_color = self.style.on_chrome(FILL_ACTIVE);
        for (from, sweep, color) in [(0.0, 1.0, track_color), (from, sweep, muted)] {
            out.push(Item::Ring {
                center: (left + 6.0 * ui, self.area.height as f32 / 2.0),
                radius: 5.0 * ui,
                thick: 1.5 * ui,
                from,
                sweep,
                color,
            });
        }
        let muted = match activity.can_stop && self.hovered == Some(HitSpot::WorkIndicator) {
            true => self.style.theme.text,
            false => muted,
        };
        let label_left = left + 12.0 * ui + 6.0 * ui;
        let right = label_left
            + self.write(
                out,
                Face::Caption,
                work_label(activity.indicator),
                label_left,
                muted,
            );
        match activity.percent {
            Some(percent) => {
                let percent = format!("{percent}%");
                right + 4.0 * ui + self.write(out, Face::Small, &percent, right + 4.0 * ui, muted)
            }
            None => right,
        }
    }

    /// Рисует ход скачивания: значок, подпись, полосу и проценты.
    fn paint_download(&self, out: &mut DrawList, activity: ActivityView, left: f32) -> f32 {
        let (scale, height) = (self.style.scale, self.area.height);
        let (theme, gap) = (&self.style.theme, DOWNLOAD_GAP * scale.ui);
        let color = match self.hovered == Some(HitSpot::WorkIndicator) {
            true => theme.text,
            false => theme.muted,
        };
        let mut left = left + self.icon(out, Icon::Download, left, color) + gap;
        let label = work_label(activity.indicator);
        left += self.write(out, Face::Caption, label, left, color) + gap;
        let percent = activity.percent.unwrap_or(0).min(100);
        let (width, bar_height) = (DOWNLOAD_BAR.0 * scale.ui, scale.size(DOWNLOAD_BAR.1));
        let rows = ((height as i32 - bar_height as i32) / 2, bar_height);
        let radius = bar_height as f32 / 2.0;
        let track = self.style.on_chrome(FILL_ACTIVE);
        out.round((left, left + width), rows, radius, track);
        if percent > 0 {
            let done_right = left + width * percent as f32 / 100.0;
            out.round((left, done_right), rows, radius, theme.dim);
        }
        left += width + gap;

        left + self.write(out, Face::Small, &format!("{percent}%"), left, color)
    }

    /// Рисует метку об обновлении левее `right`; возвращает её участок.
    fn paint_update_mark(&self, out: &mut DrawList, right: f32) -> Option<ClickableItem> {
        let mark = self.update_mark?;
        let label = match mark {
            UpdateMark::Version(number) => number,
            UpdateMark::Restart => t(UiText::Restart),
        };
        let (style, fonts, height) = (self.style, self.fonts, self.area.height);
        let painter = &mut Painter { out, style, fonts };
        let right = right - MARK_GAP * style.scale.ui;
        let left = right - painter.update_mark_width(label);
        let is_hovered = self.hovered == Some(HitSpot::UpdateMark);
        painter.update_mark(label, (left, height), is_hovered);

        Some((HitSpot::UpdateMark, (left, right), (0, height)))
    }

    /// Рисует справа сведения о тексте и место курсора; возвращает участок кодировки и левый край
    /// сведений.
    fn paint_items(&self, out: &mut DrawList) -> (Option<ClickableItem>, f32) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (height, summary) = (self.area.height, &self.text_summary);
        let text_width = |text: &str| self.fonts.width(Face::Caption, text, scale);
        let mut right = self.area.width as f32 - Status::LEFT * scale.ui;
        // Без места курсора сведения стоят у самого края.
        right -= match summary.position.is_empty() && !summary.items.is_empty() {
            true => -Status::GAP * scale.ui,
            false => text_width(&summary.position),
        };
        self.write(out, Face::Caption, &summary.position, right, theme.accent);
        let mut encoding_item = None;
        for (index, item) in summary.items.iter().enumerate().rev() {
            let width = text_width(item);
            right -= Status::GAP * scale.ui + width;
            let mut color = theme.muted;
            if summary.encoding == Some(index) {
                let (padding, item_height) =
                    (Status::ITEM_PAD * scale.ui, scale.size(Status::ITEM));
                let top = (height as i32 - item_height as i32) / 2;
                let edges = (right - padding, right + width + padding);
                if self.hovered == Some(HitSpot::Encoding) {
                    let radius = 4.0 * scale.ui;
                    out.round(
                        edges,
                        (top, item_height),
                        radius,
                        self.style.on_chrome(FILL_HOVER),
                    );
                    color = theme.text;
                }
                encoding_item = Some((HitSpot::Encoding, edges, (top, item_height)));
            }
            self.write(out, Face::Caption, item, right, color);
            if index == 0 && summary.has_server {
                let dot_size = scale.size(SERVER_DOT);
                let dot_left = right - SERVER_DOT_GAP * scale.ui - dot_size as f32;
                let top = (height as i32 - dot_size as i32) / 2;
                let edges = (dot_left, dot_left + dot_size as f32);
                out.round(edges, (top, dot_size), dot_size as f32, theme.success);
            }
        }

        let dot_width = match summary.has_server {
            true => scale.size(SERVER_DOT) as f32 + SERVER_DOT_GAP * scale.ui,
            false => 0.0,
        };

        (encoding_item, right - dot_width)
    }
}
