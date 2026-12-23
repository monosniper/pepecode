#!/bin/sh
# Мутанты cargo-mutants в строках, изменённых относительно ветки main: mutants.sh [параметры cargo mutants]
# Печатает пропущенных: на них не покраснел ни один тест быстрого набора (профиль mutants в
# .config/nextest.toml). Пропущенный - вопрос к автору, а не ошибка: бывает и мутант, который
# поведения не меняет. Нужны cargo-mutants и cargo-nextest.
#
# Код выхода: 0 - пропущенных нет, 1 - есть, 2 - прогон не удался.
#
# Переменные окружения:
#   MUTANTS_BASE  - с чем сравнивать, по умолчанию origin/main
#   MUTANTS_OUT   - каталог отчёта, по умолчанию target/mutants
set -u
cd "$(dirname "$(readlink -f "$0")")/.." || exit 2
base=${MUTANTS_BASE:-origin/main}
out=${MUTANTS_OUT:-target/mutants}
mkdir -p "$out" || exit 2
fork=$(git merge-base "$base" HEAD) || exit 2
git diff "$fork" -- '*.rs' > "$out/branch.diff" || exit 2
if ! [ -s "$out/branch.diff" ]; then
    echo "исходники не изменены"
    exit 0
fi
NEXTEST_PROFILE=mutants cargo mutants --in-diff "$out/branch.diff" --output "$out" "$@"
status=$?
missed=$out/mutants.out/missed.txt
case $status in
    # 2 - есть пропущенные, 3 - есть остановленные по сроку: они замечены.
    0 | 2 | 3) ;;
    *)
        echo "прогон не удался: код $status, журнал - $out/mutants.out/log"
        exit 2
        ;;
esac
if [ -s "$missed" ]; then
    echo "пропущены:"
    cat "$missed"
    exit 1
fi
echo "пропущенных нет"
