#!/bin/sh
# Собирает архив выпуска для Linux x86_64: программу, грамматики, ярлык, значки и лицензии.
# Запуск: tools/package.sh <каталог>. Печатает путь архива.
#
# Номер версии берётся из Cargo.toml, коммит - из git: с незакоммиченными правками архив не
# собирается. Грамматики кладёт рядом с программой её сборка, а здесь они проверяются: набор, в котором
# чего-то нет, не выпускается. Нужны cargo, tar, objdump и всё, что нужно tools/grammars.py.
#
# Переменные окружения:
#   MAX_GLIBC - новейшая glibc, которую программе и грамматикам можно требовать, по умолчанию 2.35
set -eu
[ $# = 1 ] || { echo "запуск: tools/package.sh <каталог>" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$(readlink -f "$0")")/.."

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
commit=$(git describe --always --dirty --exclude '*')
case $commit in
    *-dirty)
        echo "есть незакоммиченные правки: версия не собирается" >&2
        exit 1
        ;;
esac

name=pepe-$version-x86_64-linux
directory=$out/$name
rm -rf "$directory"
mkdir -p "$directory"
PEPE_COMMIT=$commit cargo build --release --locked -p pepe >&2
target=$(cargo metadata --format-version 1 --no-deps --locked |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
install -m 755 "$target/release/pepe" "$directory/pepe"
cp -r "$target/release/grammars" "$directory/grammars"
cargo run --release --locked -p pepe-lib --example check_grammars -- "$directory/grammars" >&2
python3 tools/release.py glibc "${MAX_GLIBC:-2.35}" "$directory/pepe" "$directory"/grammars/*.so >&2
printed=$("$directory/pepe" --version)
if [ "$printed" != "pepe $version ($commit)" ]; then
    echo "программа называет себя \"$printed\", а не \"pepe $version ($commit)\"" >&2
    exit 1
fi
cp -r assets/pepe.desktop assets/icons "$directory"
python3 tools/release.py licenses "$directory/licenses" >&2

# Архив одного коммита одинаков при любой сборке: порядок, владелец и время файлов постоянны.
time=$(git log -1 --format=%ct)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$time" \
    -C "$out" -cf - "$name" | gzip -n -9 > "$directory.tar.gz"
rm -rf "$directory"
echo "$directory.tar.gz"
