#!/usr/bin/env python3
"""Собирает грамматики tree-sitter по описаниям `languages/<язык>/language.toml` и ставит их
редактору. От каждой в каталоге появляются библиотека `<имя>.so` с символом `tree_sitter_<имя>`,
правила подсветки `<имя>.scm` и `<имя>.version` - из чего она собрана: собранная из того же заново
не собирается. В файле `versions` - версии всех крейтов: по ним редактор узнаёт, что грамматики
устарели. Исходники берутся из крейтов тех версий, что названы в описаниях, а у грамматики без
крейта - из директории языка.

Запуск: tools/grammars.py [каталог], по умолчанию $XDG_DATA_HOME/pepe/grammars
(~/.local/share/pepe/grammars). `tools/grammars.py --versions` только печатает версии. Нужны python
3.11 (или модуль tomli у прежнего), cargo и компилятор C (`cc` или $CC); для SQL - модуль brotli у
python3 или программа `brotli`.
"""
import concurrent.futures
import json
import os
import pathlib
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


def versions_label(grammars):
    """Крейты грамматик, а без крейта - языки, с версиями через пробел. То же считает
    crates/lib/build.rs."""
    versions = crate_versions(grammars)
    versions.update((language, grammar["version"]) for language, grammar in grammars.items()
                    if "crate" not in grammar)
    return " ".join(sorted(f"{source}@{version}" for source, version in versions.items()))


def find_packages(grammars):
    """Сведения cargo о крейтах грамматик по имени крейта; недостающие крейты он скачивает."""
    versions = crate_versions(grammars)
    dependencies = "".join(f'"{crate}" = "={version}"\n' for crate, version in versions.items())
    with tempfile.TemporaryDirectory() as project:
        manifest = pathlib.Path(project, "Cargo.toml")
        manifest.write_text('[package]\nname = "grammars"\nversion = "0.0.0"\nedition = "2021"\n[lib]\n'
                            f'path = "lib.rs"\n[workspace]\n[dependencies]\n{dependencies}')
        manifest.with_name("lib.rs").touch()
        command = ["cargo", "metadata", "--format-version", "1", "--manifest-path", str(manifest)]
        # Скачанное раньше находится без сети.
        metadata = subprocess.run([*command, "--offline"], cwd=ROOT, capture_output=True, text=True)
        if metadata.returncode:
            metadata = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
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


def build(grammar, source_path, temporary):
    name = grammar["name"]
    parser = source_path / "parser.c"
    if not parser.exists():
        parser = temporary / f"{name}.parser.c"
        decompress_brotli(source_path / "parser.c.br", parser)
    files = [str(parser)] + [str(source_path / "scanner.c")] * (source_path / "scanner.c").exists()
    library = temporary / f"{name}.so"
    command = [os.environ.get("CC", "cc"), *COMPILER_FLAGS, "-I", str(source_path), *files,
               "-o", str(library)]
    subprocess.run(["nice", "-n", "15", *command], check=True)


def highlights(owner, grammars, crates):
    """Правила подсветки самой грамматики. `<язык>:<путь>` - файл из крейта другого языка."""
    texts = []
    for path in grammars[owner].get("highlights", []):
        language, _, path = path.rpartition(":")
        language = language or owner
        texts.append((directory_of(language, grammars[language], crates) / path).read_text(encoding="utf-8"))
    return "\n".join(texts)


def main():
    grammars = read_grammars()
    if sys.argv[1:] == ["--versions"]:
        print(versions_label(grammars))
        return
    data_directory = os.environ.get("XDG_DATA_HOME", "")
    if not os.path.isabs(data_directory):
        data_directory = os.path.expanduser("~/.local/share")
    directory = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else f"{data_directory}/pepe/grammars")
    directory.mkdir(parents=True, exist_ok=True)
    crates = {name: pathlib.Path(package["manifest_path"]).parent
              for name, package in find_packages(grammars).items()}
    with tempfile.TemporaryDirectory(dir=directory) as temporary:
        temporary = pathlib.Path(temporary)

        def install(language):
            grammar = grammars[language]
            name = grammar["name"]
            version = f"{grammar.get('crate', language)} {grammar['version']} {grammar['source']} {COMPILER_FLAGS}\n"
            stamp, library = directory / f"{name}.version", directory / f"{name}.so"
            is_built = library.exists() and stamp.exists() and stamp.read_text() == version
            if not is_built:
                build(grammar, directory_of(language, grammar, crates) / grammar["source"], temporary)
            (temporary / f"{name}.scm").write_text(highlights(language, grammars, crates), encoding="utf-8")
            # Файл заменяется, а не перезаписывается: открытый редактор держит прежний отображённым в
            # память.
            os.replace(temporary / f"{name}.scm", directory / f"{name}.scm")
            if not is_built:
                os.replace(temporary / f"{name}.so", library)
                stamp.write_text(version)

        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            list(pool.map(install, grammars))
        (temporary / "versions").write_text(versions_label(grammars) + "\n")
        os.replace(temporary / "versions", directory / "versions")
    print(f"грамматик: {len(grammars)}, каталог: {directory}")


if __name__ == "__main__":
    shutil.which("cargo") or sys.exit("нет cargo")
    main()
