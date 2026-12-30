(data_declaration
  "data" @context
  name: (type_identifier) @name) @item

(enum_declaration
  "enum" @context
  name: (type_identifier) @name) @item

(extern_declaration
  "extern" @context
  "async"? @context
  "fn" @context
  name: (identifier) @name) @item

(keyframes_declaration
  "keyframes" @context
  name: (type_identifier) @name) @item

(view_declaration
  "view" @context
  name: (type_identifier) @name) @item

(animate_declaration
  "animate" @context
  from: (_) @name
  "->" @context
  to: (_) @name) @item

(store_declaration
  "store" @context
  name: (identifier) @name) @item

(computed_declaration
  "computed" @context
  name: (identifier) @name) @item

(state_declaration
  ["initial" "terminal"]? @context
  "state" @context
  name: (state_identifier) @name) @item

(a11y_block
  "a11y" @name) @item

(effect_declaration
  "effect" @context
  name: (identifier) @name) @item

(render_block
  "render" @name) @item

(on_enter_block
  "on_enter" @name) @item

(on_exit_block
  "on_exit" @name) @item
