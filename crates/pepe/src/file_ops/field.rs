//! Действия поля имени: ввод, отказ под полем, вставка, закрытие.

use super::*;
use pepe_core::visible_path;

impl FileOps {
    pub(super) fn next_number(&mut self) -> u64 {
        self.last_number += 1;

        self.last_number
    }

    /// Enter: негодное имя - ошибка под полем, прежнее имя закрывает поле, другое исполняется на
    /// диске.
    pub(super) fn submit_name(&mut self, cx: &mut Cx<Self>) {
        let Some(name_field) = self.name_field.get(&()) else {
            return;
        };
        let (number, text) = (Some(name_field.number), name_field.field.text());
        let Some(file_name) = valid_name(text, name_field.creates_folder) else {
            let error = match text.is_empty() {
                true => UiText::NeedName.into(),
                false => Phrase::BadName(shown(text)).into(),
            };

            return self.show_refusal(number, error, cx);
        };
        match name_field.creates_folder {
            true => {
                let path = name_field.target.join(file_name);
                let job = disk_job("create", move |_| create_folder(path));
                cx.query(job, move |answer| FileOpsMsg::Done {
                    name: number,
                    answer,
                });
            }
            false => {
                // Знаки, которых в имени не видно, поле показывает записями: попав в имя, они
                // испортили бы его.
                let old_name = name_field.target.file_name().unwrap_or_default();
                let old_name = visible_path(old_name).into_owned();
                if old_name.text == text {
                    self.name_field.remove(&(), cx);
                    return;
                }
                let mut escapes = old_name.parts().filter(|(_, is_escape)| *is_escape);
                if escapes.any(|(escape, _)| text.contains(escape)) {
                    return self.show_refusal(number, UiText::NameHasEscapes.into(), cx);
                }
                let (old, new) = (
                    name_field.target.clone(),
                    name_field.target.with_file_name(file_name),
                );
                if new == old {
                    self.name_field.remove(&(), cx);
                    return;
                }
                let job = disk_job("places", move |_| rename_path(old, new));
                cx.query(job, move |answer| FileOpsMsg::TransferPlan {
                    name: number,
                    answer,
                });
            }
        }
    }

    /// Показывает ошибку под полем имени, которое просило о работе, а если оно уже закрыто - в
    /// строке статуса.
    pub(super) fn show_refusal(
        &mut self,
        number: Option<NameFieldNumber>,
        error: Failure,
        cx: &mut Cx<Self>,
    ) {
        match self.find_name_field(number, cx) {
            Some(name_field) => name_field.error = Some(error.into()),
            None => cx.tell_failure(UiText::WorkMoving, error),
        }
    }

    fn find_name_field(
        &mut self,
        number: Option<NameFieldNumber>,
        cx: &mut Cx<Self>,
    ) -> Option<&mut NameFieldState> {
        let is_same = |name_field: &NameFieldState| Some(name_field.number) == number;
        if !self.name_field.get(&()).is_some_and(is_same) {
            return None;
        }

        self.name_field.get_mut(&(), cx)
    }

    /// Закрывает поле имени, которое просило о работе: она сделана.
    pub(super) fn close_name(&mut self, number: Option<NameFieldNumber>, cx: &mut Cx<Self>) {
        if self.find_name_field(number, cx).is_some() {
            self.name_field.remove(&(), cx);
        }
    }

    /// Правит поле и убирает ошибку под ним.
    pub(super) fn edit_field(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field) -> FieldOutcome,
    ) {
        if let Some(name_field) = self.name_field.get_mut(&(), cx)
            && edit(&mut name_field.field) == FieldOutcome::Edited
        {
            name_field.error = None;
        }
    }

    pub(super) fn text_pasted(
        &mut self,
        number: NameFieldNumber,
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        match clipboard {
            Ok(Some(clip)) => {
                if let Some(name_field) = self.find_name_field(Some(number), cx) {
                    name_field.field.paste(&clip.text);
                    name_field.error = None;
                }
            }
            Ok(None) => {}
            Err(error) => cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard)),
        }
    }
}
