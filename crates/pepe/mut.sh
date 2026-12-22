#!/bin/sh
# Мутационное тестирование: mut.sh [--check] [--only <часть имени>] <список>...
# Каждая мутация списка вносится одна в отдельную копию дерева, тесты крейта обязаны покраснеть.
# Печатает итог каждой и незамеченные. Выход: 0 - замечены все, 1 - есть незамеченная, 2 - ошибка
# прогона: без мутаций красно, мутация не наложилась или не собралась.
# --check - только накладываются ли мутации на нынешний код: без копии и сборки.
#
# Список - любой файл mut/*.txt, тема - в первой строке `## ...`:
#   # имя мутации
#   = причина            - эквивалентная: поведение то же, тесты обязаны остаться зелёными
#   @ exec/mod.rs        - файл от src крейта; у мутации их может быть несколько
#    строка              - (пробел) есть и до, и после
#   -строка              - убрана
#   +строка              - добавлена
# Отступы при поиске не важны, место в файле обязано быть одно.
#
# MUT_DIR - копия (по умолчанию target/mut, её target остаётся между прогонами), MUT_CARGO - чем
# звать cargo, MUT_WRAP - команда, через которую идут сборка и тесты каждой мутации,
# MUT_TESTS - фильтры тестов через пробел (незамеченные ими - прогнать всеми),
# MUT_TIMEOUT - предел прогона тестов с мутацией в секундах; по умолчанию - втрое дольше прогона без
# мутаций, который идёт без предела.
exec python3 - "$(dirname "$(readlink -f "$0")")" "$@" <<'PY'
import os, re, shlex, subprocess, sys, time

crate, args = sys.argv[1], sys.argv[2:]
check = args[:1] == ['--check']
if check:
    args = args[1:]
only = None
if args[:1] == ['--only']:
    only, args = args[1], args[2:]
if not args:
    sys.exit('mut.sh [--check] [--only <часть имени>] <список>...')
root = os.path.dirname(os.path.dirname(crate))
copy = os.environ.get('MUT_DIR', os.path.join(root, 'target', 'mut'))
cargo = os.environ.get('MUT_CARGO', 'cargo')
filters = os.environ.get('MUT_TESTS', '').split()
limit = 0
wrap = shlex.split(os.environ.get('MUT_WRAP', ''))
env = dict(os.environ, PEPE_DIR=copy, RUST_TEST_THREADS=os.environ.get('RUST_TEST_THREADS', '2'))
src = os.path.join(crate if check else os.path.join(copy, os.path.relpath(crate, root)), 'src')


def parse(path):
    found = []
    for number, line in enumerate(open(path, encoding='utf-8').read().split('\n'), 1):
        mark, rest = line[:1], line[1:]
        if line.startswith('##'):
            continue
        if mark == '#':
            found.append({'name': rest.strip(), 'same': None, 'edits': []})
        elif mark == '=':
            found[-1]['same'] = rest.strip()
        elif mark == '@':
            found[-1]['edits'].append((rest.strip(), []))
        elif mark in ('-', '+') or line == ' ' or line.strip() and mark == ' ':
            found[-1]['edits'][-1][1].append((mark, rest))
        elif line.strip():
            sys.exit(f'{path}:{number}: не разобрано: {line}')
    return found


def edited(edits):
    """Тексты файлов до и после мутации; ValueError - место не одно."""
    before, after = {}, {}
    for file, lines in edits:
        path = os.path.join(src, file)
        if path not in before:
            if not os.path.exists(path):
                raise ValueError(f'{file}: файла нет')
            before[path] = after[path] = open(path, encoding='utf-8').read()
        rows = after[path].split('\n')
        old = [row.strip() for mark, row in lines if mark != '+']
        new = [row for mark, row in lines if mark != '-']
        stripped = [row.strip() for row in rows]
        at = [i for i in range(len(rows)) if stripped[i:i + len(old)] == old]
        if len(at) != 1 or not old:
            raise ValueError(f'{file}: мест {len(at)}: {old[:1]}')
        rows[at[0]:at[0] + len(old)] = new
        after[path] = '\n'.join(rows)
    return before, after


def write(texts):
    for path, text in texts.items():
        open(path, 'w', encoding='utf-8').write(text)


def tests():
    """('ok' | 'red' | 'build', подробности); `spent` - сколько секунд шли тесты."""
    global spent
    build = subprocess.run(wrap + [cargo, 'test', '-p', 'pepe', '--lib', '--no-run'], cwd=copy,
                           env=env, capture_output=True, text=True)
    binary = re.search(r'Executable .*\((.*)\)', build.stderr)
    if build.returncode or not binary:
        return 'build', '; '.join(re.findall(r'^error.*', build.stderr, re.M)[:3]) or build.stderr[-300:]
    start = time.monotonic()
    run = subprocess.run(wrap + ['timeout', '-k', '10', str(limit), 'nice', '-n', '19',
                                 os.path.join(copy, binary[1]), *filters], cwd=copy,
                         env=env, capture_output=True, text=True)
    spent = time.monotonic() - start
    if run.returncode in (124, 137):
        return 'red', 'зависание'
    red = re.findall(r'^test (\S+) \.\.\. FAILED', run.stdout, re.M)
    if run.returncode == 0:
        return 'ok', ''
    return 'red', f'{len(red)}: ' + ', '.join(red[:3]) if red else f'выход {run.returncode}'


if not check:
    os.makedirs(copy, exist_ok=True)
    # Время файлов - своё: с прежним временем cargo счёл бы свежей сборку с последней мутацией.
    subprocess.run(['rsync', '-a', '--no-times', '--checksum', '--delete', '--exclude', '/target', '--exclude', '/.git',
                    root + '/', copy + '/'], check=True)
    state, what = tests()
    if state != 'ok':
        sys.exit(print('без мутаций:', state, what) or 2)
    limit = int(os.environ.get('MUT_TIMEOUT') or max(60, 3 * spent))
total, missed, same, broken = 0, [], [], []
for path in args:
    for it in parse(path):
        if only and only not in it['name']:
            continue
        total += 1
        try:
            before, after = edited(it['edits'])
        except ValueError as error:
            broken.append(it['name'])
            print(f"{it['name']} | НЕ НАЛОЖИЛАСЬ: {error}", flush=True)
            continue
        if check:
            continue
        try:
            write(after)
            state, what = tests()
        finally:
            write(before)
        if state == 'build':
            broken.append(it['name'])
            verdict = 'НЕ СОБРАЛАСЬ: ' + what
        elif state == 'red':
            verdict = what
            if it['same']:
                broken.append(it['name'])
                verdict = 'НЕ ЭКВИВАЛЕНТНА: ' + what
        elif it['same']:
            same.append(it['name'])
            verdict = 'эквивалентна: ' + it['same']
        else:
            missed.append(it['name'])
            verdict = 'НЕ ЗАМЕЧЕНА'
        print(f"{it['name']} | {verdict}", flush=True)
if check:
    print(f'мутаций {total}, не накладываются {len(broken)}')
    sys.exit(2 if broken else 0)
print(f'внесено {total}, замечено {total - len(missed) - len(same) - len(broken)}, '
      f'эквивалентных {len(same)}, незамеченных {len(missed)}, ошибок {len(broken)}')
for name in missed:
    print('незамечена:', name)
sys.exit(2 if broken else 1 if missed else 0)
PY
