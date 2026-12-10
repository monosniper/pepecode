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
    app.apply_silently(place, crate::editor::commands::ScrollAfter::Stay);
    let buffer = app.tabs[0].buffer();
    let asked = (buffer.path().to_owned(), buffer.revision(), at);
    let answer = serde_json::json!({
        "signatures": [
            {"label": "f(int $a, int $b)", "parameters": [{"label": "int $a"}, {"label": "int $b"}]},
            {"label": "f(string $s)", "parameters": [{"label": "string $s"}]},
        ],
        "activeParameter": 1,
    });
    let answer = serde_json::from_value(answer).unwrap();
    app.answered_signature(asked, Some(answer));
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
fn crumbs_stand_below_the_text_and_lead_to_the_start_of_their_part() {
    let body = "        x();\n".repeat(100);
    let text = format!("<?php\nclass A\n{{\n    function b()\n    {{\n{body}    }}\n}}\n");
    let text = text.as_str();
    let (_dir, mut app, _events) = project(1400, &["a.php"], &["a.php"], text);
    let (_, list) = frame(&mut app);
    assert!(
        drawn::text(&list, "A").is_none(),
        "сервер без структуры - крошек нет"
    );
    let abilities = crate::lsp::language_servers::ServerCapabilities {
        symbols: true,
        ..Default::default()
    };
    crate::lsp::language_servers::tests::serving(&mut app, abilities);
    let range = |from: (usize, usize), to: (usize, usize)| {
        serde_json::json!({"start": {"line": from.0, "character": from.1},
                           "end": {"line": to.0, "character": to.1}})
    };
    let (class, method) = (range((1, 0), (106, 1)), range((3, 4), (105, 5)));
    let answer = serde_json::json!([{"name": "A", "kind": 5, "range": class,
        "selectionRange": class, "children": [
            {"name": "b", "kind": 6, "range": method, "selectionRange": method}]}]);
    let answer = serde_json::from_value(answer).unwrap();
    let buffer = app.tabs[0].buffer();
    let (file, revision) = (buffer.path().to_owned(), buffer.revision());
    app.answered_symbols(file, revision, Some(answer));
    let inside = Cursor { line: 5, column: 8 };
    let place = Command::Place {
        cursor: inside,
        select: false,
    };
    app.apply_silently(place, crate::editor::commands::ScrollAfter::Stay);
    let (_, list) = frame(&mut app);
    let parts = layout(screen(&app), app.split);
    let (strip, pane) = (Place::from(parts.bar), Place::from(parts.pane));
    assert!(pane.bottom <= strip.top, "полоса под текстом");
    assert!(
        strip.bottom <= Place::from(parts.status).top,
        "полоса над строкой статуса"
    );
    let code = |drawn: &&Drawn| {
        matches!(drawn.kind, Kind::Text { .. })
            && drawn.place.left >= pane.left
            && drawn.place.right <= pane.right
            && drawn.place.top < strip.top
    };
    let lowest = (list.iter().filter(code).map(|drawn| drawn.place.bottom)).fold(0.0, f32::max);
    let line = paint::line_height(1.0) as f32;
    assert!(
        lowest <= strip.top && lowest > strip.top - 2.0 * line,
        "последняя видимая строка кода над полосой: {lowest} {strip:?}"
    );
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

#[test]
fn inheritance_signs_are_blue_arrows_at_their_methods_and_interface_ones_stay_green() {
    use crate::lang::syntax::{ClassMethods, ImplementedMethod, Outline, Place as At};
    let text = "<?php\nclass C extends B implements I\n{\n    function run() {}\n    function \
                stop() {}\n    function own() {}\n}\n";
    let (dir, mut app, _events) = project(1400, &["C.php"], &["C.php"], text);
    let file = app.tabs[0].buffer().path().to_owned();
    let at = |line| At { line, column: 13 };
    let heir = |line, method: &str, parent: &str, extends| ImplementedMethod {
        method: at(line),
        method_name: method.into(),
        interface: At {
            line: 1,
            column: 16,
        },
        interface_name: parent.into(),
        extends,
    };
    let facts = app.lang.text_facts_entry(file.clone());
    facts.implemented_methods = vec![
        heir(3, "run", "B", true),
        heir(4, "stop", "B", true),
        heir(4, "stop", "I", false),
        heir(5, "own", "B", true),
    ];
    facts.classes = vec![ClassMethods {
        name: "C".into(),
        at: At { line: 1, column: 6 },
        methods: vec![
            ("run".into(), at(3)),
            ("stop".into(), at(4)),
            ("own".into(), at(5)),
        ],
    }];
    let outline = |methods: &[(&str, usize)]| {
        let methods = (methods.iter())
            .map(|&(name, line)| (name.to_owned(), line, 4))
            .collect();

        Arc::new(Outline {
            methods,
            base: None,
        })
    };
    let parent = (dir.join("B.php"), outline(&[("run", 3)]));
    app.parent_found(file.clone(), "B".into(), parent);
    let interface = (dir.join("I.php"), outline(&[("stop", 2)]));
    app.parent_found(file.clone(), "I".into(), interface);
    let heirs = vec![(dir.join("D.php"), outline(&[("own", 3)]))];
    app.heirs_found(file.clone(), "C".into(), heirs);
    let (_, list) = frame(&mut app);
    let (info, success) = (color(&app, "info"), color(&app, "success"));
    let sign = |line: usize| {
        let place = hit(&app, Target::Sign(line));
        let drawn = (list.iter())
            .find(|drawn| matches!(drawn.kind, Kind::Icon(_)) && drawn.place.within(&place));
        let drawn = drawn.unwrap_or_else(|| panic!("знак строки {line}"));
        let middle = (
            f64::from(place.left + place.right) / 2.0,
            f64::from(place.top + place.bottom) / 2.0,
        );
        let tip = match app.painter.hits().pointer_hit(middle).tip {
            Some(paint::Tip::Text(tip)) => tip.to_string(),
            other => panic!("подсказка строки {line}: {other:?}"),
        };

        (drawn.kind.clone(), drawn.color, tip)
    };
    let overrides = Phrase::Overrides {
        owner: "B",
        method: "run",
    };
    assert_eq!(
        sign(3),
        (Kind::Icon(Icon::ImplUp), info, overrides.to_string())
    );
    let implements = Phrase::Implements {
        owner: "I",
        method: "stop",
    };
    assert_eq!(
        sign(4),
        (Kind::Icon(Icon::ImplUp), success, implements.to_string())
    );
    let overridden = Phrase::OverriddenIn(1).to_string();
    assert_eq!(sign(5), (Kind::Icon(Icon::ImplDown), info, overridden));
    assert!(app.painter.hits().find(Target::Sign(1)).is_none());
}
