#!/bin/sh
# Вырезает из Symbols Nerd Font Mono иконки, которыми пользуется редактор, в crates/pepe/assets/icons.ttf.
# Нужен fonttools (pyftsubset). Запуск: assets/subset-icons.sh путь/к/SymbolsNerdFontMono-Regular.ttf
set -e
cd "$(dirname "$0")"
# Интерфейс: стрелки, закрытие, точка, папки, файл, шестерёнка, поиск, git, состояния, действия.
UI=EAB6,EAB4,EA76,EA71,EA83,EAF7,EA7B,EB51,EA6D,E725,EA64,EA84,E7EB,EAB2,EA87,EA6C,EA74,EB37,EA7F,EA80,EA81,EA73,EAE1,EA82,EB99,EB2D,EB11,EAC7,EB19,EAEA
# Типы файлов.
FILES=E608,E68B,E60C,E628,E7BA,E60E,E614,E603,EB0F,E609,E6B2,E6A8,E619,E698,E60D,E606,E691,E672,E64D,E627,E61E,E61D,E738,E620,E6A0,E61C,E739,E634,E755,E64E,E67D,E6AA,E659,E64A,E615,E650,E673,E702,E60A,E652
pyftsubset "$1" --unicodes="$UI,$FILES" --output-file=../crates/pepe/assets/icons.ttf --no-hinting --desubroutinize --name-IDs=1,2,4,6
