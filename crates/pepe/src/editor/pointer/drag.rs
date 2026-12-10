//! Протяжка выделения и автопрокрутка у краёв текста.

/// Наибольший учитываемый интервал между кадрами автопрокрутки, в секундах.
pub(crate) const DRAG_STEP: f64 = 0.05;

/// Скорость автопрокрутки в строках или символах в секунду для указателя в точке `at` оси, вдоль
/// которой текст занимает отрезок от `from` до `to`, при строке или символе размером `unit`:
/// ноль внутри текста, за краем растёт с расстоянием до него.
pub(crate) fn drag_speed(at: f64, from: f64, to: f64, unit: f64) -> f64 {
    let over = if at < from {
        at - from
    } else {
        (at - to).max(0.0)
    };
    if over == 0.0 {
        return 0.0;
    }

    (10.0 + over.abs() / unit * 15.0).min(300.0).copysign(over)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_speed_grows_with_the_distance_beyond_the_text() {
        let speed = |y| drag_speed(y, 0.0, 660.0, 22.0);

        assert_eq!(speed(0.0), 0.0);
        assert_eq!(speed(659.0), 0.0);
        assert_eq!(speed(660.0), 0.0);
        assert_eq!(speed(682.0), 25.0);
        assert_eq!(speed(-22.0), -25.0);
        assert_eq!(speed(-44.0), -40.0);
        assert_eq!(speed(1e6), 300.0);
        // Вбок: текст от номеров строк (60) до полосы прокрутки (700), символ 8 пикселей.
        assert_eq!(drag_speed(52.0, 60.0, 700.0, 8.0), -25.0);
        assert_eq!(drag_speed(60.0, 60.0, 700.0, 8.0), 0.0);
        assert_eq!(drag_speed(708.0, 60.0, 700.0, 8.0), 25.0);
    }
}
