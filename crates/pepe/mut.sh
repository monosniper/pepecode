#!/bin/sh
# Мутационное тестирование: mut.sh [--check] [--only <часть имени>] <список>...
# Вносит мутации списка по одной в отдельную копию дерева: на каждой тесты крейта обязаны покраснеть,
# а если она меняет pepe-lib - тесты pepe-lib или pepe.
# Печатает итог каждой мутации и в конце незамеченные. Код выхода: 0 - замечены все, 1 - есть
# незамеченная, 2 - ошибка прогона: тесты красны и без мутаций, мутация не наложилась или не
# собралась.
# С --check только проверяет, накладываются ли мутации на нынешний код: без копии и сборки.
#
# Список - любой файл mut/*.txt; его первая строка `## ...` называет тему:
#   # имя мутации
#   = причина            - эквивалентная: поведение не меняется, тесты обязаны остаться зелёными
#   @ exec/mod.rs        - файл, путь от src крейта; у мутации их может быть несколько
#    строка              - (пробел) не меняется, нужна, чтобы найти место
#   -строка              - убирается
#   +строка              - добавляется
# Отступы при поиске места не важны, но в файле оно обязано быть одно.
#
# Переменные окружения:
#   MUT_DIR      - каталог копии, по умолчанию target/mut; её target остаётся между прогонами
#   MUT_CARGO    - команда вместо cargo
#   MUT_WRAP     - команда, через которую запускаются сборка и тесты каждой мутации
#   MUT_TESTS    - фильтры тестов через пробел; незамеченные с ними мутации надо прогнать без них
#   MUT_TIMEOUT  - предел прогона тестов с мутацией в секундах; по умолчанию втрое дольше прогона
#                  без мутаций, у которого предела нет
exec python3 - "$(dirname "$(readlink -f "$0")")" "$@" <<'PY'
import os, re, shlex, subprocess, sys, time

crate_directory, arguments = sys.argv[1], sys.argv[2:]
check_only = arguments[:1] == ['--check']
if check_only:
    arguments = arguments[1:]
name_filter = None
if arguments[:1] == ['--only']:
    name_filter, arguments = arguments[1], arguments[2:]
if not arguments:
    sys.exit('mut.sh [--check] [--only <часть имени>] <список>...')
repository = os.path.dirname(os.path.dirname(crate_directory))
copy_directory = os.environ.get('MUT_DIR', os.path.join(repository, 'target', 'mut'))
cargo_command = os.environ.get('MUT_CARGO', 'cargo')
test_filters = os.environ.get('MUT_TESTS', '').split()
timeouts, test_seconds = {}, {}
wrapper = shlex.split(os.environ.get('MUT_WRAP', ''))
environment = dict(os.environ, PEPE_DIR=copy_directory,
                   RUST_TEST_THREADS=os.environ.get('RUST_TEST_THREADS', '2'))
copied_crate = os.path.join(copy_directory, os.path.relpath(crate_directory, repository))
source_directory = os.path.join(crate_directory if check_only else copied_crate, 'src')


def parse_list(path):
    mutations = []
    for number, line in enumerate(open(path, encoding='utf-8').read().split('\n'), 1):
        sign, text = line[:1], line[1:]
        if line.startswith('##'):
            continue
        if sign == '#':
            mutations.append({'name': text.strip(), 'equivalence': None, 'edits': []})
        elif sign == '=':
            mutations[-1]['equivalence'] = text.strip()
        elif sign == '@':
            mutations[-1]['edits'].append((text.strip(), []))
        elif sign in ('-', '+') or line == ' ' or line.strip() and sign == ' ':
            mutations[-1]['edits'][-1][1].append((sign, text))
        elif line.strip():
            sys.exit(f'{path}:{number}: не разобрано: {line}')
    return mutations


def apply_edits(edits):
    """Тексты файлов до и после мутации. ValueError - место мутации не нашлось или оно не одно."""
    original_texts, mutated_texts = {}, {}
    for file, lines in edits:
        path = os.path.join(source_directory, file)
        if path not in original_texts:
            if not os.path.exists(path):
                raise ValueError(f'{file}: файла нет')
            original_texts[path] = mutated_texts[path] = open(path, encoding='utf-8').read()
        rows = mutated_texts[path].split('\n')
        old_rows = [row.strip() for sign, row in lines if sign != '+']
        new_rows = [row for sign, row in lines if sign != '-']
        stripped = [row.strip() for row in rows]
        positions = [index for index in range(len(rows))
                     if stripped[index:index + len(old_rows)] == old_rows]
        if len(positions) != 1 or not old_rows:
            raise ValueError(f'{file}: мест {len(positions)}: {old_rows[:1]}')
        rows[positions[0]:positions[0] + len(old_rows)] = new_rows
        mutated_texts[path] = '\n'.join(rows)
    return original_texts, mutated_texts


