#!/usr/bin/env python3
"""Помощник сборки и выпуска версии: tools/package.sh и tools/release.sh.

  release.py newer <номер> <прежний>          новее ли номер прежнего; прежний пустой - новее
  release.py changes <номер> <CHANGELOG.md>   пункты раздела версии строками
  release.py describe <номер> <архив> <адрес> <CHANGELOG.md>
                                              описание версии latest.json
  release.py glibc <предел> <файл>...         не требуют ли файлы glibc новее предела
  release.py licenses <каталог>               собирает тексты лицензий

Код выхода 1 - отказ, причина в stderr."""
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NUMBER = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?")
# Сколько последних версий попадает в описание.
MAX_RELEASES = 30


def fail(reason):
    sys.exit(reason)


def precedence(number):
    """Ключ сравнения номеров по SemVer: версия без приставки новее своих бет."""
    match = NUMBER.fullmatch(number)
    if not match:
        fail(f"номер \"{number}\" не вида 1.2.3 или 1.2.3-beta.1")
    major, minor, patch, prerelease = match.groups()
    # Числовая часть приставки старше текстовой и сравнивается числом.
    parts = [(0, int(part), "") if part.isdigit() else (1, 0, part)
             for part in prerelease.split(".")] if prerelease else []
    return (int(major), int(minor), int(patch), not parts, parts)


def releases(changelog):
    """Разделы списка изменений: номер, дата и пункты. Так же его читает редактор."""
    found = []
    for line in changelog.splitlines():
        if line.startswith("## "):
            number, _, date = line[3:].partition(" - ")
            found.append({"version": number.strip(), "date": date.strip(), "changes": []})
        elif found and line.startswith("- "):
            found[-1]["changes"].append(line[2:].strip())
        elif found and line.startswith("  ") and found[-1]["changes"]:
            found[-1]["changes"][-1] += " " + line.strip()
    return found


def section(number, changelog):
    """Раздел версии `number`. Он обязан быть верхним, с датой и пунктами."""
    found = releases(pathlib.Path(changelog).read_text(encoding="utf-8"))
    if not found or found[0]["version"] != number:
        fail(f"верхний раздел списка изменений - не {number}")
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", found[0]["date"]):
        fail(f"у раздела {number} нет даты: нужно \"## {number} - год-месяц-день\"")
    if not found[0]["changes"]:
        fail(f"в разделе {number} нет ни одного пункта")
    return found


def newer(number, previous):
    if previous and precedence(number) <= precedence(previous):
        fail(f"номер {number} не выше последнего выпущенного, {previous}")


def changes(number, changelog):
    for change in section(number, changelog)[0]["changes"]:
        print(f"- {change}")


def describe(number, archive, address, changelog):
    precedence(number)
    data = pathlib.Path(archive).read_bytes()
    description = {
        "version": number,
        "url": address,
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "releases": section(number, changelog)[:MAX_RELEASES],
    }
    # Каждое поле на своей строке: install.sh читает их без разбора JSON.
    print(json.dumps(description, ensure_ascii=False, indent=1))


def glibc(limit, *files):
    version = lambda text: tuple(int(part) for part in text.split("."))
    for file in files:
        symbols = subprocess.run(["objdump", "-T", file], check=True, capture_output=True, text=True)
        needed = {version(found) for found in re.findall(r"GLIBC_([\d.]+)", symbols.stdout)}
        if needed and max(needed) > version(limit):
            fail(f"{file} требует glibc {'.'.join(map(str, max(needed)))}, а можно не новее {limit}")


def licenses(directory):
    """Лицензии редактора, его шрифтов, правил и значков - по файлу, а крейтов, в том числе грамматик, -
    одним списком."""
    # Разбор описаний языков нужен только здесь.
    sys.dont_write_bytecode = True
    import grammars
    directory = pathlib.Path(directory)
    directory.mkdir(parents=True)
    own = {
        "LICENSE-MIT": "LICENSE-MIT",
        "LICENSE-APACHE": "LICENSE-APACHE",
        "languages/LICENSE": "highlight-queries.txt",
        "crates/ui/assets/icons/LICENSES.md": "icons.md",
    }
    for path in sorted((ROOT / "crates/ui/assets").glob("*")):
        if path.is_file() and re.search("licen|OFL", path.name, re.IGNORECASE):
            own[str(path.relative_to(ROOT))] = f"font-{path.name}"
    for path in sorted(ROOT.glob("languages/*/*/LICENSE*")):
        own[str(path.relative_to(ROOT))] = f"grammar-{path.parent.parent.name}.txt"
    for source, name in own.items():
        shutil.copyfile(ROOT / source, directory / name)
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    # Грамматик среди зависимостей нет: их крейты называют описания языков.
    packages = [*metadata["packages"], *grammars.find_packages(grammars.read_grammars()).values()]
    with open(directory / "crates.txt", "w", encoding="utf-8") as out:
        for package in sorted(packages, key=lambda package: (package["name"], package["version"])):
            if package["source"] is None:
                continue
            out.write(f"=== {package['name']} {package['version']}: {package['license'] or 'см. текст'}\n")
            for path in sorted(pathlib.Path(package["manifest_path"]).parent.iterdir()):
                if path.is_file() and re.match("licen|copying|notice", path.name, re.IGNORECASE):
                    out.write(f"--- {path.name}\n{path.read_text(encoding='utf-8', errors='replace').strip()}\n")
            out.write("\n")


COMMANDS = {function.__name__: function for function in (newer, changes, describe, glibc, licenses)}

if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1] not in COMMANDS:
        sys.exit(__doc__)
    try:
        COMMANDS[sys.argv[1]](*sys.argv[2:])
    except BrokenPipeError:
        os._exit(1)
