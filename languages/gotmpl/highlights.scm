[
  (field)
  (field_identifier)
] @variable.other.member

(variable) @variable
(dot) @variable

(function_call
  function: (identifier) @function)

(method_call
  method: (selector_expression
    field: (field_identifier) @function))

((identifier) @function.builtin
  (#match? @function.builtin "^(and|call|eq|ge|gt|html|index|js|le|len|lt|ne|not|or|print|printf|println|slice|urlquery)$"))

["|" ":=" "="] @operator

["." ","] @punctuation.delimiter
["(" ")"] @punctuation.bracket

["{{" "{{-" "}}" "-}}"] @tag

[
  "block"
  "break"
  "continue"
  "define"
  "else"
  "end"
  "if"
  "range"
  "template"
  "with"
] @keyword

[
  (interpreted_string_literal)
  (raw_string_literal)
  (rune_literal)
] @string

(escape_sequence) @constant.character.escape

[
  (int_literal)
  (float_literal)
  (imaginary_literal)
] @constant.numeric

[
  (true)
  (false)
  (nil)
] @constant.builtin

(comment) @comment
(["{{" "{{-"] @comment . (comment) . ["}}" "-}}"] @comment)
