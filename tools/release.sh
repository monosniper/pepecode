#!/bin/sh
# Открывает выпуск, черновик которого собрал .github/workflows/release.yml на метку версии:
#   tools/release.sh [--check]
# С --check делает только проверки: ничего не подписывает и не меняет на GitHub.
#
# Порядок:
#   1. номер в Cargo.toml, раздел CHANGELOG.md и метка v<номер> сходятся, метка на GitHub стоит на
#      том же коммите, номер выше последнего выпущенного;
#   2. архив из черновика собран на GitHub рабочим процессом выпуска из этого коммита;
#   3. программа из архива называет этот номер и этот коммит;
#   4. описание latest.json собрано, подписано и проверено ключом, вшитым в редактор;
#   5. описание приложено, выпуск открыт и стал последним;
#   6. по постоянному адресу отдаётся то же описание.
#
# Нужны git, gh, curl, tar, python3 и minisign. Секретный ключ - вне репозитория.
#
# Переменные окружения:
#   PEPE_RELEASE_KEY - файл секретного ключа, по умолчанию ~/.config/pepe-release/minisign.key
set -eu
cd "$(dirname "$(readlink -f "$0")")/.."
check_only=
case ${1-} in
    '') ;;
    --check) check_only=1 ;;
    *) echo "запуск: tools/release.sh [--check]" >&2; exit 2 ;;
esac

repository=monosniper/pepecode
workflow=$repository/.github/workflows/release.yml
latest=https://github.com/$repository/releases/latest/download/latest.json
key=${PEPE_RELEASE_KEY:-$HOME/.config/pepe-release/minisign.key}

fail() {
    echo "выпуска нет: $1" >&2
    exit 1
}
step() { echo "- $1"; }

for program in git gh curl tar python3 minisign; do
    command -v $program > /dev/null || fail "не найдена программа $program"
done
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
tag=v$version
step "версия $version"
commit=$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}") || fail "нет метки $tag"
# Всё, что касается версии, берётся из помеченного коммита, а не из рабочего каталога.
git show "$commit:Cargo.toml" | grep -qxF "version = \"$version\"" ||
    fail "у коммита метки $tag в Cargo.toml другой номер"
git show "$commit:CHANGELOG.md" > "$work/CHANGELOG.md"
python3 tools/release.py changes "$version" "$work/CHANGELOG.md" > "$work/notes.md" ||
    fail "список изменений не готов"
remote=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -n 1 | cut -f 1)
[ "$remote" = "$commit" ] || fail "метка $tag на GitHub стоит на \"$remote\", а не на $commit"
if ! previous=$(gh release view --repo "$repository" --json tagName --jq .tagName 2> "$work/error"); then
    grep -qi 'not found' "$work/error" || fail "последний выпуск не прочитан: $(cat "$work/error")"
    previous=
fi
python3 tools/release.py newer "$version" "${previous#v}" || fail "номер занят или ниже"
is_draft=$(gh release view "$tag" --repo "$repository" --json isDraft --jq .isDraft) ||
    fail "нет черновика $tag: сборка не кончилась или не удалась"
[ "$is_draft" = true ] || fail "$tag уже открыт"

name=pepe-$version-x86_64-linux
archive=$name.tar.gz
step "архив из черновика"
gh release download "$tag" --repo "$repository" --pattern "$archive" --dir "$work"
step "происхождение архива"
gh attestation verify "$work/$archive" --repo "$repository" --source-digest "$commit" \
    --source-ref "refs/tags/$tag" --signer-workflow "$workflow" --deny-self-hosted-runners \
    > /dev/null || fail "архив собран не из $commit или не процессом выпуска"
tar -xzf "$work/$archive" -C "$work"
printed=$("$work/$name/pepe" --version)
# Сокращённый хеш бывает разной длины: сверяется начало.
short=$(echo "$printed" | sed -n 's/^.*(\([0-9a-f]\{7,\}\))$/\1/p')
[ "$short" ] && [ "$printed" = "pepe $version ($short)" ] && [ "${commit#"$short"}" != "$commit" ] ||
    fail "программа называет себя \"$printed\", а нужны версия $version и коммит $commit"

step "описание версии"
address=https://github.com/$repository/releases/download/$tag/$archive
python3 tools/release.py describe "$version" "$work/$archive" "$address" "$work/CHANGELOG.md" \
    > "$work/latest.json" || fail "описание не собрано"
# Открытый ключ - из помеченного коммита: им подпись проверит выпущенный редактор.
public=$(git show "$commit:crates/lib/src/updates/public_key.rs" |
    sed -n 's/^pub const PUBLIC_KEY: &str = "\(.*\)";$/\1/p')
[ -n "$public" ] || fail "открытый ключ выпусков не вписан в crates/lib/src/updates/public_key.rs"
if [ "$check_only" ]; then
    step "проверено, выпуск не открыт"
    exit 0
fi
[ -f "$key" ] || fail "нет секретного ключа $key"
minisign -S -s "$key" -m "$work/latest.json" -t "pepe $version"
minisign -V -q -P "$public" -m "$work/latest.json" ||
    fail "подпись не сходится с открытым ключом редактора"

step "открытие выпуска"
gh release upload "$tag" "$work/latest.json" "$work/latest.json.minisig" \
    --repo "$repository" --clobber
gh release edit "$tag" --repo "$repository" --title "$version" --notes-file "$work/notes.md" \
    --draft=false --prerelease=false --latest

# GitHub отдаёт новый файл по постоянному адресу не сразу.
step "проверка постоянного адреса"
for _ in 1 2 3 4 5 6 7 8 9 10; do
    if curl -sfL -o "$work/published.json" "$latest" &&
        cmp -s "$work/latest.json" "$work/published.json"; then
        echo "$version выпущена"
        exit 0
    fi
    sleep "${PEPE_RELEASE_PAUSE:-6}"
done
echo "выпуск открыт, но по адресу $latest - другое описание" >&2
exit 1
