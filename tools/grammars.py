#!/usr/bin/env python3
"""Собирает грамматики tree-sitter по описаниям `languages/<язык>/language.toml`. От каждой в каталоге
появляются библиотека `<имя>.so` с символом `tree_sitter_<имя>`, правила подсветки `<имя>.scm` и метка
`<имя>.version`. В первой строке метки - версия и размер библиотеки: по ним редактор узнаёт, что
грамматика та, которую он ждёт. Дальше - суммы того, из чего она собрана, и самих файлов: целая
грамматика, собранная из того же, заново не собирается. Исходники берутся из крейтов тех версий, что
названы в описаниях, а у грамматики без крейта - из директории языка.

Запускает его сборка редактора (`crates/lib/build.rs`), она кладёт грамматики в `grammars` рядом с
программой, и сам редактор, когда набор повреждён.

Запуск: tools/grammars.py <каталог>. Нужны python 3.11 (или модуль tomli у прежнего), cargo и
компилятор C (`cc` или $CC); для SQL - модуль brotli у python3 или программа `brotli`.
"""
import concurrent.futures
import fcntl
import hashlib
import json
import os
import pathlib
import shlex
import shutil
import subprocess
import sys
import tempfile

try:
    import tomllib
except ImportError:
    try:
        import tomli as tomllib
    except ImportError:
        sys.exit("нужен python 3.11 или новее либо модуль tomli")

ROOT = pathlib.Path(__file__).resolve().parent.parent
COMPILER_FLAGS = ["-shared", "-fPIC", "-O2", "-s", "-std=c11", "-w"]
# Файлы одной грамматики.
EXTENSIONS = [".so", ".scm", ".version"]


def read_grammars():
    """Описания грамматик по директории языка; чужую грамматику (`grammar = "html"`) собирает её язык."""
    grammars = {}
    for path in sorted(ROOT.glob("languages/*/language.toml")):
        grammar = tomllib.loads(path.read_text(encoding="utf-8")).get("grammar")
        if isinstance(grammar, dict):
            grammars[path.parent.name] = {"name": path.parent.name, **grammar}
    return grammars


def crate_versions(grammars):
    """Версии крейтов грамматик по имени крейта; грамматики без крейта в них не входят."""
    versions = {}
    for language, grammar in grammars.items():
        if "crate" not in grammar:
            continue
        version = versions.setdefault(grammar["crate"], grammar["version"])
        if version != grammar["version"]:
            sys.exit(f"{language}: у крейта {grammar['crate']} две версии: {version} и {grammar['version']}")
    return versions


def version_label(language, grammar):
    """Версия грамматики: крейт, а без крейта - язык, и его версия. То же считает crates/lib/build.rs."""
    return f"{grammar.get('crate', language)}@{grammar['version']}"


def find_packages(grammars):
    """Сведения cargo о крейтах грамматик по имени крейта; недостающие крейты он скачивает."""
    cargo = os.environ.get("CARGO") or shutil.which("cargo") or sys.exit("нет cargo")
    versions = crate_versions(grammars)
    dependencies = "".join(f'"{crate}" = "={version}"\n' for crate, version in versions.items())
    with tempfile.TemporaryDirectory() as project:
        manifest = pathlib.Path(project, "Cargo.toml")
        manifest.write_text('[package]\nname = "grammars"\nversion = "0.0.0"\nedition = "2021"\n[lib]\n'
                            f'path = "lib.rs"\n[workspace]\n[dependencies]\n{dependencies}')
        manifest.with_name("lib.rs").touch()
        command = [cargo, "metadata", "--format-version", "1", "--manifest-path", str(manifest)]
        # Скачанное раньше находится без сети.
        metadata = subprocess.run([*command, "--offline"], cwd=ROOT, capture_output=True, text=True)
        if metadata.returncode:
            metadata = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True)
        if metadata.returncode:
            sys.exit("исходников грамматик нет в кэше cargo, и скачать их не вышло: для первой сборки "
                     "этих версий нужна сеть")
    packages = json.loads(metadata.stdout)["packages"]
    return {package["name"]: package for package in packages
            if versions.get(package["name"]) == package["version"]}


def decompress_brotli(compressed, target):
    try:
        import brotli
        target.write_bytes(brotli.decompress(compressed.read_bytes()))
    except ImportError:
        shutil.which("brotli") or sys.exit("нужен модуль brotli у python3 или программа brotli")
        subprocess.run(["brotli", "-d", "-f", "-o", str(target), str(compressed)], check=True)


def directory_of(language, grammar, crates):
    """Откуда грамматика: каталог её крейта, а без крейта - директория языка."""
    return crates[grammar["crate"]] if "crate" in grammar else ROOT / "languages" / language


