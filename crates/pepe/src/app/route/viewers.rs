//! Маршрутизация к просмотрщикам: картинки, видео.

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use crate::{
    app::App,
    frame::derive,
    paint,
    paint::{BarButton, Icon, Notice, Target, Zoom, ZoomButton},
    text::{CountNoun, Phrase, Text, t},
    viewers::{
        BarTexts, ViewKind, format_of,
        picture::Picture,
        picture_viewer::{PER_LINE, STEP, Spot, clamp, zoomed},
        preview::Preview,
    },
};

impl App {
    /// Кадр-превью и строка сведений о видео `path`. Приходит после вкладки: у закрытой
    /// за это время вкладки кадр отбрасывается.
    pub(crate) fn video(&mut self, path: PathBuf, frame: Result<Picture, String>, info: String) {
        if self.parts.panes.index_of(&path).is_none() {
            return;
        }
        let failed = frame.is_err();
        let failure = self.parts.viewers.video(path.clone(), frame, info);
        self.report(failure);
        if failed {
            let again = crate::chrome::need::Again::Reread(path.clone());
            let video = crate::chrome::need::Purpose::Video;
            if !self.lacking("ffprobe", video, again.clone()) {
                self.lacking("ffmpeg", video, again);
            }
        }
    }

    /// Размер файла `path` на диске по отметке, прочитанной при открытии.
    pub(crate) fn bytes_of(&self, path: &Path) -> Option<String> {
        let bytes = self.parts.disk.bytes(path)?;

        Some(crate::infra::util::size(bytes))
    }

    /// Надпись посреди вкладки `path` без текста: ход и отказы вида, у нетекстового файла -
    /// его формат и размер.
    pub(crate) fn notice_of(&self, path: &Path) -> Option<Notice> {
        if let Some(notice) = self.parts.viewers.note(path) {
            return Some(notice);
        }
        if ViewKind::of(path) != ViewKind::Text {
            return None;
        }
        let facts = [format_of(path), self.bytes_of(path).unwrap_or_default()];
        let facts: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
        let name = path.file_name().unwrap_or_default().to_string_lossy();

        Some(Notice {
            sign: paint::file_icon(&name),
            error: false,
            title: t(Text::BinaryFile).into(),
            detail: facts.join(" · "),
        })
    }

    /// Пилюля сведений о картинке или кадре видео `path`: размер, формат, кадры, объём.
    pub(crate) fn info_pill(&self, path: &Path) -> Option<String> {
        let view = self.parts.viewers.picture(path)?;
        let picture = &view.picture;
        let mut facts = vec![format!("{} × {}", picture.width, picture.height)];
        match &view.video {
            Some(info) => facts.push(info.clone()),
            None => facts.push(format_of(path)),
        }
        let frames = picture.frames.len();
        if frames > 1 {
            facts.push(Phrase::Count(CountNoun::Frames, frames).to_string());
        }
        facts.extend(self.bytes_of(path));
        facts.retain(|fact| !fact.is_empty());

        Some(facts.join(" · "))
    }

    /// Подписи полосы над просмотром файла `path`: имя, папка, у PDF - число страниц,
    /// объём и текущая страница, у видео - кнопка внешнего плеера.
    pub(crate) fn bar_texts(&self, path: &Path) -> BarTexts {
        let name = crate::infra::util::name(path);
        let folder = crate::infra::util::folder(path, self.parts.files.tree().root());
        let mut facts = vec![folder];
        let mut aside = String::new();
        if let Some(view) = self.parts.viewers.pdf(path) {
            let count = view.document.pages.len();
            facts.push(Phrase::Count(CountNoun::Pages, count).to_string());
            facts.extend(self.bytes_of(path));
            aside = Phrase::PageOf {
                page: view.current + 1,
                pages: count,
            }
            .to_string();
        }
        let actions = match self.parts.viewers.playable(path) {
            true => vec![(BarButton::Player, Icon::External, t(Text::OpenInPlayer))],
            false => Vec::new(),
        };

        BarTexts {
            name,
            details: facts,
            aside,
            actions,
        }
    }

