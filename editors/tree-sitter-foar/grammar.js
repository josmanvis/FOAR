/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const PREC = {
  CLOSURE: 1,
  TERNARY: 2,
  OR: 3,
  AND: 4,
  EQUALITY: 5,
  COMPARISON: 6,
  ADD: 7,
  MUL: 8,
  UNARY: 9,
  POSTFIX: 10,
  CALL: 11,
};

const CONTEXTUAL_KEYWORDS = [
  'import',
  'from',
  'initial',
  'terminal',
  'on_enter',
  'on_exit',
  'a11y',
  'morph',
  'key',
  'List',
  'Some',
  'Ok',
  'Err',
];

/**
 * Comma-separated list with optional trailing comma (0 or more items).
 * @param {RuleOrLiteral} rule
 */
function commaSep(rule) {
  return optional(commaSep1(rule));
}

/**
 * Comma-separated list with optional trailing comma (1 or more items).
 * @param {RuleOrLiteral} rule
 */
function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)), optional(','));
}

/**
 * Leaf identifier rule that also accepts contextual keywords and aliases the
 * matched token directly to `target` without creating a nested child node.
 * @param {GrammarSymbols<any>} $
 * @param {SymbolRule<any>} target
 */
function aliasedIdent($, target) {
  return choice(
    alias($.identifier, target),
    alias(choice(...CONTEXTUAL_KEYWORDS), target),
  );
}

