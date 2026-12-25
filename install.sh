#!/bin/sh
# Ставит PepeCode текущему пользователю:
#   install.sh                   последний выпуск: команда `pepe`, ярлык в меню приложений
#   install.sh --archive <файл>  то же из скачанного архива выпуска
#   install.sh --source          сборка из этих исходников: команда `pepe-dev`; `pepe` не трогает
#
# Версия лежит целиком в ~/.local/share/pepe/versions/<номер>, а ~/.local/bin/pepe - ссылка на неё.
#
# Переменные окружения:
#   PEPE_UPDATE_URL - адрес описания версии вместо адреса последнего выпуска
set -eu

fail() {
    echo "PepeCode не установлен: $1" >&2
    exit 1
}

bin=$HOME/.local/bin
data=${XDG_DATA_HOME:-$HOME/.local/share}
latest=${PEPE_UPDATE_URL:-https://github.com/monosniper/pepecode/releases/latest/download/latest.json}
# Открытый ключ выпусков, тот же, что в crates/lib/src/updates/public_key.rs.
release_key=RWSTNTCA9IUJVaDM2O1MLEdhLmHfgsJSVhlRlnk/RHlf1C0Rde5dFQj/

# Ставит ярлык $1 команды $2 со значком $2 из каталога $3 и значки этого каталога.
desktop() {
    mkdir -p "$data/applications"
    for size in 256 512; do
        icons=$data/icons/hicolor/${size}x$size/apps
        mkdir -p "$icons"
        cp "$3/icons/pepe-$size.png" "$icons/$2.png"
    done
    # Меню приложений запускает ярлык без пользовательского PATH, поэтому путь к команде полный.
    sed -e "s|^Exec=pepe|Exec=\"$bin/$2\"|" -e "s|^Icon=pepe|Icon=$2|" "$1" \
        > "$data/applications/$2.desktop"
    # Без этого ярлык может не появиться в "Открыть с помощью". Ошибка не важна: такой программы
    # может не быть в системе.
    update-desktop-database "$data/applications" 2> /dev/null || true
}

# Делает $2 ссылкой на $1. Ссылка заменяется, а не перезаписывается: команда есть всегда.
link() {
    [ ! -e "$2" ] || [ -L "$2" ] || fail "$2 - не ссылка, а чужой файл"
    ln -s "$1" "$2.$$"
    mv -fT "$2.$$" "$2"
}

report() {
    echo "$1"
    case :$PATH: in
        *:"$bin":*) ;;
        *) echo "Каталога $bin нет в PATH: команда по имени найдётся после нового входа в систему." ;;
    esac
}

from_source() {
    cd "$(dirname "$(readlink -f "$0")")"
    PEPE_COMMIT=$(git describe --always --dirty --exclude '*' 2> /dev/null || true)
    export PEPE_COMMIT
    nice -n 15 cargo build --release -j 3 -p pepe
    tools/grammars.py
    mkdir -p "$bin"
    link "$PWD/target/release/pepe" "$bin/pepe-dev"
    ready=$(mktemp)
    # Файлы открывает `pepe`: в "Открыть с помощью" сборки из исходников нет.
    sed -e '/^MimeType=/d' -e 's/^Name=.*/Name=PepeCode dev/' assets/pepe.desktop > "$ready"
    desktop "$ready" pepe-dev assets
    rm -f "$ready"
    report "Собрана и установлена команда pepe-dev"
}

# Умеет ли openssl проверять подписи ed25519: старые версии не умеют.
has_openssl() {
    openssl pkeyutl -help 2>&1 | grep -q -e -rawin
}

# Проверяет подпись minisign $2 файла $1 программой openssl.
verify_with_openssl() {
    # Во второй строке подписи и в ключе - base64 от двух байт вида подписи, восьми байт номера
    # ключа и самих данных: 64 и 32 байта. Подписана сумма BLAKE2b файла.
    sed -n 2p "$2" | base64 -d > "$work/packet" 2> /dev/null &&
        [ "$(wc -c < "$work/packet")" -eq 74 ] &&
        [ "$(head -c 2 "$work/packet")" = ED ] &&
        tail -c 64 "$work/packet" > "$work/signature" &&
        # Перед ключом - заголовок DER открытого ключа ed25519.
        printf '\060\052\060\005\006\003\053\145\160\003\041\000' > "$work/key" &&
        printf '%s' "$release_key" | base64 -d | tail -c 32 >> "$work/key" &&
        openssl dgst -blake2b512 -binary -out "$work/digest" "$1" &&
        openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/key" -rawin \
            -in "$work/digest" -sigfile "$work/signature" > /dev/null 2>&1
}

