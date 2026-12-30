("(" @open ")" @close)
("[" @open "]" @close)
("{" @open "}" @close)

(generic_type
  "<" @open
  ">" @close)

(string_interpolation
  "{" @open
  "}" @close)

((string_literal
  "\"" @open
  "\"" @close)
  (#set! rainbow.exclude))
