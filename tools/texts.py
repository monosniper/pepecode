#!/usr/bin/env python3
"""Проверяет, что все тексты интерфейса лежат в каталоге crates/ui/src/text/. Кириллица в строковом
литерале .rs вне этого каталога - ошибка, если это не тест, не комментарий и не журнал.
В самом каталоге проверяет, что редактор не говорит о себе: глагол от первого лица или "я", "мы",
"мой", "наш" в русском литерале, "I", "we", "my", "our" в английском - ошибка с подсказкой. Ещё в
английских текстах (en/) не должно быть кириллицы, а в русских (ru/) - латиницы вместо русских слов.
Запуск: texts.py <каталог>. Печатает "файл:строка: литерал"; если что-то нашлось, код выхода 1."""
import os
import re
import sys

CYRILLIC = re.compile('[А-Яа-яЁё]')
# Вызовы, тексты которых попадают не в интерфейс, а в журнал pepe.log и в трассу: log!,
# debug_log!, имена потоков, сообщения паник.
JOURNAL_CALL = re.compile(r'(log!|debug_log!|panic!|unreachable!|assert!|assert_eq!|assert_ne!|debug_assert!|expect|spawn)\(')
# Имена потоков и сроков в постоянных `..._THREAD` и `..._DEADLINE` тоже видны только в журнале.
JOURNAL_CONSTANT = re.compile(r'const \w*_(THREAD|DEADLINE): &str = "[^"]*";')
# Пометки кода, который не входит в обычную сборку. Вторая стоит в pepe-lib у помощников, которые
# нужны и тестам pepe, третья - у замеров окном без дисплея (`pepe --measure`).
TEST_MARKERS = ('#[cfg(test)]', '#[cfg(feature = "tests")]', '#[cfg(all(feature = "measure", not(test)))]')
TEST_MODULE = re.compile(
    r'#\[cfg\((?:test|feature = "tests")\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod (\w+);')
# Здесь кириллица разрешена: каталог текстов, сборочные сценарии, инструмент замеров (feature
# measure) и проверка архива выпуска.
SKIPPED_PATHS = ('crates/ui/src/text/', 'crates/ui/build.rs', 'crates/lib/build.rs',
                 'crates/lib/examples/', 'crates/ui/src/measure.rs',
                 'crates/pepe/src/measure/')
TEXTS_PATH = 'crates/ui/src/text/'
RUSSIAN_PATH, ENGLISH_PATH = TEXTS_PATH + 'ru/', TEXTS_PATH + 'en/'
ANY_TEXT = re.compile('')
WORD = re.compile('[А-Яа-яЁё]+')
PRONOUNS = set("""я меня мне мной мною мы нас нам нами мой моя моё мое мои моего моей моему моим
моих моими мою наш наша наше наши нашего нашей нашему нашим наших нашими нашу""".split())
# Окончания глаголов в первом лице. У других частей речи они редкие; NOUNS - существительные с
# такими окончаниями.
FIRST_PERSON_ENDINGS = ('аю', 'яю', 'лю', 'аюсь', 'яюсь', 'люсь')
NOUNS = set('краю раю чаю сараю случаю обычаю стилю нулю полю рулю рублю королю кораблю'.split())
VERBS = set("""ищу жду пишу гружу загружу строю построю вижу иду беру возьму найду нахожу хожу
прошу могу хочу буду начну попробую посмотрю проверю запущу открою закрою сохраню покажу скажу
кладу веду несу жму получу ищем ждём ждем пишем грузим строим готовим читаем делаем проверяем
сохраняем открываем получаем начинаем можем будем сделаем попробуем посмотрим найдём найдем
загружаем считаем ставим""".split())
# Каким существительным назвать идущую работу вместо глагола.
NOUN_FOR = {'ищу': 'Поиск', 'ищем': 'Поиск', 'нахожу': 'Поиск', 'жду': 'Ожидание',
            'пишу': 'Запись', 'гружу': 'Загрузка', 'загружаю': 'Загрузка', 'строю': 'Построение',
            'читаю': 'Чтение', 'готовлю': 'Подготовка', 'считаю': 'Подсчёт',
            'получаю': 'Получение', 'открываю': 'Открытие', 'проверяю': 'Проверка',
            'спрашиваю': 'Запрос', 'устанавливаю': 'Установка', 'ставлю': 'Установка',
            'достаю': 'Получение', 'раскладываю': 'Раскладка', 'ждём': 'Ожидание'}

