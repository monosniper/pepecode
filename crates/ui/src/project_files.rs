//! Свои и чужие файлы проекта: чужие лежат вне его корня или в директории с библиотеками.

use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/library_dirs.rs"));

/// Лежит ли файл `path` вне проекта с корнем `root` или в чужой библиотеке внутри него.
pub fn is_outside_project(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).map_or(true, |relative| {
        relative.components().any(|component| {
            LIBRARY_DIRS
                .iter()
                .any(|library| component.as_os_str() == *library)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_files_are_outside_the_project_or_in_libraries() {
        let root = Path::new("/w/vendor/app");
        assert!(!is_outside_project(
            Path::new("/w/vendor/app/src/a.php"),
            root
        ));
        assert!(is_outside_project(
            Path::new("/w/vendor/app/vendor/x/b.php"),
            root
        ));
        assert!(is_outside_project(
            Path::new("/w/vendor/app/web/node_modules/c.js"),
            root
        ));
        assert!(is_outside_project(Path::new("/w/other/d.php"), root));
    }
}
