#!/usr/bin/env python3
"""Тексты интерфейса только в каталоге crates/ui/src/text/: кириллица в строковом литерале .rs
вне каталога, #[cfg(test)], комментариев и журнала - ошибка.
texts.py <каталог>; печатает файл:строка: литерал, код выхода 1 при находках."""
import os
import re
import sys

CYR = re.compile('[А-Яа-яЁё]')
# Журнал pepe.log и трасса: log!, имена потоков и мостов, сообщения паник.
JOURNAL = re.compile(r'(log!|panic!|unreachable!|assert!|assert_eq!|assert_ne!|debug_assert!|expect|spawn|spawn_lasting|worker|background|stream|legacy)\(')
# Имя потока или срока в постоянной `..._THREAD`, `..._DEADLINE` - тоже журнал.
THREAD = re.compile(r'const \w*_(THREAD|DEADLINE): &str = "[^"]*";')
# Код только для тестов; второе - у pepe-lib: его зовут и тесты pepe; третье - замеры окном без
# дисплея в обвязке pepe (`pepe --measure`).
TEST = ('#[cfg(test)]', '#[cfg(feature = "tests")]', '#[cfg(all(feature = "measure", not(test)))]')
TEST_MOD = re.compile(
    r'#\[cfg\((?:test|feature = "tests")\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod (\w+);')
# Не код программы: каталог текстов, сборочный сценарий, инструмент замеров (feature measure).
SKIP = ('crates/ui/src/text/', 'crates/ui/build.rs', 'crates/ui/src/measure.rs',
        'crates/pepe/src/measure/')


def literals(src):
    """(строка, литерал) вне тестов, комментариев и журнала."""
    i, n, line = 0, len(src), 1
    depth = 0          # глубина скобок {}()[]
    skip_until = None  # глубина, на которой кончается пропускаемый элемент
    pending_test = False
    log_depth = None
    out = []
    while i < n:
        c = src[i]
        if c == '\n':
            line += 1
            i += 1
            continue
        if src.startswith('//', i):
            j = src.find('\n', i)
            i = n if j < 0 else j
            continue
        if src.startswith('/*', i):
            j = src.find('*/', i)
            j = n if j < 0 else j + 2
            line += src.count('\n', i, j)
            i = j
            continue
        test = next((mark for mark in TEST if src.startswith(mark, i)), None)
        if test:
            if skip_until is None:
                pending_test = True
            i += len(test)
            continue
        m = re.compile(r'b?r(#*)"').match(src, i)
        if m and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == '_')):
            end = '"' + m.group(1)
            j = src.find(end, m.end())
            text = src[m.end():j]
            if skip_until is None and log_depth is None and not pending_test and CYR.search(text):
                out.append((line, text))
            line += text.count('\n')
            i = j + len(end)
            continue
        if c == '"':
            j = i + 1
            while src[j] != '"':
                j += 2 if src[j] == '\\' else 1
            text = src[i + 1:j]
            if skip_until is None and log_depth is None and not pending_test and CYR.search(text):
                out.append((line, text))
            line += text.count('\n')
            i = j + 1
            continue
        if c == "'":
            m = re.compile(r"'(\\.[^']*|[^\\'])'").match(src, i)
            if m:
                i = m.end()
                continue
            i += 1
            continue
        m = JOURNAL.match(src, i)
        if m and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == '_')):
            if log_depth is None:
                log_depth = depth
            depth += 1
            i = m.end()
            continue
        if c in '{([':
            if pending_test and c == '{':
                pending_test = False
                skip_until = depth
            depth += 1
        elif c in '})]':
            depth -= 1
            if skip_until is not None and depth == skip_until and c == '}':
                skip_until = None
            if log_depth is not None and depth == log_depth:
                log_depth = None
        elif c == ';' and pending_test and depth >= 0:
            pending_test = False
        i += 1
    return out


def test_modules(root):
    """Файлы модулей, подключённых под `#[cfg(test)] mod имя;`, и каталоги таких модулей (с `/` в
    конце): весь их код - тесты."""
    found = set()
    for base, _, files in os.walk(os.path.join(root, 'crates')):
        for name in files:
            if not name.endswith('.rs'):
                continue
            path = os.path.join(base, name)
            stem = name[:-3]
            here = base if stem in ('mod', 'lib', 'main') else os.path.join(base, stem)
            with open(path, encoding='utf-8') as f:
                for m in TEST_MOD.finditer(f.read()):
                    found.add(os.path.join(here, m.group(1) + '.rs'))
                    found.add(os.path.join(here, m.group(1), 'mod.rs'))
                    found.add(os.path.join(here, m.group(1), ''))
    return found


def main():
    root = sys.argv[1]
    found = 0
    tests = test_modules(root)
    for base, _, files in os.walk(os.path.join(root, 'crates')):
        for name in sorted(files):
            if not name.endswith('.rs'):
                continue
            path = os.path.join(base, name)
            rel = os.path.relpath(path, root)
            inside = any(path.startswith(test) for test in tests if test.endswith(os.sep))
            if rel.startswith(SKIP) or path in tests or inside:
                continue
            with open(path, encoding='utf-8') as f:
                src = THREAD.sub(lambda m: re.sub(r'[^\n]', ' ', m.group()), f.read())
                for line, text in literals(src):
                    print(f'{rel}:{line}: "{text.replace(chr(10), chr(92) + "n")}"')
                    found += 1
    sys.exit(1 if found else 0)


main()
