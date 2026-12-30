//! AST as consumed by web/foar-runtime.js and codegen backends (serialized to JSON, camelCase).
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;

#[derive(Serialize, Debug, Clone)]
pub struct Program {
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(rename = "dataDecls")]
    pub data_decls: Vec<DataDecl>,
    /// `enum Name { A, B = "b", C = 3 }` or tagged union `enum Load<T> { Idle, Ready(T) }`.
    pub enums: Vec<EnumDecl>,
    /// `extern [async] fn name(a: Type) -> RetType;`: typed host JS bindings checked by the compiler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub externs: Vec<ExternDecl>,
    /// Top-level pure FOAR functions: `fn name(a: Type) -> RetType { ... }`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FnDecl>,
    /// Shared reactive contexts: `context Auth { store ...; let ...; effect ... }`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<ContextDecl>,
    pub views: Vec<ViewDecl>,
    /// All generated CSS for the program (themes, named styles, keyframes,
    /// raw css blocks, and every view/element style block).
    pub css: String,
    /// Built-in unit/FSM tests: `test "name" { ... }`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestDecl>,
    /// Legacy v0.5 DOM wrappers automatically preserved when `css {}` targets `.f4-list`, `.f4-if`, `.f4-match`, etc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrappers: Option<LegacyWrappers>,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct LegacyWrappers {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub list: bool,
    #[serde(rename = "if", default, skip_serializing_if = "std::ops::Not::not")]
    pub if_block: bool,
    #[serde(rename = "match", default, skip_serializing_if = "std::ops::Not::not")]
    pub match_block: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slot: bool,
    #[serde(rename = "catch", default, skip_serializing_if = "std::ops::Not::not")]
    pub catch_block: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub router: bool,
}

impl LegacyWrappers {
    pub fn is_empty(&self) -> bool {
        !self.list && !self.if_block && !self.match_block && !self.slot && !self.catch_block && !self.router
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    #[serde(rename = "jsBody")]
    pub js_body: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub params: Vec<Param>,
    #[serde(rename = "returnType")]
    pub return_type: String,
    #[serde(rename = "jsBody")]
    pub js_body: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct SubscriptionDecl {
    /// `"interval"` (`on_interval(ms)`) or `"stream"` (`subscribe src { msg => ... }`).
    pub kind: String,
    #[serde(rename = "sourceExpr")]
    pub source_expr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    pub body: EffectBody,
}

#[derive(Serialize, Debug, Clone)]
pub struct RegionDecl {
    pub name: String,
    #[serde(rename = "initialState")]
    pub initial_state: String,
    pub states: Vec<RegionStateDecl>,
}

#[derive(Serialize, Debug, Clone)]
pub struct RegionStateDecl {
    pub name: String,
    #[serde(rename = "isInitial", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_initial: bool,
    #[serde(rename = "isTerminal", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_terminal: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectDecl>,
    #[serde(rename = "onEnter", skip_serializing_if = "Option::is_none")]
    pub on_enter: Option<EffectBody>,
    #[serde(rename = "onExit", skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<EffectBody>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ContextDecl {
    pub name: String,
    pub stores: Vec<Store>,
    pub derived: Vec<Derived>,
    pub effects: Vec<EffectDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<SubscriptionDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionDecl>,
}

#[derive(Serialize, Debug, Clone)]
pub struct KeyHandler {
    pub combo: String,
    pub body: EffectBody,
}

#[derive(Serialize, Debug, Clone)]
pub struct ExternDecl {
    pub name: String,
    pub params: Vec<Param>,
    #[serde(rename = "returnType")]
    pub return_type: String,
    #[serde(rename = "isAsync", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_async: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct DataDecl {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    #[serde(rename = "typeParams", default, skip_serializing_if = "Vec::is_empty")]
    pub type_params: Vec<String>,
    pub fields: Vec<Field>,
}

#[derive(Serialize, Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    #[serde(rename = "typeParams", default, skip_serializing_if = "Vec::is_empty")]
    pub type_params: Vec<String>,
    pub variants: Vec<EnumVariant>,
}

#[derive(Serialize, Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    /// JS literal of the variant's value (`"List"`, `"grid"`, `2`)
    pub value: String,
    /// Optional payload type for tagged-union variants: `Ready(Vec<Item>)`
    #[serde(rename = "payloadType", skip_serializing_if = "Option::is_none")]
    pub payload_type: Option<String>,
}

/// `let name = expr;` in a view: a derived value, recomputed on every update.
#[derive(Serialize, Debug, Clone)]
pub struct Derived {
    pub name: String,
    #[serde(rename = "derivedType")]
    pub derived_type: String,
    pub expr: String,
}

