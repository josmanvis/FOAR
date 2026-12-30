(effect_declaration
  body: (block
    "{"
    (_)* @function.inside
    "}")) @function.around

(view_declaration
  body: (view_body
    "{"
    (_)* @class.inside
    "}")) @class.around

(state_declaration
  body: (state_body
    "{"
    (_)* @class.inside
    "}")) @class.around

(data_declaration
  body: (field_declaration_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(enum_declaration
  body: (enum_variant_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(line_comment)+ @comment.around
(block_comment) @comment.around