    /// Нажатие на кнопку полосы над просмотром: у видео - внешний плеер. `true` - нажатие
    /// досталось кнопке.
    pub(crate) fn bar_click(&mut self) -> bool {
        self.parts.mouse.hovered_target() == paint::Target::Bar(BarButton::Player)
            && self.play_shown()
    }

    /// Открывает видео показанной вкладки внешним плеером: кнопка на кадре и кнопка полосы.
    /// Под меню и вопросом о файле не срабатывает. `true` - плеер запускается.
    pub(crate) fn play_shown(&mut self) -> bool {
        if self.parts.popup.menu().is_some() || self.question().is_some() {
            return false;
        }
        let Some(path) = self
            .parts
            .panes
            .shown()
            .filter(|path| self.parts.viewers.playable(path))
        else {
            return false;
        };
        if let Err(error) = crate::platform::open(path.as_os_str()) {
            self.fail(error);
        }

        true
    }
}

impl App {
    /// Картинка показанной вкладки и её размер.
    pub(crate) fn shown_picture(&self) -> Option<(&Path, (usize, usize))> {
        let path = self.parts.panes.shown()?;
        let picture = &self.parts.viewers.picture(path)?.picture;

        Some((path, (picture.width, picture.height)))
    }

    /// Масштабируемая картинка: во вкладке - на всю область редактора, SVG - в предпросмотре.
    pub(crate) fn zoom_spot(&self) -> Option<Spot> {
        let path = self.parts.panes.shown()?;
        let layout = derive::layout(&self.parts, self.surface.as_ref()?.window());
        if let Some(view) = self.parts.viewers.picture(path) {
            let room = (layout.pane.width, layout.pane.height);
            return Some(Spot {
                size: (view.picture.width, view.picture.height),
                zoom: view.zoom_in(room),
                room,
                origin: (0.0, 0.0),
            });
        }
        let known = self.parts.parse.text_facts(path)?;
        let Some(Preview::Svg(svg)) = &known.preview else {
            return None;
        };
        let (picture, preview) = (svg.picture.as_ref()?, layout.preview);
        if preview.width == 0 {
            return None;
        }
        let room = (preview.width, preview.height);

        Some(Spot {
            size: (picture.width, picture.height),
            zoom: crate::viewers::zoom_in(picture, known.zoom, room),
            room,
            origin: (
                preview.left as f64 - layout.pane.left as f64,
                preview.top as f64 - layout.pane.top as f64,
            ),
        })
    }

    /// Заданный масштаб масштабируемой картинки показанной вкладки; `None` - вписана целиком.
    fn zoom_set(&self) -> Option<Zoom> {
        let path = self.parts.panes.shown()?;
        match self.parts.viewers.picture(path) {
            Some(view) => view.zoom,
            None => self.parts.parse.text_facts(path)?.zoom,
        }
    }

    /// Заданный масштаб масштабируемой картинки показанной вкладки: у картинки во вкладке -
    /// в её виде, у картинки предпросмотра - в известном о тексте.
    pub(crate) fn set_zoom(&mut self, zoom: Option<Zoom>) {
        let Some(path) = self.parts.panes.shown().map(Path::to_owned) else {
            return;
        };
        match self.parts.viewers.picture(&path).is_some() {
            true => self.parts.viewers.set_picture_zoom(&path, zoom),
            false => self.parts.parse.set_zoom(&path, zoom),
        }
    }

    /// Масштаб масштабируемой картинки: заданный или вписанный целиком.
    pub(crate) fn picture_zoom(&self) -> Option<Zoom> {
        Some(self.zoom_spot()?.zoom)
    }