module.exports = grammar({
  name: 'foar',

  extras: $ => [
    /\s/,
    $.line_comment,
    $.block_comment,
  ],

  word: $ => $.identifier,

  conflicts: $ => [
    // Disambiguate `if ident { ... }` (block) vs `Todo { id: ... }` (struct literal).
    [$.struct_literal, $._ident],
    // Disambiguate static CSS values (`color: red;`) vs conditional style values (`color: item.done ? #aaa : #000;`).
    [$._style_value_atom, $._primary_expression],
    [$._ident, $._style_value_atom],
    // Disambiguate widget `#ref` placement.
    [$.widget_node],
  ],

  rules: {
    source_file: $ => repeat($._item),

    _item: $ => choice(
      $.import_declaration,
      $.data_declaration,
      $.enum_declaration,
      $.extern_declaration,
      $.keyframes_declaration,
      $.view_declaration,
    ),

    // =========================================================================
    // Comments
    // =========================================================================

    line_comment: _ => token(seq('//', /[^\n]*/)),

    block_comment: _ => token(seq(
      '/*',
      /[^*]*\*+([^/*][^*]*\*+)*/,
      '/',
    )),

    // =========================================================================
    // Identifiers (handling contextual keywords cleanly)
    // =========================================================================

    identifier: _ => /[a-zA-Z_][a-zA-Z0-9_]*/,

    _ident: $ => choice(
      $.identifier,
      alias(choice(...CONTEXTUAL_KEYWORDS), $.identifier),
    ),

    // =========================================================================
    // Top-Level Declarations
    // =========================================================================

    import_declaration: $ => choice(
      seq(
        'import',
        '{',
        commaSep1(field('symbol', aliasedIdent($, $.type_identifier))),
        '}',
        'from',
        field('path', $.string_literal),
        ';',
      ),
      seq(
        'import',
        field('path', $.string_literal),
        ';',
      ),
    ),

    data_declaration: $ => seq(
      'data',
      field('name', aliasedIdent($, $.type_identifier)),
      field('body', $.field_declaration_list),
    ),

    field_declaration_list: $ => seq(
      '{',
      commaSep($.field_declaration),
      '}',
    ),

    field_declaration: $ => seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      field('type', $._type),
    ),

    enum_declaration: $ => seq(
      'enum',
      field('name', aliasedIdent($, $.type_identifier)),
      field('body', $.enum_variant_list),
    ),

    enum_variant_list: $ => seq(
      '{',
      commaSep($.enum_variant),
      '}',
    ),

    enum_variant: $ => seq(
      field('name', aliasedIdent($, $.variant_identifier)),
      optional(seq('(', commaSep($._type), ')')),
    ),

    extern_declaration: $ => seq(
      'extern',
      optional('async'),
      'fn',
      field('name', $._ident),
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      ';',
    ),

    keyframes_declaration: $ => seq(
      'keyframes',
      field('name', aliasedIdent($, $.type_identifier)),
      field('body', $.keyframes_block),
    ),

    keyframes_block: $ => seq(
      '{',
      repeat($.keyframe_stop),
      '}',
    ),

    keyframe_stop: $ => seq(
      field('selector', $.keyframe_selector_list),
      field('body', $.style_block),
    ),

    keyframe_selector_list: $ => seq(
      $.keyframe_stop_selector,
      repeat(seq(',', $.keyframe_stop_selector)),
    ),

    keyframe_stop_selector: _ => token(choice(
      'from',
      'to',
      /[0-9]+(\.[0-9]+)?%/,
    )),

    animate_declaration: $ => seq(
      'animate',
      field('from', $.state_matcher),
      '->',
      field('to', $.state_matcher),
      field('body', $.animate_block),
    ),

    state_matcher: $ => choice(
      '*',
      aliasedIdent($, $.state_identifier),
    ),

    animate_block: $ => seq(
      '{',
      repeat(choice(
        seq($.animate_directive, ';'),
        seq('crossfade', optional(';')),
      )),
      optional($.animate_directive),
      '}',
    ),

    animate_directive: $ => seq(
      field('property', aliasedIdent($, $.property_identifier)),
      ':',
      field('value', $.animate_value),
    ),

    animate_value: $ => repeat1($._animate_atom),

    _animate_atom: $ => choice(
      $.motion_call,
      $.css_dimension,
      $.css_hyphenated_ident,
      $.float_literal,
      $.integer_literal,
      aliasedIdent($, $.css_keyword),
      '->',
      ',',
    ),

    motion_call: $ => prec(2, seq(
      field('name', choice($.css_hyphenated_ident, $._ident)),
      '(',
      repeat(choice(
        $.motion_named_arg,
        $.css_dimension,
        $.float_literal,
        $.integer_literal,
        $.css_hyphenated_ident,
        aliasedIdent($, $.css_keyword),
        '->',
        '-',
        ',',
      )),
      ')',
    )),

    motion_named_arg: $ => prec(3, seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      choice($.float_literal, $.integer_literal, $.css_dimension),
    )),

    view_declaration: $ => seq(
      'view',
      field('name', aliasedIdent($, $.type_identifier)),
      optional(field('parameters', $.parameter_list)),
      field('body', $.view_body),
    ),

    view_body: $ => seq(
      '{',
      repeat($._view_member),
      '}',
    ),

    _view_member: $ => choice(
      $.emits_declaration,
      $.store_declaration,
      $.computed_declaration,
      $.style_declaration,
      $.keyframes_declaration,
      $.animate_declaration,
      $.effect_declaration,
      $.state_declaration,
    ),

    emits_declaration: $ => seq(
      'emits',
      commaSep1($.emit_signature),
      ';',
    ),

    emit_signature: $ => seq(
      field('name', aliasedIdent($, $.event_identifier)),
      optional(seq('(', commaSep($._type), ')')),
    ),

    store_declaration: $ => seq(
      'store',
      field('name', $._ident),
      ':',
      field('type', $._type),
      '=',
      field('value', $._expression),
      ';',
    ),

    computed_declaration: $ => seq(
      'computed',
      field('name', $._ident),
      optional(seq(':', field('type', $._type))),
      '=',
      field('value', $._expression),
      ';',
    ),

    style_declaration: $ => seq(
      'style',
      field('body', $.style_block),
    ),

    effect_declaration: $ => seq(
      'effect',
      field('name', $._ident),
      field('parameters', $.parameter_list),
      field('body', $.block),
    ),

    state_declaration: $ => seq(
      optional(field('qualifier', choice('initial', 'terminal'))),
      'state',
      field('name', aliasedIdent($, $.state_identifier)),
      optional(field('parameters', $.parameter_list)),
      field('body', $.state_body),
    ),

    state_body: $ => seq(
      '{',
      repeat($._state_member),
      '}',
    ),

    _state_member: $ => choice(
      $.a11y_block,
      $.render_block,
      $.effect_declaration,
      $.on_enter_block,
      $.on_exit_block,
    ),

    a11y_block: $ => seq(
      'a11y',
      '{',
      repeat($.a11y_property),
      '}',
    ),

    a11y_property: $ => seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      field('value', choice($.ref_identifier, $._expression)),
      ';',
    ),

    render_block: $ => seq(
      'render',
      '{',
      repeat($._ui_node),
      '}',
    ),

    on_enter_block: $ => seq(
      'on_enter',
      field('body', $.block),
    ),

    on_exit_block: $ => seq(
      'on_exit',
      field('body', $.block),
    ),

    // =========================================================================
    // Types & Parameters
    // =========================================================================

    _type: $ => choice(
      $.unit_type,
      $.generic_type,
      aliasedIdent($, $.type_identifier),
    ),

    unit_type: _ => seq('(', ')'),

    generic_type: $ => seq(
      field('name', aliasedIdent($, $.type_identifier)),
      '<',
      commaSep1($._type),
      '>',
    ),

    parameter_list: $ => seq(
      '(',
      commaSep($.parameter),
      ')',
    ),

    parameter: $ => seq(
      field('name', $._ident),
      ':',
      field('type', $._type),
    ),

    // =========================================================================
    // UI Tree (render block)
    // =========================================================================

    _ui_node: $ => choice(
      $.list_node,
      $.widget_node,
    ),

    list_node: $ => seq(
      field('name', alias('List', $.widget_identifier)),
      '(',
      field('iterable', $._expression),
      optional(seq(
        ',',
        optional(seq(
          field('key_label', alias('key', $.property_identifier)),
          ':',
          field('key', $._expression),
          optional(','),
        )),
      )),
      ')',
      field('body', $.list_body),
      optional(';'),
    ),

    list_body: $ => seq(
      '{',
      field('binding', $._ident),
      '=>',
      repeat($._ui_node),
      '}',
    ),

    widget_node: $ => seq(
      field('name', alias($.identifier, $.widget_identifier)),
      optional(field('arguments', $.widget_arguments)),
      optional(field('ref', $.ref_identifier)),
      optional(field('children', $.widget_children)),
      repeat(field('modifier', choice(
        $.style_modifier,
        $.morph_modifier,
        $.a11y_modifier,
        $.event_modifier,
        $.ref_identifier,
      ))),
      optional(';'),
    ),

    ref_identifier: $ => seq(
      '#',
      field('name', aliasedIdent($, $.label_identifier)),
    ),

    widget_arguments: $ => seq(
      '(',
      commaSep(choice($.named_argument, $.positional_argument)),
      ')',
    ),

    named_argument: $ => prec(2, seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      field('value', $._expression),
    )),

    positional_argument: $ => $._expression,

    widget_children: $ => seq(
      '{',
      repeat($._ui_node),
      '}',
    ),

    style_modifier: $ => seq(
      '.',
      'style',
      '(',
      field('body', $.style_block),
      ')',
    ),

    morph_modifier: $ => seq(
      '.',
      'morph',
      '(',
      field('id', aliasedIdent($, $.label_identifier)),
      ')',
    ),

    a11y_modifier: $ => seq(
      '.',
      'a11y',
      '(',
      '{',
      optional(seq(
        $.a11y_entry,
        repeat(seq(choice(',', ';'), $.a11y_entry)),
        optional(choice(',', ';')),
      )),
      '}',
      ')',
    ),

    a11y_entry: $ => seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      field('value', $._expression),
    ),

    event_modifier: $ => seq(
      '->',
      field('event', aliasedIdent($, $.event_identifier)),
      '(',
      field('handler', aliasedIdent($, $.effect_identifier)),
      ')',
    ),

    // =========================================================================
    // Statements
    // =========================================================================

    block: $ => seq(
      '{',
      repeat($._statement),
      '}',
    ),

    _statement: $ => choice(
      $.let_statement,
      $.if_let_statement,
      $.if_statement,
      $.transition_statement,
      $.async_transition_statement,
      $.emit_statement,
      $.return_statement,
      $.spawn_statement,
      $.assignment_statement,
      $.expression_statement,
    ),

    let_statement: $ => seq(
      'let',
      optional('mut'),
      field('name', $._ident),
      optional(seq(':', field('type', $._type))),
      '=',
      field('value', $._expression),
      ';',
    ),

    if_let_statement: $ => seq(
      'if',
      'let',
      field('constructor', alias('Some', $.enum_constructor)),
      '(',
      field('binding', $._ident),
      ')',
      '=',
      field('value', $._expression),
      field('consequence', $.block),
      optional(seq('else', field('alternative', $.block))),
    ),

    if_statement: $ => prec.right(seq(
      'if',
      field('condition', $._expression),
      field('consequence', $.block),
      optional(seq('else', field('alternative', choice($.block, $._statement)))),
    )),

    transition_statement: $ => seq(
      'transition',
      field('target', aliasedIdent($, $.state_identifier)),
      optional(field('arguments', $.argument_list)),
      ';',
    ),

    async_transition_statement: $ => seq(
      field('call', $._expression),
      '->',
      'transition',
      '(',
      field('target', aliasedIdent($, $.state_identifier)),
      optional(field('arguments', $.argument_list)),
      ')',
      ';',
    ),

    emit_statement: $ => seq(
      'emit',
      field('event', aliasedIdent($, $.event_identifier)),
      optional(field('arguments', $.argument_list)),
      ';',
    ),

    return_statement: $ => seq(
      'return',
      optional(field('value', $._expression)),
      ';',
    ),

    spawn_statement: $ => seq(
      'spawn',
      field('call', $._expression),
      '{',
      repeat1($.spawn_arm),
      '}',
    ),

    spawn_arm: $ => seq(
      field('variant', alias(choice('Ok', 'Err'), $.enum_constructor)),
      '(',
      field('binding', $._ident),
      ')',
      '=>',
      field('body', choice($.block, $._statement)),
      optional(','),
    ),

    assignment_statement: $ => seq(
      field('left', $._expression),
      field('operator', choice('=', '+=', '-=')),
      field('right', $._expression),
      ';',
    ),

    expression_statement: $ => seq(
      $._expression,
      ';',
    ),

    // =========================================================================
    // Expressions
    // =========================================================================

    _expression: $ => choice(
      $.closure_expression,
      $.ternary_expression,
      $.binary_expression,
      $.unary_expression,
      $.method_call_expression,
      $.field_expression,
      $.index_expression,
      $.call_expression,
      $.struct_literal,
      $._primary_expression,
    ),

    _primary_expression: $ => choice(
      $.array_literal,
      $.boolean_literal,
      $.float_literal,
      $.integer_literal,
      $.string_literal,
      $._ident,
      $.parenthesized_expression,
    ),

    parenthesized_expression: $ => seq('(', $._expression, ')'),

    closure_expression: $ => prec.right(PREC.CLOSURE, seq(
      field('parameters', $.closure_parameters),
      field('body', $._expression),
    )),

    closure_parameters: $ => choice(
      seq('|', commaSep($._ident), '|'),
      '||',
    ),

    ternary_expression: $ => prec.right(PREC.TERNARY, seq(
      field('condition', $._expression),
      '?',
      field('consequence', $._expression),
      ':',
      field('alternative', $._expression),
    )),

    binary_expression: $ => {
      /** @type {[number, RuleOrLiteral][]} */
      const table = [
        [PREC.OR, '||'],
        [PREC.AND, '&&'],
        [PREC.EQUALITY, choice('==', '!=')],
        [PREC.COMPARISON, choice('<', '<=', '>', '>=')],
        [PREC.ADD, choice('+', '-')],
        [PREC.MUL, choice('*', '/', '%')],
      ];
      return choice(...table.map(([precedence, operator]) =>
        prec.left(precedence, seq(
          field('left', $._expression),
          field('operator', operator),
          field('right', $._expression),
        )),
      ));
    },

    unary_expression: $ => prec.right(PREC.UNARY, seq(
      field('operator', choice('!', '-')),
      field('operand', $._expression),
    )),

    method_call_expression: $ => prec(PREC.CALL, seq(
      field('object', $._expression),
      '.',
      field('method', $._ident),
      field('arguments', $.argument_list),
    )),

    field_expression: $ => prec(PREC.POSTFIX, seq(
      field('object', $._expression),
      '.',
      field('field', aliasedIdent($, $.property_identifier)),
    )),

    index_expression: $ => prec(PREC.POSTFIX, seq(
      field('object', $._expression),
      '[',
      field('index', $._expression),
      ']',
    )),

    call_expression: $ => prec(PREC.CALL, seq(
      field('function', $._ident),
      field('arguments', $.argument_list),
    )),

    argument_list: $ => seq(
      '(',
      commaSep($._expression),
      ')',
    ),

    struct_literal: $ => seq(
      field('name', aliasedIdent($, $.type_identifier)),
      '{',
      commaSep1($.struct_field_initializer),
      '}',
    ),

    struct_field_initializer: $ => seq(
      field('name', aliasedIdent($, $.property_identifier)),
      ':',
      field('value', $._expression),
    ),

    array_literal: $ => seq(
      '[',
      commaSep($._expression),
      ']',
    ),

    // =========================================================================
    // Literals
    // =========================================================================

    boolean_literal: _ => choice('true', 'false'),

    float_literal: _ => token(/[0-9]+\.[0-9]+/),

    integer_literal: _ => token(/[0-9]+/),

    string_literal: $ => seq(
      '"',
      repeat(choice(
        $.string_content,
        $.escape_sequence,
        $.string_interpolation,
      )),
      '"',
    ),

    string_content: _ => token.immediate(prec(1, /[^"\\{]+/)),

    escape_sequence: _ => token.immediate(seq('\\', /./)),

    string_interpolation: $ => seq(
      token.immediate('{'),
      $._expression,
      '}',
    ),

    // =========================================================================
    // Modal Style Blocks (`style { ... }` and `.style({ ... })`)
    // =========================================================================

    style_block: $ => seq(
      '{',
      repeat(choice(
        $.pseudo_style_block,
        seq($.style_rule, ';'),
      )),
      optional($.style_rule),
      '}',
    ),

    pseudo_style_block: $ => seq(
      repeat1(field('selector', choice(
        $.state_pseudo_selector,
        $.media_selector,
        $.pseudo_selector,
        $.pseudo_element_selector,
      ))),
      field('body', $.style_block),
    ),

    state_pseudo_selector: $ => prec(2, seq(
      '@state',
      '(',
      field('state', aliasedIdent($, $.state_identifier)),
      ')',
    )),

    media_selector: _ => token(prec(2, seq('@media', /[ \t]+/, /\([^)]+\)/))),

    pseudo_selector: _ => token(/@[a-zA-Z_-][a-zA-Z0-9_-]*/),

    pseudo_element_selector: _ => token(/::[a-zA-Z_-][a-zA-Z0-9_-]*/),

    style_rule: $ => seq(
      field('property', $.style_property),
      ':',
      field('value', $.style_value),
    ),

    style_property: _ => token(/[a-zA-Z_-][a-zA-Z0-9_-]*/),

    style_value: $ => choice(
      $.style_conditional,
      $.style_static_value,
    ),

    style_conditional: $ => prec(2, seq(
      field('condition', $._expression),
      '?',
      field('consequence', $.style_static_value),
      ':',
      field('alternative', $.style_static_value),
    )),

    style_static_value: $ => prec.left(repeat1($._style_value_atom)),

    _style_value_atom: $ => choice(
      $.css_dimension,
      $.color_literal,
      $.css_function,
      $.css_hyphenated_ident,
      $.float_literal,
      $.integer_literal,
      $.string_literal,
      aliasedIdent($, $.css_keyword),
      ',',
      '/',
    ),

    css_dimension: _ => token(
      /-?[0-9]+(\.[0-9]+)?(px|em|rem|vh|vw|vmin|vmax|ch|ex|cm|mm|in|pt|pc|%|s|ms|deg|rad|turn|fr)/,
    ),

    color_literal: _ => token(/#[0-9a-fA-F]{3,8}/),

    css_hyphenated_ident: _ => token(/[a-zA-Z_-][a-zA-Z0-9_]*-[a-zA-Z0-9_-]*/),

    css_function: $ => prec(1, seq(
      field('name', choice($.css_hyphenated_ident, $._ident)),
      '(',
      repeat(choice($._style_value_atom, '+', '-')),
      ')',
    )),
  },
});
