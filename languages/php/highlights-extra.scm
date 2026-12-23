; Обращение через `::` к константе класса (`Handler::class`, `Status::ACTIVE`): имя класса в нём -
; тип, `class` - слово языка.
(class_constant_access_expression
  . [(name) @type (qualified_name (name) @type) (relative_name (name) @type)])
(class_constant_access_expression
  (name) @keyword .
  (#eq? @keyword "class"))
