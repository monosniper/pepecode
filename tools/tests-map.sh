#!/usr/bin/env bash
# Сверка tools/tests-map.md с тестами обоих редакторов: каждый тест `pepe` есть в таблице,
# каждое имя нового - тест `pepe-next` или запись replay/. Код выхода 1 при дыре.
# Временный: удаляется при переключении вместе со старым редактором.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
map=tools/tests-map.md
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT

list() {
    cargo test -q "$@" -- --list 2>/dev/null | sed -n 's/: test$//p' | sort -u
}

list -p pepe --bin pepe >"$work/main"
list -p pepe-next --lib >"$work/next"
[ -s "$work/main" ] && [ -s "$work/next" ] || {
    echo "списки тестов не собраны" >&2
    exit 1
}

# Строки таблицы: "имя<TAB>ответ", без шапки и черты.
awk -F'|' '/^\|/ && !/^\|[ -]*\|[ -]*\|$/ {
    a = $2; b = $3
    gsub(/^[ \t`]+|[ \t`]+$/, "", a); gsub(/^[ \t]+|[ \t]+$/, "", b)
    if (a != "" && a != "тест main" && a != "файл main") print a "\t" b
}' "$map" >"$work/rows"

holes=0
hole() {
    echo "$1"
    holes=$((holes + 1))
}

cut -f1 "$work/rows" | sort | uniq -d | while read -r name; do
    echo "строка дважды: $name"
done >"$work/twice"
while read -r line; do hole "$line"; done <"$work/twice"

while read -r name; do
    grep -qxF "$name" <(cut -f1 "$work/rows") || hole "нет строки: $name"
done <"$work/main"

while IFS=$'\t' read -r name answer; do
    case "$answer" in
    "переехал в "*)
        crate=${answer#переехал в }
        grep -qx "name = \"$crate\"" crates/*/Cargo.toml || hole "нет крейта: $name -> $crate"
        [[ "$name" == crates/pepe/* ]] || hole "не файл main: $name"
        continue
        ;;
    "не нужен: "?*)
        grep -qxF "$name" "$work/main" || hole "нет теста main: $name"
        continue
        ;;
    esac
    grep -qxF "$name" "$work/main" || hole "нет теста main: $name"
    [ -n "$answer" ] || hole "пустой ответ: $name"
    IFS=',' read -ra names <<<"$answer"
    for new in "${names[@]}"; do
        new=$(echo "$new" | sed 's/^[ `]*//; s/[ `]*$//')
        case "$new" in
        replay/*.txt) [ -f "$new" ] || hole "нет записи: $name -> $new" ;;
        *) grep -qxF "$new" "$work/next" || hole "нет теста нового: $name -> $new" ;;
        esac
    done
done <"$work/rows"

echo "тестов main: $(wc -l <"$work/main"), строк: $(wc -l <"$work/rows"), дыр: $holes"
[ "$holes" -eq 0 ]
