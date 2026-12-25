#!/usr/bin/env python3
"""Переводит темы Helix (runtime/themes/*.toml, MPL-2.0) в стили подсветки PepeCode: файлы из строк
`вид = #rrggbb`, где каждому виду подсветки задан цвет текста. Цвета интерфейса Helix не берутся.

Запуск: tools/helix-styles.py <директория с .toml> <директория styles>
"""
import pathlib
import sys
import tomllib

THEMES = {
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
SKIPPED_PREFIXES = ("ui.", "diagnostic", "rainbow", "info", "hint", "debug", "warning", "error", "palette")


def text_color(value, palette):
    if isinstance(value, dict):
        value = value.get("fg")
    if not isinstance(value, str):
        return None
    value = palette.get(value, value)
    if not value.startswith("#") or len(value) != 7:
        return None
    return value.lower()


STYLE_KEYS = {"fg", "bg", "modifiers", "underline"}


def flatten(table, prefix=""):
    """Пары "вид, значение" из таблицы темы. Ключ с точкой без кавычек TOML читает как вложенную
    таблицу, здесь он снова становится `вид.подвид`."""
    for key, value in table.items():
        scope = f"{prefix}{key}"
        if isinstance(value, dict) and not (set(value) <= STYLE_KEYS):
            yield from flatten(value, f"{scope}.")
        else:
            yield scope, value


def main(source, target):
    for name, label in THEMES.items():
        theme = tomllib.loads((pathlib.Path(source) / f"{name}.toml").read_text())
        assert "inherits" not in theme, name
        palette = theme.get("palette", {})
        lines = [f"# {label}", f"# Тема Helix {name}.toml, лицензия MPL-2.0"]
        for scope, value in flatten({key: entry for key, entry in theme.items() if key != "palette"}):
            if scope.startswith(SKIPPED_PREFIXES):
                continue
            color = text_color(value, palette)
            if color:
                lines.append(f"{scope} = {color}")
        (pathlib.Path(target) / f"{name}.conf").write_text("\n".join(lines) + "\n")


main(*sys.argv[1:])
