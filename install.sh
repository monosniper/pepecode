#!/bin/sh
# Собирает редактор и грамматики подсветки, ставит команду `pepe`, грамматики
# (~/.local/share/pepe/grammars) и ярлык в меню приложений текущего пользователя.
set -e
cd "$(dirname "$0")"
nice -n 15 cargo build --release -j 3 -p pepe
tools/grammars.py
mkdir -p ~/.local/bin ~/.local/share/applications
ln -sf "$PWD/target/release/pepe" ~/.local/bin/pepe
# Меню приложений запускает ярлык без пользовательского PATH: путь к команде полный.
sed "s|^Exec=pepe|Exec=\"$HOME/.local/bin/pepe\"|" assets/pepe.desktop > ~/.local/share/applications/pepe.desktop
# Без этого ярлык может не появиться в "Открыть с помощью"; программы может не быть.
update-desktop-database ~/.local/share/applications 2>/dev/null || true