/// One arm of a render `Match`: `test` is a JS expression over `__m` (the
/// matched value) and the arm's `binding` (bound to `bindingExpr` or `__m`).
#[derive(Serialize, Debug, Clone)]
pub struct MatchArm {
    pub test: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    #[serde(rename = "bindingExpr", skip_serializing_if = "Option::is_none")]
    pub binding_expr: Option<String>,
    pub children: Vec<UiElement>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Field {
    pub name: String,
    #[serde(rename = "fieldType")]
    pub field_type: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct Param {
    pub name: String,
    #[serde(rename = "paramType")]
    pub param_type: String,
    /// `view Row(check: bool = false)`: JS of the value used when the prop isn't given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Store {
    pub name: String,
    #[serde(rename = "storeType")]
    pub store_type: String,
    #[serde(rename = "initExpr")]
    pub init_expr: String,
}

/// Compiled style: class names to add (static CSS lives in Program.css) and
/// dynamic bindings (`key` is a CSS property or custom property, `expr` a JS
/// expression over the view's props/stores/locals yielding the value).
#[derive(Serialize, Debug, Clone, Default)]
pub struct Style {
    pub cls: Option<String>,
    pub dynamic: Vec<DynBinding>,
}

#[derive(Serialize, Debug, Clone)]
pub struct DynBinding {
    pub key: String,
    pub expr: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct StateAnim {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduced: Option<String>,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct StateA11y {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    #[serde(rename = "restoreFocus", skip_serializing_if = "Option::is_none")]
    pub restore_focus: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escape: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct ViewDecl {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    #[serde(rename = "typeParams", default, skip_serializing_if = "Vec::is_empty")]
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    pub stores: Vec<Store>,
    pub derived: Vec<Derived>,
    pub style: Option<Style>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<StateAnim>,
    #[serde(rename = "onUnmount", skip_serializing_if = "Option::is_none")]
    pub on_unmount: Option<EffectBody>,
    pub states: Vec<StateDecl>,
    #[serde(rename = "isLazy", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_lazy: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrapperless: bool,
    #[serde(rename = "initialState", skip_serializing_if = "Option::is_none")]
    pub initial_state: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionDecl>,
}

#[derive(Serialize, Debug, Clone)]
pub struct StateDecl {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    #[serde(rename = "isInitial", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_initial: bool,
    #[serde(rename = "isTerminal", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_terminal: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    pub render: Vec<UiElement>,
    pub effects: Vec<EffectDecl>,
    #[serde(rename = "onEnter", skip_serializing_if = "Option::is_none")]
    pub on_enter: Option<EffectBody>,
    #[serde(rename = "onExit")]
    pub on_exit: Option<EffectBody>,
    #[serde(rename = "onError", skip_serializing_if = "Option::is_none")]
    pub on_error: Option<EffectBody>,
    #[serde(rename = "onUnmount", skip_serializing_if = "Option::is_none")]
    pub on_unmount: Option<EffectBody>,
    #[serde(rename = "keyHandlers", default, skip_serializing_if = "Vec::is_empty")]
    pub key_handlers: Vec<KeyHandler>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a11y: Option<StateA11y>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<SubscriptionDecl>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Transition {
    pub target: String,
    #[serde(rename = "async")]
    pub is_async: bool,
    #[serde(rename = "argCount", default, skip_serializing_if = "is_zero")]
    pub arg_count: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Serialize, Debug, Clone)]
pub struct EffectBody {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    pub transitions: Vec<Transition>,
    pub emissions: Vec<String>,
    #[serde(rename = "jsBody")]
    pub js_body: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct EffectDecl {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    pub params: Vec<Param>,
    pub transitions: Vec<Transition>,
    pub emissions: Vec<String>,
    #[serde(rename = "jsBody")]
    pub js_body: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct UiElement {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub tag: String,
    pub args: Vec<String>,
    #[serde(rename = "namedArgs")]
    pub named_args: Map<String, Value>,
    #[serde(rename = "listBinding")]
    pub list_binding: Option<String>,
    #[serde(rename = "listExpr", skip_serializing_if = "Option::is_none")]
    pub list_expr: Option<String>,
    pub children: Vec<UiElement>,
    pub events: Map<String, Value>,
    pub style: Option<Style>,
    /// `Match(x) { pattern => … }`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arms: Option<Vec<MatchArm>>,
    /// `If(c) { … } Else { … }` or `Catch { … } Fallback { err => … }`
    #[serde(rename = "elseChildren", skip_serializing_if = "Option::is_none")]
    pub else_children: Option<Vec<UiElement>>,
    #[serde(rename = "fallbackBinding", skip_serializing_if = "Option::is_none")]
    pub fallback_binding: Option<String>,
    /// `#ref_name` or `ref: "name"` handle for focus() / app.getRef(name).
    #[serde(rename = "refName", skip_serializing_if = "Option::is_none")]
    pub ref_name: Option<String>,
    /// `.morph("card")` or `morph: expr` shared-element FLIP animation ID expression.
    #[serde(rename = "morphId", skip_serializing_if = "Option::is_none")]
    pub morph_id: Option<String>,
}
