//! Чем сценарий управляет в поддельной системе и что узнаёт о её работе.

use std::{fs, path::PathBuf, time::Duration};

use pepe_lib::{
    format::{FormatJob, ProjectCode},
    infra::failure::Failure,
    session::rescue_files::{WindowCopies, decode_utf8, read_all},
};

use super::*;
use crate::{
    config::view::Language,
    exec::work::{Answer, SubscriptionSender},
    highlighting::msg::{GrammarCheck, HighlightingMsg},
    system::{FileChange, InstallResult, Installable, RescuedFile, WatchEvent, store},
};

impl Harness {
    /// Сколько раз с прошлого вызова обошли проект и сколько раз искали по нему.
    pub fn walks(&self) -> (usize, usize) {
        let mut state = self.system.state();

        (
            std::mem::take(&mut state.project_scan_count),
            std::mem::take(&mut state.project_search_count),
        )
    }

    /// Сколько поисков по проекту с прошлого вызова началось уже отменёнными.
    pub fn stale_searches(&self) -> usize {
        std::mem::take(&mut self.system.state().stale_search_count)
    }

    /// Отныне обход проекта сообщает, что показал не всё.
    pub fn truncate_scans(&self) {
        self.system.state().scan_is_truncated = true;
    }

    /// Чем отныне кончается обход проекта; `None` - удачно.
    pub fn fail_scans(&self, error: Option<&str>) {
        self.system.state().scan_error = error.map(str::to_owned);
    }

    /// Во время замены в файле `name` его текст снаружи изменят на `text`.
    pub fn change_during_replace(&self, name: &str, text: &str) {
        self.system.state().changed_during_replace = Some((self.path(name), text.into()));
    }

    /// Чем кончится следующее форматирование программой.
    pub fn formatter_replies(&self, reply: FormatterReply) {
        self.system.state().formatter_reply = reply;
    }

    /// Форматирование исполняет код проекта `code`.
    pub fn set_project_code(&self, code: ProjectCode) {
        self.system.state().project_code = Some(code);
    }

    /// Задания, которые получила программа форматирования.
    pub fn format_jobs(&self) -> Vec<FormatJob> {
        self.system.state().format_jobs.clone()
    }

    /// Сколько заданий проверок выполнено.
    pub fn check_job_count(&self) -> usize {
        self.system.state().check_job_count
    }

    /// Меняет файл на диске, но слежка об этом ещё не сообщает.
    pub fn rewrite(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Слежка сообщает, что файлы `names` появились или исчезли.
    pub fn watched(&mut self, names: &[&str]) {
        let changes: Vec<(&str, bool)> = names.iter().map(|name| (*name, true)).collect();
        self.watched_as(&changes);
    }

    /// Слежка сообщает об изменениях; у каждого имени указано, появился или пропал файл (`true`)
    /// или только переписан. Сообщение получает лишь тот, кто следит за каталогом файла.
    pub fn watched_as(&mut self, names: &[(&str, bool)]) {
        for (dir, feed) in self.watchers() {
            let changes = names.iter().map(|&(name, presence)| FileChange {
                path: self.path(name),
                existence_changed: presence,
            });
            let dir_changes: Vec<FileChange> = changes
                .filter(|change| change.path.parent() == Some(&dir))
                .collect();
            if !dir_changes.is_empty() {
                feed.send(WatchEvent::Paths(dir_changes));
            }
        }
    }

    /// Слежка сообщает каждому, кто следит, что потеряла часть событий.
    pub fn watch_lost(&mut self) {
        for (_, feed) in self.watchers() {
            feed.send(WatchEvent::EventsLost);
        }
    }

    /// Кто и за каким каталогом следит.
    pub(super) fn watchers(&self) -> Vec<(PathBuf, SubscriptionSender<WatchEvent>)> {
        self.system.state().watches.values().cloned().collect()
    }

    /// Файл исчезнет перед следующим чтением, уже после взятия отметки.
    pub fn delete_on_next_read(&mut self) {
        self.system.state().delete_before_read = true;
    }

    /// Запись файлов отказывает (`is_refused`) или снова удаётся.
    pub fn no_writes(&self, is_refused: bool) {
        self.system.state().write_failure = is_refused.then_some(WriteFailure::NoRights);
    }

    /// Запись файлов отказывает так, как `failure`; `None` - снова удаётся.
    pub fn fail_writes(&self, failure: Option<WriteFailure>) {
        self.system.state().write_failure = failure;
    }

    /// Каталоги, за которыми сейчас следят.
    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        self.watchers().into_iter().map(|(dir, _)| dir).collect()
    }

    /// За сколькими каталогами сейчас следят.
    pub fn watched_dir_count(&self) -> usize {
        self.system.state().watches.len()
    }

    /// Следить за следующим каталогом ядро откажется по причине `error`.
    pub fn refuse_watch(&self, error: &str) {
        self.system.state().watch_refusal = Some(error.into());
    }

    /// Корзина отказывает (`is_refused`) или снова работает.
    pub fn no_bin(&self, is_refused: bool) {
        self.system.state().trash_fails = is_refused;
    }