def write_texts(texts):
    for path, text in texts.items():
        open(path, 'w', encoding='utf-8').write(text)


def run_tests(packages):
    """Собирает копию и прогоняет тесты крейтов по очереди: ('ok' | 'red' | 'build', подробности).

    `red` - есть упавшие, `build` - не собралось. Время тестов остаётся в `test_seconds`."""
    for package in packages:
        outcome, details = run_package_tests(package)
        if outcome != 'ok':
            break
    return outcome, details


def run_package_tests(package):
    build = subprocess.run(wrapper + [cargo_command, 'test', '-p', package, '--lib', '--no-run'],
                           cwd=copy_directory, env=environment, capture_output=True, text=True)
    binary = re.search(r'Executable .*\((.*)\)', build.stderr)
    if build.returncode or not binary:
        return 'build', '; '.join(re.findall(r'^error.*', build.stderr, re.M)[:3]) or build.stderr[-300:]
    timeout = timeouts.get(package, 0)
    start = time.monotonic()
    run = subprocess.run(wrapper + ['timeout', '-k', '10', str(timeout), 'nice', '-n', '19',
                                 os.path.join(copy_directory, binary[1]), *test_filters], cwd=copy_directory,
                         env=environment, capture_output=True, text=True)
    test_seconds[package] = time.monotonic() - start
    if run.returncode in (124, 137):
        return 'red', 'зависание'
    failed_tests = re.findall(r'^test (\S+) \.\.\. FAILED', run.stdout, re.M)
    if run.returncode == 0:
        return 'ok', ''
    if failed_tests:
        return 'red', f'{len(failed_tests)}: ' + ', '.join(failed_tests[:3])
    return 'red', f'выход {run.returncode}'


if not check_only:
    os.makedirs(copy_directory, exist_ok=True)
    # Времена файлов не копируются: по прежнему времени cargo счёл бы свежей сборку с последней
    # мутацией.
    subprocess.run(['rsync', '-a', '--no-times', '--checksum', '--delete', '--exclude', '/target', '--exclude', '/.git',
                    repository + '/', copy_directory + '/'], check=True)
    outcome, details = run_tests(['pepe-lib', 'pepe'])
    if outcome != 'ok':
        sys.exit(print('без мутаций:', outcome, details) or 2)
    timeouts = {package: int(os.environ.get('MUT_TIMEOUT') or max(60, 3 * seconds))
                for package, seconds in test_seconds.items()}
total, unnoticed, equivalent, broken = 0, [], [], []
for path in arguments:
    for mutation in parse_list(path):
        if name_filter and name_filter not in mutation['name']:
            continue
        total += 1
        try:
            original_texts, mutated_texts = apply_edits(mutation['edits'])
        except ValueError as error:
            broken.append(mutation['name'])
            print(f"{mutation['name']} | НЕ НАЛОЖИЛАСЬ: {error}", flush=True)
            continue
        if check_only:
            continue
        try:
            write_texts(mutated_texts)
            is_in_lib = any(file.startswith('../../lib/') for file, _ in mutation['edits'])
            outcome, details = run_tests(['pepe-lib', 'pepe'] if is_in_lib else ['pepe'])
        finally:
            write_texts(original_texts)
        if outcome == 'build':
            broken.append(mutation['name'])
            verdict = 'НЕ СОБРАЛАСЬ: ' + details
        elif outcome == 'red':
            verdict = details
            if mutation['equivalence']:
                broken.append(mutation['name'])
                verdict = 'НЕ ЭКВИВАЛЕНТНА: ' + details
        elif mutation['equivalence']:
            equivalent.append(mutation['name'])
            verdict = 'эквивалентна: ' + mutation['equivalence']
        else:
            unnoticed.append(mutation['name'])
            verdict = 'НЕ ЗАМЕЧЕНА'
        print(f"{mutation['name']} | {verdict}", flush=True)
if check_only:
    print(f'мутаций {total}, не накладываются {len(broken)}')
    sys.exit(2 if broken else 0)
print(f'внесено {total}, замечено {total - len(unnoticed) - len(equivalent) - len(broken)}, '
      f'эквивалентных {len(equivalent)}, незамеченных {len(unnoticed)}, ошибок {len(broken)}')
for name in unnoticed:
    print('незамечена:', name)
sys.exit(2 if broken else 1 if unnoticed else 0)
PY
