Правила подсветки из Helix (https://github.com/helix-editor/helix, runtime/queries/*/highlights.scm,
ревизия ffcec2edeb99), лицензия MPL-2.0 - в LICENSE.
Наследование (; inherits:) раскрыто: родительские правила стоят перед своими.
Правило, которое не собирается к версии грамматики, заменяется правилами самой грамматики
(сейчас XML и C++; список печатает тест every_language_has_a_working_query_and_helix_rules_fit).
`sql.scm` подогнан под грамматику MySQL из `zippa-db-tree-sitter`: правила узлов, которых в ней нет
(диалекты PostgreSQL, Hive, T-SQL), убраны; имена типов столбцов без своего узла (`DATETIME`,
`TEXT`) красятся как типы.
