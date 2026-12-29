(comment) @comment
(string) @string
(number) @constant.numeric
(operator) @operator
(variable) @variable.parameter
(escape_sequence) @constant.character.escape

[";"] @punctuation.delimiter
["{" "}"] @punctuation.bracket

; Имя в `map`, `geo` и `types` - ключ, у прочих - директива; блоки и переходы заметнее.
(directive
  name: (word) @variable.other.member)

(directive
  name: (word) @keyword
  (block))

((directive
  name: (word) @keyword.control)
  (#match? @keyword.control "^(break|error_page|include|return|rewrite|set|try_files)$"))

(directive
  name: (_)
  (word) @constant.builtin.boolean
  (#match? @constant.builtin.boolean "^(on|off)$"))
