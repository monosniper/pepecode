//! Проверки вида языковых подсказок по списку нарисованного: подсказка параметров, хлебные
//! крошки.

use super::*;
use crate::lang::hints::msg::HintsMsg;
use crate::lsp::language_servers::PendingRequest;

#[test]
fn signature_tip_stands_above_the_typed_line_with_the_current_parameter_lit() {
    let text = "<?php\n\n\n\nf(1, 2);\n";
    let (_dir, mut app, _events) = project(1400, &["a.php"], &["a.php"], text);
    let at = Cursor { line: 4, column: 5 };
    let place = Command::Place {
        cursor: at,
        select: false,
    };
    app.edit_shown(place, crate::editor::texts::msg::ScrollAfter::Stay);
    let abilities = crate::lsp::language_servers::ServerCapabilities {
        signature: Some(vec!['(']),
        ..Default::default()
    };
    let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
    crate::app::tests::opened(&mut app, 0);
    app.send(HintsMsg::Signature(crate::lang::hints::msg::Call::Invoked));
    let (server, ids) = crate::lsp::language_servers::tests::asked(&app, &command, |asked| {
        matches!(asked, PendingRequest::Signature(..))
    });
    let answer = serde_json::json!({
        "signatures": [
            {"label": "f(int $a, int $b)", "parameters": [{"label": "int $a"}, {"label": "int $b"}]},
            {"label": "f(string $s)", "parameters": [{"label": "string $s"}]},
        ],
        "activeParameter": 1,
    });
    app.server_replied(server, serde_json::json!({"id": ids[0], "result": answer}));
    let (_, list) = frame(&mut app);
    let theme = app.parts.config.settings().theme;
    assert_eq!(drawn::text_color(&list, "int $b"), Some(theme.text));
    assert_eq!(drawn::text_color(&list, "f(int $a, "), Some(theme.dim));
    let hint = crate::text::Phrase::Overload(1, 2).to_string();
    assert!(drawn::text(&list, &hint).is_some());
    // Над строкой курсора: строку набора и список дополнения под ней подсказка не закрывает.
    let tip = hit(&app, Target::Signature);
    let pane = layout(&app.parts, screen(&app)).pane;
    let line_bottom = pane.top as f64
        + crate::frame::derive::spot(&app.parts, Some(screen(&app)), &mut app.painter, at)
            .unwrap()
            .1;
    let line_top = line_bottom - paint::line_height(1.0) as f64;
    assert!(f64::from(tip.bottom) <= line_top && tip.bottom > 0.0);
    app.send(HintsMsg::TurnSignature(1));
    let (_, list) = frame(&mut app);
    assert!(drawn::text(&list, "f(string $s)").is_some());
    app.send(HintsMsg::HideSignature);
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
    let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
    // Сервер узнаёт текст - вопрос `Hints` о структуре, ждавший его, уходит ему.
    crate::app::tests::opened(&mut app, 0);
    let (server, ids) = crate::lsp::language_servers::tests::asked(&app, &command, |asked| {
        matches!(asked, PendingRequest::Symbols(..))
    });
    let id = ids[0];
    let range = |from: (usize, usize), to: (usize, usize)| {
        serde_json::json!({"start": {"line": from.0, "character": from.1},
                           "end": {"line": to.0, "character": to.1}})
    };
    let (class, method) = (range((1, 0), (106, 1)), range((3, 4), (105, 5)));
    let answer = serde_json::json!([{"name": "A", "kind": 5, "range": class,
        "selectionRange": class, "children": [
            {"name": "b", "kind": 6, "range": method, "selectionRange": method}]}]);
    app.server_replied(
        server,
        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": answer}),
    );
    let inside = Cursor { line: 5, column: 8 };
    let place = Command::Place {
        cursor: inside,
        select: false,
    };
    app.edit_shown(place, crate::editor::texts::msg::ScrollAfter::Stay);
    let (_, list) = frame(&mut app);
    let parts = layout(&app.parts, screen(&app));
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
    app.send(HintsMsg::Crumb(0));
    assert_eq!(
        crate::app::tests::tab(&app, 0).cursor(),
        Cursor { line: 1, column: 0 }
    );
}

#[test]
fn inheritance_signs_are_blue_arrows_at_their_methods_and_interface_ones_stay_green() {
    use crate::lang::nav::code_nav::hierarchy::tests::{Fake, abilities, serve};
    let text = "<?php\nclass C extends B implements I\n{\n    function run() {}\n    function \
                stop() {}\n    function own() {}\n}\n";
    let (dir, mut app, events) = project(1400, &["C.php"], &["C.php"], text);
    let command = crate::lsp::language_servers::tests::serving(&mut app, abilities());
    crate::app::tests::opened(&mut app, 0);
    let fake = |file, name, interface, methods, supers, subs| Fake {
        file,
        name,
        line: 1,
        interface,
        methods,
        supers,
        subs,
    };
    let types = [
        fake(
            "C.php",
            "C",
            false,
            &[("run", 3), ("stop", 4), ("own", 5)],
            &["B", "I"],
            &["D"],
        ),
        fake("B.php", "B", false, &[("run", 3)], &[], &[]),
        fake("I.php", "I", true, &[("stop", 2)], &[], &[]),
        fake("D.php", "D", false, &[("own", 3)], &["C"], &[]),
    ];
    serve((&mut app, &events), &command, &dir, &types);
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
