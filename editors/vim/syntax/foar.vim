" Vim syntax file for FOAR (.foar) state-machine UI files
if exists("b:current_syntax")
  finish
endif

" Comments
syntax match foarLineComment "//.*$" contains=@Spell
syntax region foarBlockComment start="/\*" end="\*/" contains=@Spell

" Keywords
syntax keyword foarControlKeyword import from use state initial terminal region render effect transition spawn emit on_enter on_exit on_error on_unmount on_key on_interval subscribe animate crossfade a11y morph match if else for in while loop return break continue test
syntax keyword foarStorageKeyword view lazy context data enum store computed style theme keyframes css extern async fn let mut const
syntax keyword foarBoolean true false
syntax keyword foarConstructor Some None Ok Err

" Built-in Types & Widgets
syntax keyword foarBuiltinType i8 i16 i32 i64 isize u8 u16 u32 u64 usize f32 f64 bool String Void Vec Option Result Promise Record Fn Route CatchError any
syntax keyword foarWidget Text Heading Button Input TextArea Checkbox RichText Image Spinner Row Column List VirtualList If Else Match Router Route Link Slot Portal Catch Fallback Dialog Form Select Option Slider Progress Island Host Video Audio Canvas Svg Iframe El Span P Ul Ol Li Label Code Pre Header Nav Main Aside Footer Section Article Details Summary Table Thead Tbody Tfoot Tr Th Td Path Circle Rect Line Polyline Polygon G Defs Use SvgPath SvgCircle SvgRect SvgLine SvgPolyline SvgPolygon SvgGroup SvgDefs SvgUse SvgText
syntax match foarType "\<\u[A-Za-z0-9_]*\>"

" Event bindings (-> on_click(Handler)) and widget refs (#ref_name)
syntax match foarEvent "\<on_[A-Za-z0-9_]\+\>"
syntax match foarRef "#[A-Za-z_][A-Za-z0-9_]*\>"

" Modal style pseudo-selectors, pseudo-elements, CSS hex colors & dimensions
syntax match foarPseudo "@[A-Za-z_-][A-Za-z0-9_-]*"
syntax match foarPseudo "::[A-Za-z_-][A-Za-z0-9_-]*"
syntax match foarColor "#[0-9a-fA-F]\{3,8}\>"
syntax match foarNumber "\<\d\+\(\.\d\+\)\?\(px\|em\|rem\|vh\|vw\|%\|s\|ms\|deg\)\?\>"

" Strings with escapes and {expr} interpolation
syntax match foarEscape "\\." contained
syntax region foarInterpolation matchgroup=foarInterpDelim start="{" end="}" contained contains=TOP
syntax region foarString start=+"+ skip=+\\"+ end=+"+ contains=foarEscape,foarInterpolation

" Operators
syntax match foarOperator "->\|=>\|+=\|-=\|==\|!=\|<=\|>=\|&&\|||\|[=+\-*/%<>!?|]"

highlight default link foarLineComment Comment
highlight default link foarBlockComment Comment
highlight default link foarControlKeyword Keyword
highlight default link foarStorageKeyword StorageClass
highlight default link foarBoolean Boolean
highlight default link foarConstructor Constant
highlight default link foarBuiltinType Type
highlight default link foarWidget Function
highlight default link foarType Type
highlight default link foarEvent Identifier
highlight default link foarRef Label
highlight default link foarPseudo PreProc
highlight default link foarColor Constant
highlight default link foarNumber Number
highlight default link foarEscape SpecialChar
highlight default link foarInterpDelim Special
highlight default link foarString String
highlight default link foarOperator Operator

let b:current_syntax = "foar"
