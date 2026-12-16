#!/bin/sh
# Поломки: mut.sh [--only <часть имени>] <список>...
# Каждая поломка списка вносится одна в отдельную копию дерева, тесты крейта обязаны покраснеть.
# Печатает итог каждой и незамеченные. Выход: 0 - замечены все, 1 - есть незамеченная, 2 - ошибка
# прогона: без поломок красно, поломка не наложилась или не собралась.
#
# Список - mut/П<N>.txt:
#   # имя поломки
#   = причина            - равноценная: поведение то же, тесты обязаны остаться зелёными
#   @ exec/mod.rs        - файл от src крейта; у поломки их может быть несколько
#    строка              - (пробел) есть и до, и после
#   -строка              - убрана
#   +строка              - добавлена
# Отступы при поиске не важны, место в файле обязано быть одно.
#
# MUT_DIR - копия (её target остаётся между прогонами), MUT_CARGO - чем звать cargo,
# MUT_TESTS - фильтры тестов через пробел (незамеченные ими - прогнать всеми),
# MUT_TIMEOUT - предел одного прогона тестов в секундах.
exec python3 - "$(dirname "$(readlink -f "$0")")" "$@" <<'PY'
import os, re, subprocess, sys

crate, args = sys.argv[1], sys.argv[2:]
only = None
if args[:1] == ['--only']:
    only, args = args[1], args[2:]
if not args:
    sys.exit('mut.sh [--only <часть имени>] <список>...')
root = os.path.dirname(os.path.dirname(crate))
home = os.path.expanduser('~/claude-work')
copy = os.environ.get('MUT_DIR', home + '/pepe-wt/.mut')
cargo = os.environ.get('MUT_CARGO', 'cargo')
filters = os.environ.get('MUT_TESTS', '').split()
limit = int(os.environ.get('MUT_TIMEOUT', '180'))
env = dict(os.environ, PEPE_DIR=copy, RUST_TEST_THREADS=os.environ.get('RUST_TEST_THREADS', '2'))
src = os.path.join(copy, os.path.relpath(crate, root), 'src')


def parse(path):
    found = []
    for number, line in enumerate(open(path, encoding='utf-8').read().split('\n'), 1):
        mark, rest = line[:1], line[1:]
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


def apply(edits):
    """Прежние тексты файлов; ValueError - место не одно."""
    before = {}
    try:
        for file, lines in edits:
            path = os.path.join(src, file)
            text = open(path, encoding='utf-8').read()
            before.setdefault(path, text)
            rows = text.split('\n')
            old = [row.strip() for mark, row in lines if mark != '+']
            new = [row for mark, row in lines if mark != '-']
            stripped = [row.strip() for row in rows]
            at = [i for i in range(len(rows)) if stripped[i:i + len(old)] == old]
            if len(at) != 1 or not old:
                raise ValueError(f'{file}: мест {len(at)}: {old[:1]}')
            rows[at[0]:at[0] + len(old)] = new
            open(path, 'w', encoding='utf-8').write('\n'.join(rows))
    except ValueError:
        restore(before)
        raise
    return before


def restore(before):
    for path, text in before.items():
        open(path, 'w', encoding='utf-8').write(text)


def tests():
    """('ok' | 'red' | 'build', подробности)."""
    build = subprocess.run([cargo, 'test', '-p', 'pepe-next', '--lib', '--no-run'], cwd=copy,
                           env=env, capture_output=True, text=True)
    binary = re.search(r'Executable .*\((.*)\)', build.stderr)
    if build.returncode or not binary:
        return 'build', '; '.join(re.findall(r'^error.*', build.stderr, re.M)[:3]) or build.stderr[-300:]
    try:
        run = subprocess.run(['nice', '-n', '19', os.path.join(copy, binary[1]), *filters], cwd=copy,
                             env=env, capture_output=True, text=True, timeout=limit)
    except subprocess.TimeoutExpired:
        return 'red', 'зависание'
    red = re.findall(r'^test (\S+) \.\.\. FAILED', run.stdout, re.M)
    if run.returncode == 0:
        return 'ok', ''
    return 'red', f'{len(red)}: ' + ', '.join(red[:3]) if red else f'выход {run.returncode}'


os.makedirs(copy, exist_ok=True)
# Время файлов - своё: с прежним временем cargo счёл бы свежей сборку с последней поломкой.
subprocess.run(['rsync', '-a', '--no-times', '--checksum', '--delete', '--exclude', '/target', '--exclude', '/.git',
                root + '/', copy + '/'], check=True)
state, what = tests()
if state != 'ok':
    sys.exit(print('без поломок:', state, what) or 2)
total, missed, same, broken = 0, [], [], []
for path in args:
    for it in parse(path):
        if only and only not in it['name']:
            continue
        total += 1
        try:
            before = apply(it['edits'])
        except ValueError as error:
            broken.append(it['name'])
            print(f"{it['name']} | НЕ НАЛОЖИЛАСЬ: {error}", flush=True)
            continue
        try:
            state, what = tests()
        finally:
            restore(before)
        if state == 'build':
            broken.append(it['name'])
            verdict = 'НЕ СОБРАЛАСЬ: ' + what
        elif state == 'red':
            verdict = what
            if it['same']:
                broken.append(it['name'])
                verdict = 'НЕ РАВНОЦЕННА: ' + what
        elif it['same']:
            same.append(it['name'])
            verdict = 'равноценна: ' + it['same']
        else:
            missed.append(it['name'])
            verdict = 'НЕ ЗАМЕЧЕНА'
        print(f"{it['name']} | {verdict}", flush=True)
print(f'внесено {total}, замечено {total - len(missed) - len(same) - len(broken)}, '
      f'равноценных {len(same)}, незамеченных {len(missed)}, ошибок {len(broken)}')
for name in missed:
    print('незамечена:', name)
sys.exit(2 if broken else 1 if missed else 0)
PY
