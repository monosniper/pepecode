//! Завершение дочерних процессов, запущенных в своей группе.

use std::{
    process::{Child, Command, Stdio},
    thread,
};

/// Убивает процесс вместе с его группой: с обёрткой запуска и потомками. Сигналы уходят сразу,
/// а конца процессов ждёт фоновый поток.
pub fn end(mut process: Child) {
    let group = format!("-{}", process.id());
    // Группа, которая уже завершилась сама, - не повод писать в терминал редактора.
    let killer = Command::new("kill")
        .args(["-KILL", "--", &group])
        .stderr(Stdio::null())
        .spawn();
    // Ошибка означает, что процесс уже завершился сам.
    let _ = process.kill();
    thread::spawn(move || {
        let _ = killer.map(|mut killer| killer.wait());
        let _ = process.wait();
    });
}
