//! Окна поиска в кадре: поиск файла по имени и поиск по проекту с предпросмотром.

use pepe_core::{Editor, Tree};

use crate::text::Phrase;
use crate::{
    app::EMPTY,
    paint::{self, Canvas, Painter},
    search::{Finder, project_search},
};

/// Рисует на холсте редактора `pane` окошко поиска файла (`modal`) или поиска по проекту
/// (`grepping`) с предпросмотром показанной вкладки `editor`.
pub(crate) fn paint_finders(
    painter: &mut Painter,
    pane: &mut Canvas,
    scale: f32,
    (find, tree): (&Finder, &Tree),
    (modal, grepping): (bool, bool),
    (editor, decor, caret): (Option<&Editor>, &paint::TextDecorations, bool),
) {
    // Поиск файла - окошком посреди редактора, без предпросмотра.
    if modal {
        let root_name = (tree.root().file_name())
            .map_or(String::new(), |name| name.to_string_lossy().into_owned());
        let row = |index| find.hit_row(index, &root_name);
        let (empty, total) = find.hit_heading();
        let input = find
            .prompt
            .as_ref()
            .map_or(EMPTY, |prompt| prompt.field.input());
        let view = paint::FilesView {
            input,
            count: find.hits.len(),
            row_at: &row,
            top: find.hits_scroll.top(),
            picked: find.hit,
            empty,
            total: &total,
        };
        painter.files(pane, scale, view);
    }
    if grepping {
        let entries = find.grep.entries();
        let with = find.prompt.as_ref().and_then(|prompt| prompt.with());
        let row = |index: usize| find.grep.row(entries[index], with);
        let typed = (find.prompt.as_ref()).is_some_and(|prompt| !prompt.field.text.is_empty());
        let bad = find.bad();
        let status = bad.clone().unwrap_or_else(|| find.grep.status(typed));
        let input = find
            .prompt
            .as_ref()
            .map_or(EMPTY, |prompt| prompt.field.input());
        let line = find.grep.lines.get(find.grep.picked);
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
        let more = match find.grep.more {
            true => Phrase::ShownFirst(find.grep.lines.len()).to_string(),
            false => String::new(),
        };
        let view = paint::GrepView {
            input,
            replace: (find.prompt.as_ref())
                .and_then(|prompt| prompt.replace.as_ref().map(|field| field.input())),
            on_replace: find.prompt.as_ref().is_some_and(|prompt| prompt.on_replace),
            switches: find.switches(),
            bad: bad.is_some(),
            focus: !(find.grep.peek.as_ref()).is_some_and(|peek| peek.focused),
            count: entries.len(),
            row_at: &row,
            top: find.grep.scroll.top(),
            picked: project_search::Grep::entry_of(&entries, find.grep.picked),
            status: &status,
            empty: find.grep.empty(typed),
            guess: find.grep.guess.as_deref().filter(|_| entries.is_empty()),
            more: &more,
            place: place.map(|(_, name, line)| (dir.as_deref().unwrap_or(""), name, line)),
        };
        painter.grep(pane, scale, view);
        // Предпросмотр - редактор показанной вкладки, если это файл выбранной строки.
        let picked = find
            .grep
            .lines
            .get(find.grep.picked)
            .map(|line| line.path.as_path());
        if let Some(editor) = editor.filter(|editor| Some(editor.buffer().path()) == picked) {
            let caret = caret && find.grep.peek.as_ref().is_some_and(|peek| peek.focused);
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
    find: &Finder,
    (left, lines): (f32, &[(String, Option<bool>)]),
) {
    let lines: Vec<paint::BranchLine> = (lines.iter().zip(&find.hits))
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
    let input = (find.prompt.as_ref()).map_or(EMPTY, |prompt| prompt.field.input());
    let view = paint::BranchesView {
        left,
        input,
        lines: &lines,
        top: find.hits_scroll.top(),
        picked: find.hit,
        counter: &counter,
    };
    painter.branches(below, scale, view);
}
