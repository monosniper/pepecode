//! Окна поиска в кадре: поиск файла по имени и поиск по проекту с предпросмотром.

use pepe_core::{Editor, Tree};

use crate::text::Phrase;
use crate::{
    app::EMPTY,
    paint::{self, Canvas, Painter},
    search::{Search, project_search, prompt::Prompt},
};

/// Рисует на холсте редактора `pane` окошко поиска файла (`modal`) или поиска по проекту
/// (`grepping`) с предпросмотром показанной вкладки `editor`.
pub(crate) fn paint_finders(
    painter: &mut Painter,
    pane: &mut Canvas,
    scale: f32,
    (prompt, search, tree): (&Prompt, &Search, &Tree),
    (modal, grepping): (bool, bool),
    (editor, decor, caret): (Option<&Editor>, &paint::TextDecorations, bool),
) {
    // Поиск файла - окошком посреди редактора, без предпросмотра.
    if modal {
        let root_name = (tree.root().file_name())
            .map_or(String::new(), |name| name.to_string_lossy().into_owned());
        let row = |index| prompt.hit_row(index, &root_name);
        let (empty, total) = prompt.hit_heading(search.file_count());
        let input = prompt.line().map_or(EMPTY, |line| line.field.input());
        let view = paint::FilesView {
            input,
            count: prompt.hits.len(),
            row_at: &row,
            top: prompt.hits_scroll.top(),
            picked: prompt.hit,
            empty,
            total: &total,
        };
        painter.files(pane, scale, view);
    }
    if grepping {
        let entries = search.grep.entries();
        let with = prompt.line().and_then(|line| line.with());
        let row = |index: usize| search.grep.row(entries[index], with);
        let typed = prompt
            .line()
            .is_some_and(|line| !line.field.text.is_empty());
        let bad = search.bad();
        let status = bad.clone().unwrap_or_else(|| search.grep.status(typed));
        let input = prompt.line().map_or(EMPTY, |line| line.field.input());
        let line = search.grep.lines.get(search.grep.picked);
        let place = line.map(|line| {
            let (dir, name) = line
                .name
                .rsplit_once('/')
                .map_or(("", line.name.as_str()), |(dir, name)| (dir, name));
            (dir, name, line.line + 1)
        });
        let dir = place.map(|(dir, ..)| {
            if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            }
        });
        let more = match search.grep.more {
            true => Phrase::ShownFirst(search.grep.lines.len()).to_string(),
            false => String::new(),
        };
        let view = paint::GrepView {
            input,
            replace: prompt
                .line()
                .and_then(|line| line.replace.as_ref().map(|field| field.input())),
            on_replace: prompt.line().is_some_and(|line| line.on_replace),
            switches: search.switches(),
            bad: bad.is_some(),
            focus: !(search.grep.peek.as_ref()).is_some_and(|peek| peek.focused),
            count: entries.len(),
            row_at: &row,
            top: search.grep.scroll.top(),
            picked: project_search::Grep::entry_of(&entries, search.grep.picked),
            status: &status,
            empty: search.grep.empty(typed),
            guess: search.grep.guess.as_deref().filter(|_| entries.is_empty()),
            more: &more,
            place: place.map(|(_, name, line)| (dir.as_deref().unwrap_or(""), name, line)),
        };
        painter.grep(pane, scale, view);
        // Предпросмотр - редактор показанной вкладки, если это файл выбранной строки.
        let picked = search
            .grep
            .lines
            .get(search.grep.picked)
            .map(|line| line.path.as_path());
        if let Some(editor) = editor.filter(|editor| Some(editor.buffer().path()) == picked) {
            let caret = caret && search.grep.peek.as_ref().is_some_and(|peek| peek.focused);
            painter.peek(pane, scale, (editor, decor), caret);
        }
    }
}

/// Рисует окошко веток на холсте `below` под кнопкой ветки с левым краем `left`: строки веток
/// `lines` (подпись и текущая ли; `None` - заголовок группы) с отметками найденного.
pub(crate) fn paint_branches(
    painter: &mut Painter,
    below: &mut Canvas,
    scale: f32,
    prompt: &Prompt,
    (left, lines): (f32, &[(String, Option<bool>)]),
) {
    let lines: Vec<paint::BranchLine> = (lines.iter().zip(&prompt.hits))
        .map(|((label, branch), hit)| match branch {
            Some(current) => paint::BranchLine::Branch(label, *current, &hit.letters),
            None => paint::BranchLine::Group(label),
        })
        .collect();
    let count = lines
        .iter()
        .filter(|line| matches!(line, paint::BranchLine::Branch(..)))
        .count();
    let counter = Phrase::Branches(count).to_string();
    let input = prompt.line().map_or(EMPTY, |line| line.field.input());
    let view = paint::BranchesView {
        left,
        input,
        lines: &lines,
        top: prompt.hits_scroll.top(),
        picked: prompt.hit,
        counter: &counter,
    };
    painter.branches(below, scale, view);
}
