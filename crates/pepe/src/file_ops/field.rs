//! Поле имени: ввод, отказ, закрытие, правка, вставка.

use super::*;

/// Поле имени.
impl FileOps {
    pub(super) fn number(&mut self) -> u64 {
        self.last_number += 1;

        self.last_number
    }

    /// Enter: негодное имя - отказ под полем, то же имя - поле закрыто.
    pub(super) fn submit_name(&mut self, cx: &mut Cx<Self>) {
        let Some(name) = self.name_field.get(&()) else {
            return;
        };
        let (number, text) = (Some(name.number), name.field.text());
        let Some(fit) = valid_name(text, name.new_is_folder.is_some()) else {
            let error = match text.is_empty() {
                true => t(UiText::NeedName).to_owned(),
                false => Phrase::BadName(&text).to_string(),
            };
            return self.show_refusal(number, error, cx);
        };
        match name.new_is_folder {
            Some(folder) => {
                let (path, dir) = (name.target.join(fit), folder || text.ends_with('/'));
                let job = disk_job("create", move |_| create(path, dir));
                cx.query(job, move |answer| FileOpsMsg::Done {
                    name: number,
                    answer,
                });
            }
            None => {
                let (old, new) = (name.target.clone(), name.target.with_file_name(fit));
                if new == old {
                    self.name_field.remove(&(), cx);
                    return;
                }
                let job = disk_job("places", move |_| match rename_path(old, new)? {
                    FileOpResult::DestinationsChecked(transfer) => Ok(transfer),
                    _ => Err(NOTICE.into()),
                });
                cx.query(job, move |answer| FileOpsMsg::TransferPlan {
                    name: number,
                    answer,
                });
            }
        }
    }

    /// Отказ: под полем имени, которое просило, если оно открыто, иначе в строке статуса.
    pub(super) fn show_refusal(
        &mut self,
        number: Option<NameFieldNumber>,
        error: String,
        cx: &mut Cx<Self>,
    ) {
        match self.find_name_field(number, cx) {
            Some(name) => name.error = Some(error),
            None => cx.send(StatusMsg::Fail(error)),
        }
    }

    /// Открытое поле имени с этим номером.
    fn find_name_field(
        &mut self,
        number: Option<NameFieldNumber>,
        cx: &mut Cx<Self>,
    ) -> Option<&mut NameFieldState> {
        let same = |name: &NameFieldState| Some(name.number) == number;
        if !self.name_field.get(&()).is_some_and(same) {
            return None;
        }

        self.name_field.get_mut(&(), cx)
    }

    /// Сделанное полем имени готово: оно закрыто.
    pub(super) fn close_name(&mut self, number: Option<NameFieldNumber>, cx: &mut Cx<Self>) {
        if self.find_name_field(number, cx).is_some() {
            self.name_field.remove(&(), cx);
        }
    }

    /// Правка снимает отказ под полем.
    pub(super) fn edit(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field) -> FieldOutcome,
    ) {
        if let Some(name) = self.name_field.get_mut(&(), cx)
            && edit(&mut name.field) == FieldOutcome::Edited
        {
            name.error = None;
        }
    }

    pub(super) fn pasted(
        &mut self,
        number: NameFieldNumber,
        pasted: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        match pasted {
            Ok(Some(clip)) => {
                if let Some(name) = self.find_name_field(Some(number), cx) {
                    name.field.paste(&clip.text);
                    name.error = None;
                }
            }
            Ok(None) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}
