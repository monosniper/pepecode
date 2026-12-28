; Правила из tree-sitter-puppet 1.3.0 (queries/highlights.scm, лицензия MIT), приведённые к видам
; подсветки остальных языков. Частное правило стоит ниже общего.

; Литералы

(string) @string
(escape_sequence) @constant.character.escape
(regex) @string.regexp
(number) @constant.numeric.integer
(float) @constant.numeric.float
(boolean) @constant.builtin.boolean

[
  (undef)
  (default)
] @constant.builtin

(comment) @comment

; Знаки

[
  "="
  "+="
  "->"
  "~>"
  "<<|"
  "<|"
  "|>"
  "|>>"
  "=>"
  "?"
  "!"
  ">"
  ">="
  "<="
  "<"
  "=="
  "!="
  "<<"
  ">>"
  "+"
  "-"
  "*"
  "/"
  "%"
  "=~"
  "!~"
] @operator

[
  "."
  ","
  ";"
  ":"
  "::"
] @punctuation.delimiter

[
  "|"
  "{"
  "}"
  "["
  "]"
  "("
  ")"
] @punctuation.bracket

(interpolation
  [
    "${"
    "}"
  ] @punctuation.special)

[
  "@"
  "@@"
] @punctuation.special

; Слова языка

[
  "class"
  "inherits"
  "node"
  "type"
  "tag"
] @keyword

[
  "define"
  "function"
] @keyword.function

[
  "if"
  "elsif"
  "else"
  "unless"
  "case"
] @keyword.control.conditional

(default_case
  "default" @keyword.control.conditional)

[
  "include"
  "require"
] @keyword.control.import

[
  "or"
  "and"
  "in"
] @keyword.operator

; Имена классов, ресурсов и типов

(class_identifier
  (identifier) @type)

((identifier) @type
  (#match? @type "^[A-Z]"))

(class_definition
  (identifier) @type)

(class_inherits
  (identifier) @type)

(include_statement
  (identifier) @type)

(require_statement
  (identifier) @type)

(node_name
  (identifier) @type)

(resource_declaration
  type: (identifier) @type)

(resource_default
  type: (identifier) @type)

(builtin_type) @type.builtin

((identifier) @type.builtin
  (#any-of? @type.builtin
    "Any" "Array" "Binary" "Boolean" "Callable" "CatalogEntry" "Collection" "Data" "Default"
    "Deferred" "Enum" "Float" "Hash" "Integer" "Iterable" "Iterator" "NotUndef" "Numeric"
    "Optional" "Pattern" "Regexp" "RichData" "Runtime" "Scalar" "ScalarData" "SemVer"
    "SemVerRange" "Sensitive" "String" "Struct" "Timespan" "Timestamp" "Tuple" "Type" "Undef"
    "URI" "Variant"))

; Свойства ресурсов и ключи хешей

(attribute
  name: (identifier) @variable.other.member)

(attribute_type_entry
  name: (identifier) @variable.other.member)

(search_expression
  (identifier) @variable.other.member)

; Слово без кавычек в значении: `ensure => present`.
(attribute
  value: (identifier) @constant
  (#match? @constant "^[a-z]"))

; Функции

(defined_resource_type
  (identifier) @function)

(defined_resource_type
  (class_identifier
    (identifier) @function .))

(function_declaration
  (identifier) @function)

(function_declaration
  (class_identifier
    (identifier) @function .))

(function_call
  . (identifier) @function)

(function_call
  . (class_identifier
    (identifier) @function .))

(field_expression
  "."
  (identifier) @function.method)

; Вызов без скобок грамматика разбирает как два выражения подряд: имя и его аргумент.
([
  (source_file
    (identifier) @function.builtin)
  (block
    (identifier) @function.builtin)
]
  (#any-of? @function.builtin
    "alert" "crit" "debug" "emerg" "err" "fail" "info" "notice" "realize" "warning"))

([
  (source_file
    (identifier) @keyword.control.import)
  (block
    (identifier) @keyword.control.import)
]
  (#eq? @keyword.control.import "contain"))

; Вызов с блоком: `with($a) |$b| { }`. Имя функции у грамматики - отдельное выражение перед блоком.
([
  (source_file
    (identifier) @function
    . (iterator_statement
      iterator: (parenthesized_expression)))
  (block
    (identifier) @function
    . (iterator_statement
      iterator: (parenthesized_expression)))
])

; `default` в выборе по значению.
(selector
  (attribute
    name: (identifier) @keyword.control.conditional)
  (#eq? @keyword.control.conditional "default"))

; Переменные: одним цветом со знаком `$` и пространством имён.

(variable) @variable

(variable
  (class_identifier
    [
      (identifier)
      "::"
    ] @variable))

; `$::osfamily`: имя глобальной переменной грамматика собирает вместе со знаком `$`.
(class_identifier
  . "$" @variable
  [
    (identifier)
    "::"
  ] @variable)

; В подстановке знак `$` стоит перед скобкой: `${name}`, `${facts['os']}`.
(interpolation
  (identifier) @variable)

(interpolation
  (field_expression
    . (identifier) @variable))

(interpolation
  (class_identifier
    [
      (identifier)
      "::"
    ] @variable))

; В строке `::` в начале имени (`"$::fqdn"`, `"${::fqdn}"`) для грамматики - ошибка разбора.
(variable
  (ERROR
    "::" @variable))

(interpolation
  (ERROR
    "::" @variable))

(resource_reference
  . (identifier) @variable
  (#match? @variable "^[a-z_]"))

(parameter
  (variable) @variable.parameter)

(parameter
  "="
  (variable) @variable)

(lambda
  (variable) @variable.parameter)

(iterator_statement
  "|"
  (variable) @variable.parameter)

((variable) @variable.builtin
  (#any-of? @variable.builtin
    "$caller_module_name" "$facts" "$module_name" "$name" "$server_facts" "$title" "$trusted"))