ENGLISH_FIRST_PERSON = re.compile(
    r"\b(?:I'(?:m|ll|ve|d)|I|we'(?:re|ll|ve|d)|we|let's|me|us|my|mine|our|ours|myself|ourselves)\b",
    re.IGNORECASE)
# Латиница, у которой в русском тексте нет замены: названия, клавиши, программы, значения настроек.
LATIN_NAMES = set("""ABI GIF Git GitHub GitLab HEAD HOME JPEG JavaScript Linux MR OLED PATH PDF PNG
PepeCode RAR SSH SVG SesLoTe TTL TypeScript Wayland Alt Ctrl Delete Enter Esc Super bzip curl
ffmpeg git npm cargo rustup package download component pdf pepe rar sh sha so tar xz zstd use origin
merge pull request branch width height viewBox auto tab changed project check on off system ru en
stash pop checkout gh rebase am LFS lfs Onest vendor gitignore inc""".split())
# Куски литерала, которые не слова: подстановки, экранирование, пути, ключи программ, код.
CODE_PIECE = re.compile(r'\{[^}]*\}|\\.|\S*\w[._/@$:=-]+[A-Za-z0-9*]\S*|\S*[$#]\S*|\w+::|--?\w+')
SHELL_COMMAND = re.compile(r'(?:sudo|mkdir|npm install|cargo install|rustup) ')
LATIN_WORD = re.compile('[A-Za-z]{2,}')
MIXED_WORD = re.compile('[A-Za-z]+[А-Яа-яЁё]|[А-Яа-яЁё]+[A-Za-z]')


def without_code(text):
    """Литерал, в котором вместо кусков кода пробелы: сдвиги слов прежние."""
    return CODE_PIECE.sub(lambda piece: ' ' * len(piece.group()), text)


def latin_words(text):
    """Латинские слова русского литерала: (сдвиг в тексте, слово). Литерал из многих строк - образец
    файла или справка: в нём проверяются только слова из букв обоих алфавитов."""
    if SHELL_COMMAND.match(text):
        return []
    words = without_code(text)
    found_words = [(match.start(), match.group()) for match in MIXED_WORD.finditer(words)]
    if text.count('\n') < 2:
        found_words += [(match.start(), match.group()) for match in LATIN_WORD.finditer(words)
                        if match.group() not in LATIN_NAMES]
    return found_words


def text_problems(relative_path, text):
    """Ошибки литерала каталога текстов: (сдвиг в тексте, описание)."""
    problems = [(offset, f'"{word}" от первого лица: {hint(word)}') for offset, word in first_person(text)]
    if relative_path.startswith(ENGLISH_PATH):
        problems += [(match.start(), f'"{match.group()}": кириллица в английском тексте')
                     for match in WORD.finditer(text)]
        problems += [(match.start(), f'"{match.group()}" от первого лица: идущая работа - "Searching…", '
                                     'итог - безлично ("Not found")')
                     for match in ENGLISH_FIRST_PERSON.finditer(without_code(text))]
    elif relative_path.startswith(RUSSIAN_PATH):
        problems += [(offset, f'"{word}": латиница в русском тексте; название - в LATIN_NAMES')
                     for offset, word in latin_words(text)]
    return problems


def first_person(text):
    """Слова литерала, сказанные от первого лица: (сдвиг в тексте, слово)."""
    first_person_words = []
    for match in WORD.finditer(text):
        word, lowercase = match.group(), match.group().lower()
        if lowercase in PRONOUNS or lowercase in VERBS or (
                len(lowercase) > 3 and lowercase.endswith(FIRST_PERSON_ENDINGS) and lowercase not in NOUNS):
            first_person_words.append((match.start(), word))
    return first_person_words


def hint(word):
    lowercase = word.lower()
    if lowercase in PRONOUNS:
        return 'без "я" и "мы": безлично ("не найдено") или к человеку на "вы"'
    noun = NOUN_FOR.get(lowercase)
    if noun:
        return f'идущая работа - существительным: "{noun}…"'
    return 'идущая работа - существительным ("Поиск…"), итог - безлично ("не удалось открыть")'


