//! Завершение дочерних процессов, запущенных в своей группе.

use std::{
    process::{Child, Command},
    thread,
};

/// Убивает процесс вместе с его группой: с обёрткой запуска и потомками. Сигналы уходят сразу,
/// а конца процессов ждёт фоновый поток.
pub fn end(mut process: Child) {
    let group = format!("-{}", process.id());
    let killer = Command::new("kill").args(["-KILL", "--", &group]).spawn();
    // Ошибка означает, что процесс уже завершился сам.
    let _ = process.kill();
    thread::spawn(move || {
        let _ = killer.map(|mut killer| killer.wait());
        let _ = process.wait();
    });
}
