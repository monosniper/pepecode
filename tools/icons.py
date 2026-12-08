#!/usr/bin/env python3
"""Собирает значки набора ДС, нужные редактору, в crates/ui/src/paint/kit/icons/set.rs: перечисление
`Icon` и рисунки мастеров 16, 12 и 20 путями SVG. Овалы, круги и прямоугольники переводятся в пути,
залитые части (`fill="currentColor" stroke="none"`) помечаются `Fill`.

Запуск: tools/icons.py <папка с icons.json, icons12.json, icons20.json>
"""
import json
import math
import pathlib
import re
import sys

NAMES = [
    "file", "folder", "folder-open", "chevron-right", "chevron-down", "x", "search",
    "arrow-up", "arrow-down", "plus", "minus", "check", "sliders", "branch", "warning",
    "error", "info", "impl-up", "impl-down", "external", "archive", "fit", "film", "image",
    "table", "book", "lock", "database", "terminal", "type", "chevron-left", "play",
    "win-min", "win-max", "win-restore", "file-text", "code",
    "logo-c", "logo-cplusplus", "logo-css", "logo-docker", "logo-git",
    "logo-gnubash", "logo-go", "logo-html5", "logo-javascript", "logo-json", "logo-kotlin",
    "logo-less", "logo-lua", "logo-markdown", "logo-java", "logo-license",
    "logo-php", "logo-python", "logo-react", "logo-ruby", "logo-rust", "logo-sass", "logo-svg",
    "logo-swift", "logo-symfony", "logo-toml", "logo-typescript", "logo-vuedotjs", "logo-yaml",
]
MASTERS = [("S16", "icons.json"), ("S12", "icons12.json"), ("S20", "icons20.json")]
TARGET = pathlib.Path(__file__).resolve().parent.parent / "crates/ui/src/paint/kit/icons/set.rs"


def num(value):
    return f"{round(value, 4):g}"


def oval(cx, cy, rx, ry, turn):
    a = math.radians(turn)
    dx, dy = rx * math.cos(a), rx * math.sin(a)
    start, end = (cx - dx, cy - dy), (cx + dx, cy + dy)
    arc = f"A{num(rx)} {num(ry)} {num(turn)} 1 1"
    return (f"M{num(start[0])} {num(start[1])}{arc} {num(end[0])} {num(end[1])}"
            f"{arc} {num(start[0])} {num(start[1])}Z")


def box(x, y, w, h, r):
    if r == 0:
        return f"M{num(x)} {num(y)}H{num(x + w)}V{num(y + h)}H{num(x)}Z"
    arc = f"A{num(r)} {num(r)} 0 0 1"
    return (f"M{num(x + r)} {num(y)}H{num(x + w - r)}{arc} {num(x + w)} {num(y + r)}"
            f"V{num(y + h - r)}{arc} {num(x + w - r)} {num(y + h)}H{num(x + r)}"
            f"{arc} {num(x)} {num(y + h - r)}V{num(y + r)}{arc} {num(x + r)} {num(y)}Z")


def parts(body):
    out = []
    for tag, attrs in re.findall(r"<(\w+)([^>]*?)/?>", body):
        a = dict(re.findall(r'([\w-]+)="([^"]*)"', attrs))
        f = lambda key: float(a.get(key, 0))
        filled = a.pop("fill", None) == "currentColor" and a.pop("stroke", None) == "none"
        turn = 0.0
        if "transform" in a:
            turn = float(re.match(r"rotate\(([-\d.]+)", a.pop("transform")).group(1))
        if tag == "path":
            d = a.pop("d")
        elif tag == "circle":
            d = oval(f("cx"), f("cy"), f("r"), f("r"), turn)
        elif tag == "ellipse":
            d = oval(f("cx"), f("cy"), f("rx"), f("ry"), turn)
        elif tag == "rect":
            d = box(f("x"), f("y"), f("width"), f("height"), f("rx"))
        else:
            sys.exit(f"неизвестный элемент {tag}")
        known = {"cx", "cy", "r", "rx", "ry", "x", "y", "width", "height"}
        if set(a) - known:
            sys.exit(f"неизвестные свойства {set(a) - known} в {body}")
        out.append(f'{"Fill" if filled else "Line"}("{d}")')
    return out


def camel(name):
    return "".join(part.capitalize() for part in name.split("-"))


def main(source):
    masters = [(size, json.loads((pathlib.Path(source) / file).read_text())) for size, file in MASTERS]
    lines = [
        "//! Рисунки значков набора ДС: собраны `tools/icons.py` из мастеров 16, 12 и 20, руками не",
        "//! правятся.",
        "",
        "use super::{",
        "    Part::{self, Fill, Line},",
        "    Size::{self, S12, S16, S20},",
        "};",
        "",
        "/// Значок интерфейса из набора ДС.",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]",
        "pub enum Icon {",
    ]
    lines += [f"    {camel(name)}," for name in NAMES]
    lines += [
        "}",
        "",
        "impl Icon {",
        "    #[cfg(test)]",
        f"    pub(crate) const ALL: [Self; {len(NAMES)}] = [",
    ]
    lines += [f"        Self::{camel(name)}," for name in NAMES]
    lines += [
        "    ];",
        "",
        "    /// Части рисунка мастера `size`.",
        "    pub(super) const fn art(self, size: Size) -> &'static [Part] {",
        "        match (self, size) {",
    ]
    for name in NAMES:
        for size, master in masters:
            body = ", ".join(parts(master[name]))
            lines.append(f"            (Self::{camel(name)}, {size}) => &[{body}],")
    lines += ["        }", "    }", "}", ""]
    TARGET.parent.mkdir(exist_ok=True)
    TARGET.write_text("\n".join(lines))


if __name__ == "__main__":
    main(sys.argv[1])
