//! Пункты меню вкладки.

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::chrome::popup::menu::Kind;
    use crate::paint;
    use pepe_lib::editor::tabs::{PathForm, TabAction};

    /// Строка буфера обмена после строки `row` меню, открытого правой кнопкой по `target`.
    fn copied(
        app: &mut App,
        (zone, target): (paint::Zone, paint::Target),
        row: impl Fn(&Kind) -> Option<usize>,
    ) -> String {
        crate::app::tests::right_click(app, zone, target);
        let row = row(&app.parts.popup.menu().unwrap().kind);
        crate::app::tests::choose_row(app, row);
        let copied = crate::app::tests::clipboard(app).expect("в буфер ничего не легло");

        copied.to_owned()
    }

    #[test]
    fn tab_and_tree_menus_copy_the_path_its_root_form_and_the_name() {
        use crate::infra::util::TempDir;
        use pepe_core::{Buffer, Editor, Entry};
        let (dir, outside) = (TempDir::new("copy-path"), TempDir::new("copy-outside"));
        std::fs::create_dir(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "").unwrap();
        std::fs::write(dir.join("b.rs"), "").unwrap();
        std::fs::write(outside.join("c.rs"), "").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        crate::app::tests::open_project(&mut app, dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        let entries = vec![entry("src", true), entry("b.rs", false)];
        crate::app::tests::listed(&mut app, &dir, entries);
        for path in [dir.join("src/a.rs"), outside.join("c.rs")] {
            crate::app::tests::add_tab(&mut app, Editor::new(Buffer::open(&path).unwrap()));
        }
        let tab = |app: &mut App, index, form| {
            let at = (paint::Zone::Tabs, paint::Target::Tab(index, false));
            let row = TabAction::ALL
                .iter()
                .position(|row| *row == TabAction::Path(form));
            copied(app, at, |_| row)
        };
        let shown = |path: std::path::PathBuf| path.display().to_string();
        assert_eq!(
            tab(&mut app, 0, PathForm::Full),
            shown(dir.join("src/a.rs"))
        );
        assert_eq!(tab(&mut app, 0, PathForm::FromRoot), "src/a.rs");
        assert_eq!(tab(&mut app, 0, PathForm::Name), "a.rs");
        // Файл вне проекта: путь от корня - абсолютный.
        assert_eq!(
            tab(&mut app, 1, PathForm::FromRoot),
            shown(outside.join("c.rs"))
        );
        assert_eq!(tab(&mut app, 1, PathForm::Name), "c.rs");
        let tree = |app: &mut App, row, form: PathForm| {
            let at = (paint::Zone::Panel, paint::Target::Row(row));
            let act = form.label().1;
            copied(app, at, |kind| match kind {
                Kind::Acts { acts, .. } => acts.iter().position(|offered| *offered == act),
                _ => None,
            })
        };
        assert_eq!(tree(&mut app, 0, PathForm::Full), shown(dir.join("src")));
        assert_eq!(tree(&mut app, 0, PathForm::FromRoot), "src");
        assert_eq!(tree(&mut app, 0, PathForm::Name), "src");
        assert_eq!(tree(&mut app, 1, PathForm::Full), shown(dir.join("b.rs")));
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "b.rs");
        // Строка среди выделенных - пути всех выделенных.
        app.send(crate::files::msg::FilesMsg::MarkAll);
        assert_eq!(tree(&mut app, 1, PathForm::FromRoot), "src\nb.rs");
        assert_eq!(
            crate::app::tests::notice(&app),
            Some("скопировано: src, b.rs")
        );
    }
}
