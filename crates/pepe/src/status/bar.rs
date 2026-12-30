//! Собирает то, что показывает строка статуса: сведения о показанном файле, запрос, сообщение и
//! работу. Раскладывает и рисует её `StatusBarLayout`.

use pepe_core::{IndentStyle, Indentation};
use pepe_lib::{
    files::untitled::untitled_title,
    infra::{panics::internal_error, util::relative},
    viewers::{kind::media_type, markdown_page::is_own_page},
};
use pepe_ui::{
    draw::{
        DrawList, PixelRect,
        parts::{
            Painter, StatusBarLayout, StatusBarView, StatusItem, StatusNotice, StatusSpot,
            StatusWork,
        },
    },
    text::{CountNoun, Phrase, UiText, t},
};

use super::{
    languages::LANGUAGES_AREA,
    view::{NoticeView, STATUS_AREA},
};
use crate::{
    config::view::Language,
    exec::{
        ViewReader,
        input::HitSpot,
        view::{Area, Point, Project, Rect, WorkView},
    },
    panes::view::ShownFiles,
    search::view::Prompt,
    servers::view::LanguageServer,
    texts::view::{Caret, CaretView, Text, TextView, current_text, decorations},
    updates::view::{UpdateMark, UpdateNotice},
    vcs::view::OpenedRequest,
    viewers::view::{ViewerContent, ViewerContentView},
    widget::with_measuring_pen,
};

/// Сведения о показанном тексте.
#[derive(Default)]
struct TextSummary {
    path: String,
    /// Ошибки и предупреждения.
    problems: (usize, usize),
    items: Vec<StatusItem>,
    position: String,
}

/// Строка статуса на своём месте в окне.
pub(super) struct Bar<'a> {
    area: PixelRect,
    view: StatusBarView<'a>,
    layout: StatusBarLayout,
    views: ViewReader<'a>,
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

/// Пункт, который только показывают.
fn plain_item(text: String) -> StatusItem {
    StatusItem {
        text,
        spot: None,
        has_dot: false,
        is_open: false,
    }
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
                    items: vec![plain_item(content)],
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
        let selection = selection_text(caret, views).map(plain_item);
        let mut items: Vec<StatusItem> = selection.into_iter().collect();
        items.extend(language.map(|language| StatusItem {
            text: language,
            spot: Some(StatusSpot::Language),
            has_dot: server.is_some(),
            is_open: views.read::<Area>(&LANGUAGES_AREA).is_some(),
        }));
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
        items.push(StatusItem {
            spot: Some(StatusSpot::Encoding),
            ..plain_item(text.snapshot.encoding().name())
        });
        items.push(plain_item(format!("{line_break} · {indent}")));

        TextSummary {
            items,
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

fn spot_of(hit: HitSpot) -> Option<StatusSpot> {
    Some(match hit {
        HitSpot::Notice => StatusSpot::Notice,
        HitSpot::WorkIndicator => StatusSpot::Work,
        HitSpot::StopWork => StatusSpot::StopWork,
        HitSpot::Language => StatusSpot::Language,
        HitSpot::Encoding => StatusSpot::Encoding,
        HitSpot::UpdateMark => StatusSpot::UpdateMark,
        _ => return None,
    })
}

fn hit_of(spot: StatusSpot) -> HitSpot {
    match spot {
        StatusSpot::Notice => HitSpot::Notice,
        StatusSpot::Work => HitSpot::WorkIndicator,
        StatusSpot::StopWork => HitSpot::StopWork,
        StatusSpot::Language => HitSpot::Language,
        StatusSpot::Encoding => HitSpot::Encoding,
        StatusSpot::UpdateMark => HitSpot::UpdateMark,
    }
}

impl Bar<'_> {
    /// Собирает строку на месте `rect` и передаёт её в `callback`. `work` - идущая работа и кадр
    /// вращения её значка.
    pub(super) fn with<R>(
        rect: PixelRect,
        notice: Option<&NoticeView>,
        work: Option<(WorkView, usize)>,
        views: &ViewReader,
        callback: impl FnOnce(&Bar) -> R,
    ) -> R {
        let summary = TextSummary::for_shown_file(views).unwrap_or_default();
        let request = request_text(views);
        let update_mark = (views.read::<UpdateNotice>(&()))
            .and_then(|notice| notice.mark.as_ref())
            .map(|mark| match mark {
                UpdateMark::Version(number) => number,
                UpdateMark::Restart => t(UiText::Restart),
            });
        let view = StatusBarView {
            path: &summary.path,
            problems: summary.problems,
            request: request.as_deref(),
            notice: notice.map(|notice| StatusNotice {
                text: &notice.text,
                tone: notice.tone,
                is_clickable: notice.text == internal_error(),
            }),
            work: work.map(|(work, spinner_frame)| StatusWork {
                label: t(work.label),
                look: work.look,
                percent: work.percent,
                spinner_frame,
                can_stop: work.can_stop,
            }),
            update_mark,
            items: summary.items,
            position: &summary.position,
        };
        let layout = with_measuring_pen(views.style(), views.fonts(), |painter| {
            StatusBarLayout::new(painter, &view, (rect.width, rect.height))
        });

        callback(&Bar {
            area: rect,
            view,
            layout,
            views: *views,
        })
    }

    pub(super) fn paint(&self, out: &mut DrawList) {
        let (style, fonts) = (self.views.style(), self.views.fonts());
        let hovered = self.views.hovered_spot(&STATUS_AREA).and_then(spot_of);
        Painter { out, style, fonts }.part(self.area, |painter| {
            self.layout.paint(painter, &self.view, hovered);
        });
    }

    /// Нажимаемая часть под точкой окна `at`.
    pub(super) fn hit_spot(&self, at: Point) -> Option<HitSpot> {
        let (left, top) = (self.area.left as f64, self.area.top as f64);

        self.layout.under((at.x - left, at.y - top)).map(hit_of)
    }

    /// Место части `spot` в окне.
    pub(super) fn item_rect(&self, spot: HitSpot) -> Option<Rect> {
        let rect = self.layout.rect(spot_of(spot)?)?;

        Some(Rect::new(
            self.area.left as f64 + f64::from(rect.left),
            self.area.top as f64 + f64::from(rect.top),
            f64::from(rect.width),
            rect.height as f64,
        ))
    }
}
