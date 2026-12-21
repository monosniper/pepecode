//! Поле имени: ввод, отказ, закрытие, правка, вставка.

use super::*;

/// Поле имени.
impl FileOps {
    pub(super) fn number(&mut self) -> u64 {
        self.last += 1;

        self.last
    }

    /// Enter: негодное имя - отказ под полем, то же имя - поле закрыто.
    pub(super) fn typed(&mut self, cx: &mut Cx<Self>) {
        let Some(name) = self.name.get(&()) else {
            return;
        };
        let (number, text) = (Some(name.number), name.field.text());
        let Some(fit) = fitting(text, name.new.is_some()) else {
            let error = match text.is_empty() {
                true => t(Label::NeedName).to_owned(),
                false => Phrase::BadName(&text).to_string(),
            };
            return self.refused(number, error, cx);
        };
        match name.new {
            Some(folder) => {
                let (path, dir) = (name.target.join(fit), folder || text.ends_with('/'));
                let job = work("create", move |_| create(path, dir));
                cx.query(job, move |answer| FileOpsMsg::Done {
                    name: number,
                    answer,
                });
            }
            None => {
                let (old, new) = (name.target.clone(), name.target.with_file_name(fit));
                if new == old {
                    self.name.remove(&(), cx);
                    return;
                }
                let job = work("places", move |_| match renamed(old, new)? {
                    FileOpResult::DestinationsChecked(transfer) => Ok(transfer),
                    _ => Err(NOTICE.into()),
                });
                cx.query(job, move |answer| FileOpsMsg::Checked {
                    name: number,
                    answer,
                });
            }
        }
    }

    /// Отказ: под полем имени, которое просило, если оно открыто, иначе в строке статуса.
    pub(super) fn refused(&mut self, number: Option<Number>, error: String, cx: &mut Cx<Self>) {
        match self.named(number, cx) {
            Some(name) => name.error = Some(error),
            None => cx.send(StatusMsg::Fail(error)),
        }
    }

    /// Открытое поле имени с этим номером.
    fn named(&mut self, number: Option<Number>, cx: &mut Cx<Self>) -> Option<&mut Name> {
        let same = |name: &Name| Some(name.number) == number;
        if !self.name.get(&()).is_some_and(same) {
            return None;
        }

        self.name.get_mut(&(), cx)
    }

    /// Сделанное полем имени готово: оно закрыто.
    pub(super) fn close_name(&mut self, number: Option<Number>, cx: &mut Cx<Self>) {
        if self.named(number, cx).is_some() {
            self.name.remove(&(), cx);
        }
    }

    /// Правка снимает отказ под полем.
    pub(super) fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field) -> FieldOutcome,
    ) {
        if let Some(name) = self.name.get_mut(&(), cx)
            && edit(&mut name.field) == FieldOutcome::Edited
        {
            name.error = None;
        }
    }

    pub(super) fn pasted(&mut self, number: Number, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) => {
                if let Some(name) = self.named(Some(number), cx) {
                    name.field.paste(&clip.text);
                    name.error = None;
                }
            }
            Ok(None) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}
