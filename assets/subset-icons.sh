#!/bin/sh
# Вырезает из Symbols Nerd Font Mono иконки, которыми пользуется редактор, в crates/pepe/assets/icons.ttf.
# Нужен fonttools (pyftsubset). Запуск: assets/subset-icons.sh путь/к/SymbolsNerdFontMono-Regular.ttf
set -e
cd "$(dirname "$0")"
# Интерфейс: стрелки раскрытия, папки, файл, плюс, ошибка, предупреждение,
# стрелки реализаций, ветка, поиск, стрелки вверх и вниз, крест, фильтр (пустой и включённый),
# сведения, внешняя ссылка, минус, вписать, архив, двоичный файл, медиа, галочка.
UI=EAB6,EAB4,EA83,EAF7,EA7B,EA60,EA87,EA6C,EA9D,EAA0,F418,EA6D,EAA1,EA9A,EA76,EAF1,EBCE,EA74,EB14,EB3B,EB4C,EA98,EAE8,EAEA,EAB2
# Типы файлов.
FILES=E608,E68B,E60C,E628,E7BA,E60E,E614,E603,EB0F,E609,E6B2,E6A8,E619,E698,E60D,E606,E691,E672,E64D,E627,E61E,E61D,E738,E620,E6A0,E61C,E739,E634,E755,E64E,E67D,E6AA,E659,E64A,E615,E650,E673,E702,E60A,E652
pyftsubset "$1" --unicodes="$UI,$FILES" --output-file=../crates/pepe/assets/icons.ttf --no-hinting --desubroutinize --name-IDs=1,2,4,6
