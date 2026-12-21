#!/usr/bin/env python3
"""Тексты интерфейса только в каталоге crates/ui/src/text/: кириллица в строковом литерале .rs
вне каталога, #[cfg(test)], комментариев и журнала - ошибка.
В самом каталоге редактор не говорит о себе: глагол от первого лица или "я", "мы", "мой", "наш" в
литерале - ошибка с подсказкой.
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
CATALOG = 'crates/ui/src/text/'
WORD = re.compile('[А-Яа-яЁё]+')
PRONOUNS = set("""я меня мне мной мною мы нас нам нами мой моя моё мое мои моего моей моему моим
моих моими мою наш наша наше наши нашего нашей нашему нашим наших нашими нашу""".split())
# Окончания глагола в первом лице, у других частей речи редкие; NOUNS - такие существительные.
ENDINGS = ('аю', 'яю', 'лю', 'аюсь', 'яюсь', 'люсь')
NOUNS = set('краю раю чаю сараю случаю обычаю стилю нулю полю рулю рублю королю кораблю'.split())
VERBS = set("""ищу жду пишу гружу загружу строю построю вижу иду беру возьму найду нахожу хожу
прошу могу хочу буду начну попробую посмотрю проверю запущу открою закрою сохраню покажу скажу
кладу веду несу жму получу ищем ждём ждем пишем грузим строим готовим читаем делаем проверяем
сохраняем открываем получаем начинаем можем будем сделаем попробуем посмотрим найдём найдем
загружаем считаем ставим""".split())
# Существительное для идущей работы вместо глагола.
NOUN_FOR = {'ищу': 'Поиск', 'ищем': 'Поиск', 'нахожу': 'Поиск', 'жду': 'Ожидание',
            'пишу': 'Запись', 'гружу': 'Загрузка', 'загружаю': 'Загрузка', 'строю': 'Построение',
            'читаю': 'Чтение', 'готовлю': 'Подготовка', 'считаю': 'Подсчёт',
            'получаю': 'Получение', 'открываю': 'Открытие', 'проверяю': 'Проверка',
            'спрашиваю': 'Запрос', 'устанавливаю': 'Установка', 'ставлю': 'Установка',
            'достаю': 'Получение', 'раскладываю': 'Раскладка', 'ждём': 'Ожидание'}


def first_person(text):
    """(сдвиг, слово) литерала от первого лица."""
    found = []
    for m in WORD.finditer(text):
        word, low = m.group(), m.group().lower()
        if low in PRONOUNS or low in VERBS or (
                len(low) > 3 and low.endswith(ENDINGS) and low not in NOUNS):
            found.append((m.start(), word))
    return found


def hint(word):
    low = word.lower()
    if low in PRONOUNS:
        return 'без "я" и "мы": безлично ("не найдено") или к человеку на "вы"'
    noun = NOUN_FOR.get(low)
    if noun:
        return f'идущая работа - существительным: "{noun}…"'
    return 'идущая работа - существительным ("Поиск…"), итог - безлично ("не удалось открыть")'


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
            if rel.startswith(CATALOG):
                with open(path, encoding='utf-8') as f:
                    for line, text in literals(f.read()):
                        for at, word in first_person(text):
                            at = line + text.count('\n', 0, at)
                            print(f'{rel}:{at}: "{word}" от первого лица: {hint(word)}')
                            found += 1
                continue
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
