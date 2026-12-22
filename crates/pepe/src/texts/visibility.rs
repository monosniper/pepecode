//! Видимое текста: мигание курсора, видимые строки, место и размер, раскладка, остановка анимаций.

use super::*;

impl Texts {
    /// Виден ли в `now` мигающий курсор текста `open` и когда фаза сменится; в окне без фокуса не
    /// мигает - `None`. Мигание начинает всё, что сменило курсор, видимое или показанный текст.
    pub(super) fn blink(
        &self,
        open: &OpenText,
        now: Instant,
        views: &ViewReader,
    ) -> Option<(bool, Instant)> {
        let focused = views.read::<Window>(&())?.focused;
        let start = self
            .blink_start
            .max(open.scroll_end_time())
            .filter(|_| focused)?;
        let elapsed = now.saturating_duration_since(start);

        Some((is_caret_visible(focused, elapsed), start + turn(elapsed)))
    }

    /// Строки текста `path`, видимые целиком с его верха.
    pub(super) fn visible_lines(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Range<usize>> {
        let editor = self.open.get(path)?.editor();
        let height = Self::text_rect(path, cx)?.height as usize;
        let line = cx.style().line().max(1);
        let end = editor.rows().saturating_sub(1);
        let first = (editor.top().max(0.0) as usize).min(end);
        let last = (first + (height / line).max(1) - 1).min(end);

        Some(editor.line_at(first)..editor.line_at(last) + 1)
    }

    /// Видимое место текста, кто бы его ни дал; есть и до того, как текст открыт.
    pub(super) fn text_rect(path: &Path, cx: &Cx<Self>) -> Option<Rect> {
        let (_, place) = cx.views().place(&text_area(path.to_owned()))?;

        Some(place.rect).filter(|rect| !rect.is_empty())
    }

    /// Сколько текста `path` видно; места нет - `None`.
    pub(super) fn visible_size(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<VisibleSize> {
        Some(
            self.open
                .get(path)?
                .visible_size(Self::text_rect(path, cx)?, &cx.views()),
        )
    }

    /// Текст по своему месту; места нет - стоит.
    pub(super) fn update_layout(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let room = self.visible_size(path, cx);
        if let Some(open) = self.open.get_mut(path, cx) {
            match room {
                Some(room) => open.update_layout(room, cx.now),
                None => open.hide(cx.now),
            }
        }
    }

    /// Текст не правится: он под вопросом о диске, вместо него во вкладке вид или это
    /// текст чата.
    pub(super) fn is_read_only(path: &Path, cx: &Cx<Self>) -> bool {
        (cx.read::<FileQuestion>(&(ComponentId::Disk, path.to_owned()))).is_some()
            || !ContentKind::of(path).edits_text()
            || is_transcript(path)
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    pub(super) fn hover_bar(&mut self, path: &PathBuf, hovered: bool, cx: &mut Cx<Self>) {
        if let Some(open) = self.open.get_mut(path, cx) {
            open.hover_bar(hovered, cx.now);
        }
    }

    /// Плавная прокрутка прервана; у `but` - нет.
    pub(super) fn stop_animations(&mut self, but: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let others = self
            .open
            .iter()
            .filter(|(path, open)| Some(*path) != but && open.is_scrolling(now));
        for path in others.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.stop_animations(now);
            }
        }
    }
}
