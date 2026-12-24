//! Действия поля имени: ввод, отказ под полем, вставка, закрытие.

use super::*;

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
        let Some(file_name) = valid_name(text, name_field.new_is_folder.is_some()) else {
            let error = match text.is_empty() {
                true => t(UiText::NeedName).to_owned(),
                false => Phrase::BadName(&text).to_string(),
            };
            return self.show_refusal(number, error, cx);
        };
        match name_field.new_is_folder {
            Some(is_folder) => {
                let (path, is_dir) = (
                    name_field.target.join(file_name),
                    is_folder || text.ends_with('/'),
                );
                let job = disk_job("create", move |_| create(path, is_dir));
                cx.query(job, move |answer| FileOpsMsg::Done {
                    name: number,
                    answer,
                });
            }
            None => {
                // Знаки, которых нет в UTF-8, поле показывает заменами: записанные в имя, они
                // испортили бы его.
                let old_name = name_field.target.file_name().unwrap_or_default();
                if old_name.to_str().is_none() && text.contains(char::REPLACEMENT_CHARACTER) {
                    if old_name.to_string_lossy() == text {
                        self.name_field.remove(&(), cx);
                        return;
                    }
                    let error = t(UiText::NameNotUtf8).to_owned();

                    return self.show_refusal(number, error, cx);
                }
                let (old, new) = (
                    name_field.target.clone(),
                    name_field.target.with_file_name(file_name),
                );
                if new == old {
                    self.name_field.remove(&(), cx);
                    return;
                }
                let job = disk_job("places", move |_| match rename_path(old, new)? {
                    FileOpResult::DestinationsChecked(transfer) => Ok(transfer),
                    _ => Err(internal_error().into()),
                });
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
        error: String,
        cx: &mut Cx<Self>,
    ) {
        match self.find_name_field(number, cx) {
            Some(name_field) => name_field.error = Some(error),
            None => cx.send(StatusMsg::Fail(error)),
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
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}
