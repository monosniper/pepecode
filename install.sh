#!/bin/sh
# Собирает редактор и грамматики подсветки и ставит их текущему пользователю: команду `pepe`,
# грамматики (~/.local/share/pepe/grammars) и ярлык в меню приложений.
set -e
cd "$(dirname "$0")"
nice -n 15 cargo build --release -j 3 -p pepe
tools/grammars.py
mkdir -p ~/.local/bin ~/.local/share/applications
ln -sf "$PWD/target/release/pepe" ~/.local/bin/pepe
# Меню приложений запускает ярлык без пользовательского PATH, поэтому путь к команде полный.
sed "s|^Exec=pepe|Exec=\"$HOME/.local/bin/pepe\"|" assets/pepe.desktop > ~/.local/share/applications/pepe.desktop
# Без этого ярлык может не появиться в "Открыть с помощью". Ошибка не важна: такой программы может
# не быть в системе.
update-desktop-database ~/.local/share/applications 2>/dev/null || true
