//! Какая часть текста видна на экране, и что от этого зависит: мигание курсора, раскладка и
//! остановка анимаций.

use pepe_core::WrappedLines;
use pepe_ui::text::UiText;

use super::view::edit_refusal;
use super::*;
use crate::{
    exec::work::{Answer, Query, WorkQueue},
    status::view::{BarNotice, NoticeView},
};

impl Texts {
    /// Виден ли в `now` курсор текста `open_text` и когда это сменится. В окне без фокуса он не
    /// мигает, а под окошком, которое закрывает текст, гаснет и больше не зажигается. Мигание
    /// начинается заново, когда сменился курсор, видимые строки или показанный текст.
    pub(super) fn blink(
        &self,
        open_text: &OpenText,
        now: Instant,
        views: &ViewReader,
    ) -> (bool, Option<Instant>) {
        let is_focused = (views.read::<Window>(&())).is_some_and(|window| window.focused);
        let start = self.blink_start.max(open_text.scroll_end_time());
        let Some(start) = start.filter(|_| is_focused) else {
            return (true, None);
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= BLINK_INTERVAL && is_covered(views) {
            return (false, None);
        }

        (is_caret_visible(elapsed), Some(start + turn(elapsed)))
    }

    /// Строки текста `path`, видимые целиком.
    pub(super) fn visible_lines(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<Range<usize>> {
        let editor = self.open_texts.get(path)?.editor();
        let height = Self::text_rect(path, cx)?.height as usize;
        let line_height = cx.style().line().max(1);
        let last_row = editor.rows().saturating_sub(1);
        let first_visible = (editor.top().max(0.0) as usize).min(last_row);
        let last_visible = (first_visible + (height / line_height).max(1) - 1).min(last_row);

        Some(editor.line_at(first_visible)..editor.line_at(last_visible) + 1)
    }

    /// Место текста на экране, если оно не пустое; его могут дать панель и предпросмотр. Место
    /// бывает и раньше, чем текст открыт.
    pub(super) fn text_rect(path: &Path, cx: &Cx<Self>) -> Option<Rect> {
        let (_, place) = cx.views().place(&text_area(path.to_owned()))?;

        Some(place.rect).filter(|rect| !rect.is_empty())
    }

    /// Сколько текста `path` помещается на экране; `None` - места у него нет.
    pub(super) fn visible_size(&self, path: &PathBuf, cx: &Cx<Self>) -> Option<VisibleSize> {
        Some(
            self.open_texts
                .get(path)?
                .visible_size(Self::text_rect(path, cx)?, &cx.views()),
        )
    }

    /// Подгоняет раскладку текста под его место; текст без места прячет. `is_place_changed` -
    /// сменилось само место, а не вид текста.
    pub(super) fn update_layout(
        &mut self,
        path: &PathBuf,
        is_place_changed: bool,
        cx: &mut Cx<Self>,
    ) {
        let visible_size = self.visible_size(path, cx);
        let window_size = cx
            .read::<Window>(&())
            .map(|window| (window.width, window.height, window.scale));
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            match visible_size.zip(window_size) {
                Some(layout) => open_text.update_layout(layout, is_place_changed, cx.now),
                None => open_text.hide(cx.now),
            }
        }
        self.wrap_rest(path, cx);
    }

    /// Просит перенести остальные строки текста `path`, если сейчас по ширине места перенесены
    /// только видимые. Новая просьба отменяет прежнюю.
    pub(super) fn wrap_rest(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let open_text = self.open_texts.get(path);
        let Some(work) = open_text.and_then(|open_text| open_text.editor().pending_wrap()) else {
            return;
        };
        let query = Query::cancellable(WorkQueue::Search, move |_, cancel_token| {
            work.run(|| cancel_token.is_needed())
        });
        let path = path.clone();
        cx.query(
            query.in_slot(RequestSlot::for_file("wrap", &path)),
            move |answer| TextsMsg::Wrapped {
                path: path.clone(),
                answer,
            },
        );
    }

    /// Ставит посчитанный перенос строк. Если текст с тех пор правили, просит посчитать заново.
    pub(super) fn wrapped(
        &mut self,
        path: &PathBuf,
        answer: Answer<Option<WrappedLines>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(Some(wrapped_lines)) | Answer::Cached(Some(wrapped_lines))) = answer
        else {
            return;
        };
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            open_text.finish_wrap(wrapped_lines, cx.now);
        }
        self.wrap_rest(path, cx);
    }

    /// Нельзя ли править текст.
    pub(super) fn is_read_only(path: &Path, cx: &Cx<Self>) -> bool {
        edit_refusal(path, &cx.views()).is_some()
    }

    /// Если текст править нельзя, говорит почему и возвращает `true`. О файле запроса на слияние
    /// сказано один раз, пока сообщение видно; у остальных причина называется словами `reason`.
    pub(super) fn refuse_edit(path: &Path, reason: UiText, cx: &mut Cx<Self>) -> bool {
        let Some(refusal) = edit_refusal(path, &cx.views()) else {
            return false;
        };
        let is_told = |notice: &NoticeView| notice.text == UiText::RequestReadOnly.into();
        match refusal {
            UiText::RequestReadOnly => {
                if !(cx.read::<BarNotice>(&()).and_then(Option::as_ref)).is_some_and(is_told) {
                    cx.refuse(refusal);
                }
            }
            _ => cx.refuse(reason),
        }

        true
    }

    /// Указатель встал на полосу прокрутки или сошёл с неё.
    pub(super) fn hover_bar(&mut self, path: &PathBuf, is_hovered: bool, cx: &mut Cx<Self>) {
        if let Some(open_text) = self.open_texts.get_mut(path, cx) {
            open_text.hover_bar(is_hovered, cx.now);
        }
    }

    /// Прерывает плавную прокрутку всех текстов, кроме `excluded_path`.
    pub(super) fn stop_animations(&mut self, excluded_path: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let scrolling_texts = self.open_texts.iter().filter(|(path, open_text)| {
            Some(*path) != excluded_path && open_text.is_scrolling(now)
        });
        for path in scrolling_texts
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>()
        {
            if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
                open_text.stop_animations(now);
            }
        }
    }
}