    /// Отныне корзина не говорит, как вернуть убранное.
    pub fn hide_trash_ids(&self) {
        self.system.state().trash_hides_ids = true;
    }

    /// Возврат из корзины паникует (`must_panic`) или снова удаётся.
    pub fn make_bin_panic(&self, must_panic: bool) {
        self.system.state().restore_panics = must_panic;
    }

    /// Проверки подключений к GitHub и GitLab отныне паникуют.
    pub fn make_connections_panic(&self) {
        self.system.state().connections_panic = true;
    }

    /// Каталоги, прочитанные с прошлого вызова.
    pub fn listed(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().listed_dirs)
    }

    /// Чтение файлов отказывает (`is_refused`) или снова удаётся; отметки файлов видны всегда.
    pub fn no_reads(&self, is_refused: bool) {
        self.system.state().reads_fail = is_refused;
    }

    /// Другая программа записала в файл то же содержимое: сменилось только время правки. Время
    /// ставится явно, потому что у файловой системы оно бывает с точностью до секунд.
    pub fn save_from_outside(&mut self, name: &str) {
        let path = self.path(name);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, fs::read(&path).unwrap()).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(modified + Duration::from_secs(2))
            .unwrap();
        self.watched(&[name]);
        self.settle();
    }

    pub fn change_on_disk(&mut self, name: &str, text: &str) {
        self.rewrite(name, text);
        self.watched(&[name]);
        self.settle();
    }

    /// Аварийные копии всех проектов.
    pub(super) fn rescue_copies(&self) -> Vec<RescuedFile> {
        let projects = fs::read_dir(self.system.state_dir.join("recovery"));

        (projects.into_iter().flatten().flatten())
            .flat_map(|dir| read_all(&dir.path(), decode_utf8).files)
            .collect()
    }

    pub fn rescue_copy_count(&self) -> usize {
        self.rescue_copies().len()
    }

    /// Аварийные копии не пишутся (`is_refused`) или снова пишутся.
    pub fn no_rescue(&self, is_refused: bool) {
        self.system.state().rescue_fails = is_refused;
    }

    /// Последняя аварийная копия файла `name`.
    pub fn rescued_text(&self, name: &str) -> Option<String> {
        let path = self.path(name);
        let mut copies = self.rescue_copies().into_iter().rev();

        copies.find(|copy| copy.path == path).map(|copy| copy.text)
    }

    /// Изображает убитый процесс: аварийные копии окна остались, а их замков больше нет.
    pub fn end_suddenly(&self) {
        *store::lock(&self.system.copies) = WindowCopies::default();
    }

    /// Файл в каталоге состояния.
    pub fn state_file(&self, name: &str) -> PathBuf {
        self.system.state_dir.join(name)
    }

    /// Каталог, который пользователь выберет в окошке системы.
    pub fn choose_folder(&self, folder: Option<PathBuf>) {
        self.system.state().chosen_folder = folder;
    }

    /// Токены GitLab в связке ключей.
    pub fn stored_tokens(&self) -> Vec<String> {
        self.system.state().tokens.values().cloned().collect()
    }

    /// Узлы, чьи токены лежат в связке ключей.
    pub fn token_hosts(&self) -> Vec<String> {
        self.system.state().tokens.keys().cloned().collect()
    }

    /// Страница PDF с этим номером не рисуется.
    pub fn break_page(&self, page: Option<usize>) {
        self.system.state().broken_page = page;
    }

    /// Другая программа запишет `text` в файл между его проверкой и записью.
    pub fn change_before_write(&self, name: &str, text: &str) {
        self.system.state().change_before_write = Some((self.path(name), text.into()));
    }

    /// Окна выбора не открываются по причине `error`.
    pub fn fail_file_dialog(&self, error: Option<&str>) {
        self.system.state().file_dialog_error = error.map(Into::into);
    }

    /// Файл, который выберут в системном окне выбора программы.
    pub fn choose_program(&self, program: Option<PathBuf>) {
        self.system.state().chosen_program = program;
    }

    /// Чем кончится следующее из ещё не отвеченных системных окон сохранения: выбранный файл, `None` -
    /// отказ, ошибка - окно не открылось.
    pub fn answer_save_dialog(&self, answer: Result<Option<PathBuf>, &str>) {
        let answer = answer.map_err(str::to_owned);
        self.system.state().save_dialog_answers.push_back(answer);
    }

    /// Директория (от проекта) и имя, с которыми открывались системные окна сохранения.
    pub fn save_dialogs(&self) -> Vec<(Option<PathBuf>, String)> {
        let state = self.system.state();
        let dialogs = state.save_dialogs.iter();

        dialogs
            .map(|dialog| (dialog.folder.clone(), dialog.name.clone()))
            .collect()
    }

    /// Что ответит проверка GitHub.
    pub fn answer_github(&self, status: crate::system::GithubStatus) {
        self.system.state().github = Some(status);
    }

    /// Проекты, открытые в новых окнах с прошлого вызова.
    pub fn launched(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().git.launches)
    }

    /// Чтение (`read_panics`) или запись (`write_panics`) каталога состояния паникуют.
    pub fn make_state_panic(&self, read_panics: bool, write_panics: bool) {
        let mut state = self.system.state();
        (state.read_state_panics, state.write_state_panics) = (read_panics, write_panics);
    }

    pub fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Текст в буфере обмена.
    pub fn copied_text(&self) -> Option<String> {
        self.system.state().clipboard.text().map(str::to_owned)
    }

    /// Другая программа положила в буфер обмена `text`.
    pub fn copy_from_outside(&self, text: &str) {
        self.system.state().clipboard.set_from_outside(text);
    }

    /// Чтение буфера обмена отказывает так, как `failure`.
    pub fn break_clipboard(&self, failure: ClipboardFailure) {
        self.system.state().clipboard_failure = Some(failure);
    }

    /// Сколько раз прочитаны файлы.
    pub fn reads(&self) -> usize {
        self.system.state().read_count
    }

    /// Прочитанные файлы по порядку с прошлого вызова.
    pub fn partial_parse_count(&self) -> usize {
        self.system.state().partial_parse_count
    }

    pub fn cut_searches_short(&self) {
        self.system.state().search_is_incomplete = true;
    }

    pub fn copied_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().copied_files)
    }

    pub fn read_files(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().read_files)
    }

    /// Грамматики языка нет, пока набор не восстановят.
    pub fn no_grammar(&self, language: Language) {
        let mut state = self.system.state();
        state.missing_grammar = Some((language, None, false));
        state.is_grammar_set_broken = true;
    }

    /// Разбор на языке не удаётся, хотя сверка набора грамматик ничего не находит.
    pub fn refuse_parse(&self, language: Language) {
        self.no_grammar(language);
        self.system.state().is_grammar_set_broken = false;
    }

    /// Набор грамматик не восстановить по этой причине.
    pub fn refuse_grammar_restore(&self, error: Failure) {
        self.system.state().grammar_restore_error = Some(error);
    }

    /// Набор грамматик восстановлен: прежние разборы не годятся.
    pub fn grammars_restored(&mut self) {
        self.system.state().is_grammar_set_broken = false;
        let check = GrammarCheck {
            faults: Vec::new(),
            restoring: Some(Ok(())),
        };
        self.exec
            .send(HighlightingMsg::GrammarsChecked(Answer::Fresh(check)));
    }

    /// Сколько раз восстанавливали набор грамматик.
    pub fn grammar_restores(&self) -> usize {
        self.system.state().grammar_restore_count
    }

    /// Имена файлов, разобранных с прошлого вызова, по порядку.
    pub fn parsed(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().parsed_files)
    }

    /// Сколько слежек открыто за всё время.
    pub fn watches_opened_total(&self) -> usize {
        self.system.state().watches_opened_total
    }

    /// Каких программ, грамматик и серверов на машине нет.
    pub fn set_missing_programs(&self, names: &[&str]) {
        self.system.state().missing_programs = names.iter().map(|&name| name.into()).collect();
    }

    /// Связка ключей отказывает в записи токена с этой причиной; `None` - пишет.
    pub fn refuse_keyring(&self, error: Option<&str>) {
        self.system.state().keyring_error = error.map(str::to_owned);
    }

    /// Токен в переменной окружения `GITLAB_TOKEN`.
    pub fn set_environment_token(&self, token: &str) {
        self.system.state().environment_token = Some(token.to_owned());
    }

    /// Чем кончится следующая установка.
    pub fn install_ends(&self, result: InstallResult) {
        self.system.state().install_result = Some(result);
    }

    /// Какие программы просили выбрать в окне системы с прошлого вызова.
    pub fn asked_programs(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().asked_programs)
    }

    /// Что устанавливали с прошлого вызова.
    pub fn installs(&self) -> Vec<Installable> {
        std::mem::take(&mut self.system.state().installs)
    }

    /// Сколько раз проверено окружение.
    pub fn surveys(&self) -> usize {
        self.system.state().environment_check_count
    }

    /// Файлы, которые с прошлого вызова открыли программой системы.
    pub fn externally_opened(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.system.state().externally_opened)
    }

    /// Нарисованные страницы PDF (номер и ширина) с прошлого вызова.
    pub fn pages(&self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.system.state().rendered_pages)
    }

    /// Адреса, открытые в браузере с прошлого вызова.
    pub fn browsed_links(&self) -> Vec<String> {
        std::mem::take(&mut self.system.state().opened_urls)
    }

    pub fn updates<R>(&self, access: impl FnOnce(&mut FakeUpdates) -> R) -> R {
        access(&mut self.system.state().updates)
    }

    /// Слежка сообщает, что в каталоге версий что-то сменилось.
    pub fn versions_changed(&self) {
        let state = self.system.state();
        let versions = state.updates.setup.versions.as_ref();
        for (dir, sender) in state.watches.values() {
            if Some(dir) == versions {
                sender.send(WatchEvent::Paths(Vec::new()));
            }
        }
    }

    /// Доступ к поддельному git: командам, которые исполняли, и окнам, которые открыли.
    pub fn git<R>(&self, access: impl FnOnce(&mut crate::scenarios::vcs::Git) -> R) -> R {
        access(&mut self.system.state().git)
    }
}