def find_literals(source, pattern=CYRILLIC):
    """Литералы, в которых есть `pattern`, вне тестов, комментариев и журнала: (строка, литерал)."""
    index, length, line = 0, len(source), 1
    depth = 0          # глубина скобок {}()[]
    skipped_depth = None  # на этой глубине кончается пропускаемый элемент
    is_test_pending = False
    journal_depth = None
    found_literals = []
    while index < length:
        char = source[index]
        if char == '\n':
            line += 1
            index += 1
            continue
        if source.startswith('//', index):
            end = source.find('\n', index)
            index = length if end < 0 else end
            continue
        if source.startswith('/*', index):
            end = source.find('*/', index)
            end = length if end < 0 else end + 2
            line += source.count('\n', index, end)
            index = end
            continue
        test_marker = next((mark for mark in TEST_MARKERS if source.startswith(mark, index)), None)
        if test_marker:
            if skipped_depth is None:
                is_test_pending = True
            index += len(test_marker)
            continue
        match = re.compile(r'b?r(#*)"').match(source, index)
        if match and (index == 0 or not (source[index - 1].isalnum() or source[index - 1] == '_')):
            closing_quote = '"' + match.group(1)
            end = source.find(closing_quote, match.end())
            literal = source[match.end():end]
            if skipped_depth is None and journal_depth is None and not is_test_pending and pattern.search(literal):
                found_literals.append((line, literal))
            line += literal.count('\n')
            index = end + len(closing_quote)
            continue
        if char == '"':
            end = index + 1
            while source[end] != '"':
                end += 2 if source[end] == '\\' else 1
            literal = source[index + 1:end]
            if skipped_depth is None and journal_depth is None and not is_test_pending and pattern.search(literal):
                found_literals.append((line, literal))
            line += literal.count('\n')
            index = end + 1
            continue
        if char == "'":
            match = re.compile(r"'(\\.[^']*|[^\\'])'").match(source, index)
            if match:
                index = match.end()
                continue
            index += 1
            continue
        match = JOURNAL_CALL.match(source, index)
        if match and (index == 0 or not (source[index - 1].isalnum() or source[index - 1] == '_')):
            if journal_depth is None:
                journal_depth = depth
            depth += 1
            index = match.end()
            continue
        if char in '{([':
            if is_test_pending and char == '{':
                is_test_pending = False
                skipped_depth = depth
            depth += 1
        elif char in '})]':
            depth -= 1
            if skipped_depth is not None and depth == skipped_depth and char == '}':
                skipped_depth = None
            if journal_depth is not None and depth == journal_depth:
                journal_depth = None
        elif char == ';' and is_test_pending and depth >= 0:
            is_test_pending = False
        index += 1
    return found_literals


def test_modules(root):
    """Пути модулей, подключённых под `#[cfg(test)] mod имя;`: в них весь код - тесты. У каталога
    такого модуля в конце стоит `/`."""
    test_paths = set()
    for directory, _, files in os.walk(os.path.join(root, 'crates')):
        for name in files:
            if not name.endswith('.rs'):
                continue
            path = os.path.join(directory, name)
            stem = name[:-3]
            module_directory = directory if stem in ('mod', 'lib', 'main') else os.path.join(directory, stem)
            with open(path, encoding='utf-8') as file:
                for match in TEST_MODULE.finditer(file.read()):
                    test_paths.add(os.path.join(module_directory, match.group(1) + '.rs'))
                    test_paths.add(os.path.join(module_directory, match.group(1), 'mod.rs'))
                    test_paths.add(os.path.join(module_directory, match.group(1), ''))
    return test_paths


def main():
    root = sys.argv[1]
    finding_count = 0
    test_paths = test_modules(root)
    for directory, _, files in os.walk(os.path.join(root, 'crates')):
        for name in sorted(files):
            if not name.endswith('.rs'):
                continue
            path = os.path.join(directory, name)
            relative_path = os.path.relpath(path, root)
            if relative_path.startswith(TEXTS_PATH):
                with open(path, encoding='utf-8') as file:
                    for line, text in find_literals(file.read(), ANY_TEXT):
                        for offset, problem in text_problems(relative_path, text):
                            word_line = line + text.count('\n', 0, offset)
                            print(f'{relative_path}:{word_line}: {problem}')
                            finding_count += 1
                continue
            is_in_test_directory = any(
                path.startswith(test_path) for test_path in test_paths if test_path.endswith(os.sep))
            if relative_path.startswith(SKIPPED_PATHS) or path in test_paths or is_in_test_directory:
                continue
            with open(path, encoding='utf-8') as file:
                source = JOURNAL_CONSTANT.sub(
                    lambda match: re.sub(r'[^\n]', ' ', match.group()), file.read())
                for line, text in find_literals(source):
                    print(f'{relative_path}:{line}: "{text.replace(chr(10), chr(92) + "n")}"')
                    finding_count += 1
    sys.exit(1 if finding_count else 0)


if __name__ == '__main__':
    main()
