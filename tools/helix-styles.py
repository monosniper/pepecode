#!/usr/bin/env python3
"""Сводит темы Helix (runtime/themes/*.toml, MPL-2.0) в стили подсветки PepeCode:
строки `вид = #rrggbb` - цвет текста каждого вида подсветки, без интерфейса Helix.

Запуск: tools/helix-styles.py <папка с .toml> <папка styles>
"""
import pathlib
import sys
import tomllib

LABELS = {
    "darcula": "Darcula (Helix)",
    "onedark": "One Dark",
    "monokai": "Monokai",
    "dracula": "Dracula",
    "nord": "Nord",
    "solarized_dark": "Solarized",
    "gruvbox": "Gruvbox",
    "github_dark": "GitHub тёмный",
    "github_light": "GitHub светлый",
    "catppuccin_mocha": "Catppuccin",
    "tokyonight": "Tokyo Night",
}
SKIP = ("ui.", "diagnostic", "rainbow", "info", "hint", "debug", "warning", "error", "palette")


def color(value, palette):
    if isinstance(value, dict):
        value = value.get("fg")
    if not isinstance(value, str):
        return None
    value = palette.get(value, value)
    if not value.startswith("#") or len(value) != 7:
        return None
    return value.lower()


STYLE_KEYS = {"fg", "bg", "modifiers", "underline"}


def flat(table, prefix=""):
    """Вложенные таблицы ключей с точкой без кавычек - снова `вид.подвид`."""
    for key, value in table.items():
        scope = f"{prefix}{key}"
        if isinstance(value, dict) and not (set(value) <= STYLE_KEYS):
            yield from flat(value, f"{scope}.")
        else:
            yield scope, value


def main(source, target):
    for name, label in LABELS.items():
        theme = tomllib.loads((pathlib.Path(source) / f"{name}.toml").read_text())
        assert "inherits" not in theme, name
        palette = theme.get("palette", {})
        lines = [f"# {label}", f"# Тема Helix {name}.toml, лицензия MPL-2.0"]
        for scope, value in flat({k: v for k, v in theme.items() if k != "palette"}):
            if scope.startswith(SKIP):
                continue
            found = color(value, palette)
            if found:
                lines.append(f"{scope} = {found}")
        (pathlib.Path(target) / f"{name}.conf").write_text("\n".join(lines) + "\n")


main(*sys.argv[1:])