    /// Меняет масштаб в `factor` раз так, что точка `anchor` области остаётся на месте.
    pub(crate) fn zoom_by(&mut self, factor: f32, anchor: (f64, f64)) {
        let Some(spot) = self.zoom_spot() else {
            return;
        };
        self.set_zoom(Some(zoomed(
            spot.zoom, factor, anchor, spot.room, spot.size,
        )));
        self.redraw();
    }

    /// Середина области: кнопки и клавиши масштабируют вокруг неё.
    pub(crate) fn middle(&self) -> (f64, f64) {
        self.zoom_spot().map_or((0.0, 0.0), |spot| {
            (spot.room.0 as f64 / 2.0, spot.room.1 as f64 / 2.0)
        })
    }

    /// Кнопка процентов и `0`: вписанная картинка - в 100%, иначе - вписать.
    pub(crate) fn zoom_toggle(&mut self) {
        let Some(spot) = self.zoom_spot() else {
            return;
        };
        let center = (spot.size.0 as f64 / 2.0, spot.size.1 as f64 / 2.0);
        let fit = self.zoom_set().is_none();
        self.set_zoom(fit.then_some(Zoom { scale: 1.0, center }));
        self.redraw();
    }

    /// Кнопка "Вписать": картинка вписана целиком.
    pub(crate) fn zoom_fit(&mut self) {
        self.set_zoom(None);
        self.redraw();
    }

    /// Клавиша над картинкой во вкладке: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или
    /// 100%. `true` - клавиша масштаба.
    pub(crate) fn zoom_key(&mut self, act: Act) -> bool {
        if self.shown_picture().is_none() {
            return false;
        }
        let middle = self.middle();
        match act {
            Act::ViewZoomIn => self.zoom_by(STEP, middle),
            Act::ViewZoomOut => self.zoom_by(1.0 / STEP, middle),
            Act::ViewZoomToggle => self.zoom_toggle(),
            _ => return false,
        }

        true
    }

    /// Колесо или тачпад над картинкой: зум вокруг указателя. `false` - картинки нет.
    pub(crate) fn zoom_wheel(&mut self, lines: f64) -> bool {
        let Some(spot) = self.zoom_spot() else {
            return false;
        };
        let anchor = (
            self.parts.mouse.at().x - spot.origin.0,
            self.parts.mouse.at().y - spot.origin.1,
        );
        self.zoom_by(PER_LINE.powf(-lines as f32), anchor);

        true
    }

    /// Нажатие над картинкой: кнопка масштаба срабатывает, мимо кнопок - начинается сдвиг.
    /// `true` - нажатие досталось картинке.
    pub(crate) fn picture_press(&mut self) -> bool {
        let middle = self.middle();
        match self.parts.mouse.hovered_target() {
            Target::Play => return self.play_shown(),
            Target::Zoom(ZoomButton::Out) => self.zoom_by(1.0 / STEP, middle),
            Target::Zoom(ZoomButton::Toggle) => self.zoom_toggle(),
            Target::Zoom(ZoomButton::In) => self.zoom_by(STEP, middle),
            Target::Zoom(ZoomButton::Fit) => self.zoom_fit(),
            Target::Picture => {
                self.parts.mouse.start_panning();
                self.update_cursor_icon();
            }
            _ => return false,
        }

        true
    }

    /// Указатель двинулся при зажатой кнопке над картинкой: картинка едет за ним.
    pub(crate) fn picture_pull(&mut self) {
        let Some(Spot { size, zoom, .. }) = self.zoom_spot() else {
            return;
        };
        let Some(last) = self.parts.mouse.pan() else {
            return;
        };
        let now = (self.parts.mouse.at().x, self.parts.mouse.at().y);
        let shift = f64::from(zoom.scale);
        let center = (
            zoom.center.0 - (now.0 - last.0) / shift,
            zoom.center.1 - (now.1 - last.1) / shift,
        );
        self.set_zoom(Some(Zoom {
            center: clamp(center, size),
            ..zoom
        }));
        self.redraw();
    }
}