# Проверяет подпись описания $1. Сумма архива берётся из него же, поэтому подмену архива вместе с
# описанием видно только по подписи: без проверки выпуск не ставится.
check_signature() {
    if ! command -v minisign > /dev/null && ! has_openssl; then
        fail "подпись выпуска не проверить: нужна программа minisign или openssl не старше 3.0"
    fi
    curl -fsSL -o "$1.minisig" "$latest.minisig" || fail "подпись описания не скачана"
    if command -v minisign > /dev/null; then
        minisign -Vqm "$1" -x "$1.minisig" -P "$release_key" > /dev/null
    else
        verify_with_openssl "$1" "$1.minisig"
    fi || fail "подпись описания не сошлась"
}

from_archive() {
    archive=$1
    for program in tar gzip flock; do
        command -v $program > /dev/null || fail "нужна программа $program"
    done
    versions=$data/pepe/versions
    mkdir -p "$versions" "$bin"
    work=$(mktemp -d "$versions/.install.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    if [ -z "$archive" ]; then
        for program in curl sha256sum; do
            command -v $program > /dev/null || fail "нужна программа $program"
        done
        curl -fsSL -o "$work/latest.json" "$latest" ||
            fail "описание последнего выпуска не скачано: нет связи или выпусков ещё нет"
        check_signature "$work/latest.json"
        # Каждое поле описания - на своей строке.
        field() {
            sed -n "s/^[[:space:]]*\"$1\": *\"\{0,1\}\([^\",]*\)\"\{0,1\},\$/\1/p" "$work/latest.json" |
                head -n 1
        }
        address=$(field url)
        [ "$address" ] || fail "описание последнего выпуска не разобрано"
        archive=$work/pepe.tar.gz
        echo "Загрузка версии $(field version)"
        curl -fSL --progress-bar --speed-limit 1000 --speed-time 60 -o "$archive" "$address" ||
            fail "архив не скачан"
        echo "$(field sha256)  $archive" | sha256sum -c --status || fail "контрольная сумма не сошлась"
    fi
    mkdir "$work/new"
    tar -xzf "$archive" -C "$work/new" --strip-components=1 || fail "архив не распакован"
    # Пробный запуск: система может оказаться старее той, для которой версия собрана.
    printed=$("$work/new/pepe" --version) || fail "программа не запустилась на этой системе"
    version=$(echo "$printed" | cut -d ' ' -f 2)
    case $version in
        '' | *[!0-9A-Za-z.-]* | .*) fail "программа не назвала свой номер" ;;
    esac
    # Сброс на диск до переименования: иначе после пропажи питания команда вела бы на пустой файл.
    sync
    target=$versions/$version
    # Тот же замок держит обновление из самой программы. Он пропадает вместе с этим процессом.
    exec 9>> "$versions/.lock"
    flock -w 60 9 || fail "другая установка ещё идёт: подождите и повторите"
    if [ -e "$target" ] && [ "$("$target/pepe" --version 2> /dev/null)" != "$printed" ]; then
        rm -rf "$target"
    fi
    [ -e "$target" ] || mv -T "$work/new" "$target"
    sync
    link "$target/pepe" "$bin/pepe"
    desktop "$target/pepe.desktop" pepe "$target"
    report "Установлена версия $version, команда pepe"
}

usage() {
    echo "запуск: install.sh [--source | --archive <файл>]" >&2
    exit 2
}

case ${1-} in
    --source)
        [ $# = 1 ] || usage
        from_source
        exit
        ;;
    --archive) [ $# = 2 ] || usage ;;
    '') ;;
    *) usage ;;
esac
system=$(uname -s) machine=$(uname -m)
if [ "$system" != Linux ] || [ "$machine" != x86_64 ]; then
    fail "выпуски собираются только для Linux x86_64, а это $system $machine"
fi
from_archive "${2-}"
