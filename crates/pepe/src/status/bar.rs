//! Рисует строку статуса и определяет, что в ней под указателем.

use pepe_core::{IndentStyle, Indentation};
use pepe_lib::{
    files::untitled::untitled_title,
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

use super::{
    languages::LANGUAGES_AREA,
    view::{NoticeView, STATUS_AREA, work_label},
};
use crate::{
    config::view::Language,
    exec::{
        ViewReader,
        input::HitSpot,
        view::{ActivityView, Area, Point, Project, Rect, WorkIndicator},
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
    /// Номер языка среди `items`; `None` - выбирать его не для чего.
    language: Option<usize>,
    /// Номер кодировки среди `items`.
    encoding: Option<usize>,
    /// Работает ли сервер языка: тогда перед его названием стоит точка.
    has_server: bool,
    position: String,
}

pub(super) struct Bar<'a> {
    area: PixelRect,
    text_summary: TextSummary,
    notice: Option<&'a NoticeView>,
    /// Идущая работа и кадр вращения её значка.
    work_indicator: Option<(ActivityView, usize)>,
    /// Метка об обновлении; стоит справа перед сведениями о тексте.
    update_mark: Option<&'a UpdateMark>,
    /// Что под указателем.
    hovered: Option<HitSpot>,
    /// Раскрыт ли список языков: тогда название языка подсвечено, как под указателем.
    is_language_open: bool,
    /// Открытый запрос на слияние и меняет ли он показанный файл.
    request: Option<String>,
    style: &'a UiStyle,
    fonts: &'a Fonts,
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
        let server = text.language().map(Language::module);
        let server = server.and_then(|it| views.read::<LanguageServer>(&it)?.name.as_ref());
        let language = text
            .language()
            .map(|language| language_label(language, server))
            // Язык страницы самого редактора не выбирают.
            .or_else(|| {
                let is_own_page = is_own_page(text.snapshot.path());

                (!is_own_page).then(|| t(UiText::PlainText).to_owned())
            });
        let mut items: Vec<String> = selection_text(caret, views).into_iter().collect();
        let language_index = language.as_ref().map(|_| items.len());
        items.extend(language);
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
            language: language_index,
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
            update_mark: views
                .read::<UpdateNotice>(&())
                .and_then(|notice| notice.mark.as_ref()),
            hovered: views.hovered_spot(&STATUS_AREA),
            is_language_open: views.read::<Area>(&LANGUAGES_AREA).is_some(),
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

    /// Рисует путь между `left` и `right`, укорачивая его начало, и возвращает ширину.
    fn write_path(
        &self,
        out: &mut DrawList,
        path: &str,
        (left, right): (f32, f32),
        color: u32,
    ) -> f32 {
        let (scale, face) = (self.style.scale, Face::Caption);
        let line = (self.fonts).fit_start(face, path, (right - left).max(0.0), scale);
        let top = scale.centered(face, 0, self.area.height);
        out.text(&line, (left, top), color);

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

    /// Рисует строку: слева путь, счётчики замечаний, открытый запрос, сообщение и ход работы, справа
    /// сведения о тексте и место курсора. Ход стоит последним, чтобы ни он, ни его крестик не двигали
    /// соседей. В тесной строке укорачиваются путь, запрос и сообщение, а если мало и этого,
    /// пропадают сведения о тексте, начиная с левых: место есть всегда у счётчиков, хода работы и
    /// курсора. Возвращает нажимаемые участки; крестик раньше хода, в участке которого лежит.
    fn paint_all(&self, out: &mut DrawList) -> [Option<ClickableItem>; 6] {
        let (theme, ui) = (&self.style.theme, self.style.scale.ui);
        let PixelRect { width, height, .. } = self.area;
        let gap = Status::GAP * ui;
        let path = &self.text_summary.path;
        out.fill((0.0, width as f32), 0, height, theme.chrome);
        let mut left = Status::LEFT * ui;
        let measured = &mut DrawList::default();
        let counters_width = self.paint_counters(measured, 0.0);
        let work_width = self
            .work_indicator
            .map_or(0.0, |(activity, spinner_frame)| {
                let edges = (0.0, f32::INFINITY);

                self.paint_work_indicator(measured, activity, spinner_frame, edges) + gap
            });
        let mut right_part = DrawList::default();
        let ([language_item, encoding_item], items_left) =
            self.paint_items(&mut right_part, left + counters_width + work_width);
        let mark_item = self.paint_update_mark(&mut right_part, items_left);
        // Левая часть кончается перед правой, а сообщение - перед ходом работы.
        let limit = mark_item.map_or(items_left, |(_, (mark_left, _), _)| mark_left) - gap;
        let work_left = limit - work_width;
        if !path.is_empty() {
            let edges = (left, work_left - counters_width - gap);
            left += self.write_path(out, path, edges, theme.dim) + gap;
        }
        left = self.paint_counters(out, left);
        if let Some(request) = &self.request {
            let icon_top = self.style.scale.icon_top(Size::S16, 0, height);
            out.icon(Icon::Merge, Size::S16, (left, icon_top), theme.muted);
            left += self.style.scale.icon(Size::S16) + gap / 2.0;
            left += self.write_within(out, (Face::Small, request), (left, work_left), theme.muted)
                + gap;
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
            left += self.write_within(out, (Face::Caption, text), (left, work_left), color);
            notice_item = (text == internal_error()).then_some((
                HitSpot::Notice,
                (notice_left, left),
                (0, height),
            ));
            left += gap;
        }
        let (mut work_item, mut stop_item) = (None, None);
        if let Some((activity, spinner_frame)) = self.work_indicator {
            let right = self.paint_work_indicator(out, activity, spinner_frame, (left, limit));
            if activity.can_stop {
                let stop = self.stop_item(right);
                // Между ходом и крестиком просвета нет: по дороге к нему крестик не пропадает.
                work_item = Some((HitSpot::WorkIndicator, (left, stop.1.1), (0, height)));
                stop_item = Some(stop);
            }
        }
        for item in right_part.items() {
            out.push(item.clone());
        }
        // Место под крестик не занято: в тесной строке он ложится поверх сведений о тексте.
        if let Some(stop) = stop_item {
            self.paint_stop(out, stop);
        }

        [
            notice_item,
            stop_item,
            work_item,
            language_item,
            encoding_item,
            mark_item,
        ]
    }

    /// Рисует счётчики замечаний от левого края `left`; возвращает левый край того, что за ними.
    fn paint_counters(&self, out: &mut DrawList, mut left: f32) -> f32 {
        let (theme, ui) = (&self.style.theme, self.style.scale.ui);
        let problems = self.text_summary.problems;
        let counters = [
            (problems.0, Icon::Error, theme.error),
            (problems.1, Icon::Warning, theme.warning),
        ];
        for (count, icon, color) in counters.into_iter().filter(|counter| counter.0 > 0) {
            left += self.icon(out, icon, left, color) + 4.0 * ui;
            let count = count.to_string();
            left += self.write(out, Face::Caption, &count, left, theme.muted) + Status::GAP * ui;
        }

        left
    }

    /// Место крестика у работы, ход которой кончается в `work_right`.
    fn stop_item(&self, work_right: f32) -> ClickableItem {
        let scale = self.style.scale;
        let side = scale.size(Status::STOP);
        let left = work_right + Status::STOP_GAP * scale.ui;
        let top = (self.area.height as i32 - side as i32) / 2;

        (HitSpot::StopWork, (left, left + side as f32), (top, side))
    }

    /// Рисует крестик, если указатель на нём или на ходе работы.
    fn paint_stop(&self, out: &mut DrawList, (_, edges, rows): ClickableItem) {
        let is_hovered = self.hovered == Some(HitSpot::StopWork);
        if !is_hovered && self.hovered != Some(HitSpot::WorkIndicator) {
            return;
        }
        let (theme, scale) = (&self.style.theme, self.style.scale);
        out.round(
            edges,
            rows,
            Status::ITEM_RADIUS * scale.ui,
            match is_hovered {
                true => self.style.on_chrome(FILL_HOVER),
                false => theme.chrome,
            },
        );
        let color = match is_hovered {
            true => theme.text,
            false => theme.muted,
        };
        let left = edges.0 + (rows.1 as f32 - scale.icon(Size::S16)) / 2.0;
        self.icon(out, Icon::X, left, color);
    }

    /// Прямоугольник участка `spot` в координатах окна.
    pub(super) fn item_rect(&self, spot: HitSpot) -> Option<Rect> {
        let items = self.paint_all(&mut DrawList::default());
        let mut items = items.into_iter().flatten();
        let (_, (left, right), (top, height)) = items.find(|it| it.0 == spot)?;

        Some(Rect::new(
            self.area.left as f64 + f64::from(left),
            self.area.top as f64 + f64::from(top),
            f64::from(right - left),
            height as f64,
        ))
    }

    /// Рисует кольцо хода работы, подпись и проценты между `left` и `limit` и возвращает правый
    /// край. Если процентов нет, кольцо вращается.
    fn paint_work_indicator(
        &self,
        out: &mut DrawList,
        activity: ActivityView,
        spinner_frame: usize,
        (left, limit): (f32, f32),
    ) -> f32 {
        let (ui, muted) = (self.style.scale.ui, self.style.theme.muted);
        if activity.indicator == WorkIndicator::PullingLfs {
            return self.paint_download(out, activity, (left, limit));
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
        let label_left = left + 12.0 * ui + 6.0 * ui;
        let percent = activity.percent.map(|percent| format!("{percent}%"));
        let percent_width = percent.as_ref().map_or(0.0, |percent| {
            4.0 * ui + (self.fonts).width(Face::Small, percent, self.style.scale)
        });
        let label = (Face::Caption, work_label(activity.indicator));
        let label_edges = (label_left, limit - percent_width);
        let right = label_left + self.write_within(out, label, label_edges, muted);
        if let Some(percent) = &percent {
            self.write(out, Face::Small, percent, right + 4.0 * ui, muted);
        }

        right + percent_width
    }

    /// Рисует ход скачивания: значок, подпись, полосу и проценты.
    fn paint_download(
        &self,
        out: &mut DrawList,
        activity: ActivityView,
        (left, limit): (f32, f32),
    ) -> f32 {
        let (scale, height) = (self.style.scale, self.area.height);
        let (theme, gap) = (&self.style.theme, DOWNLOAD_GAP * scale.ui);
        let color = theme.muted;
        let mut left = left + self.icon(out, Icon::Download, left, color) + gap;
        let percent = activity.percent.unwrap_or(0).min(100);
        let percent_label = format!("{percent}%");
        let (width, bar_height) = (DOWNLOAD_BAR.0 * scale.ui, scale.size(DOWNLOAD_BAR.1));
        let percent_width = self.fonts.width(Face::Small, &percent_label, scale);
        let label = (Face::Caption, work_label(activity.indicator));
        let label_edges = (left, limit - width - percent_width - 2.0 * gap);
        left += self.write_within(out, label, label_edges, color) + gap;
        let rows = ((height as i32 - bar_height as i32) / 2, bar_height);
        let radius = bar_height as f32 / 2.0;
        let track = self.style.on_chrome(FILL_ACTIVE);
        out.round((left, left + width), rows, radius, track);
        if percent > 0 {
            let done_right = left + width * percent as f32 / 100.0;
            out.round((left, done_right), rows, radius, theme.dim);
        }
        left += width + gap;

        left + self.write(out, Face::Small, &percent_label, left, color)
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

    /// Рисует справа сведения о тексте, которые помещаются правее `min_left`, и место курсора;
    /// возвращает участки языка и кодировки и левый край сведений.
    fn paint_items(&self, out: &mut DrawList, min_left: f32) -> ([Option<ClickableItem>; 2], f32) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let (height, summary) = (self.area.height, &self.text_summary);
        let text_width = |text: &str| self.fonts.width(Face::Caption, text, scale);
        let mut right = self.area.width as f32 - Status::LEFT * scale.ui;
        // Без места курсора сведения стоят у самого края.
        right -= match summary.position.is_empty() && !summary.items.is_empty() {
            true => -Status::GAP * scale.ui,
            false => text_width(&summary.position),
        };
        let mut items_left = right;
        self.write(out, Face::Caption, &summary.position, right, theme.accent);
        let (mut language_item, mut encoding_item) = (None, None);
        let dot_size = scale.size(SERVER_DOT);
        let dot_room = |index: usize| match summary.has_server && summary.language == Some(index) {
            true => dot_size as f32 + SERVER_DOT_GAP * scale.ui,
            false => 0.0,
        };
        for (index, item) in summary.items.iter().enumerate().rev() {
            let width = text_width(item);
            let left = right - Status::GAP * scale.ui - width;
            let dot_room = dot_room(index);
            let item_left = left - dot_room;
            // В узком окне остаются сведения, которые поместились.
            if item_left < min_left {
                break;
            }
            (right, items_left) = (left, item_left);
            let mut color = theme.muted;
            let clickable = match Some(index) {
                index if index == summary.language => Some((HitSpot::Language, &mut language_item)),
                index if index == summary.encoding => Some((HitSpot::Encoding, &mut encoding_item)),
                _ => None,
            };
            if let Some((spot, item)) = clickable {
                let (padding, item_height) =
                    (Status::ITEM_PAD * scale.ui, scale.size(Status::ITEM));
                let top = (height as i32 - item_height as i32) / 2;
                let edges = (right - dot_room - padding, right + width + padding);
                let is_open = spot == HitSpot::Language && self.is_language_open;
                if self.hovered == Some(spot) || is_open {
                    let radius = Status::ITEM_RADIUS * scale.ui;
                    out.round(
                        edges,
                        (top, item_height),
                        radius,
                        self.style.on_chrome(FILL_HOVER),
                    );
                    color = theme.text;
                }
                *item = Some((spot, edges, (top, item_height)));
            }
            self.write(out, Face::Caption, item, right, color);
            if dot_room > 0.0 {
                let dot_left = right - dot_room;
                let top = (height as i32 - dot_size as i32) / 2;
                let edges = (dot_left, dot_left + dot_size as f32);
                out.round(edges, (top, dot_size), dot_size as f32, theme.success);
                right -= dot_room;
            }
        }

        ([language_item, encoding_item], items_left)
    }
}
