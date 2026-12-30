; Comments
[
  (line_comment)
  (block_comment)
] @comment

; Identifiers (base fallback — overridden by more specific patterns below)
(identifier) @variable

((identifier) @constant
  (#match? @constant "^_*[A-Z][A-Z\\d_]*$"))

; Types
(type_identifier) @type

((type_identifier) @type.builtin
  (#any-of? @type.builtin
    "i8" "i16" "i32" "i64" "isize" "u8" "u16" "u32" "u64" "usize"
    "f32" "f64" "bool" "String" "Void"
    "Vec" "Option" "Result" "Promise" "Record" "Fn" "Route" "CatchError" "any"))

; State-machine states, enum variants, and refs/morph labels
(state_identifier) @variant
(variant_identifier) @variant
(enum_constructor) @constructor
(label_identifier) @label

; UI Widgets & Sub-views
(widget_identifier) @constructor

((widget_identifier) @tag
  (#any-of? @tag
    "Text" "Heading" "Button" "Input" "TextArea" "Checkbox" "RichText" "Image" "Spinner"
    "Row" "Column" "List" "VirtualList" "If" "Else" "Match" "Router" "Route" "Link"
    "Slot" "Portal" "Catch" "Fallback" "Dialog" "Form" "Select" "Option" "Slider" "Progress"
    "Island" "Host" "Video" "Audio" "Canvas" "Svg" "Iframe" "El"
    "Span" "P" "Ul" "Ol" "Li" "Label" "Code" "Pre"
    "Header" "Nav" "Main" "Aside" "Footer" "Section" "Article" "Details" "Summary"
    "Table" "Thead" "Tbody" "Tfoot" "Tr" "Th" "Td"
    "Path" "Circle" "Rect" "Line" "Polyline" "Polygon" "G" "Defs" "Use"
    "SvgPath" "SvgCircle" "SvgRect" "SvgLine" "SvgPolyline" "SvgPolygon" "SvgGroup" "SvgDefs" "SvgUse" "SvgText"))

; Functions, Effects, and Methods
(extern_declaration
  name: (identifier) @function.definition)

(effect_declaration
  name: (identifier) @function.definition)

(effect_identifier) @function

(call_expression
  function: (identifier) @function)

(method_call_expression
  method: (identifier) @function.method)

(motion_call
  name: (_) @function)

; Built-in Option/Result constructors (after call_expression so Some(x)/Ok(x)/Err(x) stay @constructor)
((identifier) @constructor
  (#any-of? @constructor "Some" "None" "Ok" "Err"))

; Events & Properties
(event_identifier) @attribute
(property_identifier) @property

; Parameters & Bindings
(parameter
  name: (identifier) @variable.parameter)

(closure_parameters
  (identifier) @variable.parameter)

(list_body
  binding: (identifier) @variable.parameter)

(if_let_statement
  binding: (identifier) @variable.parameter)

(spawn_arm
  binding: (identifier) @variable.parameter)

; Modal Style, Keyframes, and Animate Blocks
(pseudo_selector) @selector.pseudo
(pseudo_element_selector) @selector.pseudo
(media_selector) @selector.pseudo
(state_pseudo_selector "@state" @selector.pseudo)
(keyframe_stop_selector) @number
(style_property) @property
(css_keyword) @constant.builtin
(css_hyphenated_ident) @constant.builtin
(color_literal) @constant
(css_dimension) @number

(css_function
  name: (_) @function)

; Literals
(boolean_literal) @boolean
(integer_literal) @number
(float_literal) @number

(string_literal) @string
(escape_sequence) @string.escape

(string_interpolation
  "{" @punctuation.special
  "}" @punctuation.special) @embedded

(ref_identifier
  "#" @punctuation.special)

; Keywords
[
  "import"
  "from"
  "data"
  "enum"
  "extern"
  "async"
  "fn"
  "keyframes"
  "animate"
  "crossfade"
  "view"
  "store"
  "computed"
  "style"
  "state"
  "initial"
  "terminal"
  "a11y"
  "morph"
  "render"
  "effect"
  "emits"
  "emit"
  "transition"
  "spawn"
  "on_enter"
  "on_exit"
  "let"
  "mut"
  "if"
  "else"
  "return"
] @keyword

; Punctuation
[
  ","
  ";"
  "."
  ":"
] @punctuation.delimiter

[
  "("
  ")"
  "{"
  "}"
  "["
  "]"
  "|"
] @punctuation.bracket

; Operators
[
  "->"
  "=>"
  "="
  "+="
  "-="
  "=="
  "!="
  "<="
  ">="
  "&&"
  "||"
  "+"
  "-"
  "*"
  "/"
  "%"
  "<"
  ">"
  "!"
  "?"
] @operator

; Disambiguate ternary `:` as operator and generic `<` `>` as brackets
(ternary_expression
  ":" @operator)

(style_conditional
  ":" @operator)

(generic_type
  "<" @punctuation.bracket
  ">" @punctuation.bracket)
