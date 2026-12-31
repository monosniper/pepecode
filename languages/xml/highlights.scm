; Общие правила стоят выше частных: у одного узла действует последнее.

(Comment) @comment

; Знаки

[
  "<?" "?>"
  "<" ">"
  "</" "/>"
  "<!" "<![" "]]>"
  "[" "]"
  "(" ")"
] @punctuation.bracket

[ "=" "," ] @punctuation.delimiter

[ "|" "?" "*" "+" "%" ] @operator

; Объявление XML и инструкции обработки

"xml" @tag
[ "version" "encoding" "standalone" ] @attribute
(XMLDecl [ (VersionNum) (EncName) "yes" "no" "\"" "'" ] @string)

(PITarget) @tag
[ "xml-stylesheet" "xml-model" ] @tag
(PseudoAtt (Name) @attribute)
(PseudoAttValue) @string

; Теги

(STag (Name) @tag)
(ETag (Name) @tag)
(EmptyElemTag (Name) @tag)

(Attribute (Name) @attribute)
(AttValue) @string

; Сущности и CDATA

[
  (EntityRef)
  (CharRef)
  (PEReference)
] @string.special.symbol

(CDStart "CDATA" @keyword)
(CData) @markup.raw

; Объявления DTD

[
  "DOCTYPE"
  "ELEMENT"
  "ATTLIST"
  "ENTITY"
  "NOTATION"
  "NDATA"
] @keyword

[
  "#REQUIRED"
  "#IMPLIED"
  "#FIXED"
  "#PCDATA"
] @keyword.directive

[
  "EMPTY"
  "ANY"
  "SYSTEM"
  "PUBLIC"
] @constant

(doctypedecl (Name) @variable)
(elementdecl (Name) @variable)
(children (Name) @variable)
(Mixed (Name) @variable)
(AttlistDecl (Name) @variable)
(AttDef (Name) @attribute)

[
  (StringType)
  (TokenizedType)
] @type.builtin
(Enumeration (Nmtoken) @string)

(GEDecl (Name) @constant)
(PEDecl (Name) @constant)
(NotationDecl (Name) @constant)
(NotationType (Name) @constant)
(NDataDecl (Name) @constant)

[
  (EntityValue)
  (SystemLiteral)
  (PubidLiteral)
] @string