def build(name, source_path, temporary):
    parser = source_path / "parser.c"
    if not parser.exists():
        parser = temporary / f"{name}.parser.c"
        decompress_brotli(source_path / "parser.c.br", parser)
    files = [str(parser)] + [str(source_path / "scanner.c")] * (source_path / "scanner.c").exists()
    # В CC бывает и обёртка с аргументами: `ccache gcc`.
    compiler = shlex.split(os.environ.get("CC", "")) or ["cc"]
    shutil.which(compiler[0]) or sys.exit(f"нужен компилятор C: программы {compiler[0]} нет")
    command = [*compiler, *COMPILER_FLAGS, "-I", str(source_path), *files, "-o", str(temporary / f"{name}.so")]
    if subprocess.run(["nice", "-n", "15", *command]).returncode:
        sys.exit(f"грамматика {name} не собралась")


def highlight_files(owner, grammars):
    """Файлы правил подсветки самой грамматики: язык, из чьих исходников файл, и путь в них.
    `<язык>:<путь>` - файл из исходников другого языка."""
    for path in grammars[owner].get("highlights", []):
        language, _, path = path.rpartition(":")
        yield language or owner, path


def checksum(contents):
    return hashlib.sha256(contents).hexdigest()


def recipe(language, grammars):
    """Сумма всего, от чего зависят файлы грамматики. Крейт закреплён версией, а у исходников из
    директории языка считается содержимое."""
    grammar = grammars[language]
    parts = [grammar["name"], grammar["source"], COMPILER_FLAGS]
    used_paths = [(language, grammar["source"]), *highlight_files(language, grammars)]
    for owner, path in used_paths:
        parts.append([version_label(owner, grammars[owner]), path])
        if "crate" not in grammars[owner]:
            path = ROOT / "languages" / owner / path
            files = sorted(path.rglob("*")) if path.is_dir() else [path]
            parts += [[str(file.relative_to(ROOT)), checksum(file.read_bytes())]
                      for file in files if file.is_file()]
    return checksum(json.dumps(parts).encode())


def stamp(language, grammars, directory):
    """Метка грамматики, файлы которой лежат в `directory`."""
    grammar = grammars[language]
    library, rules = [(directory / f"{grammar['name']}{extension}").read_bytes()
                      for extension in EXTENSIONS[:2]]
    return (f"{version_label(language, grammar)} {len(library)}\n{recipe(language, grammars)}\n"
            f"{checksum(library)} {checksum(rules)}\n")


def is_ready(language, grammars, directory):
    """Собрана ли грамматика из того, что в описании, и целы ли её файлы."""
    try:
        label = (directory / f"{grammars[language]['name']}.version").read_text(encoding="utf-8")
        return label == stamp(language, grammars, directory)
    except (OSError, UnicodeDecodeError):
        return False


def remove_others(grammars, directory):
    """Убирает грамматики языков, которых больше нет."""
    names = {grammar["name"] for grammar in grammars.values()}
    for label in directory.glob("*.version"):
        if label.stem not in names:
            for extension in EXTENSIONS:
                label.with_suffix(extension).unlink(missing_ok=True)


def main():
    if len(sys.argv) != 2:
        sys.exit("запуск: tools/grammars.py <каталог>")
    directory = pathlib.Path(sys.argv[1])
    directory.mkdir(parents=True, exist_ok=True)
    # Замок держится до конца процесса: два запуска в один каталог идут по очереди.
    lock = os.open(directory, os.O_RDONLY)
    fcntl.flock(lock, fcntl.LOCK_EX)
    grammars = read_grammars()
    remove_others(grammars, directory)
    outdated = [language for language in grammars if not is_ready(language, grammars, directory)]
    if outdated:
        crates = {name: pathlib.Path(package["manifest_path"]).parent
                  for name, package in find_packages(grammars).items()}
        # Время у файлов - как у скрипта: свежее собственного запуска cargo принял бы за правку и собрал
        # бы редактор ещё раз. Изменённое руками остаётся заметным.
        time = pathlib.Path(__file__).stat().st_mtime_ns
        # Каталог прерванного запуска остаётся: замок говорит, что он ничей.
        temporary = directory / ".build"
        shutil.rmtree(temporary, ignore_errors=True)
        temporary.mkdir()

        def install(language):
            grammar = grammars[language]
            name = grammar["name"]
            build(name, directory_of(language, grammar, crates) / grammar["source"], temporary)
            texts = [(directory_of(owner, grammars[owner], crates) / path).read_text(encoding="utf-8")
                     for owner, path in highlight_files(language, grammars)]
            (temporary / f"{name}.scm").write_text("\n".join(texts), encoding="utf-8")
            (temporary / f"{name}.version").write_text(stamp(language, grammars, temporary), encoding="utf-8")
            # Файл заменяется, а не перезаписывается: открытый редактор держит прежний отображённым в
            # память. Метка - последней: до неё грамматика не считается готовой.
            for extension in EXTENSIONS:
                os.utime(temporary / f"{name}{extension}", ns=(time, time))
                os.replace(temporary / f"{name}{extension}", directory / f"{name}{extension}")

        with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("NUM_JOBS", 3))) as pool:
            list(pool.map(install, outdated))
        shutil.rmtree(temporary)
    print(f"грамматик: {len(grammars)}, собрано: {len(outdated)}, каталог: {directory}")


if __name__ == "__main__":
    main()
