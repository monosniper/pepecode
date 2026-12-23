#!/usr/bin/env python3
"""Собирает грамматики tree-sitter и ставит их редактору. От каждой в каталоге появляются библиотека
`<имя>.so` с символом `tree_sitter_<имя>` и правила подсветки `<имя>.scm`, а в файле `versions` -
версии крейтов: по ним редактор узнаёт, что грамматики устарели. Исходники берутся из крейтов
грамматик тех версий, что закреплены в Cargo.lock (dev-зависимости `pepe`).

Запуск: tools/grammars.py [каталог], по умолчанию $XDG_DATA_HOME/pepe/grammars
(~/.local/share/pepe/grammars). `tools/grammars.py --versions` только печатает версии. Нужны cargo и компилятор C (`cc` или $CC); для SQL - модуль brotli
у python3 или программа `brotli`.
"""
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
HIGHLIGHTS = "queries/highlights.scm"

# По имени грамматики: крейт, каталог исходников в нём и файлы правил подсветки (крейт, путь в нём).
GRAMMARS = {
    "bash": ("tree-sitter-bash", "src", [("tree-sitter-bash", HIGHLIGHTS)]),
    "c": ("tree-sitter-c", "src", [("tree-sitter-c", HIGHLIGHTS)]),
    "cpp": ("tree-sitter-cpp", "src", [("tree-sitter-c", HIGHLIGHTS), ("tree-sitter-cpp", HIGHLIGHTS)]),
    "css": ("tree-sitter-css", "src", [("tree-sitter-css", HIGHLIGHTS)]),
    "diff": ("tree-sitter-diff", "src", [("tree-sitter-diff", HIGHLIGHTS)]),
    "go": ("tree-sitter-go", "src", [("tree-sitter-go", HIGHLIGHTS)]),
    "graphql": ("tree-sitter-graphql", "src", []),
    "html": ("tree-sitter-html", "src", [("tree-sitter-html", HIGHLIGHTS)]),
    "ini": ("tree-sitter-ini", "src", [("tree-sitter-ini", HIGHLIGHTS)]),
    "java": ("tree-sitter-java", "src", [("tree-sitter-java", HIGHLIGHTS)]),
    "javascript": ("tree-sitter-javascript", "src", [("tree-sitter-javascript", HIGHLIGHTS)]),
    "json": ("tree-sitter-json", "src", [("tree-sitter-json", HIGHLIGHTS)]),
    "lua": ("tree-sitter-lua", "src", [("tree-sitter-lua", HIGHLIGHTS)]),
    "make": ("tree-sitter-make", "src", [("tree-sitter-make", HIGHLIGHTS)]),
    "mysql_sql": ("zippa-db-tree-sitter", "mysql/src",
                  [("zippa-db-tree-sitter", "mysql/queries/highlights.bundled.scm")]),
    "php": ("tree-sitter-php", "php/src", [("tree-sitter-php", HIGHLIGHTS)]),
    "python": ("tree-sitter-python", "src", [("tree-sitter-python", HIGHLIGHTS)]),
    "ruby": ("tree-sitter-ruby", "src", [("tree-sitter-ruby", HIGHLIGHTS)]),
    "rust": ("tree-sitter-rust", "src", [("tree-sitter-rust", HIGHLIGHTS)]),
    "toml": ("tree-sitter-toml-ng", "src", [("tree-sitter-toml-ng", HIGHLIGHTS)]),
    "tsx": ("tree-sitter-typescript", "tsx/src",
            [("tree-sitter-typescript", HIGHLIGHTS), ("tree-sitter-javascript", HIGHLIGHTS)]),
    "typescript": ("tree-sitter-typescript", "typescript/src",
                   [("tree-sitter-typescript", HIGHLIGHTS), ("tree-sitter-javascript", HIGHLIGHTS)]),
    "xml": ("tree-sitter-xml", "xml/src", [("tree-sitter-xml", "queries/xml/highlights.scm")]),
    "yaml": ("tree-sitter-yaml", "src", [("tree-sitter-yaml", HIGHLIGHTS)]),
}


def find_crates():
    """Каталоги, куда cargo скачал крейты по Cargo.lock, по имени крейта."""
    metadata = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    packages = json.loads(metadata)["packages"]
    return {package["name"]: pathlib.Path(package["manifest_path"]).parent for package in packages}


def grammar_versions():
    """Крейты грамматик из Cargo.lock с версиями через пробел. То же считает crates/lib/build.rs."""
    versions = []
    for package in (ROOT / "Cargo.lock").read_text().split("[[package]]"):
        fields = dict(re.findall(r'^(name|version) = "(.*)"$', package, re.MULTILINE))
        name = fields.get("name", "")
        is_grammar = "tree-sitter-" in name or name.endswith("-tree-sitter")
        if is_grammar and name != "tree-sitter-language":
            versions.append(f"{name}@{fields['version']}")
    return " ".join(sorted(versions))


def decompress_brotli(compressed, target):
    try:
        import brotli
        target.write_bytes(brotli.decompress(compressed.read_bytes()))
    except ImportError:
        subprocess.run(["brotli", "-d", "-f", "-o", str(target), str(compressed)], check=True)


def build(name, crate_directories, temporary):
    crate, source_directory, _ = GRAMMARS[name]
    source_path = crate_directories[crate] / source_directory
    parser = source_path / "parser.c"
    if not parser.exists():
        parser = temporary / f"{name}.parser.c"
        decompress_brotli(source_path / "parser.c.br", parser)
    files = [str(parser)] + [str(source_path / "scanner.c")] * (source_path / "scanner.c").exists()
    library = temporary / f"{name}.so"
    command = [os.environ.get("CC", "cc"), "-shared", "-fPIC", "-O2", "-s", "-std=c11", "-w",
               "-I", str(source_path), *files, "-o", str(library)]
    subprocess.run(["nice", "-n", "15", *command], check=True)
    return library


def main():
    if sys.argv[1:] == ["--versions"]:
        print(grammar_versions())
        return
    data_directory = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    grammars_directory = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else f"{data_directory}/pepe/grammars")
    grammars_directory.mkdir(parents=True, exist_ok=True)
    crate_directories = find_crates()
    with tempfile.TemporaryDirectory(dir=grammars_directory) as temporary:
        temporary = pathlib.Path(temporary)
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            libraries = dict(zip(GRAMMARS, pool.map(
                lambda name: build(name, crate_directories, temporary), GRAMMARS)))
        for name, (_, _, queries) in GRAMMARS.items():
            rules = "\n".join(
                (crate_directories[crate] / query_path).read_text() for crate, query_path in queries)
            (temporary / f"{name}.scm").write_text(rules)
            # Файл заменяется, а не перезаписывается: открытый редактор держит прежний отображённым в
            # память.
            os.replace(libraries[name], grammars_directory / f"{name}.so")
            os.replace(temporary / f"{name}.scm", grammars_directory / f"{name}.scm")
        (temporary / "versions").write_text(grammar_versions() + "\n")
        os.replace(temporary / "versions", grammars_directory / "versions")
    print(f"грамматик: {len(GRAMMARS)}, каталог: {grammars_directory}")


if __name__ == "__main__":
    shutil.which("cargo") or sys.exit("нет cargo")
    main()
