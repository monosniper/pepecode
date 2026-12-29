/// <reference types="tree-sitter-cli/dsl" />

// Конфигурация nginx: директива - имя, аргументы и `;` или блок в фигурных скобках. Смысл имён
// грамматика не знает, поэтому годится и для директив сторонних модулей.
module.exports = grammar({
  name: 'nginx',

  extras: $ => [/\s/, $.comment],

  rules: {
    source_file: $ => repeat($.directive),

    // В `map`, `geo` и `types` на месте имени стоит любое значение.
    directive: $ => seq(
      field('name', $._argument),
      repeat($._argument),
      choice(';', $.block),
    ),

    block: $ => seq('{', repeat($.directive), '}'),

    _argument: $ => choice($.string, $.number, $.operator, $.word),

    // Число с единицей размера или времени. Адрес `10.0.0.1:80` длиннее числа, и он - слово.
    number: _ => /[0-9]+(\.[0-9]+)?(ms|[a-zA-Z])?/,

    operator: _ => choice('=', '!=', '~', '~*', '!~', '!~*', '^~'),

    // Кавычка и `#` внутри слова - обычные знаки.
    word: $ => seq(
      choice(/[^\s;{}"'$\\#][^\s;{}$\\]*/, '$', $.variable, $.escape_sequence),
      repeat(choice(
        token.immediate(prec(2, /[^\s;{}$\\]+/)),
        token.immediate(prec(2, '$')),
        alias(token.immediate(prec(2, variable())), $.variable),
        alias(token.immediate(prec(2, /\\[^\r\n]/)), $.escape_sequence),
      )),
    ),

    string: $ => choice(string($, '"', /[^"$\\]+/), string($, '\'', /[^'$\\]+/)),

    variable: _ => variable(),

    escape_sequence: _ => /\\[^\r\n]/,

    comment: _ => /#[^\r\n]*/,
  },
});

/** Переменная `$name`, `${name}` или группа выражения `$1`. */
function variable() {
  return /\$([A-Za-z0-9_]+|\{[A-Za-z0-9_]+\})/;
}

/** Строка в кавычках `quote`; `text` - знаки в ней без особого смысла. */
function string($, quote, text) {
  return seq(
    quote,
    repeat(choice(
      token.immediate(prec(1, text)),
      token.immediate(prec(1, '$')),
      alias(token.immediate(prec(1, variable())), $.variable),
      alias(token.immediate(prec(1, /\\(.|\r?\n)/)), $.escape_sequence),
    )),
    token.immediate(quote),
  );
}
