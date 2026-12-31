Описания языков: папка на язык. Как добавить свой - в `ARCHITECTURE.md`, раздел "Языки".

Файлы `highlights.scm` - правила подсветки из Helix (https://github.com/helix-editor/helix,
runtime/queries/*/highlights.scm, ревизия ffcec2edeb99), лицензия MPL-2.0 - в LICENSE.
Наследование (; inherits:) раскрыто: родительские правила стоят перед своими.

Кроме `puppet/highlights.scm`: в Helix правил для Puppet нет, эти - из tree-sitter-puppet 1.3.0
(https://github.com/tree-sitter-grammars/tree-sitter-puppet, queries/highlights.scm), лицензия MIT,
приведены к тем же видам подсветки.

В Helix грамматика XML другая, а грамматика C++ новее закреплённых в `language.toml`. `xml/highlights.scm`
написан заново для узлов tree-sitter-xml 0.7.0 с прежними видами подсветки, а из `cpp/highlights.scm`
убраны знаки C++26 (`^^`, `[: :]`), которых в tree-sitter-cpp 0.23.4 нет.

Правила `erb/highlights.scm`, `gotmpl/highlights.scm` и `nginx/highlights.scm` написаны для PepeCode;
вторые - по правилам самой грамматики.

Грамматика `gotmpl/grammar` - исходники tree-sitter-go-template
(https://github.com/ngalaiko/tree-sitter-go-template, ревизия 06b2fd2ac32a), лицензия MIT - рядом с ними, в
`gotmpl/grammar/LICENSE`. На crates.io её нет.

Грамматика `nginx/grammar` написана для PepeCode: `parser.c` и `tree_sitter/parser.h` получены из
`grammar.js` командой `tree-sitter generate --abi 14 grammar.js` (tree-sitter-cli 0.25.10). Крейт
tree-sitter-nginx 1.0.1 теряет вложенность на `upstream имя {` и на блоках в одну строку, и сворачивать по
его дереву нечего.
