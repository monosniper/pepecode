//! Панель файлов: чтение каталогов в фоне, нажатия и клавиши в дереве и списке найденного,
//! показ и скрытие панели, прокрутка дерева.

use std::{fs, io, path::Path};

use pepe_core::Entry;

/// Доля высоты панели над строкой, которую показывают в дереве, если её не было видно.
pub(crate) const SEEK_LEAD: f64 = 1.0 / 3.0;

pub(crate) fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;

            Ok(Entry {
                name: entry.file_name(),
                // Ссылка на каталог раскрывается как каталог.
                dir: entry.path().is_dir(),
            })
        })
        .collect()
}
