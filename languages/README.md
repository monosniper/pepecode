Описания языков: папка на язык. Как добавить свой - в `ARCHITECTURE.md`, раздел "Языки".

Файлы `highlights.scm` - правила подсветки из Helix (https://github.com/helix-editor/helix,
runtime/queries/*/highlights.scm, ревизия ffcec2edeb99), лицензия MPL-2.0 - в LICENSE.
Наследование (; inherits:) раскрыто: родительские правила стоят перед своими.

Кроме `puppet/highlights.scm`: в Helix правил для Puppet нет, эти - из tree-sitter-puppet 1.3.0
(https://github.com/tree-sitter-grammars/tree-sitter-puppet, queries/highlights.scm), лицензия MIT,
приведены к тем же видам подсветки.

Правила `erb/highlights.scm` и `gotmpl/highlights.scm` написаны для PepeCode; вторые - по правилам самой
грамматики.

Грамматика `gotmpl/grammar` - исходники tree-sitter-go-template
(https://github.com/ngalaiko/tree-sitter-go-template, ревизия 06b2fd2ac32a), лицензия MIT - рядом с ними, в
`gotmpl/grammar/LICENSE`. На crates.io её нет.
