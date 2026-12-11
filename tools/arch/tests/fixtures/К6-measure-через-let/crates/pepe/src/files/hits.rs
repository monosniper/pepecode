fn f(cx: &Cx) {
    let m = &cx.measure;
    let n = m.hits().len();
    peek(&cx.measure, n);
}

fn peek(measure: &Measure, n: usize) {
    measure.locate((0.0, n as f64));
}
