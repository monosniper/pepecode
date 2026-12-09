//! Проверки вида языковых подсказок по списку нарисованного: подсказка параметров, хлебные
//! крошки.

use super::*;

#[test]
fn signature_tip_stands_above_the_typed_line_with_the_current_parameter_lit() {
    let text = "<?php\n\n\n\nf(1, 2);\n";
    let (_dir, mut app, _events) = project(1400, &["a.php"], &["a.php"], text);
    let at = Cursor { line: 4, column: 5 };
    let place = Command::Place {
        cursor: at,
        select: false,
    };
    app.apply_silently(place, crate::editor::commands::Follow::Stay);
    let buffer = app.tabs[0].buffer();
    let asked = (buffer.path().to_owned(), buffer.revision(), at);
    let answer = serde_json::json!({
        "signatures": [
            {"label": "f(int $a, int $b)", "parameters": [{"label": "int $a"}, {"label": "int $b"}]},
            {"label": "f(string $s)", "parameters": [{"label": "string $s"}]},
        ],
        "activeParameter": 1,
    });
    app.answered_signature(asked, &answer);
    let (_, list) = frame(&mut app);
    let theme = app.chrome.settings().theme;
    assert_eq!(drawn::text_color(&list, "int $b"), Some(theme.text));
    assert_eq!(drawn::text_color(&list, "f(int $a, "), Some(theme.dim));
    let hint = crate::text::Phrase::Overload(1, 2).to_string();
    assert!(drawn::text(&list, &hint).is_some());
    // Над строкой курсора: строку набора и список дополнения под ней подсказка не закрывает.
    let tip = hit(&app, Target::Signature);
    let pane = layout(screen(&app), app.split).pane;
    let line_bottom = pane.top as f64 + app.spot(at).unwrap().1;
    let line_top = line_bottom - paint::line_height(1.0) as f64;
    assert!(f64::from(tip.bottom) <= line_top && tip.bottom > 0.0);
    app.turn_signature(1);
    let (_, list) = frame(&mut app);
    assert!(drawn::text(&list, "f(string $s)").is_some());
    app.hide_signature();
    let (_, list) = frame(&mut app);
    assert!(drawn::text(&list, "f(string $s)").is_none());
}

#[test]
fn crumbs_stand_above_the_text_and_lead_to_the_start_of_their_part() {
    let text = "<?php\nclass A\n{\n    function b()\n    {\n        x();\n    }\n}\n";
    let (_dir, mut app, _events) = project(1400, &["a.php"], &["a.php"], text);
    let (_, list) = frame(&mut app);
    assert!(
        drawn::text(&list, "A").is_none(),
        "сервер без структуры - крошек нет"
    );
    let abilities = crate::lsp::language_servers::Abilities {
        symbols: true,
        ..Default::default()
    };
    crate::lsp::language_servers::tests::serving(&mut app, abilities);
    let range = |from: (usize, usize), to: (usize, usize)| {
        serde_json::json!({"start": {"line": from.0, "character": from.1},
                           "end": {"line": to.0, "character": to.1}})
    };
    let answer = serde_json::json!([{"name": "A", "range": range((1, 0), (7, 1)), "children": [
        {"name": "b", "range": range((3, 4), (6, 5))}]}]);
    let buffer = app.tabs[0].buffer();
    let (file, revision) = (buffer.path().to_owned(), buffer.revision());
    app.answered_symbols(file, revision, &answer);
    let inside = Cursor { line: 5, column: 8 };
    let place = Command::Place {
        cursor: inside,
        select: false,
    };
    app.apply_silently(place, crate::editor::commands::Follow::Stay);
    let (_, list) = frame(&mut app);
    let parts = layout(screen(&app), app.split);
    let (strip, pane) = (Place::from(parts.bar), Place::from(parts.pane));
    assert!(strip.bottom <= pane.top, "полоса над текстом");
    let (outer, inner) = (hit(&app, Target::Crumb(0)), hit(&app, Target::Crumb(1)));
    assert!(outer.within(&strip) && inner.left > outer.right);
    assert_eq!(drawn::text_color(&list, "b"), Some(color(&app, "text")));
    assert_eq!(drawn::text_color(&list, "A"), Some(color(&app, "muted")));
    let label = drawn::text(&list, "b").unwrap();
    assert!(label.place.within(&inner));
    let chevron = (list.iter())
        .find(|drawn| drawn.kind == Kind::Icon(Icon::ChevronRight) && drawn.place.within(&strip));
    let chevron = chevron.expect("шеврон между частями");
    assert!(
        chevron.place.left >= outer.right && chevron.place.right <= inner.left,
        "{chevron:?} {outer:?} {inner:?}"
    );
    app.crumb_clicked(0);
    assert_eq!(app.tabs[0].cursor(), Cursor { line: 1, column: 0 });
}
