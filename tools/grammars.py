#!/usr/bin/env python3
"""Собирает грамматики tree-sitter разделяемыми библиотеками и ставит их редактору:
`<каталог>/<имя>.so` с символом `tree_sitter_<имя>` и правила подсветки самой грамматики `<имя>.scm`.
Исходники - крейты грамматик тех версий, что закреплены в Cargo.lock (dev-зависимости `pepe`).

Запуск: tools/grammars.py [каталог], по умолчанию $XDG_DATA_HOME/pepe/grammars
(~/.local/share/pepe/grammars). Нужны cargo и компилятор C (`cc` или $CC); для SQL - модуль brotli
у python3 или программа `brotli`.
"""
import concurrent.futures
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
HIGHLIGHTS = "queries/highlights.scm"

# Имя: крейт, каталог исходников в крейте, правила подсветки (из крейтов, пути в крейте).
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


def crates():
    """Каталоги исходников крейтов по имени, как их скачал cargo по Cargo.lock."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return {p["name"]: pathlib.Path(p["manifest_path"]).parent for p in json.loads(out)["packages"]}


def unbrotli(packed, target):
    try:
        import brotli
        target.write_bytes(brotli.decompress(packed.read_bytes()))
    except ImportError:
        subprocess.run(["brotli", "-d", "-f", "-o", str(target), str(packed)], check=True)


def build(name, sources, temp):
    package, folder, _ = GRAMMARS[name]
    src = sources[package] / folder
    parser = src / "parser.c"
    if not parser.exists():
        parser = temp / f"{name}.parser.c"
        unbrotli(src / "parser.c.br", parser)
    files = [str(parser)] + [str(src / "scanner.c")] * (src / "scanner.c").exists()
    out = temp / f"{name}.so"
    command = [os.environ.get("CC", "cc"), "-shared", "-fPIC", "-O2", "-s", "-std=c11", "-w",
               "-I", str(src), *files, "-o", str(out)]
    subprocess.run(["nice", "-n", "15", *command], check=True)
    return out


def main():
    data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    target = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else f"{data}/pepe/grammars")
    target.mkdir(parents=True, exist_ok=True)
    sources = crates()
    with tempfile.TemporaryDirectory(dir=target) as temp:
        temp = pathlib.Path(temp)
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            built = dict(zip(GRAMMARS, pool.map(lambda name: build(name, sources, temp), GRAMMARS)))
        for name, (_, _, queries) in GRAMMARS.items():
            rules = "\n".join((sources[p] / q).read_text() for p, q in queries)
            (temp / f"{name}.scm").write_text(rules)
            # Замена, а не перезапись: открытый редактор держит прежний файл отображённым в память.
            os.replace(built[name], target / f"{name}.so")
            os.replace(temp / f"{name}.scm", target / f"{name}.scm")
    print(f"грамматик: {len(GRAMMARS)}, каталог: {target}")


if __name__ == "__main__":
    shutil.which("cargo") or sys.exit("нет cargo")
    main()
